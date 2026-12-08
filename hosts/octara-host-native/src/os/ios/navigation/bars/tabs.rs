use super::Send;
use crate::os::apple_symbols::icon_image;
use dispatch2::{DispatchQueue, MainThreadBound};
use objc2::rc::{Retained, Weak};
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_foundation::{NSArray, NSString};
use objc2_ui_kit::{NSObjectUIAccessibility, UITabBar, UITabBarDelegate, UITabBarItem, UIView};
use octara_core::model::surface::surface::{ChromeAction, TabBar, TabBarItem};
use std::cell::RefCell;
use std::collections::HashSet;
use std::ptr;

pub(super) struct Tabs {
    bar: Retained<UITabBar>,
    delegate: Retained<Delegate>,
}

struct Entry {
    spec: TabBarItem,
    item: Retained<UITabBarItem>,
}

struct State {
    entries: RefCell<Vec<Entry>>,
    selected: RefCell<Option<Retained<UITabBarItem>>>,
    send: Send,
}

define_class!(
    // SAFETY: UIKit delivers tab bar delegate callbacks on the main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OctaraTabBarDelegate"]
    #[ivars = State]
    struct Delegate;

    // SAFETY: NSObject supplies these protocol methods.
    unsafe impl NSObjectProtocol for Delegate {}

    // SAFETY: UIKit supplies a live tab bar and item to the main-thread callback.
    unsafe impl UITabBarDelegate for Delegate {
        #[unsafe(method(tabBar:didSelectItem:))]
        fn selected(&self, bar: &UITabBar, item: &UITabBarItem) {
            let state = self.ivars();
            let id = state
                .entries
                .borrow()
                .iter()
                .find(|entry| ptr::eq(&*entry.item, item) && entry.spec.enabled)
                .map(|entry| entry.spec.id.clone());
            if let Some(id) = id {
                (state.send)(ChromeAction::TabSelected { id });
            }
            // UIKit finishes its own selection after returning from the delegate.
            // Reconcile with the latest authored selection after that update.
            let pending = MainThreadBound::new((Weak::new(bar), Weak::new(self)), MainThreadMarker::from(self));
            DispatchQueue::main().exec_async(move || {
                let main = MainThreadMarker::new().expect("main dispatch queue");
                let (bar, delegate) = pending.into_inner(main);
                if let (Some(bar), Some(delegate)) = (bar.load(), delegate.load()) {
                    let selected = delegate.ivars().selected.borrow().clone();
                    select(&bar, selected.as_deref());
                }
            });
        }
    }
);

impl Tabs {
    pub(super) fn new(main: MainThreadMarker, send: Send) -> Self {
        let bar = UITabBar::new(main);
        bar.setTranslucent(true);
        let state = State { entries: RefCell::default(), selected: RefCell::default(), send };
        // SAFETY: Initialize the main-thread delegate after supplying its ivars.
        let delegate: Retained<Delegate> = unsafe { msg_send![super(main.alloc::<Delegate>().set_ivars(state)), init] };
        bar.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        Self { bar, delegate }
    }

    pub(super) fn view(&self) -> &UIView {
        &self.bar
    }

    pub(super) fn has_items(&self) -> bool {
        !self.delegate.ivars().entries.borrow().is_empty()
    }

    pub(super) fn update(&self, spec: Option<&TabBar>) {
        let state = self.delegate.ivars();
        let old = state.entries.take();
        let previous: Vec<_> = old.iter().map(|entry| entry.item.clone()).collect();
        let mut ids = HashSet::new();
        let main = MainThreadMarker::from(&*self.bar);
        let entries: Vec<_> = spec
            .into_iter()
            .flat_map(|spec| &spec.items)
            .filter(|item| ids.insert(item.id.as_str()))
            .map(|spec| {
                let existing = old.iter().find(|entry| entry.spec.id == spec.id);
                let item = existing.map_or_else(|| UITabBarItem::new(main), |entry| entry.item.clone());
                if existing.is_none_or(|entry| entry.spec != *spec) {
                    update_item(main, &item, spec, existing.map(|entry| &entry.spec));
                }
                Entry { spec: spec.clone(), item }
            })
            .collect();
        let items: Vec<_> = entries.iter().map(|entry| entry.item.clone()).collect();
        let selected = spec
            .and_then(|spec| spec.selected.as_deref())
            .and_then(|id| entries.iter().find(|entry| entry.spec.id == id && entry.spec.enabled).map(|entry| entry.item.clone()));
        state.entries.replace(entries);
        state.selected.replace(selected.clone());
        if previous.len() != items.len() || previous.iter().zip(&items).any(|(old, new)| !ptr::eq(&**old, &**new)) {
            self.bar.setItems_animated(Some(&NSArray::from_retained_slice(&items)), false);
        }
        select(&self.bar, selected.as_deref());
    }
}

impl Drop for Tabs {
    fn drop(&mut self) {
        self.bar.setDelegate(None);
        self.bar.removeFromSuperview();
    }
}

fn select(bar: &UITabBar, selected: Option<&UITabBarItem>) {
    if bar.selectedItem().as_deref().map(ptr::from_ref) != selected.map(ptr::from_ref) {
        bar.setSelectedItem(selected);
    }
}

fn update_item(main: MainThreadMarker, item: &UITabBarItem, spec: &TabBarItem, old: Option<&TabBarItem>) {
    if old.is_none_or(|old| old.label != spec.label) {
        let label = NSString::from_str(&spec.label);
        item.setTitle(Some(&label));
        item.setAccessibilityLabel(Some(&label), main);
    }
    if old.is_none_or(|old| old.icon != spec.icon) {
        let image = spec.icon.as_ref().and_then(|icon| icon_image(icon, 24.0));
        item.setImage(image.as_deref());
    }
    if old.is_none_or(|old| old.selected_icon != spec.selected_icon) {
        let selected = spec.selected_icon.as_ref().and_then(|icon| icon_image(icon, 24.0));
        item.setSelectedImage(selected.as_deref());
    }
    if old.is_none_or(|old| old.badge != spec.badge) {
        let badge = spec.badge.as_deref().map(NSString::from_str);
        item.setBadgeValue(badge.as_deref());
    }
    item.setEnabled(spec.enabled);
}
