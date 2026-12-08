use crate::video::{ID, VideoCommand, VideoProps};
use octara::module::{
    CallTicket, HostSurface, HostSurfaceKind, ModuleDispatcher, ModuleError, NativeControlCommon, NativeId, NativeModifier,
    NativePlacement, NativeSlot, NativeViewEmitter, PropsDiff, TypedNativeView,
};

#[derive(Default)]
pub(super) struct Video {
    visible: bool,
    playing: bool,
}

impl TypedNativeView for Video {
    const KIND: &'static str = ID.0;
    type Props = VideoProps;
    type Command = VideoCommand;

    fn supports_slot(surface: HostSurfaceKind, slot: NativeSlot) -> bool {
        surface == HostSurfaceKind::Headless && slot == NativeSlot::Underlay
    }

    fn create(
        _: HostSurface<'_>,
        _: NativeId,
        _: NativeSlot,
        _: &VideoProps,
        _: &NativeControlCommon,
        _: &[NativeModifier],
        _: NativeViewEmitter,
    ) -> Result<Self, ModuleError> {
        Ok(Self::default())
    }

    fn update(&mut self, diff: PropsDiff<'_, VideoProps>, _: &NativeControlCommon, _: &[NativeModifier]) {
        if diff.changed(VideoProps::URI) {
            self.playing = false;
        }
    }

    fn place(&mut self, placement: &NativePlacement) {
        self.visible = placement.visible;
        self.playing &= self.visible;
    }

    fn call(&mut self, _: CallTicket, command: VideoCommand, _: ModuleDispatcher) {
        self.playing = self.visible && command == VideoCommand::Play;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use octara::{Rect, VideoSource};

    #[test]
    fn changing_source_or_hiding_pauses_mock_playback() {
        let mut view = Video::default();
        let command = |view: &mut Video, command| view.call(CallTicket(1), command, ModuleDispatcher::default());
        let props = VideoProps::from(VideoSource::new("first.mp4"));
        let common = NativeControlCommon::default();
        view.update(PropsDiff::between(None, &props), &common, &[]);
        let mut placement = NativePlacement {
            id: NativeId(1),
            slot: NativeSlot::Underlay,
            rect: Rect::new(0.0, 0.0, 200.0, 120.0),
            radius: [0.0; 4],
            clip: Rect::new(0.0, 0.0, 200.0, 120.0),
            clip_radius: 0.0,
            occlusions: Vec::new(),
            opacity: 1.0,
            visible: true,
        };
        view.place(&placement);
        command(&mut view, VideoCommand::Play);
        assert!(view.playing);
        let controls = VideoProps { controls: false, ..props.clone() };
        view.update(PropsDiff::between(Some(&props), &controls), &common, &[]);
        assert!(view.playing);
        let source = VideoProps::from(VideoSource::new("second.mp4"));
        view.update(PropsDiff::between(Some(&controls), &source), &common, &[]);
        assert!(!view.playing);

        command(&mut view, VideoCommand::Play);
        assert!(view.playing);
        command(&mut view, VideoCommand::Pause);
        assert!(!view.playing);
        command(&mut view, VideoCommand::Play);
        placement.visible = false;
        view.place(&placement);
        assert!(!view.playing);
        command(&mut view, VideoCommand::Play);
        assert!(!view.playing);
    }
}
