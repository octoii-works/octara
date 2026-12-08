use super::glyph::Glyph;
use octara::prelude::*;

use crate::controls::common::Projection;

fn indicator_size(look: PlatformLook) -> f32 {
    match look {
        PlatformLook::Apple | PlatformLook::Neutral => 16.0,
        PlatformLook::Fluent => 20.0,
        PlatformLook::Material => 24.0,
    }
}

pub(crate) fn checkbox(projection: Projection, checked: Binding<Checked>) -> El {
    hstack()
        .align(Align::Center)
        .distribute(Distribute::Center)
        .style_with(move |read, style| {
            let look = projection.look(read);
            let active = read.get(checked) != Checked::Unchecked;
            let radius = match look {
                PlatformLook::Apple => 4.0,
                PlatformLook::Fluent => 3.0,
                PlatformLook::Material | PlatformLook::Neutral => 2.0,
            };
            style
                .size(indicator_size(look))
                .corner_radius(radius)
                .border(1.0)
                .background(if active { ColorToken::Accent } else { ColorToken::ControlSurface })
                .border_color(if active { ColorToken::Accent } else { ColorToken::Outline })
        })
        .child(keyed(
            move |read| match read.get(checked) {
                Checked::Unchecked => "empty",
                Checked::Checked => "checked",
                Checked::Mixed => "mixed",
            },
            move |_, mark| match *mark {
                "checked" => icon(Glyph::Check.into()).size(12.0).foreground(ColorToken::OnAccent),
                "mixed" => hstack().width(9.0).height(2.0).background(ColorToken::OnAccent).corner_radius(1.0),
                _ => hstack(),
            },
        ))
        .decorative()
}

pub(crate) fn radio(projection: Projection, selected: Binding<bool>) -> El {
    hstack()
        .shape(Shape::Circle)
        .align(Align::Center)
        .distribute(Distribute::Center)
        .background(ColorToken::ControlSurface)
        .style_with(move |read, style| {
            let look = projection.look(read);
            style
                .size(indicator_size(look))
                .border(if look == PlatformLook::Material { 2.0 } else { 1.0 })
                .border_color(if read.get(selected) { ColorToken::Accent } else { ColorToken::Outline })
        })
        .child(show(
            move |read| read.get(selected),
            move |_| {
                hstack()
                    .shape(Shape::Circle)
                    .background(ColorToken::Accent)
                    .style_with(move |read, style| style.size(indicator_size(projection.look(read)) / 2.0))
            },
        ))
        .decorative()
}
