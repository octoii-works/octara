//! Window regions and size classes.
use super::{Point, Rect, SurfaceViewport};
use serde::{Deserialize, Serialize};
use smallvec::SmallVec;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SizeClass {
    Compact,
    #[default]
    Regular,
}

impl SurfaceViewport {
    /// Whether anchored overlays must be clipped to a display region.
    #[doc(hidden)]
    pub fn restricts_overlays(&self) -> bool {
        !self.occlusions.is_empty()
    }

    /// Returns the usable rectangle around system occlusions and the anchor.
    pub fn overlay_bounds_for(&self, anchor: Option<Point>) -> Rect {
        clear_rect(self.visible_bounds(), &self.occlusions, anchor)
    }
}

fn area(rect: Rect) -> f32 {
    rect.w * rect.h
}

fn clear_rect(bounds: Rect, occlusions: &[Rect], anchor: Option<Point>) -> Rect {
    if occlusions.is_empty() || bounds.is_empty() {
        return bounds;
    }
    let mut candidates: SmallVec<[Rect; 8]> = smallvec::smallvec![bounds];
    let mut next = SmallVec::<[Rect; 8]>::new();
    for cut in occlusions {
        for region in candidates.drain(..) {
            let cut = region.intersect(cut);
            if cut.is_empty() {
                next.push(region);
                continue;
            }
            next.extend(
                [
                    Rect::new(region.x, region.y, cut.x - region.x, region.h),
                    Rect::new(cut.right(), region.y, region.right() - cut.right(), region.h),
                    Rect::new(region.x, region.y, region.w, cut.y - region.y),
                    Rect::new(region.x, cut.bottom(), region.w, region.bottom() - cut.bottom()),
                ]
                .into_iter()
                .filter(|rect| !rect.is_empty()),
            );
        }
        std::mem::swap(&mut candidates, &mut next);
        let mut i = 0;
        while i < candidates.len() {
            let rect = candidates[i];
            if candidates.iter().enumerate().any(|(j, other)| j != i && rect.intersect(other) == rect) {
                candidates.swap_remove(i);
            } else {
                i += 1;
            }
        }
    }
    let rank = |rect: Rect| (anchor.is_some_and(|at| rect.contains(at)), area(rect));
    candidates
        .into_iter()
        .reduce(|best, rect| if rank(rect) > rank(best) { rect } else { best })
        .unwrap_or(Rect::new(bounds.x, bounds.y, 0.0, 0.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::scene::geometry::Size;

    #[test]
    fn overlays_honor_reserved_regions_and_the_anchor() {
        let mut viewport = SurfaceViewport::new(Size::new(800.0, 640.0), 2.0);
        viewport.safe_area = Some(Rect::new(12.0, 24.0, 760.0, 580.0));
        viewport.occlusions.push(Rect::new(390.0, 24.0, 20.0, 580.0));
        assert_eq!(viewport.overlay_bounds_for(None), Rect::new(12.0, 24.0, 378.0, 580.0));
        assert_eq!(viewport.overlay_bounds_for(Some(Point::new(460.0, 220.0))), Rect::new(410.0, 24.0, 362.0, 580.0));
    }
}
