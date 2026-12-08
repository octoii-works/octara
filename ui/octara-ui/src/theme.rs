pub(crate) mod builder;
pub mod feedback;
pub use octara_headless::locale;
pub mod parts;

/// Applies an external theme pack to a Kit component subtree.
pub fn theme_pack<C>(root: octara::El<C>, pack: &impl octara::ThemePack, scheme: octara::ColorScheme) -> octara::El<C> {
    let theme = pack.theme(scheme);
    root.theme(move |inherited| *inherited = theme.clone())
}

/// Appearance values scoped to a Kit component subtree.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct KitTheme {
    pub glyphs: crate::UiGlyphSet,
}

impl KitTheme {
    pub fn get(build: &octara::BuildCx<'_>) -> Self {
        build.env_key::<KitThemeKey>().unwrap_or_default()
    }
}

pub struct KitThemeKey;

impl octara::EnvKey for KitThemeKey {
    type Value = KitTheme;
}
