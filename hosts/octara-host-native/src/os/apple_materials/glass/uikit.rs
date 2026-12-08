//! UIKit glass is resolved at runtime for the iOS 18.4 deployment floor.

use super::{Geometry, MaskGeometry, PlatformView, Settings, native_radii, platform};
use dispatch2::{DispatchQueue, DispatchTime, MainThreadBound};
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::{Allocated, Retained, Weak},
    runtime::{AnyClass, NSObject, NSObjectProtocol},
    sel,
};
use objc2_core_foundation::CGRect;
use objc2_foundation::{NSClassFromString, NSString};
use objc2_ui_kit::{UIColor, UIVisualEffect, UIVisualEffectView};
use octara_core::model::surface::material::GlassStyle;
use std::cell::Cell;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Element(Settings),
    Group,
}

struct State {
    requested: Cell<Kind>,
    applied: Cell<Option<Kind>>,
    retry_queued: Cell<bool>,
}

define_class!(
    // SAFETY: UIKit owns UIView callbacks on the main thread.
    #[unsafe(super(UIVisualEffectView, PlatformView))]
    #[thread_kind = MainThreadOnly]
    #[name = "OctaraUIKitGlassEffectView"]
    #[ivars = State]
    struct EffectView;

    impl EffectView {
        #[unsafe(method(didMoveToWindow))]
        fn moved_to_window(&self) {
            // SAFETY: Call the inherited UIView lifecycle method.
            let _: () = unsafe { msg_send![super(self), didMoveToWindow] };
            self.install_when_visible();
        }
    }
);

impl EffectView {
    fn new(kind: Kind, main: MainThreadMarker) -> Retained<Self> {
        let state = State { requested: Cell::new(kind), applied: Cell::default(), retry_queued: Cell::new(false) };
        let view = main.alloc::<Self>().set_ivars(state);
        // SAFETY: The subclass uses UIVisualEffectView's designated initializer.
        let view: Retained<Self> = unsafe { msg_send![super(view), initWithEffect: Option::<&UIVisualEffect>::None] };
        view.setHidden(true);
        view.setUserInteractionEnabled(false);
        view
    }

    fn request(&self, kind: Kind) {
        self.ivars().requested.set(kind);
        self.install_when_visible();
    }

    fn install_when_visible(&self) {
        let state = self.ivars();
        let kind = state.requested.get();
        if state.applied.get() == Some(kind) || self.isHidden() {
            return;
        }
        let Some(window) = self.window() else { return };
        let main = MainThreadMarker::from(self);
        if window.isHidden() || !has_visible_ancestry(self) {
            if state.retry_queued.replace(true) {
                return;
            }
            // Sheet and window transitions can change ancestor alpha without a scene frame.
            let view = MainThreadBound::new(Weak::new(self), main);
            let delay = if window.isHidden() { 250_000_000 } else { 50_000_000 };
            let retry = DispatchQueue::main().after(DispatchTime::NOW.time(delay), move || {
                let main = MainThreadMarker::new().expect("UIKit glass retries run on the main queue");
                if let Some(view) = view.into_inner(main).load() {
                    view.ivars().retry_queued.set(false);
                    view.install_when_visible();
                }
            });
            if retry.is_err() {
                state.retry_queued.set(false);
            }
            return;
        }
        let Some(effect) = make_effect(kind, main) else { return };
        let mask = self.maskView();
        if mask.is_some() {
            self.setMaskView(None);
        }
        if state.applied.replace(Some(kind)).is_some() {
            // UIKit can retain rendering state from the previous glass style.
            self.setEffect(Some(&UIVisualEffect::new(main)));
        }
        self.setEffect(Some(&effect));
        if mask.is_some() {
            self.setMaskView(mask.as_deref());
        }
    }
}

fn has_visible_ancestry(view: &PlatformView) -> bool {
    let mut alpha = view.alpha();
    if view.isHidden() || !alpha_passes(alpha) {
        return false;
    }
    let mut ancestor = view.superview();
    while let Some(view) = ancestor {
        alpha *= view.alpha();
        if view.isHidden() || !alpha_passes(alpha) {
            return false;
        }
        ancestor = view.superview();
    }
    true
}

fn alpha_passes(alpha: f64) -> bool {
    alpha.is_finite() && alpha > 0.02
}

fn responds(class: &AnyClass, selector: objc2::runtime::Sel) -> bool {
    // SAFETY: Objective-C classes implement NSObject's class-level runtime query.
    unsafe { msg_send![class, respondsToSelector: selector] }
}

fn effect_class() -> Option<&'static AnyClass> {
    NSClassFromString(&NSString::from_str("UIGlassEffect")).filter(|class| responds(class, sel!(effectWithStyle:)))
}

fn container_class() -> Option<&'static AnyClass> {
    NSClassFromString(&NSString::from_str("UIGlassContainerEffect"))
        .filter(|class| responds(class, sel!(alloc)) && class.instance_method(sel!(setSpacing:)).is_some())
}

pub(super) fn is_available() -> bool {
    effect_class().is_some()
}

pub(super) fn groups_available() -> bool {
    container_class().is_some()
}

