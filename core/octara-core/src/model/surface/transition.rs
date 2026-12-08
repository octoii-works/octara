//! Surface-local points of reference for transitions between presentations.

use crate::model::scene::{geometry::Rect, identity::SurfaceId};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default)]
pub struct TransitionAnchorRegistry {
    anchors: BTreeMap<String, (SurfaceId, Rect)>,
}

impl TransitionAnchorRegistry {
    pub fn get(&self, anchor: &str) -> Option<(SurfaceId, Rect)> {
        self.anchors.get(anchor).copied()
    }

    pub fn update(&mut self, anchor: String, surface: SurfaceId, rect: Option<Rect>) {
        if let Some(rect) = rect.filter(|rect| [rect.x, rect.y, rect.w, rect.h].into_iter().all(f32::is_finite) && !rect.is_empty()) {
            self.anchors.insert(anchor, (surface, rect));
        } else if self.anchors.get(&anchor).is_some_and(|(current, _)| *current == surface) {
            self.anchors.remove(&anchor);
        }
    }

    pub fn remove_surface(&mut self, surface: SurfaceId) {
        self.anchors.retain(|_, (owner, _)| *owner != surface);
    }
}
