mod advanced;
mod forms;
mod list;

pub use advanced::*;
pub use forms::*;
pub use list::*;

use crate::Checked;
use crate::Icon;
use crate::Menu;
use crate::{ReturnKeyType, TextContentType};
use octara_macros::NativeProps;
use serde::{Deserialize, Serialize};

/// Native interactions returned by the host to the control binding.
#[derive(Clone, PartialEq)]
pub enum NativeControlEvent {
    Switch(bool),
    Slider(f32),
    Segmented(usize),
    Checkbox(Checked),
    Radio,
    Button,
    ButtonMenu(String),
    TextChanged(String),
    ColorChanged(crate::Color),
    DateChanged(i64),
    StepperChanged(f64),
    FocusChanged(bool),
    Submit,
}

impl std::fmt::Debug for NativeControlEvent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Switch(value) => f.debug_tuple("Switch").field(value).finish(),
            Self::Slider(value) => f.debug_tuple("Slider").field(value).finish(),
            Self::Segmented(index) => f.debug_tuple("Segmented").field(index).finish(),
            Self::Checkbox(value) => f.debug_tuple("Checkbox").field(value).finish(),
            Self::Radio => f.write_str("Radio"),
            Self::Button => f.write_str("Button"),
            Self::ButtonMenu(action) => f.debug_tuple("ButtonMenu").field(action).finish(),
            Self::TextChanged(_) => f.write_str("TextChanged(<redacted>)"),
            Self::ColorChanged(color) => f.debug_tuple("ColorChanged").field(color).finish(),
            Self::DateChanged(date) => f.debug_tuple("DateChanged").field(date).finish(),
            Self::StepperChanged(value) => f.debug_tuple("StepperChanged").field(value).finish(),
            Self::FocusChanged(focused) => f.debug_tuple("FocusChanged").field(focused).finish(),
            Self::Submit => f.write_str("Submit"),
        }
    }
}

/// The platform treatment of a structured native button.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NativeButtonStyle {
    #[default]
    Plain,
    Bordered,
    Tinted,
    Filled,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ButtonRole {
    #[default]
    Default,
    Cancel,
    Destructive,
}

pub use octara_core::model::surface::native::NativeControlSize;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, NativeProps)]
pub struct NativeButtonSpec {
    pub title: String,
    pub subtitle: Option<String>,
    pub icon: Option<Icon>,
    pub style: NativeButtonStyle,
    pub role: ButtonRole,
    pub menu: Option<Menu>,
}

/// State of the platform editor while it owns focus.
#[derive(Clone, PartialEq, Serialize, Deserialize, NativeProps)]
pub struct NativeTextFieldSpec {
    /// The editor's value stays inside the native host process.
    #[serde(skip)]
    pub value: String,
    pub label: Option<String>,
    pub placeholder: Option<String>,
    pub content_type: TextContentType,
    pub return_key_type: ReturnKeyType,
    pub secure: bool,
}

impl std::fmt::Debug for NativeTextFieldSpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NativeTextFieldSpec")
            .field("content_type", &self.content_type)
            .field("secure", &self.secure)
            .finish_non_exhaustive()
    }
}

/// The registered native view kind associated with a built-in control payload.
pub trait ControlProps: crate::module::NativeProps {
    const KIND: &'static str;
}

#[derive(Clone, Debug, PartialEq, NativeProps)]
pub struct SwitchProps {
    pub checked: bool,
}

#[derive(Clone, Debug, PartialEq, NativeProps)]
pub struct SliderProps {
    pub value: f32,
    pub minimum: f32,
    pub maximum: f32,
    pub step: Option<f32>,
}

#[derive(Clone, Debug, PartialEq, NativeProps)]
pub struct SegmentedProps {
    pub labels: Vec<String>,
    pub selected: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, NativeProps)]
pub struct SpinnerProps {
    pub animating: bool,
}

#[derive(Clone, Debug, PartialEq, NativeProps)]
pub struct ProgressProps {
    pub value: Option<f32>,
}

#[derive(Clone, Debug, PartialEq, NativeProps)]
pub struct CheckboxProps {
    pub checked: Checked,
}

#[derive(Clone, Debug, PartialEq, NativeProps)]
pub struct RadioProps {
    pub selected: bool,
}

impl ControlProps for SwitchProps {
    const KIND: &'static str = "octara.native.switch";
}

impl ControlProps for SliderProps {
    const KIND: &'static str = "octara.native.slider";
}

impl ControlProps for SegmentedProps {
    const KIND: &'static str = "octara.native.segmented";
}

impl ControlProps for SpinnerProps {
    const KIND: &'static str = "octara.native.spinner";
}

impl ControlProps for ProgressProps {
    const KIND: &'static str = "octara.native.progress";
}

impl ControlProps for CheckboxProps {
    const KIND: &'static str = "octara.native.checkbox";
}

impl ControlProps for RadioProps {
    const KIND: &'static str = "octara.native.radio";
}

impl ControlProps for NativeButtonSpec {
    const KIND: &'static str = "octara.native.button";
}

impl ControlProps for NativeTextFieldSpec {
    const KIND: &'static str = "octara.native.text_field";
}
