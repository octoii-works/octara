use super::{Color, ColorScheme, SyntaxPalette, Theme, TuiTheme, mix_oklab};
use octara::prelude::rgb;
use octara_core::model::theme::{ThemeSeed as CoreSeed, oklch};

pub(super) fn from_theme(theme: &Theme) -> TuiTheme {
    let p = &theme.palette;
    let dark = theme.scheme == ColorScheme::Dark;
    let appearance = usize::from(dark);
    let text_endpoint = if dark { Color::WHITE } else { Color::BLACK };

    // Studio Graphite surface stepping: deep obsidian canvas in Dark, crisp alabaster in Light.
    let (canvas, surface, elevated) = if dark {
        let canvas = mix_oklab(p.recessed, Color::BLACK, 0.16);
        let surface = mix_oklab(canvas, p.surface, 0.68);
        let elevated = mix_oklab(p.surface, p.elevated, 0.62);
        (canvas, surface, elevated)
    } else {
        let canvas = mix_oklab(p.canvas, p.recessed, 0.52);
        let surface = mix_oklab(p.surface, p.elevated, 0.72);
        let elevated = p.elevated.with_alpha(1.0);
        (canvas, surface, elevated)
    };
    let overlay = |background, color: Color| mix_oklab(background, color, color.components[3]);
    let chrome = ContrastFloor::new([canvas, surface], text_endpoint);
    let primary = chrome.raise(overlay(surface, p.label), 78.0);
    let secondary = chrome.raise(overlay(surface, p.label_secondary), 52.0);
    let muted = chrome.raise(overlay(surface, p.label_tertiary), 36.0);
    let subtle = chrome.raise(overlay(surface, p.label_quaternary), 30.0);
    // Keep semantic and syntax colors jewel-clear instead of washing them into gray fog.
    let subdued = |color| mix_oklab(color, secondary, [0.10, 0.14][appearance]);
    let semantic_floor = [48.0, 54.0][appearance];
    let semantic = |color| chrome.raise(subdued(overlay(surface, color)), semantic_floor);
    let accent = semantic(p.accent);
    let success = semantic(p.success);
    let warning = semantic(p.warning);
    let danger = semantic(p.danger);

    // Composite each overlay in OKLab. Separate tint strengths keep active states
    // and diff markers visible through the coarse xterm color cube.
    let tint = |color: Color, amount: f32| mix_oklab(canvas, color, (color.components[3] * amount).clamp(0.0, 1.0));
    let accent_surface = tint(p.accent_subtle, [0.90, 0.85][appearance]);
    let selection = tint(p.selection, [1.15, 1.65][appearance]);
    let diff_added_bg = tint(p.success, [0.17, 0.20][appearance]);
    let diff_removed_bg = tint(p.danger, [0.16, 0.20][appearance]);
    let search_color = mix_oklab(p.warning, p.success, 0.20);
    let search_match = tint(search_color, [0.22, 0.34][appearance]);
    let on_tint = |background, foreground| ContrastFloor::new([background], text_endpoint).raise(foreground, 58.0);
    let diff_word = |background, semantic| on_tint(background, mix_oklab(semantic, primary, 0.14));
    let syntax = |a, b, mix| chrome.raise(subdued(mix_oklab(a, b, mix)), semantic_floor);
    let separator_strength = (p.separator.components[3] * [1.5, 1.15][appearance]).clamp(0.0, 1.0);

    TuiTheme {
        canvas,
        surface,
        elevated,
        primary,
        secondary,
        muted,
        subtle,
        separator: mix_oklab(surface, p.separator, separator_strength),
        accent,
        success,
        warning,
        danger,
        info: semantic(p.info),
        selection,
        hover: mix_oklab(surface, overlay(surface, p.fill_hover), [0.80, 0.60][appearance]),
        active: mix_oklab(p.fill_pressed, p.accent_pressed, 0.16),
        focus_ring: semantic(p.focus),
        scrim: Color::BLACK.with_alpha(0.55),
        accent_surface,
        accent_foreground: on_tint(accent_surface, mix_oklab(p.accent, primary, 0.42)),
        diff_added_bg,
        diff_added_word: diff_word(diff_added_bg, success),
        diff_removed_bg,
        diff_removed_word: diff_word(diff_removed_bg, danger),
        search_match,
        search_active: tint(search_color, 0.65),
        syntax: SyntaxPalette {
            keyword: syntax(p.accent, p.danger, 0.46),
            string: syntax(p.success, p.warning, 0.18),
            type_name: syntax(p.info, p.success, 0.35),
            function: accent,
            comment: muted,
            number: syntax(p.warning, p.danger, 0.32),
            operator: secondary,
            punctuation: subtle,
        },
        adaptive_surfaces: [false; 2],
    }
}

