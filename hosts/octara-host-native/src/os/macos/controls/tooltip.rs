//! Passive tooltip areas registered with the owning AppKit window.

use super::{overlay_parent, place_view};
use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::NSView;
use objc2_foundation::{NSPoint, NSRect, NSString};
use octara::module::{
    CallTicket, HostSurface, HostSurfaceKind, ModuleDispatcher, ModuleError, NativeControlCommon, NativeId, NativeModifier,
    NativePlacement, NativeSlot, NativeViewEmitter, PropsDiff, TypedNativeView,
};
use octara::native_controls::{ControlProps, NativeTooltipProps};

define_class!(
    // SAFETY: AppKit owns the view's passive tooltip tracking on the main thread.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "OctaraTooltipAnchor"]
    struct Anchor;

    impl Anchor {
        #[unsafe(method_id(hitTest:))]
        fn hit_test(&self, _: NSPoint) -> Option<Retained<NSView>> {
            None
        }
    }
);

pub(super) struct Tooltip(Retained<Anchor>);

impl TypedNativeView for Tooltip {
    const KIND: &'static str = NativeTooltipProps::KIND;
    type Props = NativeTooltipProps;
    type Command = ();

    fn supports_slot(surface: HostSurfaceKind, slot: NativeSlot) -> bool {
        surface == HostSurfaceKind::MacOs && slot == NativeSlot::Overlay
    }

    fn create(
        surface: HostSurface<'_>,
        _: NativeId,
        _: NativeSlot,
        _: &NativeTooltipProps,
        _: &NativeControlCommon,
        _: &[NativeModifier],
        _: NativeViewEmitter,
    ) -> Result<Self, ModuleError> {
        let parent = overlay_parent(surface).ok_or(ModuleError::Unavailable)?;
        let main = MainThreadMarker::from(parent);
        // SAFETY: The passive view uses NSView's frame initializer.
        let view: Retained<Anchor> = unsafe { msg_send![super(main.alloc::<Anchor>().set_ivars(())), initWithFrame: NSRect::ZERO] };
        view.setHidden(true);
        parent.addSubview(&view);
        Ok(Self(view))
    }

    fn update(&mut self, diff: PropsDiff<'_, NativeTooltipProps>, _: &NativeControlCommon, _: &[NativeModifier]) {
        let text = &diff.new().text;
        let text = (!text.trim().is_empty()).then(|| NSString::from_str(text));
        self.0.setToolTip(text.as_deref());
    }

    fn place(&mut self, placement: &NativePlacement) {
        let mut clipped = placement.clone();
        clipped.rect = placement.rect.intersect(&placement.clip);
        clipped.visible &= !clipped.rect.is_empty();
        place_view(&self.0, &clipped);
    }

    fn call(&mut self, _: CallTicket, _: (), _: ModuleDispatcher) {}
}

impl Drop for Tooltip {
    fn drop(&mut self) {
        self.0.setToolTip(None);
        self.0.removeFromSuperview();
    }
}
