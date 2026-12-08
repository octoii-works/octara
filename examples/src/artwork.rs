//! Explicit icons for the example apps.

use octara::prelude::*;
use octara_ui::UiGlyph;

fn line(points: &[(f32, f32)]) -> Path {
    Path::new().add_polygon(&points.iter().copied().map(Point::from).collect::<Vec<_>>(), false)
}

fn outlined(name: &str, path: Path) -> Icon {
    let style = PathStyle::Stroke(Stroke::new(1.8).cap(LineCap::Round).join(LineJoin::Round));
    let vector = VectorIcon::new(name, Rect::new(0.0, 0.0, 24.0, 24.0), [IconShape { path, style }]);
    SymbolIcon::new().apple(name).fallback(vector).into()
}

pub(crate) fn arrow_left() -> Icon {
    outlined("arrow.left", line(&[(10.0, 5.0), (3.0, 12.0), (10.0, 19.0)]).append(&line(&[(3.0, 12.0), (21.0, 12.0)])))
}

pub(crate) fn arrow_right() -> Icon {
    outlined("arrow.right", line(&[(14.0, 5.0), (21.0, 12.0), (14.0, 19.0)]).append(&line(&[(3.0, 12.0), (21.0, 12.0)])))
}

pub(crate) fn arrow_up() -> Icon {
    outlined("arrow.up", line(&[(5.0, 10.0), (12.0, 3.0), (19.0, 10.0)]).append(&line(&[(12.0, 3.0), (12.0, 21.0)])))
}

pub(crate) fn arrow_clockwise() -> Icon {
    outlined(
        "arrow.clockwise",
        Path::new().move_to((20.0, 9.0)).arc_to((8.0, 8.0), 0.0, true, false, (19.0, 17.0)).append(&line(&[
            (16.0, 9.0),
            (21.0, 9.0),
            (21.0, 4.0),
        ])),
    )
}

pub(crate) fn package() -> Icon {
    outlined(
        "shippingbox",
        Path::rounded_rect(Rect::new(3.0, 5.0, 18.0, 15.0), 1.5)
            .append(&line(&[(3.0, 10.0), (21.0, 10.0)]))
            .append(&line(&[(9.0, 14.0), (15.0, 14.0)])),
    )
}

pub(crate) fn dots_three() -> Icon {
    outlined("ellipsis", Path::circle((5.0, 12.0), 0.8).append(&Path::circle((12.0, 12.0), 0.8)).append(&Path::circle((19.0, 12.0), 0.8)))
}

pub(crate) fn dots_six_vertical() -> Icon {
    let path = [6.0, 12.0, 18.0]
        .into_iter()
        .fold(Path::new(), |path, y| path.append(&Path::circle((9.0, y), 0.7)).append(&Path::circle((15.0, y), 0.7)));
    outlined("line.3.horizontal", path)
}

pub(crate) fn book_open() -> Icon {
    outlined("book", Path::rounded_rect(Rect::new(3.0, 5.0, 18.0, 14.0), 2.0).append(&line(&[(12.0, 5.0), (12.0, 19.0)])))
}

pub(crate) fn chart_bar() -> Icon {
    outlined(
        "chart.bar",
        line(&[(3.0, 4.0), (3.0, 20.0), (21.0, 20.0)])
            .append(&line(&[(7.0, 16.0), (7.0, 11.0)]))
            .append(&line(&[(12.0, 16.0), (12.0, 7.0)]))
            .append(&line(&[(17.0, 16.0), (17.0, 4.0)])),
    )
}

pub(crate) fn code() -> Icon {
    outlined(
        "chevron.left.forwardslash.chevron.right",
        line(&[(8.0, 7.0), (3.0, 12.0), (8.0, 17.0)])
            .append(&line(&[(16.0, 7.0), (21.0, 12.0), (16.0, 17.0)]))
            .append(&line(&[(14.0, 5.0), (10.0, 19.0)])),
    )
}

pub(crate) fn house() -> Icon {
    outlined(
        "house",
        line(&[
            (3.0, 11.0),
            (12.0, 3.0),
            (21.0, 11.0),
            (19.0, 11.0),
            (19.0, 20.0),
            (14.0, 20.0),
            (14.0, 15.0),
            (10.0, 15.0),
            (10.0, 20.0),
            (5.0, 20.0),
            (5.0, 11.0),
            (3.0, 11.0),
        ]),
    )
}

