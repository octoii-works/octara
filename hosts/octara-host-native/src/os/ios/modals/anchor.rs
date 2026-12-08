use objc2::rc::Retained;
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_ui_kit::{UIPopoverPresentationController, UIView, UIViewController};
use octara_core::model::scene::geometry::Rect;

pub(super) fn anchor_popover(
    controller: &UIViewController,
    view: &UIView,
    anchor: Rect,
) -> Option<Retained<UIPopoverPresentationController>> {
    let popover = controller.popoverPresentationController()?;
    let bounds = view.bounds();
    let width = f64::from(anchor.w.max(1.0)).min(bounds.size.width.max(1.0));
    let height = f64::from(anchor.h.max(1.0)).min(bounds.size.height.max(1.0));
    let position = |coordinate: f32, origin: f64, extent: f64, size: f64| {
        if coordinate.is_finite() {
            f64::from(coordinate).clamp(origin, origin + (extent - size).max(0.0))
        } else {
            origin + (extent - size).max(0.0) * 0.5
        }
    };
    let x = position(anchor.x, bounds.origin.x, bounds.size.width, width);
    let y = position(anchor.y, bounds.origin.y, bounds.size.height, height);
    popover.setSourceView(Some(view));
    popover.setSourceRect(CGRect::new(CGPoint::new(x, y), CGSize::new(width, height)));
    Some(popover)
}
