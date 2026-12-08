//! Borrow native handles only while installing a surface under its window owner.

use super::{
    CursorStyle, FrameClockActivity, NativeViewMounts, OsWindow, PendingNativeViews, Presentation, RenderDevice, RenderSurface,
    SurfaceChromeMetrics, SurfaceId, SurfaceSession,
};
use octara_core::model::interaction::input::Modifiers;
use std::sync::Arc;

impl SurfaceSession {
    pub fn new(
        id: SurfaceId,
        role: octara::module::SurfaceRole,
        mut os: Box<dyn OsWindow>,
        surface: RenderSurface,
        transparent: bool,
        color_space: octara_core::model::surface::surface::WindowColorSpace,
    ) -> Self {
        let requested_size = os.physical_size();
        let surface = surface.with_color_space(color_space);
        let hit_regions = super::hit_routing::HitRegions::install(os.as_mut());
        Self {
            id,
            role,
            native_mounts: NativeViewMounts::default(),
            text_inputs: Default::default(),
            pending_module_views: PendingNativeViews::default(),
            os,
            hit_regions,
            native_changes: Vec::new(),
            synchronized: None,
            presented: None,
            recent_presented: std::array::from_fn(|_| None),
            recent_cursor: 0,
            pointer: None,
            pointer_modifiers: Modifiers::empty(),
            file_drop: None,
            chrome: SurfaceChromeMetrics::default(),
            initial_fullscreen: false,
            request_cleanup: std::collections::HashMap::new(),
            surface,
            presentation: Presentation::default(),
            surface_info: None,
            requested_size,
            requested_extent: requested_size,
            pending_resize: false,
            live_resize: false,
            resize_draw: None,
            transparent,
            color_space,
            outlines: Default::default(),
            prepared: None,
            motion_at: None,
            motion_due: false,
            pointer_px: [-1.0, -1.0],
            pacing: Default::default(),
            next_wake_seq: 0,
            gpu_wake: None,
            clock_activity: FrameClockActivity::Paused,
            continuous_input: false,
            cursor: CursorStyle::Arrow,
            redraw_at: None,
            suspended: false,
        }
    }

    pub(super) fn replace_surface(&mut self, device: &Arc<RenderDevice>) -> Result<(), String> {
        let surface = create_render_surface(self.os.as_ref(), device)?.with_color_space(self.color_space);
        self.hit_regions = super::hit_routing::HitRegions::install(&mut *self.os);
        self.surface = surface;
        Ok(())
    }
}

pub(crate) fn create_render_surface(window: &dyn OsWindow, device: &Arc<RenderDevice>) -> Result<RenderSurface, String> {
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    {
        let (display, handle) = window.raw_handles()?;
        // SAFETY: The owner keeps the native handles alive until GPU work is drained.
        unsafe { device.create_surface_from_window(display, handle) }
    }
    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    {
        device.create_surface(create_physical_surface(window)?).map_err(|error| error.to_string())
    }
}

#[cfg(not(any(target_os = "macos", target_os = "ios")))]
pub(crate) fn create_physical_surface(window: &dyn OsWindow) -> Result<octara_render_vulkan::Surface, String> {
    let (display, handle) = window.raw_handles()?;
    // SAFETY: The shell installs the surface before the owner is released and drains GPU work on close.
    unsafe { octara_render_vulkan::Surface::new(display, handle) }.map_err(|error| error.to_string())
}
