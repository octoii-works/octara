//! Publishes playback metadata and routes system transport actions to the app.

use std::{any::Any, cell::Cell, future::pending, rc::Rc};

use crate::platform::lease::Restore;
#[cfg(all(
    feature = "platform",
    any(
        target_os = "macos",
        target_os = "ios",
        target_os = "linux",
        target_os = "windows",
        target_os = "android",
        all(target_arch = "wasm32", target_os = "unknown")
    )
))]
use octara::module::HostSurfaceKind;
use octara::module::{CallTicket, ModuleCall, ModuleCallCx, ModuleError, ModuleEvent, ModuleId, OctaraModule};

#[cfg(all(feature = "platform", target_os = "android"))]
mod android;
#[cfg(all(feature = "platform", any(target_os = "macos", target_os = "ios")))]
mod apple;
#[cfg(all(feature = "platform", target_os = "linux"))]
mod linux;
#[cfg(all(feature = "platform", target_arch = "wasm32", target_os = "unknown"))]
mod web;
#[cfg(all(feature = "platform", target_os = "windows"))]
mod windows;

pub const ID: ModuleId = ModuleId("octara.media_session");

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Playback {
    #[default]
    Stopped,
    Paused,
    Playing,
}

/// The application's reported media state. Times are in seconds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NowPlaying {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub playback: Playback,
    pub duration: Option<f64>,
    pub position: f64,
    pub next: bool,
    pub previous: bool,
}

impl NowPlaying {
    fn checked(self) -> Result<Self, ModuleError> {
        if !self.position.is_finite()
            || self.position < 0.0
            || self.duration.is_some_and(|duration| !duration.is_finite() || duration <= 0.0 || self.position > duration)
        {
            return Err(ModuleError::InvalidArgs("invalid media position or duration".into()));
        }
        Ok(self)
    }
}

/// Owns the system media session until cancellation or scope retirement.
/// Playback actions are reported as `Action` events during the lease.
pub struct Hold(pub NowPlaying);

impl ModuleCall for Hold {
    const MODULE: ModuleId = ID;
    const METHOD: &'static str = "hold";
    type Output = ();
}

/// Updates an active session. The application remains responsible for playback.
pub struct Update(pub NowPlaying);

impl ModuleCall for Update {
    const MODULE: ModuleId = ID;
    const METHOD: &'static str = "update";
    type Output = ();
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Play,
    Pause,
    Toggle,
    Stop,
    Next,
    Previous,
    SeekTo(f64),
    SeekBy(f64),
}

impl ModuleEvent for Action {
    const MODULE: ModuleId = ID;
    const EVENT: &'static str = "transport";
}

type Set = Box<dyn Fn(&NowPlaying) -> Result<(), ModuleError>>;

struct Backend {
    set: Set,
    _restore: Restore,
}

struct Active {
    status: NowPlaying,
    backend: Option<Backend>,
}

struct Session(Rc<Cell<Option<Active>>>);

pub fn module() -> impl OctaraModule {
    Session(Rc::default())
}

impl OctaraModule for Session {
    fn id(&self) -> ModuleId {
        ID
    }

    fn call(&mut self, ticket: CallTicket, request: Box<dyn Any>, cx: &mut ModuleCallCx<'_>) {
        let result = match request.downcast::<Hold>() {
            Ok(request) => request.0.checked().and_then(|status| self.hold(ticket, cx, status)),
            Err(request) => cx.downcast::<Update>(request).and_then(|request| {
                let result = request.0.checked().and_then(|status| self.update(status));
                cx.reply::<Update>(result)
            }),
        };
        if let Err(error) = result {
            let _ = cx.reply_erased(Err(error));
        }
    }
}

impl Session {
    fn hold(&self, ticket: CallTicket, cx: &mut ModuleCallCx<'_>, status: NowPlaying) -> Result<(), ModuleError> {
        if let Some(active) = self.0.take() {
            self.0.set(Some(active));
            return Err(ModuleError::Busy);
        }
        #[cfg(all(feature = "platform", target_os = "linux"))]
        if cx.host_kind() == HostSurfaceKind::Linux {
            return self.hold_linux(ticket, cx, status);
        }
        let backend = start(cx)?;
        (backend.set)(&status)?;
        self.0.set(Some(Active { status, backend: Some(backend) }));
        let release = self.release();
        cx.run_async::<Hold, _>(ticket, move |_| async move {
            let _release = release;
            pending().await
        })
    }

    fn release(&self) -> Restore {
        let active = self.0.clone();
        Restore::new(move || {
            let old = active.take();
            drop(old);
        })
    }

    fn update(&self, status: NowPlaying) -> Result<(), ModuleError> {
        let mut active = self.0.take().ok_or(ModuleError::Unavailable)?;
        let result = active.backend.as_ref().map_or(Ok(()), |backend| (backend.set)(&status));
        if result.is_ok() {
            active.status = status;
        }
        self.0.set(Some(active));
        result
    }

    #[cfg(all(feature = "platform", target_os = "linux"))]
    fn hold_linux(&self, ticket: CallTicket, cx: &mut ModuleCallCx<'_>, status: NowPlaying) -> Result<(), ModuleError> {
        use octara::module::WorkerQos;

        let dispatcher = cx.dispatcher();
        self.0.set(Some(Active { backend: None, status: status.clone() }));
        let active = self.0.clone();
        let release = self.release();
        cx.run_async::<Hold, _>(ticket, move |task| async move {
            let _release = release;
            let backend = task.work(WorkerQos::Utility, move || linux::connect(status, dispatcher)).await?.into_backend();
            let mut current = active.take().ok_or(ModuleError::Cancelled)?;
            (backend.set)(&current.status)?;
            current.backend = Some(backend);
            active.set(Some(current));
            pending().await
        })
    }
}

fn start(cx: &ModuleCallCx<'_>) -> Result<Backend, ModuleError> {
    match cx.host_kind() {
        #[cfg(all(feature = "platform", target_os = "ios"))]
        HostSurfaceKind::Ios => apple::start(cx.dispatcher()),
        #[cfg(all(feature = "platform", target_os = "macos"))]
        HostSurfaceKind::MacOs => apple::start(cx.dispatcher()),
        #[cfg(all(feature = "platform", target_arch = "wasm32", target_os = "unknown"))]
        HostSurfaceKind::Web => web::start(cx.dispatcher()),
        #[cfg(all(feature = "platform", target_os = "windows"))]
        HostSurfaceKind::Windows => windows::start(cx),
        #[cfg(all(feature = "platform", target_os = "android"))]
        HostSurfaceKind::Android => android::start(cx),
        _ => Err(ModuleError::Unavailable),
    }
}
