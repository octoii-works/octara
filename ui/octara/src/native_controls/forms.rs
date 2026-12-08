use super::ControlProps;
use crate::{Color, DatePickerSpec, DatePickerStyle, Menu};
use octara_macros::NativeProps;

#[derive(Clone, Debug, PartialEq, NativeProps)]
pub struct PopupButtonProps {
    pub menu: Menu,
    pub selected: Option<String>,
}

impl ControlProps for PopupButtonProps {
    const KIND: &'static str = "octara.native.popup_button";
}

#[derive(Clone, PartialEq, NativeProps)]
pub struct SearchFieldProps {
    pub value: String,
    pub placeholder: Option<String>,
    pub focus_request: u64,
}

impl ControlProps for SearchFieldProps {
    const KIND: &'static str = "octara.native.search_field";
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ColorWellStyle {
    #[default]
    Minimal,
    Expanded,
}

#[derive(Clone, Debug, PartialEq, NativeProps)]
pub struct ColorWellProps {
    pub value: Color,
    pub alpha: bool,
    pub style: ColorWellStyle,
}

impl ControlProps for ColorWellProps {
    const KIND: &'static str = "octara.native.color_well";
}

#[derive(Clone, Debug, PartialEq, NativeProps)]
pub struct DatePickerProps {
    pub spec: DatePickerSpec,
    pub style: DatePickerStyle,
}

impl ControlProps for DatePickerProps {
    const KIND: &'static str = "octara.native.date_picker";
}

#[derive(Clone, Debug, PartialEq, NativeProps)]
pub struct StepperProps {
    pub value: f64,
    pub min: f64,
    pub max: f64,
    pub step: f64,
    pub wraps: bool,
}

impl ControlProps for StepperProps {
    const KIND: &'static str = "octara.native.stepper";
}

impl PopupButtonProps {
    pub fn selected_label(&self) -> Option<&str> {
        fn label<'a>(menu: &'a Menu, selected: &str) -> Option<&'a str> {
            menu.items.iter().find_map(|item| match item {
                crate::MenuItem::Action { id, label, .. } if id == selected => Some(label.as_str()),
                crate::MenuItem::Submenu { menu, .. } => label(menu, selected),
                _ => None,
            })
        }
        label(&self.menu, self.selected.as_deref()?)
    }

    pub fn selection_menu(&self) -> Menu {
        fn mark(menu: &mut Menu, selected: Option<&str>) {
            for item in &mut menu.items {
                match item {
                    crate::MenuItem::Action { id, checked, .. } => *checked = Some(selected == Some(id.as_str())),
                    crate::MenuItem::Submenu { menu, .. } => mark(menu, selected),
                    crate::MenuItem::Separator => {}
                }
            }
        }
        let mut menu = self.menu.clone();
        mark(&mut menu, self.selected.as_deref());
        menu
    }
}

impl StepperProps {
    /// Normalize values before handing them to a platform control.
    pub fn normalized(&self) -> Self {
        let min = if self.min.is_finite() { self.min } else { 0.0 };
        let max = if self.max.is_finite() { self.max.max(min) } else { min };
        let step = if self.step.is_finite() && self.step > 0.0 { self.step } else { 1.0 };
        let value = if self.value.is_finite() { self.value.clamp(min, max) } else { min };
        Self { min, max, step, value, wraps: self.wraps }
    }
}

/// Authored value and presentation of a native multiline editor.
#[derive(Clone, PartialEq, NativeProps)]
pub struct NativeTextAreaSpec {
    pub value: String,
    pub label: Option<String>,
    pub placeholder: Option<String>,
    pub content_type: crate::TextContentType,
    pub accessory: bool,
    pub focused: bool,
}

impl ControlProps for NativeTextAreaSpec {
    const KIND: &'static str = "octara.native.text_area";
}
