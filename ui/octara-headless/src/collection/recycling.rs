//! Slot addressing for recycled rows and revision checks for their events.

/// A half-open window of row indices represented by the current revision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecycledWindow {
    pub first: usize,
    pub last: usize,
    pub revision: u64,
}

impl RecycledWindow {
    /// Returns a visible row's reuse slot, or `None` for an empty pool or an offscreen row.
    pub fn slot_index(self, index: usize, capacity: usize) -> Option<usize> {
        if (self.first..self.last).contains(&index) { index.checked_rem(capacity) } else { None }
    }

    pub const fn is_current_revision(self, revision: u64) -> bool {
        self.revision == revision
    }
}

#[cfg(test)]
mod tests {
    use super::RecycledWindow;

    #[test]
    fn reuses_slots_and_validates_event_revision() {
        let window = RecycledWindow { first: 6, last: 10, revision: 2 };
        assert_eq!((6..10).map(|index| window.slot_index(index, 4)).collect::<Vec<_>>(), [Some(2), Some(3), Some(0), Some(1)]);
        assert_eq!(window.slot_index(5, 4), None);
        assert_eq!(window.slot_index(10, 4), None);
        assert_eq!(window.slot_index(6, 0), None);
        assert!(window.is_current_revision(2));
        assert!(!window.is_current_revision(1));
    }
}
