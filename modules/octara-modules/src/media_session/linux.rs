use std::{
    collections::{HashMap, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

use octara::module::{ModuleDispatcher, ModuleError};
use zbus::{
    Connection, fdo,
    zvariant::{ObjectPath, Value},
};

use super::{Action, Backend, NowPlaying, Playback};
use crate::platform::lease::Restore;

const PATH: &str = "/org/mpris/MediaPlayer2";
type Status = Arc<Mutex<NowPlaying>>;

pub(super) struct Mpris {
    connection: Connection,
    status: Status,
}

pub(super) fn connect(status: NowPlaying, dispatcher: ModuleDispatcher) -> Result<Mpris, ModuleError> {
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let name = format!("org.mpris.MediaPlayer2.octara.instance{}_{}", std::process::id(), sequence);
    let status = Arc::new(Mutex::new(status));
    let player = Player { status: status.clone(), dispatcher };
    let connection = futures_lite::future::block_on(async {
        zbus::connection::Builder::session()?.name(name)?.serve_at(PATH, Root)?.serve_at(PATH, player)?.build().await
    })
    .map_err(|error| ModuleError::Failed(format!("could not register the MPRIS session: {error}")))?;
    Ok(Mpris { connection, status })
}

impl Mpris {
    pub(super) fn into_backend(self) -> Backend {
        let Self { connection, status } = self;
        let set = {
            let connection = connection.clone();
            Box::new(move |now: &NowPlaying| {
                *status.lock().expect("MPRIS playback state") = now.clone();
                let bus = connection.clone();
                connection
                    .executor()
                    .spawn(
                        async move {
                            if let Ok(interface) = bus.object_server().interface::<_, Player>(PATH).await {
                                let player = interface.get().await;
                                let signals = interface.signal_emitter();
                                let _ = player.playback_status_changed(signals).await;
                                let _ = player.metadata_changed(signals).await;
                                let _ = player.can_go_next_changed(signals).await;
                                let _ = player.can_go_previous_changed(signals).await;
                                let _ = player.can_seek_changed(signals).await;
                            }
                        },
                        "MPRIS playback update",
                    )
                    .detach();
                Ok(())
            })
        };
        Backend { set, _restore: Restore::new(move || drop(connection)) }
    }
}

struct Root;

#[zbus::interface(name = "org.mpris.MediaPlayer2")]
impl Root {
    fn raise(&self) -> fdo::Result<()> {
        Err(fdo::Error::NotSupported("raising the window is unavailable".into()))
    }

    fn quit(&self) -> fdo::Result<()> {
        Err(fdo::Error::NotSupported("quitting the application is unavailable".into()))
    }

    #[zbus(property)]
    fn identity(&self) -> &str {
        "Octara"
    }

    #[zbus(property)]
    fn can_raise(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn can_quit(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn has_track_list(&self) -> bool {
        false
    }

    #[zbus(property, name = "SupportedUriSchemes")]
    fn supported_uri_schemes(&self) -> Vec<String> {
        Vec::new()
    }

    #[zbus(property)]
    fn supported_mime_types(&self) -> Vec<String> {
        Vec::new()
    }
}

struct Player {
    dispatcher: ModuleDispatcher,
    status: Status,
}

impl Player {
    fn emit(&self, action: Action) -> fdo::Result<()> {
        self.dispatcher.emit(action).map_err(|error| fdo::Error::Failed(error.to_string()))
    }
}

#[zbus::interface(name = "org.mpris.MediaPlayer2.Player")]
impl Player {
    fn next(&self) -> fdo::Result<()> {
        if self.can_go_next() { self.emit(Action::Next) } else { Ok(()) }
    }

    fn previous(&self) -> fdo::Result<()> {
        if self.can_go_previous() { self.emit(Action::Previous) } else { Ok(()) }
    }

    fn pause(&self) -> fdo::Result<()> {
        self.emit(Action::Pause)
    }

    fn play_pause(&self) -> fdo::Result<()> {
        self.emit(Action::Toggle)
    }

    fn stop(&self) -> fdo::Result<()> {
        self.emit(Action::Stop)
    }

    fn play(&self) -> fdo::Result<()> {
        self.emit(Action::Play)
    }

    fn seek(&self, offset: i64) -> fdo::Result<()> {
        if self.can_seek() { self.emit(Action::SeekBy(offset as f64 / 1_000_000.0)) } else { Ok(()) }
    }

    fn set_position(&self, track_id: ObjectPath<'_>, position: i64) -> fdo::Result<()> {
        let current = self.status.lock().expect("MPRIS playback state");
        let position = position as f64 / 1_000_000.0;
        let valid = track_id.as_str() == track(&current) && current.duration.is_some_and(|duration| (0.0..=duration).contains(&position));
        drop(current);
        if valid { self.emit(Action::SeekTo(position)) } else { Ok(()) }
    }

    #[zbus(name = "OpenUri")]
    fn open_uri(&self, _uri: &str) -> fdo::Result<()> {
        Err(fdo::Error::NotSupported("this application does not open URIs from MPRIS".into()))
    }

    #[zbus(property)]
    fn playback_status(&self) -> &str {
        match self.status.lock().expect("MPRIS playback state").playback {
            Playback::Stopped => "Stopped",
            Playback::Paused => "Paused",
            Playback::Playing => "Playing",
        }
    }

    #[zbus(property)]
    fn metadata(&self) -> HashMap<String, Value<'static>> {
        let now = self.status.lock().expect("MPRIS playback state");
        let mut metadata = HashMap::from([
            ("mpris:trackid".into(), Value::from(ObjectPath::try_from(track(&now)).expect("valid generated object path"))),
            ("xesam:title".into(), Value::from(now.title.clone())),
            ("xesam:artist".into(), Value::from(vec![now.artist.clone()])),
            ("xesam:album".into(), Value::from(now.album.clone())),
        ]);
        if let Some(duration) = now.duration {
            metadata.insert("mpris:length".into(), Value::from((duration * 1_000_000.0) as i64));
        }
        metadata
    }

    #[zbus(property(emits_changed_signal = "false"))]
    fn position(&self) -> i64 {
        (self.status.lock().expect("MPRIS playback state").position * 1_000_000.0) as i64
    }

    #[zbus(property)]
    fn can_go_next(&self) -> bool {
        self.status.lock().expect("MPRIS playback state").next
    }

    #[zbus(property)]
    fn can_go_previous(&self) -> bool {
        self.status.lock().expect("MPRIS playback state").previous
    }

    #[zbus(property)]
    fn can_play(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_pause(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_seek(&self) -> bool {
        self.status.lock().expect("MPRIS playback state").duration.is_some()
    }

    #[zbus(property)]
    fn can_control(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn rate(&self) -> f64 {
        1.0
    }

    #[zbus(property)]
    fn minimum_rate(&self) -> f64 {
        1.0
    }

    #[zbus(property)]
    fn maximum_rate(&self) -> f64 {
        1.0
    }

    #[zbus(property)]
    fn volume(&self) -> f64 {
        1.0
    }
}

fn track(now: &NowPlaying) -> String {
    let mut id = DefaultHasher::new();
    (&now.title, &now.artist, &now.album).hash(&mut id);
    format!("{PATH}/track/t{:x}", id.finish())
}