fn make_effect(kind: Kind, _: MainThreadMarker) -> Option<Retained<UIVisualEffect>> {
    match kind {
        Kind::Element(settings) => {
            let class = effect_class()?;
            let style = match settings.style {
                GlassStyle::Regular => 0_isize,
                GlassStyle::Clear => 1_isize,
            };
            // SAFETY: UIGlassEffect's public factory was verified at runtime and returns a UIVisualEffect subclass.
            let effect: Option<Retained<UIVisualEffect>> = unsafe { msg_send![class, effectWithStyle: style] };
            let effect = effect?;
            if effect.respondsToSelector(sel!(setInteractive:)) {
                // SAFETY: The public setter takes a UIKit BOOL.
                unsafe {
                    let _: () = msg_send![&*effect, setInteractive: settings.interactive];
                }
            }
            if effect.respondsToSelector(sel!(setTintColor:)) {
                let color = settings.tint.map(|[r, g, b, a]| UIColor::colorWithRed_green_blue_alpha(r, g, b, a));
                // SAFETY: The public setter takes a nullable UIColor.
                unsafe {
                    let _: () = msg_send![&*effect, setTintColor: color.as_deref()];
                }
            }
            Some(effect)
        }
        Kind::Group => {
            let class = container_class()?;
            // SAFETY: UIGlassContainerEffect inherits UIVisualEffect and uses NSObject initialization.
            let effect: Retained<UIVisualEffect> = unsafe {
                let allocated: Allocated<UIVisualEffect> = msg_send![class, alloc];
                msg_send![allocated, init]
            };
            // SAFETY: The probed public setter takes CGFloat.
            unsafe {
                let _: () = msg_send![&*effect, setSpacing: 8.0_f64];
            }
            Some(effect)
        }
    }
}

fn set_corners(view: &EffectView, [tl, tr, br, bl]: [f64; 4]) {
    let config = sel!(configurationWithTopLeftRadius:topRightRadius:bottomLeftRadius:bottomRightRadius:);
    let Some(radius) = NSClassFromString(&NSString::from_str("UICornerRadius")).filter(|class| responds(class, sel!(fixedRadius:))) else {
        return;
    };
    let Some(corners) = NSClassFromString(&NSString::from_str("UICornerConfiguration")).filter(|class| responds(class, config)) else {
        return;
    };
    if !view.respondsToSelector(sel!(setCornerConfiguration:)) {
        return;
    }
    // SAFETY: These are the public UIKit 26 corner factories and UIView setter,
    // verified above. CGFloat is f64 on the supported Apple targets.
    unsafe {
        let make_radius = |value: f64| -> Retained<NSObject> { msg_send![radius, fixedRadius: value] };
        let (tl, tr, br, bl) = (make_radius(tl), make_radius(tr), make_radius(br), make_radius(bl));
        let configuration: Retained<NSObject> = msg_send![
            corners, configurationWithTopLeftRadius: &*tl, topRightRadius: &*tr, bottomLeftRadius: &*bl, bottomRightRadius: &*br
        ];
        let _: () = msg_send![view, setCornerConfiguration: &*configuration];
    }
}

fn place(view: &EffectView, parent: &PlatformView, frame: CGRect, z: f64) {
    if !view.superview().as_deref().is_some_and(|current| std::ptr::eq(current, parent)) {
        parent.insertSubview_atIndex(view, 0);
    }
    if view.frame() != frame {
        view.setFrame(frame);
    }
    let layer = view.layer();
    if layer.zPosition() != z {
        layer.setZPosition(z);
    }
    if view.isHidden() {
        view.setHidden(false);
    }
}

pub(super) struct GlassNode {
    view: Retained<EffectView>,
    mask: Option<MaskGeometry>,
    corners: Option<[f64; 4]>,
}

impl GlassNode {
    pub(super) fn new(main: MainThreadMarker) -> Self {
        // This value is replaced before the initially hidden element is installed.
        let settings = Settings { style: GlassStyle::Regular, tint: None, interactive: false };
        Self { view: EffectView::new(Kind::Element(settings), main), mask: None, corners: None }
    }

    pub(super) fn view(&self) -> &PlatformView {
        &self.view
    }

    pub(super) fn present(&mut self, parent: &PlatformView, geometry: Geometry, z: f64, settings: Settings) {
        if self.mask != geometry.mask {
            let mask = geometry.mask.and_then(|mask| Some((mask.size, mask.path()?)));
            platform::set_mask(&self.view, mask);
            self.mask = geometry.mask;
        }
        let corners = native_radii(geometry.mask);
        if self.corners != Some(corners) {
            set_corners(&self.view, corners);
            self.corners = Some(corners);
        }
        self.view.ivars().requested.set(Kind::Element(settings));
        place(&self.view, parent, geometry.frame, z);
        self.view.request(Kind::Element(settings));
    }
}

pub(super) struct GlassGroup {
    view: Retained<EffectView>,
    content: Retained<PlatformView>,
}

impl GlassGroup {
    pub(super) fn new(main: MainThreadMarker) -> Self {
        let view = EffectView::new(Kind::Group, main);
        let content = view.contentView();
        Self { view, content }
    }

    pub(super) fn view(&self) -> &PlatformView {
        &self.view
    }

    pub(super) fn place(&self, parent: &PlatformView, frame: CGRect, z: f64) -> &PlatformView {
        place(&self.view, parent, frame, z);
        self.view.request(Kind::Group);
        &self.content
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn installation_requires_finite_accumulated_alpha_above_the_threshold() {
        assert!(!super::alpha_passes(0.02));
        assert!(!super::alpha_passes(0.2 * 0.09));
        assert!(!super::alpha_passes(f64::NAN));
        assert!(super::alpha_passes(0.2 * 0.11));
    }
}
