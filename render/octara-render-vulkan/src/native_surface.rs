//! Native Vulkan swapchain lifetime and timeline completion.

use crate::frame::{FrameRenderer, FrameSource, MappedFramePool, MappedVulkanFrame, MappedVulkanFrameWriter, RenderTarget};
use crate::{RenderDevice, Submission, Surface, VulkanError, surface::AcquiredImage};
use octara_core::model::{inspect::memory::MemoryPressure, surface::surface::WindowColorSpace};
use octara_render::{
    OutputColor,
    frame::{
        assets::{DeviceAssets, FrameAssets, FrameReservation, GpuCompletionToken},
        view::FrameView,
    },
};
use octara_render::{
    device::{DeviceGeneration, Submission as SubmissionLease, SurfaceBinding},
    presentation::{
        DrawableAcquisition, DrawablePresent, DrawnFrame, FrameParameters, FrameProfile, FrameProgress, GpuError, ProgressPool,
    },
};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

/// A native swapchain and its independent frame slots on a shared Vulkan device.
/// Surfaces on the same device use the same `DeviceGeneration` for frame notifications.
#[derive(Clone)]
pub struct RenderSurface {
    frame_window: Rc<RefCell<Option<FrameWindow>>>,
    mapped: MappedFramePool,
    surface: Rc<Surface>,
    binding: Rc<SurfaceBinding<RenderDevice>>,
    color_space: WindowColorSpace,
}

pub struct VulkanDrawableTarget {
    image: AcquiredImage,
    color: OutputColor,
    generation: Arc<DeviceGeneration>,
    reservation: Option<(FrameReservation, DeviceAssets)>,
}

struct FrameWindow {
    state: FrameRenderer,
    progress: ProgressPool,
    flight: Option<Flight>,
}

impl Drop for FrameWindow {
    fn drop(&mut self) {
        if let Some(flight) = self.flight.take() {
            let result = flight.completion.wait();
            if result.as_ref().is_err_and(|error| error.device_lost()) {
                flight.generation.mark_lost();
            }
            flight.finish(result.is_ok());
        }
    }
}

struct Flight {
    completion: Submission,
    progress: FrameProgress,
    generation: Arc<DeviceGeneration>,
    _submission: SubmissionLease,
    assets: Option<(DeviceAssets, GpuCompletionToken)>,
}

impl Flight {
    fn finish(self, success: bool) {
        if let Some((assets, token)) = self.assets {
            assets.complete(token, success);
        }
        if success {
            self.progress.complete(None);
        }
    }
}

