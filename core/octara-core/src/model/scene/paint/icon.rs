//! Explicit vector and platform symbol sources.

use super::{FillRule, Path, PathStyle};
use crate::model::scene::geometry::Rect;
use crate::model::surface::host::capabilities::HostSurfaceKind;
use crate::model::surface::resource::{Image, ResourceRef};
use crate::model::theme::Color;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// The source of an authored icon.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum Icon {
    Vector(VectorIcon),
    Symbol(SymbolIcon),
    /// A native image that stays within the current process.
    #[serde(skip)]
    Resource(ResourceRef<Image>),
}

impl From<ResourceRef<Image>> for Icon {
    fn from(resource: ResourceRef<Image>) -> Self {
        Self::Resource(resource)
    }
}

impl From<VectorIcon> for Icon {
    fn from(icon: VectorIcon) -> Self {
        Self::Vector(icon)
    }
}

impl From<SymbolIcon> for Icon {
    fn from(symbol: SymbolIcon) -> Self {
        Self::Symbol(symbol)
    }
}

/// One paintable shape in the icon's coordinate system.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct IconShape {
    #[serde(with = "path_commands")]
    pub path: Path,
    pub style: PathStyle,
}

/// An authored vector icon tinted by the current foreground color.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct VectorIcon {
    pub name: Arc<str>,
    pub view_box: Rect,
    pub shapes: Arc<[IconShape]>,
}

impl VectorIcon {
    pub fn new(name: impl Into<Arc<str>>, view_box: Rect, shapes: impl Into<Arc<[IconShape]>>) -> Self {
        Self { name: name.into(), view_box, shapes: shapes.into() }
    }

    /// An icon from a single filled path on a 24-unit grid.
    pub fn path(path: Path) -> Self {
        Self::new("path", Rect::new(0.0, 0.0, 24.0, 24.0), [IconShape { path, style: PathStyle::Fill(FillRule::NonZero) }])
    }

    fn with_stroke_width(mut self, width: f32) -> Self {
        for shape in Arc::make_mut(&mut self.shapes) {
            if let PathStyle::Stroke(stroke) = &mut shape.style {
                stroke.width = width;
            }
        }
        self
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SymbolWeight {
    UltraLight,
    Thin,
    Light,
    #[default]
    Regular,
    Medium,
    Semibold,
    Bold,
    Heavy,
    Black,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SymbolScale {
    Small,
    #[default]
    Medium,
    Large,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SymbolRendering {
    #[default]
    Monochrome,
    Hierarchical,
    Palette(Vec<Color>),
    Multicolor,
}

/// Explicit platform symbol identifiers with an optional authored vector fallback.
#[derive(Clone, Default, PartialEq, Debug, Serialize, Deserialize)]
pub struct SymbolIcon {
    pub apple: Option<Arc<str>>,
    pub windows: Option<char>,
    pub linux: Option<Arc<str>>,
    pub android: Option<Arc<str>>,
    pub weight: SymbolWeight,
    pub scale: SymbolScale,
    pub rendering: SymbolRendering,
    pub fallback: Option<VectorIcon>,
}

impl SymbolIcon {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn apple(mut self, name: impl Into<Arc<str>>) -> Self {
        self.apple = Some(name.into());
        self
    }

    pub fn windows(mut self, code_point: char) -> Self {
        self.windows = Some(code_point);
        self
    }

    pub fn linux(mut self, name: impl Into<Arc<str>>) -> Self {
        self.linux = Some(name.into());
        self
    }

    pub fn android(mut self, key: impl Into<Arc<str>>) -> Self {
        self.android = Some(key.into());
        self
    }

    pub fn weight(mut self, weight: SymbolWeight) -> Self {
        self.weight = weight;
        self
    }

    pub fn scale(mut self, scale: SymbolScale) -> Self {
        self.scale = scale;
        self
    }

    pub fn rendering(mut self, rendering: SymbolRendering) -> Self {
        self.rendering = rendering;
        self
    }

    pub fn fallback(mut self, fallback: VectorIcon) -> Self {
        self.fallback = Some(fallback);
        self
    }

    /// The platform identifier used in a missing symbol diagnostic.
    pub fn platform_identifier(&self, surface: HostSurfaceKind) -> Option<String> {
        match surface {
            HostSurfaceKind::MacOs | HostSurfaceKind::Ios => self.apple.as_deref().map(str::to_owned),
            HostSurfaceKind::Windows => self.windows.map(|code| format!("U+{:04X}", u32::from(code))),
            HostSurfaceKind::Linux => self.linux.as_deref().map(str::to_owned),
            HostSurfaceKind::Android => self.android.as_deref().map(str::to_owned),
            HostSurfaceKind::Web | HostSurfaceKind::Tui | HostSurfaceKind::Headless => None,
        }
    }
}

/// The icon retained by a node or an inline attachment.
#[derive(Clone, PartialEq, Debug)]
pub struct NodeIcon(pub Icon);

impl NodeIcon {
    pub fn new(icon: &Icon, stroke_width: Option<f32>) -> Self {
        let mut icon = icon.clone();
        if let Some(width) = stroke_width {
            match &mut icon {
                Icon::Vector(vector) => *vector = vector.clone().with_stroke_width(width),
                Icon::Symbol(symbol) => symbol.fallback = symbol.fallback.take().map(|vector| vector.with_stroke_width(width)),
                Icon::Resource(_) => {}
            }
        }
        Self(icon)
    }

    pub fn vector(&self) -> Option<&VectorIcon> {
        match &self.0 {
            Icon::Vector(vector) => Some(vector),
            Icon::Symbol(symbol) => symbol.fallback.as_ref(),
            Icon::Resource(_) => None,
        }
    }

    pub fn symbol(&self) -> Option<&SymbolIcon> {
        match &self.0 {
            Icon::Vector(_) | Icon::Resource(_) => None,
            Icon::Symbol(symbol) => Some(symbol),
        }
    }
}

mod path_commands {
    use super::*;
    use crate::model::scene::paint::PathCmd;

    pub fn serialize<S: serde::Serializer>(path: &Path, serializer: S) -> Result<S::Ok, S::Error> {
        path.commands().serialize(serializer)
    }

    pub fn deserialize<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Path, D::Error> {
        Vec::<PathCmd>::deserialize(deserializer).map(Path::from_commands)
    }
}
