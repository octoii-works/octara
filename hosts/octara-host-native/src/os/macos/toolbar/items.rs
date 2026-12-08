use super::{Delegate, Entry};
use crate::os::apple_symbols::icon_image;
use crate::os::macos::modals::{key_equivalent, style_item};
use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSColor, NSControlStateValueOff, NSControlStateValueOn, NSEventModifierFlags, NSMenu, NSMenuItem, NSMenuToolbarItem, NSSearchField,
    NSSearchToolbarItem, NSSegmentSwitchTracking, NSSegmentedControl, NSToolbarItem, NSTrackingSeparatorToolbarItem,
    NSUserInterfaceItemIdentification,
};
use objc2_foundation::{NSRange, NSRect, NSString};
use octara_core::model::scene::paint::Icon;
use octara_core::model::surface::menu::{Menu, MenuItem};
use octara_core::model::surface::surface::{ChromeAction, ToolbarItem, ToolbarSegment};

define_class!(
    // SAFETY: The retained represented object contains owned Rust values and is used on AppKit's main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OctaraToolbarMenuChoice"]
    #[ivars = ChromeAction]
    struct MenuChoice;
);

pub(super) fn build(delegate: &Delegate, entry: &Entry) -> Option<Retained<NSToolbarItem>> {
    let main = MainThreadMarker::from(delegate);
    let identifier = &entry.identifier;
    let item = match &entry.spec {
        ToolbarItem::Button { .. } => {
            let item = NSToolbarItem::initWithItemIdentifier(main.alloc(), identifier);
            item.setAutovalidates(false);
            // SAFETY: Toolbar retains the delegate, whose action accepts this NSToolbarItem sender.
            unsafe {
                item.setTarget(Some(delegate));
                item.setAction(Some(sel!(octaraToolbarButton:)));
            }
            item
        }
        ToolbarItem::Menu { .. } => Retained::into_super(NSMenuToolbarItem::initWithItemIdentifier(main.alloc(), identifier)),
        ToolbarItem::Search { .. } => {
            let item = NSSearchToolbarItem::initWithItemIdentifier(main.alloc(), identifier);
            let field = item.searchField();
            field.setIdentifier(Some(identifier));
            field.setSendsSearchStringImmediately(true);
            // SAFETY: The retained delegate implements this selector with an NSSearchField sender.
            unsafe {
                field.setTarget(Some(delegate));
                field.setAction(Some(sel!(octaraToolbarSearch:)));
            }
            Retained::into_super(item)
        }
        ToolbarItem::Segmented { .. } => {
            let item = NSToolbarItem::initWithItemIdentifier(main.alloc(), identifier);
            item.setAutovalidates(false);
            let control = NSSegmentedControl::initWithFrame(main.alloc(), NSRect::ZERO);
            control.setTrackingMode(NSSegmentSwitchTracking::SelectOne);
            control.setIdentifier(Some(identifier));
            // SAFETY: The retained delegate implements this selector with an NSSegmentedControl sender.
            unsafe {
                control.setTarget(Some(delegate));
                control.setAction(Some(sel!(octaraToolbarSegment:)));
            }
            item.setView(Some(&control));
            item
        }
        ToolbarItem::TrackingSeparator { .. } => {
            Retained::into_super(NSTrackingSeparatorToolbarItem::trackingSeparatorToolbarItemWithIdentifier_splitView_dividerIndex(
                identifier,
                entry.bridge.as_deref()?,
                0,
            ))
        }
        ToolbarItem::Space | ToolbarItem::FlexibleSpace => return None,
    };
    update(delegate, &item, None, &entry.spec);
    Some(item)
}

