//! Platform services and window capabilities used by the shared event loop.

use crate::ShellConfig;
use octara::SurfaceOptions;
use octara::module::CallTicket;
use octara::module::{HostSurface, HostSurfaceKind};
use octara::runtime::{Input, SurfaceId};
use octara::tree::editor::{Composition, EditorSlot};
use octara_core::model::interaction::input::{CursorStyle, DragItem};
use octara_core::model::scene::geometry::{Rect, SurfaceViewport};
use octara_core::model::scene::identity::{EditorSessionId, FrameStamp, TargetGuard};
use octara_core::model::scene::paint::Image;
use octara_core::model::scene::text::TextGeometry;
use octara_core::model::surface::clipboard::{ClipboardItem, ClipboardKinds};
use octara_core::model::surface::effect::{HostError, PlatformService, TextActions};
use octara_core::model::surface::host::HostReply;
use octara_core::model::surface::host::capabilities::{HostCapabilities, HostControlMetrics};
use octara_core::model::surface::menu::Menu;
use octara_core::model::surface::modal::ModalRequest;
use octara_core::model::surface::surface::{StatusBarStyle, SurfaceChrome, SurfaceChromeMetrics, WindowMaterial};
use octara_core::model::surface::surface::{SurfaceGeometry, SurfaceGeometryRequest, TextHintingPreference, UserAttention, WindowLevel};
use octara_core::model::theme::{Color, ColorScheme};
use octara_render::OutputColor;
use octara_render::presentation::DrawablePresent;
use raw_window_handle::{RawDisplayHandle, RawWindowHandle};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

mod events;
pub use events::{FileDropPhase, HostWake, LoopState, PlatformEvent, PlatformKey, PlatformSender, PointerPhase, ShellDriver};

#[cfg(target_os = "android")]
pub(crate) mod android;
#[cfg(any(target_os = "macos", target_os = "ios"))]
mod apple_controls;
#[cfg(any(target_os = "macos", target_os = "ios"))]
mod apple_frame_clock;
#[cfg(any(target_os = "macos", target_os = "ios"))]
mod apple_materials;
#[cfg(any(target_os = "macos", target_os = "ios"))]
pub(crate) mod apple_media;
#[cfg(any(target_os = "macos", target_os = "ios"))]
mod apple_overlay;
#[cfg(any(target_os = "macos", target_os = "ios"))]
mod apple_preferences;
#[cfg(any(target_os = "macos", target_os = "ios"))]
pub(crate) mod apple_symbols;
#[cfg(any(target_os = "macos", target_os = "ios"))]
pub(crate) mod apple_transport;
#[cfg(target_os = "ios")]
mod ios;
#[cfg(target_os = "linux")]
pub(crate) mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(target_os = "macos", target_os = "ios"))]
mod scheduling;
#[cfg(any(target_os = "macos", target_os = "ios"))]
mod system_overlay_touch_gate;
#[cfg(target_os = "windows")]
pub(crate) mod windows;

#[cfg(target_os = "android")]
use android as platform;
#[cfg(target_os = "ios")]
use ios as platform;
#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(target_os = "linux")]
pub(crate) use linux::{activation, memory_pressure};
#[cfg(target_os = "macos")]
use macos as platform;
#[cfg(target_os = "windows")]
use windows as platform;

pub fn create_os_host() -> Box<dyn OsHost> {
    platform::create()
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
pub(crate) use octara_render_metal::MappedMetalFrame as MappedRenderFrame;
#[cfg(any(target_os = "macos", target_os = "ios"))]
pub use octara_render_metal::{MetalDrawableTarget as Drawable, RenderDevice, RenderSurface};
#[cfg(not(any(target_os = "macos", target_os = "ios")))]
pub(crate) use octara_render_vulkan::MappedVulkanFrame as MappedRenderFrame;
#[cfg(not(any(target_os = "macos", target_os = "ios")))]
pub use octara_render_vulkan::{RenderDevice, RenderSurface, VulkanDrawableTarget as Drawable};

pub type DrawableAcquisition = octara_render::presentation::DrawableAcquisition<Drawable>;

pub struct OsWindowContext<'a> {
    pub config: &'a ShellConfig,
    pub sender: PlatformSender,
    pub transparent: bool,
    pub container_parent: Option<octara::module::RawNativeSurface>,
}

pub struct HostEvent {
    pub window: SurfaceId,
    pub input: Input,
}

pub type WindowHostEvent = Input;
pub type RequestCleanup = Box<dyn FnOnce()>;
#[cfg(any(target_os = "macos", target_os = "ios"))]
pub type NativeHitTest = Box<dyn Fn(octara_core::model::scene::geometry::Point) -> bool>;

