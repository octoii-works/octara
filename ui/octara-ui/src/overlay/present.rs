//! Declarative overlay attachments for elements.

use super::{AlertDialog, Dialog, DialogState, Popover, PopoverState, Sheet, SheetEdge, alert_dialog, dialog, popover};
use octara::prelude::*;

/// Attaches an overlay controlled by the supplied open binding.
pub trait OverlayExt: Sized {
    /// Presents a centered sheet, adapting to the bottom edge in compact windows or touch mode.
    fn sheet(self, open: Binding<bool>, configure: impl FnOnce(Dialog) -> Dialog + 'static) -> Self;

    /// Presents a sheet at the specified window edge.
    fn edge_sheet(self, open: Binding<bool>, edge: SheetEdge, configure: impl FnOnce(Sheet) -> Sheet + 'static) -> Self;

    /// Presents a compact alert.
    fn alert(self, open: Binding<bool>, configure: impl FnOnce(AlertDialog) -> AlertDialog + 'static) -> Self;

    /// Uses this element as the anchor and toggle for a popover.
    fn popover(self, open: Binding<bool>, configure: impl FnOnce(Popover) -> Popover + 'static) -> Self;
}

impl OverlayExt for El {
    fn sheet(self, open: Binding<bool>, configure: impl FnOnce(Dialog) -> Dialog + 'static) -> Self {
        self.child(configure(dialog(DialogState::controlled(open)).adaptive_sheet(true)))
    }

    fn edge_sheet(self, open: Binding<bool>, edge: SheetEdge, configure: impl FnOnce(Sheet) -> Sheet + 'static) -> Self {
        self.child(scoped(move |build| configure(Sheet::attached(build, open, edge))))
    }

    fn alert(self, open: Binding<bool>, configure: impl FnOnce(AlertDialog) -> AlertDialog + 'static) -> Self {
        self.child(configure(alert_dialog(DialogState::controlled(open))))
    }

    fn popover(self, open: Binding<bool>, configure: impl FnOnce(Popover) -> Popover + 'static) -> Self {
        configure(popover(PopoverState::controlled(open))).attached(self)
    }
}
