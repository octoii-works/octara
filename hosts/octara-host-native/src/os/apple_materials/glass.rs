//! Retained Liquid Glass views and per-surface native groups.

#[cfg(target_os = "macos")]
#[path = "glass/appkit.rs"]
mod native;
#[cfg(target_os = "ios")]
#[path = "glass/uikit.rs"]
mod native;

use super::{Geometry, MaskGeometry, PlatformView, platform};
use objc2::MainThreadMarker;
use objc2_core_foundation::{CGPoint, CGRect};
use octara_core::model::{
    scene::identity::NodeId,
    surface::material::{GlassStyle, MaterialPlacement, SurfaceMaterial},
};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq)]
struct Settings {
    style: GlassStyle,
    tint: Option<[f64; 4]>,
    interactive: bool,
}

#[derive(Default)]
pub(super) struct GlassMounts {
    nodes: HashMap<NodeId, native::GlassNode>,
    groups: HashMap<u64, native::GlassGroup>,
}

impl GlassMounts {
    pub(super) fn present(&mut self, container: &PlatformView, placements: &[MaterialPlacement]) {
        let glass: HashSet<_> = placements
            .iter()
            .filter(|placement| matches!(placement.material, SurfaceMaterial::Glass { .. }))
            .map(|placement| placement.id)
            .collect();
        if glass.is_empty() || !native::is_available() {
            self.clear();
            return;
        }

        self.nodes.retain(|id, mount| {
            if glass.contains(id) {
                true
            } else {
                mount.view().removeFromSuperview();
                false
            }
        });
        let main = MainThreadMarker::from(container);
        let bounds = container.bounds();
        let is_flipped = platform::is_flipped(container);
        let groups_available =
            placements.iter().any(|placement| matches!(placement.material, SurfaceMaterial::Glass { group: Some(_), .. }))
                && native::groups_available();
        let mut active_groups = HashSet::new();
        for (index, placement) in placements.iter().enumerate() {
            let SurfaceMaterial::Glass { style, tint, interactive, group } = placement.material else { continue };
            let Some(mut geometry) = Geometry::resolve(placement, bounds, is_flipped) else {
                if let Some(mount) = self.nodes.get(&placement.id) {
                    mount.view().setHidden(true);
                }
                continue;
            };
            let z = index as f64 - placements.len() as f64;
            let parent = if let Some(id) = group.filter(|_| groups_available) {
                let group = self.groups.entry(id).or_insert_with(|| native::GlassGroup::new(main));
                let content = group.place(container, bounds, z);
                active_groups.insert(id);
                // The group's content has its own origin and can use AppKit's
                // unflipped coordinate system even when the canvas is flipped.
                let local = CGRect::new(CGPoint::ZERO, bounds.size);
                let Some(relative) = Geometry::resolve(placement, local, platform::is_flipped(content)) else { continue };
                geometry = relative;
                content
            } else {
                container
            };
            let settings = Settings {
                style,
                tint: tint.map(|color| {
                    color.components.map(|channel| if channel.is_finite() { f64::from(channel.clamp(0.0, 1.0)) } else { 0.0 })
                }),
                interactive,
            };
            let mount = self.nodes.entry(placement.id).or_insert_with(|| native::GlassNode::new(main));
            mount.present(parent, geometry, z, settings);
        }
        self.groups.retain(|id, group| {
            if active_groups.contains(id) {
                true
            } else {
                group.view().removeFromSuperview();
                false
            }
        });
    }

    pub(super) fn owns(&self, id: NodeId) -> bool {
        self.nodes.contains_key(&id)
    }

    pub(super) fn clear(&mut self) {
        for (_, mount) in self.nodes.drain() {
            mount.view().removeFromSuperview();
        }
        for (_, group) in self.groups.drain() {
            group.view().removeFromSuperview();
        }
    }
}

/// Crop existing glass rather than rounding the newly clipped edges.
fn native_radii(mask: Option<MaskGeometry>) -> [f64; 4] {
    mask.filter(|mask| mask.node == CGRect::new(CGPoint::ZERO, mask.size)).map_or([0.0; 4], |mask| mask.radii)
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2_core_foundation::CGSize;

    #[test]
    fn clipping_preserves_the_original_outline_in_the_mask_only() {
        let size = CGSize::new(75.0, 45.0);
        let radii = [12.0, 2.0, 5.0, 0.0];
        let full = MaskGeometry { node: CGRect::new(CGPoint::ZERO, size), size, radii };
        assert_eq!(native_radii(Some(full)), radii);
        let clipped = MaskGeometry { size: CGSize::new(60.0, 45.0), ..full };
        assert_eq!(native_radii(Some(clipped)), [0.0; 4]);
    }
}