/// Current editor state is borrowed from the tree only for the duration of synchronization.
pub struct ActiveEditorView<'a> {
    pub session: EditorSessionId,
    pub document_rev: u64,
    pub value: &'a str,
    pub selection: (usize, usize),
    pub composition: Option<&'a Composition>,
    pub editor: &'a EditorSlot,
    pub multiline: bool,
    pub secure: bool,
    pub caret: Option<Rect>,
    pub geometry: Option<&'a TextGeometry>,
}

pub trait OsHost {
    fn run(self: Box<Self>, driver: Box<dyn ShellDriver>) -> Result<(), String>;
    fn wake(&self) -> HostWake;

    fn module_surface_kind(&self) -> HostSurfaceKind {
        platform::SURFACE_KIND
    }
    fn capabilities(&self) -> HostCapabilities {
        let surface = self.module_surface_kind();
        let mut capabilities = HostCapabilities::for_surface(surface);
        if matches!(surface, HostSurfaceKind::MacOs | HostSurfaceKind::Ios) {
            capabilities.native_popup_menu = true;
            capabilities.native_alert = true;
            capabilities.native_date_picker = true;
            capabilities.native_color_picker = true;
        }

        capabilities.native_sheet = matches!(surface, HostSurfaceKind::MacOs | HostSurfaceKind::Ios);
        capabilities.native_popover = matches!(surface, HostSurfaceKind::MacOs | HostSurfaceKind::Ios);
        capabilities.native_toolbar = surface == HostSurfaceKind::MacOs;
        capabilities.native_nav_bar = surface == HostSurfaceKind::Ios;
        capabilities.native_tab_bar = surface == HostSurfaceKind::Ios;
        capabilities.surface_materials = self.supports_surface_materials();
        capabilities.native_symbols = matches!(surface, HostSurfaceKind::MacOs | HostSurfaceKind::Ios | HostSurfaceKind::Linux);
        capabilities
    }

    fn register_native_controls(&self, _registry: &mut octara::module::NativeViewRegistry) -> Result<(), octara::module::ModuleError> {
        Ok(())
    }

    fn control_metrics(&self, text_scale: f32) -> HostControlMetrics {
        let scale = if text_scale.is_finite() { text_scale.max(1.0) } else { 1.0 };
        use octara_core::model::scene::geometry::Size;
        match self.module_surface_kind() {
            HostSurfaceKind::MacOs => HostControlMetrics {
                switch: Size::new(38.0, 22.0),
                slider_height: 24.0,
                slider_track_height: 4.0,
                slider_thumb: Size::new(16.0, 16.0),
                segmented_height: 24.0,
                spinner: Size::new(20.0, 20.0),
                progress_height: 8.0,
                button_height: 28.0,
                text_field_height: 28.0,
                checkbox: Size::new(16.0, 16.0),
                radio: Size::new(16.0, 16.0),
                ..Default::default()
            },
            HostSurfaceKind::Ios => HostControlMetrics {
                switch: Size::new(51.0, 31.0),
                slider_height: 31.0,
                slider_track_height: 4.0,
                slider_thumb: Size::new(28.0, 28.0),
                segmented_height: 32.0 * scale,
                spinner: Size::new(20.0, 20.0),
                progress_height: 4.0,
                button_height: 44.0 * scale,
                text_field_height: 44.0 * scale,
                navigation_bar_height: 44.0,
                tab_bar_height: 49.0,
                ..Default::default()
            },
            _ => HostControlMetrics::default(),
        }
    }

    fn take_launch_items(&mut self) -> (Vec<String>, Vec<PathBuf>) {
        (Vec::new(), Vec::new())
    }
    fn application_active(&self) -> Option<bool> {
        None
    }
    fn follows_window_focus(&self) -> bool {
        false
    }
    /// Whether the platform can attach new windows, such as when a mobile scene is connected.
    fn is_ready(&self) -> bool {
        true
    }
    fn color_scheme(&self) -> Option<ColorScheme> {
        None
    }
    fn accent_color(&self) -> Option<Color> {
        None
    }
    fn reduced_motion(&self) -> Option<bool> {
        None
    }
    fn reduced_transparency(&self) -> Option<bool> {
        None
    }
    fn locale(&self) -> Option<Arc<str>> {
        None
    }
    fn text_scale(&self) -> Option<f32> {
        None
    }
    fn high_contrast(&self) -> Option<bool> {
        None
    }
    fn bold_text(&self) -> Option<bool> {
        None
    }
    fn font_contrast(&self) -> Option<f32> {
        None
    }
    fn font_hinting(&self) -> Option<TextHintingPreference> {
        None
    }
    fn supports_surface_materials(&self) -> bool {
        false
    }

