//! Window-scoped admission of GPU contacts while native Apple menus track.

use super::PointerPhase;
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
};

/// What to send to the GPU input router. Native event dispatch still runs normally.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TouchAdmission {
    Deliver,
    Suppress,
    /// The GPU had already received this contact's start.
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Contact {
    Delivered,
    Interrupted,
    Suppressed,
    SuppressedStart,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct TrackedMenu(u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CloseCommit(u64);

#[derive(Default)]
struct State {
    menus: BTreeSet<TrackedMenu>,
    probed_menu: bool,
    close: Option<CloseCommit>,
    generation: u64,
    contacts: BTreeMap<u64, Contact>,
}

impl State {
    fn begin_menu(&mut self) -> u64 {
        self.generation = self.generation.checked_add(1).expect("system menu generation exhausted");
        self.close = None;
        for contact in self.contacts.values_mut() {
            if *contact == Contact::Delivered {
                *contact = Contact::Interrupted;
            }
        }
        self.generation
    }

    fn request_close(&mut self) -> Option<CloseCommit> {
        if !self.menus.is_empty() || self.probed_menu {
            return None;
        }
        let commit = CloseCommit(self.generation);
        self.close = Some(commit);
        Some(commit)
    }

    fn blocks(&self) -> bool {
        self.probed_menu || !self.menus.is_empty() || self.close.is_some()
    }

    fn suppress_start(&mut self, id: u64) {
        self.contacts.insert(id, Contact::SuppressedStart);
    }

    fn admit(&mut self, id: u64, phase: PointerPhase, fenced_start: bool) -> TouchAdmission {
        if phase == PointerPhase::Started {
            if fenced_start {
                self.suppress_start(id);
            }
            let suppressed = self.blocks() || self.contacts.get(&id) == Some(&Contact::SuppressedStart);
            self.contacts.insert(id, if suppressed { Contact::Suppressed } else { Contact::Delivered });
            return if suppressed { TouchAdmission::Suppress } else { TouchAdmission::Deliver };
        }

        let terminal = matches!(phase, PointerPhase::Ended | PointerPhase::Cancelled);
        let contact = if terminal { self.contacts.remove(&id) } else { self.contacts.get(&id).copied() };
        match contact {
            Some(Contact::Interrupted) => {
                if !terminal {
                    self.contacts.insert(id, Contact::Suppressed);
                }
                TouchAdmission::Cancel
            }
            Some(Contact::Suppressed | Contact::SuppressedStart) => TouchAdmission::Suppress,
            Some(Contact::Delivered) => TouchAdmission::Deliver,
            None if terminal || self.blocks() => TouchAdmission::Suppress,
            None => TouchAdmission::Deliver,
        }
    }
}

/// Own one gate per physical window. All Apple entry points are on its owning UI thread.
#[derive(Default)]
pub(super) struct SystemOverlayTouchGate {
    state: RefCell<State>,
    #[cfg(target_os = "macos")]
    dismissing_mouse_down: std::cell::Cell<Option<appkit::MouseDown>>,
}

impl SystemOverlayTouchGate {
    pub(super) fn admit(&self, contact: u64, phase: PointerPhase) -> TouchAdmission {
        self.state.borrow_mut().admit(contact, phase, false)
    }

    fn menu_opened(&self) -> TrackedMenu {
        let mut state = self.state.borrow_mut();
        let menu = TrackedMenu(state.begin_menu());
        state.menus.insert(menu);
        menu
    }

    fn menu_closed(&self, menu: TrackedMenu) -> Option<CloseCommit> {
        let mut state = self.state.borrow_mut();
        if !state.menus.remove(&menu) {
            return None;
        }
        state.request_close()
    }

    #[cfg(any(target_os = "ios", test))]
    fn observe_uikit_visibility(&self, visible: bool) -> Option<CloseCommit> {
        let mut state = self.state.borrow_mut();
        if state.probed_menu == visible {
            return None;
        }
        state.probed_menu = visible;
        if visible {
            state.begin_menu();
            None
        } else {
            state.request_close()
        }
    }

    fn commit_close(&self, commit: CloseCommit) {
        let mut state = self.state.borrow_mut();
        if state.close == Some(commit) {
            state.close = None;
        }
    }
}

/// Holds UIKit pointer admission until an explicitly presented menu has dismissed.
#[cfg(target_os = "ios")]
pub(super) struct EditMenuTracking {
    gate: std::rc::Rc<SystemOverlayTouchGate>,
    menu: TrackedMenu,
}

#[cfg(target_os = "ios")]
impl EditMenuTracking {
    pub(super) fn new(gate: std::rc::Rc<SystemOverlayTouchGate>) -> Self {
        let menu = gate.menu_opened();
        Self { gate, menu }
    }
}

#[cfg(target_os = "ios")]
impl Drop for EditMenuTracking {
    fn drop(&mut self) {
        if let Some(close) = self.gate.menu_closed(self.menu) {
            self.gate.commit_close(close);
        }
    }
}

#[cfg(target_os = "macos")]
pub(super) use appkit::AppKitMenuTracking;

#[cfg(target_os = "macos")]
mod appkit {
    use super::*;
    use block2::RcBlock;
    use dispatch2::{DispatchQueue, MainThreadBound};
    use objc2::{
        MainThreadMarker,
        rc::{Retained, Weak as ObjcWeak},
        runtime::{NSObjectProtocol, ProtocolObject},
    };
    use objc2_app_kit::{
        NSApplication, NSEvent, NSEventType, NSMenu, NSMenuDidBeginTrackingNotification, NSMenuDidEndTrackingNotification, NSWindow,
    };
    use objc2_foundation::{NSNotification, NSNotificationCenter, NSNotificationName};
    use std::{
        ptr::{self, NonNull},
        rc::{Rc, Weak},
    };

    /// Keep the observer alive for the lifetime of the window.
    pub(in crate::os) struct AppKitMenuTracking {
        center: Retained<NSNotificationCenter>,
        observers: [Retained<ProtocolObject<dyn NSObjectProtocol>>; 2],
        tracking: Rc<Tracking>,
    }

    impl Drop for AppKitMenuTracking {
        fn drop(&mut self) {
            for observer in &self.observers {
                // SAFETY: Each retained token was registered with this center.
                unsafe { self.center.removeObserver(ProtocolObject::as_ref(observer)) };
            }
            if let Some(gate) = self.tracking.gate.upgrade() {
                for (_, menu) in self.tracking.menus.take() {
                    if let Some(commit) = gate.menu_closed(menu) {
                        gate.commit_close(commit);
                    }
                }
            }
        }
    }

    struct Tracking {
        window: ObjcWeak<NSWindow>,
        gate: Weak<SystemOverlayTouchGate>,
        menus: RefCell<BTreeMap<usize, TrackedMenu>>,
    }

    impl SystemOverlayTouchGate {
        pub(in crate::os) fn watch_appkit(self: &Rc<Self>, window: &NSWindow) -> AppKitMenuTracking {
            let main = MainThreadMarker::from(window);
            let center = NSNotificationCenter::defaultCenter();
            let tracking = Rc::new(Tracking { window: ObjcWeak::new(window), gate: Rc::downgrade(self), menus: RefCell::default() });
            // SAFETY: AppKit exports these immutable public notification names.
            let (begin, end) = unsafe { (NSMenuDidBeginTrackingNotification, NSMenuDidEndTrackingNotification) };
            let observers =
                [observe(&center, begin, &tracking, main, Tracking::begin), observe(&center, end, &tracking, main, Tracking::end)];
            AppKitMenuTracking { center, observers, tracking }
        }

        /// Check before forwarding an AppKit button event to the GPU.
        pub(in crate::os) fn admit_appkit(&self, event: &NSEvent, phase: PointerPhase) -> TouchAdmission {
            let dismissal = self.dismissing_mouse_down.get();
            if let Some(dismissal) = dismissal
                && MouseDown::from_event(event) == Some(dismissal)
            {
                return self.state.borrow_mut().admit(event.buttonNumber() as u64, phase, true);
            }
            self.admit(event.buttonNumber() as u64, phase)
        }
    }

    fn observe(
        center: &NSNotificationCenter,
        name: &NSNotificationName,
        tracking: &Rc<Tracking>,
        main: MainThreadMarker,
        callback: fn(&Tracking, &NSNotification, MainThreadMarker),
    ) -> Retained<ProtocolObject<dyn NSObjectProtocol>> {
        let tracking = MainThreadBound::new(tracking.clone(), main);
        let block = RcBlock::new(move |notification: NonNull<NSNotification>| {
            let Some(main) = MainThreadMarker::new() else { return };
            // SAFETY: NotificationCenter lends a live notification through the block.
            let notification = unsafe { notification.as_ref() };
            callback(tracking.get(main), notification, main);
        });
        // SAFETY: The block's captured state is thread-bound, does not retain the
        // window, and ignores notifications delivered outside the main thread.
        unsafe { center.addObserverForName_object_queue_usingBlock(Some(name), None, None, &block) }
    }

    impl Tracking {
        fn begin(&self, notice: &NSNotification, main: MainThreadMarker) {
            let Some(window) = self.window.load() else { return };
            let Some(menu) = notice.object().and_then(|object| object.downcast::<NSMenu>().ok()) else { return };
            let app = NSApplication::sharedApplication(main);
            let event_window = app.currentEvent().and_then(|event| event.window(main));
            let main_menu = app.mainMenu().is_some_and(|main_menu| ptr::eq(&*main_menu, &*menu));
            let belongs = if main_menu {
                // The application menu bar acts on the key window.
                window.isKeyWindow()
            } else {
                event_window.as_deref().is_some_and(|owner| ptr::eq(owner, &*window))
            };
            if !belongs {
                return;
            }
            if let Some(gate) = self.gate.upgrade() {
                let mut menus = self.menus.borrow_mut();
                menus.entry(ptr::from_ref(&*menu).addr()).or_insert_with(|| gate.menu_opened());
            }
        }

        fn end(&self, notice: &NSNotification, main: MainThreadMarker) {
            let Some(menu) = notice.object() else { return };
            let Some(token) = self.menus.borrow_mut().remove(&ptr::from_ref(&*menu).addr()) else { return };
            let Some(gate) = self.gate.upgrade() else { return };
            let Some(commit) = gate.menu_closed(token) else { return };
            let event = NSApplication::sharedApplication(main).currentEvent();
            gate.dismissing_mouse_down.set(event.as_deref().and_then(MouseDown::from_event));
            // A nested tracking loop can finish before the outer AppKit dispatch
            // returns. Keep the gate closed until dispatch has unwound.
            let gate = MainThreadBound::new(Rc::downgrade(&gate), main);
            DispatchQueue::main().exec_async(move || {
                let main = MainThreadMarker::new().expect("AppKit menu completion runs on the main queue");
                if let Some(gate) = gate.into_inner(main).upgrade() {
                    gate.commit_close(commit);
                }
            });
        }
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    pub(super) struct MouseDown {
        number: isize,
        time: u64,
    }

    impl MouseDown {
        fn from_event(event: &NSEvent) -> Option<Self> {
            matches!(event.r#type(), NSEventType::LeftMouseDown | NSEventType::RightMouseDown | NSEventType::OtherMouseDown)
                .then(|| Self { number: event.eventNumber(), time: event.timestamp().to_bits() })
        }
    }
}

#[cfg(target_os = "ios")]
mod uikit {
    use super::*;
    use objc2::runtime::{AnyClass, NSObjectProtocol};
    use objc2_ui_kit::{UIEvent, UITouch, UITouchPhase, UIWindow};

    impl SystemOverlayTouchGate {
        /// Wrap UIWindow's normal event delivery. Observe the window before UIKit can
        /// dismiss the menu, then commit the observed close after native dispatch.
        pub(in crate::os) fn dispatch_uikit_event<R>(&self, window: &UIWindow, event: &UIEvent, deliver: impl FnOnce() -> R) -> R {
            if let Some(commit) = self.observe_uikit_visibility(menu_is_visible(window)) {
                self.commit_close(commit);
            }
            let touches = event.touchesForWindow(window);
            if let Some(touches) = &touches {
                let mut state = self.state.borrow_mut();
                if state.blocks() {
                    for touch in touches.iter().filter(|touch| touch.phase() == UITouchPhase::Began) {
                        state.suppress_start(Self::uikit_contact(&touch));
                    }
                }
            }
            let result = deliver();
            if let Some(commit) = self.observe_uikit_visibility(menu_is_visible(window)) {
                self.commit_close(commit);
            }
            if let Some(touches) = &touches {
                let mut state = self.state.borrow_mut();
                for touch in touches.iter().filter(|touch| matches!(touch.phase(), UITouchPhase::Ended | UITouchPhase::Cancelled)) {
                    let id = Self::uikit_contact(&touch);
                    // The system may handle an entire blocked contact without calling
                    // the content view, including its terminal callback.
                    if matches!(state.contacts.get(&id), Some(Contact::Suppressed | Contact::SuppressedStart)) {
                        state.contacts.remove(&id);
                    }
                }
            }
            result
        }

        /// Use the same key in the content responder and the window preflight.
        pub(in crate::os) fn uikit_contact(touch: &UITouch) -> u64 {
            std::ptr::from_ref(touch).addr() as u64
        }
    }

    fn menu_is_visible(window: &UIWindow) -> bool {
        if window.isHidden() || window.alpha() <= 0.02 {
            return false;
        }
        // UIKit exposes no window-level context-menu state. Inspect its direct
        // subviews using runtime class lookup and public UIView properties only.
        let Some(class) = AnyClass::get(c"_UIContextMenuContainerView") else { return false };
        window
            .subviews()
            .iter()
            .any(|view| view.isKindOfClass(class) && view.isUserInteractionEnabled() && !view.isHidden() && view.alpha() > 0.02)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dismissing_contact_stays_blocked_after_close_commits() {
        let gate = SystemOverlayTouchGate::default();
        let menu = gate.menu_opened();
        assert_eq!(gate.admit(1, PointerPhase::Started), TouchAdmission::Suppress);
        let close = gate.menu_closed(menu).unwrap();
        assert_eq!(gate.admit(2, PointerPhase::Started), TouchAdmission::Suppress);
        gate.commit_close(close);
        assert_eq!(gate.admit(1, PointerPhase::Moved), TouchAdmission::Suppress);
        assert_eq!(gate.admit(2, PointerPhase::Ended), TouchAdmission::Suppress);
        assert_eq!(gate.admit(3, PointerPhase::Started), TouchAdmission::Deliver);
        assert_eq!(gate.admit(1, PointerPhase::Ended), TouchAdmission::Suppress);
        assert_eq!(gate.admit(3, PointerPhase::Ended), TouchAdmission::Deliver);
        assert_eq!(gate.admit(1, PointerPhase::Started), TouchAdmission::Deliver);
    }

    #[test]
    fn a_menu_interrupts_an_existing_contact_even_if_it_closes_before_release() {
        let gate = SystemOverlayTouchGate::default();
        assert_eq!(gate.admit(1, PointerPhase::Started), TouchAdmission::Deliver);
        assert!(gate.observe_uikit_visibility(true).is_none());
        let close = gate.observe_uikit_visibility(false).unwrap();
        gate.commit_close(close);
        assert_eq!(gate.admit(1, PointerPhase::Moved), TouchAdmission::Cancel);
        assert_eq!(gate.admit(1, PointerPhase::Ended), TouchAdmission::Suppress);
        assert_eq!(gate.admit(1, PointerPhase::Started), TouchAdmission::Deliver);
    }

    #[test]
    fn independent_windows_and_stale_menu_completions_do_not_change_admission() {
        let first = SystemOverlayTouchGate::default();
        let second = SystemOverlayTouchGate::default();
        let menu = first.menu_opened();
        let stale = first.menu_closed(menu).unwrap();
        let next = first.menu_opened();
        let nested = first.menu_opened();
        assert!(first.menu_closed(next).is_none());
        first.commit_close(stale);
        assert_eq!(first.admit(10, PointerPhase::Started), TouchAdmission::Suppress);
        assert_eq!(second.admit(10, PointerPhase::Started), TouchAdmission::Deliver);
        first.commit_close(first.menu_closed(nested).unwrap());
        assert_eq!(first.admit(10, PointerPhase::Cancelled), TouchAdmission::Suppress);
        assert_eq!(first.admit(10, PointerPhase::Started), TouchAdmission::Deliver);
    }

    #[test]
    fn preflight_and_reposted_dismissals_survive_an_early_commit() {
        let mut state = State::default();
        state.suppress_start(1);
        assert_eq!(state.admit(1, PointerPhase::Started, false), TouchAdmission::Suppress);
        assert_eq!(state.admit(1, PointerPhase::Ended, false), TouchAdmission::Suppress);
        assert_eq!(state.admit(2, PointerPhase::Started, true), TouchAdmission::Suppress);
        assert_eq!(state.admit(2, PointerPhase::Ended, false), TouchAdmission::Suppress);
        assert_eq!(state.admit(2, PointerPhase::Started, false), TouchAdmission::Deliver);
    }
}
