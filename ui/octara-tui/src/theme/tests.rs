use super::palette::{contrast_lc, luminance};
use super::*;
use octara_core::model::theme::{ThemeSeed as CoreSeed, oklch};

#[test]
fn system_themes_use_the_shared_palette() {
    for scheme in [ColorScheme::Dark, ColorScheme::Light] {
        let theme = TuiTheme::for_scheme(scheme);
        assert_eq!(theme, TuiTheme::studio(scheme));
        assert_eq!(theme, TuiTheme::from_theme(&Theme::system(scheme)));
        check_palette(theme, scheme);
    }
}

#[test]
fn builtin_presets_meet_contrast_floors_and_stay_distinct() {
    for scheme in [ColorScheme::Dark, ColorScheme::Light] {
        let studio = TuiTheme::studio(scheme);
        let warm = TuiTheme::warm_ink(scheme);
        let midnight = TuiTheme::midnight(scheme);
        for theme in [studio, warm, midnight] {
            check_palette(theme, scheme);
        }
        assert_ne!(studio.accent, warm.accent);
        assert_ne!(studio.canvas, midnight.canvas);
        assert_ne!(warm.canvas, midnight.canvas);
        assert!(warm.accent.components[0] > warm.accent.components[2], "warm_ink should stay amber-warm");
        assert!(midnight.canvas.components[2] >= midnight.canvas.components[0], "midnight should lean indigo-cool");
    }
}

#[test]
fn purple_core_seed_changes_accent_roles_and_retains_contrast() {
    for scheme in [ColorScheme::Light, ColorScheme::Dark] {
        let seed = CoreSeed { accent: oklch(0.58, 0.18, 310.0), neutral_hue: 310.0, ..CoreSeed::system(scheme) };
        let purple = TuiTheme::from_theme(&Theme::from_seed(seed));
        let system = TuiTheme::for_scheme(scheme);
        assert_ne!(purple.accent, system.accent);
        assert_ne!(purple.accent_surface, system.accent_surface);
        assert_ne!(purple.accent_foreground, system.accent_foreground);
        assert_ne!(purple.selection, system.selection);
        assert_ne!(purple.syntax.keyword, system.syntax.keyword);
        let [r, g, b, _] = purple.accent.components;
        assert!(b > g && r > g, "expected purple accent, got {:?}", purple.accent);
        check_palette(purple, scheme);
    }
}

#[test]
fn low_contrast_palette_overrides_are_lifted_to_terminal_floors() {
    for scheme in [ColorScheme::Light, ColorScheme::Dark] {
        let mut core = Theme::system(scheme);
        let low_contrast = core.palette.surface;
        core.palette.label = low_contrast;
        core.palette.label_secondary = low_contrast;
        core.palette.label_tertiary = low_contrast;
        core.palette.label_quaternary = low_contrast;
        core.palette.accent = low_contrast;
        check_palette(TuiTheme::from_theme(&core), scheme);
    }
}

#[test]
fn tui_seed_retains_its_canvas_and_accent_inputs() {
    let seed = ThemeSeed { polarity: ColorScheme::Dark, canvas: rgb(0x191521).with_alpha(0.5), accent: rgb(0x9664da) };
    let theme = TuiTheme::from_seed(seed);
    assert_eq!(theme.canvas, seed.canvas.with_alpha(1.0));
    assert_eq!(theme.accent, seed.accent);
}

fn check_palette(theme: TuiTheme, scheme: ColorScheme) {
    let [canvas, surface, elevated] = [theme.canvas, theme.surface, theme.elevated].map(luminance);
    assert!(canvas < surface && surface < elevated, "{scheme:?}: {canvas} < {surface} < {elevated}");

    // Measure the same rounded sRGB channel values used by the terminal host.
    let displayed = |color: Color| luminance(Color::new(color.components.map(|channel| (channel * 255.0).round() / 255.0)));
    let check = |role, text, background, minimum| {
        let lc = contrast_lc(displayed(text), displayed(background));
        let lc = if scheme == ColorScheme::Dark { -lc } else { lc };
        assert!(lc >= minimum, "{scheme:?} {role}: Lc {lc:.2} below {minimum}");
    };
    for background in [theme.canvas, theme.surface] {
        check("primary", theme.primary, background, 75.0);
        check("secondary", theme.secondary, background, 50.0);
        check("muted", theme.muted, background, 35.0);
        check("subtle", theme.subtle, background, 30.0);
    }
    for (role, text) in [("accent", theme.accent), ("success", theme.success), ("warning", theme.warning), ("danger", theme.danger)] {
        check(role, text, theme.surface, 45.0);
    }
    check("diff_added_word", theme.diff_added_word, theme.diff_added_bg, 55.0);
    check("diff_removed_word", theme.diff_removed_word, theme.diff_removed_bg, 55.0);
    check("accent_foreground", theme.accent_foreground, theme.accent_surface, 55.0);
}
