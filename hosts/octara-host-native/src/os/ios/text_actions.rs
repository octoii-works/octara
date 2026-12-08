use super::modals::on_main_after;
use crate::os::RequestCleanup;
use crate::os::system_overlay_touch_gate::{EditMenuTracking, SystemOverlayTouchGate};
use block2::RcBlock;
use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyClass, ProtocolObject};
use objc2::{DefinedClass, MainThreadOnly, Message, define_class, msg_send};
use objc2_avf_audio::{AVSpeechBoundary, AVSpeechSynthesizer, AVSpeechUtterance};
use objc2_core_foundation::CGPoint;
use objc2_foundation::{NSArray, NSObject, NSObjectProtocol, NSString};
use objc2_ui_kit::{
    UIAction, UIEditMenuConfiguration, UIEditMenuInteraction, UIEditMenuInteractionAnimating, UIEditMenuInteractionDelegate, UIMenu,
    UIMenuElement, UIReferenceLibraryViewController, UIView, UIViewController,
};
use octara::bridge::{FfiHandle, FfiRect, FfiStr};
use octara_core::model::scene::geometry::Rect;
use octara_core::model::surface::effect::{TextAction, TextActions};
use std::cell::{Cell, RefCell};
use std::ptr::NonNull;
use std::rc::Rc;

unsafe extern "C" {
    fn octara_can_translate_text() -> bool;
    fn octara_translate_text(controller: FfiHandle, text: FfiStr<'_>, anchor: FfiRect) -> bool;
}

thread_local! {
    // SAFETY: The presenter uses the synthesizer on the UIKit main thread and retains it
    // across calls so that pending speech can finish.
    static SPEECH: Retained<AVSpeechSynthesizer> = unsafe { AVSpeechSynthesizer::new() };
}

type Reply = Box<dyn FnOnce(Option<TextAction>)>;

struct Outcome {
    selected: Cell<Option<TextAction>>,
    reply: RefCell<Option<Reply>>,
    tracking: RefCell<Option<EditMenuTracking>>,
}

impl Outcome {
    fn finish(&self) {
        self.tracking.borrow_mut().take();
        let reply = self.reply.borrow_mut().take();
        if let Some(reply) = reply {
            reply(self.selected.get());
        }
    }
}

struct State {
    actions: Vec<TextAction>,
    gate: Rc<SystemOverlayTouchGate>,
    outcome: Rc<Outcome>,
    shown: Cell<bool>,
}

define_class!(
    // SAFETY: UIKit owns the interactions and dispatches their delegate methods on the main thread.
    #[unsafe(super(NSObject))]
    #[name = "OctaraEditMenuDelegate"]
    #[thread_kind = MainThreadOnly]
    #[ivars = State]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl UIEditMenuInteractionDelegate for Delegate {
        #[unsafe(method_id(editMenuInteraction:menuForConfiguration:suggestedActions:))]
        fn menu(
            &self,
            _interaction: &UIEditMenuInteraction,
            _configuration: &UIEditMenuConfiguration,
            _suggested: &NSArray<UIMenuElement>,
        ) -> Option<Retained<UIMenu>> {
            let actions: Vec<Retained<UIMenuElement>> = self
                .ivars()
                .actions
                .iter()
                .map(|&action| {
                    let title = NSString::from_str(match action {
                        TextAction::Copy => "Copy",
                        TextAction::Cut => "Cut",
                        TextAction::Paste => "Paste",
                        TextAction::SelectAll => "Select All",
                        TextAction::LookUp => "Look Up",
                        TextAction::Translate => "Translate",
                        TextAction::Speak => "Speak",
                    });
                    let outcome = self.ivars().outcome.clone();
                    let handler = RcBlock::new(move |_| outcome.selected.set(Some(action)));
                    // SAFETY: The handler is copied by UIKit and receives a live UIAction.
                    unsafe { UIAction::actionWithTitle_image_identifier_handler(&title, None, None, RcBlock::as_ptr(&handler), self.mtm()) }
                        .into_super()
                })
                .collect();
            Some(UIMenu::menuWithChildren(&NSArray::from_retained_slice(&actions), self.mtm()))
        }

        #[unsafe(method(editMenuInteraction:willPresentMenuForConfiguration:animator:))]
        fn will_present(
            &self,
            _interaction: &UIEditMenuInteraction,
            _configuration: &UIEditMenuConfiguration,
            _animator: &ProtocolObject<dyn UIEditMenuInteractionAnimating>,
        ) {
            let state = self.ivars();
            if !state.shown.replace(true) {
                state.outcome.tracking.replace(Some(EditMenuTracking::new(state.gate.clone())));
            }
        }

        #[unsafe(method(editMenuInteraction:willDismissMenuForConfiguration:animator:))]
        fn will_dismiss(
            &self,
            _interaction: &UIEditMenuInteraction,
            _configuration: &UIEditMenuConfiguration,
            animator: &ProtocolObject<dyn UIEditMenuInteractionAnimating>,
        ) {
            let outcome = self.ivars().outcome.clone();
            animator.addCompletion(&RcBlock::new(move || outcome.finish()));
        }
    }
);

