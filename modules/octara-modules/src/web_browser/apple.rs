use std::ptr::null_mut;

use block2::RcBlock;
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::{Allocated, Retained},
    runtime::{AnyClass, AnyObject, Bool},
};
use objc2_foundation::{NSError, NSObject, NSString, NSURL};
use octara::module::{CallTicket, ModuleCallCx, ModuleError, RawNativeSurface};

use super::Authenticate;
use crate::platform::{
    completion::{self, Completion},
    lease::Restore,
};

#[link(name = "AuthenticationServices", kind = "framework")]
unsafe extern "C" {}

#[cfg(target_os = "ios")]
#[link(name = "SafariServices", kind = "framework")]
unsafe extern "C" {}

fn ns_url(url: &url::Url) -> Result<Retained<NSURL>, ModuleError> {
    NSURL::URLWithString(&NSString::from_str(url.as_str())).ok_or_else(|| ModuleError::InvalidArgs("invalid web URL".into()))
}

#[cfg(target_os = "macos")]
pub(super) fn open_external(cx: &mut ModuleCallCx<'_>, url: &url::Url) -> Result<(), ModuleError> {
    let url = ns_url(url)?;
    if !objc2_app_kit::NSWorkspace::sharedWorkspace().openURL(&url) {
        return Err(ModuleError::Unavailable);
    }
    cx.reply::<super::Open>(Ok(super::OpenOutcome::Opened))
}

#[cfg(target_os = "ios")]
define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OctaraModuleSafariDelegate"]
    #[ivars = Completion<super::OpenOutcome>]
    struct SafariDelegate;

    impl SafariDelegate {
        #[unsafe(method(safariViewControllerDidFinish:))]
        fn finished(&self, _: &objc2_ui_kit::UIViewController) {
            self.ivars().finish(Ok(super::OpenOutcome::Dismissed));
        }
    }
);

#[cfg(target_os = "ios")]
pub(super) fn open(ticket: CallTicket, cx: &mut ModuleCallCx<'_>, url: &url::Url) -> Result<(), ModuleError> {
    let (mtm, presenter) = crate::platform::apple::presenter(cx)?;
    let class = AnyClass::get(c"SFSafariViewController").ok_or(ModuleError::Unavailable)?;
    let url = ns_url(url)?;
    let (complete, receive) = Completion::channel();
    let delegate = mtm.alloc::<SafariDelegate>().set_ivars(complete);
    // SAFETY: The available SafariServices class is a UIKit view controller.
    // It weakly references the delegate, which the request guard holds.
    let (controller, delegate): (Retained<objc2_ui_kit::UIViewController>, Retained<SafariDelegate>) = unsafe {
        let delegate: Retained<SafariDelegate> = msg_send![super(delegate), init];
        let allocated: Allocated<objc2_ui_kit::UIViewController> = msg_send![class, alloc];
        let controller: Retained<objc2_ui_kit::UIViewController> = msg_send![allocated, initWithURL: &*url];
        let _: () = msg_send![&*controller, setDelegate: &*delegate];
        (controller, delegate)
    };
    let restore = crate::platform::apple::present(&presenter, controller, delegate);
    completion::wait::<super::Open>(cx, ticket, receive, restore)
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OctaraModuleWebAuthenticationAnchor"]
    #[ivars = Retained<AnyObject>]
    struct Anchor;

    impl Anchor {
        #[unsafe(method_id(presentationAnchorForWebAuthenticationSession:))]
        fn presentation_anchor(&self, _: &AnyObject) -> Retained<AnyObject> {
            self.ivars().clone()
        }
    }
);

fn anchor(cx: &ModuleCallCx<'_>) -> Result<Retained<AnyObject>, ModuleError> {
    match cx.surface().and_then(|surface| surface.raw_native()) {
        #[cfg(target_os = "macos")]
        Some(RawNativeSurface::AppKit { ns_window, .. }) => {
            // SAFETY: The live NSWindow is retained here on the AppKit thread.
            unsafe { Retained::retain(ns_window.cast::<AnyObject>().as_ptr()) }.ok_or(ModuleError::Unavailable)
        }
        #[cfg(target_os = "ios")]
        Some(RawNativeSurface::UiKit { ui_view_controller, .. }) => {
            // SAFETY: The host lends its controller on the UIKit thread.
            let controller: &objc2_ui_kit::UIViewController = unsafe { ui_view_controller.cast().as_ref() };
            controller.view().and_then(|view| view.window()).map(Into::into).ok_or(ModuleError::Unavailable)
        }
        _ => Err(ModuleError::Unavailable),
    }
}

pub(super) fn authenticate(
    ticket: CallTicket,
    cx: &mut ModuleCallCx<'_>,
    url: &url::Url,
    request: Authenticate,
) -> Result<(), ModuleError> {
    let mtm = MainThreadMarker::new().ok_or(ModuleError::Unavailable)?;
    let class = AnyClass::get(c"ASWebAuthenticationSession").ok_or(ModuleError::Unavailable)?;
    let anchor = mtm.alloc::<Anchor>().set_ivars(anchor(cx)?);
    let url = ns_url(url)?;
    let scheme = NSString::from_str(&request.callback_scheme);
    let (completion, receive) = Completion::channel();
    let callback = RcBlock::new(move |url: *mut NSURL, error: *mut NSError| {
        // SAFETY: AuthenticationServices lends these optional objects for the callback.
        let result = match (unsafe { url.as_ref() }, unsafe { error.as_ref() }) {
            (Some(url), None) if url.scheme().is_some_and(|scheme| scheme.to_string().eq_ignore_ascii_case(&request.callback_scheme)) => {
                url.absoluteString()
                    .map(|value| value.to_string())
                    .ok_or_else(|| ModuleError::Failed("invalid authentication callback".into()))
            }
            (None, Some(error)) if error.code() == 1 => Err(ModuleError::Cancelled),
            _ => Err(ModuleError::Failed("web authentication failed".into())),
        };
        completion.finish(result);
    });
    // SAFETY: The supported system class copies the completion handler and
    // uses the live window returned by the retained presentation provider.
    let (session, anchor) = unsafe {
        let anchor: Retained<Anchor> = msg_send![super(anchor), init];
        let session: Allocated<AnyObject> = msg_send![class, alloc];
        let session: Retained<AnyObject> =
            msg_send![session, initWithURL: &*url, callbackURLScheme: &*scheme, completionHandler: RcBlock::as_ptr(&callback)];
        let _: () = msg_send![&*session, setPresentationContextProvider: &*anchor];
        let _: () = msg_send![&*session, setPrefersEphemeralWebBrowserSession: Bool::new(request.ephemeral)];
        let started: Bool = msg_send![&*session, start];
        if !started.as_bool() {
            return Err(ModuleError::Unavailable);
        }
        (session, anchor)
    };
    let restore = Restore::new(move || {
        // SAFETY: Cancellation and presentation-context removal run on the owning thread.
        unsafe {
            let _: () = msg_send![&*session, cancel];
            let _: () = msg_send![&*session, setPresentationContextProvider: null_mut::<AnyObject>()];
        }
        drop(anchor);
    });
    completion::wait::<Authenticate>(cx, ticket, receive, restore)
}
