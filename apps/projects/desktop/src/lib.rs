//! Native entry points for Octara Projects.

use octara::AppDefinition;

fn with_platform_modules(definition: AppDefinition) -> AppDefinition {
    #[cfg(target_os = "macos")]
    let definition = definition.map_windows(|window| {
        use octara::prelude::{Point, TitlebarStyle};
        window.configure_options(|options| {
            options.titlebar = TitlebarStyle::HiddenInset { traffic_light_offset: Some(Point::new(14.0, 18.0)) };
        })
    });
    definition.with_module(octara_modules::picker::module())
}

/// Deterministic startup for Inspect and GPU capture.
pub fn startup() -> AppDefinition {
    with_platform_modules(octara_projects::startup())
}

/// Open the locally persisted workspace for the native host.
pub fn app() -> Result<AppDefinition, String> {
    octara_projects::app().map(with_platform_modules)
}
