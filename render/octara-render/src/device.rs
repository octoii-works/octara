//! Shared asset policy, surface bindings, and completion of native command queues.

use crate::frame::assets::DeviceAssets;
use std::{
    cell::RefCell,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

/// The CPU asset policy owned by one native device and shared across its surfaces.
pub struct DeviceAssetCache {
    max_atlas_pages: u32,
    assets: Mutex<Option<DeviceAssets>>,
}

impl DeviceAssetCache {
    pub fn new(max_atlas_pages: u32) -> Self {
        Self { max_atlas_pages, assets: Mutex::default() }
    }

    pub fn for_generation(&self, generation: u64) -> DeviceAssets {
        let mut slot = self.assets.lock().expect("render device asset cache");
        let assets = slot.get_or_insert_with(|| DeviceAssets::new(generation, self.max_atlas_pages));
        assets.replace_device(generation);
        assets.clone()
    }

    pub fn current(&self) -> Option<DeviceAssets> {
        self.assets.lock().expect("render device asset cache").clone()
    }
}

/// A surface retains its device from creation and tracks its own configured generation.
pub struct SurfaceBinding<D> {
    device: Arc<D>,
    generation: RefCell<Option<Arc<DeviceGeneration>>>,
}

impl<D> SurfaceBinding<D> {
    pub fn new(device: Arc<D>) -> Self {
        Self { device, generation: RefCell::default() }
    }

    pub fn device(&self) -> &Arc<D> {
        &self.device
    }

    pub fn generation(&self) -> Option<Arc<DeviceGeneration>> {
        self.generation.borrow().clone()
    }

    /// Updates a successful configuration and reports whether the generation changed.
    pub fn configured(&self, generation: &Arc<DeviceGeneration>) -> bool {
        let mut current = self.generation.borrow_mut();
        if current.as_ref().is_some_and(|current| Arc::ptr_eq(current, generation)) {
            return false;
        }
        *current = Some(generation.clone());
        true
    }

    pub fn is_current(&self, generation: &DeviceGeneration) -> bool {
        !generation.is_lost() && self.generation.borrow().as_deref().is_some_and(|current| std::ptr::eq(current, generation))
    }
}

#[derive(Debug)]
pub enum DeviceNotice {
    FrameCompleted,
    Lost,
    Failed(String),
}

/// Wake the host for an event from the identified generation.
pub type DeviceNotifier = Arc<dyn Fn(u64, DeviceNotice) + Send + Sync>;

pub struct DeviceGeneration {
    number: u64,
    lost: AtomicBool,
    pending: AtomicUsize,
    notifier: Option<DeviceNotifier>,
}

impl DeviceGeneration {
    pub fn new(number: u64, notifier: Option<DeviceNotifier>) -> Self {
        Self { number, lost: AtomicBool::new(false), pending: AtomicUsize::new(0), notifier }
    }

    pub fn number(&self) -> u64 {
        self.number
    }

    pub fn is_lost(&self) -> bool {
        self.lost.load(Ordering::Acquire)
    }

    pub fn pending_submissions(&self) -> usize {
        self.pending.load(Ordering::Acquire)
    }

    pub fn begin_submission(self: &Arc<Self>) -> Submission {
        self.pending.fetch_add(1, Ordering::Relaxed);
        Submission(self.clone())
    }

    pub fn mark_lost(&self) {
        if !self.lost.swap(true, Ordering::AcqRel) {
            self.notify(DeviceNotice::Lost);
        }
    }

    pub fn notify(&self, notice: DeviceNotice) {
        if let Some(notify) = &self.notifier {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| notify(self.number, notice)));
        }
    }
}

pub struct Submission(Arc<DeviceGeneration>);

impl Drop for Submission {
    fn drop(&mut self) {
        self.0.pending.fetch_sub(1, Ordering::AcqRel);
        self.0.notify(DeviceNotice::FrameCompleted);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_cache_shares_reservations_only_with_its_own_generation() {
        let cache = DeviceAssetCache::new(4);
        let first = cache.for_generation(3);
        let second = cache.for_generation(3);
        let frame = first.begin().unwrap().finish();
        assert!(second.owns(&frame.reservation));
        assert!(second.owns_frame(&frame.assets));
        assert!(!DeviceAssetCache::new(4).for_generation(3).owns(&frame.reservation));
        cache.for_generation(4);
        assert!(!second.owns(&frame.reservation));
        assert!(!second.owns_frame(&frame.assets));
    }

    #[test]
    fn surfaces_share_device_lifetime_with_independent_configurations() {
        let device = Arc::new(());
        let weak = Arc::downgrade(&device);
        let first = SurfaceBinding::new(device.clone());
        let second = SurfaceBinding::new(device);
        let generation = Arc::new(DeviceGeneration::new(1, None));
        let same_number = Arc::new(DeviceGeneration::new(1, None));
        assert!(first.configured(&generation));
        assert!(!first.configured(&generation));
        assert!(first.is_current(&generation));
        assert!(!first.is_current(&same_number));
        assert!(!second.is_current(&generation));
        second.configured(&generation);
        drop(first);
        assert!(weak.upgrade().is_some());
        assert!(second.is_current(&generation));
        generation.mark_lost();
        assert!(!second.is_current(&generation));
        drop(second);
        assert!(weak.upgrade().is_none());
    }
}
