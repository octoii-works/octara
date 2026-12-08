//! A joined group of native AppKit buttons.

use super::{overlay_parent, place_view};
use crate::os::apple_controls::Actions;
use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSButton, NSButtonType, NSControlStateValueOff, NSControlStateValueOn, NSStackView, NSStackViewDistribution,
    NSUserInterfaceLayoutOrientation,
};
use objc2_foundation::{NSRect, NSString};
use octara::module::{
    CallTicket, HostSurface, HostSurfaceKind, ModuleDispatcher, ModuleError, NativeControlCommon, NativeId, NativeModifier,
    NativePlacement, NativeSlot, NativeViewEmitter, PropsDiff, TypedNativeView,
};
use octara::native_controls::{ControlGroupProps, ControlProps, NativeControlEvent};
use std::cell::Cell;

pub(super) struct Group {
    stack: Retained<NSStackView>,
    buttons: Vec<Retained<NSButton>>,
    target: Retained<Target>,
}

struct State {
    actions: Actions,
    selected: Cell<Option<usize>>,
}

define_class!(
    // SAFETY: AppKit sends actions from this control on the main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OctaraAppKitControlGroupTarget"]
    #[ivars = State]
    struct Target;

    unsafe impl NSObjectProtocol for Target {}

    impl Target {
        #[unsafe(method(octaraGroupedButton:))]
        fn tapped(&self, button: &NSButton) {
            if button.isEnabled() && let Ok(index) = usize::try_from(button.tag()) {
                let state = self.ivars();
                button.setState(if state.selected.get() == Some(index) { NSControlStateValueOn } else { NSControlStateValueOff });
                state.actions.emit(NativeControlEvent::Segmented(index));
            }
        }
    }
);

impl Group {
    fn clear(&mut self) {
        for button in self.buttons.drain(..) {
            // SAFETY: Clear the weak target before releasing the button.
            unsafe { button.setTarget(None) };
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
        surface == HostSurfaceKind::MacOs && slot == NativeSlot::Overlay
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
        let stack = NSStackView::initWithFrame(main.alloc(), NSRect::ZERO);
        stack.setOrientation(NSUserInterfaceLayoutOrientation::Horizontal);
        stack.setDistribution(NSStackViewDistribution::FillEqually);
        stack.setSpacing(2.0);
        stack.setHidden(true);
        // SAFETY: Initialize the retained main-thread button target.
        let state = State { actions: Actions::new(emitter), selected: Cell::new(None) };
        let target: Retained<Target> = unsafe { msg_send![super(main.alloc::<Target>().set_ivars(state)), init] };
        parent.addSubview(&stack);
        Ok(Self { stack, buttons: Vec::new(), target })
    }

    fn update(&mut self, diff: PropsDiff<'_, ControlGroupProps>, common: &NativeControlCommon, _: &[NativeModifier]) {
        let props = diff.new();
        self.target.ivars().selected.set(props.selected);
        if diff.changed(ControlGroupProps::LABELS) {
            self.clear();
            let main = self.target.mtm();
            for (index, label) in props.labels.iter().enumerate() {
                // SAFETY: The retained target implements the one-button action selector.
                let button = unsafe {
                    NSButton::buttonWithTitle_target_action(
                        &NSString::from_str(label),
                        Some(&*self.target),
                        Some(sel!(octaraGroupedButton:)),
                        main,
                    )
                };
                button.setButtonType(NSButtonType::Toggle);
                button.setTag(index as isize);
                self.stack.addArrangedSubview(&button);
                self.buttons.push(button);
            }
        }
        for (index, button) in self.buttons.iter().enumerate() {
            button.setEnabled(!common.disabled);
            button.setState(if props.selected == Some(index) { NSControlStateValueOn } else { NSControlStateValueOff });
        }
    }

    fn place(&mut self, placement: &NativePlacement) {
        place_view(&self.stack, placement);
    }

    fn call(&mut self, _: CallTicket, _: (), _: ModuleDispatcher) {}
}

impl Drop for Group {
    fn drop(&mut self) {
        self.target.ivars().actions.retire();
        self.clear();
        self.stack.removeFromSuperview();
    }
}
