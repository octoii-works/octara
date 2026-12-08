//! Core Animation masks for native controls composited above the renderer.

pub(super) mod slots;

use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_graphics::CGMutablePath;
use objc2_quartz_core::{CALayer, CAShapeLayer};
use octara_core::model::{scene::geometry::Rect, surface::native::NativePlacement};

/// Updates the overlay's mask after the caller sets its frame.
///
/// The helper owns `layer.mask` and clips to the rectangular `placement.clip`.
/// The placement uses viewport points with y increasing downward. Pass `flipped`
/// when local layer coordinates also increase downward. A false return tells the
/// caller to hide the view.
pub(super) fn apply_occlusion_mask(layer: &CALayer, placement: &NativePlacement, flipped: bool) -> bool {
    match coverage(placement) {
        Coverage::Hidden => {
            clear_mask(layer);
            false
        }
        Coverage::Full => {
            clear_mask(layer);
            true
        }
        Coverage::Partial(rects) => {
            let path = CGMutablePath::new();
            for rect in rects {
                let rect = local_rect(rect, placement.rect, flipped);
                // SAFETY: The path is retained and a null transform leaves the rectangle unchanged.
                unsafe { CGMutablePath::add_rect(Some(&path), std::ptr::null(), rect) };
            }

            let existing = layer.mask().and_then(|mask| mask.downcast::<CAShapeLayer>().ok());
            let install = existing.is_none();
            let mask = existing.unwrap_or_default();
            mask.setFrame(layer.bounds());
            mask.setContentsScale(layer.contentsScale());
            mask.setPath(Some(&path));
            if install {
                // SAFETY: The new shape layer has no superlayer.
                unsafe { layer.setMask(Some(&mask)) };
            }
            true
        }
    }
}

fn clear_mask(layer: &CALayer) {
    if layer.mask().is_some() {
        // SAFETY: Clearing the mask does not attach a layer.
        unsafe { layer.setMask(None) };
    }
}

enum Coverage {
    Hidden,
    Full,
    Partial(Vec<Rect>),
}

fn coverage(placement: &NativePlacement) -> Coverage {
    let rect = placement.rect;
    let clip = placement.clip;
    if !placement.visible || !valid(rect) || !valid(clip) {
        return Coverage::Hidden;
    }
    let unclipped = clip.x <= rect.x && clip.y <= rect.y && clip.right() >= rect.right() && clip.bottom() >= rect.bottom();
    let visible = if unclipped { rect } else { rect.intersect(&clip) };
    if visible.is_empty() {
        return Coverage::Hidden;
    }

    let mut occlusions =
        placement.occlusions.iter().filter(|occlusion| valid(**occlusion) && !visible.intersect(occlusion).is_empty()).peekable();
    if unclipped && occlusions.peek().is_none() {
        return Coverage::Full;
    }

    // Subtract each occlusion from the surviving disjoint rectangles. Overlaps stay
    // occluded, and the mask can fill every surviving rectangle using the default winding rule.
    let mut visible = vec![visible];
    let mut remaining = Vec::new();
    for occlusion in occlusions {
        remaining.extend(visible.drain(..).flat_map(|rect| rect.subtract(occlusion)));
        if remaining.is_empty() {
            return Coverage::Hidden;
        }
        std::mem::swap(&mut visible, &mut remaining);
    }
    Coverage::Partial(visible)
}

fn valid(rect: Rect) -> bool {
    !rect.is_empty() && [rect.x, rect.y, rect.right(), rect.bottom()].into_iter().all(f32::is_finite)
}

