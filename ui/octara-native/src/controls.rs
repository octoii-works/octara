//! Explicit inline native controls.

mod advanced;
mod button;
mod calendar_view;
mod checkbox;
mod color_well;
pub(crate) mod common;
mod indicators;
mod list;
mod popup_button;
mod radio;
mod search_field;
mod segmented;
mod slider;
mod stepper;
mod switch;
mod text_area;
mod text_field;
mod tooltip;

pub use advanced::{ControlGroup, Gauge, PickerView, control_group, gauge, picker_view};
pub(crate) use button::size_scale;
pub use button::{Button, ButtonRole, NativeButtonStyle, NativeControlSize, button};
pub use calendar_view::{CalendarDay, CalendarSelectionMode, CalendarView, calendar_view};
pub use checkbox::{Checkbox, CheckboxValue, checkbox};
pub use color_well::{ColorWell, ColorWellStyle, color_well};
pub use indicators::{Progress, Spinner, progress, spinner};
pub use list::{
    NativeList, NativeListAction, NativeListEvent, NativeListRow, NativeListSection, NativeListStyle, NativeRowAccessory, list,
};
pub use popup_button::{PopupButton, popup_button};
pub use radio::{Radio, radio};
pub use search_field::{SearchField, search_field};
pub use segmented::{Segmented, segmented};
pub use slider::{Slider, slider};
pub use stepper::{Stepper, stepper};
pub use switch::{Switch, switch};
pub use text_area::{TextArea, text_area};
pub use text_field::{TextField, secure_field, text_field};
pub use tooltip::{Tooltip, tooltip};
