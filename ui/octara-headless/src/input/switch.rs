//! Boolean switch behavior.

use super::checkbox::checkable;
use crate::core::control::Control;
use octara::prelude::*;

#[derive(Clone, Copy)]
pub struct SwitchState {
    value: Binding<bool>,
}

impl SwitchState {
    pub fn new(build: &mut BuildCx<'_>, value: impl Into<Control<bool>>) -> Self {
        Self::controlled(value.into().bind(build))
    }

    /// Uses an existing binding directly.
    pub fn controlled(value: Binding<bool>) -> Self {
        Self { value }
    }

    pub fn switch<C>(self, element: El<C>) -> El<C> {
        checkable(element.switch_style(), self.value, SemanticRole::Toggle)
    }
}
