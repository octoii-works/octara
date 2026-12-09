//! Concrete Metal window surface and command admission.

mod drawable;
pub use drawable::{MetalDrawableTarget, MetalFrameReport, MetalFrameTimestamps};

#[cfg(not(all(target_os = "ios", target_abi = "sim")))]
use crate::SubmitBackend;
use crate::{
    MappedMetalFrame, MappedMetalFrameWriter, MetalFrameSession, RenderDevice,
    direct::{FrameInput, MappedPool},
    residency::SharedResidency,
};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{MainThreadMarker, msg_send};
use objc2_core_foundation::CGSize;
use objc2_core_graphics::{CGColorSpace, kCGColorSpaceExtendedLinearDisplayP3, kCGColorSpaceSRGB};
use objc2_metal::{MTLPixelFormat, MTLTexture};
use objc2_quartz_core::{CAMetalDrawable, CAMetalLayer, CATransaction};
use octara_core::model::{inspect::memory::MemoryPressure, surface::surface::WindowColorSpace};
use octara_render::{
    OutputColor,
    device::{DeviceGeneration, SurfaceBinding},
    frame::{FrameView, assets::FrameAssets},
    presentation::{DrawableAcquisition, DrawnFrame, FrameParameters, FrameProfile, GpuError, ProgressPool},
};
use raw_window_handle::{RawDisplayHandle, RawWindowHandle};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

/// A drawable layer and its independent frame slots on a shared Metal device.
/// Surfaces on the same device use the same `DeviceGeneration` for frame notifications.
#[derive(Clone)]
pub struct RenderSurface {
    binding: Rc<SurfaceBinding<RenderDevice>>,
    layer: Retained<CAMetalLayer>,
    color_space: WindowColorSpace,
    window: Rc<RefCell<Option<Window>>>,
    mapped: Rc<RefCell<Option<MappedPool>>>,
    pressure: Rc<Cell<bool>>,
    suspended: Rc<Cell<bool>>,
}

impl RenderDevice {
    /// Create the surface for a live Apple view on the main thread.
    ///
    /// # Safety
    /// The view must remain live until its surface is dropped.
    pub unsafe fn create_surface_from_window(
        self: &Arc<Self>,
        display: RawDisplayHandle,
        window: RawWindowHandle,
    ) -> Result<RenderSurface, String> {
        let _main = MainThreadMarker::new().ok_or("Metal windows must be bound on the main thread")?;
        let view = match (display, window) {
            #[cfg(target_os = "macos")]
            (RawDisplayHandle::AppKit(_), RawWindowHandle::AppKit(window)) => window.ns_view,
            #[cfg(target_os = "ios")]
            (RawDisplayHandle::UiKit(_), RawWindowHandle::UiKit(window)) => window.ui_view,
            _ => return Err("Metal requires an Apple view".into()),
        };
        // SAFETY: Both view types expose the layer selector, and the caller keeps the view alive on the main thread.
        let layer: Option<Retained<AnyObject>> = unsafe { msg_send![view.cast::<AnyObject>().as_ref(), layer] };
        let layer = layer.and_then(|layer| layer.downcast::<CAMetalLayer>().ok()).ok_or("the window view has no CAMetalLayer")?;
        Ok(self.create_surface(layer))
    }

    /// Creates a surface with GPU frame slots allocated on demand.
    /// Each live surface needs its own layer.
    pub fn create_surface(self: &Arc<Self>, layer: Retained<CAMetalLayer>) -> RenderSurface {
        RenderSurface {
            binding: Rc::new(SurfaceBinding::new(self.clone())),
            layer,
            color_space: WindowColorSpace::default(),
            window: Rc::default(),
            mapped: Rc::default(),
            pressure: Rc::default(),
            suspended: Rc::default(),
        }
    }
}

impl RenderSurface {
    pub fn render_device(&self) -> &Arc<RenderDevice> {
        self.binding.device()
    }

    pub fn with_color_space(mut self, color_space: WindowColorSpace) -> Self {
        self.color_space = color_space;
        self
    }

    pub fn acquire_display_update(
        &self,
        drawable: Retained<ProtocolObject<dyn CAMetalDrawable>>,
        color: OutputColor,
        transactional: bool,
    ) -> DrawableAcquisition<MetalDrawableTarget> {
        let Some(generation) = self.binding.generation() else { return DrawableAcquisition::Reconfigure };
        if generation.is_lost() {
            return DrawableAcquisition::Lost;
        }
        if self.suspended.get() {
            return DrawableAcquisition::Suspended;
        }
        let size = self.layer.drawableSize();
        let texture = drawable.texture();
        if !std::ptr::eq(&*drawable.layer(), &*self.layer)
            || texture.width() != size.width as usize
            || texture.height() != size.height as usize
            || texture.pixelFormat() != self.layer.pixelFormat()
        {
            return DrawableAcquisition::Retry;
        }
        if self.layer.presentsWithTransaction() != transactional {
            self.layer.setPresentsWithTransaction(transactional);
        }
        DrawableAcquisition::Ready(MetalDrawableTarget::new(drawable, color, transactional, self.window.clone(), generation))
    }
}

