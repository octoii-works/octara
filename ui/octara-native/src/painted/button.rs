use super::glyph::Glyph;
use octara::{
    module::NativeControlCommon,
    native_controls::{ButtonRole, NativeButtonSpec, NativeButtonStyle},
    prelude::*,
};

use crate::controls::{common::Projection, size_scale};

pub(crate) fn content(projection: Projection, spec: &NativeButtonSpec, common: &NativeControlCommon) -> El {
    let scale = size_scale(common.control_size);
    let default_tint = if spec.role == ButtonRole::Destructive { ColorToken::Danger } else { ColorToken::Accent };
    let tint = common.accent.map_or_else(|| default_tint.into(), ColorValue::from);
    let (fill, border, ink): (ColorValue, Option<ColorValue>, ColorValue) = match spec.style {
        NativeButtonStyle::Plain => (Color::TRANSPARENT.into(), None, tint),
        NativeButtonStyle::Bordered => (ColorToken::ControlSurface.into(), Some(ColorToken::ControlBorder.into()), tint),
        NativeButtonStyle::Tinted => (tint.with_alpha(0.14), None, tint),
        NativeButtonStyle::Filled => (tint, None, ColorToken::OnAccent.into()),
    };
    hstack()
        .align(Align::Center)
        .distribute(Distribute::Center)
        .spacing(7.0 * scale)
        .min_width(0.0)
        .padding(Edges::xy(12.0 * scale, 5.0 * scale))
        .foreground(ink)
        .background(fill)
        .style_with(move |read, style| {
            let (radius, height) = match projection.look(read) {
                PlatformLook::Apple => (6.0, 28.0),
                PlatformLook::Fluent => (4.0, 32.0),
                PlatformLook::Material => (20.0, 40.0),
                PlatformLook::Neutral => (5.0, 30.0),
            };
            let style = style.corner_radius(radius).min_height(height * scale);
            match border {
                Some(border) => style.border(hairline()).border_color(border),
                None => style,
            }
        })
        .child(spec.icon.clone().map(|glyph| icon(glyph).size(16.0 * scale).shrink(0.0)))
        .child(
            vstack()
                .min_width(0.0)
                .child(text(spec.title.clone()).font_weight(500).font_size(14.0 * scale).text_overflow(TextOverflow::Ellipsis))
                .child(spec.subtitle.as_ref().map(|subtitle| {
                    text(subtitle.clone()).font_size(11.0 * scale).foreground(ink.with_alpha(0.72)).text_overflow(TextOverflow::Ellipsis)
                })),
        )
        .child(spec.menu.as_ref().map(|_| icon(Glyph::Down.into()).size(11.0 * scale)))
        .decorative()
}
