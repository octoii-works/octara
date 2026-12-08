//! Host surface identity and native presentation capabilities.

use crate::model::scene::geometry::Size;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HostSurfaceKind {
    MacOs,
    Ios,
    Android,
    Windows,
    Linux,
    Web,
    Tui,
    #[default]
    Headless,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlatformLook {
    Apple,
    Fluent,
    Material,
    #[default]
    Neutral,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostCapabilities {
    pub surface: HostSurfaceKind,
    pub look: PlatformLook,
    pub native_popup_menu: bool,
    pub native_alert: bool,
    pub native_date_picker: bool,
    pub native_color_picker: bool,
    pub native_sheet: bool,
    pub native_popover: bool,
    pub native_symbols: bool,
    pub native_toolbar: bool,
    pub native_nav_bar: bool,
    pub native_tab_bar: bool,
    pub surface_materials: bool,
    #[serde(default)]
    pub registered_views: BTreeSet<String>,
}

impl HostCapabilities {
    pub fn supports_view(&self, kind: &str) -> bool {
        self.registered_views.contains(kind)
    }

    pub fn for_surface(surface: HostSurfaceKind) -> Self {
        let look = match surface {
            HostSurfaceKind::MacOs | HostSurfaceKind::Ios => PlatformLook::Apple,
            HostSurfaceKind::Windows => PlatformLook::Fluent,
            HostSurfaceKind::Android => PlatformLook::Material,
            _ => PlatformLook::Neutral,
        };
        Self { surface, look, ..Default::default() }
    }
}

/// Standard logical control sizes, published before the first layout.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct HostControlMetrics {
    pub switch: Size,
    pub slider_height: f32,
    pub slider_track_height: f32,
    pub slider_thumb: Size,
    pub segmented_height: f32,
    pub spinner: Size,
    pub progress_height: f32,
    pub button_height: f32,
    pub text_field_height: f32,
    pub checkbox: Size,
    pub radio: Size,
    pub navigation_bar_height: f32,
    pub tab_bar_height: f32,
}
