//! Native underlay routing over sampled painter order and exact clip chains.

use super::geometry::{Geometry, rect_bounds};
use super::occlusions::Occlusions;
use super::paint::{Leaf, LocalClip, PaintOp};
use octara_core::model::interaction::input::ContactTarget;
use octara_core::model::scene::geometry::{Point, Rect};
use octara_core::model::scene::identity::NativeId;
use octara_core::model::scene::image::ExternalTextureKind;
use octara_core::model::surface::{
    material::{MaterialPlacement, SurfaceMaterial},
    native::{NativePlacement, NativeSlot},
};
use octara_core::tree::{NodeFlags, NodeId, Tree};
use octara_render::frame::abi::CLIP_ROOT;
use octara_render::frame::assets::ImageBindingSource;
use smallvec::SmallVec;
use std::sync::Arc;

/// Input queries over the transforms, clip chains, and native cutouts of one frame.
#[derive(Clone)]
pub struct HitWorld {
    pub(super) geometry: Arc<Geometry>,
    layers: Arc<[Layer]>,
    maximize_regions: Arc<[NodeId]>,
}

impl HitWorld {
    pub(super) fn new(geometry: Arc<Geometry>, layers: Arc<[Layer]>, maximize_regions: Arc<[NodeId]>) -> Self {
        Self { geometry, layers, maximize_regions }
    }

    pub fn hit_test(&self, position: Point) -> Option<ContactTarget> {
        self.geometry.hit(position)
    }

    pub fn bounds(&self, node: NodeId) -> Option<Rect> {
        Some(self.geometry.nodes.get(node)?.bounds)
    }

    /// The topmost interactive maximize button, clipped to the committed client area.
    pub fn window_maximize_region(&self, tree: &Tree) -> Option<Rect> {
        self.maximize_regions.iter().rev().find_map(|&id| {
            if !tree.is_interactive(id) {
                return None;
            }
            let node = self.geometry.nodes.get(id)?;
            let bounds = node.bounds.intersect(&node.clip_bounds).intersect(&self.geometry.viewport);
            if bounds.is_empty() {
                return None;
            }
            let center = Point::new(bounds.x + bounds.w * 0.5, bounds.y + bounds.h * 0.5);
            let hit = self.hit_test(center)?.hit.node()?;
            std::iter::successors(Some(hit), |&node| tree.physical_parent(node)).any(|node| id == node).then_some(bounds)
        })
    }

    pub fn local_point(&self, node: NodeId, position: Point) -> Option<Point> {
        self.geometry.local_point(node, position)
    }

    pub fn source_point(&self, node: NodeId, position: Point) -> Option<Point> {
        let sampled = self.geometry.nodes.get(node)?;
        (sampled.total_opacity > 0.0 && self.geometry.viewport.contains(position) && self.geometry.clip_contains(sampled.clip, position))
            .then(|| self.geometry.local_point(node, position))
            .flatten()
    }

    pub fn native_at(&self, position: Point) -> Option<NativeId> {
        self.layers.iter().rev().find(|layer| layer.contains(&self.geometry, position))?.native
    }

    pub fn cutout_bounds(&self) -> impl Iterator<Item = Rect> + '_ {
        self.layers.iter().filter(|layer| layer.native.is_some()).map(|layer| layer.world_bounds)
    }
    /// Ordered rectangular contributions to the native input region.
    ///
    /// A true second value subtracts a cutout. A false value restores UI input.
    /// Use cell-center hit queries when any relevant shape has a curved edge.
    pub fn rectangular_layers(&self) -> Option<Vec<(Rect, bool)>> {
        let cutouts: Vec<_> = self.cutout_bounds().collect();
        let mut rectangles = Vec::new();
        for layer in self.layers.iter().filter(|layer| cutouts.iter().any(|cutout| !layer.world_bounds.intersect(cutout).is_empty())) {
            let rect = layer.rectangle(&self.geometry)?;
            if !rect.is_empty() {
                rectangles.push((rect, layer.native.is_some()));
            }
        }
        Some(rectangles)
    }
}

