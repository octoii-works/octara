use std::path::Path;

use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send, rc::Retained};
use objc2_foundation::{NSObjectProtocol, NSString, NSURL};
use octara::module::{CallTicket, ModuleCallCx, ModuleError};

use super::Preview;
use crate::platform::completion::{self, Completion};

struct Item {
    url: Retained<NSURL>,
    complete: Completion<()>,
}

fn item(path: &Path) -> Result<(Item, futures_channel::oneshot::Receiver<Result<(), ModuleError>>), ModuleError> {
    let path = path.to_str().ok_or_else(|| ModuleError::InvalidArgs("the file path is not valid Unicode".into()))?;
    if path.contains('\0') {
        return Err(ModuleError::InvalidArgs("the file path contains a NUL".into()));
    }
    let url = NSURL::fileURLWithPath(&NSString::from_str(path));
    let (complete, receive) = Completion::channel();
    Ok((Item { url, complete }, receive))
}

#[cfg(target_os = "ios")]
#[link(name = "QuickLook", kind = "framework")]
unsafe extern "C" {}

#[cfg(target_os = "ios")]
define_class!(
    #[unsafe(super(objc2_foundation::NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OctaraModuleUIKitQuickLook"]
    #[ivars = Item]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    impl Delegate {
        #[unsafe(method(numberOfPreviewItemsInPreviewController:))]
        fn count(&self, _: &objc2_ui_kit::UIViewController) -> isize { 1 }

        #[unsafe(method_id(previewController:previewItemAtIndex:))]
        fn item(&self, _: &objc2_ui_kit::UIViewController, index: isize) -> Option<Retained<NSURL>> {
            (index == 0).then(|| self.ivars().url.clone())
        }

        #[unsafe(method(previewControllerDidDismiss:))]
        fn close(&self, _: &objc2_ui_kit::UIViewController) {
            self.ivars().complete.finish(Ok(()));
        }
    }
);

#[cfg(target_os = "ios")]
pub(super) fn present(ticket: CallTicket, cx: &mut ModuleCallCx<'_>, path: &Path) -> Result<(), ModuleError> {
    use objc2::{
        rc::Allocated,
        runtime::{AnyClass, Bool},
    };
    use objc2_ui_kit::UIViewController;

    let (mtm, presenter) = crate::platform::apple::presenter(cx)?;
    let class = AnyClass::get(c"QLPreviewController").ok_or(ModuleError::Unavailable)?;
    let (item, receive) = item(path)?;
    // SAFETY: NSURL conforms to QLPreviewItem in the QuickLook framework.
    let supported: Bool = unsafe { msg_send![class, canPreviewItem: &*item.url] };
    if !supported.as_bool() {
        return Err(ModuleError::InvalidArgs("Quick Look cannot preview this file".into()));
    }
    let delegate = mtm.alloc::<Delegate>().set_ivars(item);
    // SAFETY: QLPreviewController is a UIKit view controller. Both weak
    // references remain live until the request's dismissal guard drops.
    let (controller, delegate) = unsafe {
        let delegate: Retained<Delegate> = msg_send![super(delegate), init];
        let allocated: Allocated<UIViewController> = msg_send![class, alloc];
        let controller: Retained<UIViewController> = msg_send![allocated, init];
        let _: () = msg_send![&*controller, setDataSource: &*delegate];
        let _: () = msg_send![&*controller, setDelegate: &*delegate];
        (controller, delegate)
    };
    let restore = crate::platform::apple::present(&presenter, controller, delegate);
    completion::wait::<Preview>(cx, ticket, receive, restore)
}

#[cfg(target_os = "macos")]
use objc2::{MainThreadMarker, runtime::ProtocolObject};
#[cfg(target_os = "macos")]
use objc2_app_kit::{NSResponder, NSWindow, NSWindowDelegate};
#[cfg(target_os = "macos")]
use objc2_foundation::NSNotification;
#[cfg(target_os = "macos")]
use objc2_quick_look_ui::{QLPreviewItem, QLPreviewPanel, QLPreviewPanelDataSource};

