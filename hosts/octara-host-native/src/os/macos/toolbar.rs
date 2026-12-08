//! Declarative AppKit toolbars. The content view still owns Octara's input and rendering.

mod items;
mod tracking;

use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSMenuItem, NSSearchField, NSSegmentedControl, NSToolbar, NSToolbarDelegate, NSToolbarFlexibleSpaceItemIdentifier, NSToolbarItem,
    NSToolbarItemIdentifier, NSToolbarSpaceItemIdentifier, NSView, NSWindow,
};
use objc2_foundation::{NSArray, NSString};
use octara_core::model::surface::surface::{ChromeAction, ToolbarItem, WindowToolbar};
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::ptr;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

pub(super) struct Toolbar {
    window: Weak<NSWindow>,
    toolbar: Retained<NSToolbar>,
    delegate: Retained<Delegate>,
}

#[derive(Clone)]
struct Entry {
    identifier: Retained<NSString>,
    spec: ToolbarItem,
    bridge: Option<Retained<tracking::Bridge>>,
}

struct State {
    entries: RefCell<Vec<Entry>>,
    updating: Cell<bool>,
    send: Rc<dyn Fn(ChromeAction)>,
}

define_class!(
    // SAFETY: AppKit calls the NSObject delegate and action target on the main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OctaraToolbarDelegate"]
    #[ivars = State]
    struct Delegate;

    // SAFETY: NSObject supplies these protocol methods.
    unsafe impl NSObjectProtocol for Delegate {}

    impl Delegate {
        #[unsafe(method(octaraToolbarButton:))]
        fn button(&self, sender: &AnyObject) {
            self.send(sender.downcast_ref::<NSToolbarItem>().and_then(|sender| items::button_action(self, sender)));
        }

        #[unsafe(method(octaraToolbarSearch:))]
        fn search(&self, sender: &AnyObject) {
            self.send(sender.downcast_ref::<NSSearchField>().and_then(|sender| items::search_action(self, sender)));
        }

        #[unsafe(method(octaraToolbarSegment:))]
        fn segment(&self, sender: &AnyObject) {
            self.send(sender.downcast_ref::<NSSegmentedControl>().and_then(|sender| items::segment_action(self, sender)));
        }

        #[unsafe(method(octaraToolbarMenuChoice:))]
        fn menu_choice(&self, sender: &AnyObject) {
            self.send(sender.downcast_ref::<NSMenuItem>().and_then(|sender| items::menu_action(self, sender)));
        }
    }

    // SAFETY: The selectors below match AppKit's delegate signatures. Toolbar owns the delegate.
    unsafe impl NSToolbarDelegate for Delegate {
        #[unsafe(method_id(toolbarDefaultItemIdentifiers:))]
        fn default_identifiers(&self, _: &NSToolbar) -> Retained<NSArray<NSToolbarItemIdentifier>> {
            self.identifiers()
        }

        #[unsafe(method_id(toolbarAllowedItemIdentifiers:))]
        fn allowed_identifiers(&self, _: &NSToolbar) -> Retained<NSArray<NSToolbarItemIdentifier>> {
            self.identifiers()
        }

        #[unsafe(method_id(toolbar:itemForItemIdentifier:willBeInsertedIntoToolbar:))]
        fn make_item(&self, _: &NSToolbar, identifier: &NSToolbarItemIdentifier, _: bool) -> Option<Retained<NSToolbarItem>> {
            self.entry(identifier).and_then(|entry| items::build(self, &entry))
        }
    }
);

impl Delegate {
    fn identifiers(&self) -> Retained<NSArray<NSToolbarItemIdentifier>> {
        let ids: Vec<_> = self.ivars().entries.borrow().iter().map(|entry| entry.identifier.clone()).collect();
        NSArray::from_retained_slice(&ids)
    }

