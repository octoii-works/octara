use super::Send;
use crate::os::apple_symbols::icon_image;
use block2::RcBlock;
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_foundation::{NSArray, NSString};
use objc2_ui_kit::{
    NSObjectUIAccessibility, UIAction, UIBarButtonItem, UIImage, UIMenu, UIMenuElement, UIMenuElementAttributes, UIMenuElementState,
    UIMenuOptions,
};
use octara_core::model::surface::menu::{Menu, MenuItem, MenuItemRole};
use octara_core::model::surface::surface::{ChromeAction, NavigationBarItem};
use std::cell::Cell;
use std::collections::HashSet;
use std::ptr::NonNull;
use std::rc::Rc;

type Items = Vec<Retained<UIBarButtonItem>>;

pub(super) fn build(
    main: MainThreadMarker,
    leading: &[NavigationBarItem],
    trailing: &[NavigationBarItem],
    live: &Rc<Cell<bool>>,
    send: &Send,
) -> (Items, Items) {
    let mut ids = HashSet::new();
    let leading = leading.iter().filter(|spec| ids.insert(spec.id.as_str())).map(|spec| button(main, spec, live, send)).collect();
    let trailing = trailing.iter().filter(|spec| ids.insert(spec.id.as_str())).map(|spec| button(main, spec, live, send)).collect();
    (leading, trailing)
}

struct Route {
    live: Rc<Cell<bool>>,
    send: Send,
    id: String,
    enabled: bool,
}

fn button(main: MainThreadMarker, spec: &NavigationBarItem, live: &Rc<Cell<bool>>, send: &Send) -> Retained<UIBarButtonItem> {
    let route = Rc::new(Route { live: live.clone(), send: send.clone(), id: spec.id.clone(), enabled: spec.enabled });
    let label = NSString::from_str(&spec.label);
    let image = spec.icon.as_ref().and_then(|icon| icon_image(icon, 18.0));
    let item = if let Some(menu) = &spec.menu {
        let menu = build_menu(main, menu, &route);
        if let Some(image) = image.as_deref() {
            UIBarButtonItem::initWithImage_menu(main.alloc(), Some(image), Some(&menu))
        } else {
            UIBarButtonItem::initWithTitle_menu(main.alloc(), Some(&label), Some(&menu))
        }
    } else {
        let handler = move || {
            if route.enabled && route.live.get() {
                (route.send)(ChromeAction::NavigationButton { id: route.id.clone() });
            }
        };
        let primary = action(main, &label, image.as_deref(), handler);
        UIBarButtonItem::initWithPrimaryAction(main.alloc(), Some(&primary))
    };
    item.setAccessibilityLabel(Some(&label), main);
    item.setEnabled(spec.enabled);
    item
}

fn action(main: MainThreadMarker, title: &NSString, image: Option<&UIImage>, run: impl Fn() + 'static) -> Retained<UIAction> {
    let handler = RcBlock::new(move |_: NonNull<UIAction>| run());
    // SAFETY: UIKit copies this live handler and invokes it on the main thread.
    unsafe { UIAction::actionWithTitle_image_identifier_handler(title, image, None, RcBlock::as_ptr(&handler), main) }
}

fn build_menu(main: MainThreadMarker, menu: &Menu, route: &Rc<Route>) -> Retained<UIMenu> {
    let mut sections: Vec<Vec<_>> = menu
        .items
        .split(|item| matches!(item, MenuItem::Separator))
        .map(|items| items.iter().filter_map(|item| element(main, item, route)).collect())
        .filter(|items: &Vec<_>| !items.is_empty())
        .collect();
    let children = if sections.len() <= 1 {
        sections.pop().unwrap_or_default()
    } else {
        sections.into_iter().map(|items| Retained::into_super(make_menu(main, "", UIMenuOptions::DisplayInline, &items))).collect()
    };
    make_menu(main, &menu.name, UIMenuOptions::empty(), &children)
}

fn make_menu(main: MainThreadMarker, title: &str, options: UIMenuOptions, children: &[Retained<UIMenuElement>]) -> Retained<UIMenu> {
    UIMenu::menuWithTitle_image_identifier_options_children(
        &NSString::from_str(title),
        None,
        None,
        options,
        &NSArray::from_retained_slice(children),
        main,
    )
}

fn element(main: MainThreadMarker, item: &MenuItem, route: &Rc<Route>) -> Option<Retained<UIMenuElement>> {
    match item {
        MenuItem::Action { id, label, enabled, checked, icon, role, subtitle, .. } => {
            let id = id.clone();
            let enabled = *enabled && route.enabled;
            let route = route.clone();
            let image = icon.as_ref().and_then(|icon| icon_image(icon, 16.0));
            let item = action(main, &NSString::from_str(label), image.as_deref(), move || {
                if enabled && route.live.get() {
                    (route.send)(ChromeAction::NavigationMenu { id: route.id.clone(), item: id.clone() });
                }
            });
            let mut attributes = UIMenuElementAttributes::empty();
            attributes.set(UIMenuElementAttributes::Disabled, !enabled);
            attributes.set(UIMenuElementAttributes::Destructive, matches!(role, MenuItemRole::Destructive));
            item.setAttributes(attributes);
            if let Some(checked) = checked {
                item.setState(if *checked { UIMenuElementState::On } else { UIMenuElementState::Off });
            }
            if let Some(subtitle) = subtitle {
                item.setSubtitle(Some(&NSString::from_str(subtitle)));
            }
            Some(Retained::into_super(item))
        }
        MenuItem::Submenu { menu, enabled: true } => Some(Retained::into_super(build_menu(main, menu, route))),
        MenuItem::Submenu { menu, enabled: false } => {
            let item = action(main, &NSString::from_str(&menu.name), None, || {});
            item.setAttributes(UIMenuElementAttributes::Disabled);
            Some(Retained::into_super(item))
        }
        MenuItem::Separator => None,
    }
}
