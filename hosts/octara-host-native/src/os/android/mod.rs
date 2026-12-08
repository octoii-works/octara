//! Android Activity windowing. The Activity's Looper owns all shell and window state.

mod editor;
mod jni_bridge;
mod modals;
mod sheets;
mod window;

use jni::JavaVM;
use jni::objects::{GlobalRef, JObject, JValue};
pub(crate) use jni_bridge::AndroidSymbols;
pub use jni_bridge::{SymbolProvider, register_app};
use octara::SurfaceOptions;
use octara::module::{HostSurfaceKind, ModuleError, NativeViewRegistry};
use octara::runtime::SurfaceId;
use octara_core::model::scene::geometry::{Edges, Rect, SurfaceViewport};
use octara_core::model::surface::host::capabilities::{HostCapabilities, HostControlMetrics};
use octara_core::model::theme::{Color, ColorScheme};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::ffi::{CString, c_char, c_int};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::sync::{Arc, mpsc};
use std::time::Instant;

use super::{HostWake, OsHost, OsWindow, OsWindowContext, PlatformEvent, PlatformSender, ShellDriver};

pub(super) const SURFACE_KIND: HostSurfaceKind = HostSurfaceKind::Android;

struct Activity {
    vm: JavaVM,
    object: GlobalRef,
    root: GlobalRef,
}

#[link(name = "log")]
unsafe extern "C" {
    fn __android_log_write(priority: c_int, tag: *const c_char, text: *const c_char) -> c_int;
}

fn log_error(error: &str) {
    if let Ok(error) = CString::new(error) {
        // SAFETY: Both strings are NUL-terminated and stay live through the call.
        unsafe { __android_log_write(6, c"Octara".as_ptr(), error.as_ptr()) };
    }
}

impl Activity {
    fn call(&self, name: &str, signature: &str, args: &[JValue<'_, '_>]) {
        if let Ok(mut env) = self.vm.attach_current_thread()
            && let Err(error) = env.call_method(self.object.as_obj(), name, signature, args)
        {
            log_error(&format!("Android {name}: {error}"));
            let _ = env.exception_describe();
            let _ = env.exception_clear();
        }
    }

    fn show_error(&self, error: &str) {
        log_error(error);
        if let Ok(env) = self.vm.attach_current_thread()
            && let Ok(message) = env.new_string(error)
        {
            let message = env.auto_local(JObject::from(message));
            self.call("showHostError", "(Ljava/lang/String;)V", &[JValue::Object(&message)]);
        }
    }

    fn schedule(&self, deadline: Instant) {
        let millis = deadline.saturating_duration_since(Instant::now()).as_millis().min(i64::MAX as u128) as i64;
        self.call("scheduleOctaraPump", "(J)V", &[JValue::Long(millis)]);
    }
}

thread_local! {
    static STARTING: RefCell<Option<Arc<Activity>>> = const { RefCell::new(None) };
    static RUNNING: RefCell<Option<RunState>> = const { RefCell::new(None) };
}

pub(super) fn create() -> Box<dyn OsHost> {
    let activity = STARTING.with(|entry| entry.borrow_mut().take());
    Box::new(AndroidHost::new(activity))
}

struct AndroidHost {
    activity: Option<Arc<Activity>>,
    window: Rc<window::WindowState>,
    sheets: BTreeMap<SurfaceId, Rc<window::WindowState>>,
    next_sheet: i64,
    active: bool,
    scheme: Option<ColorScheme>,
    accent: Option<Color>,
    text_scale: Option<f32>,
}

impl AndroidHost {
    fn new(activity: Option<Arc<Activity>>) -> Self {
        Self {
            activity,
            window: Rc::new(window::WindowState::default()),
            sheets: BTreeMap::new(),
            next_sheet: 0,
            active: false,
            scheme: None,
            accent: None,
            text_scale: None,
        }
    }
}

impl OsHost for AndroidHost {
    fn run(mut self: Box<Self>, mut driver: Box<dyn ShellDriver>) -> Result<(), String> {
        let activity = self.activity.clone().ok_or("Launch Octara through dev.octara.host.OctaraActivity")?;
        let (send, receiver) = mpsc::channel();
        let wake = activity.clone();
        let sender = PlatformSender::new(move |event| {
            if send.send(event).is_ok() {
                wake.schedule(Instant::now());
            }
        });
        driver.start(&mut *self, sender.clone())?;
        self.window.sender.replace(Some(sender));
        RUNNING.with(|state| state.replace(Some(RunState { host: self, driver, receiver, failed: false })));
        activity.schedule(Instant::now());
        Ok(())
    }

    fn wake(&self) -> HostWake {
        let activity = self.activity.clone();
        Arc::new(move || {
            if let Some(activity) = &activity {
                activity.schedule(Instant::now());
            }
        })
    }

