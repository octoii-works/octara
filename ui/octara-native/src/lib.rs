//! Explicit native controls, platform modals, and window chrome for Octara.
//!
//! Modal builders use the matching host capability and render a themed fallback
//! on hosts that cannot present the requested native UI.

pub mod chrome;
pub mod containers;
pub mod controls;
mod interaction;
pub mod modals;
mod painted;

pub use chrome::{navigation_bar, tab_bar, titlebar_drag_area, titlebar_maximize_button, tracking_separator, window_toolbar};
pub use containers::{Popover, Sheet, popover, sheet};
pub use controls::{
    Button, ButtonRole, Checkbox, CheckboxValue, ColorWell, ColorWellStyle, NativeButtonStyle, NativeControlSize, PopupButton, Progress,
    Radio, SearchField, Segmented, Slider, Spinner, Stepper, Switch, TextField, button, checkbox, color_well, popup_button, progress,
    radio, search_field, secure_field, segmented, slider, spinner, stepper, switch, text_field,
};
pub use controls::{
    NativeList, NativeListAction, NativeListEvent, NativeListRow, NativeListSection, NativeListStyle, NativeRowAccessory, list,
};
pub use controls::{TextArea, text_area};
pub use modals::{
    Alert, ColorPicker, DatePicker, DatePickerStyle, MenuButton, PopupMenu, Select, alert, color_picker, context_menu, date_picker,
    menu_button, popup_menu, select,
};

pub use controls::{
    CalendarDay, CalendarSelectionMode, CalendarView, ControlGroup, Gauge, PickerView, calendar_view, control_group, gauge, picker_view,
};

pub use controls::{Tooltip, tooltip};

pub use chrome::{Accessory, tab_accessory, titlebar_accessory};
