//! Themed controls, layout surfaces, and interaction components for Octara.
//!
//! Constructors return fluent builders. Style the component root with
//! `Styled` and pass the builder directly into a view. Kit delegates behavior to
//! [octara_headless] and composes it with the current window theme.

#[cfg(test)]
extern crate self as octara_ui;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;

use octara::prelude::{ReadCx, RowSignal};

#[cfg(all(unix, feature = "devtools"))]
pub mod devtools;
mod glyphs;
#[cfg(feature = "svg")]
pub use octara_core::model::scene::paint::svg;

pub mod action;
pub mod data;
pub mod input;
pub mod nav;
pub mod overlay;
pub mod theme;

pub use octara_headless::{
    core::{
        close::close_button,
        collection::{Choice, Collection},
        control::Control,
        numeric::Range,
    },
    data::{
        split_pane::{Pane, SplitPaneOptions, SplitPaneState, SplitPaneValue},
        tree_view::TreeItem,
    },
    gesture::SwipeDirection,
    nav::tabs::{Activation, Orientation},
};

pub use action::{
    button::{Button, ButtonVariant, ControlSize, button},
    icon_button::{IconButton, icon_button},
    toggle_button::{ToggleButton, toggle_button},
};
pub use data::*;
pub use glyphs::{UiGlyph, UiGlyphSet};
pub use input::{
    checkbox::{Checkbox, checkbox},
    choices::{ListboxState, Select, SelectSearch, SelectSource, choice_row, select},
    forms::{FormRow, FormRowInfo, FormSection, RadioGroup, form_row, form_section, radio_group},
    range::{Slider, slider},
    search_field::{SearchField, search_field},
    secure_field::{SecureField, secure_field},
    switch::{Switch, switch},
    text_area::{TextArea, text_area},
    text_field::{TextField, text_field},
};
pub use nav::*;
pub use overlay::*;
pub use theme::{
    KitTheme, KitThemeKey,
    locale::{KitLocale, KitLocaleKey},
};

pub(crate) use action::button::TOUCH_TARGET;

fn row_value<T: 'static, U: Default>(row: RowSignal<T>, read: &mut ReadCx<'_>, project: impl FnOnce(&T) -> U) -> U {
    read.try_with(row, project).unwrap_or_default()
}