    fn entry(&self, identifier: &NSToolbarItemIdentifier) -> Option<Entry> {
        self.ivars().entries.borrow().iter().find(|entry| *entry.identifier == *identifier).cloned()
    }

    fn send(&self, action: Option<ChromeAction>) {
        if !self.ivars().updating.get()
            && let Some(action) = action
        {
            (self.ivars().send)(action);
        }
    }
}

impl Toolbar {
    pub(super) fn new(window: &NSWindow, send: Rc<dyn Fn(ChromeAction)>) -> Self {
        static NEXT_TOOLBAR: AtomicU64 = AtomicU64::new(1);
        let main = MainThreadMarker::from(window);
        // AppKit synchronizes toolbars with the same identifier, even without autosave.
        let identifier = NSString::from_str(&format!("dev.octara.window-toolbar.{}", NEXT_TOOLBAR.fetch_add(1, Ordering::Relaxed)));
        let toolbar = NSToolbar::initWithIdentifier(main.alloc(), &identifier);
        toolbar.setAllowsUserCustomization(false);
        toolbar.setAutosavesConfiguration(false);
        let state = State { entries: RefCell::default(), updating: Cell::new(false), send };
        // SAFETY: Initialize the main-thread delegate after setting its ivars.
        let delegate: Retained<Delegate> = unsafe { msg_send![super(main.alloc::<Delegate>().set_ivars(state)), init] };
        Self { window: Weak::new(window), toolbar, delegate }
    }

    /// Applies the authored toolbar. Returns true if its attachment, items, or tracking geometry changed.
    pub(super) fn update(&mut self, window: &NSWindow, content: &NSView, spec: Option<&WindowToolbar>) -> bool {
        debug_assert!(self.window.load().is_some_and(|owner| ptr::eq(&*owner, window)));
        let Some(spec) = spec else { return self.detach(window) };
        let state = self.delegate.ivars();
        let previous = state.entries.take();
        let next = entries(content, spec, &previous);
        let changed = previous.iter().map(|entry| &entry.spec).ne(next.iter().map(|entry| &entry.spec));
        let desired: Vec<_> = next.iter().map(|entry| entry.identifier.clone()).collect();
        state.entries.replace(next);
        let _updating = std::mem::DropGuard::new(state.updating.replace(true), |updating| state.updating.set(updating));

        let attached = self.is_attached(window);
        if !attached {
            self.toolbar.setDelegate(Some(ProtocolObject::from_ref(&*self.delegate)));
            window.setToolbar(Some(&self.toolbar));
        }
        let order_changed = reconcile(&self.toolbar, &desired);
        if changed {
            for item in self.toolbar.items().iter() {
                let identifier = item.itemIdentifier();
                let old = previous.iter().find(|entry| entry.identifier == identifier);
                let new = self.delegate.entry(&identifier);
                if let (Some(old), Some(new)) = (old, new)
                    && old.spec != new.spec
                {
                    items::update(&self.delegate, &item, Some(&old.spec), &new.spec);
                }
            }
        }
        // Keep removed bridges attached until AppKit has released their tracking items.
        for entry in previous {
            if let Some(bridge) = entry.bridge
                && !desired.contains(&entry.identifier)
            {
                bridge.removeFromSuperview();
            }
        }
        let tracking_changed = self.refresh_tracking(content);
        !attached || changed || order_changed || tracking_changed
    }

    /// Reasserts authored divider positions after AppKit resizes the content view.
    pub(super) fn refresh_tracking(&self, content: &NSView) -> bool {
        let bridges: Vec<_> = self
            .delegate
            .ivars()
            .entries
            .borrow()
            .iter()
            .filter_map(|entry| match &entry.spec {
                ToolbarItem::TrackingSeparator { position, .. } => entry.bridge.as_ref().map(|bridge| (bridge.clone(), *position)),
                _ => None,
            })
            .collect();
        let mut changed = false;
        for (bridge, x) in bridges {
            changed |= bridge.update(content, x);
        }
        changed
    }

