use super::{RenderDevice, Session, capture};
use octara_core::model::inspect::capture::Picture;
use octara_render::{
    frame::{
        BackdropStyle, CLIP_ROOT, ClipNode, ClipShape, DrawItem, DrawPayload, FrameWriter, ParamRecord, PassOp, QUAD_SHADOW, QuadDraw,
        RamFrameWriter, ShadowParam, Transform2D, assets::FrameAssets, pack_half4,
    },
    software::{CaptureOutcome, rasterize},
};
use std::sync::Arc;

const WHITE: [u32; 2] = pack_half4([1.0; 4]);

pub(super) fn bezel_rim(context: Arc<RenderDevice>) {
    use octara::prelude::*;
    use octara_inspect::HeadlessDriver;
    use octara_render::frame::assets::CpuAssetResolver;

    let mut driver = HeadlessDriver::default();
    let mut options = octara_examples::window_options("Bezel rim", 104.0, 34.0);
    options.viewport.scale = 2.0;
    let window = driver
        .app_mut()
        .open_surface(options, |_| {
            let bezel = |depth| hstack().width(44).height(26).corner_radius(4.0).background(rgb(0x303030)).shadow(depth);
            hstack()
                .fill()
                .padding(4.0)
                .spacing(8.0)
                .background(Color::BLACK)
                .theme(|theme| {
                    *theme = Theme::system(ColorScheme::Dark)
                        .with_rim_highlight(Elevation::Subtle, Some(Color::WHITE.with_alpha(0.09).into()))
                        .with_rim_highlight(Elevation::Floating, Some(Color::WHITE.with_alpha(0.09).into()));
                })
                .child(bezel(Elevation::Subtle))
                .child(bezel(Elevation::Floating))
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
    let gpu = capture(&mut Session::new(context).unwrap(), frame.view(), &assets).unwrap();
    let CaptureOutcome::Complete(cpu) = rasterize(frame.view(), &assets).unwrap() else { panic!("opaque bezels use supported draws") };
    let points = [(52, 8), (8, 20), (8, 30), (8, 44), (52, 34), (52, 59), (156, 8), (156, 59)];
    let red_levels = |picture: &Picture| points.map(|(x, y)| picture.pixel(x, y).unwrap()[0]);
    let [top, side_high, side_low, side_bottom, center, bottom, floating_top, floating_bottom] = red_levels(&gpu);
    assert!(top > side_high && side_high > side_low && side_low > center, "{:?}", red_levels(&gpu));
    assert_eq!((side_bottom, center, bottom), (48, 48, 48));
    assert!(floating_top > 48);
    assert!(floating_top.abs_diff(floating_bottom) <= 1);
    for (gpu, cpu) in red_levels(&gpu).into_iter().zip(red_levels(&cpu)) {
        assert!(gpu.abs_diff(cpu) <= 2, "GPU red {gpu}, CPU red {cpu}");
    }
}

pub(super) fn parity(context: Arc<RenderDevice>) {
    let mut writer = RamFrameWriter::new([384.0, 288.0], 2.0);
    let transform = writer.push_transform(Transform2D::IDENTITY).unwrap();
    let shapes = [(4, 40, 12.0, 1, 5), (52, 40, 16.0, 3, 8), (100, 40, 20.0, 9, 14), (148, 24, 12.0, 5, 9)];
    for (x, height, radius, _, _) in shapes {
        let radii = [radius; 4];
        for (row, y) in [4, 52, 100].into_iter().enumerate() {
            let rect = [x, y, x + 40, y + height].map(|p| p as f32);
            let (ink, clip, quad) = match row {
                0 => (WHITE, CLIP_ROOT, QuadDraw { radii, ..QuadDraw::default() }),
                1 => {
                    let shape_id = writer.push_clip_shape(ClipShape { rect, radii }).unwrap();
                    let clip = writer.push_clip_node(ClipNode { shape_id, transform_id: transform, ..ClipNode::default() }).unwrap();
                    (WHITE, clip, QuadDraw::default())
                }
                _ => ([0; 2], CLIP_ROOT, QuadDraw { radii, border_width: 0.5, border_color: WHITE, ..QuadDraw::default() }),
            };
            writer.push_draw(DrawItem::new(rect, clip, transform, ink, DrawPayload::Quad(quad))).unwrap();
        }
    }
    writer.push_pass_op(PassOp::DrawSpan(0..3 * shapes.len() as u32)).unwrap();
    let frame = writer.finish().unwrap();
    let assets = FrameAssets::default();
    let gpu = capture(&mut Session::new(context).unwrap(), frame.view(), &assets).unwrap();
    let CaptureOutcome::Complete(cpu) = rasterize(frame.view(), &assets).unwrap() else {
        panic!("the scene uses supported software draws")
    };

    for picture in [&gpu, &cpu] {
        for (x, _, radius, outside, inside) in shapes {
            let x = x * 2;
            assert_eq!(alpha(picture, x + outside, 8 + outside), 0, "radius {radius}");
            assert_eq!(alpha(picture, x + inside, 8 + inside), 255, "radius {radius}");
            // The same shape rendered as a fill and as an analytic clip.
            for py in 0..24 {
                for px in 0..24 {
                    let fill = alpha(picture, x + px, 8 + py);
                    let clip = alpha(picture, x + px, 104 + py);
                    assert!(fill.abs_diff(clip) <= 2, "radius {radius} at ({px}, {py}): {fill} != {clip}");
                }
            }
        }

        // Alpha integrated along the straight edge normal and the corner diagonal.
        let axis = (0..16).map(|offset| u32::from(alpha(picture, 48, 200 + offset))).sum::<u32>();
        let diagonal = (0..16).map(|offset| u32::from(alpha(picture, 8 + offset, 200 + offset))).sum::<u32>();
        assert_eq!(axis, 255);
        let pixels = f32::sqrt(2.0) * diagonal as f32 / 255.0;
        assert!((pixels - 1.0).abs() < 0.12, "diagonal hairline measured {pixels} physical pixels");
    }

    // The outline combines two edges with different GPU and supersampling coverage.
    let width = gpu.width() as usize;
    for (index, (gpu, cpu)) in gpu.rgba().as_chunks::<4>().0.iter().zip(cpu.rgba().as_chunks::<4>().0).enumerate() {
        let tolerance = if index / width < 200 { 48 } else { 72 };
        assert!(gpu[3].abs_diff(cpu[3]) <= tolerance, "at pixel {index}: GPU alpha {} != software alpha {}", gpu[3], cpu[3]);
    }
}

pub(super) fn effects(context: Arc<RenderDevice>) {
    let mut writer = RamFrameWriter::new([192.0, 96.0], 2.0);
    let transform = writer.push_transform(Transform2D::IDENTITY).unwrap();
    let radii = [12.0; 4];
    let sigma = 0.6;
    let param_offset = writer.push_param(ParamRecord::Shadow(ShadowParam { sigma, color: WHITE, ..ShadowParam::default() })).unwrap();
    let shadow = QuadDraw { radii, param_offset, flags: QUAD_SHADOW, blur_sigma: sigma, ..QuadDraw::default() };
    writer.push_draw(DrawItem::new([4.0, 4.0, 44.0, 44.0], CLIP_ROOT, transform, WHITE, DrawPayload::Quad(shadow))).unwrap();
    writer.push_pass_op(PassOp::DrawSpan(0..1)).unwrap();

    let rect = [52.0, 4.0, 92.0, 44.0];
    let shape_id = writer.push_clip_shape(ClipShape { rect, radii }).unwrap();
    let clip_chain_id = writer.push_clip_node(ClipNode { shape_id, transform_id: transform, ..ClipNode::default() }).unwrap();
    writer
        .push_pass_op(PassOp::BackdropBlur {
            rect,
            sigma_px: 1.0,
            clip_chain_id,
            tint: pack_half4([0.0, 0.0, 0.0, 1.0]),
            style: BackdropStyle { highlight: 0.5, ..BackdropStyle::default() },
            flags: 0,
        })
        .unwrap();
    let frame = writer.finish().unwrap();
    let picture = capture(&mut Session::new(context).unwrap(), frame.view(), &FrameAssets::default()).unwrap();

    // Quarter-power corner at 1.91 pt along both axes. These texels sit
    // 0.225 pt outside and 0.482 pt inside along the diagonal normal.
    let shadow_out = alpha(&picture, 11, 11);
    let shadow_in = alpha(&picture, 12, 12);
    assert!(shadow_out.abs_diff(90) <= 6 && shadow_in.abs_diff(201) <= 6, "shadow alpha {shadow_out}, {shadow_in}");

    assert_eq!(alpha(&picture, 105, 9), 0);
    let rim = picture.pixel(109, 13).unwrap();
    let center = picture.pixel(144, 48).unwrap();
    assert_eq!(rim[3], 255);
    assert!(rim[0].saturating_sub(center[0]) > 30, "rim {rim:?}, center {center:?}");
}

fn alpha(picture: &Picture, x: u32, y: u32) -> u8 {
    picture.pixel(x, y).unwrap()[3]
}
