//! Parentage and deterministic teardown order for presentation surfaces.

use super::SurfaceId;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub struct SurfaceTree {
    entries: BTreeMap<SurfaceId, Links>,
}

struct Links {
    parent: Option<SurfaceId>,
    children: BTreeSet<SurfaceId>,
}

impl SurfaceTree {
    pub fn contains(&self, id: SurfaceId) -> bool {
        self.entries.contains_key(&id)
    }

    pub fn parent(&self, id: SurfaceId) -> Option<SurfaceId> {
        self.entries.get(&id)?.parent
    }

    pub fn children(&self, id: SurfaceId) -> impl Iterator<Item = SurfaceId> + '_ {
        self.entries.get(&id).into_iter().flat_map(|links| links.children.iter().copied())
    }

    pub fn roots(&self) -> impl Iterator<Item = SurfaceId> + '_ {
        self.entries.iter().filter_map(|(&id, links)| links.parent.is_none().then_some(id))
    }

    pub(crate) fn insert(&mut self, id: SurfaceId, parent: Option<SurfaceId>) {
        if let Some(parent) = parent {
            self.entries.get_mut(&parent).expect("live parent surface").children.insert(id);
        }
        assert!(self.entries.insert(id, Links { parent, children: BTreeSet::new() }).is_none(), "surface inserted twice");
    }

    pub(crate) fn closing_order(&self, id: SurfaceId) -> Vec<SurfaceId> {
        let mut pending = vec![id];
        let mut order = Vec::new();
        while let Some(surface) = pending.pop() {
            order.push(surface);
            pending.extend(self.children(surface));
        }
        order.reverse();
        order
    }

    pub(crate) fn remove(&mut self, id: SurfaceId) {
        let Some(links) = self.entries.remove(&id) else { return };
        debug_assert!(links.children.is_empty(), "surfaces close from leaves to root");
        if let Some(parent) = links.parent.and_then(|parent| self.entries.get_mut(&parent)) {
            parent.children.remove(&id);
        }
    }
}
