use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSAccessibility, NSAutoresizingMaskOptions, NSSplitView, NSSplitViewDividerStyle, NSUserInterfaceLayoutDirection, NSView,
    NSWindowOrderingMode,
};
use objc2_foundation::{NSPoint, NSRect};
use std::cell::Cell;

#[derive(Default)]
pub(super) struct Tracking {
    position: Cell<Option<f64>>,
    adjusting: Cell<bool>,
}

define_class!(
    // SAFETY: The bridge is a main-thread split view with ordinary AppKit arranged subviews.
    #[unsafe(super(NSSplitView, NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "OctaraToolbarSplitBridge"]
    #[ivars = Tracking]
    pub(super) struct Bridge;

    impl Bridge {
        #[unsafe(method_id(hitTest:))]
        fn hit_test(&self, _: NSPoint) -> Option<Retained<NSView>> { None }

        #[unsafe(method(drawDividerInRect:))]
        fn draw_divider(&self, _: NSRect) {}

        #[unsafe(method(resetCursorRects))]
        fn reset_cursor_rects(&self) {}

        #[unsafe(method(layout))]
        fn layout(&self) {
            // SAFETY: AppKit sends layout to the live view on the main thread.
            let _: () = unsafe { msg_send![super(self), layout] };
            self.reassert_position();
        }
    }
);

impl Bridge {
    pub(super) fn attach(content: &NSView) -> Retained<Self> {
        let main = MainThreadMarker::from(content);
        let bounds = content.bounds();
        // SAFETY: The allocated NSSplitView subclass completes AppKit initialization on its owning thread.
        let bridge: Retained<Self> =
            unsafe { msg_send![super(main.alloc::<Self>().set_ivars(Tracking::default())), initWithFrame: bounds] };
        bridge.setVertical(true);
        bridge.setDividerStyle(NSSplitViewDividerStyle::Thin);
        // Authored positions are physical x coordinates in the viewport, even in right-to-left layouts.
        bridge.setUserInterfaceLayoutDirection(NSUserInterfaceLayoutDirection::LeftToRight);
        bridge.setAccessibilityHidden(true);
        bridge.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable);
        bridge.addArrangedSubview(&NSView::initWithFrame(main.alloc(), bounds));
        bridge.addArrangedSubview(&NSView::initWithFrame(main.alloc(), bounds));
        content.addSubview_positioned_relativeTo(&bridge, NSWindowOrderingMode::Below, None);
        bridge.adjustSubviews();
        bridge
    }

    pub(super) fn update(&self, content: &NSView, x: f32) -> bool {
        let bounds = content.bounds();
        let resized = self.frame() != bounds;
        if resized {
            self.setFrame(bounds);
            self.adjustSubviews();
        }
        let thickness = self.dividerThickness();
        if bounds.size.width <= thickness {
            self.ivars().position.set(None);
            return resized;
        }
        let point = self.convertPoint_fromView(NSPoint::new(bounds.origin.x + f64::from(x), bounds.origin.y), Some(content));
        // AppKit positions the leading edge. The authored position denotes its center.
        self.ivars().position.set(Some(point.x - thickness / 2.0));
        self.reassert_position() || resized
    }

    fn reassert_position(&self) -> bool {
        if self.ivars().adjusting.get() {
            return false;
        }
        let (Some(position), Some(first)) = (self.ivars().position.get(), self.arrangedSubviews().firstObject()) else {
            return false;
        };
        let min = self.minPossiblePositionOfDividerAtIndex(0);
        let max = self.maxPossiblePositionOfDividerAtIndex(0);
        if !min.is_finite() || !max.is_finite() || min > max {
            return false;
        }
        let position = position.clamp(min, max);
        if (first.frame().max().x - position).abs() <= 0.001 {
            return false;
        }
        self.ivars().adjusting.set(true);
        let _adjusting = std::mem::DropGuard::new((), |()| self.ivars().adjusting.set(false));
        self.setPosition_ofDividerAtIndex(position, 0);
        true
    }
}
