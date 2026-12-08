//! Symbols used by the themed Kit controls.

use octara::prelude::*;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum UiGlyph {
    Close,
    Search,
    Check,
    Minus,
    Eye,
    EyeOff,
    ChevronUpDown,
    ChevronLeft,
    ChevronRight,
    ChevronUp,
    ChevronDown,
}

impl UiGlyph {
    pub fn resolve(self, build: &BuildCx<'_>) -> Icon {
        crate::theme::KitTheme::get(build).glyphs.get(self)
    }

    fn symbol(self) -> SymbolIcon {
        let (apple, windows, linux, android) = match self {
            Self::Close => ("xmark", '\u{E711}', "window-close-symbolic", "close"),
            Self::Search => ("magnifyingglass", '\u{E721}', "edit-find-symbolic", "search"),
            Self::Check => ("checkmark", '\u{E73E}', "object-select-symbolic", "check"),
            Self::Minus => ("minus", '\u{E738}', "list-remove-symbolic", "remove"),
            Self::Eye => ("eye", '\u{E7B3}', "view-reveal-symbolic", "visibility"),
            Self::EyeOff => ("eye.slash", '\u{ED1A}', "view-conceal-symbolic", "visibility_off"),
            Self::ChevronUpDown => ("chevron.up.chevron.down", '\u{E8CB}', "view-sort-ascending-symbolic", "unfold_more"),
            Self::ChevronLeft => ("chevron.left", '\u{E76B}', "go-previous-symbolic", "chevron_left"),
            Self::ChevronRight => ("chevron.right", '\u{E76C}', "go-next-symbolic", "chevron_right"),
            Self::ChevronUp => ("chevron.up", '\u{E70E}', "go-up-symbolic", "expand_less"),
            Self::ChevronDown => ("chevron.down", '\u{E70D}', "go-down-symbolic", "expand_more"),
        };
        SymbolIcon::new().apple(apple).windows(windows).linux(linux).android(android).fallback(self.geometry(apple))
    }

    fn geometry(self, name: &str) -> VectorIcon {
        fn line(points: &[(f32, f32)]) -> Path {
            points.iter().fold(Path::new(), |path, &point| if path.is_empty() { path.move_to(point) } else { path.line_to(point) })
        }
        fn eye() -> Path {
            Path::new()
                .move_to((2.0, 12.0))
                .curve_to((12.0, 5.0), (6.0, 5.0))
                .curve_to((22.0, 12.0), (18.0, 5.0))
                .curve_to((12.0, 19.0), (18.0, 19.0))
                .curve_to((2.0, 12.0), (6.0, 19.0))
                .close()
                .append(&Path::circle((12.0, 12.0), 2.5))
        }
        let path = match self {
            Self::Close => line(&[(6.0, 6.0), (18.0, 18.0)]).append(&line(&[(18.0, 6.0), (6.0, 18.0)])),
            Self::Search => Path::circle((10.5, 10.5), 5.5).append(&line(&[(14.5, 14.5), (20.0, 20.0)])),
            Self::Check => line(&[(5.0, 12.5), (9.5, 17.0), (19.0, 7.5)]),
            Self::Minus => line(&[(5.0, 12.0), (19.0, 12.0)]),
            Self::Eye => eye(),
            Self::EyeOff => eye().append(&line(&[(4.0, 4.0), (20.0, 20.0)])),
            Self::ChevronUpDown => line(&[(7.0, 9.0), (12.0, 4.0), (17.0, 9.0)]).append(&line(&[(7.0, 15.0), (12.0, 20.0), (17.0, 15.0)])),
            Self::ChevronLeft => line(&[(15.0, 5.0), (8.0, 12.0), (15.0, 19.0)]),
            Self::ChevronRight => line(&[(9.0, 5.0), (16.0, 12.0), (9.0, 19.0)]),
            Self::ChevronUp => line(&[(5.0, 15.0), (12.0, 8.0), (19.0, 15.0)]),
            Self::ChevronDown => line(&[(5.0, 9.0), (12.0, 16.0), (19.0, 9.0)]),
        };
        let style = PathStyle::Stroke(Stroke::new(2.0).cap(LineCap::Round).join(LineJoin::Round));
        VectorIcon::new(name, Rect::new(0.0, 0.0, 24.0, 24.0), [IconShape { path, style }])
    }
}

impl From<UiGlyph> for Icon {
    fn from(glyph: UiGlyph) -> Icon {
        glyph.symbol().into()
    }
}

/// Icons supplied by a Kit theme for individual control glyphs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UiGlyphSet {
    overrides: BTreeMap<UiGlyph, Icon>,
}

impl UiGlyphSet {
    pub fn with(mut self, glyph: UiGlyph, icon: impl Into<Icon>) -> Self {
        self.overrides.insert(glyph, icon.into());
        self
    }

    pub fn get(&self, glyph: UiGlyph) -> Icon {
        self.overrides.get(&glyph).cloned().unwrap_or_else(|| glyph.into())
    }
}
