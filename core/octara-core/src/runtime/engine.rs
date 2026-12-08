//! Staging and publication of host-specific projections.

#[cfg(debug_assertions)]
mod trace;
#[cfg(debug_assertions)]
pub use trace::{HostTraceEvent, HostTraceStartup};

use crate::model::interaction::input::{ContactTarget, Modifiers};
use crate::model::interaction::state::TextClip;
use crate::model::scene::geometry::{LayoutBox, Point, Rect, SurfaceViewport, Vec2};
use crate::model::scene::text::{TextGeometry, TextPreShaper};
use crate::model::surface::host::HostReply;
use crate::model::surface::surface::WindowMaterial;
use crate::tree::arbiter::{ScrollbarHit, ScrollbarKey};
use crate::tree::{NodeId, RuntimeOp, Tree, TreeDelta};
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, Debug, Default)]
pub struct CommitOutput {
    pub frame: Option<u64>,
}

#[derive(Debug, Default)]
pub struct ProjectFeedback {
    pub updates: Vec<RuntimeOp>,
    pub replies: Vec<HostReply>,
    pub next_deadline: Option<Duration>,
}

/// The host's current scrollable interval in logical pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScrollRange {
    pub max: Vec2,
}

impl ScrollRange {
    pub fn clamp(self, target: Vec2) -> Vec2 {
        Vec2::new(target.x.max(0.0).min(self.max.x.max(0.0)), target.y.max(0.0).min(self.max.y.max(0.0)))
    }