pub(super) struct Layer {
    node: NodeId,
    root_clip: u32,
    local_clips: SmallVec<[LocalClip; 2]>,
    local_bounds: Rect,
    world_bounds: Rect,
    radii: [f32; 4],
    native: Option<NativeId>,
}

impl Layer {
    fn rectangle(&self, geometry: &Geometry) -> Option<Rect> {
        let m = geometry.nodes[self.node].transform.m;
        if self.radii != [0.0; 4] || m[1] != 0.0 || m[2] != 0.0 {
            return None;
        }
        let mut bounds = self.world_bounds;
        for clip in &self.local_clips {
            if clip.radii != [0.0; 4] {
                return None;
            }
            bounds = intersect_axes(bounds, rect_bounds(m, clip.rect), clip.axes);
        }
        let mut root = self.root_clip;
        while root != CLIP_ROOT {
            let clip = geometry.clips[root as usize];
            let m = geometry.nodes[clip.transform].transform.m;
            if clip.radii != [0.0; 4] || m[1] != 0.0 || m[2] != 0.0 {
                return None;
            }
            bounds = intersect_axes(bounds, rect_bounds(m, clip.rect), clip.axes);
            root = clip.parent;
        }
        Some(bounds)
    }

    fn contains(&self, geometry: &Geometry, position: Point) -> bool {
        if !self.world_bounds.contains(position) || !geometry.clip_contains(self.root_clip, position) {
            return false;
        }
        let Some(local) = geometry.local_point(self.node, position) else { return false };
        self.local_bounds.contains_rounded(local, self.radii)
            && self.local_clips.iter().all(|clip| match clip.axes {
                [true, true] => clip.rect.contains_rounded(local, clip.radii),
                [true, false] => clip.rect.x <= local.x && local.x < clip.rect.right(),
                [false, true] => clip.rect.y <= local.y && local.y < clip.rect.bottom(),
                _ => true,
            })
    }
}

pub(super) struct FrameLayers {
    pub(super) layers: Arc<[Layer]>,
    pub(super) maximize_regions: Arc<[NodeId]>,
    pub(super) materials: Vec<MaterialPlacement>,
    pub(super) promotable_media: Option<NativeId>,
    pub(super) needs_animation: bool,
}

pub(super) struct LayerBuilder<'a> {
    pub(super) tree: &'a Tree,
    pub(super) geometry: &'a Geometry,
    occlusions: Occlusions,
    include_cutouts: bool,
    layers: Vec<Layer>,
    maximize_regions: Vec<NodeId>,
    materials: Vec<MaterialPlacement>,
    promotable_media: Option<NativeId>,
    needs_animation: bool,
}

impl<'a> LayerBuilder<'a> {
    pub(super) fn new(tree: &'a Tree, geometry: &'a Geometry, placements: &[NativePlacement]) -> Self {
        let include_cutouts = placements.iter().any(|placement| {
            placement.visible && tree.native(placement.id.node()).is_some_and(|view| view.live && view.slot != NativeSlot::Media)
        });
        Self {
            tree,
            geometry,
            occlusions: Occlusions::new(placements),
            include_cutouts,
            layers: Vec::new(),
            maximize_regions: Vec::new(),
            materials: Vec::new(),
            promotable_media: None,
            needs_animation: false,
        }
    }

