use octara::prelude::*;

pub(crate) enum Glyph {
    Check,
    Close,
    Down,
    Right,
    UpDown,
}

impl From<Glyph> for Icon {
    fn from(glyph: Glyph) -> Self {
        let (apple, windows, linux, android, points) = match glyph {
            Glyph::Check => ("checkmark", '\u{E73E}', "object-select-symbolic", "check", &[(5.0, 12.5), (9.5, 17.0), (19.0, 7.5)][..]),
            Glyph::Close => ("xmark", '\u{E711}', "window-close-symbolic", "close", &[(6.0, 6.0), (18.0, 18.0)][..]),
            Glyph::Down => ("chevron.down", '\u{E70D}', "go-down-symbolic", "expand_more", &[(5.0, 9.0), (12.0, 16.0), (19.0, 9.0)][..]),
            Glyph::Right => {
                ("chevron.right", '\u{E76C}', "go-next-symbolic", "chevron_right", &[(9.0, 5.0), (16.0, 12.0), (9.0, 19.0)][..])
            }
            Glyph::UpDown => (
                "chevron.up.chevron.down",
                '\u{E8CB}',
                "view-sort-ascending-symbolic",
                "unfold_more",
                &[(7.0, 9.0), (12.0, 4.0), (17.0, 9.0)][..],
            ),
        };
        let mut path = line(points);
        match glyph {
            Glyph::Close => path = path.append(&line(&[(18.0, 6.0), (6.0, 18.0)])),
            Glyph::UpDown => path = path.append(&line(&[(7.0, 15.0), (12.0, 20.0), (17.0, 15.0)])),
            _ => {}
        }
        let style = PathStyle::Stroke(Stroke::new(2.0).cap(LineCap::Round).join(LineJoin::Round));
        let fallback = VectorIcon::new(apple, Rect::new(0.0, 0.0, 24.0, 24.0), [IconShape { path, style }]);
        SymbolIcon::new().apple(apple).windows(windows).linux(linux).android(android).fallback(fallback).into()
    }
}

fn line(points: &[(f32, f32)]) -> Path {
    let (&start, tail) = points.split_first().expect("a glyph has a starting point");
    tail.iter().fold(Path::new().move_to(start), |path, &point| path.line_to(point))
}
