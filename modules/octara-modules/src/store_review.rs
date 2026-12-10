//! Requests the platform's discretionary store-review prompt.

use std::any::Any;

use octara::module::{CallTicket, HostEffect, ModuleCall, ModuleCallCx, ModuleError, ModuleId, OctaraModule};

/// Asks StoreKit to consider showing a review prompt. Success means the
/// platform received the request. StoreKit decides whether it shows a prompt.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, HostEffect)]
#[octara_effect(module = "octara.store_review", method = "request", output = (), execution = "main")]
pub struct Request;

pub const ID: ModuleId = Request::MODULE;

struct Review;

pub fn module() -> impl OctaraModule {
    Review
}

impl OctaraModule for Review {
    fn id(&self) -> ModuleId {
        ID
    }

    fn call(&mut self, _: CallTicket, request: Box<dyn Any>, cx: &mut ModuleCallCx<'_>) {
        let result = cx.downcast::<Request>(request).and_then(|_| request_review(cx));
        let _ = cx.reply::<Request>(result);
    }
}

#[cfg(not(all(feature = "platform", target_os = "macos")))]
fn request_review(_: &ModuleCallCx<'_>) -> Result<(), ModuleError> {
    Err(ModuleError::Unavailable)
}

#[cfg(all(feature = "platform", target_os = "macos"))]
#[link(name = "StoreKit", kind = "framework")]
unsafe extern "C" {}

#[cfg(all(feature = "platform", target_os = "macos"))]
fn request_review(cx: &ModuleCallCx<'_>) -> Result<(), ModuleError> {
    use objc2::{MainThreadMarker, msg_send, runtime::AnyClass};
    use octara::module::RawNativeSurface;

    let _mtm = MainThreadMarker::new().ok_or(ModuleError::Unavailable)?;
    let Some(RawNativeSurface::AppKit { .. }) = cx.surface().and_then(|surface| surface.raw_native()) else {
        return Err(ModuleError::Unavailable);
    };
    let class = AnyClass::get(c"SKStoreReviewController").ok_or(ModuleError::Unavailable)?;
    // SAFETY: Request the public StoreKit prompt on the AppKit thread.
    let _: () = unsafe { msg_send![class, requestReview] };
    Ok(())
}
