//! Declarative menus shared by window and modal hosts.

use crate::model::scene::paint::Icon;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Menu {
    pub name: String,
    pub items: Vec<MenuItem>,
}

impl Menu {
    pub(crate) fn accepts(&self, id: &str) -> bool {
        self.items.iter().any(|item| match item {
            MenuItem::Action { id: own, enabled, .. } => own == id && *enabled,
            MenuItem::Submenu { menu, enabled } => *enabled && menu.accepts(id),
            MenuItem::Separator => false,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MenuItem {
    Action {
        id: String,
        label: String,
        enabled: bool,
        checked: Option<bool>,
        shortcut: Option<String>,
        #[serde(default, skip_serializing_if = "native_icon")]
        icon: Option<Icon>,
        role: MenuItemRole,
        subtitle: Option<String>,
    },
    Separator,
    Submenu {
        menu: Menu,
        enabled: bool,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MenuItemRole {
    #[default]
    Default,
    Destructive,
    Cancel,
}

/// A group of menu items separated from adjacent groups.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MenuSection {
    pub items: Vec<MenuItem>,
}

impl Menu {
    pub fn from_sections(name: impl Into<String>, sections: impl IntoIterator<Item = MenuSection>) -> Self {
        let mut items = Vec::new();
        for section in sections.into_iter().filter(|section| !section.items.is_empty()) {
            if !items.is_empty() {
                items.push(MenuItem::Separator);
            }
            items.extend(section.items);
        }
        Self { name: name.into(), items }
    }
}

fn native_icon(icon: &Option<Icon>) -> bool {
    matches!(icon, Some(Icon::Resource(_)))
}
