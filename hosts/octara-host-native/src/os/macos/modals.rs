//! AppKit popup menus, alerts, and pickers.

mod pickers;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject};
use objc2::{AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{NSAlert, NSAlertStyle, NSColor, NSEventModifierFlags, NSForegroundColorAttributeName, NSMenu, NSMenuItem, NSView};
use objc2_core_foundation::{CFRunLoop, kCFRunLoopDefaultMode};
use objc2_foundation::{NSMutableAttributedString, NSPoint, NSRange, NSString};
use octara::module::CallTicket;
use octara_core::model::interaction::input::{Chord, Key, Modifiers};
use octara_core::model::scene::geometry::Point;
use octara_core::model::scene::paint::Icon;
use octara_core::model::surface::menu::{Menu, MenuItem, MenuItemRole};
use octara_core::model::surface::modal::{AlertButton, AlertLevel, AlertPresentation};
use octara_core::model::surface::modal::{ModalRequest, ModalResult};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// Which item a menu's pick was (its tag), set by the target.
pub(super) struct Picked(Cell<Option<isize>>);

define_class!(
    // SAFETY: The menu target is initialized through NSObject and tracked on AppKit's main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OctaraNativePopupTarget"]
    #[ivars = Picked]
    struct Target;

    impl Target {
        #[unsafe(method(pick:))]
        fn pick(&self, item: &NSMenuItem) {
            self.ivars().0.set(Some(item.tag()));
        }
    }
);

/// AppKit may enter a nested run loop while a menu or sheet is open.
#[derive(Default)]
pub(super) struct Shown {
    pending: RefCell<HashSet<CallTicket>>,
    menu: RefCell<Option<(CallTicket, Retained<NSMenu>)>>,
    alerts: RefCell<HashMap<CallTicket, Retained<NSAlert>>>,
    pickers: RefCell<HashMap<CallTicket, pickers::Picker>>,
}

type Send = Rc<dyn Fn(CallTicket, ModalResult)>;

impl Shown {
    pub(super) fn show(self: &Rc<Self>, view: &NSView, id: CallTicket, modal: ModalRequest, send: Send) {
        self.pending.borrow_mut().insert(id);
        let view = objc2::Message::retain(view);
        let shown = self.clone();
        later(move || {
            if !shown.pending.borrow().contains(&id) {
                return;
            }
            if view.window().is_none() {
                shown.complete(id, ModalResult::dismissed(&modal), &send);
                return;
            }
            match &modal {
                ModalRequest::PopupMenu { menu, at } => pop_up(&view, &shown, id, menu, *at, ModalResult::PopupMenu, &send),
                ModalRequest::Alert { presentation: AlertPresentation::ActionSheet { anchor }, message, detail, buttons, .. } => {
                    let mut menu = Menu { name: message.clone(), items: Vec::new() };
                    menu.items.push(sheet_item("title".into(), message.clone(), None, MenuItemRole::Default));
                    if let Some(detail) = detail {
                        menu.items.push(sheet_item("detail".into(), detail.clone(), None, MenuItemRole::Default));
                    }
                    menu.items.push(MenuItem::Separator);
                    menu.items.extend(
                        buttons
                            .iter()
                            .enumerate()
                            .map(|(index, button)| sheet_item(index.to_string(), button.label.clone(), Some(index), button.role)),
                    );
                    pop_up(
                        &view,
                        &shown,
                        id,
                        &menu,
                        Point::new(anchor.x, anchor.bottom()),
                        |pick| ModalResult::Alert(pick.and_then(|index| index.parse().ok())),
                        &send,
                    );
                }
                ModalRequest::Alert { presentation: AlertPresentation::Dialog, level, message, detail, buttons } => {
                    alert(&view, &shown, id, *level, message, detail.as_deref(), buttons, &send);
                }
                ModalRequest::DatePicker { .. } | ModalRequest::ColorPicker { .. } => shown.show_picker(&view, id, &modal, &send),
            }
        });
    }

    fn show_picker(self: &Rc<Self>, view: &NSView, id: CallTicket, modal: &ModalRequest, send: &Send) {
        let state = Rc::downgrade(self);
        let callback = send.clone();
        let complete = move |result| {
            if let Some(state) = state.upgrade() {
                let mounted = state.pickers.borrow_mut().remove(&id);
                state.complete(id, result, &callback);
                drop(mounted);
            }
        };
        let picker = match modal {
            ModalRequest::DatePicker { spec, at } => pickers::date(view, *spec, *at, complete),
            ModalRequest::ColorPicker { spec, .. } => pickers::color(view, *spec, complete),
            _ => unreachable!("picker request"),
        };
        if let Some(picker) = picker {
            if self.pending.borrow().contains(&id) {
                self.pickers.borrow_mut().insert(id, picker);
            }
        } else {
            self.complete(id, ModalResult::dismissed(modal), send);
        }
    }

    fn complete(&self, id: CallTicket, result: ModalResult, send: &Send) {
        if self.pending.borrow_mut().remove(&id) {
            send(id, result);
        }
    }

    pub(super) fn withdraw(&self, id: CallTicket) {
        self.pending.borrow_mut().remove(&id);
        let menu = self.menu.borrow().as_ref().filter(|(shown, _)| *shown == id).map(|(_, menu)| menu.clone());
        if let Some(menu) = menu {
            menu.cancelTracking();
        }
        let picker = self.pickers.borrow_mut().remove(&id);
        if let Some(picker) = picker {
            picker.dismiss();
        }
        let alert = self.alerts.borrow_mut().remove(&id);
        if let Some(alert) = alert {
            let sheet = alert.window();
            if let Some(parent) = sheet.sheetParent() {
                parent.endSheet(&sheet);
            }
        }
    }

    pub(super) fn close(&self) {
        let pending = self.pending.borrow().iter().copied().collect::<Vec<_>>();
        for id in pending {
            self.withdraw(id);
        }
    }
}

/// Runs `f` on the main run loop after the current callback.
pub(super) fn later(f: impl Fn() + 'static) {
    let Some(rl) = CFRunLoop::main() else { return };
    let block = block2::RcBlock::new(f);
    // SAFETY: the main run loop, its default mode and a block it copies.
    unsafe {
        rl.perform_block(kCFRunLoopDefaultMode.map(|m| &**m), Some(&block));
    }
    rl.wake_up();
}

/// The menu's `NSMenu`, its items targeting `target` and tagged by their index in `ids`.
fn build(mtm: MainThreadMarker, menu: &Menu, target: &Target, ids: &mut Vec<String>) -> Retained<NSMenu> {
    let out = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(&menu.name));
    out.setAutoenablesItems(false);
    for item in &menu.items {
        match item {
            MenuItem::Separator => out.addItem(&NSMenuItem::separatorItem(mtm)),
            MenuItem::Action { id, label, enabled, checked, shortcut, icon, role, subtitle } => {
                let (key, mask) = shortcut.as_deref().map_or((String::new(), NSEventModifierFlags::empty()), key_equivalent);
                // SAFETY: an item calling `pick:` on its target.
                let it = unsafe {
                    NSMenuItem::initWithTitle_action_keyEquivalent(
                        NSMenuItem::alloc(mtm),
                        &NSString::from_str(label),
                        Some(sel!(pick:)),
                        &NSString::from_str(&key),
                    )
                };
                style_item(&it, label, icon.as_ref(), *role, subtitle.as_deref());
                it.setKeyEquivalentModifierMask(mask);
                // SAFETY: the target outlives the menu's tracking (both live in the block).
                unsafe { it.setTarget(Some(target as &AnyObject)) };
                it.setTag(ids.len() as isize);
                ids.push(id.clone());
                it.setEnabled(*enabled);
                if let Some(c) = checked {
                    it.setState(if *c { 1 } else { 0 });
                }
                out.addItem(&it);
            }
            MenuItem::Submenu { menu, enabled } => {
                // SAFETY: an item opening its submenu.
                let it = unsafe {
                    NSMenuItem::initWithTitle_action_keyEquivalent(
                        NSMenuItem::alloc(mtm),
                        &NSString::from_str(&menu.name),
                        None,
                        &NSString::from_str(""),
                    )
                };
                it.setSubmenu(Some(&build(mtm, menu, target, ids)));
                it.setEnabled(*enabled);
                out.addItem(&it);
            }
        }
    }
    out
}

