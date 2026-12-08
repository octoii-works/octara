//! Explicit native menus, confirmations, and pickers.

mod alert;
mod color_picker;
mod date_picker;
mod menu;
mod picker;
mod select;

use octara::prelude::*;

pub use alert::{Alert, alert};
pub(crate) use color_picker::commit as commit_color;
pub use color_picker::{ColorPicker, color_picker};
pub use date_picker::{DatePicker, DatePickerStyle, date_picker};
pub(crate) use menu::{MenuAction, action_label, attach as attach_menu, attach_with_action};
pub use menu::{MenuButton, PopupMenu, context_menu, menu_button, popup_menu};
pub use select::{Select, select};

#[derive(Clone, Copy)]
pub(crate) struct Route {
    capabilities: ReadSignal<HostCapabilities>,
    supported: fn(HostCapabilities) -> bool,
}

impl Route {
    pub(crate) fn new(build: &BuildCx<'_>, supported: fn(HostCapabilities) -> bool) -> Self {
        Self { capabilities: build.env().host_capabilities, supported }
    }

    pub(crate) fn native(self, read: &mut ReadCx<'_>) -> bool {
        (self.supported)(read.get(self.capabilities))
    }

    pub(crate) fn look(self, read: &mut ReadCx<'_>) -> PlatformLook {
        read.get(self.capabilities).look
    }
}

fn below(rect: Rect) -> Point {
    Point::new(rect.x, rect.bottom())
}

/// Keeps one native request in sync with a controlled open state.
fn watch_modal<T: 'static>(
    build: &mut BuildCx<'_>,
    ready: impl Fn(&mut ReadCx<'_>) -> bool + Copy + 'static,
    request: impl Fn(&mut WriteCx<'_>) -> Option<(ModalRequest, T)> + 'static,
    finish: impl Fn(&mut WriteCx<'_>, ModalResult, T) + Clone + 'static,
) {
    let pending = build.signal(None);
    build.watch(ready, move |write, &ready_now, _| {
        if !ready_now {
            if let Some(id) = write.get(pending) {
                write.set(pending, None);
                write.dismiss_modal(id);
            }
            return;
        }

        if let Some((request, snapshot)) = request(write) {
            let finish = finish.clone();
            let id = write.present_modal(request, move |write, result| {
                write.set(pending, None);
                if write.read(ready) {
                    finish(write, result, snapshot);
                }
            });
            write.set(pending, id);
        }
    });
}
