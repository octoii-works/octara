//! Neutral terminal surfaces and semantic glyphs.

use octara::prelude::*;
use octara::tui::{IconProfile, TuiCapabilitiesKey, TuiPaletteKey, mix_oklab};
use std::sync::OnceLock;

mod palette;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SyntaxPalette {
    pub keyword: Color,
    pub string: Color,
    pub type_name: Color,
    pub function: Color,
    pub comment: Color,
    pub number: Color,
    pub operator: Color,
    pub punctuation: Color,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TuiTheme {
    pub canvas: Color,
    pub surface: Color,
    pub elevated: Color,
    pub primary: Color,
    pub secondary: Color,
    pub muted: Color,
    pub subtle: Color,
    pub separator: Color,
    pub accent: Color,
    pub success: Color,
    pub warning: Color,
    pub danger: Color,
    pub info: Color,
    pub selection: Color,
    pub hover: Color,
    pub active: Color,
    pub focus_ring: Color,
    pub scrim: Color,
    pub accent_surface: Color,
    pub accent_foreground: Color,
    pub diff_added_bg: Color,
    pub diff_added_word: Color,
    pub diff_removed_bg: Color,
    pub diff_removed_word: Color,
    pub search_match: Color,
    pub search_active: Color,
    pub syntax: SyntaxPalette,
    pub(crate) adaptive_surfaces: [bool; 2],
}

impl TuiTheme {
    pub fn for_scheme(scheme: ColorScheme) -> Self {
        static DARK: OnceLock<TuiTheme> = OnceLock::new();
        static LIGHT: OnceLock<TuiTheme> = OnceLock::new();
        let palette = match scheme {
            ColorScheme::Dark => &DARK,
            ColorScheme::Light => &LIGHT,
        };
        *palette.get_or_init(|| Self::from_theme(&Theme::system(scheme)))
    }

    /// Studio Graphite default terminal theme, harmonized with Octara's desktop palette.
    pub fn studio(scheme: ColorScheme) -> Self {
        Self::for_scheme(scheme)
    }

    /// Warm archival ink-and-paper preset (charcoal espresso in Dark, warm paper in Light).
    pub fn warm_ink(scheme: ColorScheme) -> Self {
        static DARK: OnceLock<TuiTheme> = OnceLock::new();
        static LIGHT: OnceLock<TuiTheme> = OnceLock::new();
        let palette = match scheme {
            ColorScheme::Dark => &DARK,
            ColorScheme::Light => &LIGHT,
        };
        *palette.get_or_init(|| palette::warm_ink(scheme))
    }

    /// Midnight indigo preset with vivid cyan-violet syntax contrast.
    pub fn midnight(scheme: ColorScheme) -> Self {
        static DARK: OnceLock<TuiTheme> = OnceLock::new();
        static LIGHT: OnceLock<TuiTheme> = OnceLock::new();
        let palette = match scheme {
            ColorScheme::Dark => &DARK,
            ColorScheme::Light => &LIGHT,
        };
        *palette.get_or_init(|| palette::midnight(scheme))
    }

    /// Adapts a shared semantic palette to terminal surfaces and text contrast.
    pub fn from_theme(theme: &Theme) -> Self {
        palette::from_theme(theme)
    }

    pub fn from_seed(seed: ThemeSeed) -> Self {
        let mut theme = Self::for_scheme(seed.polarity);
        let canvas = seed.canvas.with_alpha(1.0);
        let neutral = if seed.polarity == ColorScheme::Dark { Color::WHITE } else { Color::BLACK };
        let toward_text = |amount| mix_oklab(canvas, neutral, amount);
        let accent = |amount| mix_oklab(canvas, seed.accent, amount);
        theme.canvas = canvas;
        theme.surface = toward_text(0.046);
        theme.elevated = toward_text(0.083);
        theme.primary = toward_text(0.90);
        theme.secondary = toward_text(0.72);
        theme.muted = toward_text(0.56);
        theme.subtle = toward_text(0.44);
        theme.separator = toward_text(0.27);
        theme.hover = toward_text(0.10);
        theme.active = accent(0.32);
        theme.accent = seed.accent;
        theme.focus_ring = mix_oklab(seed.accent, neutral, 0.18);
        theme.selection = accent(0.34);
        theme.accent_surface = accent(0.22);
        theme.accent_foreground = mix_oklab(seed.accent, neutral, 0.50);
        theme.success = mix_oklab(theme.success, seed.accent, 0.10);
        theme.warning = mix_oklab(theme.warning, seed.accent, 0.09);
        theme.danger = mix_oklab(theme.danger, seed.accent, 0.06);
        theme.info = mix_oklab(theme.info, seed.accent, 0.26);
        theme.diff_added_bg = mix_oklab(canvas, theme.success, 0.16);
        theme.diff_removed_bg = mix_oklab(canvas, theme.danger, 0.16);
        theme.diff_added_word = mix_oklab(theme.success, neutral, 0.22);
        theme.diff_removed_word = mix_oklab(theme.danger, neutral, 0.22);
        theme.search_match = mix_oklab(canvas, theme.warning, 0.29);
        theme.search_active = mix_oklab(canvas, theme.warning, 0.65);
        theme.syntax.keyword = mix_oklab(theme.syntax.keyword, seed.accent, 0.18);
        theme.syntax.string = mix_oklab(theme.syntax.string, seed.accent, 0.12);
        theme.syntax.type_name = mix_oklab(theme.syntax.type_name, seed.accent, 0.22);
        theme.syntax.function = theme.accent_foreground;
        theme.syntax.comment = theme.muted;
        theme.syntax.number = mix_oklab(theme.syntax.number, seed.accent, 0.12);
        theme.syntax.operator = theme.secondary;
        theme.syntax.punctuation = theme.subtle;
        theme
    }

