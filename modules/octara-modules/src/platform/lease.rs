#[cfg(any(feature = "keep_awake", feature = "screen_capture"))]
use std::collections::BTreeMap;

#[cfg(any(feature = "keep_awake", feature = "screen_capture"))]
use octara::{
    SurfaceId,
    module::{CallTicket, ModuleError},
};

pub(crate) struct Restore(Option<Box<dyn FnOnce()>>);

impl Restore {
    #[cfg(any(
        test,
        feature = "media_session",
        feature = "splash_screen",
        all(feature = "platform", any(target_os = "macos", target_os = "ios", target_os = "android", target_os = "windows"))
    ))]
    pub(crate) fn new(restore: impl FnOnce() + 'static) -> Self {
        Self(Some(Box::new(restore)))
    }
}

impl Drop for Restore {
    fn drop(&mut self) {
        if let Some(restore) = self.0.take() {
            restore();
        }
    }
}

/// Multiple live scopes can request the same process or surface flag. Restore
/// its prior value when the last scope releases it.
#[cfg(any(feature = "keep_awake", feature = "screen_capture"))]
#[derive(Default)]
pub(crate) struct Leases {
    active: BTreeMap<Option<SurfaceId>, Lease>,
    tickets: BTreeMap<CallTicket, Option<SurfaceId>>,
}

#[cfg(any(feature = "keep_awake", feature = "screen_capture"))]
struct Lease {
    count: usize,
    _restore: Restore,
}

#[cfg(any(feature = "keep_awake", feature = "screen_capture"))]
impl Leases {
    pub(crate) fn hold(
        &mut self,
        ticket: CallTicket,
        surface: Option<SurfaceId>,
        acquire: impl FnOnce() -> Result<Restore, ModuleError>,
    ) -> Result<(), ModuleError> {
        if let Some(lease) = self.active.get_mut(&surface) {
            lease.count += 1;
        } else {
            self.active.insert(surface, Lease { count: 1, _restore: acquire()? });
        }
        self.tickets.insert(ticket, surface);
        Ok(())
    }

    pub(crate) fn release(&mut self, ticket: CallTicket) {
        let Some(surface) = self.tickets.remove(&ticket) else { return };
        let lease = self.active.get_mut(&surface).expect("active lease for ticket");
        lease.count -= 1;
        if lease.count == 0 {
            self.active.remove(&surface);
        }
    }
}

#[cfg(all(test, any(feature = "keep_awake", feature = "screen_capture")))]
mod tests {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    use super::*;

    #[test]
    fn cancelling_each_request_restores_only_after_the_last_ticket() {
        let value = Arc::new(AtomicBool::new(false));
        let mut leases = Leases::default();
        let acquire = || {
            assert!(!value.swap(true, Ordering::Relaxed));
            let value = value.clone();
            Ok(Restore::new(move || value.store(false, Ordering::Relaxed)))
        };
        leases.hold(CallTicket(1), None, acquire).unwrap();
        leases.hold(CallTicket(2), None, acquire).unwrap();
        leases.release(CallTicket(1));
        assert!(value.load(Ordering::Relaxed));
        leases.release(CallTicket(2));
        assert!(!value.load(Ordering::Relaxed));
    }
}