    pub(super) fn record(&mut self, node: NodeId, leaf: Option<&Leaf>) {
        let spatial = &self.geometry.nodes[node];
        if spatial.total_opacity > 0.02 && self.tree.node(node).is_some_and(|node| node.flags.contains(NodeFlags::WINDOW_MAXIMIZE_REGION)) {
            self.maximize_regions.push(node);
        }
        if leaf.is_some()
            && let Some(material) = self.tree.surface_material(node)
        {
            let threshold = if matches!(material, SurfaceMaterial::Glass { .. }) { 0.02 } else { 0.0 };
            self.materials.push(MaterialPlacement {
                id: node,
                rect: spatial.bounds,
                radius: spatial.local.corner_radii(spatial.corners),
                clip: spatial.clip_bounds,
                visible: spatial.total_opacity > threshold && !spatial.bounds.intersect(&spatial.clip_bounds).is_empty(),
                material: *material,
            });
        }
        if spatial.total_opacity <= 0.0 || spatial.clip_bounds.is_empty() {
            return;
        }
        let Some(leaf) = leaf else {
            if spatial.bars.iter().flatten().any(|bar| bar.alpha > 0.0) {
                self.promotable_media = None;
            }
            return;
        };
        self.occlusions.record(node, spatial, leaf);
        let mut clips = SmallVec::<[LocalClip; 2]>::new();
        for (index, op) in leaf.ops.iter().enumerate() {
            if !self.needs_animation && op.requests_tick() {
                self.needs_animation = !rect_bounds(spatial.transform.m, op.bounds()).intersect(&spatial.clip_bounds).is_empty();
            }
            let (rect, radii, native) = match op {
                PaintOp::PushClip(clip) => {
                    clips.push(*clip);
                    continue;
                }
                PaintOp::PopClip => {
                    clips.pop();
                    continue;
                }
                PaintOp::Quad { rect, radii, .. } | PaintOp::Gradient { rect, radii, .. } => (*rect, *radii, None),
                PaintOp::Cutout { rect, radii } => (*rect, *radii, Some(NativeId::from(node))),
                PaintOp::Image { rect, .. } | PaintOp::Custom { rect, .. } => (*rect, [0.0; 4], None),
                PaintOp::Outline { chunk, .. } => (from_edges(chunk.range.bounds), [0.0; 4], None),
                PaintOp::Glyphs { .. } | PaintOp::Backdrop { .. } | PaintOp::Shadow { .. } => {
                    self.promotable_media = None;
                    continue;
                }
            };
            let (root_clip, clip_bounds) = if index >= leaf.content_start {
                (spatial.child_clip, spatial.child_clip_bounds)
            } else {
                (spatial.clip, spatial.clip_bounds)
            };
            let world_bounds = rect_bounds(spatial.transform.m, rect).intersect(&clip_bounds);
            if world_bounds.is_empty() {
                continue;
            }
            self.promotable_media = if matches!(op, PaintOp::Image { asset: ImageBindingSource::External(handle), .. } if handle.kind() == ExternalTextureKind::CoreVideo)
                && world_bounds == self.geometry.viewport
                && spatial.total_opacity == 1.0
                && spatial.transform.m[..4] == [1.0, 0.0, 0.0, 1.0]
                && clips.is_empty()
                && root_clip == CLIP_ROOT
                && self.tree.native(node).is_some()
            {
                Some(NativeId::from(node))
            } else {
                None
            };
            if self.include_cutouts {
                self.layers.push(Layer { node, root_clip, local_clips: clips.clone(), local_bounds: rect, world_bounds, radii, native });
            }
        }
    }

    pub(super) fn finish(self, placements: &mut [NativePlacement]) -> FrameLayers {
        self.occlusions.finish(placements);
        FrameLayers {
            layers: self.layers.into(),
            maximize_regions: self.maximize_regions.into(),
            materials: self.materials,
            promotable_media: self.promotable_media,
            needs_animation: self.needs_animation,
        }
    }
}

pub(super) fn intersect_axes(bounds: Rect, clip: Rect, axes: [bool; 2]) -> Rect {
    match axes {
        [true, true] => bounds.intersect(&clip),
        [true, false] => bounds.intersect(&Rect::new(clip.x, bounds.y, clip.w, bounds.h)),
        [false, true] => bounds.intersect(&Rect::new(bounds.x, clip.y, bounds.w, clip.h)),
        _ => bounds,
    }
}

fn from_edges([x, y, right, bottom]: [f32; 4]) -> Rect {
    Rect::new(x, y, right - x, bottom - y)
}
