//! Semantic paint values authored by views and consumed by hosts.

#[path = "canvas.rs"]
mod canvas;
mod glyph;
mod icon;
#[path = "path.rs"]
mod path;
mod program;
#[cfg(feature = "svg")]
pub mod svg;

pub use crate::model::scene::image::{Image, ImageFrame, NineSlice, ObjectFit, Sample};
pub use canvas::{Canvas, CanvasOp, CanvasText};
pub use glyph::{FontData, FontFace, FontId, Glyph, GlyphRun};
pub use icon::{Icon, IconShape, NodeIcon, SymbolIcon, SymbolRendering, SymbolScale, SymbolWeight, VectorIcon};
pub use path::{FillRule, LineCap, LineJoin, Path, PathCmd, PathStyle, Stroke, Transform};
pub use program::{PaintInput, PaintMount, PaintProgram};