pub(super) fn update(delegate: &Delegate, item: &NSToolbarItem, old: Option<&ToolbarItem>, spec: &ToolbarItem) {
    let shares_background = |spec: &ToolbarItem| match spec {
        ToolbarItem::Button { shares_background, .. } | ToolbarItem::Menu { shares_background, .. } => *shares_background,
        _ => true,
    };
    let shares = shares_background(spec);
    if old.is_none_or(shares_background) != shares {
        set_shared_background(item, shares);
    }
    match spec {
        ToolbarItem::Button { id, label, icon, enabled, .. } => {
            set_label_and_icon(item, label, icon.as_ref());
            item.setEnabled(*enabled);
            let overflow = choice(delegate, label, "", ChromeAction::ToolbarButton { id: id.clone() });
            overflow.setEnabled(*enabled);
            item.setMenuFormRepresentation(Some(&overflow));
        }
        ToolbarItem::Menu { id, label, icon, menu, .. } => {
            let Some(native) = objc2::Message::retain(item).downcast::<NSMenuToolbarItem>().ok() else { return };
            set_label_and_icon(item, label, icon.as_ref());
            if !matches!(old, Some(ToolbarItem::Menu { menu: previous, .. }) if previous == menu) {
                native.setMenu(&make_menu(delegate, id, menu));
            }
        }
        ToolbarItem::Search { placeholder, text, .. } => {
            let Some(native) = objc2::Message::retain(item).downcast::<NSSearchToolbarItem>().ok() else { return };
            let field = native.searchField();
            if !matches!(old, Some(ToolbarItem::Search { placeholder: previous, .. }) if previous == placeholder) {
                field.setPlaceholderString(Some(&NSString::from_str(placeholder)));
            }
            if !matches!(old, Some(ToolbarItem::Search { text: previous, .. }) if previous == text) {
                set_search_text(&field, text);
            }
        }
        ToolbarItem::Segmented { id, segments, selected } => {
            let Some(control) = item.view().and_then(|view| view.downcast::<NSSegmentedControl>().ok()) else { return };
            if !matches!(old, Some(ToolbarItem::Segmented { segments: previous, .. }) if previous == segments) {
                control.setSegmentCount(segments.len() as isize);
                for (index, segment) in segments.iter().enumerate() {
                    let index = index as isize;
                    control.setLabel_forSegment(&NSString::from_str(&segment.label), index);
                    let image = segment.icon.as_ref().and_then(|icon| icon_image(icon, 16.0));
                    control.setImage_forSegment(image.as_deref(), index);
                    control.setEnabled_forSegment(segment.enabled, index);
                }
                control.sizeToFit();
            }
            let selected = selected.filter(|&index| index < segments.len());
            control.setSelectedSegment(selected.map_or(-1, |index| index as isize));
            item.setMenuFormRepresentation(Some(&segment_overflow(delegate, id, segments, selected)));
        }
        ToolbarItem::TrackingSeparator { .. } | ToolbarItem::Space | ToolbarItem::FlexibleSpace => {}
    }
}

fn set_shared_background(item: &NSToolbarItem, shares: bool) {
    if !item.respondsToSelector(sel!(setStyle:)) || !item.respondsToSelector(sel!(setBackgroundTintColor:)) {
        return;
    }
    // AppKit's prominent style places the item in its own group. An explicit
    // clear tint prevents it from acquiring the system accent color.
    let tint = (!shares).then(NSColor::clearColor);
    let style = if shares { 0_isize } else { 1_isize };
    // SAFETY: macOS 26 exposes these setters with NSColor* and NSInteger arguments.
    unsafe {
        let _: () = msg_send![item, setBackgroundTintColor: tint.as_deref()];
        let _: () = msg_send![item, setStyle: style];
    }
}

fn set_label_and_icon(item: &NSToolbarItem, label: &str, icon: Option<&Icon>) {
    let label = NSString::from_str(label);
    item.setLabel(&label);
    item.setPaletteLabel(&label);
    item.setTitle(&label);
    let image = icon.and_then(|icon| icon_image(icon, 16.0));
    item.setImage(image.as_deref());
}

fn set_search_text(field: &NSSearchField, text: &str) {
    let text = NSString::from_str(text);
    if let Some(editor) = field.currentEditor() {
        if *editor.string() != *text {
            let selection = editor.selectedRange();
            let location = selection.location.min(text.length());
            let length = selection.length.min(text.length() - location);
            editor.setString(&text);
            editor.setSelectedRange(NSRange::new(location, length));
        }
    } else if *field.stringValue() != *text {
        field.setStringValue(&text);
    }
}

fn make_menu(delegate: &Delegate, toolbar_id: &str, spec: &Menu) -> Retained<NSMenu> {
    let main = MainThreadMarker::from(delegate);
    let menu = NSMenu::initWithTitle(main.alloc(), &NSString::from_str(&spec.name));
    menu.setAutoenablesItems(false);
    for item in &spec.items {
        match item {
            MenuItem::Action { id, label, icon, role, subtitle, enabled, checked, shortcut } => {
                let (key, modifiers) = shortcut.as_deref().map_or((String::new(), NSEventModifierFlags::empty()), key_equivalent);
                let action = ChromeAction::ToolbarMenu { id: toolbar_id.to_owned(), item: id.clone() };
                let native = choice(delegate, label, &key, action);
                native.setKeyEquivalentModifierMask(modifiers);
                native.setEnabled(*enabled);
                native.setState(if *checked == Some(true) { NSControlStateValueOn } else { NSControlStateValueOff });
                style_item(&native, label, icon.as_ref(), *role, subtitle.as_deref());
                menu.addItem(&native);
            }
            MenuItem::Submenu { menu: submenu, enabled } => {
                let parent = menu_item(main, &submenu.name, None, "");
                parent.setEnabled(*enabled);
                parent.setSubmenu(Some(&make_menu(delegate, toolbar_id, submenu)));
                menu.addItem(&parent);
            }
            MenuItem::Separator => menu.addItem(&NSMenuItem::separatorItem(main)),
        }
    }
    menu
}

