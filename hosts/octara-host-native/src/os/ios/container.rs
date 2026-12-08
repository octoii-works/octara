//! UIKit presentations for independently rendered Octara child windows.

use super::super::apple_frame_clock::DisplayClock;
use super::sheet_detents::SheetDetents;
use super::{IosWindow, NativeWindow, scene};
use crate::os::{FrameClockActivity, SurfacePresenter, SurfaceScene};
use crate::os::{PlatformEvent, PlatformSender};
use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchTime, MainThreadBound};
use objc2::rc::{Retained, Weak};
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_ui_kit::{
    UIAdaptivePresentationControllerDelegate, UIModalPresentationStyle, UIPopoverArrowDirection, UIPopoverPresentationControllerDelegate,
    UIPresentationController, UISheetPresentationController, UISheetPresentationControllerDelegate, UIUserInterfaceLayoutDirection, UIView,
    UIViewController,
};
use octara::module::RawNativeSurface;
use octara::runtime::SurfaceId;
use octara_core::model::scene::geometry::Size;
use octara_core::model::surface::surface::{PopoverEdge, SurfaceKind};
use std::cell::{Cell, RefCell};
use std::ptr::NonNull;
use std::rc::{Rc, Weak as RcWeak};

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Idle,
    Waiting,
    Presenting,
    Shown,
    Closing,
    Closed,
}

pub(super) struct Container {
    state: Rc<State>,
}

struct State {
    id: SurfaceId,
    parent: SurfaceId,
    sender: PlatformSender,
    source: Weak<UIView>,
    controller: Retained<UIViewController>,
    kind: SurfaceKind,
    sheet_detents: SheetDetents,
    preferred_size: Size,
    measured_height: Cell<Option<f32>>,
    clock: RcWeak<DisplayClock>,
    key_window: RefCell<Option<Weak<NativeWindow>>>,
    phase: Cell<Phase>,
    delegate: RefCell<Option<Retained<Delegate>>>,
}

impl Container {
    pub(super) fn new(
        kind: &SurfaceKind,
        parent: Option<RawNativeSurface>,
        controller: Retained<UIViewController>,
        preferred_size: Size,
        id: SurfaceId,
        sender: PlatformSender,
        clock: Option<&Rc<DisplayClock>>,
    ) -> Result<Self, String> {
        let Some(RawNativeSurface::UiKit { underlay_view: ui_view, .. }) = parent else {
            return Err("The UIKit container has no live parent surface".into());
        };
        if let SurfaceKind::Popover { anchor, .. } = kind
            && ![anchor.x, anchor.y, anchor.w, anchor.h].into_iter().all(f32::is_finite)
        {
            return Err("The UIKit popover anchor is invalid".into());
        }
        // SAFETY: The parent host lends a live UIKit view on the main thread.
        let source: &UIView = unsafe { ui_view.cast().as_ref() };
        Ok(Self {
            state: Rc::new(State {
                id,
                parent: kind.parent().ok_or("The UIKit presentation requires a parent surface")?,
                sender,
                source: Weak::new(source),
                controller,
                kind: kind.clone(),
                sheet_detents: SheetDetents::new(preferred_size.height),
                preferred_size,
                measured_height: Cell::default(),
                clock: clock.map(Rc::downgrade).unwrap_or_default(),
                key_window: RefCell::default(),
                phase: Cell::new(Phase::Idle),
                delegate: RefCell::default(),
            }),
        })
    }

    pub(super) fn show(&self) {
        if self.state.phase.get() == Phase::Idle {
            self.state.phase.set(Phase::Waiting);
            let state = self.state.clone();
            later(0, move || state.try_present(45));
        }
    }

    pub(super) fn is_shown(&self) -> bool {
        self.state.phase.get() == Phase::Shown
    }

    pub(super) fn update_content_height(&self, height: f32) {
        self.state.measured_height.set(Some(height));
        if let Some(sheet) = self.state.controller.sheetPresentationController() {
            self.state.sheet_detents.update_content_height(&sheet, height);
        }
    }