    fn is_attached(&self, window: &NSWindow) -> bool {
        window.toolbar().is_some_and(|toolbar| ptr::eq(&*toolbar, &*self.toolbar))
    }

    fn detach(&self, window: &NSWindow) -> bool {
        let entries = self.delegate.ivars().entries.take();
        let attached = self.is_attached(window);
        if attached {
            window.setToolbar(None);
        }
        self.toolbar.setDelegate(None);
        for index in (0..self.toolbar.items().count()).rev() {
            self.toolbar.removeItemAtIndex(index as isize);
        }
        let changed = attached || !entries.is_empty();
        for entry in entries {
            if let Some(bridge) = entry.bridge {
                bridge.removeFromSuperview();
            }
        }
        changed
    }
}

impl Drop for Toolbar {
    fn drop(&mut self) {
        if let Some(window) = self.window.load() {
            self.detach(&window);
        }
    }
}

fn entries(content: &NSView, spec: &WindowToolbar, previous: &[Entry]) -> Vec<Entry> {
    let mut ids = HashSet::new();
    spec.items
        .iter()
        .filter_map(|item| {
            let (kind, id) = match item {
                ToolbarItem::Button { id, .. } => ("button", id),
                ToolbarItem::Menu { id, .. } => ("menu", id),
                ToolbarItem::Search { id, .. } => ("search", id),
                ToolbarItem::Segmented { id, .. } => ("segments", id),
                ToolbarItem::TrackingSeparator { id, position } if position.is_finite() => ("tracking", id),
                ToolbarItem::TrackingSeparator { .. } => return None,
                ToolbarItem::Space | ToolbarItem::FlexibleSpace => {
                    // SAFETY: AppKit exports process-lifetime identifiers for its reusable spacing items.
                    let identifier = unsafe {
                        if matches!(item, ToolbarItem::Space) { NSToolbarSpaceItemIdentifier } else { NSToolbarFlexibleSpaceItemIdentifier }
                    };
                    return Some(Entry { identifier: objc2::Message::retain(identifier), spec: item.clone(), bridge: None });
                }
            };
            if !ids.insert(id) {
                return None;
            }
            let identifier = NSString::from_str(&format!("dev.octara.{kind}.{id}"));
            let bridge = matches!(item, ToolbarItem::TrackingSeparator { .. }).then(|| {
                previous
                    .iter()
                    .find(|entry| entry.identifier == identifier)
                    .and_then(|entry| entry.bridge.clone())
                    .unwrap_or_else(|| tracking::Bridge::attach(content))
            });
            Some(Entry { identifier, spec: item.clone(), bridge })
        })
        .collect()
}

// Remove obsolete items first so deleting or inserting an adjacent item keeps a live search item in place.
fn reconcile(toolbar: &NSToolbar, desired: &[Retained<NSString>]) -> bool {
    let mut current: Vec<_> = toolbar.items().iter().map(|item| item.itemIdentifier()).collect();
    if current == desired {
        return false;
    }
    let mut remaining = desired.to_vec();
    let removed: Vec<_> = current
        .iter()
        .enumerate()
        .filter_map(|(index, id)| {
            if let Some(wanted) = remaining.iter().position(|wanted| wanted == id) {
                remaining.remove(wanted);
                None
            } else {
                Some(index)
            }
        })
        .collect();
    for index in removed.into_iter().rev() {
        toolbar.removeItemAtIndex(index as isize);
        current.remove(index);
    }
    for (index, id) in desired.iter().enumerate() {
        if current.get(index) == Some(id) {
            continue;
        }
        if let Some(offset) = current[index..].iter().position(|found| found == id) {
            let at = index + offset;
            toolbar.removeItemAtIndex(at as isize);
            current.remove(at);
        }
        toolbar.insertItemWithItemIdentifier_atIndex(id, index as isize);
        current.insert(index, id.clone());
    }
    true
}
