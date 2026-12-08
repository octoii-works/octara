//! Transient interactions presented by a window host.

use crate::model::scene::geometry::{Point, Rect};
use crate::model::surface::menu::{Menu, MenuItemRole};
use crate::model::theme::Color;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlertLevel {
    #[default]
    Info,
    Warning,
    Critical,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlertPresentation {
    #[default]
    Dialog,
    ActionSheet {
        anchor: Rect,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModalRequest {
    PopupMenu { menu: Menu, at: Point },
    Alert { presentation: AlertPresentation, level: AlertLevel, message: String, detail: Option<String>, buttons: Vec<AlertButton> },
    DatePicker { spec: DatePickerSpec, at: Point },
    ColorPicker { spec: ColorPickerSpec, at: Point },
}

/// Who presents a modal for a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModalRoute {
    Platform,
    App,
    Unavailable,
}

/// The outcome of a modal. For each result kind, `None` indicates dismissal.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModalResult {
    PopupMenu(Option<String>),
    Alert(Option<usize>),
    DatePicker(Option<i64>),
    ColorPicker(Option<Color>),
}

impl ModalResult {
    pub fn dismissed(modal: &ModalRequest) -> Self {
        match modal {
            ModalRequest::PopupMenu { .. } => Self::PopupMenu(None),
            ModalRequest::Alert { .. } => Self::Alert(None),
            ModalRequest::DatePicker { .. } => Self::DatePicker(None),
            ModalRequest::ColorPicker { .. } => Self::ColorPicker(None),
        }
    }

    /// Whether this reply is compatible with the pending modal and its offered options.
    pub fn fits(&self, modal: &ModalRequest) -> bool {
        match (self, modal) {
            (Self::PopupMenu(id), ModalRequest::PopupMenu { menu, .. }) => id.as_deref().is_none_or(|id| menu.accepts(id)),
            (Self::Alert(index), ModalRequest::Alert { buttons, .. }) => index.is_none_or(|index| index < buttons.len()),
            (Self::DatePicker(value), ModalRequest::DatePicker { spec, .. }) => value.is_none_or(|value| spec.accepts(value)),
            (Self::ColorPicker(value), ModalRequest::ColorPicker { .. }) => {
                value.is_none_or(|color| color.components.into_iter().all(f32::is_finite))
            }
            _ => false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlertButton {
    pub label: String,
    pub role: MenuItemRole,
}

impl AlertButton {
    pub fn new(label: impl Into<String>) -> Self {
        Self { label: label.into(), role: MenuItemRole::Default }
    }

    pub fn role(mut self, role: MenuItemRole) -> Self {
        self.role = role;
        self
    }
}

/// Fields shown by a date picker.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DatePickerMode {
    #[default]
    Date,
    Time,
    DateAndTime,
}

/// The presentation of a date control, independent of its date and time components.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DatePickerStyle {
    Compact,
    Graphical,
    Wheel,
    Textual,
    #[default]
    Modal,
}

/// A date and its optional inclusive bounds, in seconds since the Unix epoch.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DatePickerSpec {
    pub value: i64,
    pub minimum: Option<i64>,
    pub maximum: Option<i64>,
    pub mode: DatePickerMode,
}

impl DatePickerSpec {
    pub fn new(value: i64) -> Self {
        Self { value, ..Self::default() }
    }

    pub fn accepts(self, value: i64) -> bool {
        self.minimum.is_none_or(|minimum| value >= minimum) && self.maximum.is_none_or(|maximum| value <= maximum)
    }
}

/// The initial color and whether the picker exposes opacity.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ColorPickerSpec {
    pub value: Color,
    pub alpha: bool,
}

impl ColorPickerSpec {
    pub fn new(value: Color) -> Self {
        Self { value, alpha: false }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::surface::menu::MenuItem;

    #[test]
    fn results_respect_disabled_submenus_and_alert_bounds() {
        let menu = Menu {
            name: "File".into(),
            items: vec![MenuItem::Submenu {
                enabled: false,
                menu: Menu {
                    name: "New".into(),
                    items: vec![MenuItem::Action {
                        id: "new".into(),
                        label: "File".into(),
                        enabled: true,
                        checked: None,
                        shortcut: None,
                        icon: None,
                        role: Default::default(),
                        subtitle: None,
                    }],
                },
            }],
        };
        let modal = ModalRequest::PopupMenu { menu, at: Point::new(0.0, 0.0) };
        assert!(!ModalResult::PopupMenu(Some("new".into())).fits(&modal));
        assert!(ModalResult::dismissed(&modal).fits(&modal));

        let modal = ModalRequest::Alert {
            presentation: AlertPresentation::Dialog,
            level: AlertLevel::Info,
            message: "Continue?".into(),
            detail: None,
            buttons: vec![crate::model::surface::modal::AlertButton::new("Continue")],
        };
        assert!(ModalResult::Alert(Some(0)).fits(&modal));
        assert!(!ModalResult::Alert(Some(1)).fits(&modal));
        assert!(!ModalResult::PopupMenu(None).fits(&modal));
    }
}
