use octara::{model::scene::style::Direction, prelude::*};

#[derive(Clone, Copy, PartialEq)]
struct Geometry {
    width: f32,
    height: f32,
    thumb: f32,
    inset: f32,
    outline: bool,
}

impl Geometry {
    fn for_look(look: PlatformLook) -> Self {
        match look {
            PlatformLook::Apple => Self { width: 32.0, height: 20.0, thumb: 16.0, inset: 2.0, outline: false },
            PlatformLook::Fluent => Self { width: 40.0, height: 20.0, thumb: 12.0, inset: 4.0, outline: true },
            PlatformLook::Material => Self { width: 52.0, height: 32.0, thumb: 24.0, inset: 4.0, outline: true },
            PlatformLook::Neutral => Self { width: 36.0, height: 20.0, thumb: 14.0, inset: 3.0, outline: false },
        }
    }
}

pub(crate) fn track(build: &mut BuildCx<'_>, value: Binding<bool>, look: impl Fn(&mut ReadCx<'_>) -> PlatformLook + 'static) -> El {
    let geometry = build.memo(move |read| Geometry::for_look(look(read)));
    let thumb = hstack().shape(Shape::Circle).shrink(0.0).style_with(move |read, style| {
        let geometry = read.get(geometry);
        let color = if read.get(value) { ColorToken::OnAccent } else { ColorToken::LabelSecondary };
        style.size(geometry.thumb).background(color)
    });

    hstack()
        .shape(Shape::Capsule)
        .text_direction(Direction::Ltr)
        .align(Align::Center)
        .shrink(0.0)
        .style_with(move |read, style| {
            let geometry = read.get(geometry);
            let checked = read.get(value);
            let fill = if checked { ColorToken::Accent } else { ColorToken::Recessed };
            let stroke = if geometry.outline && !checked { ColorToken::Outline } else { fill };
            style
                .width(geometry.width)
                .height(geometry.height)
                .padding(Edges::horizontal(geometry.inset))
                .background(fill)
                .border_color(stroke)
                .border(if geometry.outline { 1.0 } else { 0.0 })
                .distribute(if checked { Distribute::End } else { Distribute::Start })
        })
        .child(thumb)
        .decorative()
}
