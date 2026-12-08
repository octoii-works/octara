//! Native pointer tooltips without redirecting touches from the GPU trigger.

use super::{overlay_parent, place_view};
use objc2::rc::{Retained, Weak};
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_core_foundation::CGPoint;
use objc2_foundation::NSString;
use objc2_ui_kit::{UIToolTipConfiguration, UIToolTipInteraction, UIToolTipInteractionDelegate, UIView, UIViewController};
use octara::module::{
    CallTicket, HostSurface, HostSurfaceKind, ModuleDispatcher, ModuleError, NativeControlCommon, NativeId, NativeModifier,
    NativePlacement, NativeSlot, NativeViewEmitter, PropsDiff, RawNativeSurface, TypedNativeView,
};
use octara::native_controls::{ControlProps, NativeTooltipProps};
use std::cell::RefCell;

pub(super) struct Tooltip {
    anchor: Retained<UIView>,
    content: Retained<UIView>,
    interaction: Retained<UIToolTipInteraction>,
    delegate: Retained<Delegate>,
}

struct State {
    text: RefCell<Option<Retained<NSString>>>,
    anchor: Weak<UIView>,
    content: Weak<UIView>,
}

define_class!(
    // SAFETY: UIKit invokes pointer interactions on its owning thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OctaraTooltipDelegate"]
    #[ivars = State]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}
    unsafe impl UIToolTipInteractionDelegate for Delegate {
        #[unsafe(method_id(toolTipInteraction:configurationAtPoint:))]
        fn configuration(&self, _: &UIToolTipInteraction, point: CGPoint) -> Option<Retained<UIToolTipConfiguration>> {
            self.configuration_at(point)
        }
    }
);

impl Delegate {
    fn configuration_at(&self, point: CGPoint) -> Option<Retained<UIToolTipConfiguration>> {
        let state = self.ivars();
        let anchor = state.anchor.load()?;
        let content = state.content.load()?;
        let text = state.text.borrow();
        let text = text.as_ref()?;
        if anchor.window().is_none() || !anchor.isDescendantOfView(&content) {
            return None;
        }
        let mut cursor = Some(anchor.clone());
        while let Some(view) = cursor {
            if view.isHidden() || view.alpha() <= 0.02 {
                return None;
            }
            cursor = view.superview();
        }
        let rect = anchor.convertRect_toView(anchor.bounds(), Some(&content));
        let within = point.x >= rect.min().x && point.x < rect.max().x && point.y >= rect.min().y && point.y < rect.max().y;
        within.then(|| UIToolTipConfiguration::configurationWithToolTip_inRect(text, rect, self.mtm()))
    }
}

impl TypedNativeView for Tooltip {
    const KIND: &'static str = NativeTooltipProps::KIND;
    type Props = NativeTooltipProps;
    type Command = ();

    fn supports_slot(surface: HostSurfaceKind, slot: NativeSlot) -> bool {
        surface == HostSurfaceKind::Ios && slot == NativeSlot::Overlay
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
        let Some(RawNativeSurface::UiKit { ui_view_controller, .. }) = surface.raw_native() else { return Err(ModuleError::Unavailable) };
        // SAFETY: HostSurface lends the live controller for this surface on UIKit's thread.
        let controller: &UIViewController = unsafe { ui_view_controller.cast().as_ref() };
        let content = controller.viewIfLoaded().ok_or(ModuleError::Unavailable)?;
        let parent = overlay_parent(surface).ok_or(ModuleError::Unavailable)?;
        let main = MainThreadMarker::from(parent);
        let anchor = UIView::new(main);
        anchor.setHidden(true);
        anchor.setUserInteractionEnabled(false);
        parent.addSubview(&anchor);
        let state = State { text: RefCell::default(), anchor: Weak::new(&*anchor), content: Weak::new(&*content) };
        // SAFETY: The interaction's weak delegate is retained by this mount.
        let delegate: Retained<Delegate> = unsafe { msg_send![super(main.alloc::<Delegate>().set_ivars(state)), init] };
        let interaction = UIToolTipInteraction::new(main);
        interaction.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        content.addInteraction(ProtocolObject::from_ref(&*interaction));
        Ok(Self { anchor, content, interaction, delegate })
    }

    fn update(&mut self, diff: PropsDiff<'_, NativeTooltipProps>, _: &NativeControlCommon, _: &[NativeModifier]) {
        let text = &diff.new().text;
        self.delegate.ivars().text.replace((!text.trim().is_empty()).then(|| NSString::from_str(text)));
    }

    fn place(&mut self, placement: &NativePlacement) {
        let mut clipped = placement.clone();
        clipped.rect = placement.rect.intersect(&placement.clip);
        clipped.visible &= !clipped.rect.is_empty();
        place_view(&self.anchor, &clipped);
    }

    fn call(&mut self, _: CallTicket, _: (), _: ModuleDispatcher) {}
}

impl Drop for Tooltip {
    fn drop(&mut self) {
        self.interaction.setDelegate(None);
        self.content.removeInteraction(ProtocolObject::from_ref(&*self.interaction));
        self.anchor.removeFromSuperview();
    }
}
