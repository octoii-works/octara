use super::{RenderDevice, Session, capture};
use octara_core::model::{
    scene::geometry::Point,
    scene::paint::{FillRule, Path, PathCmd, PathStyle, Transform},
};
use octara_render::{
    curves::CurveBuf,
    frame::{assets::FrameAssets, *},
    software::{CaptureOutcome, rasterize},
};
use std::sync::Arc;

const COLUMN: u32 = 16;
const HEIGHT: u32 = 12;

pub(super) fn small_dark_ink(context: Arc<RenderDevice>) {
    use octara::prelude::*;
    use octara_inspect::HeadlessDriver;
    use octara_pipeline::SceneProjectorConfig;
    use octara_render::frame::assets::CpuAssetResolver;

    let mut session = Session::new(context).unwrap();
    let mut driver = HeadlessDriver::new(SceneProjectorConfig {
        system_fonts: cfg!(all(target_os = "macos", feature = "system-fonts")),
        ..Default::default()
    });
    let mut options = octara_examples::window_options("Small dark ink", 100.0, 32.0);
    options.viewport.scale = 2.0;
    // The rotated run bypasses the axis-aligned glyph atlas and uses analytic curves.
    for (size, rotation, kind) in [(12.0, 1.0, DrawKind::Curve), (13.0, 0.0, DrawKind::Glyph)] {
        let window = driver
            .app_mut()
            .open_surface(options.clone(), move |_| {
                vstack()
                    .fill()
                    .padding(6.0)
                    .background(rgb(0xfefefe))
                    .child(text("Field notes").font_size(size).foreground(rgb(0x262626)).rotation(rotation))
            })
            .unwrap();
        let (frame, assets) = driver
            .with_sampled_frame(window, |sample| {
                let mut writer = RamFrameWriter::new(sample.paint.viewport_px(), sample.viewport.scale);
                let mut resolver = CpuAssetResolver::default();
                sample.paint.emit(&mut writer, &mut resolver).unwrap();
                (writer.finish().unwrap(), resolver.finish())
            })
            .unwrap();
        let view = frame.view();
        let expected_ppem = text_ppem_flags(2.0 * size);
        let mut glyph_count = 0;
        for draw in view.streams.draws {
            let (flags, text_flag) = match draw.decoded_payload().unwrap() {
                DrawPayload::Curve(curve) => (curve.fill_flags, CURVE_TEXT_STEM_DARKEN),
                DrawPayload::Glyph(glyph) => (glyph.flags, GLYPH_STEM_DARKEN),
                _ => continue,
            };
            glyph_count += 1;
            assert_eq!(draw.kind(), Some(kind));
            assert_eq!(flags & text_flag, text_flag);
            assert_eq!(flags >> TEXT_PPEM_SHIFT, expected_ppem >> TEXT_PPEM_SHIFT);
        }
        assert_eq!(glyph_count, 10);

        let raw_header = FrameHeader { text_contrast: 0.0, ..*view.header };
        let raw_view = FrameView { header: &raw_header, ..view };
        let gpu_raw = capture(&mut session, raw_view, &assets).unwrap();
        let gpu = capture(&mut session, view, &assets).unwrap();
        let software = |view| match rasterize(view, &assets).unwrap() {
            CaptureOutcome::Complete(picture) => picture,
            _ => panic!("text fixture must have complete software coverage"),
        };
        for (raw, compensated) in [(gpu_raw, gpu), (software(raw_view), software(view))] {
            let mut largest_gain = 0;
            for (a, b) in raw.rgba().as_chunks::<4>().0.iter().zip(compensated.rgba().as_chunks::<4>().0) {
                assert!(b[0] <= a[0].saturating_add(1));
                largest_gain = largest_gain.max(a[0].saturating_sub(b[0]));
            }
            assert!(largest_gain >= 6, "{kind:?} coverage barely changed at {size} pt");
        }
    }
}

#[cfg(all(target_os = "macos", feature = "system-fonts"))]
pub(super) fn native_dark_grade(mut provider: octara_inspect::driver::PaintedCapture) {
    use octara::{CaptureSource, Picture, prelude::*};
    use octara_inspect::HeadlessDriver;
    use octara_pipeline::SceneProjectorConfig;

    let mut driver = HeadlessDriver::new(SceneProjectorConfig { system_fonts: true, transparent_window: true, ..Default::default() });
    let mut render = |scheme, size, weight, ink, background, scale| {
        let mut options = octara_examples::window_options("Native dark ink", 100.0, 32.0);
        options.viewport.scale = scale;
        let app = driver.app_mut();
        let window = app
            .open_surface(options, move |_| {
                vstack()
                    .fill()
                    .padding(6.0)
                    .theme(move |theme| *theme = Theme::system(scheme))
                    .background(rgb(background))
                    .child(text("Field notes").font_size(size).font_weight(weight).foreground(rgb(ink)))
            })
            .unwrap();
        let picture = provider.capture_window(app, window, CaptureSource::Painted).unwrap().picture;
        app.close_surface(window).unwrap();
        picture
    };
    let dark_ink = 0x262626;
    let paper = 0xfefefe;
    let light_deficit = |image: Picture| {
        let linear = |v: u8| ((f64::from(v) / 255.0 + 0.055) / 1.055).powf(2.4);
        image.rgba().as_chunks::<4>().0.iter().map(|rgba| linear(254) - linear(rgba[0])).sum::<f64>()
    };
    for size in [12.0_f32, 13.0] {
        let light = render(ColorScheme::Light, size, 400, dark_ink, paper, 2.0);
        // Use the same authored inks and geometry with the light appearance correction disabled.
        let control = render(ColorScheme::Dark, size, 400, dark_ink, paper, 2.0);
        let ratio = light_deficit(light) / light_deficit(control);
        assert!((1.15..=1.25).contains(&ratio), "{size}pt light UI ink gain {ratio}");
    }
    for (size, weight, ink, background, scale) in [
        (13.0, 700, dark_ink, paper, 2.0),
        (13.0, 400, paper, dark_ink, 2.0),
        (16.0, 400, dark_ink, paper, 2.0),
        (13.0, 400, dark_ink, paper, 1.0),
    ] {
        let light = render(ColorScheme::Light, size, weight, ink, background, scale);
        let dark = render(ColorScheme::Dark, size, weight, ink, background, scale);
        assert_eq!(light, dark, "{size}pt weight {weight} color {ink:#08x} at {scale}×");
    }
}