/// Warm archival ink & paper theme (charcoal espresso in Dark, warm paper in Light).
pub(super) fn warm_ink(scheme: ColorScheme) -> TuiTheme {
    let dark = scheme == ColorScheme::Dark;
    let seed = CoreSeed {
        scheme,
        neutral_hue: 72.0,
        neutral_chroma: if dark { 0.009 } else { 0.013 },
        accent: if dark { oklch(0.74, 0.135, 62.0) } else { oklch(0.55, 0.155, 52.0) },
        ..CoreSeed::system(scheme)
    };
    let mut theme = from_theme(&Theme::from_seed(seed));
    let endpoint = if dark { Color::WHITE } else { Color::BLACK };
    if !dark {
        // Warm archival paper canvas stepping cleanly into light cream surfaces.
        theme.canvas = rgb(0xf4efe6);
        theme.surface = rgb(0xfbf8f3);
        theme.elevated = rgb(0xffffff);
        theme.separator = mix_oklab(theme.surface, theme.primary, 0.16);
    }
    let chrome = ContrastFloor::new([theme.canvas, theme.surface], endpoint);
    let floor = if dark { 54.0 } else { 48.0 };
    theme.syntax.keyword = chrome.raise(if dark { rgb(0xd397e0) } else { rgb(0x7e4a96) }, floor);
    theme.syntax.string = chrome.raise(if dark { rgb(0x8ec98a) } else { rgb(0x3a7440) }, floor);
    theme.syntax.number = chrome.raise(if dark { rgb(0x7fb7d9) } else { rgb(0x28668a) }, floor);
    theme.syntax.type_name = chrome.raise(if dark { rgb(0xe8bc5d) } else { rgb(0x9d670e) }, floor);
    theme
}

/// Deep midnight indigo theme with vivid cyan-violet syntax contrast.
pub(super) fn midnight(scheme: ColorScheme) -> TuiTheme {
    let dark = scheme == ColorScheme::Dark;
    let seed = CoreSeed {
        scheme,
        neutral_hue: 266.0,
        neutral_chroma: if dark { 0.024 } else { 0.014 },
        accent: if dark { oklch(0.71, 0.155, 262.0) } else { oklch(0.52, 0.185, 264.0) },
        ..CoreSeed::system(scheme)
    };
    let mut theme = from_theme(&Theme::from_seed(seed));
    let endpoint = if dark { Color::WHITE } else { Color::BLACK };
    let chrome = ContrastFloor::new([theme.canvas, theme.surface], endpoint);
    let floor = if dark { 54.0 } else { 48.0 };
    theme.success = chrome.raise(if dark { rgb(0x73daca) } else { rgb(0x177a6e) }, floor);
    theme.danger = chrome.raise(if dark { rgb(0xf7768e) } else { rgb(0xc73252) }, floor);
    theme.syntax.keyword = chrome.raise(if dark { rgb(0xbb9af7) } else { rgb(0x7643c7) }, floor);
    theme.syntax.string = chrome.raise(if dark { rgb(0x9ece6a) } else { rgb(0x447a20) }, floor);
    theme.syntax.number = chrome.raise(if dark { rgb(0xff9e64) } else { rgb(0xb95b19) }, floor);
    theme.syntax.type_name = theme.success;
    let tint = |color: Color, amount: f32| mix_oklab(theme.canvas, color, amount);
    let on_tint = |bg, fg| ContrastFloor::new([bg], endpoint).raise(fg, 58.0);
    theme.diff_added_bg = tint(theme.success, if dark { 0.20 } else { 0.14 });
    theme.diff_removed_bg = tint(theme.danger, if dark { 0.20 } else { 0.14 });
    theme.diff_added_word = on_tint(theme.diff_added_bg, mix_oklab(theme.success, theme.primary, 0.14));
    theme.diff_removed_word = on_tint(theme.diff_removed_bg, mix_oklab(theme.danger, theme.primary, 0.14));
    theme
}

struct ContrastFloor<const N: usize> {
    backgrounds: [f64; N],
    text_endpoint: Color,
}

impl<const N: usize> ContrastFloor<N> {
    fn new(backgrounds: [Color; N], text_endpoint: Color) -> Self {
        Self { backgrounds: backgrounds.map(luminance), text_endpoint }
    }

    fn raise(&self, color: Color, minimum: f64) -> Color {
        let passes = |candidate| {
            let text = luminance(candidate);
            self.backgrounds.into_iter().all(|background| contrast_lc(text, background).abs() >= minimum + 0.5)
        };
        if passes(color) {
            return color;
        }
        let (mut failing, mut passing) = (0.0_f32, 1.0_f32);
        for _ in 0..10 {
            let midpoint = failing.midpoint(passing);
            if passes(mix_oklab(color, self.text_endpoint, midpoint)) {
                passing = midpoint;
            } else {
                failing = midpoint;
            }
        }
        mix_oklab(color, self.text_endpoint, passing)
    }
}

pub(super) fn luminance(color: Color) -> f64 {
    let [r, g, b, _] = color.components.map(|channel| f64::from(channel.clamp(0.0, 1.0)).powf(2.4));
    0.212_672_9 * r + 0.715_152_2 * g + 0.072_175_0 * b
}

// APCA 0.0.98G-4g, using the same sRGB luminance and soft-black clamp as the core theme generator.
pub(super) fn contrast_lc(text: f64, background: f64) -> f64 {
    let soft_black = |y: f64| y + (0.022 - y).max(0.0).powf(1.414);
    let text = soft_black(text);
    let background = soft_black(background);
    if (background - text).abs() < 0.0005 {
        return 0.0;
    }
    let contrast = 1.14 * if background > text { background.powf(0.56) - text.powf(0.57) } else { background.powf(0.65) - text.powf(0.62) };
    if contrast.abs() < 0.1 { 0.0 } else { (contrast - 0.027 * contrast.signum()) * 100.0 }
}
