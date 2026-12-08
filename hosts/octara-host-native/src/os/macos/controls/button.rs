use super::super::super::apple_controls::Apply;
use super::{overlay_parent, place_view};
use crate::os::apple_controls::{Actions, Control, Kind, intrinsic_size};
use crate::os::apple_symbols::icon_image;
use crate::os::macos::modals::{key_equivalent, style_item};
use objc2::rc::Retained;
use objc2::runtime::NSObject;
use objc2::{AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAccessibility, NSBezelStyle, NSButton, NSCellImagePosition, NSColor, NSControlSize, NSControlStateValueOff, NSControlStateValueOn,
    NSEventModifierFlags, NSFont, NSFontAttributeName, NSForegroundColorAttributeName, NSMenu, NSMenuItem, NSView,
};
use objc2_foundation::{NSMutableAttributedString, NSPoint, NSRange, NSString};
use octara::module::{HostSurface, NativePlacement, NativeViewEmitter};
use octara::module::{NativeControlCommon, PropsDiff};
use octara::native_controls::{ButtonRole, NativeButtonSpec, NativeButtonStyle, NativeControlEvent, NativeControlSize};
use octara_core::model::{
    scene::geometry::Size,
    surface::host::capabilities::HostSurfaceKind,
    surface::menu::{Menu, MenuItem},
};
use std::cell::{Cell, RefCell};

pub(super) struct Button(Retained<NSButton>);

impl Control for Button {
    const SURFACE: HostSurfaceKind = HostSurfaceKind::MacOs;
    type Parent = NSView;
    type Target = Retained<Target>;

    fn parent(surface: HostSurface<'_>) -> Option<&NSView> {
        overlay_parent(surface)
    }

    fn new(main: MainThreadMarker, _: Kind) -> Self {
        // SAFETY: A target and action are assigned when the button mounts.
        Self(unsafe { NSButton::buttonWithTitle_target_action(&NSString::new(), None, None, main) })
    }

    fn mount(&self, main: MainThreadMarker, parent: &NSView, emitter: NativeViewEmitter) -> Option<Self::Target> {
        self.0.setHidden(true);
        let state = State { actions: Actions::new(emitter), menu: RefCell::default(), enabled: Cell::new(false) };
        // SAFETY: The retained target implements this selector for an NSButton sender.
        let target: Retained<Target> = unsafe {
            let target: Retained<Target> = msg_send![super(main.alloc::<Target>().set_ivars(state)), init];
            self.0.setTarget(Some(&target));
            self.0.setAction(Some(sel!(octaraStructuredButtonPressed:)));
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
        }
        if let Some(menu) = self.0.menu() {
            menu.cancelTracking();
        }
        // SAFETY: Clear all native bindings before the view returns to its pool.
        unsafe {
            self.0.setMenu(None);
            self.0.setAction(None);
            self.0.setTarget(None);
        }
        self.0.setKeyEquivalent(&NSString::new());
        self.0.setEnabled(false);
        self.0.setHidden(true);
        self.0.removeFromSuperview();
    }

    fn measure(&self) -> Option<Size> {
        intrinsic_size(self.0.intrinsicContentSize())
    }
}

