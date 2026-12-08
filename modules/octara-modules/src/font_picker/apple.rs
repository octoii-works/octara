use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send, rc::Retained, runtime::ProtocolObject};
use objc2_foundation::{NSObject, NSObjectProtocol};
use octara::module::{CallTicket, ModuleCallCx, ModuleError};

use super::{FontSelection, Pick};
use crate::platform::completion::{self, Completion};

#[cfg(target_os = "ios")]
use objc2_ui_kit::{UIFontPickerViewController, UIFontPickerViewControllerConfiguration, UIFontPickerViewControllerDelegate};

#[cfg(target_os = "ios")]
define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OctaraModuleFontPickerDelegate"]
    #[ivars = Completion<Option<FontSelection>>]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl UIFontPickerViewControllerDelegate for Delegate {
        #[unsafe(method(fontPickerViewControllerDidCancel:))]
        fn cancel(&self, _: &UIFontPickerViewController) {
            self.ivars().finish(Ok(None));
        }

        #[unsafe(method(fontPickerViewControllerDidPickFont:))]
        fn select(&self, picker: &UIFontPickerViewController) {
            let value = picker.selectedFontDescriptor().map(|descriptor| FontSelection {
                // SAFETY: The descriptor came from a successful native font selection.
                postscript_name: unsafe { descriptor.postscriptName() }.to_string(),
            });
            self.ivars().finish(Ok(value));
        }
    }
);

#[cfg(target_os = "ios")]
pub(super) fn present(ticket: CallTicket, cx: &mut ModuleCallCx<'_>) -> Result<(), ModuleError> {
    let (mtm, presenter) = crate::platform::apple::presenter(cx)?;
    let (complete, receive) = Completion::channel();
    let delegate = mtm.alloc::<Delegate>().set_ivars(complete);
    // SAFETY: Initialize the retained delegate before giving UIKit its weak reference.
    let delegate: Retained<Delegate> = unsafe { msg_send![super(delegate), init] };
    let configuration = UIFontPickerViewControllerConfiguration::new(mtm);
    let controller = UIFontPickerViewController::initWithConfiguration(mtm.alloc(), &configuration);
    controller.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    let restore = crate::platform::apple::present(&presenter, controller.into_super(), delegate);
    completion::wait::<Pick>(cx, ticket, receive, restore)
}

#[cfg(target_os = "macos")]
use objc2_app_kit::{NSFont, NSFontManager, NSWindowDelegate};
#[cfg(target_os = "macos")]
use objc2_foundation::NSNotification;

#[cfg(target_os = "macos")]
struct Selection {
    complete: Completion<Option<FontSelection>>,
    original_font: Retained<NSFont>,
}

#[cfg(target_os = "macos")]
define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OctaraModuleAppKitFontPicker"]
    #[ivars = Selection]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl NSWindowDelegate for Delegate {
        #[unsafe(method(windowWillClose:))]
        fn close(&self, _: &NSNotification) {
            self.ivars().complete.finish(Ok(None));
        }
    }

    impl Delegate {
        #[unsafe(method(changeFont:))]
        fn select(&self, manager: &NSFontManager) {
            let font = manager.convertFont(&self.ivars().original_font);
            self.ivars().complete.finish(Ok(Some(FontSelection { postscript_name: font.fontName().to_string() })));
        }
    }
);

#[cfg(target_os = "macos")]
pub(super) fn present(ticket: CallTicket, cx: &mut ModuleCallCx<'_>) -> Result<(), ModuleError> {
    use crate::platform::lease::Restore;
    use objc2::{MainThreadMarker, sel};

    let mtm = MainThreadMarker::new().ok_or(ModuleError::Unavailable)?;
    let manager = NSFontManager::sharedFontManager(mtm);
    let panel = manager.fontPanel(true).ok_or(ModuleError::Unavailable)?;
    if panel.isVisible() {
        return Err(ModuleError::Busy);
    }
    let (complete, receive) = Completion::channel();
    let original_font = manager.selectedFont().unwrap_or_else(|| NSFont::systemFontOfSize(13.0));
    let delegate = mtm.alloc::<Delegate>().set_ivars(Selection { complete, original_font });
    // SAFETY: Hold the initialized delegate and target for the life of the picker.
    let delegate: Retained<Delegate> = unsafe { msg_send![super(delegate), init] };
    let old_target = manager.target();
    let old_action = manager.action();
    let old_delegate = panel.delegate();
    unsafe {
        manager.setTarget(Some(&delegate));
        manager.setAction(sel!(changeFont:));
        panel.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    }
    panel.orderFront(None);
    let restore = Restore::new(move || {
        // SAFETY: Restore the panel's previous weak targets before our delegate is dropped.
        unsafe {
            if manager.target().is_some_and(|target| Retained::as_ptr(&target) == Retained::as_ptr(&delegate).cast()) {
                manager.setTarget(old_target.as_deref());
                manager.setAction(old_action);
            }
            if panel.delegate().is_some_and(|current| Retained::as_ptr(&current) == Retained::as_ptr(&delegate).cast()) {
                panel.setDelegate(old_delegate.as_deref());
                panel.orderOut(None);
            }
        }
    });
    completion::wait::<Pick>(cx, ticket, receive, restore)
}
