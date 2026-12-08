use super::*;
use crate::Probe;
use crate::frame::{FrameRenderer, FrameSource, RenderTarget};
use octara_core::model::{
    inspect::memory::MemoryPressure,
    scene::geometry::point,
    scene::image::Image as PixelImage,
    scene::paint::{FillRule, Path, PathStyle, Transform},
};
use octara_render::{
    OutputColor,
    curves::CurveBuf,
    frame::{
        abi::{CLIP_ROOT, CurveDraw, DrawItem, DrawPayload, Transform2D},
        assets::{AssetResolver, CpuAssetResolver, CurveChunk},
        ops::PassOp,
        writer::{FrameWriter, RamFrameWriter},
    },
};

#[test]
fn frame_slots_share_device_allocations_and_pin_the_arena_until_retirement() {
    let make_device = || {
        let probe = Probe::shared()?;
        let adapter = probe.select_adapter()?;
        RenderDevice::new(probe, adapter, false).map(Arc::new)
    };
    let device = match make_device() {
        Ok(device) => device,
        Err(VulkanError::Unsupported(_)) if std::env::var_os("OCTARA_REQUIRE_GPU").is_none() => return,
        Err(error) => panic!("{error}"),
    };
    let mut first = FrameRenderer::new(device.clone()).unwrap();
    let mut second = FrameRenderer::new(device.clone()).unwrap();
    assert!(Arc::ptr_eq(&first.graphics.pipelines, &second.graphics.pipelines));

    let path = Path::new().move_to(point(2.0, 2.0)).line_to(point(14.0, 2.0)).line_to(point(8.0, 14.0)).close();
    let mut curves = CurveBuf::default();
    let range = curves.add_path(&path, &PathStyle::Fill(FillRule::NonZero), Transform::IDENTITY).unwrap();
    let mut resolver = CpuAssetResolver::default();
    let curve = resolver.resolve_curve(Arc::new(CurveChunk { curves, range })).unwrap();
    let sample = PixelImage::rgba(1, 1, [255, 0, 0, 255]).sample();
    resolver.resolve_image(&ImageBindingSource::Pixels(sample)).unwrap();
    let assets = resolver.finish();

    let mut writer = RamFrameWriter::new([16.0; 2], 1.0);
    let transform = writer.push_transform(Transform2D::IDENTITY).unwrap();
    writer
        .push_draw(DrawItem::new(
            curve.bounds,
            CLIP_ROOT,
            transform,
            pack_half4([1.0; 4]),
            DrawPayload::Curve(CurveDraw {
                curve_space_id: curve.space_id,
                first_band: curve.first_band,
                band_count: curve.band_count,
                fill_flags: curve.flags,
                curve_bounds: curve.bounds,
            }),
        ))
        .unwrap();
    writer.push_pass_op(PassOp::DrawSpan(0..1)).unwrap();
    let frame = writer.finish().unwrap();

    let extent = vk::Extent2D { width: 16, height: 16 };
    let format = vk::Format::R8G8B8A8_SRGB;
    let usage = vk::ImageUsageFlags::COLOR_ATTACHMENT;
    let first_image = Image::new(&device.device, extent, format, usage, COLOR).unwrap();
    let second_image = Image::new(&device.device, extent, format, usage, COLOR).unwrap();
    let submit = |renderer: &mut FrameRenderer, image: &Image| {
        let target = RenderTarget {
            image: image.raw,
            view: image.view,
            extent,
            format,
            color: OutputColor::SrgbPremultiplied,
            present: None,
            copy: None,
        };
        renderer.submit(&target, FrameSource::Staged(frame.view()), &assets, [0.0; 4]).unwrap().submission
    };
    let first_flight = submit(&mut first, &first_image);
    let second_flight = submit(&mut second, &second_image);
    let first_resources = &first.slot.resources;
    let second_resources = &second.slot.resources;
    let arena = first_resources.curve_storage.as_ref().unwrap();
    assert!(Arc::ptr_eq(arena, second_resources.curve_storage.as_ref().unwrap()));
    assert!(Arc::ptr_eq(&first_resources.textures[0], &second_resources.textures[0]));
    let old_arena = Arc::downgrade(arena);

    device.set_memory_pressure(MemoryPressure::Critical);
    assert!(device.physical_frames.lock().unwrap().curves.storage().is_none());
    assert!(old_arena.upgrade().is_some());
    first_flight.wait().unwrap();
    first.retire_completed().unwrap();
    assert!(old_arena.upgrade().is_some());
    second_flight.wait().unwrap();
    second.retire_completed().unwrap();
    assert!(old_arena.upgrade().is_none());
    submit(&mut second, &second_image).wait().unwrap();
    assert!(device.physical_frames.lock().unwrap().curves.storage().is_some());
}
