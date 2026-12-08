//! A horizontal group of UIKit buttons with controlled selection.

use super::{overlay_parent, place_view};
use crate::os::apple_controls::Actions;
use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_foundation::NSString;
use objc2_ui_kit::{
    UIButton, UIButtonType, UIColor, UIControlEvents, UIControlState, UILayoutConstraintAxis, UIStackView, UIStackViewDistribution,
};
use octara::module::{
    CallTicket, HostSurface, HostSurfaceKind, ModuleDispatcher, ModuleError, NativeControlCommon, NativeId, NativeModifier,
    NativePlacement, NativeSlot, NativeViewEmitter, PropsDiff, TypedNativeView,
};
use octara::native_controls::{ControlGroupProps, ControlProps, NativeControlEvent};

pub(super) struct Group {
    stack: Retained<UIStackView>,
    buttons: Vec<Retained<UIButton>>,
    target: Retained<Target>,
}

define_class!(
    // SAFETY: UIKit routes these button actions on its main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OctaraUIKitControlGroupTarget"]
    #[ivars = Actions]
    struct Target;

    unsafe impl NSObjectProtocol for Target {}

    impl Target {
        #[unsafe(method(octaraGroupedButton:))]
        fn tapped(&self, button: &UIButton) {
            if button.isEnabled() && button.superview().is_some() {
                self.ivars().emit(NativeControlEvent::Segmented(button.tag() as usize));
            }
        }
    }
);

impl Group {
    fn clear(&mut self) {
        for button in self.buttons.drain(..) {
            // SAFETY: Remove the target-selector pair this group installed.
            unsafe {
                button.removeTarget_action_forControlEvents(
                    Some(&*self.target),
                    Some(sel!(octaraGroupedButton:)),
                    UIControlEvents::PrimaryActionTriggered,
                );
            }
            self.stack.removeArrangedSubview(&button);
            button.removeFromSuperview();
        }
    }
}

impl TypedNativeView for Group {
    const KIND: &'static str = ControlGroupProps::KIND;
    type Props = ControlGroupProps;
    type Command = ();

    fn supports_slot(surface: HostSurfaceKind, slot: NativeSlot) -> bool {
        surface == HostSurfaceKind::Ios && slot == NativeSlot::Overlay
    }

    fn create(
        surface: HostSurface<'_>,
        _: NativeId,
        _: NativeSlot,
        _: &ControlGroupProps,
        _: &NativeControlCommon,
        _: &[NativeModifier],
        emitter: NativeViewEmitter,
    ) -> Result<Self, ModuleError> {
        let parent = overlay_parent(surface).ok_or(ModuleError::Unavailable)?;
        let main = MainThreadMarker::from(parent);
        let stack = UIStackView::new(main);
        stack.setAxis(UILayoutConstraintAxis::Horizontal);
        stack.setDistribution(UIStackViewDistribution::FillEqually);
        stack.setSpacing(2.0);
        stack.setHidden(true);
        // SAFETY: Initialize the main-thread button target with this mount's emitter.
        let target: Retained<Target> = unsafe { msg_send![super(main.alloc::<Target>().set_ivars(Actions::new(emitter))), init] };
        parent.addSubview(&stack);
        Ok(Self { stack, buttons: Vec::new(), target })
    }

    fn update(&mut self, diff: PropsDiff<'_, ControlGroupProps>, common: &NativeControlCommon, _: &[NativeModifier]) {
        let props = diff.new();
        if diff.changed(ControlGroupProps::LABELS) {
            self.clear();
            let main = self.target.mtm();
            for (index, label) in props.labels.iter().enumerate() {
                let button = UIButton::buttonWithType(UIButtonType::System, main);
                button.setTag(index as isize);
                button.setTitle_forState(Some(&NSString::from_str(label)), UIControlState::Normal);
                // SAFETY: The retained target supplies the matching UIButton action.
                unsafe {
                    button.addTarget_action_forControlEvents(
                        Some(&*self.target),
                        sel!(octaraGroupedButton:),
                        UIControlEvents::PrimaryActionTriggered,
                    );
                }
                self.stack.addArrangedSubview(&button);
                self.buttons.push(button);
            }
        }
        for (index, button) in self.buttons.iter().enumerate() {
            let selected = props.selected == Some(index);
            button.setEnabled(!common.disabled);
            button.setSelected(selected);
            let surface = if selected { UIColor::tertiarySystemFillColor() } else { UIColor::secondarySystemBackgroundColor() };
            button.setBackgroundColor(Some(&surface));
            button.layer().setCornerRadius(6.0);
        }
    }

    fn place(&mut self, placement: &NativePlacement) {
        place_view(&self.stack, placement);
    }

    fn call(&mut self, _: CallTicket, _: (), _: ModuleDispatcher) {}
}

impl Drop for Group {
    fn drop(&mut self) {
        self.target.ivars().retire();
        self.clear();
        self.stack.removeFromSuperview();
    }
}