impl RenderSurface {
    pub fn configure(
        &self,
        generation: &Arc<DeviceGeneration>,
        [width, height]: [u32; 2],
        transparent: bool,
    ) -> Result<Option<OutputColor>, String> {
        let _main = MainThreadMarker::new().ok_or("Metal surfaces must be configured on the main thread")?;
        let layer = &self.layer;
        let extended = self.color_space == WindowColorSpace::DisplayP3Extended;
        let format = if extended { MTLPixelFormat::RGBA16Float } else { MTLPixelFormat::BGRA8Unorm_sRGB };
        // SAFETY: Core Graphics exports these color space names for the process lifetime.
        let color_name = unsafe { if extended { kCGColorSpaceExtendedLinearDisplayP3 } else { kCGColorSpaceSRGB } };
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        let _transaction = std::mem::DropGuard::new((), |()| CATransaction::commit());
        let device = self.render_device().device();
        if !layer.device().is_some_and(|current| std::ptr::eq(&*current, device)) {
            layer.setDevice(Some(device));
        }
        if layer.pixelFormat() != format {
            layer.setPixelFormat(format);
        }
        if !layer.framebufferOnly() {
            layer.setFramebufferOnly(true);
        }
        if layer.colorspace().and_then(|space| CGColorSpace::name(Some(&space))).as_deref() != Some(color_name) {
            let space = CGColorSpace::with_name(Some(color_name)).ok_or("could not create the Metal layer color space")?;
            layer.setColorspace(Some(&space));
        }
        if layer.wantsExtendedDynamicRangeContent() != extended {
            layer.setWantsExtendedDynamicRangeContent(extended);
        }
        if layer.isOpaque() == transparent {
            layer.setOpaque(!transparent);
        }
        let size = CGSize::new(f64::from(width), f64::from(height));
        if layer.drawableSize() != size {
            layer.setDrawableSize(size);
        }
        self.suspended.set(width == 0 || height == 0);
        if self.binding.configured(generation) {
            self.window.take();
            self.mapped.take();
        }
        Ok(Some(if extended {
            OutputColor::DisplayP3Extended
        } else if transparent {
            OutputColor::SrgbPremultiplied
        } else {
            OutputColor::SrgbOpaque
        }))
    }

    pub fn set_surface_memory_pressure(&self, pressure: MemoryPressure) {
        let pressure = pressure != MemoryPressure::Normal;
        self.pressure.set(pressure);
        if let Some(pool) = self.mapped.borrow().as_ref() {
            pool.set_pressure(pressure);
        }
        if let Ok(mut window) = self.window.try_borrow_mut()
            && let Some(window) = window.as_mut()
        {
            window.state.set_pressure(pressure);
        }
    }

    /// Acquires a write-only Metal UMA stream slot before a drawable is needed.
    pub fn mapped_writer(
        &self,
        generation: &Arc<DeviceGeneration>,
        viewport_px: [f32; 2],
        scale: f32,
    ) -> Result<MappedMetalFrameWriter, GpuError> {
        let context = self.render_device();
        if !self.binding.is_current(generation) || !context.supports_mapped_frames() {
            return Err(GpuError::Unavailable);
        }
        let mut state = self.mapped.borrow_mut();
        if state.as_ref().is_none_or(|pool| !pool.matches(context, generation.number())) {
            *state = Some(MappedPool::new(context, generation.number()));
        }
        let pool = state.as_ref().expect("Metal window mapped slot pool");
        pool.set_pressure(self.pressure.get());
        if !pool.available() {
            return Err(GpuError::Busy);
        }
        pool.begin(viewport_px, scale).map_err(|error| GpuError::Encode(error.to_string()))
    }

    /// Records an Apple UMA frame and keeps its mapped lease until GPU retirement.
    pub fn draw_mapped_frame(
        &self,
        generation: &Arc<DeviceGeneration>,
        target: MetalDrawableTarget,
        frame: MappedMetalFrame,
        assets: &FrameAssets,
        parameters: FrameParameters,
    ) -> Result<DrawnFrame<MetalDrawableTarget>, GpuError> {
        if !self.mapped.borrow().as_ref().is_some_and(|pool| pool.owns(&frame)) {
            return Err(GpuError::Unavailable);
        }
        self.record_direct(generation, target, FrameInput::Mapped(frame), assets, parameters)
    }