    /// Scroll the minimum distance needed to show the target on one axis.
    pub fn reveal_axis(offset: f32, extent: f32, start: f32, end: f32) -> f32 {
        match (start < offset, end > offset + extent) {
            (true, false) => start.max(end - extent),
            (false, true) => start.min(end - extent),
            _ => offset,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectError(pub String);

impl std::fmt::Display for ProjectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ProjectError {}

pub trait HostEngine: std::any::Any {
    /// Platform identifiers used by the engine's symbol provider.
    fn symbol_surface(&self) -> crate::model::surface::host::capabilities::HostSurfaceKind {
        crate::model::surface::host::capabilities::HostSurfaceKind::Headless
    }

    /// Whether the requested symbol can be rendered at the supplied size.
    fn has_symbol(&mut self, _symbol: &crate::model::scene::paint::SymbolIcon, _points: f32, _scale: f32) -> bool {
        false
    }

    /// Registers any rebuildable projection caches owned by this engine.
    fn register_caches(&mut self, _caches: &Arc<crate::runtime::memory::CacheCoordinator>) {}

    /// Stages this engine and its host can observe.
    fn frame_capabilities(&self) -> crate::model::inspect::telemetry::FrameCapabilities {
        use crate::model::inspect::telemetry::{FrameBackend, FrameCapabilities};
        FrameCapabilities::for_backend(FrameBackend::Unknown)
    }

    /// Start collecting stage timings for subsequent projections.
    fn enable_frame_telemetry(&mut self) {}

    /// Measurements accumulated across the rounds of the last committed projection.
    fn projection_telemetry(&self) -> (crate::model::inspect::telemetry::FrameStageTimings, crate::model::inspect::telemetry::FrameWork) {
        Default::default()
    }

    fn project(&mut self, tree: &Tree, delta: &TreeDelta, viewport: SurfaceViewport, now: f64) -> Result<ProjectFeedback, ProjectError>;

    /// Sets the interactive resize phase before projecting the associated viewport.
    fn set_live_resize(&mut self, _active: bool) {}
    fn commit(&mut self, tree: &mut Tree, viewport: SurfaceViewport, now: Duration) -> CommitOutput;
    fn rollback(&mut self);
    fn hit_test(&self, tree: &Tree, pos: Point) -> Option<ContactTarget>;
    fn geometry(&self, node: NodeId) -> Option<LayoutBox>;

    #[cfg(debug_assertions)]
    fn devtools_layout(&self, _tree: &Tree, _node: NodeId) -> crate::model::inspect::devtools::LayoutDetails {
        Default::default()
    }

    /// Hit test at an input timestamp in the runtime clock domain.
    fn hit_test_at(&self, tree: &Tree, pos: Point, _time: Duration) -> Option<ContactTarget> {
        self.hit_test(tree, pos)
    }

    /// Keep all geometry reads during event delivery on the same input timestamp.
    fn set_interaction_time(&mut self, _time: Duration) {}

    /// Client size used to lay out virtual rows.
    fn virtual_viewport_size(&self, node: NodeId) -> Option<crate::model::scene::geometry::Size> {
        let layout = self.geometry(node)?;
        Some(crate::model::scene::geometry::Size::new(
            (layout.rect.w - layout.border.left - layout.border.right).max(0.0),
            (layout.rect.h - layout.border.top - layout.border.bottom).max(0.0),
        ))
    }

    /// Current border-box size of a virtual row, if its layout has been resolved.
    fn virtual_row_size(&self, node: NodeId) -> Option<crate::model::scene::geometry::Size> {
        let rect = self.geometry(node)?.rect;
        Some(crate::model::scene::geometry::Size::new(rect.w, rect.h))
    }

    /// Offers background access to the same paragraph cache as projection.
    fn text_pre_shaper(&self) -> Option<TextPreShaper> {
        None
    }

    /// Untransformed border box in viewport coordinates from the current layout.
    fn layout_bounds(&self, tree: &Tree, node: NodeId) -> Option<Rect> {
        self.interaction_bounds(tree, node)
    }

    /// Node bounds in viewport coordinates for pointer delivery.
    fn interaction_bounds(&self, _tree: &Tree, _node: NodeId) -> Option<Rect> {
        None
    }

    /// Map a viewport pointer into the node's local border-box coordinates.
    fn interaction_local_point(&self, tree: &Tree, node: NodeId, pos: Point) -> Option<Point> {
        let bounds = self.interaction_bounds(tree, node)?;
        Some(Point::new(pos.x - bounds.x, pos.y - bounds.y))
    }

    /// Viewport bounds of an inline attachment in a laid-out text node.
    fn inline_attachment_bounds(&self, _tree: &Tree, _node: NodeId, _index: usize) -> Option<Rect> {
        None
    }

    /// Current viewport geometry for media scheduling, including a staged projection.
    fn media_bounds(&self, tree: &Tree, node: NodeId, attachment: Option<usize>, _at: Duration) -> Option<Rect> {
        match attachment {
            Some(index) => self.inline_attachment_bounds(tree, node, index),
            None => self.interaction_bounds(tree, node),
        }
    }

    fn text_geometry(&self, _tree: &Tree, _node: NodeId) -> Option<TextGeometry> {
        None
    }

    /// The live viewport-space editor caret.
    fn caret_rect(&self, _tree: &Tree, _node: NodeId) -> Option<Rect> {
        None
    }

    /// The viewport-space bounds of the current selection.
    fn selection_rect(&self, _tree: &Tree, _node: NodeId) -> Option<Rect> {
        None
    }

    /// Use authored line breaks when selecting a line with three clicks.
    fn document_line_selection(&self) -> bool {
        false
    }

    /// Whether the host owns text pointer selection and document shortcuts.
    fn platform_text_selection(&self) -> bool {
        false
    }

    /// Undo grouping for the host's paste gesture.
    /// Maps clipboard line separators before inline text insertion.
    /// Authored paste handlers receive the original input.
    fn inline_paste_text(&self, text: String) -> String {
        text
    }

    fn paste_commit_kind(&self) -> crate::model::scene::text::CommitKind {
        crate::model::scene::text::CommitKind::Typing
    }

    /// Whether drag-out begins in a platform drag event instead of pointer tracking.
    fn platform_drag_out(&self) -> bool {
        false
    }

    /// UTF-8 caret and the cluster start under a viewport-space pointer.
    fn text_pointer_hit(&self, _tree: &Tree, _node: NodeId, _pos: Point) -> Option<(usize, usize)> {
        None
    }

    fn text_vertical(&self, _node: NodeId, _byte: usize, _direction: i32, _column: Option<f32>) -> Option<(usize, f32)> {
        None
    }

    fn clipped_text(&self, _tree: &Tree) -> Vec<(NodeId, TextClip)> {
        Vec::new()
    }

    fn scroll_range(&self, _node: NodeId) -> Option<ScrollRange> {
        None
    }

    /// Whether platform-native scrolling supplies authoritative scroll feedback.
    fn owns_scroll_physics(&self) -> bool {
        false
    }

    /// Whether the host samples analytic scroll tracks between runtime projections.
    fn samples_scroll_tracks(&self) -> bool {
        false
    }

    /// Update the host cadence before projecting time-dependent presentation.
    fn set_frame_interval(&mut self, _interval: Duration) {}

    fn scroll_anchor(&self, _tree: &Tree, _node: NodeId) -> Option<NodeId> {
        None
    }

    fn scrollbar_hit(&self, _tree: &Tree, _position: Point) -> Option<ScrollbarHit> {
        None
    }

    fn update_scrollbars(&mut self, _hovered: Option<ScrollbarKey>, _dragged: Option<ScrollbarKey>) -> bool {
        false
    }

    /// The modifier represented by `mod` on the platform hosting this window.
    fn shortcut_modifier(&self) -> Modifiers {
        if cfg!(target_os = "macos") { Modifiers::META } else { Modifiers::CTRL }
    }

    fn native_reply(&mut self, _reply: &HostReply) {}

    /// Apply a native reply and indicate whether its projection is still current.
    fn accept_native_reply(&mut self, reply: &HostReply) -> bool {
        self.native_reply(reply);
        true
    }

    /// Update the host's accessibility motion policy before the next projection.
    fn set_reduced_motion(&mut self, _reduced_motion: bool) {}

    fn set_window_active(&mut self, _active: bool) {}

    /// Resolve the requested material against this host's compositing capabilities.
    fn effective_window_material(&self, _material: WindowMaterial) -> WindowMaterial {
        WindowMaterial::Opaque
    }

    /// Change the clear mode for the next projection. Return true if a new frame is required.
    fn set_window_material(&mut self, _material: WindowMaterial) -> bool {
        false
    }
}
