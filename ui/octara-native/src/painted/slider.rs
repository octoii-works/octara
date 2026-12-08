use octara::{model::scene::style::Direction, prelude::*};

use crate::controls::common::Projection;

pub(crate) fn thumb(look: PlatformLook) -> f32 {
    match look {
        PlatformLook::Apple => 16.0,
        PlatformLook::Fluent => 18.0,
        PlatformLook::Material => 20.0,
        PlatformLook::Neutral => 14.0,
    }
}

pub(crate) fn track(projection: Projection, value: ReadSignal<f32>, width: f32) -> El {
    let rail = hstack()
        .absolute()
        .shape(Shape::Capsule)
        .background(ColorToken::Recessed)
        .style_with(move |read, style| {
            let look = projection.look(read);
            let height = if look == PlatformLook::Material { 8.0 } else { 4.0 };
            style.left(thumb(look) / 2.0).right(thumb(look) / 2.0).height(height)
        })
        .child(
            hstack()
                .height(fraction(1.0))
                .shape(Shape::Capsule)
                .background(ColorToken::Accent)
                .style_with(move |read, style| style.width(fraction(read.get(value)))),
        );
    let knob =
        hstack().absolute().shape(Shape::Circle).border(1.0).border_color(ColorToken::ControlBorder).style_with(move |read, style| {
            let look = projection.look(read);
            let diameter = thumb(look);
            let tint = if look == PlatformLook::Material { ColorToken::Accent } else { ColorToken::Elevated };
            let position = read.get(value);
            style.size(diameter).left(calc(position, -diameter * position)).background(tint)
        });
    hstack()
        .relative()
        .align(Align::Center)
        .width(width)
        .max_width(fraction(1.0))
        .text_direction(Direction::Ltr)
        .style_with(move |read, style| style.height(thumb(projection.look(read)).max(20.0)))
        .child(rail)
        .child(knob)
        .decorative()
}

pub(crate) fn color_channel(build: &mut BuildCx<'_>, value: Binding<f64>) -> El {
    use octara_headless::{core::numeric::Range, input::slider::SliderState};

    const DIAMETER: f32 = 16.0;
    let state = SliderState::new(build, value, Range::new(0.0, 1.0, 0.01));
    let position = build.memo(move |read| state.value(read) as f32);
    let motion = Animation::snappy_with(0.18, 0.0);
    let rail = hstack()
        .absolute()
        .left(DIAMETER / 2.0)
        .right(DIAMETER / 2.0)
        .height(4.0)
        .shape(Shape::Capsule)
        .background(ColorToken::Recessed)
        .child(
            hstack()
                .height(4.0)
                .shape(Shape::Capsule)
                .background(ColorToken::Accent)
                .when(StyleCondition::InactiveWindow, |style| style.background(ColorToken::LabelTertiary))
                .style_with(move |read, style| style.width(fraction(read.get(position))))
                .animation(Animation::fade(0.16))
                .layout_animation(motion),
        );
    let thumb = hstack()
        .absolute()
        .size(DIAMETER)
        .shape(Shape::Circle)
        .background(Color::WHITE)
        .border(hairline())
        .border_color(ColorToken::ControlBorder)
        .shadow(Elevation::Subtle)
        .style(StyleProp::PressedAncestorScale([1.12, 1.12]))
        .animation(motion)
        .layout_animation(motion)
        .style_with(move |read, style| {
            let fraction = read.get(position);
            style.left(calc(fraction, -DIAMETER * fraction))
        });
    let track = super::actions::focus_outline(hstack().relative().align(Align::Center))
        .fill_width()
        .min_width(DIAMETER)
        .min_height(spacing_steps(7.0))
        .for_input_mode(InputMode::Touch, |style| style.min_width(44.0).min_height(44.0))
        .border_color(Color::TRANSPARENT)
        .corner_radius(RadiusToken::Medium)
        .child(rail)
        .child(thumb);
    state.slider_with_thumb(track, DIAMETER)
}
