use super::{Activity, RUNNING, STARTING, log_error, modals, window, with_running};
use crate::os::{PlatformEvent, PointerPhase};
use jni::objects::{JClass, JObject, JString};
use jni::sys::{JNI_ERR, JNI_VERSION_1_6, jboolean, jint, jlong, jobject};
use jni::{JNIEnv, JavaVM, NativeMethod};
use octara::AppDefinition;
use octara::module::CallTicket;
use octara_core::model::interaction::input::{BackPhase, Button, InteractionEvent, Modifiers, PointerId, PointerKind};
use octara_core::model::scene::geometry::{Edges, Point};
use octara_core::model::scene::paint::{SymbolIcon, VectorIcon};
use octara_core::model::theme::{Color, ColorScheme};
use octara_pipeline::{ResolvedSymbol, SymbolResolver};
use std::ffi::c_void;
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};

static FACTORY: OnceLock<fn() -> AppDefinition> = OnceLock::new();
static SYMBOLS: OnceLock<&'static dyn SymbolProvider> = OnceLock::new();

/// Supplies app-selected Android vector symbols by stable key.
pub trait SymbolProvider: Send + Sync {
    fn symbol(&self, key: &str, options: &SymbolIcon) -> Option<VectorIcon>;
}

pub(super) fn has_symbol_provider() -> bool {
    SYMBOLS.get().is_some()
}

pub(crate) struct AndroidSymbols;

impl SymbolResolver for AndroidSymbols {
    fn surface(&self) -> octara::module::HostSurfaceKind {
        super::SURFACE_KIND
    }

    fn resolve(&self, symbol: &SymbolIcon, _: f32, _: f32) -> Option<ResolvedSymbol> {
        let key = symbol.android.as_deref()?;
        SYMBOLS.get()?.symbol(key, symbol).map(ResolvedSymbol::Vector)
    }
}

/// Registers the Activity callbacks from the consuming app's JNI_OnLoad.
///
/// # Safety
/// `vm` must be the live Android JavaVM provided to this library's JNI_OnLoad.
pub unsafe fn register_app(
    vm: *mut jni::sys::JavaVM,
    factory: fn() -> AppDefinition,
    symbols: Option<&'static dyn SymbolProvider>,
) -> jint {
    // SAFETY: The caller passes the Android-owned JNI invocation table.
    let Ok(vm) = (unsafe { JavaVM::from_raw(vm) }) else { return JNI_ERR };
    let Ok(mut env) = vm.get_env() else { return JNI_ERR };
    let methods = [
        method("nativeStart", "(Landroid/view/View;)V", start as *mut c_void),
        method("nativePump", "()V", pump as *mut c_void),
        method("nativeSurface", "(JLandroid/view/Surface;Landroid/view/View;IIF)V", surface as *mut c_void),
        method("nativeInsets", "(JIIIIIF)V", insets as *mut c_void),
        method("nativePointer", "(JIIFF)V", pointer as *mut c_void),
        method("nativeSheetDismissed", "(J)V", sheet_dismissed as *mut c_void),
        method("nativeBack", "(IF)V", back as *mut c_void),
        method("nativeAppearance", "(ZFI)V", appearance as *mut c_void),
        method("nativeActive", "(Z)V", active as *mut c_void),
        method("nativeEditorText", "(JLjava/lang/String;)V", editor_text as *mut c_void),
        method("nativeEditorFocus", "(JZ)V", editor_focus as *mut c_void),
        method("nativeEditorSubmit", "(J)V", editor_submit as *mut c_void),
        method("nativeModalResult", "(JJZ)V", modal_result as *mut c_void),
        method("nativeStop", "()V", stop as *mut c_void),
    ];
    if env.register_native_methods("dev/octara/host/OctaraActivity", &methods).is_err()
        || env
            .register_native_methods("dev/octara/host/OctaraScreenCapture", &[method("captured", "()V", screenshot_taken as *mut c_void)])
            .is_err()
        || FACTORY.set(factory).is_err()
    {
        return JNI_ERR;
    }
    if let Some(symbols) = symbols {
        let _ = SYMBOLS.set(symbols);
    }
    JNI_VERSION_1_6
}

fn method(name: &str, sig: &str, fn_ptr: *mut c_void) -> NativeMethod {
    NativeMethod { name: name.into(), sig: sig.into(), fn_ptr }
}

