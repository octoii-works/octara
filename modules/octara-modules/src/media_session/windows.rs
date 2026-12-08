use octara::module::{ModuleCallCx, ModuleError, RawNativeSurface};
use windows::{
    Foundation::{TimeSpan, TypedEventHandler},
    Media::{
        MediaPlaybackStatus, MediaPlaybackType, PlaybackPositionChangeRequestedEventArgs, SystemMediaTransportControls as Controls,
        SystemMediaTransportControlsButton as Button, SystemMediaTransportControlsButtonPressedEventArgs,
        SystemMediaTransportControlsTimelineProperties as Timeline,
    },
    Win32::{
        Foundation::HWND,
        System::WinRT::{ISystemMediaTransportControlsInterop, RO_INIT_SINGLETHREADED, RoInitialize, RoUninitialize},
    },
    core::{HSTRING, factory},
};

use super::{Action, Backend, NowPlaying, Playback};
use crate::platform::lease::Restore;

struct Apartment;

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: This guard balances successful WinRT initialization on the UI thread.
        unsafe { RoUninitialize() };
    }
}

fn unavailable(_: windows::core::Error) -> ModuleError {
    ModuleError::Unavailable
}

pub(super) fn start(cx: &ModuleCallCx<'_>) -> Result<Backend, ModuleError> {
    let Some(RawNativeSurface::Win32 { hwnd, .. }) = cx.surface().and_then(|surface| surface.raw_native()) else {
        return Err(ModuleError::Unavailable);
    };
    // SAFETY: Establish a balanced WinRT lease for this UI thread and retrieve
    // the controls for the live Win32 host window.
    unsafe { RoInitialize(RO_INIT_SINGLETHREADED) }.map_err(unavailable)?;
    let apartment = Apartment;
    let interop = factory::<Controls, ISystemMediaTransportControlsInterop>().map_err(unavailable)?;
    let controls: Controls = unsafe { interop.GetForWindow(HWND(hwnd.as_ptr())) }.map_err(unavailable)?;
    let dispatcher = cx.dispatcher();
    let buttons = controls
        .ButtonPressed(&TypedEventHandler::<Controls, SystemMediaTransportControlsButtonPressedEventArgs>::new(move |_, args| {
            if let Some(args) = args.as_ref() {
                let action = match args.Button()? {
                    Button::Play => Action::Play,
                    Button::Pause => Action::Pause,
                    Button::Stop => Action::Stop,
                    Button::Next => Action::Next,
                    Button::Previous => Action::Previous,
                    _ => return Ok(()),
                };
                let _ = dispatcher.emit(action);
            }
            Ok(())
        }))
        .map_err(unavailable)?;
    let dispatcher = cx.dispatcher();
    let seek = controls.PlaybackPositionChangeRequested(&TypedEventHandler::<Controls, PlaybackPositionChangeRequestedEventArgs>::new(
        move |_, args| {
            if let Some(args) = args.as_ref() {
                let _ = dispatcher.emit(Action::SeekTo(args.RequestedPlaybackPosition()?.Duration as f64 / 10_000_000.0));
            }
            Ok(())
        },
    ));
    let seek = match seek {
        Ok(seek) => seek,
        Err(error) => {
            let _ = controls.RemoveButtonPressed(buttons);
            return Err(unavailable(error));
        }
    };
    let set = {
        let controls = controls.clone();
        Box::new(move |now: &NowPlaying| update(&controls, now).map_err(unavailable))
    };
    let restore = Restore::new(move || {
        let _ = controls.RemoveButtonPressed(buttons);
        let _ = controls.RemovePlaybackPositionChangeRequested(seek);
        let _ = controls.SetIsEnabled(false);
        if let Ok(display) = controls.DisplayUpdater() {
            let _ = display.ClearAll();
        }
        drop(controls);
        drop(apartment);
    });
    Ok(Backend { set, _restore: restore })
}

fn update(controls: &Controls, now: &NowPlaying) -> windows::core::Result<()> {
    let display = controls.DisplayUpdater()?;
    display.SetType(MediaPlaybackType::Music)?;
    let music = display.MusicProperties()?;
    music.SetTitle(&HSTRING::from(&now.title))?;
    music.SetArtist(&HSTRING::from(&now.artist))?;
    music.SetAlbumTitle(&HSTRING::from(&now.album))?;
    display.Update()?;
    controls.SetPlaybackStatus(match now.playback {
        Playback::Stopped => MediaPlaybackStatus::Stopped,
        Playback::Paused => MediaPlaybackStatus::Paused,
        Playback::Playing => MediaPlaybackStatus::Playing,
    })?;
    controls.SetIsPlayEnabled(true)?;
    controls.SetIsPauseEnabled(true)?;
    controls.SetIsStopEnabled(true)?;
    controls.SetIsNextEnabled(now.next)?;
    controls.SetIsPreviousEnabled(now.previous)?;
    let timeline = Timeline::new()?;
    let start = TimeSpan::default();
    let end = span(now.duration.unwrap_or(now.position));
    timeline.SetStartTime(start)?;
    timeline.SetEndTime(end)?;
    timeline.SetMinSeekTime(start)?;
    timeline.SetMaxSeekTime(end)?;
    timeline.SetPosition(span(now.position))?;
    controls.UpdateTimelineProperties(&timeline)?;
    controls.SetIsEnabled(true)
}

fn span(seconds: f64) -> TimeSpan {
    TimeSpan { Duration: (seconds * 10_000_000.0) as i64 }
}
