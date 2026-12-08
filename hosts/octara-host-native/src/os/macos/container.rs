//! Independently rendered AppKit sheets and anchored popovers.

use super::{menu_bar_extra::MenuBarControl, view::OctaraView};
use crate::os::apple_frame_clock::DisplayClock;
use crate::os::{PlatformEvent, PlatformSender};
use block2::RcBlock;
use objc2::rc::{Retained, Weak};
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{NSPopover, NSPopoverBehavior, NSPopoverDelegate, NSUserInterfaceLayoutDirection, NSView, NSViewController, NSWindow};
use objc2_foundation::{NSNotification, NSPoint, NSRect, NSRectEdge, NSSize, NSString};
use octara::module::RawNativeSurface;
use octara::runtime::SurfaceId;
use octara_core::model::scene::geometry::Rect;
use octara_core::model::surface::surface::{PopoverEdge, SheetDetent, SheetSpec, SurfaceKind};
use std::cell::Cell;
use std::ptr;
use std::rc::{Rc, Weak as RcWeak};

pub(super) enum Container {
    Sheet { parent: Weak<NSWindow>, state: Rc<State>, spec: SheetSpec },
    Popover(Popover),
}

pub(super) struct Popover {
    anchor: Rect,
    edge: PopoverEdge,
    source: Weak<NSView>,
    popover: Retained<NSPopover>,
    _delegate: Retained<PopoverDelegate>,
    menu_bar: Option<MenuBarControl>,
    state: Rc<State>,
}

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Pending,
    Shown,
    Closed,
}

pub(super) struct State {
    phase: Cell<Phase>,
    id: SurfaceId,
    sender: PlatformSender,
    view: Weak<OctaraView>,
    clock: RcWeak<DisplayClock>,
    extent: Cell<Option<(NSSize, f64)>>,
    persistent: bool,
}

impl State {
    fn request_close(&self) {
        self.sender.send_event(PlatformEvent::WindowCloseRequested(self.id));
    }

    fn dismissed(&self) {
        let closing = if self.persistent { Phase::Pending } else { Phase::Closed };
        if self.phase.get() == Phase::Shown {
            self.phase.set(closing);
            self.focus(false);
            if !self.persistent {
                self.request_close();
            }
        }
    }

    fn focus(&self, active: bool) {
        if let Some(view) = self.view.load() {
            view.set_window_focused(active);
        }
        self.sender.send_event(PlatformEvent::WindowFocused { window: self.id, active });
    }

    fn update_extent(&self) {
        let Some(view) = self.view.load() else { return };
        let Some(window) = view.window() else { return };
        let extent = (view.bounds().size, window.backingScaleFactor());
        if self.extent.replace(Some(extent)) != Some(extent) {
            if let Some(layer) = view.layer() {
                layer.setContentsScale(extent.1);
            }
            self.sender.send_event(PlatformEvent::WindowResized(self.id));
        }
    }

    fn appeared(&self) {
        if self.phase.get() == Phase::Shown {
            self.update_extent();
            if let Some(view) = self.view.load()
                && let Some(window) = view.window()
            {
                window.makeFirstResponder(Some(&view));
            }
            self.focus(true);
            if let Some(clock) = self.clock.upgrade() {
                clock.did_show();
            }
            self.sender.send_event(PlatformEvent::WindowRedrawRequested(self.id));
        }
    }
}

