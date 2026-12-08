//! Row actions pin identity and the list revision that produced their presentation.

use super::{NativeListEvent, Row, State};
use block2::{DynBlock, RcBlock};
use objc2::{MainThreadMarker, rc::Retained, runtime::Bool};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSArray, NSString};
use objc2_ui_kit::{
    NSObjectUIAccessibility, UIAction, UIButton, UIButtonType, UIContextMenuConfiguration, UIContextualAction, UIContextualActionStyle,
    UIControlEvents, UIControlState, UIImage, UIMenu, UIMenuElement, UIMenuElementAttributes, UIMenuElementState, UIMenuOptions,
    UISwipeActionsConfiguration, UIUserInterfaceLayoutDirection, UIView,
};
use octara_core::model::surface::menu::{Menu, MenuItem, MenuItemRole};
use std::{
    ptr::{self, NonNull},
    rc::{Rc, Weak},
};

#[derive(Clone)]
pub(super) struct Target {
    state: Weak<State>,
    id: String,
    generation: u64,
    revision: u64,
}

impl Target {
    pub(super) fn new(state: &Rc<State>, row: &Row) -> Self {
        Self { state: Rc::downgrade(state), id: row.content.id.clone(), generation: state.generation.get(), revision: state.revision.get() }
    }

    fn send(&self, event: impl FnOnce(String, u64) -> NativeListEvent) -> bool {
        self.state.upgrade().is_some_and(|state| {
            state.generation.get() == self.generation
                && state.revision.get() == self.revision
                && state.emit(event(self.id.clone(), self.revision))
        })
    }

    pub(super) fn select(&self) {
        self.send(|id, revision| NativeListEvent::Select { id, revision });
    }

    fn action(&self, action: String) -> bool {
        self.send(|id, revision| NativeListEvent::Action { id, action, revision })
    }
}

pub(super) fn accessory(state: &Rc<State>, row: &Row, branch: Option<bool>, main: MainThreadMarker) -> Retained<UIButton> {
    let button = UIButton::buttonWithType(UIButtonType::System, main);
    let rtl = button.effectiveUserInterfaceLayoutDirection() == UIUserInterfaceLayoutDirection::RightToLeft;
    let (symbol, verb) = match branch {
        Some(true) => ("chevron.down", "Collapse"),
        Some(false) if rtl => ("chevron.left", "Expand"),
        Some(false) => ("chevron.right", "Expand"),
        None => ("info.circle", "Details"),
    };
    button.setFrame(CGRect::new(CGPoint::ZERO, CGSize::new(44.0, 44.0)));
    button.setImage_forState(UIImage::systemImageNamed(&NSString::from_str(symbol)).as_deref(), UIControlState::Normal);
    button.setAccessibilityLabel(Some(&NSString::from_str(&format!("{verb} {}", row.content.title))), main);
    button.setEnabled(state.can_use(row));
    let target = Target::new(state, row);
    let handler = RcBlock::new(move |_: NonNull<UIAction>| {
        if let Some(expanded) = branch {
            target.send(|id, revision| NativeListEvent::Expand { id, expanded: !expanded, revision });
        } else {
            target.action("detail".into());
        }
    });
    // SAFETY: UIKit copies the action block and invokes it on the main thread.
    let action = unsafe { UIAction::actionWithHandler(RcBlock::as_ptr(&handler), main) };
    button.addAction_forControlEvents(&action, UIControlEvents::PrimaryActionTriggered);
    button
}

pub(super) fn swipe(state: &Rc<State>, row: &Row, main: MainThreadMarker) -> Option<Retained<UISwipeActionsConfiguration>> {
    if row.content.swipe_actions.is_empty() {
        return None;
    }
    let target = Target::new(state, row);
    let actions: Vec<_> = row
        .content
        .swipe_actions
        .iter()
        .map(|action| {
            let target = target.clone();
            let id = action.id.clone();
            let handler =
                RcBlock::new(move |_: NonNull<UIContextualAction>, _: NonNull<UIView>, completion: NonNull<DynBlock<dyn Fn(Bool)>>| {
                    // SAFETY: UIKit lends this completion block for the duration of the handler.
                    unsafe { completion.as_ref() }.call((target.action(id.clone()).into(),));
                });
            let style = if action.destructive { UIContextualActionStyle::Destructive } else { UIContextualActionStyle::Normal };
            // SAFETY: UIKit makes its own copy of the contextual-action block.
            unsafe {
                UIContextualAction::contextualActionWithStyle_title_handler(
                    style,
                    Some(&NSString::from_str(&action.label)),
                    RcBlock::as_ptr(&handler),
                    main,
                )
            }
        })
        .collect();
    let config = UISwipeActionsConfiguration::configurationWithActions(&NSArray::from_retained_slice(&actions), main);
    config.setPerformsFirstActionWithFullSwipe(false);
    Some(config)
}

