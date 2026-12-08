//! The shared Projects workspace and its reference UI.

pub mod model;
pub mod store;
mod ui;

use model::Workspace;
use octara::prelude::*;
use store::Store;

/// The initial workspace and optional save location.
#[derive(Default)]
pub struct Options {
    pub workspace: Workspace,
    pub store: Option<Store>,
}

pub fn window_options() -> SurfaceOptions {
    let mut options = SurfaceOptions::default();
    options.presentation.title = "Octara Projects".into();
    options.viewport.size = Size::new(1440.0, 1000.0);
    options
}

/// The stable, in-memory entry for the inspector and screenshot tools.
pub fn startup() -> AppDefinition {
    definition(Options::default())
}

/// Opens the local workspace used by the native application.
pub fn app() -> Result<AppDefinition, String> {
    let store = Store::default_path().map(Store::new);
    let workspace = store.as_ref().map(Store::load).transpose().map_err(|error| error.to_string())?.unwrap_or_default();
    Ok(definition(Options { workspace, store }))
}

pub fn definition(options: Options) -> AppDefinition {
    AppDefinition::new().surface(SurfaceDefinition::new(window_options(), move |build| root(build, options)))
}

pub fn root(build: &mut BuildCx<'_>, options: Options) -> El {
    ui::root(build, options)
}