impl Container {
    pub(super) fn new(
        kind: &SurfaceKind,
        parent: Option<RawNativeSurface>,
        window: &NSWindow,
        view: &OctaraView,
        id: SurfaceId,
        sender: PlatformSender,
        clock: Option<&Rc<DisplayClock>>,
    ) -> Result<Self, String> {
        let state = Rc::new(State {
            phase: Cell::new(Phase::Pending),
            id,
            sender,
            view: Weak::new(view),
            clock: clock.map(Rc::downgrade).unwrap_or_default(),
            extent: Cell::new(None),
            persistent: matches!(kind, SurfaceKind::MenuBarExtra { .. }),
        });
        if let SurfaceKind::MenuBarExtra { item_id, spec } = kind {
            let title = window.title();
            let title = if title.is_empty() { NSString::from_str(item_id) } else { title };
            let mut control = MenuBarControl::new(&title);
            let button = control.button().ok_or("The AppKit status item has no button")?;
            let mut popover = make_popover(window, &button, Rect::default(), spec.edge, state)?;
            let native = popover.popover.clone();
            let state = Rc::downgrade(&popover.state);
            let edge = spec.edge;
            control.set_action(move |button| {
                let Some(state) = state.upgrade() else { return };
                if native.isShown() {
                    native.close();
                } else if state.phase.get() == Phase::Pending {
                    state.phase.set(Phase::Shown);
                    let size = button.bounds().size;
                    let (rect, edge) = anchor(button, Rect::new(0.0, 0.0, size.width as f32, size.height as f32), edge);
                    native.showRelativeToRect_ofView_preferredEdge(rect, button, edge);
                    if !native.isShown() {
                        state.dismissed();
                    }
                }
            });
            popover.menu_bar = Some(control);
            return Ok(Self::Popover(popover));
        }

        let Some(RawNativeSurface::AppKit { underlay_view: ns_view, ns_window, .. }) = parent else {
            return Err("The AppKit container has no live parent surface".into());
        };
        // SAFETY: The host lends these live AppKit handles on their owning thread.
        let (source, parent): (&NSView, &NSWindow) = unsafe { (ns_view.cast().as_ref(), ns_window.cast().as_ref()) };
        match kind {
            SurfaceKind::Sheet { spec, .. } => {
                let parent = source.window().map_or_else(|| Weak::new(parent), |window| Weak::new(&*window));
                Ok(Self::Sheet { parent, state, spec: spec.clone() })
            }
            SurfaceKind::Popover { anchor, spec, .. } => {
                if ![anchor.x, anchor.y, anchor.w, anchor.h].into_iter().all(f32::is_finite) {
                    return Err("The AppKit popover anchor is invalid".into());
                }
                Ok(Self::Popover(make_popover(window, source, *anchor, spec.edge, state)?))
            }
            _ => Err("The AppKit surface does not have an attached presentation kind".into()),
        }
    }

    fn state(&self) -> &Rc<State> {
        match self {
            Self::Sheet { state, .. } => state,
            Self::Popover(popover) => &popover.state,
        }
    }

    pub(super) fn is_popover(&self) -> bool {
        matches!(self, Self::Popover(_))
    }

    pub(super) fn show(&self, window: &NSWindow) {
        let state = self.state();
        if state.persistent || state.phase.get() != Phase::Pending {
            return;
        }
        state.phase.set(Phase::Shown);
        match self {
            Self::Sheet { parent, .. } => {
                let Some(parent) = parent.load().filter(|parent| parent.isVisible()) else {
                    state.dismissed();
                    return;
                };
                let complete_state = state.clone();
                let completed = RcBlock::new(move |_| complete_state.dismissed());
                parent.beginSheet_completionHandler(window, Some(&completed));
                state.update_extent();
            }
            Self::Popover(popover) => {
                let Some(source) = popover.source.load().filter(|source| source.window().is_some()) else {
                    state.dismissed();
                    return;
                };
                let (rect, edge) = anchor(&source, popover.anchor, popover.edge);
                popover.popover.showRelativeToRect_ofView_preferredEdge(rect, &source, edge);
                if !popover.popover.isShown() {
                    state.dismissed();
                }
            }
        }
    }

    pub(super) fn update_content_height(&self, window: &NSWindow, content: f32) {
        let Self::Sheet { parent, state, spec } = self else { return };
        let Some(parent) = parent.load() else { return };
        let selected = spec.selected_detent.or_else(|| spec.detents.first().copied());
        if selected != Some(SheetDetent::FitContent) {
            return;
        }
        let height = f64::from(SheetDetent::FitContent.resolve(parent.contentLayoutRect().size.height as f32, content));
        let current = window.contentRectForFrameRect(window.frame()).size;
        if (current.height - height).abs() >= 1.0 {
            window.setContentSize(NSSize::new(current.width, height));
            state.update_extent();
        }
    }

    pub(super) fn close(&self, window: &NSWindow) {
        let state = self.state();
        if state.phase.replace(Phase::Closed) != Phase::Shown {
            return;
        }
        match self {
            Self::Sheet { parent, .. } => {
                if let Some(parent) = parent.load()
                    && parent.sheets().iter().any(|sheet| ptr::eq(&*sheet, window))
                {
                    parent.endSheet(window);
                }
            }
            Self::Popover(popover) => {
                popover.popover.setDelegate(None);
                popover.popover.close();
            }
        }
    }
}