/// A chord (`"mod+shift+c"`) as AppKit's key equivalent: its character and modifiers (keys
/// without a character show none).
pub(super) fn key_equivalent(chord: &str) -> (String, NSEventModifierFlags) {
    let Ok(Chord { key, modifiers, platform_mod }) = chord.parse::<Chord>() else { return (String::new(), NSEventModifierFlags::empty()) };
    let mut mask = NSEventModifierFlags::empty();
    for (on, flag) in [
        (platform_mod || modifiers.contains(Modifiers::META), NSEventModifierFlags::Command),
        (modifiers.contains(Modifiers::SHIFT), NSEventModifierFlags::Shift),
        (modifiers.contains(Modifiers::CTRL), NSEventModifierFlags::Control),
        (modifiers.contains(Modifiers::ALT), NSEventModifierFlags::Option),
    ] {
        if on {
            mask |= flag;
        }
    }
    let key = match key {
        Key::Char(key) => key,
        Key::Enter => '\r',
        Key::Tab => '\t',
        Key::Escape => '\u{1b}',
        Key::Backspace => '\u{8}',
        Key::Delete => '\u{f728}',
        Key::Space => ' ',
        Key::Up => '\u{f700}',
        Key::Down => '\u{f701}',
        Key::Left => '\u{f702}',
        Key::Right => '\u{f703}',
        Key::Home => '\u{f729}',
        Key::End => '\u{f72b}',
        Key::PageUp => '\u{f72c}',
        Key::PageDown => '\u{f72d}',
        Key::F(number) => char::from_u32(0xf703 + u32::from(number)).unwrap_or_default(),
        Key::Menu => return (String::new(), NSEventModifierFlags::empty()),
    };
    (key.to_string(), mask)
}

