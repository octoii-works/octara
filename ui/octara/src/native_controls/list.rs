use super::ControlProps;
use crate::{Icon, Menu};
use octara_macros::NativeProps;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NativeListStyle {
    #[default]
    Plain,
    InsetGrouped,
    Sidebar,
}

#[derive(Clone, Debug, PartialEq)]
pub struct NativeListSection {
    pub id: String,
    pub title: Option<String>,
    pub rows: Vec<NativeListRow>,
}

impl NativeListSection {
    pub fn new(id: impl Into<String>, rows: impl IntoIterator<Item = NativeListRow>) -> Self {
        Self { id: id.into(), title: None, rows: rows.into_iter().collect() }
    }

    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct NativeListRow {
    pub id: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub icon: Option<Icon>,
    pub children: Vec<NativeListRow>,
    pub accessory: NativeRowAccessory,
    pub swipe_actions: Vec<NativeListAction>,
    pub context_menu: Option<Menu>,
    pub enabled: bool,
}

impl NativeListRow {
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            subtitle: None,
            icon: None,
            children: Vec::new(),
            accessory: NativeRowAccessory::None,
            swipe_actions: Vec::new(),
            context_menu: None,
            enabled: true,
        }
    }

    pub fn icon(mut self, icon: impl Into<Icon>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    pub fn children(mut self, children: impl IntoIterator<Item = NativeListRow>) -> Self {
        self.children = children.into_iter().collect();
        self
    }

    pub fn subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeListAction {
    pub id: String,
    pub label: String,
    pub destructive: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NativeRowAccessory {
    #[default]
    None,
    Disclosure,
    Checkmark,
    Detail,
}

#[derive(Clone, Debug, PartialEq, NativeProps)]
pub struct NativeListProps {
    pub style: NativeListStyle,
    pub sections: Vec<NativeListSection>,
    pub selected: Option<String>,
    pub expanded: Vec<String>,
    pub refreshable: bool,
    pub refreshing: bool,
    pub revision: u64,
}

impl ControlProps for NativeListProps {
    const KIND: &'static str = "octara.native.list";
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NativeListEvent {
    Select { id: String, revision: u64 },
    Expand { id: String, expanded: bool, revision: u64 },
    Action { id: String, action: String, revision: u64 },
    Refresh { revision: u64 },
}

impl NativeListEvent {
    pub const fn revision(&self) -> u64 {
        match self {
            Self::Select { revision, .. } | Self::Expand { revision, .. } | Self::Action { revision, .. } | Self::Refresh { revision } => {
                *revision
            }
        }
    }
}
