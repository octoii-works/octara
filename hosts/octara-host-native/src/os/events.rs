use super::{FrameTick, OsHost};
use octara::module::{CallTicket, HostEffectResult, HostLifecycleEvent};
use octara::runtime::SurfaceId;
use octara_core::model::interaction::input::{Button, EditorEvent, InteractionEvent, KeyEvent, Modifiers, PointerId, PointerKind};
use octara_core::model::scene::geometry::Point;
use octara_core::model::scene::identity::FrameStamp;
use octara_core::model::surface::host::HostReply;
use octara_core::model::surface::system::SystemEvent;
use octara_core::model::theme::ColorScheme;
use octara_render::device::DeviceNotice;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

/// Wakes the UI event loop from a worker.
pub type HostWake = Arc<dyn Fn() + Send + Sync>;

/// Sends data to the host's main-thread event queue and wakes it.
#[derive(Clone)]
pub struct PlatformSender(Arc<dyn Fn(PlatformEvent) + Send + Sync>);

impl PlatformSender {
    pub fn new(send: impl Fn(PlatformEvent) + Send + Sync + 'static) -> Self {
        Self(Arc::new(send))
    }

    pub fn send_event(&self, event: PlatformEvent) {
        (self.0)(event);
    }

    pub fn wake(&self) -> HostWake {
        let sender = self.clone();
        Arc::new(move || sender.send_event(PlatformEvent::UserWake))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PointerPhase {
    Started,
    Moved,
    Ended,
    Cancelled,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FileDropPhase {
    Entered,
    Left,
    Dropped,
}

/// A native key press. Dead keys can be offered to the input method without a logical key.
pub struct PlatformKey {
    pub event: Option<KeyEvent>,
    pub text: Option<String>,
}

/// Input and lifecycle notifications translated by the native event loop.
/// Positions and wheel deltas are in logical window coordinates.
pub enum PlatformEvent {
    Launched,
    Resumed,
    Suspended,
    WillTerminate,
    UserWake,
    GlyphOutlinesReady {
        window: SurfaceId,
        device_generation: u64,
        surface_generation: u64,
        request_seq: u64,
    },
    PlatformReady,
    Lifecycle(HostLifecycleEvent),
    System(SystemEvent),
    #[cfg(target_os = "linux")]
    InstanceActivation,
    WindowCloseRequested(SurfaceId),
    WindowDestroyed(SurfaceId),
    #[cfg(target_os = "android")]
    WindowSurfaceUnavailable(SurfaceId),
    WindowResized(SurfaceId),
    #[cfg(target_os = "ios")]
    WindowLayout(SurfaceId),
    WindowMoved(SurfaceId),
    WindowFocused {
        window: SurfaceId,
        active: bool,
    },
    WindowRedrawRequested(SurfaceId),
    CursorMoved {
        window: SurfaceId,
        position: Point,
        modifiers: Modifiers,
        timestamp: Option<Instant>,
    },
    CursorLeft(SurfaceId),
    Pointer {
        window: SurfaceId,
        phase: PointerPhase,
        position: Option<Point>,
        id: PointerId,
        kind: PointerKind,
        button: Button,
        modifiers: Modifiers,
        timestamp: Option<Instant>,
    },
    Key {
        window: SurfaceId,
        event: PlatformKey,
    },
    Editor {
        window: SurfaceId,
        event: EditorEvent,
    },
    Interaction {
        window: SurfaceId,
        event: InteractionEvent,
        timestamp: Option<Instant>,
    },
    FileDrop {
        window: SurfaceId,
        phase: FileDropPhase,
        position: Option<Point>,
        paths: Vec<PathBuf>,
    },
    HostReply {
        window: SurfaceId,
        reply: HostReply,
    },
    EffectCompleted {
        window: SurfaceId,
        ticket: CallTicket,
        result: HostEffectResult,
    },
    WindowScanout {
        window: SurfaceId,
        stamp: FrameStamp,
        timestamp_ns: Option<u64>,
    },
    FrameClockTick {
        window: SurfaceId,
        tick: FrameTick,
    },
    Frame {
        window: SurfaceId,
        target: Instant,
    },
    RefreshViewport {
        window: SurfaceId,
    },
    RefreshSystemPreferences,
    SystemPreferencesChanged {
        color_scheme: Option<ColorScheme>,
        reduced_motion: Option<bool>,
        text_scale: Option<f32>,
        high_contrast: Option<bool>,
        font_contrast: Option<f32>,
        font_hinting: Option<octara_core::model::surface::surface::TextHintingPreference>,
    },
    Device {
        generation: u64,
        notice: DeviceNotice,
    },
}

/// Scheduling instructions after draining the platform event batch.
pub struct LoopState {
    pub exit: bool,
    pub deadline: Option<Instant>,
}

/// The platform loop invokes these callbacks serially on the UI thread.
pub trait ShellDriver {
    fn start(&mut self, host: &mut dyn OsHost, sender: PlatformSender) -> Result<(), String>;
    /// Returns whether a synchronously delivered input was handled.
    fn event(&mut self, host: &mut dyn OsHost, event: PlatformEvent) -> Result<bool, String>;
    fn idle(&mut self, host: &mut dyn OsHost) -> Result<LoopState, String>;
    fn shutdown(&mut self, host: &mut dyn OsHost) -> Result<(), String>;
}