pub(super) fn context_menu(state: &Rc<State>, row: &Row, main: MainThreadMarker) -> Option<Retained<UIContextMenuConfiguration>> {
    let target = Target::new(state, row);
    let menu = build(row.content.context_menu.as_ref()?, &target, true, main)?;
    let provider = RcBlock::new(move |_: NonNull<NSArray<UIMenuElement>>| Retained::autorelease_return(menu.clone()));
    // SAFETY: UIKit copies the action provider; the null preview provider requests the default.
    Some(unsafe {
        UIContextMenuConfiguration::configurationWithIdentifier_previewProvider_actionProvider(
            None,
            ptr::null_mut(),
            RcBlock::as_ptr(&provider),
            main,
        )
    })
}

fn build(menu: &Menu, target: &Target, enabled: bool, main: MainThreadMarker) -> Option<Retained<UIMenu>> {
    let mut sections: Vec<Vec<_>> = menu
        .items
        .split(|item| matches!(item, MenuItem::Separator))
        .map(|items| items.iter().filter_map(|item| element(item, target, enabled, main)).collect())
        .filter(|items: &Vec<_>| !items.is_empty())
        .collect();
    let children = match sections.len() {
        0 => return None,
        1 => sections.pop().expect("one menu section"),
        _ => sections.into_iter().map(|items| Retained::into_super(make_menu("", UIMenuOptions::DisplayInline, &items, main))).collect(),
    };
    Some(make_menu(&menu.name, UIMenuOptions::empty(), &children, main))
}

fn make_menu(title: &str, options: UIMenuOptions, children: &[Retained<UIMenuElement>], main: MainThreadMarker) -> Retained<UIMenu> {
    UIMenu::menuWithTitle_image_identifier_options_children(
        &NSString::from_str(title),
        None,
        None,
        options,
        &NSArray::from_retained_slice(children),
        main,
    )
}

fn element(item: &MenuItem, target: &Target, enabled: bool, main: MainThreadMarker) -> Option<Retained<UIMenuElement>> {
    let MenuItem::Action { id, label, enabled: action_enabled, checked, icon, role, subtitle, .. } = item else {
        return match item {
            MenuItem::Submenu { menu, enabled: submenu_enabled } => {
                build(menu, target, enabled && *submenu_enabled, main).map(Retained::into_super)
            }
            _ => None,
        };
    };
    let target = target.clone();
    let id = id.clone();
    let enabled = enabled && *action_enabled;
    let handler = RcBlock::new(move |_: NonNull<UIAction>| {
        if enabled {
            target.action(id.clone());
        }
    });
    let image = icon.as_ref().and_then(|icon| crate::os::apple_symbols::icon_image(icon, 16.0));
    // SAFETY: UIKit copies the action block and invokes it on the main thread.
    let native = unsafe {
        UIAction::actionWithTitle_image_identifier_handler(
            &NSString::from_str(label),
            image.as_deref(),
            None,
            RcBlock::as_ptr(&handler),
            main,
        )
    };
    let mut attributes = UIMenuElementAttributes::empty();
    attributes.set(UIMenuElementAttributes::Disabled, !enabled);
    attributes.set(UIMenuElementAttributes::Destructive, matches!(role, MenuItemRole::Destructive));
    native.setAttributes(attributes);
    if let Some(checked) = checked {
        native.setState(if *checked { UIMenuElementState::On } else { UIMenuElementState::Off });
    }
    native.setSubtitle(subtitle.as_deref().map(NSString::from_str).as_deref());
    Some(Retained::into_super(native))
}