extern "system" fn start(mut env: JNIEnv<'_>, object: JObject<'_>, root: JObject<'_>) {
    let result = (|| {
        let factory = *FACTORY.get().ok_or_else(|| "Octara Activity has no app entry".to_string())?;
        let vm = env.get_java_vm().map_err(|error| error.to_string())?;
        let object = env.new_global_ref(object).map_err(|error| error.to_string())?;
        let root = env.new_global_ref(root).map_err(|error| error.to_string())?;
        let activity = Arc::new(Activity { vm, object, root });
        STARTING.with(|entry| entry.replace(Some(activity)));
        crate::run_app(factory()).map_err(|error| error.to_string())
    })();
    if let Err(error) = result {
        let _ = env.throw_new("java/lang/IllegalStateException", error);
    }
}

extern "system" fn pump(_: JNIEnv<'_>, _: JObject<'_>) {
    with_running(|state| {
        if state.pump()? {
            state.host.activity.as_ref().expect("running Activity").call("finish", "()V", &[]);
        }
        Ok(())
    });
}

#[link(name = "android")]
unsafe extern "C" {
    fn ANativeWindow_fromSurface(env: *mut jni::sys::JNIEnv, surface: jobject) -> *mut c_void;
}

extern "system" fn surface(
    env: JNIEnv<'_>,
    _: JObject<'_>,
    peer: jlong,
    object: JObject<'_>,
    root: JObject<'_>,
    width: jint,
    height: jint,
    density: f32,
) {
    with_running(|state| {
        let Some(window) = state.host.peer(peer) else { return Ok(()) };
        if object.is_null() {
            window.geometry.set(None);
            if let Some(id) = window.id.get() {
                state.event(PlatformEvent::WindowSurfaceUnavailable(id))?;
            }
            window.surface.borrow_mut().take();
            window.root.borrow_mut().take();
            return Ok(());
        }
        if width <= 0 || height <= 0 || !density.is_finite() || density <= 0.0 {
            return Ok(());
        }
        if peer != 0 && window.root.borrow().is_none() && !root.is_null() {
            window.root.replace(Some(env.new_global_ref(root).map_err(|error| error.to_string())?));
        }
        // SAFETY: The local Surface reference and environment belong to this JNI call.
        let raw = NonNull::new(unsafe { ANativeWindow_fromSurface(env.get_raw(), object.as_raw()) })
            .ok_or("Android did not supply an ANativeWindow")?;
        let next = Rc::new(window::Surface(raw));
        let previous = window.surface.borrow().clone();
        let geometry = window::Geometry { size: [width as u32, height as u32], density };
        if let Some(previous) = &previous {
            if previous.0 == next.0 {
                window.geometry.set(Some(geometry));
                if let Some(id) = window.id.get() {
                    state.event(PlatformEvent::WindowResized(id))?;
                }
                return Ok(());
            }
            window.geometry.set(None);
            if let Some(id) = window.id.get() {
                state.event(PlatformEvent::WindowSurfaceUnavailable(id))?;
            }
        }
        window.surface.replace(Some(next));
        window.geometry.set(Some(geometry));
        state.event(PlatformEvent::PlatformReady)
    });
}

extern "system" fn insets(
    _: JNIEnv<'_>,
    _: JObject<'_>,
    peer: jlong,
    left: jint,
    top: jint,
    right: jint,
    bottom: jint,
    keyboard: jint,
    density: f32,
) {
    if !density.is_finite() || density <= 0.0 {
        return;
    }
    let logical = |value: i32| value.max(0) as f32 / density;
    with_running(|state| {
        let Some(window) = state.host.peer(peer) else { return Ok(()) };
        window.scene.insets.set(Edges::from([logical(top), logical(right), logical(bottom), logical(left)]));
        window.scene.keyboard.set(logical(keyboard));
        if let Some(id) = window.id.get() {
            state.event(PlatformEvent::RefreshViewport { window: id })?;
        }
        Ok(())
    });
}

extern "system" fn pointer(_: JNIEnv<'_>, _: JObject<'_>, peer: jlong, action: jint, contact: jint, x: f32, y: f32) {
    let phase = match action {
        0 | 5 => PointerPhase::Started,
        1 | 6 => PointerPhase::Ended,
        2 => PointerPhase::Moved,
        3 => PointerPhase::Cancelled,
        _ => return,
    };
    with_running(|state| {
        let Some((window, geometry)) = state.host.peer(peer).and_then(|window| window.id.get().zip(window.geometry.get())) else {
            return Ok(());
        };
        state.event(PlatformEvent::Pointer {
            window,
            phase,
            position: Some(Point::new(x / geometry.density, y / geometry.density)),
            id: PointerId(contact as u64 + 1),
            kind: PointerKind::Touch,
            button: Button::Primary,
            modifiers: Modifiers::empty(),
            timestamp: Some(std::time::Instant::now()),
        })
    });
}