impl RenderDevice {
    /// Binds a native target to this device. The swapchain is allocated on configure.
    /// The device must have been selected for presentation with `Self::for_frame_surface`.
    pub fn create_surface(self: &Arc<Self>, surface: Surface) -> Result<RenderSurface, VulkanError> {
        if !surface.can_present(self) {
            return Err(VulkanError::Invalid("the device queue cannot present this Vulkan surface"));
        }
        Ok(RenderSurface {
            surface: Rc::new(surface),
            binding: Rc::new(SurfaceBinding::new(self.clone())),
            color_space: WindowColorSpace::default(),
            frame_window: Rc::default(),
            mapped: MappedFramePool::default(),
        })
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

    pub fn physical_surface(&self) -> &Surface {
        &self.surface
    }

    pub fn configure(&self, generation: &Arc<DeviceGeneration>, size: [u32; 2], transparent: bool) -> Result<Option<OutputColor>, String> {
        match self.surface.configure(self.render_device(), size, transparent, self.color_space) {
            Ok(color) => {
                if self.binding.configured(generation) {
                    self.frame_window.take();
                    self.mapped.reset();
                }
                Ok(Some(color))
            }
            Err(VulkanError::OutOfDate) => Ok(None),
            Err(error) => Err(error.to_string()),
        }
    }

    pub fn set_surface_memory_pressure(&self, pressure: octara_core::model::inspect::memory::MemoryPressure) {
        if pressure == MemoryPressure::Critical {
            self.mapped.trim();
        }
        if let Ok(mut slot) = self.frame_window.try_borrow_mut()
            && let Some(window) = slot.as_mut()
        {
            window.state.set_memory_pressure(pressure);
        }
    }

    pub fn poll_completion(&self) {
        if let Ok(mut slot) = self.frame_window.try_borrow_mut()
            && let Some(window) = slot.as_mut()
            && let Some(flight) = &window.flight
        {
            match flight.completion.completion_status() {
                Ok(true) => {
                    window.flight.take().expect("completed Vulkan frame").finish(true);
                    let _ = window.state.retire_completed();
                }
                Err(error) if error.device_lost() => {
                    flight.generation.mark_lost();
                    window.flight.take().expect("failed Vulkan frame").finish(false);
                }
                _ => {}
            }
        }
    }

    pub fn acquire(&self, color: OutputColor) -> DrawableAcquisition<VulkanDrawableTarget> {
        self.poll_completion();
        let Some(generation) = self.binding.generation() else { return DrawableAcquisition::Reconfigure };
        if generation.is_lost() {
            return DrawableAcquisition::Lost;
        }
        if self.frame_window.borrow().as_ref().is_some_and(|window| window.flight.is_some()) {
            return DrawableAcquisition::Retry;
        }
        match self.surface.acquire() {
            Ok(Some(image)) => DrawableAcquisition::Ready(VulkanDrawableTarget { image, color, generation, reservation: None }),
            Ok(None) => DrawableAcquisition::Retry,
            Err(VulkanError::OutOfDate) => DrawableAcquisition::Reconfigure,
            Err(error) => {
                if error.device_lost() {
                    self.render_device().mark_lost();
                    generation.mark_lost();
                }
                DrawableAcquisition::Lost
            }
        }
    }
}

impl RenderSurface {
    /// Records and queues a sealed frame for the acquired native drawable.
    pub fn draw_frame(
        &self,
        generation: &Arc<DeviceGeneration>,
        target: VulkanDrawableTarget,
        view: FrameView<'_>,
        assets: &FrameAssets,
        parameters: FrameParameters,
    ) -> Result<DrawnFrame<VulkanDrawableTarget>, GpuError> {
        self.draw_source(generation, target, FrameSource::Staged(view), assets, parameters)
    }

    /// Leases a second slot so CPU paint can run while a submitted frame retires.
    pub fn mapped_writer(
        &self,
        generation: &DeviceGeneration,
        viewport_px: [f32; 2],
        scale: f32,
    ) -> Result<MappedVulkanFrameWriter, GpuError> {
        let context = self.render_device();
        if !self.binding.is_current(generation) || !context.supports_mapped_frames() {
            return Err(GpuError::Unavailable);
        }
        self.mapped.writer(context, generation.number(), viewport_px, scale).map_err(|error| match error {
            VulkanError::Unsupported(_)
            | VulkanError::Driver(ash::vk::Result::ERROR_OUT_OF_HOST_MEMORY | ash::vk::Result::ERROR_OUT_OF_DEVICE_MEMORY) => {
                GpuError::Unavailable
            }
            error if error.device_lost() => {
                context.mark_lost();
                generation.mark_lost();
                GpuError::Unavailable
            }
            error => encode_error(error),
        })
    }

    /// Submits a sealed mapped slot. Ownership remains with Vulkan through GPU completion.
    pub fn draw_mapped_frame(
        &self,
        generation: &Arc<DeviceGeneration>,
        target: VulkanDrawableTarget,
        frame: MappedVulkanFrame,
        assets: &FrameAssets,
        parameters: FrameParameters,
    ) -> Result<DrawnFrame<VulkanDrawableTarget>, GpuError> {
        if !self.mapped.owns(&frame) {
            return Err(GpuError::Unavailable);
        }
        self.draw_source(generation, target, FrameSource::Mapped(frame), assets, parameters)
    }