struct Presented {
    view: Retained<UIView>,
    interaction: Retained<UIEditMenuInteraction>,
    delegate: Retained<Delegate>,
}

impl Drop for Presented {
    fn drop(&mut self) {
        let outcome = &self.delegate.ivars().outcome;
        outcome.reply.borrow_mut().take();
        self.interaction.dismissMenu();
        self.view.removeInteraction(ProtocolObject::from_ref(&*self.interaction));
        outcome.tracking.borrow_mut().take();
    }
}

pub(super) fn present(
    view: &UIView,
    controller: &UIViewController,
    gate: Rc<SystemOverlayTouchGate>,
    request: TextActions,
    reply: impl FnOnce(Option<TextAction>) + 'static,
) -> Option<RequestCleanup> {
    let mut actions = request.actions;
    let selected_text = !request.selection.trim().is_empty();
    actions.retain(|action| match action {
        TextAction::LookUp | TextAction::Speak => selected_text,
        // SAFETY: This function only reports OS availability.
        TextAction::Translate => selected_text && unsafe { octara_can_translate_text() },
        _ => true,
    });
    if actions.is_empty() || view.window().is_none() || AnyClass::get(c"UIEditMenuInteraction").is_none() {
        return None;
    }
    let bounds = view.bounds();
    let point = request.anchor.rect.map_or_else(
        || CGPoint::new(bounds.origin.x + bounds.size.width * 0.5, bounds.origin.y + bounds.size.height * 0.5),
        |rect| CGPoint::new(f64::from(rect.x + rect.w * 0.5), f64::from(rect.y + rect.h * 0.5)),
    );
    if !point.x.is_finite() || !point.y.is_finite() || bounds.size.width < 1.0 || bounds.size.height < 1.0 {
        return None;
    }
    let point = CGPoint::new(
        point.x.clamp(bounds.origin.x, bounds.origin.x + bounds.size.width - 1.0),
        point.y.clamp(bounds.origin.y, bounds.origin.y + bounds.size.height - 1.0),
    );
    let anchor = Rect::new(point.x as f32, point.y as f32, 1.0, 1.0);

    let controller = Weak::new(controller);
    let selection = request.selection;
    let outcome = Rc::new(Outcome {
        selected: Cell::new(None),
        tracking: RefCell::default(),
        reply: RefCell::new(Some(Box::new(move |action| {
            reply(action.filter(|&action| perform(action, &controller, &selection, anchor)));
        }))),
    });
    let main = view.mtm();
    let state = State { actions, gate, outcome, shown: Cell::new(false) };
    // SAFETY: Initialize NSObject after setting the Rust ivars on the main thread.
    let delegate: Retained<Delegate> = unsafe { msg_send![super(main.alloc::<Delegate>().set_ivars(state)), init] };
    let interaction = UIEditMenuInteraction::initWithDelegate(main.alloc(), Some(ProtocolObject::from_ref(&*delegate)));
    view.addInteraction(ProtocolObject::from_ref(&*interaction));
    // SAFETY: UIKit generates its own identifier for this menu.
    let configuration = unsafe { UIEditMenuConfiguration::configurationWithIdentifier_sourcePoint(None, point, main) };
    interaction.presentEditMenuWithConfiguration(&configuration);

    // A denied presentation provides no dismissal callback.
    let weak = Weak::new(&*delegate);
    on_main_after(1_000_000_000, move || {
        if let Some(delegate) = weak.load()
            && !delegate.ivars().shown.get()
        {
            delegate.ivars().outcome.finish();
        }
    });
    let presented = Presented { view: view.retain(), interaction, delegate };
    Some(Box::new(move || drop(presented)))
}

fn perform(action: TextAction, controller: &Weak<UIViewController>, selection: &str, anchor: Rect) -> bool {
    match action {
        TextAction::LookUp => {
            let Some(controller) = controller.load().filter(|controller| controller.presentedViewController().is_none()) else {
                return false;
            };
            let term = NSString::from_str(selection);
            let dictionary = UIReferenceLibraryViewController::initWithTerm(controller.mtm().alloc(), &term);
            controller.presentViewController_animated_completion(&dictionary, true, None);
            true
        }
        TextAction::Translate => {
            let Some(controller) = controller.load() else { return false };
            let presenter = NonNull::from(&*controller).cast();
            // SAFETY: Swift borrows the controller and UTF-8 on the UIKit main thread,
            // and copies the selection into a Swift String before returning.
            unsafe { octara_translate_text(FfiHandle::from(presenter), FfiStr::from(selection), anchor.into()) }
        }
        TextAction::Speak => {
            let term = NSString::from_str(selection);
            // SAFETY: The synthesis methods receive a live string and a fresh utterance on the main thread.
            SPEECH.with(|speech| unsafe {
                let utterance = AVSpeechUtterance::speechUtteranceWithString(&term);
                speech.stopSpeakingAtBoundary(AVSpeechBoundary::Immediate);
                speech.speakUtterance(&utterance);
            });
            true
        }
        _ => true,
    }
}
