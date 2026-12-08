use super::common::control_props;
use octara::{
    native_controls::{CheckboxProps, NativeControlEvent},
    prelude::*,
};
use octara_headless::CheckboxState;

use super::common::{Change, Fields, Projection, checked_owner, controlled, interactive_methods, names};
use crate::painted;

/// A Boolean or tri-state value that can control a checkbox.
pub trait CheckboxValue: Copy + PartialEq + Into<Checked> + 'static {
    /// Converts a user selection into this binding's value type.
    fn from_checked(value: Checked) -> Option<Self>;
}

impl CheckboxValue for bool {
    fn from_checked(value: Checked) -> Option<Self> {
        match value {
            Checked::Unchecked => Some(false),
            Checked::Checked => Some(true),
            Checked::Mixed => None,
        }
    }
}

impl CheckboxValue for Checked {
    fn from_checked(value: Checked) -> Option<Self> {
        Some(value)
    }
}

/// A controlled checkbox. Activating a mixed checkbox checks it.
#[must_use]
pub struct Checkbox<T: CheckboxValue> {
    value: Binding<T>,
    fields: Fields,
    change: Option<Change>,
}

pub fn checkbox<T: CheckboxValue>(value: impl Into<Binding<T>>) -> Checkbox<T> {
    Checkbox { value: value.into(), fields: Fields::new("Checkbox"), change: None }
}

impl<T: CheckboxValue> Checkbox<T> {
    interactive_methods!(on_toggle);

    pub fn build(self, build: &mut BuildCx<'_>) -> El {
        let Self { value, fields, change } = self;
        let fields = fields.mount(build);
        let disabled = fields.disabled;
        let control = controlled(build, value, disabled, change);
        let checked = build.binding(
            move |read| read.get(value).into(),
            move |write, checked| {
                if let Some(next) = T::from_checked(checked) {
                    write.set(control, next);
                }
            },
        );
        let projection = Projection::new::<CheckboxProps>(build);
        let visual = projection.visual(
            |metrics| metrics.checkbox,
            move |read| control_props(CheckboxProps { checked: read.get(checked) }, read.get(disabled)),
            move |write, event| {
                if let NativeControlEvent::Checkbox(next) = event {
                    write.set(checked, *next);
                }
            },
            move |_| painted::checkable::checkbox(projection, checked),
        );
        fields.apply(CheckboxState::controlled(checked).checkbox(checked_owner().child(visual)))
    }
}

impl<T: CheckboxValue> IntoView for Checkbox<T> {
    fn into_view(self) -> View {
        scoped(move |build| self.build(build))
    }
}
