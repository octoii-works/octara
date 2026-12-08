//! Retains a native startup cover until the surface finishes its first GPU frame.

use octara::module::{ModuleCall, ModuleId};

pub const ID: ModuleId = ModuleId("octara.splash_screen");

/// Keeps the startup cover present until this window finishes its first submitted GPU frame.
/// The request completes immediately for a window that already presented.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HoldUntilFirstFrame;

impl ModuleCall for HoldUntilFirstFrame {
    const MODULE: ModuleId = ID;
    const METHOD: &'static str = "hold_until_first_frame";
    type Output = ();
}

#[cfg(all(feature = "platform", any(target_os = "ios", target_os = "android")))]
mod native;
#[cfg(all(feature = "platform", any(target_os = "ios", target_os = "android")))]
pub use native::module;

#[cfg(not(all(feature = "platform", any(target_os = "ios", target_os = "android"))))]
pub use unsupported::module;

#[cfg(not(all(feature = "platform", any(target_os = "ios", target_os = "android"))))]
mod unsupported {
    use super::{HoldUntilFirstFrame, ID};
    use octara::module::{CallTicket, ModuleCallCx, ModuleError, ModuleId, OctaraModule};
    use std::any::Any;

    struct Splash;

    pub fn module() -> impl OctaraModule {
        Splash
    }

    impl OctaraModule for Splash {
        fn id(&self) -> ModuleId {
            ID
        }

        fn call(&mut self, _: CallTicket, request: Box<dyn Any>, cx: &mut ModuleCallCx<'_>) {
            let result = cx.downcast::<HoldUntilFirstFrame>(request).and(Err(ModuleError::Unavailable));
            let _ = cx.reply::<HoldUntilFirstFrame>(result);
        }
    }
}
