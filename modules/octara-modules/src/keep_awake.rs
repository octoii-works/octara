//! Keeps the display awake while a scope owns a request.

use std::any::Any;

use octara::module::{CallTicket, HostSurfaceKind, ModuleCall, ModuleCallCx, ModuleError, ModuleId, OctaraModule};

use crate::platform::lease::{Leases, Restore};

pub const ID: ModuleId = ModuleId("octara.keep_awake");

/// Holds the display awake until the ticket is cancelled or its scope retires.
/// A successful acquisition stays pending for the life of the lease. Errors
/// complete the request immediately.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Hold;

impl ModuleCall for Hold {
    const MODULE: ModuleId = ID;
    const METHOD: &'static str = "hold";
    type Output = ();
}

pub fn module() -> impl OctaraModule {
    KeepAwake { leases: Leases::default() }
}

struct KeepAwake {
    leases: Leases,
}

impl OctaraModule for KeepAwake {
    fn id(&self) -> ModuleId {
        ID
    }

    fn call(&mut self, ticket: CallTicket, request: Box<dyn Any>, cx: &mut ModuleCallCx<'_>) {
        let result = cx.downcast::<Hold>(request).and_then(|_| {
            let key = match cx.host_kind() {
                HostSurfaceKind::Android => Some(cx.window().ok_or(ModuleError::Unavailable)?),
                _ => None,
            };
            self.leases.hold(ticket, key, || acquire(cx))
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
        HostSurfaceKind::MacOs => macos(),
        #[cfg(all(feature = "platform", target_os = "ios"))]
        HostSurfaceKind::Ios => ios(),
        #[cfg(all(feature = "platform", target_os = "android"))]
        HostSurfaceKind::Android => crate::platform::android::hold(cx, "octaraModuleKeepAwake", Some(0x80)),
        #[cfg(all(feature = "platform", target_os = "windows"))]
        HostSurfaceKind::Windows => windows(),
        _ => Err(ModuleError::Unavailable),
    }
}

#[cfg(all(feature = "platform", target_os = "macos"))]
fn macos() -> Result<Restore, ModuleError> {
    use objc2_core_foundation::CFString;

    #[link(name = "IOKit", kind = "framework")]
    unsafe extern "C" {
        fn IOPMAssertionCreateWithName(kind: &CFString, level: u32, name: &CFString, assertion: &mut u32) -> i32;
        fn IOPMAssertionRelease(assertion: u32) -> i32;
    }

    let kind = CFString::from_str("PreventUserIdleDisplaySleep");
    let name = CFString::from_str("Octara display activity");
    let mut assertion = 0;
    // SAFETY: Both CFStrings and the out parameter are live for this call.
    if unsafe { IOPMAssertionCreateWithName(&kind, 255, &name, &mut assertion) } != 0 {
        return Err(ModuleError::Unavailable);
    }
    Ok(Restore::new(move || {
        // SAFETY: The lease owns the successful assertion and releases it once.
        unsafe { IOPMAssertionRelease(assertion) };
    }))
}

#[cfg(all(feature = "platform", target_os = "ios"))]
fn ios() -> Result<Restore, ModuleError> {
    let mtm = objc2::MainThreadMarker::new().ok_or(ModuleError::Unavailable)?;
    let app = objc2_ui_kit::UIApplication::sharedApplication(mtm);
    let previous = app.isIdleTimerDisabled();
    app.setIdleTimerDisabled(true);
    Ok(Restore::new(move || app.setIdleTimerDisabled(previous)))
}

#[cfg(all(feature = "platform", target_os = "windows"))]
fn windows() -> Result<Restore, ModuleError> {
    use windows_sys::Win32::System::Power::{ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, SetThreadExecutionState};

    // SAFETY: The module owns this execution-state change on the UI thread.
    let previous = unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED) };
    if previous == 0 {
        return Err(ModuleError::Unavailable);
    }
    Ok(Restore::new(move || {
        // SAFETY: Scope cancellation returns control to the same UI thread.
        unsafe { SetThreadExecutionState(previous | ES_CONTINUOUS) };
    }))
}