fn sheet_item(id: String, label: String, index: Option<usize>, role: MenuItemRole) -> MenuItem {
    MenuItem::Action { id, label, enabled: index.is_some(), checked: None, shortcut: None, icon: None, role, subtitle: None }
}

fn pop_up(
    view: &NSView,
    shown: &Rc<Shown>,
    id: CallTicket,
    menu: &Menu,
    Point { x, y }: Point,
    result: impl FnOnce(Option<String>) -> ModalResult,
    send: &Send,
) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    // SAFETY: Target's allocated instance has initialized ivars and is initialized by NSObject.
    let target: Retained<Target> = unsafe { msg_send![super(Target::alloc(mtm).set_ivars(Picked(Cell::new(None)))), init] };
    let mut ids = Vec::new();
    let ns = build(mtm, menu, &target, &mut ids);
    let y = if view.isFlipped() { y } else { view.bounds().size.height as f32 - y };
    if shown.menu.borrow().is_some() {
        shown.complete(id, result(None), send);
        return;
    }
    *shown.menu.borrow_mut() = Some((id, ns.clone()));
    // Tracks the menu until a pick or a dismissal (or `cancelTracking`).
    ns.popUpMenuPositioningItem_atLocation_inView(None, NSPoint::new(x as f64, y as f64), Some(view));
    shown.menu.borrow_mut().take();
    let picked = target.ivars().0.get().and_then(|t| ids.get(t as usize).cloned());
    shown.complete(id, result(picked), send);
}

#[allow(clippy::too_many_arguments)]
fn alert(
    view: &NSView,
    shown: &Rc<Shown>,
    id: CallTicket,
    level: AlertLevel,
    message: &str,
    detail: Option<&str>,
    buttons: &[AlertButton],
    send: &Send,
) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let Some(window) = view.window() else {
        shown.complete(id, ModalResult::Alert(None), send);
        return;
    };
    if buttons.is_empty() || window.attachedSheet().is_some() {
        shown.complete(id, ModalResult::Alert(None), send);
        return;
    }
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(message));
    if let Some(d) = detail {
        alert.setInformativeText(&NSString::from_str(d));
    }
    alert.setAlertStyle(match level {
        AlertLevel::Info => NSAlertStyle::Informational,
        AlertLevel::Warning => NSAlertStyle::Warning,
        AlertLevel::Critical => NSAlertStyle::Critical,
    });
    // AppKit's first button is the default (rightmost): the last result is added first.
    for action in buttons.iter().rev() {
        let button = alert.addButtonWithTitle(&NSString::from_str(&action.label));
        if action.role == MenuItemRole::Cancel {
            button.setKeyEquivalent(&NSString::from_str("\u{1b}"));
        }
        button.setHasDestructiveAction(action.role == MenuItemRole::Destructive);
    }
    let n = buttons.len();
    let (shown_by, send) = (shown.clone(), send.clone());
    let done = block2::RcBlock::new(move |response: isize| {
        shown_by.alerts.borrow_mut().remove(&id);
        // The first button returns 1000, the next 1001, …
        let k = response - 1000;
        let picked = (0..n as isize).contains(&k).then(|| n - 1 - k as usize);
        shown_by.complete(id, ModalResult::Alert(picked), &send);
    });
    shown.alerts.borrow_mut().insert(id, alert.clone());
    alert.beginSheetModalForWindow_completionHandler(&window, Some(&done));
}

pub(super) fn style_item(item: &NSMenuItem, label: &str, icon: Option<&Icon>, role: MenuItemRole, subtitle: Option<&str>) {
    let image = icon.and_then(|icon| crate::os::apple_symbols::icon_image(icon, 15.0));
    item.setImage(image.as_deref());
    let subtitle = subtitle.map(NSString::from_str);
    item.setSubtitle(subtitle.as_deref());
    if role == MenuItemRole::Destructive {
        let label = NSString::from_str(label);
        let title = NSMutableAttributedString::initWithString(NSMutableAttributedString::alloc(), &label);
        let red = NSColor::systemRedColor();
        // SAFETY: This system attribute accepts an NSColor and the range covers the attributed string.
        unsafe { title.addAttribute_value_range(NSForegroundColorAttributeName, &red, NSRange::new(0, label.length())) };
        item.setAttributedTitle(Some(&title));
    }
}
