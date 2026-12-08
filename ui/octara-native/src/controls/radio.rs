use super::common::control_props;
use octara::{
    native_controls::{NativeControlEvent, RadioProps},
    prelude::*,
};

use super::common::{Change, Fields, Projection, checked_owner, controlled, interactive_methods, names};
use crate::painted;

/// A controlled radio button that selects its binding when activated.
///
/// Bind several buttons to a shared selection in application state for mutual exclusion.
#[must_use]
pub struct Radio {
    selected: Binding<bool>,
    fields: Fields,
    change: Option<Change>,
}

pub fn radio(selected: impl Into<Binding<bool>>) -> Radio {
    Radio { selected: selected.into(), fields: Fields::new("Radio button"), change: None }
}

impl Radio {
    interactive_methods!(on_select);

    pub fn build(self, build: &mut BuildCx<'_>) -> El {
        let Self { selected, fields, change } = self;
        let fields = fields.mount(build);
        let disabled = fields.disabled;
        let control = controlled(build, selected, disabled, change);
        let projection = Projection::new::<RadioProps>(build);
        let visual = projection.visual(
            |metrics| metrics.radio,
            move |read| control_props(RadioProps { selected: read.get(selected) }, read.get(disabled)),
            move |write, event| {
                if let NativeControlEvent::Radio = event {
                    write.set(control, true);
                }
            },
            move |_| painted::checkable::radio(projection, selected),
        );
        fields.apply(
            checked_owner()
                .semantic_role(SemanticRole::Toggle)
                .focusable()
                .checked(selected)
                .on_tap(move |write| write.set(control, true))
                .child(visual),
        )
    }
}

impl IntoView for Radio {
    fn into_view(self) -> View {
        scoped(move |build| self.build(build))
    }
}
