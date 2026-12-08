//! UIKit's bottom accessory, hosted in a child tab controller.

use super::{overlay_parent, place_view};
use crate::os::apple_controls::Actions;
use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyClass, NSObject, NSObjectProtocol};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_foundation::{NSArray, NSClassFromString, NSString};
use objc2_ui_kit::{
    NSObjectUIAccessibility, UIButton, UIButtonType, UIColor, UIControlEvents, UIControlState, UITabBarController, UIView, UIViewController,
};
use octara::module::{
    CallTicket, HostSurface, HostSurfaceKind, ModuleDispatcher, ModuleError, NativeControlCommon, NativeId, NativeModifier,
    NativePlacement, NativeSlot, NativeViewEmitter, PropsDiff, RawNativeSurface, TypedNativeView,
};
use octara::native_controls::{ControlProps, NativeControlEvent, TabAccessoryProps};

pub(super) struct Accessory {
    controller: Retained<UITabBarController>,
    view: Retained<UIView>,
    button: Retained<UIButton>,
    target: Retained<Target>,
}

define_class!(
    // SAFETY: UIKit invokes the target on its main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OctaraTabAccessoryTarget"]
    #[ivars = Actions]
    struct Target;

    unsafe impl NSObjectProtocol for Target {}

    impl Target {
        #[unsafe(method(octaraTabAccessoryPressed:))]
        fn pressed(&self, sender: &UIButton) {
            if sender.isEnabled() && sender.isUserInteractionEnabled() && self.ivars().active() {
                self.ivars().emit(NativeControlEvent::Submit);
            }
        }
    }
);

fn accessory_class() -> Option<&'static AnyClass> {
    use objc2::ClassType;
    UITabBarController::class().instance_method(sel!(setBottomAccessory:))?;
    NSClassFromString(&NSString::from_str("UITabAccessory")).filter(|class| class.instance_method(sel!(initWithContentView:)).is_some())
}

pub(super) fn is_available() -> bool {
    accessory_class().is_some()
}

impl TypedNativeView for Accessory {
    const KIND: &'static str = TabAccessoryProps::KIND;
    type Props = TabAccessoryProps;
    type Command = ();

    fn supports_slot(surface: HostSurfaceKind, slot: NativeSlot) -> bool {
        surface == HostSurfaceKind::Ios && slot == NativeSlot::Overlay && is_available()
    }

    fn create(
        surface: HostSurface<'_>,
        _: NativeId,
        _: NativeSlot,
        _: &TabAccessoryProps,
        _: &NativeControlCommon,
        _: &[NativeModifier],
        emitter: NativeViewEmitter,
    ) -> Result<Self, ModuleError> {
        let class = accessory_class().ok_or(ModuleError::Unavailable)?;
        let parent = overlay_parent(surface).ok_or(ModuleError::Unavailable)?;
        let main = MainThreadMarker::from(parent);
        let Some(RawNativeSurface::UiKit { ui_view_controller, .. }) = surface.raw_native() else { return Err(ModuleError::Unavailable) };
        // SAFETY: The window's UIKit controller stays live while mounting this view.
        let owner: &UIViewController = unsafe { ui_view_controller.cast().as_ref() };
        let tab = UITabBarController::new(main);
        let empty = UIViewController::new(main);
        empty.setView(Some(&UIView::new(main)));
        tab.setViewControllers(Some(&NSArray::from_slice(&[&*empty])));
        // The accessory is laid out by UIKit at the bottom when this child tab bar is hidden.
        // The application's authored tab bar continues to be hosted by its existing chrome.
        tab.setTabBarHidden(true);
        let button = UIButton::buttonWithType(UIButtonType::System, main);
        // SAFETY: The public iOS 26 initializer and setter were probed before this mount.
        let target: Retained<Target> = unsafe {
            let accessory: Retained<NSObject> = {
                let allocated: Allocated<NSObject> = msg_send![class, alloc];
                msg_send![allocated, initWithContentView: &*button as &UIView]
            };
            let _: () = msg_send![&*tab, setBottomAccessory: &*accessory];
            let target: Retained<Target> = msg_send![super(main.alloc::<Target>().set_ivars(Actions::new(emitter))), init];
            button.addTarget_action_forControlEvents(
                Some(&*target),
                sel!(octaraTabAccessoryPressed:),
                UIControlEvents::PrimaryActionTriggered,
            );
            target
        };
        owner.addChildViewController(&tab);
        let view = tab.view().expect("the child tab controller loads its view");
        view.setHidden(true);
        view.setBackgroundColor(Some(&UIColor::clearColor()));
        parent.addSubview(&view);
        tab.didMoveToParentViewController(Some(owner));
        Ok(Self { controller: tab, view, button, target })
    }

    fn update(&mut self, diff: PropsDiff<'_, TabAccessoryProps>, common: &NativeControlCommon, _: &[NativeModifier]) {
        let props = diff.new();
        let title = NSString::from_str(&props.title);
        self.button.setTitle_forState(Some(&title), UIControlState::Normal);
        self.button.setAccessibilityLabel(Some(&title), self.target.mtm());
        self.button.setEnabled(!common.disabled);
        self.button.setUserInteractionEnabled(props.actionable);
    }

    fn place(&mut self, placement: &NativePlacement) {
        if place_view(&self.view, placement) {
            self.view.layoutIfNeeded();
        }
    }

    fn call(&mut self, _: CallTicket, _: (), _: ModuleDispatcher) {}
}

impl Drop for Accessory {
    fn drop(&mut self) {
        self.target.ivars().retire();
        // SAFETY: Detach the registered action and clear the probed accessory before removing the child.
        unsafe {
            self.button.removeTarget_action_forControlEvents(
                Some(&*self.target),
                Some(sel!(octaraTabAccessoryPressed:)),
                UIControlEvents::PrimaryActionTriggered,
            );
            let _: () = msg_send![&*self.controller, setBottomAccessory: Option::<&NSObject>::None];
        }
        self.controller.willMoveToParentViewController(None);
        self.view.removeFromSuperview();
        self.controller.removeFromParentViewController();
    }
}
