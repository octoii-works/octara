//! CAMetalLayer configuration requires the process main thread.

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() {
    use objc2_quartz_core::CAMetalLayer;
    use octara_render::{device::DeviceGeneration, presentation::DrawableAcquisition};
    use octara_render_metal::RenderDevice;
    use std::sync::Arc;

    objc2::rc::autoreleasepool(|_| {
        let device = match RenderDevice::system_default_frame() {
            Ok(device) => device,
            Err(error) if error.diagnostic().is_some() && std::env::var_os("OCTARA_REQUIRE_GPU").is_none() => return,
            Err(error) => panic!("{error}"),
        };
        let weak = Arc::downgrade(&device);
        let first_layer = CAMetalLayer::new();
        let second_layer = CAMetalLayer::new();
        let first = device.create_surface(first_layer.clone());
        let second = device.create_surface(second_layer.clone());
        assert!(Arc::ptr_eq(first.render_device(), second.render_device()));
        let generation = Arc::new(DeviceGeneration::new(1, None));
        let first_color = first.configure(&generation, [32, 16], false).unwrap().unwrap();
        let second_color = second.configure(&generation, [16, 24], true).unwrap().unwrap();
        assert_ne!(first_color, second_color);
        assert_eq!(first_layer.drawableSize().width, 32.0);
        assert_eq!(second_layer.drawableSize().width, 16.0);

        // Each surface can lease its own pair of mapped storage slots.
        let first_a = first.mapped_writer(&generation, [32.0, 16.0], 1.0).unwrap();
        let first_b = first.mapped_writer(&generation, [32.0, 16.0], 1.0).unwrap();
        let second_a = second.mapped_writer(&generation, [16.0, 24.0], 1.0).unwrap();
        assert!(first.mapped_writer(&generation, [32.0, 16.0], 1.0).is_err());

        drop(device);
        drop(first);
        drop((first_a, first_b));
        assert!(weak.upgrade().is_some());
        second.configure(&generation, [0, 0], true).unwrap().unwrap();
        assert!(matches!(second.acquire(second_color), DrawableAcquisition::Suspended));
        second.configure(&generation, [24, 16], true).unwrap().unwrap();
        assert_eq!(second_layer.drawableSize().width, 24.0);
        assert!(second.mapped_writer(&generation, [24.0, 16.0], 1.0).is_ok());

        drop(second_a);
        drop(second);
        assert!(weak.upgrade().is_none());
    });
}