    pub fn with_surface_mode(mut self, mode: ThemeSurfaceMode) -> Self {
        if mode == ThemeSurfaceMode::TerminalAdaptive {
            let polarity = if self.canvas.components[0] < self.primary.components[0] { ColorScheme::Dark } else { ColorScheme::Light };
            self.adaptive_surfaces = [true; 2];
            self.anchor_surfaces(self.canvas, polarity);
            self.canvas = self.canvas.with_alpha(0.0);
        } else {
            self.adaptive_surfaces = [false; 2];
            self.canvas = self.canvas.with_alpha(1.0);
        }
        self
    }

    fn anchor_surfaces(&mut self, background: Color, polarity: ColorScheme) {
        let bias = if polarity == ColorScheme::Dark { Color::WHITE } else { Color::BLACK };
        if self.adaptive_surfaces[0] {
            self.surface = mix_oklab(background, bias, 0.045).with_alpha(0.74);
        }
        if self.adaptive_surfaces[1] {
            self.elevated = mix_oklab(background, bias, 0.088).with_alpha(0.84);
        }
    }

    pub fn read(read: &mut ReadCx<'_>, env: Env) -> Self {
        let mut theme = match read.env_key::<TuiThemeKey>() {
            Some(theme) => read.get(theme),
            None => Self::for_scheme(read.get(env.color_scheme)),
        };
        if theme.adaptive_surfaces != [false; 2]
            && let Some(palette) = read.env_key::<TuiPaletteKey>()
        {
            let palette = read.get(palette);
            if let Some(background) = palette.background {
                let polarity = palette.scheme.unwrap_or_else(|| read.get(env.color_scheme));
                theme.anchor_surfaces(background, polarity);
            }
        }
        if !read.get(env.appears_active) {
            let neutral = mix_oklab(theme.surface, theme.primary, 0.31);
            theme.accent = mix_oklab(theme.accent, neutral, 0.62);
            theme.focus_ring = mix_oklab(theme.focus_ring, neutral, 0.66);
            theme.selection = mix_oklab(theme.selection, neutral, 0.50);
        }
        if read.get(env.contrast) == Contrast::Increased {
            theme.separator = mix_oklab(theme.separator, theme.primary, 0.50);
            theme.muted = mix_oklab(theme.muted, theme.primary, 0.40);
            theme.subtle = mix_oklab(theme.subtle, theme.primary, 0.52);
        }
        theme
    }
}

pub struct TuiThemeKey;

impl EnvKey for TuiThemeKey {
    type Value = ReadSignal<TuiTheme>;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThemeSeed {
    pub polarity: ColorScheme,
    pub canvas: Color,
    pub accent: Color,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThemeSurfaceMode {
    #[default]
    Opaque,
    TerminalAdaptive,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TuiIcon {
    Check,
    Close,
    Expand,
    Collapse,
    Search,
    Active,
    Inactive,
    LeftBar,
    Track,
    Thumb,
    Rule,
    External,
    Warning,
    Info,
    Modifier,
    Spark,
}

impl TuiIcon {
    pub fn glyph(self, profile: IconProfile) -> &'static str {
        if profile == IconProfile::NerdFont {
            match self {
                Self::Search => return "\u{f002}",
                Self::External => return "\u{f08e}",
                Self::Warning => return "\u{f071}",
                Self::Info => return "\u{f05a}",
                _ => {}
            }
        }
        match self {
            Self::Check => "✓",
            Self::Close => "×",
            Self::Expand => "▸",
            Self::Collapse => "▾",
            Self::Search => "⌕",
            Self::Active => "●",
            Self::Inactive => "○",
            Self::LeftBar => "▎",
            Self::Track => "│",
            Self::Thumb => "┃",
            Self::Rule => "─",
            Self::External => "↗",
            Self::Warning => "⚠",
            Self::Info => "ℹ",
            Self::Modifier => "⎇",
            Self::Spark => "✦",
        }
    }

    pub fn view(self, build: &mut BuildCx<'_>) -> El {
        let caps = build.env_key::<TuiCapabilitiesKey>();
        text(move |read: &mut ReadCx<'_>| self.glyph(caps.map_or(IconProfile::Unicode, |caps| read.get(caps).icons)))
            .width(1)
            .shrink(0.0)
            .selectable(false)
            .decorative()
    }
}
