use std::path::Path;

use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained, runtime::ProtocolObject};
use objc2_app_kit::{NSResponder, NSWindow, NSWindowDelegate};
use objc2_foundation::{NSNotification, NSObject, NSObjectProtocol, NSString, NSURL};
use objc2_quick_look_ui::{QLPreviewItem, QLPreviewPanel, QLPreviewPanelDataSource};
use octara::module::{CallTicket, ModuleCallCx, ModuleError, RawNativeSurface};

use super::Preview;
use crate::platform::{
    completion::{self, Completion},
    lease::Restore,
};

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

define_class!(
    #[unsafe(super(NSResponder, NSObject))]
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

pub(super) fn present(ticket: CallTicket, cx: &mut ModuleCallCx<'_>, path: &Path) -> Result<(), ModuleError> {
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
