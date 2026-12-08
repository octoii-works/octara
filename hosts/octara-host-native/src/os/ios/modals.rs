//! Window-owned UIKit menus and modal view controllers.

mod anchor;
mod menu;
mod pickers;

use super::IosWindow;
use crate::os::{PlatformEvent, PlatformSender, WindowModals};
use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchTime, MainThreadBound};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{ClassType, MainThreadMarker};
use objc2_foundation::NSString;
use objc2_ui_kit::{
    UIAlertAction, UIAlertActionStyle, UIAlertController, UIAlertControllerSeverity, UIAlertControllerStyle, UIViewController,
};
use octara::module::CallTicket;
use octara::runtime::SurfaceId;
use octara_core::model::scene::identity::TargetGuard;
use octara_core::model::surface::menu::MenuItemRole;
use octara_core::model::surface::modal::{AlertButton, AlertLevel, AlertPresentation, ModalRequest, ModalResult};
use std::cell::{Cell, RefCell};
use std::ptr::NonNull;
use std::rc::{Rc, Weak};

#[derive(Default)]
pub(super) struct Modals {
    active: Rc<RefCell<Option<Active>>>,
    deferred_back: Cell<Option<Option<TargetGuard>>>,
}

#[derive(Clone)]
enum Surface {
    Menu(Retained<menu::Anchor>),
    Controller(Controller),
}

#[derive(Clone)]
struct Controller {
    view: Retained<UIViewController>,
    _delegate: Option<Retained<pickers::Delegate>>,
}

struct Active {
    id: CallTicket,
    sender: PlatformSender,
    window: SurfaceId,
    surface: Surface,
    dismissed: ModalResult,
    picked: Option<ModalResult>,
    withdrawing: bool,
}

#[derive(Clone)]
struct Ticket {
    active: Weak<RefCell<Option<Active>>>,
    id: CallTicket,
}

impl Modals {
    pub(super) fn busy(&self) -> bool {
        self.active.borrow().is_some()
    }

    fn ticket(&self, id: CallTicket) -> Ticket {
        Ticket { active: Rc::downgrade(&self.active), id }
    }

    pub(super) fn interrupt(&self) {
        let id = self.active.borrow().as_ref().map(|active| active.id);
        if let Some(id) = id {
            self.ticket(id).cancel(false);
        }
    }

    pub(super) fn close(&self) {
        let active = self.active.borrow_mut().take();
        let Some(active) = active else { return };
        match &active.surface {
            Surface::Menu(anchor) => {
                anchor.dismiss();
                anchor.detach();
            }
            Surface::Controller(controller) => {
                if controller.view.presentingViewController().is_some() && !controller.view.isBeingDismissed() {
                    controller.view.dismissViewControllerAnimated_completion(false, None);
                }
            }
        }
    }
}

impl Ticket {
    fn record(&self, result: ModalResult) -> bool {
        let Some(active) = self.active.upgrade() else { return false };
        let mut active = active.borrow_mut();
        let Some(active) = active.as_mut().filter(|active| active.id == self.id) else { return false };
        if active.withdrawing || active.picked.is_some() {
            return false;
        }
        active.picked = Some(result);
        true
    }

    fn finish(&self) {
        let Some(slot) = self.active.upgrade() else { return };
        let active = {
            let mut slot = slot.borrow_mut();
            slot.take_if(|active| active.id == self.id)
        };
        let Some(Active { id, sender, window, surface, dismissed, picked, withdrawing }) = active else { return };
        if let Surface::Menu(anchor) = surface {
            anchor.detach();
        }
        if !withdrawing {
            crate::os::complete_effect(&sender, window, id, picked.unwrap_or(dismissed));
        }
        sender.send_event(PlatformEvent::WindowRedrawRequested(window));
    }

    fn cancel(&self, withdraw: bool) {
        let Some(slot) = self.active.upgrade() else { return };
        let menu = {
            let mut slot = slot.borrow_mut();
            let Some(active) = slot.as_mut().filter(|active| active.id == self.id) else { return };
            active.withdrawing |= withdraw;
            active.picked = Some(active.dismissed.clone());
            match &active.surface {
                Surface::Menu(anchor) => Some(anchor.clone()),
                Surface::Controller(_) => None,
            }
        };
        if let Some(anchor) = menu {
            anchor.dismiss();
            if !anchor.was_shown() {
                self.finish();
            }
        } else {
            self.settle_controller(true);
        }
    }

    // UIKit owns the dismissal animation after an alert action or the color picker's close button.
    fn auto_dismissed(&self, result: ModalResult) {
        if self.record(result) {
            self.defer_settle(false);
        }
    }

    fn dismiss_with(&self, result: ModalResult) {
        if self.record(result) {
            self.settle_controller(true);
        }
    }

    fn settle_controller(&self, dismiss: bool) {
        let Some(slot) = self.active.upgrade() else { return };
        let controller = {
            let slot = slot.borrow();
            match slot.as_ref() {
                Some(Active { id, surface: Surface::Controller(controller), .. }) if *id == self.id => controller.view.clone(),
                _ => return,
            }
        };
        if controller.isBeingPresented() || controller.isBeingDismissed() {
            self.defer_settle(dismiss);
        } else if controller.presentingViewController().is_none() {
            self.finish();
        } else if dismiss {
            let ticket = self.clone();
            let complete = RcBlock::new(move || ticket.finish());
            controller.dismissViewControllerAnimated_completion(true, Some(&complete));
        } else {
            self.defer_settle(false);
        }
    }

    fn defer_settle(&self, dismiss: bool) {
        let ticket = self.clone();
        // UIKit starts some automatic dismissals after the action returns and offers no completion block.
        on_main_after(16_000_000, move || ticket.settle_controller(dismiss));
    }
}

