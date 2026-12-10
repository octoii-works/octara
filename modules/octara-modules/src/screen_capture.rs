//! Native window capture controls.
//!
//! Capture exclusion only covers capture APIs that respect the OS flag. In
//! particular, newer macOS capture APIs can ignore a window's sharing policy.

use std::any::Any;

#[cfg(all(feature = "platform", any(target_os = "macos", target_os = "windows")))]
use octara::module::HostSurfaceKind;
use octara::module::{CallTicket, ModuleCall, ModuleCallCx, ModuleError, ModuleId, OctaraModule};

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

pub fn module() -> impl OctaraModule {
    ScreenCapture { leases: Leases::default() }
}

struct ScreenCapture {
    leases: Leases,
}

impl OctaraModule for ScreenCapture {
    fn id(&self) -> ModuleId {
        ID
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

    fn cancel(&mut self, ticket: CallTicket) {
        self.leases.release(ticket);
    }

    fn shutdown(&mut self) {
        self.leases = Leases::default();
    }
}

fn acquire(cx: &ModuleCallCx<'_>) -> Result<Restore, ModuleError> {
    match cx.host_kind() {
        #[cfg(all(feature = "platform", target_os = "macos"))]
        HostSurfaceKind::MacOs => macos(cx),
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
