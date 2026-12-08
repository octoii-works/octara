use super::super::super::apple_controls::Apply;
use super::{overlay_parent, place_view};
use crate::os::apple_controls::{Actions, Control, Kind, intrinsic_size};
use crate::os::apple_symbols::icon_image;
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::NSObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_foundation::{NSArray, NSString};
use objc2_ui_kit::{
    NSLineBreakMode, NSObjectUIAccessibility, UIAction, UIButton, UIButtonConfiguration, UIButtonConfigurationSize, UIButtonRole, UIColor,
    UIControlEvents, UIMenu, UIMenuElement, UIMenuElementAttributes, UIMenuElementState, UIMenuOptions, UIView,
};
use octara::module::{HostSurface, NativePlacement, NativeViewEmitter};
use octara::module::{NativeControlCommon, PropsDiff};
use octara::native_controls::{ButtonRole, NativeButtonSpec, NativeButtonStyle, NativeControlEvent, NativeControlSize, PopupButtonProps};
use octara_core::model::{
    scene::geometry::Size,
    surface::host::capabilities::HostSurfaceKind,
    surface::menu::{Menu, MenuItem, MenuItemRole},
};
use std::cell::{Cell, RefCell};
use std::ptr::NonNull;
use std::rc::{Rc, Weak};

pub(super) struct Button(Retained<UIButton>);

impl Control for Button {
    const SURFACE: HostSurfaceKind = HostSurfaceKind::Ios;
    type Parent = UIView;
    type Target = Retained<Target>;

    fn parent(surface: HostSurface<'_>) -> Option<&UIView> {
        overlay_parent(surface)
    }

    fn new(main: MainThreadMarker, _: Kind) -> Self {
        Self(UIButton::buttonWithConfiguration_primaryAction(&UIButtonConfiguration::plainButtonConfiguration(main), None))
    }

    fn mount(&self, main: MainThreadMarker, parent: &UIView, emitter: NativeViewEmitter) -> Option<Self::Target> {
        self.0.setHidden(true);
        let state = State {
            actions: Rc::new(Actions::new(emitter)),
            menu: RefCell::default(),
            menu_live: RefCell::default(),
            enabled: Rc::default(),
        };
        // SAFETY: The retained target implements the primary-action selector for a UIButton.
        let target = unsafe {
            let target: Retained<Target> = msg_send![super(main.alloc::<Target>().set_ivars(state)), init];
            self.0.addTarget_action_forControlEvents(
                Some(&target),
                sel!(octaraStructuredButtonPressed:),
                UIControlEvents::PrimaryActionTriggered,
            );
            target
        };
        parent.addSubview(&self.0);
        Some(target)
    }

    fn place(&self, placement: &NativePlacement, _: Option<&Self::Target>) {
        place_view(&self.0, placement);
    }

    fn unmount(&self, target: Option<&Self::Target>) {
        if let Some(target) = target {
            target.ivars().actions.retire();
            target.ivars().menu_live.borrow().set(false);
            // SAFETY: Remove only this mount's target and primary action.
            unsafe {
                self.0.removeTarget_action_forControlEvents(
                    Some(target),
                    Some(sel!(octaraStructuredButtonPressed:)),
                    UIControlEvents::PrimaryActionTriggered,
                );
            }
        }
        self.0.setMenu(None);
        self.0.setShowsMenuAsPrimaryAction(false);
        self.0.setChangesSelectionAsPrimaryAction(false);
        self.0.cancelTrackingWithEvent(None);
        self.0.setEnabled(false);
        self.0.setHidden(true);
        self.0.removeFromSuperview();
    }

    fn measure(&self) -> Option<Size> {
        intrinsic_size(self.0.intrinsicContentSize())
    }
}

fn update_button(main: MainThreadMarker, button: &UIButton, spec: &NativeButtonSpec, common: &NativeControlCommon) {
    let config = match spec.style {
        NativeButtonStyle::Plain => UIButtonConfiguration::plainButtonConfiguration(main),
        NativeButtonStyle::Bordered => UIButtonConfiguration::borderedButtonConfiguration(main),
        NativeButtonStyle::Tinted => UIButtonConfiguration::tintedButtonConfiguration(main),
        NativeButtonStyle::Filled => UIButtonConfiguration::filledButtonConfiguration(main),
    };
    let title = NSString::from_str(&spec.title);
    let subtitle = spec.subtitle.as_deref().map(NSString::from_str);
    let icon = spec.icon.as_ref().and_then(|icon| icon_image(icon, 16.0));
    config.setTitle(Some(&title));
    if !spec.title.contains(['\r', '\n']) {
        config.setTitleLineBreakMode(NSLineBreakMode::ByTruncatingTail);
    }
    config.setSubtitle(subtitle.as_deref());
    config.setImage(icon.as_deref());
    config.setImagePadding(6.0);
    config.setButtonSize(match common.control_size {
        NativeControlSize::Small => UIButtonConfigurationSize::Small,
        NativeControlSize::Regular => UIButtonConfigurationSize::Medium,
        NativeControlSize::Large => UIButtonConfigurationSize::Large,
    });
    if let Some(color) = common.accent {
        let [r, g, b, a] = color.components.map(f64::from);
        let color = UIColor::colorWithRed_green_blue_alpha(r, g, b, a);
        match spec.style {
            NativeButtonStyle::Plain => config.setBaseForegroundColor(Some(&color)),
            _ => config.setBaseBackgroundColor(Some(&color)),
        }
    }
    button.setRole(match spec.role {
        ButtonRole::Default => UIButtonRole::Normal,
        ButtonRole::Cancel => UIButtonRole::Cancel,
        ButtonRole::Destructive => UIButtonRole::Destructive,
    });
    button.setConfiguration(Some(&config));
    button.setAccessibilityLabel(Some(&title), main);
    button.setEnabled(!common.disabled);
}

