//! Overlay mount planes and their transaction-scoped geometric masks.

use super::apply_occlusion_mask;
use objc2::rc::Retained;
#[cfg(target_os = "macos")]
use objc2_app_kit::NSView as PlatformView;
use objc2_quartz_core::CALayer;
#[cfg(target_os = "ios")]
use objc2_ui_kit::UIView as PlatformView;
use octara_core::model::scene::geometry::Rect;
use octara_core::model::scene::identity::NativeId;
use octara_core::model::surface::native::{NativePlacement, NativeSlot};
use std::collections::BTreeMap;

#[cfg(target_os = "ios")]
use crate::os::ios::overlay_view::Overlay;
#[cfg(target_os = "macos")]
use crate::os::macos::overlay_view::Overlay;

const POOL_LIMIT: usize = 8;

struct MountedSlot {
    view: Retained<Overlay>,
    kind: String,
}

#[derive(Default)]
pub(in crate::os) struct OverlaySlots {
    active: BTreeMap<NativeId, MountedSlot>,
    retired: Vec<MountedSlot>,
    idle: BTreeMap<String, Vec<Retained<Overlay>>>,
    presented: Vec<NativePlacement>,
    staged: Vec<NativePlacement>,
    viewport: Option<Rect>,
}

impl OverlaySlots {
    pub(in crate::os) fn mount(
        &mut self,
        id: NativeId,
        kind: &str,
        parent: &PlatformView,
        create: impl FnOnce(&PlatformView) -> Retained<Overlay>,
    ) -> &PlatformView {
        &self
            .active
            .entry(id)
            .or_insert_with(|| {
                let view = self.idle.get_mut(kind).and_then(Vec::pop).unwrap_or_else(|| create(parent));
                view.setFrame(parent.bounds());
                set_hidden(&view, true);
                parent.addSubview(&view);
                MountedSlot { view, kind: kind.into() }
            })
            .view
    }

    pub(in crate::os) fn retire(&mut self, id: NativeId) {
        if let Some(slot) = self.active.remove(&id) {
            self.retired.push(slot);
        }
    }

    pub(in crate::os) fn stage(&mut self, parent: &PlatformView, placements: &[NativePlacement]) -> bool {
        self.staged.clear();
        self.staged.extend(
            placements.iter().filter(|placement| placement.slot == NativeSlot::Overlay && self.active.contains_key(&placement.id)).cloned(),
        );

        let frame = parent.bounds();
        let viewport = Rect::new(0.0, 0.0, frame.size.width as f32, frame.size.height as f32);
        self.staged != self.presented || !self.retired.is_empty() || (!self.active.is_empty() && self.viewport != Some(viewport))
    }

    pub(in crate::os) fn present_active(&mut self, parent: &PlatformView) {
        let frame = parent.bounds();
        let viewport = Rect::new(0.0, 0.0, frame.size.width as f32, frame.size.height as f32);
        self.viewport = Some(viewport);
        for placement in &self.staged {
            let Some(slot) = self.active.get(&placement.id) else { continue };
            let view = &slot.view;
            if view.frame() != frame {
                view.setFrame(frame);
            }
            let mut slot_placement = placement.clone();
            slot_placement.clip = placement.rect.intersect(&placement.clip);
            slot_placement.rect = viewport;
            let visible = layer(view).is_some_and(|layer| apply_occlusion_mask(&layer, &slot_placement, flipped(view)));
            view.set_hit_placement(Some(placement.clone()));
            set_hidden(view, !visible);
        }
        std::mem::swap(&mut self.presented, &mut self.staged);
        self.staged.clear();
    }

    pub(in crate::os) fn release_retired(&mut self) {
        for slot in self.retired.drain(..) {
            slot.view.removeFromSuperview();
            slot.view.set_hit_placement(None);
            // Providers normally detach on retirement. Drop any remaining children before reusing the slot.
            for child in slot.view.subviews().iter() {
                child.removeFromSuperview();
            }
            let pool = self.idle.entry(slot.kind).or_default();
            if pool.len() < POOL_LIMIT {
                pool.push(slot.view);
            }
        }
    }
}

#[cfg(target_os = "macos")]
fn layer(view: &PlatformView) -> Option<Retained<CALayer>> {
    view.layer()
}

#[cfg(target_os = "ios")]
fn layer(view: &PlatformView) -> Option<Retained<CALayer>> {
    Some(view.layer())
}

#[cfg(target_os = "macos")]
fn flipped(view: &PlatformView) -> bool {
    view.isFlipped()
}

#[cfg(target_os = "ios")]
fn flipped(_: &PlatformView) -> bool {
    true
}

fn set_hidden(view: &PlatformView, hidden: bool) {
    view.setHidden(hidden);
}
