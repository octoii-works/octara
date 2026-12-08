//! An AppKit titlebar accessory owned by a typed scene node.

use crate::os::apple_controls::Actions;
use objc2::rc::{Retained, Weak};
use objc2::runtime::{NSObject, NSObjectProtocol};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{NSAutoresizingMaskOptions, NSButton, NSLayoutAttribute, NSTitlebarAccessoryViewController, NSView, NSWindow};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
use octara::module::{
    CallTicket, HostSurface, HostSurfaceKind, ModuleDispatcher, ModuleError, NativeControlCommon, NativeId, NativeModifier,
    NativePlacement, NativeSlot, NativeViewEmitter, PropsDiff, RawNativeSurface, TypedNativeView,
};
use octara::native_controls::{ControlProps, NativeControlEvent, TitlebarAccessoryProps};

pub(super) struct Accessory {
    window: Weak<NSWindow>,
    controller: Retained<NSTitlebarAccessoryViewController>,
    button: Retained<NSButton>,
    target: Retained<Target>,
}

define_class!(
    // SAFETY: AppKit dispatches this button action on the main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OctaraTitlebarAccessoryTarget"]
    #[ivars = Actions]
    struct Target;

    unsafe impl NSObjectProtocol for Target {}

    impl Target {
        #[unsafe(method(octaraTitlebarAccessoryPressed:))]
        fn pressed(&self, sender: &NSButton) {
            if sender.isEnabled() && self.ivars().active() {
                self.ivars().emit(NativeControlEvent::Submit);
            }
        }
    }
);

impl TypedNativeView for Accessory {
    const KIND: &'static str = TitlebarAccessoryProps::KIND;
    type Props = TitlebarAccessoryProps;
    type Command = ();

    fn supports_slot(surface: HostSurfaceKind, slot: NativeSlot) -> bool {
        surface == HostSurfaceKind::MacOs && slot == NativeSlot::Overlay
    }

    fn create(
        surface: HostSurface<'_>,
        _: NativeId,
        _: NativeSlot,
        _: &TitlebarAccessoryProps,
        _: &NativeControlCommon,
        _: &[NativeModifier],
        emitter: NativeViewEmitter,
    ) -> Result<Self, ModuleError> {
        let Some(RawNativeSurface::AppKit { ns_window, .. }) = surface.raw_native() else { return Err(ModuleError::Unavailable) };
        // SAFETY: HostSurface borrows the live window for this mount on the main thread.
        let window: &NSWindow = unsafe { ns_window.cast().as_ref() };
        let main = MainThreadMarker::from(window);
        // SAFETY: The retained target implements this exact AppKit button selector.
        let (target, button): (Retained<Target>, Retained<NSButton>) = unsafe {
            let target: Retained<Target> = msg_send![super(main.alloc::<Target>().set_ivars(Actions::new(emitter))), init];
            let button = NSButton::buttonWithTitle_target_action(
                &NSString::new(),
                Some(&*target),
                Some(sel!(octaraTitlebarAccessoryPressed:)),
                main,
            );
            (target, button)
        };
        let view = NSView::initWithFrame(main.alloc(), NSRect::new(NSPoint::ZERO, NSSize::new(160.0, 32.0)));
        button.setAutoresizingMask(NSAutoresizingMaskOptions::ViewMaxXMargin | NSAutoresizingMaskOptions::ViewMaxYMargin);
        view.addSubview(&button);
        let controller = NSTitlebarAccessoryViewController::new(main);
        controller.setLayoutAttribute(NSLayoutAttribute::Bottom);
        controller.setAutomaticallyAdjustsSize(false);
        controller.setView(&view);
        window.addTitlebarAccessoryViewController(&controller);
        Ok(Self { window: Weak::new(window), controller, button, target })
    }

    fn update(&mut self, diff: PropsDiff<'_, TitlebarAccessoryProps>, common: &NativeControlCommon, _: &[NativeModifier]) {
        let props = diff.new();
        self.button.setTitle(&NSString::from_str(&props.title));
        self.button.setBordered(props.actionable);
        self.button.setEnabled(props.actionable && !common.disabled);
        let size = self.button.fittingSize();
        self.button
            .setFrame(NSRect::new(NSPoint::new(12.0, (32.0 - size.height).max(0.0) * 0.5), NSSize::new(size.width, size.height.min(32.0))));
    }

    // The titlebar controller owns the accessory's geometry.
    fn place(&mut self, _: &NativePlacement) {}

    fn call(&mut self, _: CallTicket, _: (), _: ModuleDispatcher) {}
}

impl Drop for Accessory {
    fn drop(&mut self) {
        self.target.ivars().retire();
        // SAFETY: Remove this accessory's weak target before removing its view controller.
        unsafe { self.button.setTarget(None) };
        if let Some(window) = self.window.load()
            && let Some(index) = window.titlebarAccessoryViewControllers().iter().position(|view| std::ptr::eq(&*view, &*self.controller))
        {
            window.removeTitlebarAccessoryViewControllerAtIndex(index as isize);
        }
    }
}