    pub(super) fn close(&self) {
        match self.state.phase.get() {
            Phase::Idle | Phase::Waiting => self.state.phase.set(Phase::Closed),
            // UIKit must finish its presentation transition before dismissing.
            Phase::Presenting => self.state.phase.set(Phase::Closing),
            Phase::Shown => self.state.dismiss(),
            Phase::Closing | Phase::Closed => {}
        }
    }
}

impl Drop for Container {
    fn drop(&mut self) {
        self.close();
    }
}

impl State {
    fn try_present(self: &Rc<Self>, retries: u8) {
        if self.phase.get() != Phase::Waiting {
            return;
        }
        let Some(source) = self.source.load() else {
            self.dismissed();
            return;
        };
        let Some(presenter) = presenter(&source) else {
            if retries == 0 {
                self.dismissed();
            } else {
                let state = self.clone();
                later(16_000_000, move || state.try_present(retries - 1));
            }
            return;
        };

        let main = MainThreadMarker::from(&*source);
        // SAFETY: Initialize the UIKit delegate with a weak reference to the retained presentation.
        let delegate: Retained<Delegate> = unsafe { msg_send![super(main.alloc::<Delegate>().set_ivars(Rc::downgrade(self))), init] };
        if !self.configure(&source, &delegate) {
            self.dismissed();
            return;
        }
        self.delegate.replace(Some(delegate));
        self.phase.set(Phase::Presenting);
        let state = self.clone();
        let complete = RcBlock::new(move || state.appeared());
        presenter.presentViewController_animated_completion(&self.controller, true, Some(&complete));
        if self.controller.presentingViewController().is_none() {
            self.dismissed();
        } else {
            if let Some(clock) = self.clock.upgrade() {
                clock.did_show();
            }
            self.resized();
        }
    }

    fn configure(&self, source: &UIView, delegate: &Delegate) -> bool {
        let main = MainThreadMarker::from(source);
        match &self.kind {
            SurfaceKind::Sheet { spec, .. } => {
                self.controller.setModalPresentationStyle(UIModalPresentationStyle::PageSheet);
                let Some(sheet) = self.controller.sheetPresentationController() else { return false };
                self.sheet_detents.configure(&sheet, spec, main);
                if let Some(height) = self.measured_height.get() {
                    self.sheet_detents.update_content_height(&sheet, height);
                }
                // SAFETY: The state retains the delegate until dismissal.
                unsafe { sheet.setDelegate(Some(ProtocolObject::from_ref(delegate))) };
            }
            SurfaceKind::Popover { anchor, spec, .. } => {
                self.controller.setModalPresentationStyle(UIModalPresentationStyle::Popover);
                self.controller
                    .setPreferredContentSize(CGSize::new(f64::from(self.preferred_size.width), f64::from(self.preferred_size.height)));
                let Some(popover) = self.controller.popoverPresentationController() else { return false };
                popover.setSourceView(Some(source));
                let bounds = source.bounds();
                let width = f64::from(anchor.w).max(1.0).min(bounds.size.width.max(1.0));
                let height = f64::from(anchor.h).max(1.0).min(bounds.size.height.max(1.0));
                let x = f64::from(anchor.x).clamp(0.0, (bounds.size.width - width).max(0.0));
                let y = f64::from(anchor.y).clamp(0.0, (bounds.size.height - height).max(0.0));
                popover.setSourceRect(CGRect::new(CGPoint::new(bounds.origin.x + x, bounds.origin.y + y), CGSize::new(width, height)));
                let rtl = source.effectiveUserInterfaceLayoutDirection() == UIUserInterfaceLayoutDirection::RightToLeft;
                let arrow = match spec.edge {
                    PopoverEdge::Top => UIPopoverArrowDirection::Down,
                    PopoverEdge::Bottom => UIPopoverArrowDirection::Up,
                    PopoverEdge::Leading if rtl => UIPopoverArrowDirection::Left,
                    PopoverEdge::Leading => UIPopoverArrowDirection::Right,
                    PopoverEdge::Trailing if rtl => UIPopoverArrowDirection::Right,
                    PopoverEdge::Trailing => UIPopoverArrowDirection::Left,
                };
                popover.setPermittedArrowDirections(arrow);
                // SAFETY: This state retains the delegate throughout presentation.
                unsafe { popover.setDelegate(Some(ProtocolObject::from_ref(delegate))) };
            }
            _ => return false,
        }
        true
    }

