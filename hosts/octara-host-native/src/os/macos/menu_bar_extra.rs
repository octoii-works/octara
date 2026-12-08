//! Own the status-bar button and action for a persistent popover surface.

use objc2::rc::Retained;
use objc2::runtime::NSObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::{NSStatusBar, NSStatusBarButton, NSStatusItem, NSVariableStatusItemLength};
use objc2_foundation::NSString;

pub(super) struct MenuBarControl {
    item: Retained<NSStatusItem>,
    target: Option<Retained<ActionTarget>>,
}

impl MenuBarControl {
    pub(super) fn new(title: &NSString) -> Self {
        let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
        let control = Self { item, target: None };
        if let Some(button) = control.button() {
            button.setTitle(title);
        }
        control
    }

    pub(super) fn button(&self) -> Option<Retained<NSStatusBarButton>> {
        self.item.button(MainThreadMarker::new()?)
    }

    pub(super) fn set_action(&mut self, action: impl Fn(&NSStatusBarButton) + 'static) {
        let Some(button) = self.button() else { return };
        let main = MainThreadMarker::from(&*button);
        // SAFETY: NSObject initializes the target with an owned, main-thread callback.
        let target: Retained<ActionTarget> = unsafe { msg_send![super(main.alloc::<ActionTarget>().set_ivars(Box::new(action))), init] };
        // SAFETY: The control retains the target for as long as the button can send the selector.
        unsafe {
            button.setTarget(Some(&*target));
            button.setAction(Some(sel!(toggleSurface:)));
        }
        self.target = Some(target);
    }
}

impl Drop for MenuBarControl {
    fn drop(&mut self) {
        if let Some(button) = self.button() {
            // SAFETY: Clearing both entries prevents AppKit from calling the released target.
            unsafe {
                button.setAction(None);
                button.setTarget(None);
            }
        }
        NSStatusBar::systemStatusBar().removeStatusItem(&self.item);
    }
}

type Action = Box<dyn Fn(&NSStatusBarButton)>;

define_class!(
    // SAFETY: AppKit dispatches the action on the main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OctaraMenuBarSurfaceAction"]
    #[ivars = Action]
    struct ActionTarget;

    impl ActionTarget {
        #[unsafe(method(toggleSurface:))]
        fn toggle_surface(&self, button: &NSStatusBarButton) {
            let target = self.retain();
            (target.ivars())(button);
        }
    }
);
