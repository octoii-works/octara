//! Gamut-aware accent derivation in OKLCH.

use color::{ColorSpace, DisplayP3, Oklch, Srgb};

use crate::model::surface::surface::WindowColorSpace;

use super::perceptual::{OklchColor, P3_LUMA, SRGB_LUMA, accent_offsets, accent_states, finite_or, map_to_gamut, oklch};
use super::{Color, ColorScheme, ColorToken, Theme, builtins};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct SystemAccent {
    pub(super) color: Color,
    surface: Color,
    scheme: ColorScheme,
}

impl SystemAccent {
    fn ramp(self) -> [(ColorToken, Color); 8] {
        accent_ramp::<Srgb>(self.color.convert::<Oklch>().discard_alpha(), SRGB_LUMA, self.scheme, self.surface)
    }
}

impl Theme {
    /// Replaces one token with an opaque, gamut-mapped OKLCH color.
    pub fn oklch_color(self, token: ColorToken, color: OklchColor) -> Self {
        self.color(token, map_to_gamut::<Srgb>(color).with_alpha(1.0))
    }

    /// Sets a fixed sRGB accent palette with a high-contrast foreground for its active states.
    pub fn with_accent(self, accent: OklchColor) -> Self {
        self.with_accent_in(accent, WindowColorSpace::Srgb)
    }

    /// Sets a fixed accent palette for a window's output gamut, preserving hue and lightness during
    /// gamut mapping. Midtone accents may shift in lightness to achieve |Lc| ≥ 60 for control text.
    ///
    /// Display P3 colors use extended sRGB coordinates in the renderer's working space.
    pub fn with_accent_in(self, accent: OklchColor, color_space: WindowColorSpace) -> Self {
        match color_space {
            WindowColorSpace::Srgb => self.derive_accent::<Srgb>(accent, SRGB_LUMA),
            WindowColorSpace::DisplayP3Extended => self.derive_accent::<DisplayP3>(accent, P3_LUMA),
        }
    }

    fn derive_accent<C: ColorSpace>(mut self, accent: OklchColor, luma: [f64; 3]) -> Self {
        for (token, color) in accent_ramp::<C>(accent, luma, self.scheme, self.palette.surface) {
            self.set_color(token, color);
        }
        self
    }

    pub(super) fn resolve_system_accent(&mut self, color: Option<Color>) {
        if !self.follows_system_accent {
            return;
        }
        let next = color.map(|color| SystemAccent { color, surface: self.palette.surface, scheme: self.scheme });
        if self.system_accent == next {
            return;
        }
        self.clear_system_accent();
        let (_, baseline) = builtins::system_palette(self.scheme, self.palette_contrast());
        if self.has_color_override(ColorToken::Accent) || self.palette.accent != baseline.accent {
            self.follows_system_accent = false;
            return;
        }
        if let Some(accent) = next {
            for (token, color) in accent.ramp() {
                if self.palette.token(token) != baseline.token(token) {
                    self.mark_color_override(token);
                }
                if !self.has_color_override(token) {
                    self.palette.set(token, color);
                }
            }
            self.system_accent = Some(accent);
        }
    }

    pub(super) fn clear_system_accent(&mut self) {
        let Some(accent) = self.system_accent.take() else { return };
        let (_, baseline) = builtins::system_palette(accent.scheme, self.palette_contrast());
        for (token, derived) in accent.ramp() {
            if self.has_color_override(token) {
                continue;
            }
            // A direct Palette edit can also replace a token while the host accent is active.
            if self.get(token) == derived {
                self.palette.set(token, baseline.token(token).expect("accent ramp token"));
            } else {
                self.mark_color_override(token);
            }
        }
    }

    fn has_color_override(&self, token: ColorToken) -> bool {
        token.builtin_index().is_some_and(|index| self.palette_overrides & (1 << index) != 0)
    }
}