    fn appeared(self: &Rc<Self>) {
        match self.phase.get() {
            Phase::Presenting => {
                self.phase.set(Phase::Shown);
                if let Some(window) =
                    self.controller.viewIfLoaded().and_then(|view| view.window()).and_then(|window| window.downcast::<NativeWindow>().ok())
                {
                    window.enter_container(self.id);
                    self.key_window.replace(Some(Weak::new(&*window)));
                }
                self.sender.send_event(PlatformEvent::WindowFocused { window: self.parent, active: false });
                self.sender.send_event(PlatformEvent::WindowFocused { window: self.id, active: true });
                self.resized();
                if let Some(clock) = self.clock.upgrade() {
                    clock.did_show();
                }
                self.sender.send_event(PlatformEvent::WindowRedrawRequested(self.id));
            }
            Phase::Closing => self.dismiss(),
            _ => {}
        }
    }

    fn resized(&self) {
        self.sender.send_event(PlatformEvent::WindowResized(self.id));
    }

    fn dismiss(self: &Rc<Self>) {
        self.phase.set(Phase::Closing);
        if self.controller.presentingViewController().is_none() {
            self.dismissed();
            return;
        }
        if !self.controller.isBeingDismissed() {
            let state = self.clone();
            let completion = RcBlock::new(move || state.dismissed());
            self.controller.dismissViewControllerAnimated_completion(true, Some(&completion));
        } else {
            let state = self.clone();
            later(16_000_000, move || {
                if state.phase.get() == Phase::Closing {
                    state.dismiss();
                }
            });
        }
    }

    fn dismissed(&self) {
        let previous = self.phase.replace(Phase::Closed);
        if previous == Phase::Closed {
            return;
        }
        self.delegate.take();
        if let Some(window) = self.key_window.take().and_then(|window| window.load()) {
            window.leave_container(self.id, self.parent);
        }
        if matches!(previous, Phase::Shown | Phase::Closing) {
            self.sender.send_event(PlatformEvent::WindowFocused { window: self.id, active: false });
            let parent_focused =
                scene::active() && self.source.load().and_then(|source| source.window()).is_some_and(|window| window.isKeyWindow());
            self.sender.send_event(PlatformEvent::WindowFocused { window: self.parent, active: parent_focused });
            self.sender.send_event(PlatformEvent::RefreshViewport { window: self.parent });
        }
        if previous != Phase::Closing {
            self.sender.send_event(PlatformEvent::WindowCloseRequested(self.id));
        }
    }
}

fn presenter(source: &UIView) -> Option<Retained<UIViewController>> {
    let window = source.window()?;
    let mut controller = window.rootViewController()?;
    // The actual root may be Octara's hidden navigation controller. When opening
    // from an already presented child, use that child only if it owns the anchor.
    while let Some(presented) = controller.presentedViewController() {
        if !presented.viewIfLoaded().is_some_and(|view| source.isDescendantOfView(&view)) {
            return None;
        }
        controller = presented;
    }
    let view = controller.viewIfLoaded()?;
    (view.window().is_some()
        && !controller.isBeingPresented()
        && !controller.isBeingDismissed()
        && controller.transitionCoordinator().is_none())
    .then_some(controller)
}

fn later(nanoseconds: i64, run: impl FnOnce() + 'static) {
    let main = MainThreadMarker::new().expect("UIKit presentations run on the main thread");
    let run = MainThreadBound::new(run, main);
    let _ = DispatchQueue::main().after(DispatchTime::NOW.time(nanoseconds), move || {
        run.into_inner(MainThreadMarker::new().expect("main dispatch queue"))();
    });
}

