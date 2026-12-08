//! Bounds of GPU content painted above each native overlay.

use super::geometry::{NodeGeometry, rect_bounds};
use super::hit_world::intersect_axes;
use super::paint::{Leaf, LocalClip, PaintOp};
use octara_core::model::scene::geometry::Rect;
use octara_core::model::scene::identity::{EntityMap, NodeId};
use octara_core::model::surface::native::{NativePlacement, NativeSlot};
use smallvec::SmallVec;

pub(super) struct Occlusions {
    overlays: EntityMap<usize>,
    starts: EntityMap<usize>,
    painted: Vec<Rect>,
}

impl Occlusions {
    pub(super) fn new(placements: &[NativePlacement]) -> Self {
        let mut overlays = EntityMap::new();
        for (index, placement) in placements.iter().enumerate() {
            if placement.slot == NativeSlot::Overlay && placement.visible {
                overlays.insert(placement.id.node(), index);
            }
        }
        Self { overlays, starts: EntityMap::new(), painted: Vec::new() }
    }

    pub(super) fn record(&mut self, node: NodeId, sampled: &NodeGeometry, leaf: &Leaf) {
        if self.overlays.is_empty() {
            return;
        }
        let transform = sampled.transform.m;
        let mut clips = SmallVec::<[LocalClip; 2]>::new();
        for (index, op) in leaf.ops.iter().enumerate() {
            let draws = match op {
                PaintOp::PushClip(clip) => {
                    clips.push(*clip);
                    continue;
                }
                PaintOp::PopClip => {
                    clips.pop();
                    continue;
                }
                PaintOp::Cutout { .. } => false,
                PaintOp::Quad { color, role, .. } | PaintOp::Outline { color, role, .. } => {
                    sampled.colors.color(*role, *color).components[3] > 0.0
                }
                PaintOp::Gradient { gradient, .. } => gradient.from.0.components[3] > 0.0 || gradient.to.0.components[3] > 0.0,
                PaintOp::Shadow { color, .. } => color.components[3] > 0.0,
                _ => true,
            };
            if !draws {
                continue;
            }
            let clip = if index >= leaf.content_start { sampled.child_clip_bounds } else { sampled.clip_bounds };
            let bounds = clips.iter().fold(rect_bounds(transform, op.bounds()).intersect(&clip), |bounds, local| {
                intersect_axes(bounds, rect_bounds(transform, local.rect), local.axes)
            });
            if !bounds.is_empty() {
                self.painted.push(bounds);
            }
        }
        if self.overlays.contains_key(node) {
            self.starts.insert(node, self.painted.len());
        }
    }

    pub(super) fn finish(self, placements: &mut [NativePlacement]) {
        for (node, index) in self.overlays.iter() {
            let placement = &mut placements[*index];
            let visible = placement.rect.intersect(&placement.clip);
            let Some(start) = self.starts.get(node).copied() else { continue };
            placement.occlusions = intersections(visible, &self.painted[start..]);
        }
    }
}

fn intersections(visible: Rect, regions: &[Rect]) -> Vec<Rect> {
    let mut parts = vec![visible];
    let mut occlusions = Vec::new();
    for region in regions {
        let mut available = Vec::new();
        for part in parts {
            let overlap = part.intersect(region);
            if !overlap.is_empty() {
                occlusions.push(overlap);
            }
            available.extend(part.subtract(region));
        }
        if available.is_empty() {
            break;
        }
        parts = available;
    }
    occlusions
}
