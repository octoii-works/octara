use crate::MetalError;
use objc2::{rc::Retained, runtime::ProtocolObject};
use objc2_metal::*;

pub(crate) type Library = ProtocolObject<dyn MTLLibrary>;
pub(crate) type Device = ProtocolObject<dyn MTLDevice>;
pub(crate) type Queue = ProtocolObject<dyn MTLCommandQueue>;
pub(crate) type Command = ProtocolObject<dyn MTLCommandBuffer>;
pub(crate) type Texture = Retained<ProtocolObject<dyn MTLTexture>>;
pub(crate) type Buffer = Retained<ProtocolObject<dyn MTLBuffer>>;

pub(crate) fn shared_buffer(device: &Device, byte_count: usize) -> Result<Buffer, MetalError> {
    let options = MTLResourceOptions::StorageModeShared | MTLResourceOptions::HazardTrackingModeUntracked;
    device.newBufferWithLength_options(byte_count.max(16), options).ok_or_else(|| "Could not allocate a shared Metal buffer".into())
}

/// Writes a shader-readable `texture2d` resource handle into `buffer` at `byte_offset`.
///
/// # Safety
/// `byte_offset` must be 8-byte aligned, within `buffer`, and uncontended with GPU readers.
pub(crate) unsafe fn write_texture_id(
    device: &Device,
    buffer: &Buffer,
    byte_offset: usize,
    texture: &ProtocolObject<dyn MTLTexture>,
) {
    #[cfg(not(all(target_os = "ios", target_abi = "sim")))]
    {
        let _ = device;
        // SAFETY: Caller guarantees alignment, bounds, and exclusive write access.
        unsafe { buffer.contents().as_ptr().cast::<u8>().add(byte_offset).cast::<MTLResourceID>().write(texture.gpuResourceID()) };
    }
    #[cfg(all(target_os = "ios", target_abi = "sim"))]
    {
        use objc2_foundation::NSArray;
        use std::sync::Mutex;

        struct Encoder {
            device_id: u64,
            encoder: Retained<ProtocolObject<dyn MTLArgumentEncoder>>,
        }
        // SAFETY: Access to the cached single-texture argument encoder is serialized by the mutex.
        unsafe impl Send for Encoder {}

        static ENCODER: Mutex<Option<Encoder>> = Mutex::new(None);
        let mut guard = ENCODER.lock().expect("simulator Metal texture argument encoder");
        let device_id = device.registryID();
        if guard.as_ref().is_none_or(|cached| cached.device_id != device_id) {
            let descriptor = MTLArgumentDescriptor::argumentDescriptor();
            descriptor.setDataType(MTLDataType::Texture);
            descriptor.setIndex(0);
            descriptor.setTextureType(MTLTextureType::Type2D);
            descriptor.setAccess(MTLBindingAccess::ReadOnly);
            let arguments = NSArray::from_slice(&[&*descriptor]);
            let encoder = device.newArgumentEncoderWithArguments(&arguments).expect("Metal texture argument encoder");
            *guard = Some(Encoder { device_id, encoder });
        }
        let encoder = &guard.as_ref().expect("cached Metal texture argument encoder").encoder;
        // SAFETY: Caller guarantees `byte_offset` is 8-byte aligned and in bounds of `buffer`.
        unsafe {
            encoder.setArgumentBuffer_offset(Some(buffer), byte_offset);
            encoder.setTexture_atIndex(Some(texture), 0);
        }
    }
}

pub(crate) fn texture(
    device: &Device,
    format: MTLPixelFormat,
    width: usize,
    height: usize,
    storage: MTLStorageMode,
    usage: MTLTextureUsage,
) -> Result<Texture, MetalError> {
    if width == 0 || height == 0 {
        return Err("A Metal texture requires nonzero dimensions".into());
    }
    let descriptor = unsafe {
        // All formats used here are 2D attachments or shader-readable color textures.
        MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(format, width, height, false)
    };
    descriptor.setStorageMode(storage);
    descriptor.setUsage(usage);
    device.newTextureWithDescriptor(&descriptor).ok_or_else(|| "Could not allocate a Metal texture".into())
}

pub(crate) fn pass_descriptor(
    target: &ProtocolObject<dyn MTLTexture>,
    depth: Option<&ProtocolObject<dyn MTLTexture>>,
    load: MTLLoadAction,
    clear: [f64; 4],
) -> Retained<MTLRenderPassDescriptor> {
    let pass = MTLRenderPassDescriptor::renderPassDescriptor();
    let color = unsafe { pass.colorAttachments().objectAtIndexedSubscript(0) };
    color.setTexture(Some(target));
    color.setLoadAction(load);
    color.setStoreAction(MTLStoreAction::Store);
    let [red, green, blue, alpha] = clear;
    color.setClearColor(MTLClearColor { red, green, blue, alpha });
    if let Some(depth) = depth {
        let attachment = pass.depthAttachment();
        attachment.setTexture(Some(depth));
        attachment.setLoadAction(MTLLoadAction::Clear);
        attachment.setClearDepth(1.0);
        attachment.setStoreAction(MTLStoreAction::DontCare);
    }
    pass
}
