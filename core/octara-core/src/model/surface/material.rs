//! Materials composited by the operating system beneath a scene node.

use crate::model::scene::{geometry::Rect, identity::NodeId};
use crate::model::theme::Color;
use serde::{Deserialize, Serialize};

/// A material supplied by the containing platform surface.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SurfaceMaterial {
    Sidebar,
    UnderWindow,
    Popover,
    Hud,
    Acrylic,
    Mica,
    MicaAlt,
    Glass { style: GlassStyle, tint: Option<Color>, interactive: bool, group: Option<u64> },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GlassStyle {
    #[default]
    Regular,
    Clear,
}

/// Groups Liquid Glass elements on the same surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GlassEffectContainer {
    id: u64,
}

impl GlassEffectContainer {
    pub const fn new(id: u64) -> Self {
        Self { id }
    }

    pub const fn material(self, style: GlassStyle, tint: Option<Color>, interactive: bool) -> SurfaceMaterial {
        SurfaceMaterial::Glass { style, tint, interactive, group: Some(self.id) }
    }
}

/// A surface material projected alongside the frame's pixels and native views.
#[derive(Clone, Debug, PartialEq)]
pub struct MaterialPlacement {
    pub id: NodeId,
    pub rect: Rect,
    /// Top-left, top-right, bottom-right, bottom-left in logical pixels.
    pub radius: [f32; 4],
    pub clip: Rect,
    pub visible: bool,
    pub material: SurfaceMaterial,
}
