use std::ptr::NonNull;

use block2::RcBlock;
use objc2::{MainThreadMarker, rc::Retained, runtime::AnyObject};
use objc2_foundation::{NSDictionary, NSNumber, NSString};
use objc2_media_player::{
    MPChangePlaybackPositionCommandEvent, MPMediaItemPropertyAlbumTitle, MPMediaItemPropertyArtist, MPMediaItemPropertyPlaybackDuration,
    MPMediaItemPropertyTitle, MPNowPlayingInfoCenter, MPNowPlayingInfoPropertyElapsedPlaybackTime, MPNowPlayingInfoPropertyPlaybackRate,
    MPRemoteCommand, MPRemoteCommandCenter, MPRemoteCommandEvent, MPRemoteCommandHandlerStatus,
};
use octara::module::{ModuleDispatcher, ModuleError};

use super::{Action, Backend, NowPlaying, Playback};
use crate::platform::lease::Restore;

struct Target {
    command: Retained<MPRemoteCommand>,
    token: Retained<AnyObject>,
    enabled: bool,
}

impl Target {
    fn new(command: Retained<MPRemoteCommand>, dispatcher: &ModuleDispatcher, action: Action) -> Self {
        let dispatcher = dispatcher.clone();
        let handler = RcBlock::new(move |event: NonNull<MPRemoteCommandEvent>| {
            let action = if matches!(action, Action::SeekTo(_)) {
                // SAFETY: The remote command lends its event during this callback.
                let event = unsafe { event.as_ref() };
                let Some(seek) = event.downcast_ref::<MPChangePlaybackPositionCommandEvent>() else {
                    return MPRemoteCommandHandlerStatus::CommandFailed;
                };
                Action::SeekTo(unsafe { seek.positionTime() })
            } else {
                action.clone()
            };
            if dispatcher.emit(action).is_ok() {
                MPRemoteCommandHandlerStatus::Success
            } else {
                MPRemoteCommandHandlerStatus::CommandFailed
            }
        });
        // SAFETY: MediaPlayer retains the block until this specific target is removed.
        unsafe { Self { enabled: command.isEnabled(), token: command.addTargetWithHandler(&handler), command } }
    }
}

impl Drop for Target {
    fn drop(&mut self) {
        // SAFETY: Restore this command and remove only the handler owned by this lease.
        unsafe {
            self.command.removeTarget(Some(&self.token));
            self.command.setEnabled(self.enabled);
        }
    }
}

pub(super) fn start(dispatcher: ModuleDispatcher) -> Result<Backend, ModuleError> {
    let _mtm = MainThreadMarker::new().ok_or(ModuleError::Unavailable)?;
    // SAFETY: Configure the shared centers on the app thread. Handler blocks only
    // use the thread-safe module dispatcher.
    let (info, center) = unsafe { (MPNowPlayingInfoCenter::defaultCenter(), MPRemoteCommandCenter::sharedCommandCenter()) };
    let previous = unsafe { info.nowPlayingInfo() };
    #[cfg(target_os = "macos")]
    let previous_state = unsafe { info.playbackState() };
    let commands = unsafe {
        [
            (center.playCommand(), Action::Play),
            (center.pauseCommand(), Action::Pause),
            (center.togglePlayPauseCommand(), Action::Toggle),
            (center.stopCommand(), Action::Stop),
            (center.nextTrackCommand(), Action::Next),
            (center.previousTrackCommand(), Action::Previous),
            (center.changePlaybackPositionCommand().into_super(), Action::SeekTo(0.0)),
        ]
    };
    let targets = commands.map(|(command, action)| Target::new(command, &dispatcher, action));
    let update = {
        let info = info.clone();
        let commands = targets.each_ref().map(|target| target.command.clone());
        Box::new(move |status: &NowPlaying| {
            // SAFETY: These framework keys are immutable and the center copies the dictionary.
            unsafe {
                let mut keys = vec![
                    MPMediaItemPropertyTitle,
                    MPMediaItemPropertyArtist,
                    MPMediaItemPropertyAlbumTitle,
                    MPNowPlayingInfoPropertyElapsedPlaybackTime,
                    MPNowPlayingInfoPropertyPlaybackRate,
                ];
                let rate = if status.playback == Playback::Playing { 1.0 } else { 0.0 };
                let mut values: Vec<Retained<AnyObject>> = vec![
                    NSString::from_str(&status.title).into(),
                    NSString::from_str(&status.artist).into(),
                    NSString::from_str(&status.album).into(),
                    NSNumber::numberWithDouble(status.position).into(),
                    NSNumber::numberWithDouble(rate).into(),
                ];
                if let Some(duration) = status.duration {
                    keys.push(MPMediaItemPropertyPlaybackDuration);
                    values.push(NSNumber::numberWithDouble(duration).into());
                }
                info.setNowPlayingInfo(Some(&NSDictionary::from_retained_objects(&keys, &values)));
                #[cfg(target_os = "macos")]
                info.setPlaybackState(match status.playback {
                    Playback::Playing => objc2_media_player::MPNowPlayingPlaybackState::Playing,
                    Playback::Paused => objc2_media_player::MPNowPlayingPlaybackState::Paused,
                    Playback::Stopped => objc2_media_player::MPNowPlayingPlaybackState::Stopped,
                });
                for (command, enabled) in
                    commands.iter().zip([true, true, true, true, status.next, status.previous, status.duration.is_some()])
                {
                    command.setEnabled(enabled);
                }
            }
            Ok(())
        })
    };
    let restore = Restore::new(move || {
        // SAFETY: Release the application-owned state on the same app thread.
        unsafe {
            info.setNowPlayingInfo(previous.as_deref());
            #[cfg(target_os = "macos")]
            info.setPlaybackState(previous_state);
        }
        drop(targets);
    });
    Ok(Backend { set: update, _restore: restore })
}