#[cfg(target_os = "macos")]
define_class!(
    #[unsafe(super(NSResponder, objc2_foundation::NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OctaraModuleAppKitQuickLook"]
    #[ivars = Item]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl NSWindowDelegate for Delegate {
        #[unsafe(method(windowWillClose:))]
        fn close(&self, _: &NSNotification) {
            self.ivars().complete.finish(Ok(()));
        }
    }

    unsafe impl QLPreviewPanelDataSource for Delegate {
        #[unsafe(method(numberOfPreviewItemsInPreviewPanel:))]
        fn count(&self, _: Option<&QLPreviewPanel>) -> isize { 1 }

        #[unsafe(method_id(previewPanel:previewItemAtIndex:))]
        fn item(&self, _: Option<&QLPreviewPanel>, index: isize) -> Option<Retained<ProtocolObject<dyn QLPreviewItem>>> {
            (index == 0).then(|| ProtocolObject::from_retained(self.ivars().url.clone()))
        }
    }

    impl Delegate {
        #[unsafe(method(acceptsPreviewPanelControl:))]
        fn accepts(&self, _: &QLPreviewPanel) -> bool { true }

        #[unsafe(method(beginPreviewPanelControl:))]
        fn begin(&self, panel: &QLPreviewPanel) {
            // SAFETY: Quick Look called this responder to take ownership of the panel.
            unsafe {
                panel.setDataSource(Some(ProtocolObject::from_ref(self)));
                panel.setDelegate(Some(self));
                panel.reloadData();
            }
        }

        #[unsafe(method(endPreviewPanelControl:))]
        fn end(&self, panel: &QLPreviewPanel) {
            // SAFETY: Clear only the data that belongs to this responder's session.
            unsafe {
                panel.setDataSource(None);
                panel.setDelegate(None);
            }
            self.ivars().complete.finish(Ok(()));
        }
    }
);

#[cfg(target_os = "macos")]
pub(super) fn present(ticket: CallTicket, cx: &mut ModuleCallCx<'_>, path: &Path) -> Result<(), ModuleError> {
    use crate::platform::lease::Restore;
    use octara::module::RawNativeSurface;

    let mtm = MainThreadMarker::new().ok_or(ModuleError::Unavailable)?;
    let Some(RawNativeSurface::AppKit { ns_window, .. }) = cx.surface().and_then(|surface| surface.raw_native()) else {
        return Err(ModuleError::Unavailable);
    };
    // SAFETY: The AppKit host lends a live NSWindow for this main-thread call.
    let window = unsafe { Retained::retain(ns_window.cast::<NSWindow>().as_ptr()) }.ok_or(ModuleError::Unavailable)?;
    if !window.isKeyWindow() {
        return Err(ModuleError::ActivationRequired);
    }
    let panel = unsafe { QLPreviewPanel::sharedPreviewPanel(mtm) }.ok_or(ModuleError::Unavailable)?;
    if panel.isVisible() {
        return Err(ModuleError::Busy);
    }
    let (item, receive) = item(path)?;
    let delegate = mtm.alloc::<Delegate>().set_ivars(item);
    // SAFETY: Insert our responder after the live window, without losing the rest
    // of its chain. Quick Look asks this responder if it can control the panel.
    let (delegate, next) = unsafe {
        let delegate: Retained<Delegate> = msg_send![super(delegate), init];
        let next = window.nextResponder();
        delegate.setNextResponder(next.as_deref());
        window.setNextResponder(Some(&delegate));
        panel.updateController();
        (delegate, next)
    };
    let owns = |panel: &QLPreviewPanel, delegate: &Retained<Delegate>| {
        unsafe { panel.currentController() }.is_some_and(|current| Retained::as_ptr(&current) == Retained::as_ptr(delegate).cast())
    };
    let ready = owns(&panel, &delegate);
    if ready {
        panel.makeKeyAndOrderFront(None);
    }
    let restore = Restore::new(move || {
        if owns(&panel, &delegate) {
            panel.orderOut(None);
        }
        // SAFETY: Replace the responder only if our insertion is still present.
        unsafe {
            if window.nextResponder().is_some_and(|current| Retained::as_ptr(&current) == Retained::as_ptr(&delegate).cast()) {
                window.setNextResponder(next.as_deref());
            }
            delegate.setNextResponder(None);
            panel.updateController();
        }
    });
    if !ready {
        return Err(ModuleError::Busy);
    }
    completion::wait::<Preview>(cx, ticket, receive, restore)
}