fn update_button(button: &NSButton, spec: &NativeButtonSpec, common: &NativeControlCommon) {
    let size = match common.control_size {
        NativeControlSize::Small => NSControlSize::Small,
        NativeControlSize::Regular => NSControlSize::Regular,
        NativeControlSize::Large => NSControlSize::Large,
    };
    button.setControlSize(size);
    button.setBezelStyle(if spec.subtitle.is_some() { NSBezelStyle::FlexiblePush } else { NSBezelStyle::Push });
    button.setBordered(spec.style != NativeButtonStyle::Plain);
    button.setHasDestructiveAction(spec.role == ButtonRole::Destructive);
    button.setKeyEquivalent(&NSString::from_str(if spec.role == ButtonRole::Cancel { "\u{1b}" } else { "" }));
    button.setKeyEquivalentModifierMask(NSEventModifierFlags::empty());
    button.setEnabled(!common.disabled);

    let label = NSString::from_str(&spec.title);
    button.setTitle(&label);
    button.setAccessibilityLabel(Some(&label));
    button.setUsesSingleLineMode(spec.subtitle.is_none());
    if let Some(subtitle) = &spec.subtitle {
        let text = NSString::from_str(&format!("{}\n{subtitle}", spec.title));
        let attributed = NSMutableAttributedString::initWithString(NSMutableAttributedString::alloc(), &text);
        let title_end = label.length();
        let subtitle_range = NSRange::new(title_end + 1, text.length() - title_end - 1);
        let size = NSFont::systemFontSizeForControlSize(size);
        let title_font = NSFont::systemFontOfSize(size);
        let subtitle_font = NSFont::systemFontOfSize((size - 2.0).max(1.0));
        let secondary = NSColor::secondaryLabelColor();
        // SAFETY: The ranges are UTF-16 ranges within this string and the AppKit attributes accept these objects.
        unsafe {
            attributed.addAttribute_value_range(NSFontAttributeName, &title_font, NSRange::new(0, title_end));
            attributed.addAttribute_value_range(NSFontAttributeName, &subtitle_font, subtitle_range);
            attributed.addAttribute_value_range(NSForegroundColorAttributeName, &secondary, subtitle_range);
        }
        button.setAttributedTitle(&attributed);
    }
    let image = spec.icon.as_ref().and_then(|icon| icon_image(icon, 16.0));
    button.setImage(image.as_deref());
    button.setImagePosition(NSCellImagePosition::ImageLeading);

    let accent = common.accent.map(|color| {
        let [r, g, b, a] = color.components.map(f64::from);
        NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, a)
    });
    let bezel = match spec.style {
        NativeButtonStyle::Filled => Some(accent.clone().unwrap_or_else(NSColor::controlAccentColor)),
        NativeButtonStyle::Tinted => Some(accent.clone().unwrap_or_else(NSColor::controlAccentColor).colorWithAlphaComponent(0.18)),
        NativeButtonStyle::Plain | NativeButtonStyle::Bordered => None,
    };
    button.setBezelColor(bezel.as_deref());
    button.setContentTintColor(if spec.style == NativeButtonStyle::Filled { None } else { accent.as_deref() });
}

pub(super) struct State {
    actions: Actions,
    menu: RefCell<Option<Menu>>,
    enabled: Cell<bool>,
}

define_class!(
    // SAFETY: AppKit owns the target/action dispatch on its main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OctaraStructuredAppKitButtonTarget"]
    #[ivars = State]
    pub(super) struct Target;

    impl Target {
        #[unsafe(method(octaraStructuredButtonPressed:))]
        fn pressed(&self, sender: &NSButton) {
            let state = self.ivars();
            if !state.actions.active() || !sender.isEnabled() || sender.isHiddenOrHasHiddenAncestor() {
                return;
            }
            if let Some(menu) = sender.menu() {
                let bounds = sender.bounds();
                let y = if sender.isFlipped() { bounds.max().y } else { bounds.origin.y };
                menu.popUpMenuPositioningItem_atLocation_inView(None, NSPoint::new(bounds.origin.x, y), Some(sender));
            } else {
                state.actions.emit(NativeControlEvent::Button);
            }
        }

        #[unsafe(method(octaraStructuredButtonMenu:))]
        fn chose(&self, sender: &NSMenuItem) {
            let state = self.ivars();
            let Some(id) = sender.representedObject().and_then(|id| id.downcast::<NSString>().ok()) else { return };
            let id = id.to_string();
            let offered = state.menu.borrow().as_ref().is_some_and(|menu| accepts(menu, &id));
            if state.enabled.get() && sender.isEnabled() && offered {
                state.actions.emit(NativeControlEvent::ButtonMenu(id));
            }
        }
    }
);

