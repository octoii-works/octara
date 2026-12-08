use objc2::rc::Retained;
use objc2::{ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_foundation::{NSPoint, NSRect};
use objc2_ui_kit::{UIEvent, UIView, UIViewAutoresizing};

use octara_core::model::{scene::geometry::Point, surface::native::NativePlacement};
use std::cell::RefCell;

define_class!(
    // SAFETY: This UIKit view is owned and initialized on its UI thread.
    #[unsafe(super(UIView))]
    #[thread_kind = MainThreadOnly]
    #[name = "OctaraUIKitOverlayContainer"]
    #[ivars = RefCell<Option<NativePlacement>>]
    pub(in crate::os) struct Overlay;

    impl Overlay {
        #[unsafe(method_id(hitTest:withEvent:))]
        fn hit_test(&self, point: NSPoint, event: Option<&UIEvent>) -> Option<Retained<UIView>> {
            if self.accepts(Point::new(point.x as f32, point.y as f32)) {
                // SAFETY: UIKit supplies the point relative to the view's bounds and a live event.
                let view: Option<Retained<UIView>> = unsafe { msg_send![super(self), hitTest: point, withEvent: event] };
                view.filter(|view| !std::ptr::eq(&**view, self.as_super()))
            } else {
                None
            }
        }
    }
);

pub(in crate::os) fn new(main: MainThreadMarker, frame: NSRect) -> Retained<Overlay> {
    let overlay = main.alloc::<Overlay>().set_ivars(RefCell::default());
    // SAFETY: UIView's designated initializer runs on its owning thread.
    let overlay: Retained<Overlay> = unsafe { msg_send![super(overlay), initWithFrame: frame] };
    overlay.setOpaque(false);
    overlay.setAutoresizingMask(UIViewAutoresizing::FlexibleWidth | UIViewAutoresizing::FlexibleHeight);
    overlay.layer().setZPosition(2.0);
    overlay
}

impl Overlay {
    pub(in crate::os) fn set_hit_placement(&self, placement: Option<NativePlacement>) {
        self.ivars().replace(placement);
    }

    fn accepts(&self, point: Point) -> bool {
        self.ivars().try_borrow().is_ok_and(|placement| {
            placement.as_ref().is_none_or(|placement| {
                placement.visible
                    && placement.rect.intersect(&placement.clip).contains(point)
                    && !placement.occlusions.iter().any(|occlusion| occlusion.contains(point))
            })
        })
    }
}
