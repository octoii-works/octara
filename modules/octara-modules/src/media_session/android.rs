use std::{
    collections::BTreeMap,
    rc::Rc,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicI64, Ordering},
    },
};

use jni::{
    JNIEnv, NativeMethod,
    objects::{JClass, JValue},
    sys::{jint, jlong},
};
use octara::module::{ModuleCallCx, ModuleDispatcher, ModuleError};

use super::{Action, Backend, NowPlaying, Playback};
use crate::platform::{android::Activity, lease::Restore};

const CLASS_NAME: &str = "dev.octara.host.OctaraMediaSession";

fn callbacks() -> &'static Mutex<BTreeMap<jlong, ModuleDispatcher>> {
    static CALLBACKS: OnceLock<Mutex<BTreeMap<jlong, ModuleDispatcher>>> = OnceLock::new();
    CALLBACKS.get_or_init(Mutex::default)
}

fn action(code: jint, position_ms: jlong) -> Option<Action> {
    Some(match code {
        0 => Action::Play,
        1 => Action::Pause,
        2 => Action::Stop,
        3 => Action::Next,
        4 => Action::Previous,
        5 if position_ms >= 0 => Action::SeekTo(position_ms as f64 / 1000.0),
        _ => return None,
    })
}

extern "system" fn transport(_: JNIEnv<'_>, _: JClass<'_>, id: jlong, code: jint, position_ms: jlong) {
    let dispatcher = callbacks().lock().ok().and_then(|callbacks| callbacks.get(&id).cloned());
    if let (Some(dispatcher), Some(action)) = (dispatcher, action(code, position_ms)) {
        let _ = dispatcher.emit(action);
    }
}

pub(super) fn start(cx: &ModuleCallCx<'_>) -> Result<Backend, ModuleError> {
    static NEXT: AtomicI64 = AtomicI64::new(1);
    let id = NEXT.try_update(Ordering::Relaxed, Ordering::Relaxed, |value| value.checked_add(1)).map_err(|_| ModuleError::Unavailable)?;
    let activity = Rc::<Activity>::from(Activity::retain(cx.surface().and_then(|surface| surface.raw_native()))?);
    callbacks().lock().expect("Android media session callbacks").insert(id, cx.dispatcher());
    let session = activity.with_env(|env, activity| {
        env.with_local_frame(8, |env| {
            let loader = env.call_method(activity, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])?.l()?;
            let name = env.new_string(CLASS_NAME)?;
            let class = env.call_method(loader, "loadClass", "(Ljava/lang/String;)Ljava/lang/Class;", &[JValue::Object(&name)])?.l()?;
            let class = JClass::from(class);
            env.register_native_methods(
                &class,
                &[NativeMethod { name: "transport".into(), sig: "(JIJ)V".into(), fn_ptr: transport as *mut std::ffi::c_void }],
            )?;
            let session = env
                .call_static_method(
                    &class,
                    "open",
                    "(Landroid/app/Activity;J)Ldev/octara/host/OctaraMediaSession;",
                    &[JValue::Object(activity), JValue::Long(id)],
                )?
                .l()?;
            if session.is_null() {
                return Err(jni::errors::Error::NullPtr("OctaraMediaSession.open"));
            }
            let retained = env.new_global_ref(&session);
            if retained.is_err() {
                let _ = env.exception_clear();
                let _ = env.call_method(&session, "close", "()V", &[]);
            }
            retained
        })
    });
    let session = match session {
        Ok(session) => session,
        Err(error) => {
            callbacks().lock().expect("Android media session callbacks").remove(&id);
            return Err(error);
        }
    };

    let set = {
        let activity = activity.clone();
        let session = session.clone();
        Box::new(move |now: &NowPlaying| {
            activity.with_env(|env, _| {
                env.with_local_frame(8, |env| {
                    let title = env.new_string(&now.title)?;
                    let artist = env.new_string(&now.artist)?;
                    let album = env.new_string(&now.album)?;
                    let playback = match now.playback {
                        Playback::Stopped => 0,
                        Playback::Paused => 1,
                        Playback::Playing => 2,
                    };
                    env.call_method(
                        session.as_obj(),
                        "update",
                        "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;IJJZZ)V",
                        &[
                            JValue::Object(&title),
                            JValue::Object(&artist),
                            JValue::Object(&album),
                            JValue::Int(playback),
                            JValue::Long(now.duration.map_or(-1, milliseconds)),
                            JValue::Long(milliseconds(now.position)),
                            JValue::Bool(now.next.into()),
                            JValue::Bool(now.previous.into()),
                        ],
                    )?
                    .v()
                })
            })
        })
    };
    let restore = Restore::new(move || {
        callbacks().lock().expect("Android media session callbacks").remove(&id);
        let _ = activity.with_env(|env, _| env.call_method(session.as_obj(), "close", "()V", &[])?.v());
    });
    Ok(Backend { set, _restore: restore })
}

fn milliseconds(seconds: f64) -> jlong {
    (seconds * 1000.0).round() as jlong
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transport_codes_match_the_java_contract() {
        assert_eq!(
            (0..=5).map(|code| action(code, 2500).unwrap()).collect::<Vec<_>>(),
            [Action::Play, Action::Pause, Action::Stop, Action::Next, Action::Previous, Action::SeekTo(2.5)],
        );
        assert_eq!(action(5, -1), None);
        assert_eq!(action(6, 0), None);
    }
}