    fn report_error(&self, error: &str) {
        eprintln!("Octara: {error}");
    }
    fn prepare_surface(&mut self, _id: SurfaceId, _options: &SurfaceOptions) -> Result<bool, String> {
        Ok(true)
    }
    fn retire_surface(&mut self, _id: SurfaceId) {}
    fn create_window(&mut self, id: SurfaceId, options: &SurfaceOptions, context: OsWindowContext<'_>)
    -> Result<Box<dyn OsWindow>, String>;
    fn set_menus(&mut self, _menus: &[Menu]) {}
    fn set_app_badge(&mut self, _badge: Option<&str>) {}
    fn request_user_attention(&mut self, window: Option<&mut dyn OsWindow>, attention: UserAttention) {
        if let Some(window) = window {
            window.request_user_attention(attention);
        }
    }
    fn open_url(&mut self, _url: &str) {}
    fn read_clipboard(&mut self, _accept: ClipboardKinds) -> Option<Vec<ClipboardItem>> {
        None
    }
    fn write_clipboard(&mut self, _items: &[ClipboardItem]) -> Result<(), HostError> {
        Err(HostError::Unavailable)
    }
    fn write_clipboard_image(&mut self, _image: &Image) {}
    fn drain_platform_events(&mut self, _out: &mut Vec<HostEvent>) {}
    fn background_thread_setup(&self) -> Option<fn()> {
        None
    }
}

/// A native window owned by the host on the UI thread.
///
/// # Safety
///
/// Native objects returned by `raw_handles` and `host_surface` must stay valid on the UI
/// thread until the owner is dropped, including after `close`. GPU work may still hold a
/// surface made from these handles. A server-destroyed X11 window ID may become unusable
/// before drop; its display connection must still stay alive.
pub unsafe trait OsWindow {
    fn raw_handles(&self) -> Result<(RawDisplayHandle, RawWindowHandle), String>;
    fn update_surface_content_height(&mut self, _height: f32) {}

    fn host_surface(&self) -> HostSurface<'_>;

    fn native_view_surface(
        &mut self,
        _id: octara_core::model::scene::identity::NativeId,
        _kind: &str,
        _slot: octara_core::model::surface::native::NativeSlot,
    ) -> HostSurface<'_> {
        self.host_surface()
    }

    fn retire_native_overlay(&mut self, _id: octara_core::model::scene::identity::NativeId) {}

    fn stage_surface_materials(&mut self, _placements: &[octara_core::model::surface::material::MaterialPlacement]) -> bool {
        false
    }

    fn stage_native_overlays(&mut self, _placements: &[octara_core::model::surface::native::NativePlacement]) -> bool {
        false
    }
    fn physical_size(&self) -> [u32; 2];
    fn scale_factor(&self) -> f32;
    fn update_accessibility(&mut self, _runtime: &mut octara::runtime::AppRuntime) {}
    fn request_redraw(&mut self) {}
    fn pre_present_notify(&mut self, _stamp: FrameStamp) {}
    fn set_cursor(&mut self, _style: CursorStyle) {}
    #[cfg(target_os = "windows")]
    fn set_maximize_hit_region(&mut self, _region: Option<octara_core::model::scene::geometry::Rect>) {}
    fn set_transparent(&mut self, _transparent: bool) {}
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    fn set_native_hit_test(&mut self, _hit_test: NativeHitTest) {}
    fn is_focused(&self) -> bool {
        false
    }
    fn request_user_attention(&mut self, _attention: UserAttention) {}
    fn text_input(&mut self) -> &mut dyn WindowTextInput;
    fn send_request(&mut self, id: CallTicket, request: PlatformService) -> Option<RequestCleanup>;
    fn show_text_actions(&mut self, _id: CallTicket, _request: TextActions) -> Option<RequestCleanup> {
        None
    }
    fn modals(&mut self) -> Option<&mut dyn WindowModals> {
        None
    }
    fn presentation(&mut self) -> Option<&mut dyn SurfacePresenter> {
        None
    }
    fn scene(&mut self) -> Option<&mut dyn SurfaceScene> {
        None
    }
    fn chrome_host(&mut self) -> Option<&mut dyn WindowChromeHost> {
        None
    }

    fn configure_chrome(&mut self, _options: &SurfaceOptions) {}
    fn window_chrome(&mut self) -> SurfaceChromeMetrics {
        SurfaceChromeMetrics::default()
    }
    fn prepare_window_metrics(&mut self) {}

    fn in_live_resize(&self) -> bool {
        false
    }
    fn window_geometry(&mut self, viewport: SurfaceViewport) -> SurfaceGeometry {
        SurfaceGeometry { size: viewport.size, scale: viewport.scale, ..SurfaceGeometry::default() }
    }
    fn set_window_geometry(&mut self, _geometry: SurfaceGeometryRequest) {}
    fn apply_presentation(
        &mut self,
        _title: &str,
        _color_scheme: ColorScheme,
        _material: WindowMaterial,
        _status_bar: StatusBarStyle,
        _level: WindowLevel,
    ) {
    }
    fn focus(&mut self) {}
    #[cfg(target_os = "linux")]
    fn activate(&mut self, _token: Option<&str>) {
        self.focus();
    }
    fn minimize(&mut self) {}
    fn toggle_maximize(&mut self) {}
    fn start_window_drag(&mut self) {}
    fn start_drag_out(&mut self, _items: Vec<DragItem>) -> bool {
        false
    }
    fn show(&mut self) {}
    fn close(&mut self) {}
}