fn local_rect(rect: Rect, frame: Rect, flipped: bool) -> CGRect {
    let x = f64::from(rect.x) - f64::from(frame.x);
    let top = f64::from(rect.y) - f64::from(frame.y);
    let height = f64::from(rect.h);
    let y = if flipped { top } else { f64::from(frame.h) - top - height };
    CGRect::new(CGPoint::new(x, y), CGSize::new(f64::from(rect.w), height))
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2_core_graphics::CGPath;
    use octara_core::model::{scene::identity::NativeId, surface::native::NativeSlot};

    fn placement() -> NativePlacement {
        let rect = Rect::new(100.0, 200.0, 40.0, 30.0);
        NativePlacement {
            id: NativeId(1),
            slot: NativeSlot::Overlay,
            rect,
            radius: [0.0; 4],
            clip: rect,
            clip_radius: 0.0,
            opacity: 1.0,
            visible: true,
            occlusions: Vec::new(),
        }
    }

    #[test]
    fn overlapping_occlusions_remain_excluded_with_geometric_clipping() {
        let mut placement = placement();
        placement.clip = Rect::new(105.0, 205.0, 30.0, 20.0);
        placement.occlusions = vec![Rect::new(110.0, 205.0, 10.0, 15.0), Rect::new(115.0, 210.0, 10.0, 15.0)];
        let layer = CALayer::new();
        layer.setFrame(CGRect::new(CGPoint::new(100.0, 200.0), CGSize::new(40.0, 30.0)));
        layer.setContentsScale(2.0);

        for flipped in [true, false] {
            assert!(apply_occlusion_mask(&layer, &placement, flipped));
            let mask = layer.mask().unwrap().downcast::<CAShapeLayer>().unwrap();
            assert_eq!(mask.frame(), layer.bounds());
            assert_eq!(mask.contentsScale(), 2.0);
            let path = mask.path().unwrap();
            let contains = |x, y| {
                let point = CGPoint::new(x, if flipped { y } else { 30.0 - y });
                // SAFETY: The path is retained and this test does not transform it.
                unsafe { CGPath::contains_point(Some(&path), std::ptr::null(), point, false) }
            };
            assert!(!contains(12.0, 7.0));
            assert!(!contains(17.0, 12.0));
            assert!(!contains(23.0, 22.0));
            assert!(contains(27.0, 7.0));
            assert!(!contains(2.0, 10.0));
        }
    }

    #[test]
    fn clearing_partial_mask_for_full_coverage_visibility_and_hidden_views() {
        let mut placement = placement();
        let layer = CALayer::new();
        layer.setFrame(CGRect::new(CGPoint::ZERO, CGSize::new(40.0, 30.0)));
        let left = Rect::new(100.0, 200.0, 25.0, 30.0);
        let right = Rect::new(120.0, 200.0, 20.0, 30.0);

        placement.occlusions.push(left);
        assert!(apply_occlusion_mask(&layer, &placement, true));
        assert!(layer.mask().is_some());

        placement.occlusions.push(right);
        assert!(!apply_occlusion_mask(&layer, &placement, true));
        assert!(layer.mask().is_none());

        placement.occlusions.pop();
        assert!(apply_occlusion_mask(&layer, &placement, true));
        placement.occlusions.clear();
        assert!(apply_occlusion_mask(&layer, &placement, true));
        assert!(layer.mask().is_none());

        placement.occlusions.push(left);
        assert!(apply_occlusion_mask(&layer, &placement, true));
        placement.visible = false;
        assert!(!apply_occlusion_mask(&layer, &placement, true));
        assert!(layer.mask().is_none());
    }

    #[test]
    fn geometric_clip_can_crop_or_hide_without_occlusions() {
        let mut placement = placement();
        let layer = CALayer::new();
        layer.setFrame(CGRect::new(CGPoint::ZERO, CGSize::new(40.0, 30.0)));

        placement.clip = Rect::new(95.0, 210.0, 20.0, 30.0);
        assert!(apply_occlusion_mask(&layer, &placement, true));
        let mask = layer.mask().unwrap().downcast::<CAShapeLayer>().unwrap();
        let path = mask.path().unwrap();
        assert_eq!(CGPath::bounding_box(Some(&path)), CGRect::new(CGPoint::new(0.0, 10.0), CGSize::new(15.0, 20.0)));

        placement.clip = Rect::new(80.0, 210.0, 20.0, 30.0);
        assert!(!apply_occlusion_mask(&layer, &placement, true));
        assert!(layer.mask().is_none());
    }
}
