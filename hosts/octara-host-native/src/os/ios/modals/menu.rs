use super::{Ticket, on_main_after};
use crate::os::apple_symbols::icon_image;
use block2::RcBlock;
use objc2::rc::{Retained, Weak};
use objc2::runtime::ProtocolObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSArray, NSString};
use objc2_ui_kit::{
    NSObjectUIAccessibility, UIAction, UIButton, UIContextMenuConfiguration, UIContextMenuConfigurationElementOrder,
    UIContextMenuInteraction, UIContextMenuInteractionAnimating, UIMenu, UIMenuElement, UIMenuElementAttributes, UIMenuElementState,
    UIMenuOptions, UIView,
};
use octara_core::model::scene::geometry::Point;
use octara_core::model::surface::menu::{Menu, MenuItem, MenuItemRole};
use octara_core::model::surface::modal::ModalResult;
use std::cell::Cell;
use std::ptr::NonNull;

pub(super) struct AnchorState {
    ticket: Ticket,
    shown: Cell<bool>,
}

define_class!(
    // SAFETY: The anchor is initialized as a UIButton and is confined to the main thread.
    #[unsafe(super(UIButton))]
    #[thread_kind = MainThreadOnly]
    #[name = "OctaraModalMenuAnchor"]
    #[ivars = AnchorState]
    pub(super) struct Anchor;

    impl Anchor {
        #[unsafe(method(contextMenuInteraction:willDisplayMenuForConfiguration:animator:))]
        fn will_show(
            &self,
            interaction: &UIContextMenuInteraction,
            configuration: &UIContextMenuConfiguration,
            animator: Option<&ProtocolObject<dyn UIContextMenuInteractionAnimating>>,
        ) {
            self.ivars().shown.set(true);
            // SAFETY: Preserve UIButton's handling of the same delegate callback.
            let _: () = unsafe {
                msg_send![super(self), contextMenuInteraction: interaction, willDisplayMenuForConfiguration: configuration, animator: animator]
            };
        }

        #[unsafe(method(contextMenuInteraction:willEndForConfiguration:animator:))]
        fn will_end(
            &self,
            interaction: &UIContextMenuInteraction,
            configuration: &UIContextMenuConfiguration,
            animator: Option<&ProtocolObject<dyn UIContextMenuInteractionAnimating>>,
        ) {
            // SAFETY: Preserve UIButton's handling of the same delegate callback.
            let _: () = unsafe {
                msg_send![super(self), contextMenuInteraction: interaction, willEndForConfiguration: configuration, animator: animator]
            };
            let ticket = self.ivars().ticket.clone();
            if let Some(animator) = animator {
                animator.addCompletion(&RcBlock::new(move || ticket.finish()));
            } else {
                on_main_after(0, move || ticket.finish());
            }
        }
    }
);

impl Anchor {
    pub(super) fn present(&self, content: &UIView) {
        content.addSubview(self);
        self.performPrimaryAction();
        let anchor = Weak::new(self);
        // performPrimaryAction has no failure return. A presentation that UIKit never begins
        // has no willEnd callback to retire its anchor.
        on_main_after(1_000_000_000, move || {
            if let Some(anchor) = anchor.load()
                && !anchor.was_shown()
            {
                anchor.ivars().ticket.cancel(false);
            }
        });
    }

    pub(super) fn was_shown(&self) -> bool {
        self.ivars().shown.get()
    }

    pub(super) fn dismiss(&self) {
        if let Some(interaction) = self.contextMenuInteraction() {
            interaction.dismissMenu();
        }
    }

    pub(super) fn detach(&self) {
        self.setMenu(None);
        self.removeFromSuperview();
    }
}

pub(super) fn anchor(content: &UIView, menu: &Menu, at: Point, ticket: &Ticket) -> Option<Retained<Anchor>> {
    let bounds = content.bounds();
    if !at.x.is_finite() || !at.y.is_finite() || bounds.size.width < 1.0 || bounds.size.height < 1.0 {
        return None;
    }
    let main = MainThreadMarker::from(content);
    let menu = build(main, menu, ticket)?;
    let origin = CGPoint::new(
        (f64::from(at.x) - 0.5).clamp(bounds.origin.x, bounds.origin.x + bounds.size.width - 1.0),
        (f64::from(at.y) - 0.5).clamp(bounds.origin.y, bounds.origin.y + bounds.size.height - 1.0),
    );
    let frame = CGRect::new(origin, CGSize::new(1.0, 1.0));
    let state = AnchorState { ticket: ticket.clone(), shown: Cell::new(false) };
    // SAFETY: The allocated button has its ivars initialized before entering UIKit.
    let anchor: Retained<Anchor> = unsafe { msg_send![super(main.alloc::<Anchor>().set_ivars(state)), initWithFrame: frame] };
    anchor.setIsAccessibilityElement(false, main);
    anchor.setMenu(Some(&menu));
    anchor.setPreferredMenuElementOrder(UIContextMenuConfigurationElementOrder::Fixed);
    anchor.setShowsMenuAsPrimaryAction(true);
    Some(anchor)
}

fn build(main: MainThreadMarker, menu: &Menu, ticket: &Ticket) -> Option<Retained<UIMenu>> {
    let mut sections: Vec<Vec<_>> = menu
        .items
        .split(|item| matches!(item, MenuItem::Separator))
        .map(|items| items.iter().filter_map(|item| element(main, item, ticket)).collect())
        .filter(|items: &Vec<_>| !items.is_empty())
        .collect();
    let children = match sections.len() {
        0 => return None,
        1 => sections.pop().expect("one section"),
        _ => sections.into_iter().map(|items| Retained::into_super(make_menu(main, "", UIMenuOptions::DisplayInline, &items))).collect(),
    };
    Some(make_menu(main, &menu.name, UIMenuOptions::empty(), &children))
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

fn element(main: MainThreadMarker, item: &MenuItem, ticket: &Ticket) -> Option<Retained<UIMenuElement>> {
    let action = match item {
        MenuItem::Action { id, label, enabled, checked, icon, role, subtitle, .. } => {
            let id = id.clone();
            let ticket = ticket.clone();
            let enabled = *enabled;
            let handler = RcBlock::new(move |_: NonNull<UIAction>| {
                if enabled {
                    ticket.record(ModalResult::PopupMenu(Some(id.clone())));
                }
            });
            let image = icon.as_ref().and_then(|icon| icon_image(icon, 16.0));
            // SAFETY: UIKit copies this live handler and invokes it on the main thread.
            let action = unsafe {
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
            action.setAttributes(attributes);
            if let Some(checked) = checked {
                action.setState(if *checked { UIMenuElementState::On } else { UIMenuElementState::Off });
            }
            if let Some(subtitle) = subtitle {
                action.setSubtitle(Some(&NSString::from_str(subtitle)));
            }
            action
        }
        MenuItem::Submenu { menu, enabled: true } => return build(main, menu, ticket).map(Retained::into_super),
        MenuItem::Submenu { menu, enabled: false } => {
            let handler = RcBlock::new(|_: NonNull<UIAction>| {});
            // SAFETY: UIKit copies this live handler.
            let action = unsafe {
                UIAction::actionWithTitle_image_identifier_handler(
                    &NSString::from_str(&menu.name),
                    None,
                    None,
                    RcBlock::as_ptr(&handler),
                    main,
                )
            };
            action.setAttributes(UIMenuElementAttributes::Disabled);
            action
        }
        MenuItem::Separator => return None,
    };
    Some(Retained::into_super(action))
}
