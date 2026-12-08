//! Native window capture controls and UIKit screenshot notifications.
//!
//! Capture exclusion only covers capture APIs that respect the OS flag. In
//! particular, newer macOS capture APIs can ignore a window's sharing policy.

use std::any::Any;

#[cfg(all(feature = "platform", any(target_os = "macos", target_os = "ios", target_os = "android", target_os = "windows")))]
use octara::module::HostSurfaceKind;
use octara::module::{CallTicket, ModuleCall, ModuleCallCx, ModuleError, ModuleEvent, ModuleId, OctaraModule};

use crate::platform::lease::{Leases, Restore};

pub const ID: ModuleId = ModuleId("octara.screen_capture");

/// Excludes this window from supported capture APIs for the life of the
/// pending ticket. Cancellation restores the window's previous policy.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Protect;

impl ModuleCall for Protect {
    const MODULE: ModuleId = ID;
    const METHOD: &'static str = "protect";
    type Output = ();
}

/// The system reports a screenshot without image data.
/// On Android, the app must declare the `android.permission.DETECT_SCREEN_CAPTURE` permission.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScreenshotTaken;

impl ModuleEvent for ScreenshotTaken {
    const MODULE: ModuleId = ID;
    const EVENT: &'static str = "screenshot_taken";
}

pub fn module() -> impl OctaraModule {
    ScreenCapture { leases: Leases::default(), observer: None }
}

struct ScreenCapture {
    leases: Leases,
    observer: Option<Restore>,
}

impl OctaraModule for ScreenCapture {
    fn id(&self) -> ModuleId {
        ID
    }

    #[cfg(all(feature = "platform", target_os = "ios"))]
    fn install(&mut self, cx: &mut octara::module::ModuleInstallCx<'_>) -> Result<(), ModuleError> {
        if cx.host_kind() == HostSurfaceKind::Ios {
            self.observer = Some(observe(cx.dispatcher()));
        }
        Ok(())
    }

    fn call(&mut self, ticket: CallTicket, request: Box<dyn Any>, cx: &mut ModuleCallCx<'_>) {
        let result = cx.downcast::<Protect>(request).and_then(|_| {
            let window = cx.window().ok_or(ModuleError::Unavailable)?;
            self.leases.hold(ticket, Some(window), || acquire(cx))
        });
        if let Err(error) = result {
            let _ = cx.reply_erased(Err(error));
        }
    }

    #[cfg(all(feature = "platform", target_os = "android"))]
    fn on_lifecycle(&mut self, event: &octara::module::HostLifecycleEvent, cx: &mut octara::module::ModuleLifecycleCx<'_>) {
        if matches!(event, octara::module::HostLifecycleEvent::ScreenshotTaken) {
            let _ = cx.dispatcher().emit(ScreenshotTaken);
        }
    }

    fn cancel(&mut self, ticket: CallTicket) {
        self.leases.release(ticket);
    }

    fn shutdown(&mut self) {
        self.observer.take();
        self.leases = Leases::default();
    }
}

fn acquire(cx: &ModuleCallCx<'_>) -> Result<Restore, ModuleError> {
    match cx.host_kind() {
        #[cfg(all(feature = "platform", target_os = "macos"))]
        HostSurfaceKind::MacOs => macos(cx),
        #[cfg(all(feature = "platform", target_os = "android"))]
        HostSurfaceKind::Android => crate::platform::android::hold(cx, "octaraModuleProtectCapture", Some(0x2000)),
        #[cfg(all(feature = "platform", target_os = "windows"))]
        HostSurfaceKind::Windows => windows(cx),
        _ => Err(ModuleError::Unavailable),
    }
}

#[cfg(all(feature = "platform", target_os = "macos"))]
fn macos(cx: &ModuleCallCx<'_>) -> Result<Restore, ModuleError> {
    use objc2::rc::Retained;
    use objc2_app_kit::{NSWindow, NSWindowSharingType};
    use octara::module::RawNativeSurface;

    let Some(RawNativeSurface::AppKit { ns_window, .. }) = cx.surface().and_then(|surface| surface.raw_native()) else {
        return Err(ModuleError::Unavailable);
    };
    let _mtm = objc2::MainThreadMarker::new().ok_or(ModuleError::Unavailable)?;
    // SAFETY: The AppKit host lends a live NSWindow on its owning thread.
    let window = unsafe { Retained::retain(ns_window.cast::<NSWindow>().as_ptr()) }.ok_or(ModuleError::Unavailable)?;
    let previous = window.sharingType();
    window.setSharingType(NSWindowSharingType::None);
    Ok(Restore::new(move || window.setSharingType(previous)))
}

#[cfg(all(feature = "platform", target_os = "windows"))]
fn windows(cx: &ModuleCallCx<'_>) -> Result<Restore, ModuleError> {
    use octara::module::RawNativeSurface;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetPropW, GetWindowDisplayAffinity, RemovePropW, SetPropW, SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE,
    };

    let Some(RawNativeSurface::Win32 { hwnd, .. }) = cx.surface().and_then(|surface| surface.raw_native()) else {
        return Err(ModuleError::Unavailable);
    };
    let hwnd = hwnd.as_ptr();
    let property: Vec<_> = "Octara.ScreenCapture.Lease\0".encode_utf16().collect();
    let token = Box::new(0_u8);
    let identity = std::ptr::from_ref(&*token).cast_mut().cast();
    let mut previous = 0;
    // SAFETY: The handle identifies the caller's live top-level Win32 window.
    unsafe {
        if GetWindowDisplayAffinity(hwnd, &mut previous) == 0 || SetPropW(hwnd, property.as_ptr(), identity) == 0 {
            return Err(ModuleError::Unavailable);
        }
        if SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) == 0 {
            RemovePropW(hwnd, property.as_ptr());
            return Err(ModuleError::Unavailable);
        }
    }
    Ok(Restore::new(move || {
        // SAFETY: The marker excludes a destroyed or recycled HWND.
        unsafe {
            if GetPropW(hwnd, property.as_ptr()) == identity {
                SetWindowDisplayAffinity(hwnd, previous);
                RemovePropW(hwnd, property.as_ptr());
            }
        }
        drop(token);
    }))
}

#[cfg(all(feature = "platform", target_os = "ios"))]
fn observe(dispatcher: octara::module::ModuleDispatcher) -> Restore {
    use block2::RcBlock;
    use objc2_foundation::{NSNotification, NSNotificationCenter};
    use objc2_ui_kit::UIApplicationUserDidTakeScreenshotNotification;
    use std::ptr::NonNull;

    let center = NSNotificationCenter::defaultCenter();
    let block = RcBlock::new(move |_: NonNull<NSNotification>| {
        let _ = dispatcher.emit(ScreenshotTaken);
    });
    // SAFETY: The notification center copies the block until removal.
    let observer = unsafe {
        center.addObserverForName_object_queue_usingBlock(Some(UIApplicationUserDidTakeScreenshotNotification), None, None, &block)
    };
    let observer: objc2::rc::Retained<objc2::runtime::AnyObject> = observer.into();
    Restore::new(move || unsafe { center.removeObserver(&observer) })
}
