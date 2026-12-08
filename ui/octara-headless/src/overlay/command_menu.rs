//! Snapshot and navigation state for structured platform command menus.

use super::menu::MenuState as HeadlessMenu;
use crate::core::{collection::Choice, control::Control};
use octara::prelude::{Menu as MenuModel, *};

/// A scope-owned menu whose command list is sampled once on each opening.
#[derive(Clone, Copy)]
pub struct CommandMenuState {
    menu: HeadlessMenu<String>,
    snapshot: ReadSignal<MenuModel>,
}

impl CommandMenuState {
    pub fn new(build: &mut BuildCx<'_>, open: impl Into<Control<bool>>, menu: impl Fn(&mut ReadCx<'_>) -> MenuModel + 'static) -> Self {
        let open = open.into().bind(build);
        let mut cached = None;
        let snapshot = build.memo(move |read| {
            if read.get(open) {
                cached.get_or_insert_with(|| menu(read)).clone()
            } else {
                cached = None;
                MenuModel::default()
            }
        });
        let rows = build.derive_list(move |read| read.with(snapshot, |menu| choices(menu).collect()));
        Self { menu: HeadlessMenu::new(build, open, rows), snapshot }
    }

    pub fn is_open(self, read: &mut ReadCx<'_>) -> bool {
        self.menu.is_open(read)
    }

    pub fn set_open(self, write: &mut WriteCx<'_>, open: bool) {
        self.menu.set_open(write, open);
    }

    /// Connects an authored menu anchor to the rendered menu's accessibility relationships.
    pub fn anchor<C>(self, element: El<C>) -> El<C> {
        self.menu.trigger(element)
    }

    /// Returns the menu snapshot used by the rendered items for this opening.
    pub fn snapshot(self, read: &mut ReadCx<'_>) -> MenuModel {
        read.get(self.snapshot)
    }

    /// Accesses the keyed navigation controller for this menu.
    pub fn navigation(self) -> HeadlessMenu<String> {
        self.menu
    }
}

pub fn choices(menu: &MenuModel) -> impl Iterator<Item = (String, Choice)> + '_ {
    menu.items.iter().enumerate().filter_map(|(index, item)| match item {
        MenuItem::Action { id, label, enabled, .. } => Some((action_key(id), Choice::new(label.clone()).disabled(!enabled))),
        MenuItem::Submenu { menu, enabled } => Some((submenu_key(index), Choice::new(menu.name.clone()).disabled(!enabled))),
        MenuItem::Separator => None,
    })
}

pub fn action_key(id: &str) -> String {
    format!("action-{id}")
}

pub fn submenu_key(index: usize) -> String {
    format!("submenu-{index}")
}