pub(crate) fn magnifying_glass() -> Icon {
    UiGlyph::Search.into()
}

pub(crate) fn x() -> Icon {
    UiGlyph::Close.into()
}

pub(crate) fn bell() -> Icon {
    outlined(
        "bell",
        Path::new()
            .move_to((4.0, 17.0))
            .line_to((6.0, 14.0))
            .line_to((6.0, 10.0))
            .curve_to((12.0, 4.0), (6.0, 4.0))
            .curve_to((18.0, 10.0), (18.0, 4.0))
            .line_to((18.0, 14.0))
            .line_to((20.0, 17.0))
            .close()
            .append(&line(&[(10.0, 20.0), (14.0, 20.0)])),
    )
}

pub(crate) fn gear() -> Icon {
    let mut path = Path::circle((12.0, 12.0), 7.0).append(&Path::circle((12.0, 12.0), 2.6));
    for step in 0..8 {
        let angle = step as f32 * std::f32::consts::FRAC_PI_4;
        let at = |distance| (12.0 + angle.cos() * distance, 12.0 + angle.sin() * distance);
        path = path.append(&line(&[at(7.0), at(9.0)]));
    }
    outlined("gearshape", path)
}

pub(crate) fn heart() -> Icon {
    outlined(
        "heart",
        Path::new()
            .move_to((12.0, 21.0))
            .cubic_bezier_to((3.0, 9.0), (4.0, 15.0), (3.0, 12.0))
            .cubic_bezier_to((12.0, 8.0), (3.0, 3.0), (10.0, 2.0))
            .cubic_bezier_to((21.0, 9.0), (14.0, 2.0), (21.0, 3.0))
            .cubic_bezier_to((12.0, 21.0), (21.0, 12.0), (20.0, 15.0))
            .close(),
    )
}

pub(crate) fn star() -> Icon {
    let points = (0..10)
        .map(|index| {
            let angle = std::f32::consts::PI * (index as f32 / 5.0 - 0.5);
            let radius = if index % 2 == 0 { 9.5 } else { 4.1 };
            Point::new(12.0 + angle.cos() * radius, 12.0 + angle.sin() * radius)
        })
        .collect::<Vec<_>>();
    outlined("star", Path::new().add_polygon(&points, true))
}

pub(crate) fn sparkle() -> Icon {
    outlined(
        "sparkle",
        line(&[(12.0, 3.0), (14.0, 10.0), (21.0, 12.0), (14.0, 14.0), (12.0, 21.0), (10.0, 14.0), (3.0, 12.0), (10.0, 10.0)]).close(),
    )
}

pub(crate) fn list() -> Icon {
    let path = [6.0, 12.0, 18.0].into_iter().fold(Path::new(), |path, y| path.append(&line(&[(4.0, y), (20.0, y)])));
    outlined("list.bullet", path)
}

pub(crate) fn note() -> Icon {
    outlined("note", Path::rounded_rect(Rect::new(4.0, 4.0, 16.0, 16.0), 2.0).append(&line(&[(8.0, 9.0), (16.0, 9.0)])))
}

pub(crate) fn file_text() -> Icon {
    outlined(
        "doc.text",
        Path::rounded_rect(Rect::new(5.0, 3.0, 14.0, 18.0), 1.5)
            .append(&line(&[(8.0, 10.0), (16.0, 10.0)]))
            .append(&line(&[(8.0, 14.0), (16.0, 14.0)])),
    )
}

pub(crate) fn stack() -> Icon {
    outlined(
        "square.stack",
        Path::rounded_rect(Rect::new(3.0, 3.0, 14.0, 14.0), 1.5).append(&line(&[(21.0, 7.0), (21.0, 21.0), (7.0, 21.0)])),
    )
}

pub(crate) fn sidebar() -> Icon {
    outlined("sidebar.left", Path::rounded_rect(Rect::new(3.0, 4.0, 18.0, 16.0), 2.0).append(&line(&[(9.0, 4.0), (9.0, 20.0)])))
}

pub(crate) fn info() -> Icon {
    outlined(
        "info.circle",
        Path::circle((12.0, 12.0), 9.0).append(&line(&[(12.0, 11.0), (12.0, 16.0)])).append(&Path::circle((12.0, 8.0), 0.35)),
    )
}