    fn draw_source(
        &self,
        generation: &Arc<DeviceGeneration>,
        mut target: VulkanDrawableTarget,
        source: FrameSource<'_>,
        assets: &FrameAssets,
        parameters: FrameParameters,
    ) -> Result<DrawnFrame<VulkanDrawableTarget>, GpuError> {
        if !self.binding.is_current(generation) || !Arc::ptr_eq(generation, &target.generation) {
            return Err(GpuError::Unavailable);
        }
        let context = self.render_device();
        if !target.image.belongs_to(&self.surface) || !Arc::ptr_eq(context, target.image.context()) {
            return Err(GpuError::Encode("the drawable is no longer current on this Vulkan device and surface".into()));
        }
        match &target.reservation {
            Some((reservation, owner))
                if reservation.device_generation() == generation.number()
                    && owner.owns(reservation)
                    && reservation.owns_assets(assets)
                    && context.current_frame_assets().is_some_and(|policy| policy.owns(reservation)) => {}
            None if assets.device_generation().is_none() => {}
            _ => return Err(GpuError::Encode("the frame reservation does not belong to this Vulkan device and asset table".into())),
        }
        self.poll_completion();
        let mut slot = self.frame_window.borrow_mut();
        if slot.is_none() {
            *slot = Some(FrameWindow {
                state: FrameRenderer::new(context.clone()).map_err(encode_error)?,
                progress: ProgressPool::default(),
                flight: None,
            });
        }
        let window = slot.as_mut().expect("the Vulkan frame window is installed");
        if window.flight.is_some() {
            return Err(GpuError::Busy);
        }
        let (image, view_image, extent, format) = target.image.target();
        let framebuffer = RenderTarget {
            image,
            view: view_image,
            extent,
            format,
            color: target.color,
            present: Some(target.image.sync().map_err(encode_error)?),
            copy: None,
        };
        let clear = if target.image.is_transparent() { [0.0; 4] } else { [0.0, 0.0, 0.0, 1.0] };
        let submitted = window.state.submit(&framebuffer, source, assets, clear).map_err(|error| {
            if error.device_lost() {
                generation.mark_lost();
                GpuError::Unavailable
            } else {
                encode_error(error)
            }
        })?;
        target.image.submitted(submitted.submission.clone());
        let progress = window.progress.acquire(parameters.stamp);
        window.flight = Some(Flight {
            completion: submitted.submission,
            progress: progress.clone(),
            generation: generation.clone(),
            _submission: generation.begin_submission(),
            assets: None,
        });
        if let Some((reservation, assets)) = target.reservation.take() {
            let flight = window.flight.as_mut().expect("the Vulkan frame is submitted");
            let token = GpuCompletionToken { device_gen: generation.number(), submission: flight.completion.epoch() };
            reservation.commit(token).map_err(|error| GpuError::Encode(error.to_string()))?;
            flight.assets = Some((assets, token));
        }
        let profile = FrameProfile {
            frame_index: submitted.index,
            encode: submitted.encode,
            draw_calls: submitted.draws,
            render_passes: submitted.render_passes,
            upload_bytes: submitted.upload_bytes,
        };
        Ok(DrawnFrame { target, stamp: parameters.stamp, profile, progress })
    }
}

impl RenderDevice {
    pub fn set_memory_pressure(&self, pressure: MemoryPressure) {
        let policy = self.current_frame_assets();
        if let Some(assets) = &policy {
            assets.set_memory_pressure(pressure);
        }
        if pressure != MemoryPressure::Normal {
            self.physical_frames.lock().expect("Vulkan physical frame assets").trim_under_pressure(policy.as_ref());
        }
    }

    pub fn drain(&self, generation: &DeviceGeneration) {
        if generation.is_lost() {
            self.mark_lost();
        }
        let _ = self.wait_idle();
    }
}

impl VulkanDrawableTarget {
    /// Keeps rollback ownership until the frame reaches the Vulkan queue.
    pub fn set_frame_reservation(&mut self, reservation: FrameReservation, assets: DeviceAssets) {
        self.reservation = Some((reservation, assets));
    }

    pub fn present(self) -> Result<DrawablePresent, String> {
        match self.image.present() {
            Ok(false) => Ok(DrawablePresent::Presented),
            Ok(true) => Ok(DrawablePresent::PresentedSuboptimal),
            Err(VulkanError::OutOfDate) => Ok(DrawablePresent::Reconfigure),
            Err(error) => {
                if error.device_lost() {
                    self.generation.mark_lost();
                }
                Err(error.to_string())
            }
        }
    }

    pub fn suboptimal(&self) -> bool {
        self.image.suboptimal()
    }
}

fn encode_error(error: VulkanError) -> GpuError {
    match error {
        VulkanError::Busy => GpuError::Busy,
        error => GpuError::Encode(error.to_string()),
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests;
