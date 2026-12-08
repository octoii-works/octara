//! AppKit Liquid Glass through the public macOS 26 runtime classes.

use super::{Geometry, MaskGeometry, PlatformView, Settings, native_radii};
use objc2::{
    MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::{Allocated, Retained},
    runtime::{AnyClass, NSObjectProtocol},
    sel,
};
use objc2_app_kit::{NSAutoresizingMaskOptions, NSColor, NSWindowOrderingMode};
use objc2_core_foundation::{CGPoint, CGRect};
use objc2_foundation::{NSClassFromString, NSString};
use objc2_quartz_core::CAShapeLayer;
use octara_core::model::surface::material::GlassStyle;
use std::ptr;

define_class!(
    // SAFETY: This layer-backed view is initialized and used on AppKit's main thread.
    #[unsafe(super(PlatformView))]
    #[thread_kind = MainThreadOnly]
    #[name = "OctaraPassiveGlassPlane"]
    struct Plane;

    impl Plane {
        #[unsafe(method_id(hitTest:))]
        fn hit_test(&self, _: CGPoint) -> Option<Retained<PlatformView>> {
            None
        }

        #[unsafe(method(isFlipped))]
        fn flipped(&self) -> bool {
            true
        }
    }
);

impl Plane {
    fn new(main: MainThreadMarker) -> Retained<Self> {
        let view = main.alloc::<Self>().set_ivars(());
        // SAFETY: The NSView subclass uses the standard frame initializer.
        let view: Retained<Self> = unsafe { msg_send![super(view), initWithFrame: CGRect::ZERO] };
        view.setWantsLayer(true);
        view
    }
}

fn effect_class() -> Option<&'static AnyClass> {
    use objc2::ClassType;
    let class = NSClassFromString(&NSString::from_str("NSGlassEffectView"))?;
    (inherits_view(class, PlatformView::class())
        && class.instance_method(sel!(setStyle:)).is_some()
        && class.instance_method(sel!(setTintColor:)).is_some()
        && class.instance_method(sel!(setContentView:)).is_some()
        && class.instance_method(sel!(setCornerRadius:)).is_some())
    .then_some(class)
}

fn group_class() -> Option<&'static AnyClass> {
    use objc2::ClassType;
    let class = NSClassFromString(&NSString::from_str("NSGlassEffectContainerView"))?;
    (inherits_view(class, PlatformView::class())
        && class.instance_method(sel!(setContentView:)).is_some()
        && class.instance_method(sel!(setSpacing:)).is_some())
    .then_some(class)
}

fn inherits_view(mut class: &AnyClass, view: &AnyClass) -> bool {
    loop {
        if ptr::eq(class, view) {
            return true;
        }
        let Some(parent) = class.superclass() else { return false };
        class = parent;
    }
}

pub(super) fn is_available() -> bool {
    effect_class().is_some()
}

pub(super) fn groups_available() -> bool {
    group_class().is_some()
}

fn new_native_view(class: &AnyClass) -> Retained<PlatformView> {
    // SAFETY: The probed public classes are NSView subclasses and use initWithFrame:.
    unsafe {
        let allocated: Allocated<PlatformView> = msg_send![class, alloc];
        msg_send![allocated, initWithFrame: CGRect::ZERO]
    }
}

fn place(view: &Plane, parent: &PlatformView, frame: CGRect, z: f64) {
    // SAFETY: The hierarchy is owned by the AppKit UI thread.
    let current = unsafe { view.superview() };
    if !current.as_deref().is_some_and(|current| ptr::eq(current, parent)) {
        parent.addSubview_positioned_relativeTo(view, NSWindowOrderingMode::Below, None);
    }
    if view.frame() != frame {
        view.setFrame(frame);
    }
    if let Some(layer) = view.layer()
        && layer.zPosition() != z
    {
        layer.setZPosition(z);
    }
    if view.isHidden() {
        view.setHidden(false);
    }
}

pub(super) struct GlassNode {
    plane: Retained<Plane>,
    effect: Retained<PlatformView>,
    settings: Option<Settings>,
    mask: Option<MaskGeometry>,
    corner: Option<f64>,
}