    /// Records a validated direct frame into an acquired layer drawable.
    pub fn draw_frame(
        &self,
        generation: &Arc<DeviceGeneration>,
        target: MetalDrawableTarget,
        view: FrameView<'_>,
        assets: &FrameAssets,
        parameters: FrameParameters,
    ) -> Result<DrawnFrame<MetalDrawableTarget>, GpuError> {
        self.record_direct(generation, target, FrameInput::Ram(view), assets, parameters)
    }

    fn record_direct(
        &self,
        generation: &Arc<DeviceGeneration>,
        mut target: MetalDrawableTarget,
        source: FrameInput<'_>,
        assets: &FrameAssets,
        parameters: FrameParameters,
    ) -> Result<DrawnFrame<MetalDrawableTarget>, GpuError> {
        if self.suspended.get() || !self.binding.is_current(generation) || !Arc::ptr_eq(generation, &target.generation) {
            return Err(GpuError::Unavailable);
        }
        let context = self.render_device();
        if !Rc::ptr_eq(&self.window, &target.window) {
            return Err(GpuError::Encode("the drawable belongs to another Metal surface".into()));
        }

        let texture = target.drawable.texture();
        if !crate::direct::drawable_fits(&texture, source.header()) {
            return Err(GpuError::Busy);
        }
        let mut slot = self.window.borrow_mut();
        if slot.as_ref().is_none_or(|window| !Arc::ptr_eq(&window.generation, generation)) {
            let mut state = MetalFrameSession::new(context.clone()).map_err(|error| GpuError::Encode(error.to_string()))?;
            state.set_pressure(self.pressure.get());
            #[cfg(not(all(target_os = "ios", target_abi = "sim")))]
            let drawable_residency =
                (context.submit_backend() == SubmitBackend::Metal4).then(|| SharedResidency::new(&self.layer.residencySet()));
            #[cfg(all(target_os = "ios", target_abi = "sim"))]
            let drawable_residency = None;
            *slot = Some(Window { generation: generation.clone(), state, progress: ProgressPool::default(), drawable_residency });
        }
        let window = slot.as_mut().expect("Metal direct frame state");
        let state = &mut window.state;
        if !state.ready_for_frame() {
            return Err(GpuError::Busy);
        }
        let clear = if target.color == OutputColor::SrgbOpaque { [0.0, 0.0, 0.0, 1.0] } else { [0.0; 4] };
        let stats = state
            .record_frame(&texture, source, assets, clear, window.drawable_residency.as_ref().map(SharedResidency::set), None)
            .map_err(|error| GpuError::Encode(error.to_string()))?;
        let stamp = parameters.stamp;
        let profile = FrameProfile {
            frame_index: stats.frame_index,
            encode: stats.encode,
            draw_calls: stats.draw_calls,
            render_passes: stats.render_passes,
            upload_bytes: stats.upload_bytes,
        };
        let progress = window.progress.acquire(stamp);
        target.recorded(progress.clone());
        Ok(DrawnFrame { target, stamp, profile, progress })
    }

    #[cfg(target_os = "ios")]
    #[doc(hidden)]
    pub fn finish_previous_frame(&self) -> Result<(), crate::MetalError> {
        if let Some(window) = self.window.borrow_mut().as_mut()
            && !window.state.ready_for_frame()
        {
            window.state.wait_for_frame()?;
        }
        Ok(())
    }

    pub fn poll_completion(&self) {
        if let Ok(mut window) = self.window.try_borrow_mut()
            && let Some(window) = window.as_mut()
        {
            window.state.ready_for_frame();
        }
    }

    pub fn acquire(&self, color: OutputColor) -> DrawableAcquisition<MetalDrawableTarget> {
        self.acquire_with_transaction(color, false)
    }

    pub fn acquire_with_transaction(&self, color: OutputColor, transactional: bool) -> DrawableAcquisition<MetalDrawableTarget> {
        let layer = &self.layer;
        let Some(generation) = self.binding.generation() else { return DrawableAcquisition::Reconfigure };
        if generation.is_lost() {
            return DrawableAcquisition::Lost;
        }
        if layer.device().is_none() {
            return DrawableAcquisition::Reconfigure;
        }
        let size = layer.drawableSize();
        if self.suspended.get() || size.width == 0.0 || size.height == 0.0 {
            return DrawableAcquisition::Suspended;
        }
        let Some(drawable) = layer.nextDrawable() else { return DrawableAcquisition::Retry };
        self.acquire_display_update(drawable, color, transactional)
    }
}

pub(super) struct Window {
    generation: Arc<DeviceGeneration>,
    state: MetalFrameSession,
    progress: ProgressPool,
    drawable_residency: Option<SharedResidency>,
}

impl RenderDevice {
    pub fn set_memory_pressure(&self, pressure: MemoryPressure) {
        self.set_glyph_memory_pressure(pressure);
    }

    pub fn drain(&self, generation: &DeviceGeneration) {
        if generation.pending_submissions() != 0 {
            let _ = self.drain_queue();
        }
    }
}
