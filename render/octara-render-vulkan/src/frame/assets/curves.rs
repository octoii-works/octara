//! Device-wide packed storage for immutable vector glyph and icon curves.

use super::{Destination, PendingUploads};
use crate::{VulkanError, context::Device, memory::Buffer};
use ash::vk;
use bytemuck::{Pod, Zeroable, cast_slice};
use octara_render::frame::assets::{CurveChunk, FrameAssets};
use std::{
    collections::HashMap,
    sync::{Arc, Weak},
};

const MAX_CURVE_CACHE_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Default)]
pub(super) struct CurveCache {
    allocations: HashMap<usize, CurveAllocation>,
    storage: Option<Arc<CurveStorage>>,
    used: u64,
}

pub(super) struct CurveStorage(Buffer);

// SAFETY: This wrapper only holds an unmapped device buffer. Cache writes use
// disjoint ranges and are recorded and submitted under the device cache mutex.
// GPU readers retain the buffer through their submission's retirement.
unsafe impl Send for CurveStorage {}
unsafe impl Sync for CurveStorage {}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct CurveTableEntry {
    id: u32,
    _pad: u32,
    curves: u64,
    bands: u64,
    indices: u64,
}

struct CurveAllocation {
    source: Weak<CurveChunk>,
    offsets: [u64; 3],
    uploaded: bool,
}

fn curve_layout(chunk: &CurveChunk) -> ([u64; 3], u64) {
    let bands = size_of_val(chunk.curves.curves.as_slice()) as u64;
    let indices = bands + size_of_val(chunk.curves.bands.as_slice()) as u64;
    let end = indices + size_of_val(chunk.curves.indices.as_slice()) as u64;
    ([0, bands, indices], end)
}

impl CurveCache {
    pub(super) fn storage(&self) -> Option<&Arc<CurveStorage>> {
        self.storage.as_ref()
    }

    pub(super) fn prepare(
        &mut self,
        device: &Arc<Device>,
        assets: &FrameAssets,
        uploads: &mut PendingUploads,
    ) -> Result<Vec<CurveTableEntry>, VulkanError> {
        self.allocations.retain(|_, curve| curve.source.strong_count() != 0);
        let allocation_size = |chunk: &CurveChunk| curve_layout(chunk).1.next_multiple_of(16).max(16);
        let additional: u64 = assets
            .curves()
            .filter(|(_, chunk)| !self.allocations.contains_key(&(Arc::as_ptr(chunk) as usize)))
            .map(|(_, chunk)| allocation_size(chunk))
            .sum();
        let needed = self.used + additional;
        if needed != 0 && self.storage.as_ref().is_none_or(|storage| storage.0.size < needed) {
            let required: u64 = assets.curves().map(|(_, chunk)| allocation_size(chunk)).sum();
            if required > MAX_CURVE_CACHE_BYTES {
                return Err(VulkanError::Invalid("Vulkan frame curves exceed the physical curve budget"));
            }
            // A command on another surface can still read the old storage. Each
            // submitted frame slot pins the arena it bound until that command retires.
            let reusable = self.storage.as_mut().and_then(Arc::get_mut).is_some_and(|storage| storage.0.size >= required);
            if !reusable {
                let capacity = required.next_power_of_two().max(64 * 1024);
                let storage = Buffer::new(device, capacity, vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST)?;
                self.storage = Some(Arc::new(CurveStorage(storage)));
            }
            self.allocations.clear();
            self.used = 0;
        }
        let mut table = Vec::new();
        for (id, chunk) in assets.curves() {
            let storage = &self.storage.as_ref().expect("Vulkan curve arena is allocated").0;
            let key = Arc::as_ptr(chunk) as usize;
            let (offsets, size) = curve_layout(chunk);
            let curve = self.allocations.entry(key).or_insert_with(|| {
                let offsets = offsets.map(|offset| offset + self.used);
                self.used += size.next_multiple_of(16).max(16);
                CurveAllocation { source: Arc::downgrade(chunk), offsets, uploaded: false }
            });
            if !curve.uploaded {
                let mut bytes = Vec::with_capacity(size as usize);
                bytes.extend_from_slice(cast_slice(&chunk.curves.curves));
                bytes.extend_from_slice(cast_slice(&chunk.curves.bands));
                bytes.extend_from_slice(cast_slice(&chunk.curves.indices));
                uploads.push(&bytes, Destination::Buffer { raw: storage.raw, offset: curve.offsets[0] })?;
                uploads.new_curves.push(key);
            }
            let [curves, bands, indices] = curve.offsets.map(|offset| storage.address + offset);
            table.push(CurveTableEntry { id: id.0, _pad: 0, curves, bands, indices });
        }
        table.sort_unstable_by_key(|entry| entry.id);
        Ok(table)
    }

    pub(super) fn committed(&mut self, uploaded: Vec<usize>) {
        for key in uploaded {
            self.allocations.get_mut(&key).expect("submitted curve allocation").uploaded = true;
        }
    }
}
