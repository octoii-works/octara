//! Host-independent window presentation, geometry, and system preferences.

pub use crate::model::scene::geometry::SurfaceViewport;
use crate::model::scene::geometry::{Point, Rect, Size};
pub use crate::model::scene::identity::SurfaceId;
use crate::model::scene::paint::Icon;
use crate::model::surface::menu::Menu;
use crate::model::theme::{Color, ColorScheme, Theme};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Appearance and accessibility preferences supplied by the host.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SystemPreferences {
    pub color_scheme: ColorScheme,
    /// The host accent in sRGB, when supplied by the platform.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accent_color: Option<Color>,
    pub reduced_motion: bool,
    pub reduced_transparency: bool,
    /// Host baseline for glass opacity, from clear to opaque. Themes may override it.
    #[serde(skip_serializing_if = "is_clear_glass")]
    pub glass_opacity: f32,
    /// Preferred language as a BCP 47 tag.
    pub locale: Arc<str>,
    /// Preferred text size relative to the platform's default.
    pub text_scale: f32,
    pub high_contrast: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub bold_text: bool,
    /// Normalized contrast strength for glyph coverage.
    #[serde(skip_serializing_if = "is_default_font_contrast")]
    pub font_contrast: f32,
    #[serde(skip_serializing_if = "TextHintingPreference::is_auto")]
    pub font_hinting: TextHintingPreference,
}

impl Default for SystemPreferences {
    fn default() -> Self {
        Self {
            color_scheme: ColorScheme::default(),
            accent_color: None,
            reduced_motion: false,
            reduced_transparency: false,
            glass_opacity: 0.0,
            locale: Arc::from("en-US"),
            text_scale: 1.0,
            high_contrast: false,
            bold_text: false,
            font_contrast: 1.0,
            font_hinting: TextHintingPreference::Auto,
        }
    }
}

fn is_default_font_contrast(value: &f32) -> bool {
    *value == 1.0
}

fn is_clear_glass(value: &f32) -> bool {
    *value == 0.0
}

/// Host preference for grayscale font grid fitting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextHintingPreference {
    #[default]
    Auto,
    None,
    Slight,
    Full,
}

impl TextHintingPreference {
    fn is_auto(&self) -> bool {
        *self == Self::Auto
    }
}

/// Color space of the window's presentation surface.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WindowColorSpace {
    #[default]
    Srgb,
    /// Wide-gamut output with extended headroom when the surface supports it.
    DisplayP3Extended,
}

/// The desktop stacking priority of a window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowLevel {
    #[default]
    Normal,
    Floating,
    AlwaysOnTop,
}

/// The presentation shared by the retained tree, renderer and host window.
#[derive(Clone, Debug, PartialEq)]
pub struct SurfacePresentation {
    pub title: Arc<str>,
    pub theme: Theme,
    pub material: WindowMaterial,
    pub status_bar: StatusBarStyle,
    pub level: WindowLevel,
}

impl Default for SurfacePresentation {
    fn default() -> Self {
        Self {
            title: "Octara".into(),
            theme: Theme::default(),
            material: WindowMaterial::default(),
            status_bar: StatusBarStyle::default(),
            level: WindowLevel::default(),
        }
    }
}

/// Urgency of a request to draw attention to the application.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UserAttention {
    Informational,
    Critical,
}

/// Live window bounds and presentation state.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SurfaceGeometry {
    /// Top-left of the outer window in screen coordinates, when available.
    pub position: Option<Point>,
    /// Content size in logical pixels.
    pub size: Size,
    /// Device pixels per logical pixel.
    pub scale: f32,
    /// Maximum available luminance relative to SDR white on the current display.
    #[serde(default = "sdr_headroom", skip_serializing_if = "has_sdr_headroom")]
    pub edr_headroom: f32,
    pub maximized: bool,
    pub fullscreen: bool,
}

fn sdr_headroom() -> f32 {
    1.0
}

fn has_sdr_headroom(value: &f32) -> bool {
    *value == sdr_headroom()
}

impl Default for SurfaceGeometry {
    fn default() -> Self {
        Self { position: None, size: Size::default(), scale: 0.0, edr_headroom: sdr_headroom(), maximized: false, fullscreen: false }
    }
}

/// Updates only the supplied window properties. Hosts report the accepted
/// values through `SurfaceGeometry`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SurfaceGeometryRequest {
    pub position: Option<Point>,
    pub size: Option<Size>,
    pub maximized: Option<bool>,
    pub fullscreen: Option<bool>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TitlebarStyle {
    #[default]
    System,
    /// Content extends under the titlebar. The optional offset positions the
    /// leading window button from the top-left of the content area.
    HiddenInset { traffic_light_offset: Option<Point> },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowMaterial {
    #[default]
    Opaque,
    Platform(super::material::SurfaceMaterial),
}

/// Appearance of the iOS status bar's foreground content.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StatusBarStyle {
    /// Choose a contrasting foreground from the window theme's color scheme.
    #[default]
    Auto,
    Light,
    Dark,
    Hidden,
}

/// Chrome occupied within the content area, measured in logical pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SurfaceChromeMetrics {
    pub titlebar_height: f32,
    pub traffic_light_rect: Option<Rect>,
    pub leading_inset: f32,
    pub trailing_inset: f32,
    pub navigation_bar_height: f32,
    pub tab_bar_height: f32,
}

