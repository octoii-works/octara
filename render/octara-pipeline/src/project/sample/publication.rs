//! Owned hit, editing, and platform state associated with one frame.

use super::{HitWorld, ProjectedFrame, SampleStamp, paint};
use octara_core::model::{
    inspect::diagnostics::Diagnostic,
    scene::geometry::{Point, Rect},
    scene::identity::{EditorSessionId, EntityMap, NativeId},
    scene::text::TextGeometry,
    surface::{material::MaterialPlacement, native::NativePlacement},
};
use octara_core::tree::{NodeId, arbiter::ScrollbarHit};
use std::{sync::Arc, time::Duration};

/// The input, editing, and platform state that accompanies one submitted frame.
pub struct FramePublication {
    pub stamp: SampleStamp,
    pub native_views: Vec<NativePlacement>,
    pub materials: Vec<MaterialPlacement>,
    pub editor_stamp: Option<(EditorSessionId, u64)>,
    pub editor_caret: Option<Rect>,
    pub editor_geometry: Option<TextGeometry>,
    hit_world: HitWorld,
    promotable_media: Option<NativeId>,
    selections: EntityMap<Rect>,
    text_hits: EntityMap<TextGeometry>,
    attachments: EntityMap<Vec<Option<Rect>>>,
    pub(super) retained_leaves: EntityMap<Arc<paint::Leaf>>,
    pub(super) retained_glass: EntityMap<paint::GlassPresentation>,
    diagnostics: Vec<Diagnostic>,
}

impl FramePublication {
    pub(super) fn freeze(sample: ProjectedFrame<'_>) -> Self {
        let editor = octara_core::tree::editor::EditorSession::active(sample.paint.tree);
        let editor_stamp = editor.as_ref().map(|session| (session.id(), session.editor().document_rev()));
        let editor_caret = sample.editor_caret();
        let editor_geometry = editor_stamp.and_then(|(id, _)| sample.text_geometry(id.node));
        let selections = sample
            .paint
            .geometry
            .nodes
            .keys()
            .filter(|&node| {
                sample.paint.tree.focus() == Some(node)
                    || sample.paint.tree.doc_selection(node).is_some()
                    || sample.paint.tree.text(node).is_some()
            })
            .filter_map(|node| Some((node, sample.selection(node)?)))
            .collect();
        let retained_leaves: EntityMap<_> = sample
            .paint
            .geometry
            .nodes
            .keys()
            .filter_map(|node| {
                let leaf = sample.paint.leaves.get(node)?;
                (!leaf.ops.is_empty() && sample.paint.geometry.nodes[node].total_opacity > 0.0).then(|| (node, Arc::clone(leaf)))
            })
            .collect();
        let retained_glass = retained_leaves
            .iter()
            .filter_map(|(node, leaf)| {
                if !leaf.glass {
                    return None;
                }
                Some((node, paint::GlassPresentation::read(sample.paint.tree, node, leaf)))
            })
            .collect();
        let text_hits = sample
            .paint
            .geometry
            .nodes
            .iter()
            .filter_map(|(node, world)| {
                let mut text = sample.text.geometry(node, sample.layout)?;
                let settled_bounds = sample.layout.bounds(node)?;
                let adjust = if sample.text.scroll_clip(node).is_some() {
                    let settled = sample.layout.visual_scroll_offset(node);
                    octara_core::model::scene::geometry::Vec2::new(settled.x - world.scroll_offset.x, settled.y - world.scroll_offset.y)
                } else {
                    octara_core::model::scene::geometry::Vec2::default()
                };
                text.origin = Point::new(text.origin.x - settled_bounds.x + adjust.x, text.origin.y - settled_bounds.y + adjust.y);
                Some((node, text))
            })
            .collect();
        let attachments = sample
            .paint
            .geometry
            .nodes
            .keys()
            .filter_map(|node| {
                let count = sample
                    .paint
                    .tree
                    .text(node)
                    .map(|text| text.attachments.len())
                    .or_else(|| sample.paint.tree.editor(node).map(|editor| editor.attachments().len()))?;
                if count == 0 {
                    return None;
                }
                let bounds = (0..count)
                    .map(|index| {
                        let bounds = sample.text.attachment_bounds(node, index, sample.layout)?;
                        sample.paint.geometry.text_rect(node, sample.layout, bounds)
                    })
                    .collect();
                Some((node, bounds))
            })
            .collect();
        let diagnostics = sample.diagnostics().collect();
        Self {
            stamp: sample.stamp,
            native_views: sample.native_views,
            materials: sample.materials,
            editor_stamp,
            editor_caret,
            editor_geometry,
            hit_world: sample.hit_world,
            promotable_media: sample.promotable_media,
            selections,
            text_hits,
            attachments,
            retained_leaves,
            retained_glass,
            diagnostics,
        }
    }

    pub(in crate::project) fn presented_geometry(&self, node: NodeId) -> Option<crate::interaction::PresentedGeometry> {
        let resolved = self.hit_world.geometry.nodes.get(node)?;
        Some(crate::interaction::PresentedGeometry {
            transform: resolved.transform.m,
            velocity: self.hit_world.geometry.match_velocities.get(node).copied(),
            size: octara_core::model::scene::geometry::Size::new(resolved.local.w, resolved.local.h),
        })
    }

    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    pub fn next_deadline(&self) -> Option<Duration> {
        self.hit_world.geometry.next_deadline
    }

    pub fn hit_world(&self) -> &HitWorld {
        &self.hit_world
    }

    pub fn promotable_media(&self) -> Option<NativeId> {
        self.promotable_media
    }

    pub(in crate::project) fn text_hit(&self, node: NodeId, position: Point) -> Option<(usize, usize)> {
        let point = self.hit_world().local_point(node, position)?;
        crate::text::geometry::hit_text(self.text_hits.get(node)?, point)
    }

    pub fn attachment_bounds(&self, node: NodeId, index: usize) -> Option<Rect> {
        self.attachments.get(node)?.get(index).copied().flatten()
    }

    pub fn selection(&self, node: NodeId) -> Option<Rect> {
        self.selections.get(node).copied()
    }

    pub fn scrollbar_hit(&self, position: Point) -> Option<ScrollbarHit> {
        self.hit_world.geometry.scrollbar_hit(position)
    }
}
