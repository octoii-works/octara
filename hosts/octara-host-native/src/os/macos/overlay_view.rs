use objc2::rc::Retained;
use objc2::{ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{NSAutoresizingMaskOptions, NSView};
use objc2_foundation::{NSPoint, NSRect};

use octara_core::model::{scene::geometry::Point, surface::native::NativePlacement};
use std::cell::RefCell;

define_class!(
    // SAFETY: This is an AppKit-owned, main-thread view with NSView initialization.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "OctaraAppKitOverlayContainer"]
    #[ivars = RefCell<Option<NativePlacement>>]
    pub(in crate::os) struct Overlay;

    impl Overlay {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method_id(hitTest:))]
        fn hit_test(&self, point: NSPoint) -> Option<Retained<NSView>> {
            // SAFETY: AppKit provides a point in the documented superview coordinates.
            let parent = unsafe { self.superview() };
            let local = self.convertPoint_fromView(point, parent.as_deref());
            if self.accepts(Point::new(local.x as f32, local.y as f32)) {
                // SAFETY: Forward the original point to AppKit's hit test.
                let hit: Option<Retained<NSView>> = unsafe { msg_send![super(self), hitTest: point] };
                hit.filter(|view| !std::ptr::eq(&**view, self.as_super()))
            } else {
                None
            }
        }
    }
);

pub(in crate::os) fn new(main: MainThreadMarker, frame: NSRect) -> Retained<Overlay> {
    let overlay = main.alloc::<Overlay>().set_ivars(RefCell::default());
    // SAFETY: The allocated overlay inherits the designated NSView initializer.
    let overlay: Retained<Overlay> = unsafe { msg_send![super(overlay), initWithFrame: frame] };
    overlay.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable);
    overlay.setWantsLayer(true);
    if let Some(layer) = overlay.layer() {
        layer.setZPosition(2.0);
    }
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