/// The native chrome declared by the application for one window.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SurfaceChrome {
    pub taskbar_progress: Option<TaskbarProgress>,
    pub toolbar: Option<WindowToolbar>,
    pub nav_bar: Option<NavigationBar>,
    pub tab_bar: Option<TabBar>,
    pub represented_url: Option<String>,
    pub document_edited: bool,
    pub tabbing: WindowTabbing,
    pub tab_group: Option<String>,
}

/// How an AppKit window participates in native window tabs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WindowTabbing {
    Automatic,
    Preferred,
    #[default]
    Disallowed,
}

/// Progress shown on the host taskbar or Dock.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TaskbarProgress {
    Indeterminate,
    Normal(f32),
    Paused(f32),
    Error(f32),
}

/// Items in the window's native toolbar, in authoring order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WindowToolbar {
    pub items: Vec<ToolbarItem>,
}

impl WindowToolbar {
    pub fn new(items: impl IntoIterator<Item = ToolbarItem>) -> Self {
        Self { items: items.into_iter().collect() }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ToolbarItem {
    Button {
        shares_background: bool,
        id: String,
        label: String,
        icon: Option<Icon>,
        enabled: bool,
    },
    Menu {
        shares_background: bool,
        id: String,
        label: String,
        icon: Option<Icon>,
        menu: Menu,
    },
    Search {
        id: String,
        placeholder: String,
        text: String,
    },
    Segmented {
        id: String,
        segments: Vec<ToolbarSegment>,
        selected: Option<usize>,
    },
    /// Tracks the window-local horizontal coordinate of an authored split pane.
    TrackingSeparator {
        id: String,
        position: f32,
    },
    Space,
    FlexibleSpace,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ToolbarSegment {
    pub label: String,
    pub icon: Option<Icon>,
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChromeAction {
    ToolbarButton { id: String },
    ToolbarMenu { id: String, item: String },
    ToolbarSearch { id: String, text: String },
    ToolbarSegment { id: String, selected: usize },
    NavigationButton { id: String },
    NavigationMenu { id: String, item: String },
    NavigationSearch { id: String, text: String },
    TabSelected { id: String },
}

/// The native navigation controls over the window's content canvas.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NavigationBar {
    pub title: String,
    pub subtitle: Option<String>,
    pub leading: Vec<NavigationBarItem>,
    pub trailing: Vec<NavigationBarItem>,
    pub search: Option<NavigationSearch>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct NavigationBarItem {
    pub id: String,
    pub label: String,
    pub icon: Option<Icon>,
    pub menu: Option<Menu>,
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct NavigationSearch {
    pub id: String,
    pub placeholder: String,
    pub text: String,
}

/// A controlled native bar for selecting a section.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TabBar {
    pub items: Vec<TabBarItem>,
    pub selected: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TabBarItem {
    pub id: String,
    pub label: String,
    pub icon: Option<Icon>,
    pub selected_icon: Option<Icon>,
    pub badge: Option<String>,
    pub enabled: bool,
}

/// A presentation surface and its relationship with other surfaces.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum SurfaceKind {
    Window(WindowSpec),
    Panel(PanelSpec),
    Sheet { parent: SurfaceId, spec: SheetSpec },
    Popover { parent: SurfaceId, anchor: Rect, spec: PopoverSpec },
    MenuBarExtra { item_id: String, spec: PopoverSpec },
}

impl Default for SurfaceKind {
    fn default() -> Self {
        Self::Window(WindowSpec)
    }
}

impl SurfaceKind {
    pub fn parent(&self) -> Option<SurfaceId> {
        match self {
            Self::Sheet { parent, .. } | Self::Popover { parent, .. } => Some(*parent),
            _ => None,
        }
    }

    pub fn is_panel(&self) -> bool {
        matches!(self, Self::Panel(_))
    }

    pub fn is_non_activating_panel(&self) -> bool {
        matches!(self, Self::Panel(PanelSpec { non_activating: true }))
    }
}

/// A regular top-level window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowSpec;

/// A desktop utility surface with an optional non-activating window policy.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PanelSpec {
    pub non_activating: bool,
}

impl Default for PanelSpec {
    fn default() -> Self {
        Self { non_activating: true }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SheetSpec {
    pub detents: Vec<SheetDetent>,
    pub selected_detent: Option<SheetDetent>,
    pub drag_indicator: DragIndicatorVisibility,
    pub corner_radius: Option<f32>,
    pub background_interaction: BackgroundInteraction,
    pub material: Option<super::material::SurfaceMaterial>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum SheetDetent {
    FitContent,
    Medium,
    #[default]
    Large,
    Fraction(f32),
    Height(f32),
}

impl SheetDetent {
    /// Resolve a preferred detent against usable height in surface-local logical pixels.
    pub fn resolve(self, available: f32, content: f32) -> f32 {
        let preferred = match self {
            Self::FitContent => content,
            Self::Medium => available * 0.5,
            Self::Large => available,
            Self::Fraction(fraction) => available * fraction,
            Self::Height(height) => height,
        };
        let available = if available.is_finite() { available.max(1.0) } else { 1.0 };
        if preferred.is_finite() { preferred.clamp(1.0, available) } else { available }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum DragIndicatorVisibility {
    #[default]
    Automatic,
    Visible,
    Hidden,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum BackgroundInteraction {
    #[default]
    Dimmed,
    Interactive,
    UpThrough(SheetDetent),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PopoverSpec {
    pub edge: PopoverEdge,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PopoverEdge {
    Top,
    #[default]
    Bottom,
    Leading,
    Trailing,
}
