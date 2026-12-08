//! Per-surface focus state for mounted native text inputs.

use octara_core::model::scene::identity::NativeId;
use std::collections::BTreeSet;

#[derive(Default)]
pub(crate) struct MountedTextInputSet {
    mounted: BTreeSet<NativeId>,
    focused: Option<NativeId>,
}

impl MountedTextInputSet {
    pub(crate) fn mount(&mut self, id: NativeId) -> bool {
        self.mounted.insert(id)
    }

    /// Forget a retired input. The native mount resigns on removal.
    pub(crate) fn unmount(&mut self, id: NativeId) -> bool {
        if self.focused == Some(id) {
            self.focused = None;
        }
        self.mounted.remove(&id)
    }

    pub(crate) fn contains(&self, id: NativeId) -> bool {
        self.mounted.contains(&id)
    }

    pub(crate) fn focused(&self) -> Option<NativeId> {
        self.focused
    }

    pub(crate) fn refresh_focus(&mut self, mut focused: impl FnMut(NativeId) -> bool) {
        if self.focused().is_none_or(|id| !focused(id)) {
            self.focused = self.mounted.iter().copied().find(|&id| focused(id));
        }
    }

    /// An old responder's blur leaves a newer focus intact.
    pub(crate) fn observe_focus(&mut self, id: NativeId, focused: bool) {
        if focused && self.contains(id) {
            self.focused = Some(id);
        } else if !focused && self.focused == Some(id) {
            self.focused = None;
        }
    }

    /// Focuses the new responder first. If it refuses, the previous responder keeps focus.
    ///
    /// The callback returns whether focus was accepted. The result of releasing the previous
    /// responder is ignored because the platform has already accepted its successor.
    pub(crate) fn transfer_focus(&mut self, next: NativeId, mut set_focus: impl FnMut(NativeId, bool) -> bool) -> bool {
        if self.focused == Some(next) {
            return true;
        }
        if !self.contains(next) || !set_focus(next, true) {
            return false;
        }
        let previous = self.focused;
        self.observe_focus(next, true);
        if let Some(previous) = previous {
            set_focus(previous, false);
        }
        true
    }

    /// Returns the responder to release on an admitted primary tap on the GPU background.
    pub(crate) fn background_tap(&mut self) -> Option<NativeId> {
        self.focused.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(index: u32) -> NativeId {
        octara_core::model::scene::identity::NodeId::new(index, 1).unwrap().into()
    }

    #[test]
    fn transfers_focus_before_releasing_the_previous_responder() {
        let [first, second] = [id(1), id(2)];
        let mut inputs = MountedTextInputSet::default();
        inputs.mount(first);
        inputs.mount(second);
        inputs.observe_focus(first, true);

        let mut requests = Vec::new();
        let mut set_focus = |id, focused| {
            requests.push((id, focused));
            true
        };
        assert!(inputs.transfer_focus(second, &mut set_focus));
        assert!(inputs.transfer_focus(second, &mut set_focus));
        assert_eq!(requests, [(second, true), (first, false)]);
        inputs.observe_focus(first, false);
        assert_eq!(inputs.focused(), Some(second));
    }

    #[test]
    fn rejected_or_unmounted_targets_keep_the_current_responder() {
        let [first, second, missing] = [id(1), id(2), id(3)];
        let mut inputs = MountedTextInputSet::default();
        inputs.mount(first);
        inputs.mount(second);
        inputs.observe_focus(first, true);

        let mut requests = Vec::new();
        let mut refuse_focus = |id, focused| {
            requests.push((id, focused));
            false
        };
        assert!(!inputs.transfer_focus(missing, &mut refuse_focus));
        assert!(!inputs.transfer_focus(second, &mut refuse_focus));
        assert_eq!(requests, [(second, true)]);
        assert_eq!(inputs.focused(), Some(first));
    }

    #[test]
    fn background_taps_and_retirement_are_local_to_a_surface() {
        let field = id(1);
        let mut first = MountedTextInputSet::default();
        let mut second = MountedTextInputSet::default();
        for inputs in [&mut first, &mut second] {
            inputs.mount(field);
            inputs.observe_focus(field, true);
        }

        assert_eq!(first.background_tap(), Some(field));
        assert_eq!(first.background_tap(), None);
        assert_eq!(second.focused(), Some(field));
        assert!(first.unmount(field));
        first.observe_focus(field, true);
        assert_eq!(first.focused(), None);
        assert!(second.contains(field));
    }
}
