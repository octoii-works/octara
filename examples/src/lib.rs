//! Example applications shared by headless tests and native launchers.

use octara::prelude::{Size, SurfaceOptions, SurfacePresentation, SurfaceViewport};
use std::sync::Arc;

pub mod album_back;
pub mod apps;
mod artwork;
pub mod capture;
pub mod failure;
pub mod panel_scroll;
pub mod rename;
pub mod showcase;
pub mod storybook;

pub fn window_options(title: impl Into<Arc<str>>, width: f32, height: f32) -> SurfaceOptions {
    SurfaceOptions {
        presentation: SurfacePresentation { title: title.into(), ..Default::default() },
        viewport: SurfaceViewport {
            size: Size::new(width, height),
            scale: 1.0,
            safe_area: None,
            keyboard_inset: 0.0,
            ..Default::default()
        },
        touch: cfg!(target_os = "ios"),
        ..Default::default()
    }
}