define_class!(
    // SAFETY: UIKit calls the delegate on the main thread and the state retains it.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OctaraContainerPresentationDelegate"]
    #[ivars = RcWeak<State>]
    struct Delegate;

    // SAFETY: NSObject implements the inherited protocol.
    unsafe impl NSObjectProtocol for Delegate {}

    // SAFETY: The methods use UIKit's presentation delegate signatures.
    unsafe impl UIAdaptivePresentationControllerDelegate for Delegate {
        #[unsafe(method(presentationControllerDidDismiss:))]
        fn dismissed(&self, _: &UIPresentationController) {
            if let Some(state) = self.ivars().upgrade() {
                state.dismissed();
            }
        }

        #[unsafe(method(adaptivePresentationStyleForPresentationController:))]
        fn adaptive_style(&self, _: &UIPresentationController) -> UIModalPresentationStyle {
            if self.ivars().upgrade().is_some_and(|state| matches!(state.kind, SurfaceKind::Popover { .. })) {
                UIModalPresentationStyle::None
            } else {
                UIModalPresentationStyle::Automatic
            }
        }
    }

    // SAFETY: Inherits the adaptive dismissal delegate.
    unsafe impl UIPopoverPresentationControllerDelegate for Delegate {}

    // SAFETY: The callback uses UIKit's detent delegate signature.
    unsafe impl UISheetPresentationControllerDelegate for Delegate {
        #[unsafe(method(sheetPresentationControllerDidChangeSelectedDetentIdentifier:))]
        fn detent_changed(&self, _: &UISheetPresentationController) {
            if let Some(state) = self.ivars().upgrade() {
                state.resized();
            }
        }
    }
);

impl IosWindow {
    pub(super) fn presentation_root(&self) -> Option<Retained<UIViewController>> {
        if let Some(window) = &self.window {
            window.rootViewController()
        } else {
            self.child.as_ref().filter(|child| child.is_shown()).map(|_| Retained::into_super(self.controller.clone()))
        }
    }

    pub(super) fn owns_presentation(&self) -> bool {
        self.presentation_root().is_some_and(|controller| controller.presentedViewController().is_some())
    }

    pub(super) fn native_focus(&self) -> bool {
        if self.owns_presentation() {
            return false;
        }
        if let Some(window) = &self.window {
            window.focused()
        } else {
            self.child.as_ref().is_some_and(Container::is_shown)
                && scene::active()
                && self.content.window().is_some_and(|window| window.isKeyWindow())
        }
    }

    pub(super) fn forward_key_to_uikit(&self) {
        if let Some(window) = self.content.window().and_then(|window| window.downcast::<NativeWindow>().ok()) {
            window.forward_key_to_uikit();
        }
    }
}

impl IosWindow {
    pub(super) fn refresh_activity(&mut self) {
        let active = !self.suspended && self.native_focus();
        self.editor.set_active(active);
        if let Some(back) = &mut self.back {
            back.set_active(active && !self.modals.busy());
        }
    }

    pub(super) fn controller_handle(&self) -> NonNull<std::ffi::c_void> {
        NonNull::from(self.controller.as_super()).cast()
    }

    pub(super) fn show_native(&mut self) {
        if let Some(child) = &self.child {
            child.show();
            return;
        }
        self.window.as_ref().expect("standalone UIKit window").show();
        self.refresh_activity();
        self.editor.focus();
        if let Some(clock) = &mut self.clock {
            clock.did_show();
        }
    }

    pub(super) fn close_native(&mut self) {
        self.modals.close();
        if let Some(child) = &self.child {
            child.close();
        } else if let Some(window) = &self.window {
            window.hide();
        }
        self.set_suspended(true);
        self.set_frame_clock_activity(FrameClockActivity::Paused);
    }
}