impl Target {
    pub(super) fn menu_target(main: MainThreadMarker, emitter: NativeViewEmitter) -> Retained<Self> {
        let state = State { actions: Actions::new(emitter), menu: RefCell::default(), enabled: Cell::new(false) };
        // SAFETY: This NSObject action target is initialized on AppKit's main thread.
        unsafe { msg_send![super(main.alloc::<Self>().set_ivars(state)), init] }
    }

    pub(super) fn popup_menu(&self, menu: Menu, enabled: bool) -> Option<Retained<NSMenu>> {
        self.ivars().enabled.set(enabled);
        if self.ivars().menu.borrow().as_ref() == Some(&menu) {
            return None;
        }
        let native = build_menu(self, &menu);
        self.ivars().menu.replace(Some(menu));
        Some(native)
    }

    pub(super) fn retire_menu(&self) {
        self.ivars().actions.retire();
        self.ivars().menu.take();
    }
}

fn accepts(menu: &Menu, requested: &str) -> bool {
    menu.items.iter().any(|item| match item {
        MenuItem::Action { id, enabled, .. } => *enabled && id == requested,
        MenuItem::Submenu { menu, enabled } => *enabled && accepts(menu, requested),
        MenuItem::Separator => false,
    })
}

fn build_menu(target: &Target, spec: &Menu) -> Retained<NSMenu> {
    let main = MainThreadMarker::from(target);
    let menu = NSMenu::initWithTitle(main.alloc(), &NSString::from_str(&spec.name));
    menu.setAutoenablesItems(false);
    for item in &spec.items {
        let native = match item {
            MenuItem::Action { id, label, enabled, checked, shortcut, icon, role, subtitle } => {
                let (key, modifiers) = shortcut.as_deref().map_or((String::new(), NSEventModifierFlags::empty()), key_equivalent);
                // SAFETY: The selector accepts an NSMenuItem, whose represented object retains the item ID.
                let native = unsafe {
                    let native = NSMenuItem::initWithTitle_action_keyEquivalent(
                        main.alloc(),
                        &NSString::from_str(label),
                        Some(sel!(octaraStructuredButtonMenu:)),
                        &NSString::from_str(&key),
                    );
                    native.setTarget(Some(target));
                    native.setRepresentedObject(Some(&NSString::from_str(id)));
                    native
                };
                native.setKeyEquivalentModifierMask(modifiers);
                native.setEnabled(*enabled);
                native.setState(if *checked == Some(true) { NSControlStateValueOn } else { NSControlStateValueOff });
                style_item(&native, label, icon.as_ref(), *role, subtitle.as_deref());
                native
            }
            MenuItem::Submenu { menu: child, enabled } => {
                // SAFETY: A submenu parent has no target action.
                let native = unsafe {
                    NSMenuItem::initWithTitle_action_keyEquivalent(main.alloc(), &NSString::from_str(&child.name), None, &NSString::new())
                };
                native.setSubmenu(Some(&build_menu(target, child)));
                native.setEnabled(*enabled);
                native
            }
            MenuItem::Separator => NSMenuItem::separatorItem(main),
        };
        menu.addItem(&native);
    }
    menu
}

impl Apply<NativeButtonSpec> for Button {
    fn kind(_: &NativeButtonSpec) -> Kind {
        Kind::Button
    }
    fn apply(&self, diff: PropsDiff<'_, NativeButtonSpec>, common: &NativeControlCommon, target: Option<&Self::Target>) {
        let spec = diff.new().clone();
        let button = &self.0;
        update_button(button, &spec, common);
        if let Some(target) = target {
            let state = target.ivars();
            state.enabled.set(!common.disabled);
            if *state.menu.borrow() != spec.menu {
                if let Some(menu) = button.menu() {
                    menu.cancelTracking();
                }
                let menu = spec.menu.as_ref().map(|menu| build_menu(target, menu));
                state.menu.replace(spec.menu);
                // SAFETY: The optional menu is fully initialized and is owned by the native button.
                unsafe { button.setMenu(menu.as_deref()) };
            }
        }
    }
}
