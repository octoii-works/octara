use super::actions::{Emphasis, activate, button};
use octara::prelude::*;
use octara_headless::RovingFocus;

use crate::controls::common::Projection;

pub(crate) fn track(projection: Projection, labels: &[String], selection: Binding<Option<usize>>, width: f32) -> El {
    let group = hstack()
        .width(width)
        .max_width(fraction(1.0))
        .background(ColorToken::Recessed)
        .style_with(move |read, style| {
            let (radius, inset) = match projection.look(read) {
                PlatformLook::Apple => (8.0, 2.0),
                PlatformLook::Fluent => (4.0, 1.0),
                PlatformLook::Material => (18.0, 3.0),
                PlatformLook::Neutral => (6.0, 2.0),
            };
            style.corner_radius(radius).padding(inset)
        })
        .children(labels.iter().enumerate().map(|(index, label)| {
            let selected = move |read: &mut ReadCx<'_>| read.get(selection) == Some(index);
            activate(button(label.clone(), Emphasis::Ghost), move |write| write.set(selection, Some(index)))
                .grow(1.0)
                .min_width(0.0)
                .selected(selected)
                .focus_preferred(selected)
                .for_state(State::SELECTED, |style| style.background(ColorToken::AccentSubtle))
        }));
    RovingFocus::horizontal().activate_on_navigation().group(group)
}
