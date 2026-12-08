use super::common::control_props;
use crate::painted;
use octara::{
    native_controls::{NativeControlEvent, SwitchProps},
    prelude::*,
};
use octara_headless::SwitchState;

use super::common::{Change, Fields, Projection, checked_owner, controlled, interactive_methods, names};

/// A platform switch controlled by a Boolean binding.
#[must_use]
pub struct Switch {
    value: Binding<bool>,
    fields: Fields,
    change: Option<Change>,
}

/// Creates a native switch, rendered by Octara when the host lacks a switch implementation.
pub fn switch(value: impl Into<Binding<bool>>) -> Switch {
    Switch { value: value.into(), fields: Fields::new("Switch"), change: None }
}

impl Switch {
    interactive_methods!(on_toggle);

    pub fn build(self, build: &mut BuildCx<'_>) -> El {
        let Self { value, fields, change } = self;
        let fields = fields.mount(build);
        let disabled = fields.disabled;
        let control = controlled(build, value, disabled, change);
        let projection = Projection::new::<SwitchProps>(build);
        let visual = projection.visual(
            |metrics| metrics.switch,
            move |read| control_props(SwitchProps { checked: read.get(value) }, read.get(disabled)),
            move |write, event| {
                if let NativeControlEvent::Switch(checked) = event {
                    write.set(control, *checked);
                }
            },
            move |build| painted::switch::track(build, value, move |read| projection.look(read)),
        );
        fields.apply(SwitchState::controlled(control).switch(checked_owner().child(visual)))
    }
}

impl IntoView for Switch {
    fn into_view(self) -> View {
        scoped(move |build| self.build(build))
    }
}