pub(super) struct State {
    actions: Rc<Actions>,
    menu: RefCell<Option<Menu>>,
    menu_live: RefCell<Rc<Cell<bool>>>,
    enabled: Rc<Cell<bool>>,
}

define_class!(
    // SAFETY: UIKit calls this NSObject action target on the main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OctaraStructuredUIKitButtonTarget"]
    #[ivars = State]
    pub(super) struct Target;

    impl Target {
        #[unsafe(method(octaraStructuredButtonPressed:))]
        fn pressed(&self, sender: &UIButton) {
            if sender.isEnabled() && !sender.isHidden() && sender.menu().is_none() {
                self.ivars().actions.emit(NativeControlEvent::Button);
            }
        }
    }
);

struct MenuRoute {
    actions: Weak<Actions>,
    live: Rc<Cell<bool>>,
    enabled: Rc<Cell<bool>>,
}

fn build_menu(main: MainThreadMarker, menu: &Menu, route: &Rc<MenuRoute>) -> Retained<UIMenu> {
    let mut sections: Vec<Vec<_>> = menu
        .items
        .split(|item| matches!(item, MenuItem::Separator))
        .map(|items| items.iter().filter_map(|item| menu_element(main, item, route)).collect())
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

fn menu_element(main: MainThreadMarker, item: &MenuItem, route: &Rc<MenuRoute>) -> Option<Retained<UIMenuElement>> {
    match item {
        MenuItem::Action { id, label, enabled, checked, icon, role, subtitle, .. } => {
            let (id, enabled, route) = (id.clone(), *enabled, route.clone());
            let handler = RcBlock::new(move |_: NonNull<UIAction>| {
                if enabled
                    && route.live.get()
                    && route.enabled.get()
                    && let Some(actions) = route.actions.upgrade()
                {
                    actions.emit(NativeControlEvent::ButtonMenu(id.clone()));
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
            Some(Retained::into_super(action))
        }
        MenuItem::Submenu { menu, enabled: true } => Some(Retained::into_super(build_menu(main, menu, route))),
        MenuItem::Submenu { menu, enabled: false } => {
            let handler = RcBlock::new(|_: NonNull<UIAction>| {});
            // SAFETY: UIKit copies the live handler; disabled submenu entries have no action.
            let item = unsafe {
                UIAction::actionWithTitle_image_identifier_handler(
                    &NSString::from_str(&menu.name),
                    None,
                    None,
                    RcBlock::as_ptr(&handler),
                    main,
                )
            };
            item.setAttributes(UIMenuElementAttributes::Disabled);
            Some(Retained::into_super(item))
        }
        MenuItem::Separator => None,
    }
}

impl Apply<NativeButtonSpec> for Button {
    fn kind(_: &NativeButtonSpec) -> Kind {
        Kind::Button
    }
    fn apply(&self, diff: PropsDiff<'_, NativeButtonSpec>, common: &NativeControlCommon, target: Option<&Self::Target>) {
        let spec = diff.new().clone();
        let main = MainThreadMarker::from(&*self.0);
        update_button(main, &self.0, &spec, common);
        if let Some(target) = target {
            let state = target.ivars();
            state.enabled.set(!common.disabled);
            if *state.menu.borrow() != spec.menu {
                let live = Rc::new(Cell::new(true));
                let previous = state.menu_live.replace(live.clone());
                previous.set(false);
                let route = Rc::new(MenuRoute { actions: Rc::downgrade(&state.actions), live, enabled: state.enabled.clone() });
                let menu = spec.menu.as_ref().map(|menu| build_menu(main, menu, &route));
                state.menu.replace(spec.menu);
                self.0.setMenu(menu.as_deref());
                self.0.setShowsMenuAsPrimaryAction(menu.is_some());
            }
        }
    }
}

impl Apply<PopupButtonProps> for Button {
    fn kind(_: &PopupButtonProps) -> Kind {
        Kind::PopupButton
    }

    fn apply(&self, diff: PropsDiff<'_, PopupButtonProps>, common: &NativeControlCommon, target: Option<&Self::Target>) {
        let props = diff.new();
        let spec = NativeButtonSpec {
            title: props.selected_label().unwrap_or(&props.menu.name).to_owned(),
            subtitle: None,
            icon: None,
            style: NativeButtonStyle::Bordered,
            role: ButtonRole::Default,
            menu: Some(props.selection_menu()),
        };
        <Self as Apply<NativeButtonSpec>>::apply(self, PropsDiff::between(None, &spec), common, target);
        self.0.setChangesSelectionAsPrimaryAction(true);
    }
}
