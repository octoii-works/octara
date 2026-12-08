//! Native swipe and context actions retain their originating list revision.

use super::{
    NativeListEvent, State,
    outline::{Delegate, Item},
};
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::NSObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{NSControlStateValueOff, NSControlStateValueOn, NSMenu, NSMenuItem, NSTableViewRowAction, NSTableViewRowActionStyle};
use objc2_foundation::{NSArray, NSString};
use octara_core::model::surface::menu::{Menu, MenuItem};
use std::{
    ptr::NonNull,
    rc::{Rc, Weak},
};

#[derive(Clone)]
struct Target {
    state: Weak<State>,
    id: String,
    generation: u64,
    revision: u64,
}

impl Target {
    fn new(delegate: &Delegate, item: &Item) -> Option<Self> {
        let data = item.ivars();
        let row = data.row.as_ref()?;
        if !delegate.accepts(data) {
            return None;
        }
        Some(Self { state: Rc::downgrade(delegate.ivars()), id: row.id.clone(), generation: data.generation, revision: data.revision })
    }

    fn action(&self, action: String) {
        if let Some(state) = self.state.upgrade()
            && state.generation.get() == self.generation
            && state.revision.get() == self.revision
        {
            state.emit(NativeListEvent::Action { id: self.id.clone(), action, revision: self.revision });
        }
    }
}

pub(super) fn swipe(delegate: &Delegate, item: &Item) -> Retained<NSArray<NSTableViewRowAction>> {
    let Some(target) = Target::new(delegate, item) else { return NSArray::new() };
    let row = item.ivars().row.as_ref().expect("row action target belongs to a row");
    let actions: Vec<_> = row
        .swipe_actions
        .iter()
        .map(|action| {
            let target = target.clone();
            let id = action.id.clone();
            let handler = RcBlock::new(move |_: NonNull<NSTableViewRowAction>, _row: isize| target.action(id.clone()));
            let style = if action.destructive { NSTableViewRowActionStyle::Destructive } else { NSTableViewRowActionStyle::Regular };
            NSTableViewRowAction::rowActionWithStyle_title_handler(style, &NSString::from_str(&action.label), &handler)
        })
        .collect();
    NSArray::from_retained_slice(&actions)
}

struct Action {
    target: Target,
    id: String,
}

define_class!(
    // SAFETY: The menu owns this represented object and only reads it on AppKit's main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OctaraStructuredOutlineMenuAction"]
    #[ivars = Action]
    struct MenuAction;
);

pub(super) fn context_menu(delegate: &Delegate, item: &Item) -> Option<Retained<NSMenu>> {
    let target = Target::new(delegate, item)?;
    let menu = item.ivars().row.as_ref()?.context_menu.as_ref()?;
    (!menu.items.is_empty()).then(|| build(menu, &target, delegate))
}

fn build(spec: &Menu, target: &Target, delegate: &Delegate) -> Retained<NSMenu> {
    let main = MainThreadMarker::from(delegate);
    let menu = NSMenu::initWithTitle(main.alloc(), &NSString::from_str(&spec.name));
    menu.setAutoenablesItems(false);
    for item in &spec.items {
        let native = match item {
            MenuItem::Separator => NSMenuItem::separatorItem(main),
            MenuItem::Submenu { menu, enabled } => {
                // SAFETY: Submenu parents have no action target.
                let native = unsafe {
                    NSMenuItem::initWithTitle_action_keyEquivalent(main.alloc(), &NSString::from_str(&menu.name), None, &NSString::new())
                };
                native.setSubmenu(Some(&build(menu, target, delegate)));
                native.setEnabled(*enabled);
                native
            }
            MenuItem::Action { id, label, enabled, checked, icon, .. } => {
                // SAFETY: The menu retains its represented object. The retained list delegate
                // implements the action and returns ownership to AppKit on menu completion.
                let native = unsafe {
                    let action: Retained<MenuAction> =
                        msg_send![super(main.alloc::<MenuAction>().set_ivars(Action { target: target.clone(), id: id.clone() })), init];
                    let native = NSMenuItem::initWithTitle_action_keyEquivalent(
                        main.alloc(),
                        &NSString::from_str(label),
                        Some(sel!(octaraStructuredListAction:)),
                        &NSString::new(),
                    );
                    native.setTarget(Some(delegate));
                    native.setRepresentedObject(Some(&*action));
                    native
                };
                native.setEnabled(*enabled);
                native.setState(if *checked == Some(true) { NSControlStateValueOn } else { NSControlStateValueOff });
                let image = icon.as_ref().and_then(|icon| crate::os::apple_symbols::icon_image(icon, 16.0));
                native.setImage(image.as_deref());
                native
            }
        };
        menu.addItem(&native);
    }
    menu
}

pub(super) fn run_menu_action(item: &NSMenuItem) {
    if item.isEnabled()
        && let Some(action) = item.representedObject().and_then(|value| value.downcast::<MenuAction>().ok())
    {
        let action = action.ivars();
        action.target.action(action.id.clone());
    }
}