impl GlassNode {
    pub(super) fn new(main: MainThreadMarker) -> Self {
        let plane = Plane::new(main);
        let effect = new_native_view(effect_class().expect("AppKit glass availability was probed"));
        let content = PlatformView::initWithFrame(main.alloc(), CGRect::ZERO);
        content.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable);
        // SAFETY: NSGlassEffectView's public setter takes a live NSView.
        unsafe {
            let _: () = msg_send![&*effect, setContentView: &*content];
        }
        plane.addSubview(&effect);
        Self { plane, effect, settings: None, mask: None, corner: None }
    }

    pub(super) fn view(&self) -> &PlatformView {
        &self.plane
    }

    pub(super) fn present(&mut self, parent: &PlatformView, geometry: Geometry, z: f64, settings: Settings) {
        place(&self.plane, parent, geometry.frame, z);
        if self.effect.frame() != self.plane.bounds() {
            self.effect.setFrame(self.plane.bounds());
        }
        if self.settings != Some(settings) {
            let style = match settings.style {
                GlassStyle::Regular => 0_isize,
                GlassStyle::Clear => 1_isize,
            };
            let tint = settings.tint.map(|[r, g, b, a]| NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, a));
            // SAFETY: The NSGlassEffectView public selectors were probed. Its
            // interaction setter is only present on newer AppKit releases.
            unsafe {
                let _: () = msg_send![&*self.effect, setStyle: style];
                let _: () = msg_send![&*self.effect, setTintColor: tint.as_deref()];
                if self.effect.respondsToSelector(sel!(setEffectIsInteractive:)) {
                    let _: () = msg_send![&*self.effect, setEffectIsInteractive: settings.interactive];
                }
            }
            self.settings = Some(settings);
        }
        let [a, b, c, d] = native_radii(geometry.mask);
        // AppKit exposes one radius. The mask handles independent corners and cropped outlines.
        let corner = if a == b && a == c && a == d { a } else { 0.0 };
        if self.corner != Some(corner) {
            // SAFETY: The probed public CGFloat setter belongs to NSGlassEffectView.
            unsafe {
                let _: () = msg_send![&*self.effect, setCornerRadius: corner];
            }
            self.corner = Some(corner);
        }
        if self.mask != geometry.mask {
            self.set_mask(geometry.mask);
            self.mask = geometry.mask;
        }
    }

    fn set_mask(&self, mask: Option<MaskGeometry>) {
        let Some(layer) = self.plane.layer() else { return };
        if let Some(mask) = mask {
            let shape = layer.mask().and_then(|mask| mask.downcast::<CAShapeLayer>().ok());
            let install = shape.is_none();
            let shape = shape.unwrap_or_default();
            let path = mask.path();
            shape.setFrame(layer.bounds());
            shape.setContentsScale(layer.contentsScale());
            shape.setPath(path.as_deref());
            if install {
                // SAFETY: This shape is newly allocated and has no superlayer.
                unsafe { layer.setMask(Some(&shape)) };
            }
        } else if layer.mask().is_some() {
            // SAFETY: Removing a mask transfers no layer ownership.
            unsafe { layer.setMask(None) };
        }
    }
}

pub(super) struct GlassGroup {
    plane: Retained<Plane>,
    container: Retained<PlatformView>,
    content: Retained<PlatformView>,
}

impl GlassGroup {
    pub(super) fn new(main: MainThreadMarker) -> Self {
        let plane = Plane::new(main);
        let container = new_native_view(group_class().expect("AppKit glass group availability was probed"));
        let content = PlatformView::initWithFrame(main.alloc(), CGRect::ZERO);
        // SAFETY: These are the probed NSGlassEffectContainerView public setters.
        unsafe {
            let _: () = msg_send![&*container, setContentView: &*content];
            let _: () = msg_send![&*container, setSpacing: 8.0_f64];
        }
        plane.addSubview(&container);
        Self { plane, container, content }
    }

    pub(super) fn view(&self) -> &PlatformView {
        &self.plane
    }

    pub(super) fn place(&self, parent: &PlatformView, frame: CGRect, z: f64) -> &PlatformView {
        place(&self.plane, parent, frame, z);
        if self.container.frame() != self.plane.bounds() {
            self.container.setFrame(self.plane.bounds());
        }
        if self.content.frame() != self.container.bounds() {
            self.content.setFrame(self.container.bounds());
        }
        &self.content
    }
}