fn accent_ramp<C: ColorSpace>(seed: OklchColor, luma: [f64; 3], scheme: ColorScheme, surface: Color) -> [(ColorToken, Color); 8] {
    let ([accent, hover, pressed], white_text, hue) = accent_states::<C>(seed, luma, accent_offsets);
    let [lightness, chroma, _] = seed.components;
    let lightness = finite_or(lightness, 0.5).clamp(0.0, 1.0);
    let chroma = finite_or(chroma, 0.0).clamp(0.0, 0.5);
    let surface_lightness = finite_or(surface.convert::<Oklch>().components[0], 0.5).clamp(0.0, 1.0);
    let swatch = |lightness, chroma, alpha| map_to_gamut::<C>(oklch(lightness, chroma, hue)).convert::<Srgb>().with_alpha(alpha);
    let tint = |weight| swatch(surface_lightness + (lightness - surface_lightness) * weight, chroma * weight, 1.0);
    let accent = accent.convert::<Srgb>().with_alpha(1.0);
    let (focus, selection) = match scheme {
        ColorScheme::Light => {
            let focus = if lightness > 0.81 { swatch(0.81, chroma, 1.0) } else { accent };
            (focus, swatch(lightness.min(0.81) + 0.092, chroma * 0.75, 0.27))
        }
        ColorScheme::Dark => {
            let tint_lightness = lightness.max(0.50);
            (swatch((tint_lightness + 0.045).min(1.0), chroma * 0.83, 1.0), swatch(tint_lightness - 0.058, chroma * 0.75, 0.35))
        }
    };
    [
        (ColorToken::Accent, accent),
        (ColorToken::AccentHover, hover.convert::<Srgb>().with_alpha(1.0)),
        (ColorToken::AccentPressed, pressed.convert::<Srgb>().with_alpha(1.0)),
        (ColorToken::AccentSubtle, tint(0.16)),
        (ColorToken::AccentBorder, tint(0.72)),
        (ColorToken::OnAccent, if white_text { Color::WHITE } else { Color::BLACK }),
        (ColorToken::Focus, focus),
        (ColorToken::Selection, selection),
    ]
}

#[cfg(test)]
mod tests {
    use super::super::perceptual::{contrast_lc, display_luminance};
    use super::super::{SystemPreferences, rgb};
    use super::*;

    #[test]
    fn host_accent_rebases_the_ramp_and_restores_system_blue() {
        let mut theme = Theme::default();
        let seed = rgb(0x9855cd);
        let mut light_palette = None;
        for scheme in [ColorScheme::Light, ColorScheme::Dark, ColorScheme::Light] {
            theme.resolve_system_preferences(&SystemPreferences { color_scheme: scheme, accent_color: Some(seed), ..Default::default() });
            let baseline = Theme::system(scheme);
            let expected = baseline.clone().with_accent(seed.convert::<Oklch>().discard_alpha());
            assert_eq!(theme.palette, expected.palette);
            for token in [ColorToken::Accent, ColorToken::AccentHover, ColorToken::AccentPressed] {
                let luminance = |color: Color| display_luminance(color.discard_alpha(), SRGB_LUMA);
                assert!(contrast_lc(luminance(theme.palette.on_accent), luminance(theme.get(token))).abs() >= 60.0);
            }
            assert_ne!(theme.palette.accent, baseline.palette.accent);
            assert_ne!(theme.palette.focus, baseline.palette.focus);
            assert_ne!(theme.palette.selection, baseline.palette.selection);
            match (scheme, light_palette) {
                (ColorScheme::Light, None) => light_palette = Some(theme.palette),
                (ColorScheme::Light, Some(light)) => assert_eq!(theme.palette, light),
                (ColorScheme::Dark, Some(light)) => {
                    assert_ne!(theme.palette.accent_subtle, light.accent_subtle);
                    assert_ne!(theme.palette.accent_border, light.accent_border);
                    assert_ne!(theme.palette.selection, light.selection);
                }
                _ => unreachable!(),
            }
        }
        theme.resolve_system_preferences(&SystemPreferences::default());
        assert_eq!(theme, Theme::default());
    }

    #[test]
    fn host_accent_preserves_manual_tokens_even_after_detaching_a_resolved_theme() {
        let seed = rgb(0x9855cd);
        let focus = Theme::system(ColorScheme::Light).palette.focus;
        let selection = rgb(0x911a60).with_alpha(0.5);
        let mut theme = Theme::default().color(ColorToken::Focus, focus);
        theme.resolve_system_preferences(&SystemPreferences { accent_color: Some(seed), ..Default::default() });
        theme.palette.selection = selection;

        let mut explicit = theme.clone().color(ColorToken::Accent, rgb(0xd45200));
        explicit.resolve_system_preferences(&SystemPreferences {
            color_scheme: ColorScheme::Dark,
            accent_color: Some(rgb(0x258461)),
            ..Default::default()
        });
        assert_eq!(
            explicit.palette,
            Theme::system(ColorScheme::Dark)
                .color(ColorToken::Accent, rgb(0xd45200))
                .color(ColorToken::Focus, focus)
                .color(ColorToken::Selection, selection)
                .palette
        );

        theme.resolve_system_preferences(&SystemPreferences { color_scheme: ColorScheme::Dark, ..Default::default() });
        assert_eq!(
            theme.palette,
            Theme::system(ColorScheme::Dark).color(ColorToken::Focus, focus).color(ColorToken::Selection, selection).palette
        );
    }

