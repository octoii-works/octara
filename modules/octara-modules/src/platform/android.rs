#[cfg(any(feature = "keep_awake", feature = "screen_capture", feature = "splash_screen", feature = "web_browser"))]
use jni::objects::JValue;
use jni::{
    JavaVM,
    objects::{GlobalRef, JObject},
};
use octara::module::{ModuleError, RawNativeSurface};

#[cfg(any(feature = "keep_awake", feature = "screen_capture", feature = "splash_screen"))]
use super::lease::Restore;

#[cfg(any(feature = "keep_awake", feature = "screen_capture", feature = "splash_screen"))]
pub(crate) fn hold(cx: &octara::module::ModuleCallCx<'_>, method: &'static str, window_flag: Option<i32>) -> Result<Restore, ModuleError> {
    let activity = Activity::retain(cx.surface().and_then(|surface| surface.raw_native()))?;
    let previous = window_flag.map(|flag| activity.flag_enabled(flag)).transpose()?.unwrap_or(false);
    activity.set(method, true)?;
    Ok(Restore::new(move || {
        let _ = activity.set(method, previous);
    }))
}

pub(crate) struct Activity {
    vm: JavaVM,
    object: GlobalRef,
}

impl Activity {
    #[cfg(feature = "media_session")]
    pub(crate) fn with_env<T>(
        &self,
        operation: impl FnOnce(&mut jni::JNIEnv<'_>, &JObject<'_>) -> jni::errors::Result<T>,
    ) -> Result<T, ModuleError> {
        let mut env = self.vm.attach_current_thread().map_err(|_| ModuleError::Unavailable)?;
        operation(&mut env, self.object.as_obj()).map_err(|_| {
            let _ = env.exception_clear();
            ModuleError::Unavailable
        })
    }

    pub(crate) fn retain(surface: Option<RawNativeSurface>) -> Result<Self, ModuleError> {
        let Some(RawNativeSurface::Android { vm, activity, .. }) = surface else { return Err(ModuleError::Unavailable) };
        // SAFETY: The host supplies the process JavaVM and lends a live global
        // reference for this call. Make an independent reference for cleanup.
        let vm = unsafe { JavaVM::from_raw(vm.as_ptr().cast()) }.map_err(|_| ModuleError::Unavailable)?;
        let object = {
            let env = vm.attach_current_thread().map_err(|_| ModuleError::Unavailable)?;
            let raw = env.get_raw();
            // SAFETY: NewLocalRef accepts the borrowed global reference. This
            // creates a new local handle before wrapping it as a JObject.
            let local = unsafe { (**raw).NewLocalRef.ok_or(ModuleError::Unavailable)?(raw, activity.as_ptr().cast()) };
            if local.is_null() {
                let _ = env.exception_clear();
                return Err(ModuleError::Unavailable);
            }
            let local = env.auto_local(unsafe { JObject::from_raw(local) });
            env.new_global_ref(&local).map_err(|_| ModuleError::Unavailable)?
        };
        Ok(Self { vm, object })
    }

    #[cfg(any(feature = "keep_awake", feature = "screen_capture", feature = "splash_screen"))]
    fn flag_enabled(&self, flag: i32) -> Result<bool, ModuleError> {
        let mut env = self.vm.attach_current_thread().map_err(|_| ModuleError::Unavailable)?;
        env.with_local_frame(4, |env| -> jni::errors::Result<bool> {
            let window = env.call_method(self.object.as_obj(), "getWindow", "()Landroid/view/Window;", &[])?.l()?;
            let attributes = env.call_method(window, "getAttributes", "()Landroid/view/WindowManager$LayoutParams;", &[])?.l()?;
            Ok(env.get_field(attributes, "flags", "I")?.i()? & flag != 0)
        })
        .map_err(|_| {
            let _ = env.exception_clear();
            ModuleError::Unavailable
        })
    }

    #[cfg(any(feature = "keep_awake", feature = "screen_capture", feature = "splash_screen"))]
    fn set(&self, method: &str, enabled: bool) -> Result<(), ModuleError> {
        let mut env = self.vm.attach_current_thread().map_err(|_| ModuleError::Unavailable)?;
        env.call_method(self.object.as_obj(), method, "(Z)V", &[JValue::Bool(enabled.into())]).map(|_| ()).map_err(|_| {
            let _ = env.exception_clear();
            ModuleError::Unavailable
        })
    }

    #[cfg(feature = "web_browser")]
    pub(crate) fn open_custom_tab(&self, url: &str) -> Result<(), ModuleError> {
        let mut env = self.vm.attach_current_thread().map_err(|_| ModuleError::Unavailable)?;
        let url = env.auto_local(env.new_string(url).map_err(|_| ModuleError::Unavailable)?);
        match env.call_method(self.object.as_obj(), "octaraModuleOpenCustomTab", "(Ljava/lang/String;)Z", &[JValue::Object(url.as_ref())]) {
            Ok(result) => matches!(result.z(), Ok(true)).then_some(()).ok_or(ModuleError::Unavailable),
            Err(_) => {
                let _ = env.exception_clear();
                Err(ModuleError::Unavailable)
            }
        }
    }
}
