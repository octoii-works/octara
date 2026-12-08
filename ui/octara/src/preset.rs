//! Additive authoring profiles. The application selects its host independently.

#[cfg(feature = "preset-mobile")]
pub mod mobile {
    use crate::{SurfaceOptions, SurfaceViewport};

    /// Uses the host's scale and safe area with touch interaction enabled.
    pub fn window_options(viewport: SurfaceViewport) -> SurfaceOptions {
        SurfaceOptions { viewport, touch: true, ..SurfaceOptions::default() }
    }
}

#[cfg(feature = "preset-web-lite")]
pub mod web_lite {
    use crate::{SurfaceOptions, SurfaceViewport};

    /// Uses DOM-supplied viewport geometry and pointer capabilities.
    pub fn window_options(viewport: SurfaceViewport, touch: bool) -> SurfaceOptions {
        SurfaceOptions { viewport, touch, ..SurfaceOptions::default() }
    }
}

#[cfg(feature = "preset-tui")]
pub mod tui {
    use crate::{Material, MaterialStyle, Theme};

    pub fn material(theme: &Theme, token: Material) -> MaterialStyle {
        token.resolve(theme, true, 0.0, true)
    }
}

#[cfg(feature = "preset-dst")]
pub mod dst {
    use crate::{App, HostEngine, SurfaceId, SurfaceOptions};

    /// Builds a manually advanced app with an explicit namespace, seeded
    /// randomness, and the default inline worker executor.
    pub fn app(namespace: [u64; 2], seed: u64, engine: impl Fn(SurfaceId, &SurfaceOptions) -> Box<dyn HostEngine> + 'static) -> App {
        let mut app = App::with_namespace(namespace, engine);
        app.runtime_mut().init_deterministic_random(seed);
        app
    }
}
