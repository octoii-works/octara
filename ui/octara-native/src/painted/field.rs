use octara::prelude::*;

use crate::controls::common::Projection;

pub(crate) fn chrome(style: StylePatch, look: PlatformLook) -> StylePatch {
    let (radius, height, inset) = match look {
        PlatformLook::Apple => (6.0, 29.0, 8.0),
        PlatformLook::Fluent => (4.0, 32.0, 9.0),
        PlatformLook::Material => (12.0, 42.0, 12.0),
        PlatformLook::Neutral => (5.0, 32.0, 8.0),
    };
    style.corner_radius(radius).min_height(height).padding(Edges::horizontal(inset))
}

pub(crate) fn resting(projection: Projection, value: Binding<String>, secure: bool, placeholder: Option<String>) -> El {
    hstack()
        .fill()
        .align(Align::Center)
        .style_with(move |read, style| chrome(style, projection.look(read)))
        .border(hairline())
        .border_color(ColorToken::ControlBorder)
        .background(ColorToken::ControlSurface)
        .child(
            text(move |read: &mut ReadCx<'_>| {
                read.with(value, |value| {
                    if value.is_empty() {
                        placeholder.clone().unwrap_or_default()
                    } else if secure {
                        "•".repeat(value.chars().count())
                    } else {
                        value.clone()
                    }
                })
            })
            .min_width(0.0)
            .grow(1.0)
            .truncate()
            .foreground(
                move |read: &mut ReadCx<'_>| {
                    if read.with(value, String::is_empty) { ColorToken::LabelTertiary } else { ColorToken::Label }
                },
            )
            .select_none(),
        )
        .decorative()
}

pub(crate) fn editor(value: Binding<String>) -> TextInput {
    super::actions::focus_outline(input())
        .value(value)
        .behavior_first(|behavior| behavior.on_input(move |write, text| write.set(value, text.to_owned())))
        .padding(Edges::xy(spacing_steps(2.0), spacing_steps(0.75)))
        .min_height(spacing_steps(6.5))
        .for_input_mode(InputMode::Touch, |style| style.padding(spacing_steps(3.0)).min_height(44.0).min_width(44.0))
        .font(Font::Subheadline)
        .foreground(ColorToken::Label)
        .background(ColorToken::ControlSurface)
        .border(hairline())
        .border_color(ColorToken::Border)
        .shape(Shape::Concentric)
        .when(StyleCondition::Terminal, |style| {
            style.padding(Edges::horizontal(spacing_steps(1.0))).min_height(Length::Auto).background(ColorToken::Fill).border(0)
        })
}