extern "system" fn sheet_dismissed(_: JNIEnv<'_>, _: JObject<'_>, peer: jlong) {
    with_running(|state| {
        if peer != 0
            && let Some(window) = state.host.peer(peer).and_then(|window| window.id.get())
        {
            state.event(PlatformEvent::WindowDestroyed(window))?;
        }
        Ok(())
    });
}

extern "system" fn back(_: JNIEnv<'_>, _: JObject<'_>, phase: jint, progress: f32) {
    with_running(|state| {
        let session = &state.host.window;
        let in_progress = session.back_in_progress.get();
        if !in_progress && !session.back_enabled.get() {
            return if phase == 3 { state.with_window(PlatformEvent::WindowCloseRequested) } else { Ok(()) };
        }
        let phase = match phase {
            0 => BackPhase::Started,
            1 if in_progress => BackPhase::Progress(progress.clamp(0.0, 1.0)),
            2 if in_progress => BackPhase::Cancelled,
            3 => BackPhase::Completed,
            _ => return Ok(()),
        };
        let start = matches!(phase, BackPhase::Started) || (!in_progress && matches!(phase, BackPhase::Completed));
        if start {
            session.back_id.set(session.back_id.get().wrapping_add(1));
        }
        session.back_in_progress.set(matches!(phase, BackPhase::Started | BackPhase::Progress(_)));
        let id = session.back_id.get();
        let event = |window, phase| PlatformEvent::Interaction {
            window,
            event: InteractionEvent::BackGesture { id, phase },
            timestamp: Some(std::time::Instant::now()),
        };
        if start && matches!(phase, BackPhase::Completed) {
            state.with_window(|window| event(window, BackPhase::Started))?;
        }
        state.with_window(|window| event(window, phase))
    });
}

extern "system" fn appearance(_: JNIEnv<'_>, _: JObject<'_>, dark: jboolean, scale: f32, accent: jint) {
    with_running(|state| {
        state.host.scheme = Some(if dark == 0 { ColorScheme::Light } else { ColorScheme::Dark });
        state.host.accent = Some(Color::from_rgb8((accent >> 16) as u8, (accent >> 8) as u8, accent as u8));
        state.host.text_scale = (scale.is_finite() && scale > 0.0).then_some(scale);
        state.event(PlatformEvent::RefreshSystemPreferences)
    });
}

extern "system" fn active(_: JNIEnv<'_>, _: JObject<'_>, active: jboolean) {
    with_running(|state| {
        let active = active != 0;
        state.host.active = active;
        state.host.window.active.set(active);
        state.event(if active { PlatformEvent::Resumed } else { PlatformEvent::Suspended })?;
        if !active {
            state.event(PlatformEvent::Lifecycle(octara::module::HostLifecycleEvent::AppBackground))?;
        }
        state.with_window(|window| PlatformEvent::WindowFocused { window, active })
    });
}

extern "system" fn editor_text(mut env: JNIEnv<'_>, _: JObject<'_>, incarnation: jlong, text: JString<'_>) {
    if let Ok(text) = env.get_string(&text) {
        with_running(|state| state.host.emit_editor(incarnation, octara::native_controls::NativeControlEvent::TextChanged(text.into())));
    }
}

extern "system" fn screenshot_taken(_: JNIEnv<'_>, _: JClass<'_>) {
    with_running(|state| state.event(PlatformEvent::Lifecycle(octara::module::HostLifecycleEvent::ScreenshotTaken)));
}

extern "system" fn editor_focus(_: JNIEnv<'_>, _: JObject<'_>, incarnation: jlong, focused: jboolean) {
    with_running(|state| state.host.emit_editor(incarnation, octara::native_controls::NativeControlEvent::FocusChanged(focused != 0)));
}

extern "system" fn editor_submit(_: JNIEnv<'_>, _: JObject<'_>, incarnation: jlong) {
    with_running(|state| state.host.emit_editor(incarnation, octara::native_controls::NativeControlEvent::Submit));
}

extern "system" fn modal_result(_: JNIEnv<'_>, _: JObject<'_>, id: jlong, value: jlong, selected: jboolean) {
    with_running(|state| modals::complete(state, CallTicket(id as u64), (selected != 0).then_some(value)));
}

extern "system" fn stop(_: JNIEnv<'_>, _: JObject<'_>) {
    RUNNING.with(|slot| {
        if let Some(mut state) = slot.borrow_mut().take()
            && let Err(error) = state.driver.shutdown(&mut *state.host)
        {
            log_error(&format!("Android shutdown: {error}"));
        }
    });
}