pub trait WindowTextInput {
    /// A native input method owns keys while it has marked text.
    fn is_composing(&self) -> bool {
        false
    }

    fn sync_text_input(&mut self, session: Option<&ActiveEditorView<'_>>);
    /// Give the native text system a key that Octara has not consumed.
    fn on_unhandled_key(&mut self, _event: &PlatformKey) -> bool {
        false
    }
    fn focused(&mut self, _active: bool) {}
    fn drain_text_input(&mut self, _out: &mut Vec<WindowHostEvent>) {}
    fn inspect_text_input(&self) -> serde_json::Value;
}

pub trait WindowChromeHost {
    fn apply_window_chrome(&mut self, chrome: &SurfaceChrome);
}

pub trait WindowModals {
    /// Returns the modal for host fallback when this backend cannot display it.
    fn present_modal(&mut self, id: CallTicket, modal: ModalRequest) -> Option<ModalRequest>;
    fn dismiss_modal(&mut self, id: CallTicket);
}

pub trait SurfaceScene {
    fn viewport(&self, viewport: SurfaceViewport) -> SurfaceViewport;
    fn keyboard_open(&self) -> bool;
    fn sync_back(&mut self, owner: Option<TargetGuard>);
    fn did_present(&mut self);
    fn set_suspended(&mut self, suspended: bool);
    fn drain_scene_events(&mut self, out: &mut Vec<WindowHostEvent>);
}

/// The predicted scanout time and current interval reported by the platform clock.
#[derive(Clone, Copy, Debug)]
pub struct FrameTick {
    pub target: Instant,
    pub interval: Duration,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FrameClockActivity {
    /// Stop issuing ticks immediately, for example when a window is suspended.
    Paused,
    /// Pause until the window publishes new work.
    Idle,
    /// Keep ticking at a low rate while motion is active.
    Low,
    /// Request the standard animation cadence.
    Standard,
    /// Request the screen's fastest available cadence.
    Interactive,
}

impl FrameClockActivity {
    pub(crate) fn cadence(self) -> octara_core::model::surface::frame_pacing::FrameCadence {
        use octara_core::model::surface::frame_pacing::FrameCadence;
        match self {
            Self::Paused | Self::Idle => FrameCadence::Idle,
            Self::Low => FrameCadence::Low,
            Self::Standard => FrameCadence::Standard,
            Self::Interactive => FrameCadence::Interactive,
        }
    }
}

pub trait SurfacePresenter {
    fn externally_paced(&self) -> bool;
    fn set_frame_clock_activity(&mut self, activity: FrameClockActivity);
    fn surface_will_reconfigure(&mut self) -> bool;
    /// Physical drawable storage may cover a larger area than the current viewport.
    fn drawable_extent(&self, viewport: [u32; 2], _previous: [u32; 2], _ending_resize: bool) -> [u32; 2] {
        viewport
    }
    fn set_transactional_presentation(&mut self, _native_rev: u64, _transactional: bool, _resizing: bool) {}
    #[cfg(target_os = "linux")]
    fn update_native_input(&mut self, _size: octara_core::model::scene::geometry::Size, _hits: &octara_pipeline::HitWorld) {}
    fn reset_surface_pacing(&mut self) {}
    fn end_frame_tick(&mut self) {}
    fn try_acquire_drawable(&mut self, surface: &RenderSurface, color: OutputColor, display_target: Option<Instant>)
    -> DrawableAcquisition;

    /// Present the drawable and commit native view placements for its revision.
    /// Backends with a platform transaction call the callback inside that transaction.
    fn present_with_native_views(
        &mut self,
        drawable: Drawable,
        _native_rev: u64,
        commit_native_views: &mut dyn FnMut(),
    ) -> Result<DrawablePresent, String> {
        let presented = drawable.present()?;
        if presented.is_presented() {
            commit_native_views();
        }
        Ok(presented)
    }
}

pub fn reply(sender: &PlatformSender, window: SurfaceId, reply: HostReply) {
    sender.send_event(PlatformEvent::HostReply { window, reply });
}

pub fn complete_effect(
    sender: &PlatformSender,
    window: SurfaceId,
    ticket: CallTicket,
    result: impl Into<octara::module::HostEffectResult>,
) {
    sender.send_event(PlatformEvent::EffectCompleted { window, ticket, result: result.into() });
}
