use super::common::control_props;
use std::rc::Rc;

use crate::painted::actions::focus_outline;
use octara::{
    native_controls::{NativeControlEvent, SegmentedProps},
    prelude::*,
};

use super::common::{Change, Fields, Projection, controlled, interactive_methods, names};
use crate::painted;

/// A platform segmented control with one optional selected index.
#[must_use]
pub struct Segmented {
    selected: Binding<Option<usize>>,
    labels: Vec<String>,
    fields: Fields,
    change: Option<Change>,
}

pub fn segmented(selected: impl Into<Binding<Option<usize>>>, labels: impl IntoIterator<Item = impl Into<String>>) -> Segmented {
    Segmented {
        selected: selected.into(),
        labels: labels.into_iter().map(Into::into).collect(),
        fields: Fields::new("Options"),
        change: None,
    }
}

impl Segmented {
    interactive_methods!(on_change);

    pub fn build(self, build: &mut BuildCx<'_>) -> El {
        let Self { selected, labels, mut fields, change } = self;
        if labels.is_empty() {
            fields.disabled = Prop::Static(true);
        }
        let fields = fields.mount(build);
        let disabled = fields.disabled;
        let control = controlled(build, selected, disabled, change);
        let projection = Projection::new::<SegmentedProps>(build);
        let count = labels.len();
        let width: f32 = labels.iter().map(|label| (24.0 + label.chars().count() as f32 * 7.0).clamp(44.0, 240.0)).sum();
        let labels = Rc::new(labels);
        let current = move |read: &mut ReadCx<'_>| read.get(selected).filter(|&index| index < count);
        let native_labels = labels.clone();
        let visual = projection.visual(
            move |metrics| Size::new(width, metrics.segmented_height),
            move |read| control_props(SegmentedProps { labels: (*native_labels).clone(), selected: current(read) }, read.get(disabled)),
            move |write, event| {
                if let NativeControlEvent::Segmented(index) = event
                    && *index < count
                {
                    write.set(control, Some(*index));
                }
            },
            {
                let labels = labels.clone();
                move |_| painted::segmented::track(projection, &labels, control, width)
            },
        );
        fields.apply(
            focus_outline(hstack())
                .semantic_role(SemanticRole::Select)
                .focusable()
                .semantic_value(move |read: &mut ReadCx<'_>| current(read).map(|index| labels[index].clone()).unwrap_or_default())
                .on_key(move |write, event| {
                    if !event.modifiers.is_empty() || count == 0 {
                        return false;
                    }
                    let previous = write.read(current);
                    let next = match event.key {
                        Key::Left | Key::Up => previous.map_or(count - 1, |index| index.saturating_sub(1)),
                        Key::Right | Key::Down => previous.map_or(0, |index| (index + 1).min(count - 1)),
                        Key::Home => 0,
                        Key::End => count - 1,
                        _ => return false,
                    };
                    write.set(control, Some(next));
                    true
                })
                .semantic_action("select_segment", "select_segment(index)", move |write, args| {
                    let Some(index) =
                        args.and_then(SemanticValue::as_i64).and_then(|index| usize::try_from(index).ok()).filter(|&index| index < count)
                    else {
                        return false;
                    };
                    write.set(control, Some(index));
                    true
                })
                .child(visual),
        )
    }
}

impl IntoView for Segmented {
    fn into_view(self) -> View {
        scoped(move |build| self.build(build))
    }
}