    fn capabilities(&self) -> HostCapabilities {
        HostCapabilities {
            native_alert: true,
            native_date_picker: true,
            native_sheet: true,
            native_symbols: jni_bridge::has_symbol_provider(),
            ..HostCapabilities::for_surface(SURFACE_KIND)
        }
    }

    fn register_native_controls(&self, registry: &mut NativeViewRegistry) -> Result<(), ModuleError> {
        editor::register(registry)
    }

    fn control_metrics(&self, text_scale: f32) -> HostControlMetrics {
        HostControlMetrics { text_field_height: 48.0 * text_scale.max(1.0), ..Default::default() }
    }

    fn application_active(&self) -> Option<bool> {
        Some(self.active)
    }

    fn is_ready(&self) -> bool {
        self.window.geometry.get().is_some()
    }

    fn color_scheme(&self) -> Option<ColorScheme> {
        self.scheme
    }

    fn accent_color(&self) -> Option<Color> {
        self.accent
    }

    fn text_scale(&self) -> Option<f32> {
        self.text_scale
    }

    fn prepare_surface(&mut self, id: SurfaceId, options: &SurfaceOptions) -> Result<bool, String> {
        if let octara::SurfaceKind::Sheet { parent, spec } = &options.kind {
            return self.prepare_sheet(id, *parent, spec, options.viewport.size.height);
        }
        Ok(true)
    }

    fn retire_surface(&mut self, id: SurfaceId) {
        if let Some(sheet) = self.sheets.remove(&id)
            && let Some(activity) = &self.activity
        {
            activity.call("closeOctaraSheet", "(J)V", &[JValue::Long(sheet.peer)]);
        }
    }

    fn create_window(&mut self, id: SurfaceId, _: &SurfaceOptions, context: OsWindowContext<'_>) -> Result<Box<dyn OsWindow>, String> {
        let window = self.sheets.get(&id).unwrap_or(&self.window);
        if window.id.get().is_some_and(|active| active != id) {
            return Err("An Android Activity owns one Octara window".into());
        }
        let activity = self.activity.clone().ok_or("Android Activity is unavailable")?;
        let surface = window.surface.borrow().clone().ok_or("Android Surface is unavailable")?;
        window.id.set(Some(id));
        window.sender.replace(Some(context.sender));
        Ok(Box::new(window::AndroidWindow::new(activity, window.clone(), surface)))
    }
}

struct RunState {
    host: Box<AndroidHost>,
    driver: Box<dyn ShellDriver>,
    receiver: mpsc::Receiver<PlatformEvent>,
    failed: bool,
}

impl RunState {
    fn event(&mut self, event: PlatformEvent) -> Result<(), String> {
        self.driver.event(&mut *self.host, event).map(|_| ())
    }

    fn with_window(&mut self, event: impl FnOnce(SurfaceId) -> PlatformEvent) -> Result<(), String> {
        if let Some(id) = self.host.window.id.get() {
            self.event(event(id))?;
        }
        Ok(())
    }

    fn pump(&mut self) -> Result<bool, String> {
        for _ in 0..256 {
            let Ok(event) = self.receiver.try_recv() else { break };
            self.event(event)?;
        }
        let result = self.driver.idle(&mut *self.host)?;
        if let Some(deadline) = result.deadline {
            self.host.activity.as_ref().expect("running Activity").schedule(deadline);
        }
        Ok(result.exit)
    }
}

fn with_running(run: impl FnOnce(&mut RunState) -> Result<(), String>) {
    RUNNING.with(|state| {
        if let Ok(mut state) = state.try_borrow_mut()
            && let Some(state) = state.as_mut()
            && !state.failed
            && let Err(error) = catch_unwind(AssertUnwindSafe(|| run(state))).unwrap_or_else(|panic| {
                Err(panic
                    .downcast_ref::<String>()
                    .map(String::as_str)
                    .or_else(|| panic.downcast_ref::<&str>().copied())
                    .unwrap_or("The Android event loop panicked")
                    .to_owned())
            })
        {
            state.failed = true;
            state.host.window.geometry.set(None);
            if let Err(shutdown) = state.driver.shutdown(&mut *state.host) {
                log_error(&format!("Android shutdown: {shutdown}"));
            }
            state.host.window.surface.borrow_mut().take();
            state.host.activity.as_ref().expect("running Activity").show_error(&error);
        }
    });
}

#[derive(Default)]
struct Scene {
    insets: Cell<Edges>,
    keyboard: Cell<f32>,
}

impl Scene {
    fn viewport(&self, mut viewport: SurfaceViewport) -> SurfaceViewport {
        let Edges { top, right, bottom, left } = self.insets.get();
        viewport.safe_area =
            Some(Rect::new(left, top, (viewport.size.width - left - right).max(0.0), (viewport.size.height - top - bottom).max(0.0)));
        viewport.keyboard_inset = self.keyboard.get();
        viewport
    }
}
