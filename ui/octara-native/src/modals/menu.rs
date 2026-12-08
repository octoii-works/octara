use super::{Route, below, watch_modal};
use crate::{interaction::disabled_signal, painted};
use octara::prelude::*;
use octara_headless::overlay::command_menu::CommandMenuState;
use painted::actions::{Emphasis, activate, button};
use std::rc::Rc;

type MenuSource = Box<dyn Fn(&mut ReadCx<'_>) -> Menu>;
pub(crate) type MenuAction = Rc<dyn Fn(&mut WriteCx<'_>, &str)>;

/// A programmatically opened command menu at a point in window coordinates.
#[must_use]
pub struct PopupMenu {
    open: Binding<bool>,
    menu: MenuSource,
    at: Point,
    id: String,
}

/// Presents a menu beside a window-local point while `open` is true.
///
/// The menu is sampled on each opening. Selection dispatches the item's command
/// to the window and closes the menu.
pub fn popup_menu(open: impl Into<Binding<bool>>, menu: impl Fn(&mut ReadCx<'_>) -> Menu + 'static, at: Point) -> PopupMenu {
    PopupMenu { open: open.into(), menu: Box::new(menu), at, id: "popup-menu".into() }
}

impl PopupMenu {
    pub fn test_id(mut self, id: impl Into<String>) -> Self {
        self.id = id.into();
        self
    }

    pub fn build(self, build: &mut BuildCx<'_>) -> El {
        let state = CommandMenuState::new(build, self.open, self.menu);
        attach(build, state, hstack().absolute().size(0.0), self.id, move |_| Some(self.at), |_| true)
    }
}

impl IntoView for PopupMenu {
    fn into_view(self) -> View {
        scoped(move |build| self.build(build))
    }
}

/// A labeled button that opens an explicit platform command menu.
#[must_use]
pub struct MenuButton {
    title: String,
    menu: MenuSource,
    id: String,
    disabled: Prop<bool>,
}

pub fn menu_button(title: impl Into<String>, menu: impl Fn(&mut ReadCx<'_>) -> Menu + 'static) -> MenuButton {
    MenuButton { title: title.into(), menu: Box::new(menu), id: "menu-button".into(), disabled: Prop::Static(false) }
}

impl MenuButton {
    pub fn test_id(mut self, id: impl Into<String>) -> Self {
        self.id = id.into();
        self
    }

    pub fn disabled(mut self, disabled: impl IntoProp<bool>) -> Self {
        self.disabled = disabled.into_prop();
        self
    }

    pub fn build(self, build: &mut BuildCx<'_>) -> El {
        let state = CommandMenuState::new(build, false, self.menu);
        let disabled = disabled_signal(build, self.disabled);
        build.watch(
            move |read| read.get(disabled),
            move |write, &disabled, _| {
                if disabled {
                    state.set_open(write, false);
                }
            },
        );
        let owner = activate(
            button(self.title, Emphasis::Secondary).disabled(disabled).test_id(self.id.clone()).preserve_focus_on_press(),
            move |write| {
                let open = write.read(|read| state.is_open(read));
                state.set_open(write, !open);
            },
        )
        .on_key(move |write, event| {
            if event.modifiers.is_empty() && matches!(event.key, Key::Down | Key::Up) {
                state.set_open(write, true);
                return true;
            }
            false
        });
        attach(build, state, state.anchor(owner), self.id, |_| None, |_| true)
    }
}

impl IntoView for MenuButton {
    fn into_view(self) -> View {
        scoped(move |build| self.build(build))
    }
}

/// Attaches an explicit platform context menu to an owner's pointer, keyboard,
/// and accessibility context-menu actions.
pub fn context_menu<C>(build: &mut BuildCx<'_>, owner: El<C>, menu: impl Fn(&mut ReadCx<'_>) -> Menu + 'static) -> El<C> {
    let state = CommandMenuState::new(build, false, menu);
    let point = build.signal(None);
    let owner = owner.on_context_menu(move |write, event| {
        write.set_if_changed(point, event.position);
        state.set_open(write, true);
        true
    });
    attach(build, state, state.anchor(owner), "context".into(), move |read| read.get(point), |_| true)
}

pub(crate) fn attach<C>(
    build: &mut BuildCx<'_>,
    state: CommandMenuState,
    owner: El<C>,
    id: String,
    point: impl Fn(&mut ReadCx<'_>) -> Option<Point> + Copy + 'static,
    native_menu: impl Fn(&mut ReadCx<'_>) -> bool + Copy + 'static,
) -> El<C> {
    attach_with_action(build, state, owner, id, point, native_menu, None)
}

pub(crate) fn attach_with_action<C>(
    build: &mut BuildCx<'_>,
    state: CommandMenuState,
    owner: El<C>,
    id: String,
    point: impl Fn(&mut ReadCx<'_>) -> Option<Point> + Copy + 'static,
    native_menu: impl Fn(&mut ReadCx<'_>) -> bool + Copy + 'static,
    action: Option<MenuAction>,
) -> El<C> {
    let route = Route::new(build, |caps| caps.native_popup_menu);
    let bounds = build.signal(None::<Rect>);
    let anchor = move |read: &mut ReadCx<'_>| point(read).or_else(|| read.get(bounds).map(below));
    let native_action = action.clone();
    watch_modal(
        build,
        move |read| state.is_open(read) && native_menu(read) && route.native(read) && anchor(read).is_some(),
        move |write| {
            let (at, menu) = write.read(|read| (anchor(read), state.snapshot(read)));
            Some((ModalRequest::PopupMenu { at: at?, menu }, ()))
        },
        move |write, result, ()| {
            state.set_open(write, false);
            if let ModalResult::PopupMenu(Some(command)) = result {
                if let Some(action) = &native_action {
                    action(write, &command);
                } else {
                    write.request_command_after_commit(&command);
                }
            }
        },
    );
    owner.observe_layout_bounds(bounds).overlay_target(
        Placement::BELOW.fit(true),
        move |read: &mut ReadCx<'_>| point(read).map(AnchorTarget::Point),
        move |read| state.is_open(read) && !(native_menu(read) && route.native(read)),
        move |build| {
            let panel = painted::surface(vstack().min_width(spacing_steps(36.0)).scroll(Axis::Vertical), route);
            let menu = build.read(|read| state.snapshot(read));
            painted::menu::items(build, panel, &id, state.navigation(), menu, route, action.clone())
        },
    )
}

pub(crate) fn action_label<'a>(menu: &'a Menu, action: &str) -> Option<&'a str> {
    menu.items.iter().find_map(|item| match item {
        MenuItem::Action { id, label, enabled: true, .. } if id == action => Some(label.as_str()),
        MenuItem::Submenu { menu, enabled: true } => action_label(menu, action),
        _ => None,
    })
}