fn make_popover(window: &NSWindow, source: &NSView, anchor: Rect, edge: PopoverEdge, state: Rc<State>) -> Result<Popover, String> {
    let main = MainThreadMarker::from(window);
    let content = window.contentView().ok_or("The AppKit popover has no render content")?;
    let size = content.bounds().size;
    let popover = NSPopover::new(main);
    // SAFETY: Initialize the main-thread controller with retained callback state.
    let controller: Retained<PopoverController> =
        unsafe { msg_send![super(main.alloc::<PopoverController>().set_ivars(state.clone())), init] };
    window.setContentView(None);
    controller.setView(&content);
    popover.setContentViewController(Some(&controller));
    popover.setContentSize(size);
    popover.setBehavior(NSPopoverBehavior::Transient);
    // SAFETY: Initialize the main-thread delegate with retained callback state.
    let delegate: Retained<PopoverDelegate> = unsafe { msg_send![super(main.alloc::<PopoverDelegate>().set_ivars(state.clone())), init] };
    popover.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    Ok(Popover { anchor, edge, source: Weak::new(source), popover, _delegate: delegate, menu_bar: None, state })
}

fn anchor(view: &NSView, rect: Rect, edge: PopoverEdge) -> (NSRect, NSRectEdge) {
    let bounds = view.bounds();
    let width = f64::from(rect.w).max(1.0).min(bounds.size.width.max(1.0));
    let height = f64::from(rect.h).max(1.0).min(bounds.size.height.max(1.0));
    let x = f64::from(rect.x).clamp(0.0, (bounds.size.width - width).max(0.0));
    let y = f64::from(rect.y).clamp(0.0, (bounds.size.height - height).max(0.0));
    let (y, top, bottom) = if view.isFlipped() {
        (bounds.origin.y + y, NSRectEdge::MinY, NSRectEdge::MaxY)
    } else {
        (bounds.max().y - y - height, NSRectEdge::MaxY, NSRectEdge::MinY)
    };
    let rtl = view.userInterfaceLayoutDirection() == NSUserInterfaceLayoutDirection::RightToLeft;
    let edge = match edge {
        PopoverEdge::Top => top,
        PopoverEdge::Bottom => bottom,
        PopoverEdge::Leading if rtl => NSRectEdge::MaxX,
        PopoverEdge::Leading => NSRectEdge::MinX,
        PopoverEdge::Trailing if rtl => NSRectEdge::MinX,
        PopoverEdge::Trailing => NSRectEdge::MaxX,
    };
    (NSRect::new(NSPoint::new(bounds.origin.x + x, y), NSSize::new(width, height)), edge)
}

define_class!(
    // SAFETY: AppKit calls the view controller on its owning thread.
    #[unsafe(super(NSViewController))]
    #[thread_kind = MainThreadOnly]
    #[name = "OctaraPopoverContentController"]
    #[ivars = Rc<State>]
    struct PopoverController;

    impl PopoverController {
        #[unsafe(method(viewDidLayout))]
        fn did_layout(&self) {
            // SAFETY: Forward the AppKit lifecycle method before measuring content.
            let _: () = unsafe { msg_send![super(self), viewDidLayout] };
            self.ivars().update_extent();
        }
    }
);

define_class!(
    // SAFETY: AppKit calls this delegate on the main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OctaraContainerPopoverDelegate"]
    #[ivars = Rc<State>]
    struct PopoverDelegate;

    // SAFETY: NSObject provides its protocol implementation.
    unsafe impl NSObjectProtocol for PopoverDelegate {}

    // SAFETY: All selectors use AppKit's delegate ABI.
    unsafe impl NSPopoverDelegate for PopoverDelegate {
        #[unsafe(method(popoverShouldClose:))]
        fn should_close(&self, _: &NSPopover) -> bool {
            if !self.ivars().persistent && self.ivars().phase.get() == Phase::Shown {
                self.ivars().request_close();
                false
            } else {
                true
            }
        }

        #[unsafe(method(popoverDidShow:))]
        fn did_show(&self, _: &NSNotification) {
            self.ivars().appeared();
        }

        #[unsafe(method(popoverDidClose:))]
        fn did_close(&self, _: &NSNotification) {
            self.ivars().dismissed();
        }
    }
);

impl super::MacWindow {
    pub(super) fn presentation_window(&self) -> Retained<NSWindow> {
        self.view.window().unwrap_or_else(|| self.window.clone())
    }
}
