use std::time::Duration;

use octara::prelude::*;

use crate::controls::common::Projection;

pub(crate) fn spinner(projection: Projection, animating: ReadSignal<bool>) -> El {
    let indicator = keyed(
        move |read| read.get(animating),
        move |_, &animating| {
            let arc = canvas(move |read, canvas| draw_spinner(canvas, projection.look(read))).fill().decorative();
            if animating { arc.spin(Duration::from_millis(860)) } else { arc }
        },
    );
    hstack()
        .style_with(move |read, style| {
            let size = match projection.look(read) {
                PlatformLook::Apple | PlatformLook::Neutral => 16.0,
                PlatformLook::Fluent => 20.0,
                PlatformLook::Material => 24.0,
            };
            style.size(size).shrink(0.0)
        })
        .child(indicator)
        .decorative()
}

fn draw_spinner(canvas: &mut Canvas, look: PlatformLook) {
    let Size { width, height } = canvas.size();
    let stroke_width = if look == PlatformLook::Material { 3.0 } else { 2.0 };
    let stroke = Stroke::new(stroke_width).cap(LineCap::Round);
    let radius = (width.min(height) - stroke_width) / 2.0;
    if radius <= 0.0 {
        return;
    }
    let at = |degrees: f32| {
        let (sin, cos) = degrees.to_radians().sin_cos();
        point(width / 2.0 + cos * radius, height / 2.0 + sin * radius)
    };
    let radii = (radius, radius);
    let track = Path::new().move_to(at(0.0)).arc_to(radii, 0.0, false, true, at(180.0)).arc_to(radii, 0.0, false, true, at(360.0));
    let arc = Path::new().move_to(at(-90.0)).arc_to(radii, 0.0, false, true, at(22.5));
    canvas.stroke(&track, &stroke, ColorToken::Border);
    canvas.stroke(&arc, &stroke, if look == PlatformLook::Apple { ColorToken::LabelSecondary } else { ColorToken::Accent });
}

pub(crate) fn progress(projection: Projection, value: ReadSignal<Option<f32>>, width: f32) -> El {
    let fill = hstack().height(fraction(1.0)).shape(Shape::Capsule).background(ColorToken::Accent);
    let track = hstack()
        .width(width)
        .max_width(fraction(1.0))
        .shape(Shape::Capsule)
        .background(ColorToken::Recessed)
        .style_with(move |read, style| {
            let height = match projection.look(read) {
                PlatformLook::Apple | PlatformLook::Fluent => 4.0,
                PlatformLook::Material => 8.0,
                PlatformLook::Neutral => 6.0,
            };
            style.height(height)
        })
        .child(fill.style_with(move |read, style| style.width(fraction(read.get(value).unwrap_or(0.0)))))
        .visible_when(move |read: &mut ReadCx<'_>| read.get(value).is_some());
    hstack()
        .align(Align::Center)
        .child(track)
        .child(show(
            move |read| read.get(value).is_none(),
            move |build| {
                let active = build.memo(|_| true);
                spinner(projection, active)
            },
        ))
        .decorative()
}
