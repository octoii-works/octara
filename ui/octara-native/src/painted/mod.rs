//! Deterministic surface metrics for unsupported native presentations.

pub(crate) mod actions;
pub(crate) mod button;
pub(crate) mod checkable;
pub(crate) mod field;
mod glyph;
pub(crate) mod indicators;
pub(crate) mod menu;
pub(crate) mod modal;
pub(crate) mod segmented;

pub(crate) mod slider;

pub(crate) mod switch;

use crate::modals::Route;
pub(crate) use glyph::Glyph;
use octara::prelude::*;

pub(super) fn panel_style(style: StylePatch, look: PlatformLook) -> StylePatch {
    let (radius, inset) = match look {
        PlatformLook::Apple => (12.0, 8.0),
        PlatformLook::Fluent => (8.0, 6.0),
        PlatformLook::Material => (24.0, 12.0),
        PlatformLook::Neutral => (6.0, 6.0),
    };
    style.corner_radius(radius).padding(inset)
}

pub(super) fn surface(element: El, route: Route) -> El {
    element
        .shape(Shape::Concentric)
        .shadow(Elevation::Floating)
        .foreground(ColorToken::Label)
        .material(Material::GlassRegular)
        .spacing(spacing_steps(2.0))
        .animation(Animation::snappy())
        .transition(Transition::popover())
        .style_with(move |read, style| panel_style(style, route.look(read)))
}