pub(super) fn on_main_after(nanoseconds: i64, run: impl FnOnce() + 'static) {
    let main = MainThreadMarker::new().expect("UIKit callbacks run on the main thread");
    let run = MainThreadBound::new(run, main);
    let _ = DispatchQueue::main().after(DispatchTime::NOW.time(nanoseconds), move || {
        let main = MainThreadMarker::new().expect("main dispatch queue");
        run.into_inner(main)();
    });
}

fn alert(
    main: MainThreadMarker,
    level: AlertLevel,
    style: UIAlertControllerStyle,
    message: &str,
    detail: Option<&str>,
    buttons: &[AlertButton],
    ticket: &Ticket,
) -> Controller {
    let title = NSString::from_str(message);
    let detail = detail.map(NSString::from_str);
    let alert = UIAlertController::alertControllerWithTitle_message_preferredStyle(Some(&title), detail.as_deref(), style, main);
    if level == AlertLevel::Critical && style == UIAlertControllerStyle::Alert {
        alert.setSeverity(UIAlertControllerSeverity::Critical);
    }
    let mut has_cancel = false;
    for (index, button) in buttons.iter().enumerate() {
        let style = match button.role {
            MenuItemRole::Destructive => UIAlertActionStyle::Destructive,
            MenuItemRole::Cancel if !has_cancel => {
                has_cancel = true;
                UIAlertActionStyle::Cancel
            }
            _ => UIAlertActionStyle::Default,
        };
        let ticket = ticket.clone();
        let action = RcBlock::new(move |_: NonNull<UIAlertAction>| ticket.auto_dismissed(ModalResult::Alert(Some(index))));
        let label = NSString::from_str(&button.label);
        alert.addAction(&UIAlertAction::actionWithTitle_style_handler(Some(&label), style, Some(&action), main));
    }
    Controller { view: Retained::into_super(alert), _delegate: None }
}

impl IosWindow {
    pub(super) fn sync_modal_back(&mut self, owner: Option<TargetGuard>) {
        if self.modals.busy() || self.owns_presentation() {
            self.modals.deferred_back.set(Some(owner));
        } else if let Some(back) = &mut self.back {
            self.modals.deferred_back.set(None);
            back.sync(owner);
        }
    }

    pub(super) fn restore_modal_back(&mut self) {
        if !self.modals.busy()
            && !self.owns_presentation()
            && let Some(owner) = self.modals.deferred_back.take()
            && let Some(back) = &mut self.back
        {
            back.sync(owner);
        }
    }
}

impl WindowModals for IosWindow {
    fn present_modal(&mut self, id: CallTicket, modal: ModalRequest) -> Option<ModalRequest> {
        if self.modals.busy() || self.suspended || self.back.as_ref().is_some_and(|back| back.transition_pending()) || !self.native_focus()
        {
            return Some(modal);
        }
        let Some(root) = self.presentation_root() else { return Some(modal) };
        let content = self.content.as_super();
        if root.presentedViewController().is_some() || root.transitionCoordinator().is_some() || content.window().is_none() {
            return Some(modal);
        }

        let main = MainThreadMarker::from(content);
        let ticket = self.modals.ticket(id);
        let surface = match &modal {
            ModalRequest::PopupMenu { menu, at } => {
                let Some(anchor) = menu::anchor(content, menu, *at, &ticket) else { return Some(modal) };
                Surface::Menu(anchor)
            }
            ModalRequest::Alert { presentation, level, message, detail, buttons } => {
                if buttons.is_empty() {
                    return Some(modal);
                }
                let style = match presentation {
                    AlertPresentation::Dialog => UIAlertControllerStyle::Alert,
                    AlertPresentation::ActionSheet { .. } => UIAlertControllerStyle::ActionSheet,
                };
                let mut controller = alert(main, *level, style, message, detail.as_deref(), buttons, &ticket);
                if let AlertPresentation::ActionSheet { anchor } = presentation
                    && let Some(popover) = anchor::anchor_popover(&controller.view, content, *anchor)
                {
                    let delegate = pickers::Delegate::new(main, &ticket);
                    // SAFETY: The controller retains the delegate through popover dismissal.
                    unsafe { popover.as_super().setDelegate(Some(ProtocolObject::from_ref(&*delegate))) };
                    controller._delegate = Some(delegate);
                }
                Surface::Controller(controller)
            }
            ModalRequest::DatePicker { spec, .. } => {
                let Some(controller) = pickers::date(main, spec, &ticket) else { return Some(modal) };
                Surface::Controller(controller)
            }
            ModalRequest::ColorPicker { spec, .. } => {
                let Some(controller) = pickers::color(main, spec, &ticket) else { return Some(modal) };
                Surface::Controller(controller)
            }
        };

        self.modals.active.replace(Some(Active {
            id,
            sender: self.sender.clone(),
            window: self.id,
            surface: surface.clone(),
            dismissed: ModalResult::dismissed(&modal),
            picked: None,
            withdrawing: false,
        }));
        if let Some(back) = &mut self.back {
            back.set_active(false);
        }
        match surface {
            Surface::Menu(anchor) => anchor.present(content),
            Surface::Controller(Controller { view: controller, .. }) => {
                root.presentViewController_animated_completion(&controller, true, None);
                if controller.presentingViewController().is_none() {
                    ticket.finish();
                }
            }
        }
        None
    }

    fn dismiss_modal(&mut self, id: CallTicket) {
        self.modals.ticket(id).cancel(true);
    }
}

impl Drop for IosWindow {
    fn drop(&mut self) {
        self.modals.close();
    }
}