    #[test]
    fn system_preferences_with_or_without_an_accent_round_trip() {
        let legacy = serde_json::from_str::<SystemPreferences>(r#"{"color_scheme":"Dark"}"#).unwrap();
        assert_eq!(legacy, SystemPreferences { color_scheme: ColorScheme::Dark, ..Default::default() });
        assert!(serde_json::to_value(&legacy).unwrap().get("accent_color").is_none());

        let accented = SystemPreferences { accent_color: Some(rgb(0x9855cd)), ..legacy };
        let encoded = serde_json::to_string(&accented).unwrap();
        assert_eq!(serde_json::from_str::<SystemPreferences>(&encoded).unwrap(), accented);
    }

    #[test]
    fn accent_states_meet_contrast_in_their_output_gamut() {
        for [l, c, h] in [[0.0, 0.0, 0.0], [0.50, 0.3, 251.0], [0.65, 0.35, 145.0], [0.9, 0.15, 100.0], [1.0, 0.0, 0.0]] {
            for (color_space, weights) in [(WindowColorSpace::Srgb, SRGB_LUMA), (WindowColorSpace::DisplayP3Extended, P3_LUMA)] {
                let theme = Theme::system(crate::model::theme::ColorScheme::Dark).with_accent_in(oklch(l, c, h), color_space);
                let text_luminance = if theme.get(ColorToken::OnAccent) == Color::WHITE { 1.0 } else { 0.0 };
                let contrast = |color: Color| {
                    let y = match color_space {
                        WindowColorSpace::Srgb => display_luminance(color.discard_alpha(), weights),
                        WindowColorSpace::DisplayP3Extended => display_luminance(color.convert::<DisplayP3>().discard_alpha(), weights),
                    };
                    contrast_lc(text_luminance, y).abs()
                };
                let states = [ColorToken::Accent, ColorToken::AccentHover, ColorToken::AccentPressed].map(|token| theme.get(token));
                assert_ne!(states[0], states[1]);
                assert_ne!(states[1], states[2]);
                for state in states {
                    assert!(contrast(state) >= 60.0);
                    if state.components[..3].iter().all(|channel| (0.0..=1.0).contains(channel)) {
                        let [r, g, b, a] = state.to_rgba8().to_u8_array();
                        assert!(contrast(Color::from_rgba8(r, g, b, a)) >= 60.0);
                    }
                }
            }
        }
    }

    #[test]
    fn accent_tints_and_p3_keep_their_perceptual_hue() {
        let accent = oklch(0.7, 0.28, 145.0);
        let srgb = Theme::system(crate::model::theme::ColorScheme::Light).with_accent(accent);
        let p3 = Theme::system(crate::model::theme::ColorScheme::Light).with_accent_in(accent, WindowColorSpace::DisplayP3Extended);
        let chroma = |theme: &Theme| theme.get(ColorToken::Accent).convert::<Oklch>().components[1];
        assert!(chroma(&p3) > chroma(&srgb));
        let subtle = srgb.get(ColorToken::AccentSubtle).convert::<Oklch>().components;
        let border = srgb.get(ColorToken::AccentBorder).convert::<Oklch>().components;
        assert!(subtle[1] < border[1]);
        assert!((subtle[2] - 145.0).abs() < 0.05);
        assert!((border[2] - 145.0).abs() < 0.05);
    }

    #[test]
    fn contrast_lc_matches_polarity_and_reference_endpoints() {
        assert!((contrast_lc(0.0, 1.0) - 106.04).abs() < 0.01);
        assert!((contrast_lc(1.0, 0.0) + 107.88).abs() < 0.01);
        assert_eq!(contrast_lc(0.5, 0.5), 0.0);
    }
}
