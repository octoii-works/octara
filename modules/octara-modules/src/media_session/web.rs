use js_sys::{Function, Reflect};
use octara::module::{ModuleDispatcher, ModuleError};
use std::rc::Rc;
use wasm_bindgen::{JsCast, JsValue, closure::Closure};
use web_sys::{MediaMetadata, MediaMetadataInit, MediaPositionState, MediaSession, MediaSessionPlaybackState};

use super::{Action, Backend, NowPlaying, Playback};
use crate::platform::lease::Restore;

pub(super) fn start(dispatcher: ModuleDispatcher) -> Result<Backend, ModuleError> {
    let window = web_sys::window().ok_or(ModuleError::Unavailable)?;
    let session: MediaSession = Reflect::get(&window.navigator(), &"mediaSession".into())
        .map_err(|_| ModuleError::Unavailable)?
        .dyn_into()
        .map_err(|_| ModuleError::Unavailable)?;
    let old_metadata = session.metadata();
    let old_state = session.playback_state();
    let mut handlers = Vec::new();
    for (name, action) in [
        ("play", Action::Play),
        ("pause", Action::Pause),
        ("stop", Action::Stop),
        ("nexttrack", Action::Next),
        ("previoustrack", Action::Previous),
        ("seekto", Action::SeekTo(0.0)),
        ("seekbackward", Action::SeekBy(-1.0)),
        ("seekforward", Action::SeekBy(1.0)),
    ] {
        let dispatcher = dispatcher.clone();
        let callback = Closure::<dyn FnMut(JsValue)>::new(move |details: JsValue| {
            let action = match action {
                Action::SeekTo(_) => {
                    let Some(time) =
                        Reflect::get(&details, &"seekTime".into()).ok().and_then(|value| value.as_f64()).filter(|time| time.is_finite())
                    else {
                        return;
                    };
                    Action::SeekTo(time)
                }
                Action::SeekBy(sign) => {
                    let offset = Reflect::get(&details, &"seekOffset".into())
                        .ok()
                        .and_then(|value| value.as_f64())
                        .filter(|offset| offset.is_finite())
                        .unwrap_or(10.0);
                    Action::SeekBy(sign * offset)
                }
                _ => action.clone(),
            };
            let _ = dispatcher.emit(action);
        });
        // Browsers support different subsets of the action enum. A thrown
        // NotSupportedError leaves that individual action unavailable.
        if handler(&session, name, callback.as_ref()).is_ok() {
            handlers.push((name, callback));
        }
    }
    let handlers: Rc<[_]> = handlers.into();
    let update = {
        let session = session.clone();
        let handlers = handlers.clone();
        Box::new(move |now: &NowPlaying| {
            let fields = MediaMetadataInit::new();
            fields.set_title(&now.title);
            fields.set_artist(&now.artist);
            fields.set_album(&now.album);
            let metadata = MediaMetadata::new_with_init(&fields).map_err(|_| ModuleError::Unavailable)?;
            session.set_metadata(Some(&metadata));
            session.set_playback_state(match now.playback {
                Playback::Stopped => MediaSessionPlaybackState::None,
                Playback::Paused => MediaSessionPlaybackState::Paused,
                Playback::Playing => MediaSessionPlaybackState::Playing,
            });
            let unregistered = JsValue::NULL;
            for (name, callback) in handlers.iter() {
                let enabled = match *name {
                    "nexttrack" => now.next,
                    "previoustrack" => now.previous,
                    "seekto" | "seekbackward" | "seekforward" => now.duration.is_some(),
                    _ => true,
                };
                let _ = handler(&session, name, if enabled { callback.as_ref() } else { &unregistered });
            }
            if let Ok(set) = Reflect::get(&session, &"setPositionState".into()).and_then(JsCast::dyn_into::<Function>) {
                if let Some(duration) = now.duration {
                    let position = MediaPositionState::new();
                    position.set_duration(duration);
                    position.set_playback_rate(1.0);
                    position.set_position(now.position);
                    let _ = set.call1(&session, &position);
                } else {
                    let _ = set.call0(&session);
                }
            }
            Ok(())
        })
    };
    let restore = Restore::new(move || {
        for (name, _) in handlers.iter() {
            let _ = handler(&session, name, &JsValue::NULL);
        }
        session.set_metadata(old_metadata.as_ref());
        session.set_playback_state(old_state);
        if let Ok(set) = Reflect::get(&session, &"setPositionState".into()).and_then(JsCast::dyn_into::<Function>) {
            let _ = set.call0(&session);
        }
    });
    Ok(Backend { set: update, _restore: restore })
}

fn handler(session: &MediaSession, action: &str, value: &JsValue) -> Result<(), JsValue> {
    Reflect::get(session, &"setActionHandler".into())?.dyn_into::<Function>()?.call2(session, &action.into(), value).map(|_| ())
}
