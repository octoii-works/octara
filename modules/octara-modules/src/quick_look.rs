//! System Quick Look previews for authorized local files.

use octara::module::{CallTicket, ModuleCall, ModuleCallCx, ModuleError, ModuleId, OctaraModule};
use std::{any::Any, path::PathBuf};

#[cfg(all(feature = "platform", any(target_os = "macos", target_os = "ios")))]
#[path = "quick_look/apple.rs"]
mod apple;

pub const ID: ModuleId = ModuleId("octara.quick_look");

/// Previews a local file until the user dismisses it or the scope is retired.
pub struct Preview {
    pub path: PathBuf,
}

impl ModuleCall for Preview {
    const MODULE: ModuleId = ID;
    const METHOD: &'static str = "preview";
    const SENSITIVE: bool = true;
    type Output = ();
}

struct QuickLook;

pub fn module() -> impl OctaraModule {
    QuickLook
}

impl OctaraModule for QuickLook {
    fn id(&self) -> ModuleId {
        ID
    }

    fn call(&mut self, ticket: CallTicket, request: Box<dyn Any>, cx: &mut ModuleCallCx<'_>) {
        let result = cx.downcast::<Preview>(request).and_then(|request| present(ticket, cx, request));
        if let Err(error) = result {
            let _ = cx.reply_erased(Err(error));
        }
    }
}

fn present(_ticket: CallTicket, cx: &mut ModuleCallCx<'_>, request: Preview) -> Result<(), ModuleError> {
    if !request.path.is_absolute() {
        return Err(ModuleError::InvalidArgs("Quick Look requires an absolute file path".into()));
    }
    match cx.host_kind() {
        #[cfg(all(feature = "platform", target_os = "ios"))]
        octara::module::HostSurfaceKind::Ios => apple::present(_ticket, cx, &request.path),
        #[cfg(all(feature = "platform", target_os = "macos"))]
        octara::module::HostSurfaceKind::MacOs => apple::present(_ticket, cx, &request.path),
        _ => Err(ModuleError::Unavailable),
    }
}
