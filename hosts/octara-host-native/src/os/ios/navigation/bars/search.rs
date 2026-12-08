use super::Send;
use objc2::rc::{Retained, Weak};
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_foundation::NSString;
use objc2_ui_kit::{
    UIControlEvents, UISearchBar, UISearchBarStyle, UISearchController, UISearchResultsUpdating, UISearchTextField, UIView,
    UIViewController,
};
use octara_core::model::surface::surface::{ChromeAction, NavigationSearch};
use std::cell::{Cell, RefCell};

pub(super) struct Search {
    controller: Retained<UISearchController>,
    bar: Retained<UISearchBar>,
    delegate: Retained<Delegate>,
    presenter: Option<Weak<UIViewController>>,
    spec: NavigationSearch,
}

struct Events {
    id: String,
    send: Send,
    last: RefCell<String>,
    applying: Cell<bool>,
}

define_class!(
    // SAFETY: UIKit delivers updater and text-field actions on the main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OctaraNavigationSearchDelegate"]
    #[ivars = Events]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    // SAFETY: UIKit lends the active search controller for the callback.
    unsafe impl UISearchResultsUpdating for Delegate {
        #[unsafe(method(updateSearchResultsForSearchController:))]
        fn changed(&self, controller: &UISearchController) {
            let events = self.ivars();
            if events.applying.get() {
                return;
            }
            let text = controller.searchBar().text().map_or_else(String::new, |text| text.to_string());
            if *events.last.borrow() != text {
                events.last.replace(text.clone());
                (events.send)(ChromeAction::NavigationSearch { id: events.id.clone(), text });
            }
        }
    }

    impl Delegate {
        #[unsafe(method(octaraNavigationSearchSubmit:))]
        fn submit(&self, field: &UISearchTextField) {
            field.resignFirstResponder();
        }
    }
);

impl Search {
    pub(super) fn new(main: MainThreadMarker, spec: &NavigationSearch, send: Send) -> Self {
        let controller = UISearchController::initWithSearchResultsController(main.alloc(), None);
        controller.setObscuresBackgroundDuringPresentation(false);
        controller.setHidesNavigationBarDuringPresentation(false);
        let bar = controller.searchBar();
        bar.setSearchBarStyle(UISearchBarStyle::Minimal);
        bar.setPlaceholder(Some(&NSString::from_str(&spec.placeholder)));
        bar.setText(Some(&NSString::from_str(&spec.text)));
        // SAFETY: Initialize the UIKit updater after installing its main-thread state.
        let state = Events { id: spec.id.clone(), send, last: RefCell::new(spec.text.clone()), applying: Cell::new(false) };
        let delegate: Retained<Delegate> = unsafe { msg_send![super(main.alloc::<Delegate>().set_ivars(state)), init] };
        controller.setSearchResultsUpdater(Some(ProtocolObject::from_ref(&*delegate)));
        // SAFETY: The retained delegate implements this text-field action.
        unsafe {
            bar.searchTextField().addTarget_action_forControlEvents(
                Some(&*delegate),
                sel!(octaraNavigationSearchSubmit:),
                UIControlEvents::EditingDidEndOnExit,
            );
        }
        Self { controller, bar, delegate, presenter: None, spec: spec.clone() }
    }

    pub(super) fn id(&self) -> &str {
        &self.spec.id
    }

    pub(super) fn view(&self) -> &UIView {
        &self.bar
    }

    pub(super) fn is_editing(&self) -> bool {
        self.bar.searchTextField().isFirstResponder()
    }

    pub(super) fn bind_presentation_context(&mut self, content: &UIView) {
        let Some(presenter) = content.nextResponder().and_then(|responder| responder.downcast::<UIViewController>().ok()) else { return };
        if self.presenter.as_ref().and_then(Weak::load).is_some_and(|prior| std::ptr::eq(&*prior, &*presenter)) {
            return;
        }
        self.release_presentation_context();
        if !presenter.definesPresentationContext() {
            presenter.setDefinesPresentationContext(true);
            self.presenter = Some(Weak::new(&*presenter));
        }
    }

    fn release_presentation_context(&mut self) {
        if let Some(presenter) = self.presenter.take().and_then(|presenter| presenter.load()) {
            presenter.setDefinesPresentationContext(false);
        }
    }

    pub(super) fn update(&mut self, spec: &NavigationSearch) {
        if self.spec.placeholder != spec.placeholder {
            self.bar.setPlaceholder(Some(&NSString::from_str(&spec.placeholder)));
        }
        if self.spec.text != spec.text {
            let text = NSString::from_str(&spec.text);
            let events = self.delegate.ivars();
            events.last.replace(spec.text.clone());
            if self.bar.text().as_deref() != Some(&*text) {
                events.applying.set(true);
                let _update = std::mem::DropGuard::new((), |()| events.applying.set(false));
                self.bar.setText(Some(&text));
            }
        }
        if self.spec != *spec {
            self.spec = spec.clone();
        }
    }
}

impl Drop for Search {
    fn drop(&mut self) {
        self.controller.setSearchResultsUpdater(None);
        // SAFETY: Remove the same target and action installed by this search.
        unsafe {
            self.bar.searchTextField().removeTarget_action_forControlEvents(
                Some(&*self.delegate),
                Some(sel!(octaraNavigationSearchSubmit:)),
                UIControlEvents::EditingDidEndOnExit,
            );
        }
        self.controller.setActive(false);
        self.bar.endEditing(true);
        self.bar.removeFromSuperview();
        self.release_presentation_context();
    }
}
