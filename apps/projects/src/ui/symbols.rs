//! Icons for the project workspace.

use octara::prelude::*;
use octara_ui::UiGlyph;

fn line(points: &[(f32, f32)]) -> Path {
    Path::new().add_polygon(&points.iter().copied().map(Point::from).collect::<Vec<_>>(), false)
}

fn outlined(apple: &str, path: Path) -> Icon {
    let style = PathStyle::Stroke(Stroke::new(1.8).cap(LineCap::Round).join(LineJoin::Round));
    let fallback = VectorIcon::new(apple, Rect::new(0.0, 0.0, 24.0, 24.0), [IconShape { path, style }]);
    SymbolIcon::new().apple(apple).fallback(fallback).into()
}

pub(super) fn caret_left() -> Icon {
    UiGlyph::ChevronLeft.into()
}

pub(super) fn caret_right() -> Icon {
    UiGlyph::ChevronRight.into()
}

pub(super) fn sidebar() -> Icon {
    outlined("sidebar.left", Path::rounded_rect(Rect::new(3.0, 4.0, 18.0, 16.0), 2.0).append(&line(&[(9.0, 4.0), (9.0, 20.0)])))
}

pub(super) fn plus() -> Icon {
    outlined("plus", line(&[(5.0, 12.0), (19.0, 12.0)]).append(&line(&[(12.0, 5.0), (12.0, 19.0)])))
}

pub(super) fn arrow_clockwise() -> Icon {
    outlined(
        "arrow.clockwise",
        Path::new().move_to((20.0, 9.0)).arc_to((8.0, 8.0), 0.0, true, false, (19.0, 17.0)).append(&line(&[
            (16.0, 9.0),
            (21.0, 9.0),
            (21.0, 4.0),
        ])),
    )
}

pub(super) fn funnel_simple() -> Icon {
    outlined(
        "line.3.horizontal.decrease",
        line(&[(4.0, 6.0), (20.0, 6.0)]).append(&line(&[(7.0, 12.0), (17.0, 12.0)])).append(&line(&[(10.0, 18.0), (14.0, 18.0)])),
    )
}

pub(super) fn folder() -> Icon {
    outlined("folder", line(&[(3.0, 6.0), (9.0, 6.0), (11.0, 8.0), (21.0, 8.0), (21.0, 19.0), (3.0, 19.0)]).close())
}

pub(super) fn calendar_blank() -> Icon {
    outlined(
        "calendar",
        Path::rounded_rect(Rect::new(4.0, 5.0, 16.0, 15.0), 2.0)
            .append(&line(&[(4.0, 10.0), (20.0, 10.0)]))
            .append(&line(&[(8.0, 3.0), (8.0, 7.0)]))
            .append(&line(&[(16.0, 3.0), (16.0, 7.0)])),
    )
}

pub(super) fn chat_circle() -> Icon {
    outlined(
        "bubble.left",
        Path::new()
            .move_to((8.0, 19.0))
            .line_to((4.0, 21.0))
            .line_to((5.0, 16.0))
            .curve_to((3.0, 12.0), (3.0, 14.0))
            .curve_to((12.0, 4.0), (3.0, 4.0))
            .curve_to((21.0, 12.0), (21.0, 4.0))
            .curve_to((12.0, 20.0), (21.0, 20.0))
            .line_to((8.0, 19.0))
            .close(),
    )
}

pub(super) fn list_bullets() -> Icon {
    let path = [6.0, 12.0, 18.0]
        .into_iter()
        .fold(Path::new(), |path, y| path.append(&Path::circle((4.0, y), 0.4)).append(&line(&[(8.0, y), (20.0, y)])));
    outlined("list.bullet", path)
}

pub(super) fn list_checks() -> Icon {
    let path = [6.0, 12.0, 18.0].into_iter().fold(Path::new(), |path, y| {
        path.append(&line(&[(3.0, y), (4.5, y + 1.5), (7.0, y - 1.5)])).append(&line(&[(10.0, y), (20.0, y)]))
    });
    outlined("checklist", path)
}

pub(super) fn user_circle() -> Icon {
    outlined(
        "person.crop.circle",
        Path::circle((12.0, 12.0), 9.0)
            .append(&Path::circle((12.0, 9.0), 3.0))
            .append(&Path::new().move_to((6.5, 18.0)).curve_to((12.0, 14.0), (7.0, 14.0)).curve_to((17.5, 18.0), (17.0, 14.0))),
    )
}

pub(super) fn gear() -> Icon {
    let mut path = Path::circle((12.0, 12.0), 7.0).append(&Path::circle((12.0, 12.0), 2.6));
    for step in 0..8 {
        let angle = step as f32 * std::f32::consts::FRAC_PI_4;
        let at = |distance| (12.0 + angle.cos() * distance, 12.0 + angle.sin() * distance);
        path = path.append(&line(&[at(7.0), at(9.0)]));
    }
    outlined("gearshape", path)
}

pub(super) fn globe() -> Icon {
    outlined(
        "globe",
        Path::circle((12.0, 12.0), 9.0).append(&Path::ellipse((12.0, 12.0), 4.0, 9.0)).append(&line(&[(3.0, 12.0), (21.0, 12.0)])),
    )
}

pub(super) fn device_desktop() -> Icon {
    outlined(
        "display",
        Path::rounded_rect(Rect::new(3.0, 4.0, 18.0, 12.0), 2.0)
            .append(&line(&[(12.0, 16.0), (12.0, 20.0)]))
            .append(&line(&[(8.0, 20.0), (16.0, 20.0)])),
    )
}