pub(super) fn compare_contrast(context: Arc<RenderDevice>) {
    let mut session = Session::new(context).unwrap();
    let assets = FrameAssets::default();
    let raw = frame(0.0);
    let raw = capture(&mut session, raw.view(), &assets).unwrap();
    let enhanced = frame(1.0);
    let metal_or_vulkan = capture(&mut session, enhanced.view(), &assets).unwrap();
    let CaptureOutcome::Complete(software) = rasterize(enhanced.view(), &assets).unwrap() else {
        panic!("text fixture must have complete software coverage");
    };

    // The center scan line crosses only straight stems. The two coverage
    // samplers agree exactly there before text weight is applied.
    let y = 5;
    let mut changed = [false; 4];
    for x in 0..4 * COLUMN {
        let native = metal_or_vulkan.pixel(x, y).unwrap();
        let cpu = software.pixel(x, y).unwrap();
        assert!(native.into_iter().zip(cpu).all(|(a, b)| a.abs_diff(b) <= 1), "at {x},{y}: GPU {native:?}, CPU {cpu:?}");
        changed[x as usize / COLUMN as usize] |= raw.pixel(x, y) != Some(native);
    }
    assert_eq!(changed, [true, true, true, false]);
    for y in 0..HEIGHT {
        for x in 3 * COLUMN..4 * COLUMN {
            assert_eq!(metal_or_vulkan.pixel(x, y), raw.pixel(x, y), "vector path changed at {x},{y}");
        }
    }
}

fn frame(contrast: f32) -> RamFrame {
    let mut writer = RamFrameWriter::new([(4 * COLUMN) as f32, HEIGHT as f32], 1.0);
    writer.set_text_contrast(contrast).unwrap();
    let point = Point::new;
    let path = Path::from_commands([
        PathCmd::MoveTo(point(0.0, 0.0)),
        PathCmd::LineTo(point(2.0, 0.0)),
        PathCmd::LineTo(point(2.0, 3.0)),
        PathCmd::LineTo(point(7.5, 3.0)),
        PathCmd::LineTo(point(7.5, 9.0)),
        PathCmd::LineTo(point(8.0, 9.0)),
        PathCmd::LineTo(point(8.0, 12.0)),
        PathCmd::LineTo(point(0.0, 12.0)),
        PathCmd::Close,
    ]);
    let mut curves = CurveBuf::default();
    let range = curves.add_path(&path, &PathStyle::Fill(FillRule::NonZero), Transform::IDENTITY).unwrap();
    writer.push_transient_curves(&curves.curves, &curves.bands, &curves.indices).unwrap();
    for (i, (background, ink, text)) in [
        ([255; 4], [0, 0, 0, 255], true),
        ([0, 0, 0, 255], [255; 4], true),
        ([208, 227, 188, 255], [176, 41, 109, 168], true),
        ([255; 4], [0, 0, 0, 255], false),
    ]
    .into_iter()
    .enumerate()
    {
        let x = (i as u32 * COLUMN) as f32;
        let transform = writer.push_transform(Transform2D { m: [1.0, 0.0, 0.0, 1.0, x, 0.0], ..Transform2D::IDENTITY }).unwrap();
        writer
            .push_draw(DrawItem::new(
                [0.0, 0.0, COLUMN as f32, HEIGHT as f32],
                CLIP_ROOT,
                transform,
                packed_rgba(background),
                DrawPayload::Quad(QuadDraw::default()),
            ))
            .unwrap();
        writer
            .push_draw(DrawItem::new(
                range.bounds,
                CLIP_ROOT,
                transform,
                packed_rgba(ink),
                DrawPayload::Curve(CurveDraw {
                    curve_space_id: CurveSpaceId::TRANSIENT,
                    first_band: range.first_band,
                    band_count: range.band_count,
                    fill_flags: if text { CURVE_TEXT_STEM_DARKEN } else { 0 },
                    curve_bounds: range.bounds,
                }),
            ))
            .unwrap();
    }
    writer.push_pass_op(PassOp::DrawSpan(0..8)).unwrap();
    writer.finish().unwrap()
}

fn packed_rgba([r, g, b, a]: [u8; 4]) -> octara_render::frame::PackedColor {
    octara_render::frame::pack_color(octara_core::model::theme::Color::from_rgba8(r, g, b, a))
}