fn segment_overflow(delegate: &Delegate, id: &str, segments: &[ToolbarSegment], selected: Option<usize>) -> Retained<NSMenuItem> {
    let main = MainThreadMarker::from(delegate);
    let title = selected.and_then(|index| segments.get(index)).or_else(|| segments.first()).map_or("", |segment| &segment.label);
    let menu = NSMenu::initWithTitle(main.alloc(), &NSString::from_str(title));
    menu.setAutoenablesItems(false);
    for (index, segment) in segments.iter().enumerate() {
        let action = ChromeAction::ToolbarSegment { id: id.to_owned(), selected: index };
        let item = choice(delegate, &segment.label, "", action);
        let image = segment.icon.as_ref().and_then(|icon| icon_image(icon, 16.0));
        item.setImage(image.as_deref());
        item.setEnabled(segment.enabled);
        item.setState(if selected == Some(index) { NSControlStateValueOn } else { NSControlStateValueOff });
        menu.addItem(&item);
    }
    let overflow = menu_item(main, title, None, "");
    overflow.setSubmenu(Some(&menu));
    overflow
}

fn menu_item(main: MainThreadMarker, title: &str, action: Option<Sel>, key: &str) -> Retained<NSMenuItem> {
    // SAFETY: The supplied action, when present, accepts the NSMenuItem as its sender.
    unsafe { NSMenuItem::initWithTitle_action_keyEquivalent(main.alloc(), &NSString::from_str(title), action, &NSString::from_str(key)) }
}

fn choice(delegate: &Delegate, label: &str, key: &str, action: ChromeAction) -> Retained<NSMenuItem> {
    let main = MainThreadMarker::from(delegate);
    let item = menu_item(main, label, Some(sel!(octaraToolbarMenuChoice:)), key);
    // SAFETY: The delegate is the main-thread target, and NSMenuItem retains the initialized represented object.
    unsafe {
        let value: Retained<MenuChoice> = msg_send![super(main.alloc::<MenuChoice>().set_ivars(action)), init];
        item.setRepresentedObject(Some(&value));
        item.setTarget(Some(delegate));
    }
    item
}

pub(super) fn button_action(delegate: &Delegate, sender: &NSToolbarItem) -> Option<ChromeAction> {
    let ToolbarItem::Button { id, enabled: true, .. } = delegate.entry(&sender.itemIdentifier())?.spec else { return None };
    Some(ChromeAction::ToolbarButton { id })
}

pub(super) fn search_action(delegate: &Delegate, sender: &NSSearchField) -> Option<ChromeAction> {
    let identifier = sender.identifier()?;
    let ToolbarItem::Search { id, text, .. } = delegate.entry(&identifier)?.spec else { return None };
    let current = sender.currentEditor().map_or_else(|| sender.stringValue(), |editor| editor.string()).to_string();
    (current != text).then_some(ChromeAction::ToolbarSearch { id, text: current })
}

pub(super) fn segment_action(delegate: &Delegate, sender: &NSSegmentedControl) -> Option<ChromeAction> {
    let identifier = sender.identifier()?;
    let ToolbarItem::Segmented { id, segments, .. } = delegate.entry(&identifier)?.spec else { return None };
    let selected = usize::try_from(sender.selectedSegment()).ok()?;
    segments.get(selected)?.enabled.then_some(ChromeAction::ToolbarSegment { id, selected })
}

pub(super) fn menu_action(delegate: &Delegate, sender: &NSMenuItem) -> Option<ChromeAction> {
    let choice = sender.representedObject()?.downcast::<MenuChoice>().ok()?;
    let action = choice.ivars();
    let current = delegate.ivars().entries.borrow();
    current
        .iter()
        .any(|entry| match (&entry.spec, action) {
            (ToolbarItem::Button { id, enabled, .. }, ChromeAction::ToolbarButton { id: toolbar }) => *enabled && id == toolbar,
            (ToolbarItem::Menu { id, menu, .. }, ChromeAction::ToolbarMenu { id: toolbar, item }) if id == toolbar => accepts(menu, item),
            (ToolbarItem::Segmented { id, segments, .. }, ChromeAction::ToolbarSegment { id: toolbar, selected }) if id == toolbar => {
                segments.get(*selected).is_some_and(|segment| segment.enabled)
            }
            _ => false,
        })
        .then(|| action.clone())
}

fn accepts(menu: &Menu, requested: &str) -> bool {
    menu.items.iter().any(|item| match item {
        MenuItem::Action { id, enabled, .. } => *enabled && id == requested,
        MenuItem::Submenu { menu, enabled } => *enabled && accepts(menu, requested),
        MenuItem::Separator => false,
    })
}
