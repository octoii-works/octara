//! Native font selection on macOS and iOS.

use octara::module::{CallTicket, ModuleCall, ModuleCallCx, ModuleError, ModuleId, OctaraModule};
use std::any::Any;

#[cfg(all(feature = "platform", any(target_os = "ios", target_os = "macos")))]
#[path = "font_picker/apple.rs"]
mod apple;

pub const ID: ModuleId = ModuleId("octara.font_picker");

/// Presents the native font picker. Dismissing the picker returns `None`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pick;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FontSelection {
    pub postscript_name: String,
}

impl ModuleCall for Pick {
    const MODULE: ModuleId = ID;
    const METHOD: &'static str = "pick";
    type Output = Option<FontSelection>;
}

struct Picker;

pub fn module() -> impl OctaraModule {
    Picker
}

impl OctaraModule for Picker {
    fn id(&self) -> ModuleId {
        ID
    }

    fn call(&mut self, ticket: CallTicket, request: Box<dyn Any>, cx: &mut ModuleCallCx<'_>) {
        let result = cx.downcast::<Pick>(request).and_then(|_| present(ticket, cx));
        if let Err(error) = result {
            let _ = cx.reply_erased(Err(error));
        }
    }
}

fn present(_ticket: CallTicket, cx: &mut ModuleCallCx<'_>) -> Result<(), ModuleError> {
    match cx.host_kind() {
        #[cfg(all(feature = "platform", target_os = "ios"))]
        octara::module::HostSurfaceKind::Ios => apple::present(_ticket, cx),
        #[cfg(all(feature = "platform", target_os = "macos"))]
        octara::module::HostSurfaceKind::MacOs => apple::present(_ticket, cx),
        _ => Err(ModuleError::Unavailable),
    }
}
