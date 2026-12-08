//! Layout and background helpers for platform window chrome.

mod accessory;
pub use accessory::{Accessory, tab_accessory, titlebar_accessory};

use octara::model::scene::style::Display;
use octara::prelude::*;

/// Reserves the native caption band and lets unclaimed presses drag the window.
/// Mount this as the first child of a column that begins at the window's top edge.
pub fn titlebar_drag_area(build: &BuildCx<'_>) -> El {
    let chrome = build.window_chrome();
    hstack().fill_width().shrink(0.0).window_drag_region(true).style_with(move |read, style| {
        let chrome = read.get(chrome);
        let height = chrome.titlebar_height.max(chrome.traffic_light_rect.map_or(0.0, |lights| lights.bottom()));
        if height > 0.0 { style.height(height) } else { style.display(Display::None) }
    })
}

/// Wires the custom maximize or restore button to the window host.
pub fn titlebar_maximize_button<C>(control: El<C>) -> El<C> {
    control.window_maximize_region(true).on_tap(|write| write.toggle_maximize_window())
}

/// Declares the items displayed in a native window toolbar.
pub fn window_toolbar(items: impl IntoIterator<Item = ToolbarItem>) -> WindowToolbar {
    WindowToolbar::new(items)
}

/// Tracks a visible horizontal Kit split pane's divider in the native toolbar.
pub fn tracking_separator(
    id: impl Into<String>,
    state: octara_headless::data::split_pane::SplitPaneState,
    read: &mut ReadCx<'_>,
) -> Option<ToolbarItem> {
    state.horizontal_divider_center(read).map(|position| ToolbarItem::TrackingSeparator { id: id.into(), position })
}

/// Declares the title and actions in a window's native navigation bar.
pub fn navigation_bar(title: impl Into<String>) -> NavigationBar {
    NavigationBar { title: title.into(), ..Default::default() }
}

/// Declares the native tab items and the application-selected tab.
pub fn tab_bar(items: impl IntoIterator<Item = TabBarItem>, selected: Option<String>) -> TabBar {
    TabBar { items: items.into_iter().collect(), selected }
}
