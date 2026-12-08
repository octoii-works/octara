//! Direct native images for authored vector icons.

use objc2_core_foundation::{CFRetained, CGSize};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGBitmapContextCreateImage, CGColorSpace, CGContext, CGImage, CGImageAlphaInfo, CGImageByteOrderInfo, CGLineCap,
    CGLineJoin, kCGColorSpaceSRGB,
};
use octara_core::model::scene::paint::{FillRule, LineCap, LineJoin, PathCmd, PathStyle, VectorIcon};

pub(super) fn rasterize(vector: &VectorIcon, points: f32) -> Option<(CFRetained<CGImage>, CGSize)> {
    let view = vector.view_box;
    if view.is_empty() || ![view.x, view.y, view.w, view.h, points].into_iter().all(f32::is_finite) || points <= 0.0 {
        return None;
    }
    let scale = f64::from(points.min(128.0) / view.w.max(view.h));
    let size = CGSize::new(f64::from(view.w) * scale, f64::from(view.h) * scale);
    let width = (size.width * 2.0).ceil() as usize;
    let height = (size.height * 2.0).ceil() as usize;
    // SAFETY: Core Graphics exports the immutable sRGB color space name.
    let color_space = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }))?;
    let format = CGImageByteOrderInfo::Order32Big.0 | CGImageAlphaInfo::PremultipliedLast.0;
    // SAFETY: The null pixel pointer instructs Core Graphics to own the bitmap allocation.
    let context = unsafe { CGBitmapContextCreate(std::ptr::null_mut(), width, height, 8, width * 4, Some(&color_space), format) }?;
    let c = Some(&*context);
    CGContext::translate_ctm(c, 0.0, height as f64);
    CGContext::scale_ctm(c, width as f64 / f64::from(view.w), -(height as f64 / f64::from(view.h)));
    CGContext::translate_ctm(c, -f64::from(view.x), -f64::from(view.y));
    CGContext::set_rgb_fill_color(c, 1.0, 1.0, 1.0, 1.0);
    CGContext::set_rgb_stroke_color(c, 1.0, 1.0, 1.0, 1.0);
    for shape in vector.shapes.iter() {
        for &command in shape.path.commands() {
            match command {
                PathCmd::MoveTo(at) => CGContext::move_to_point(c, f64::from(at.x), f64::from(at.y)),
                PathCmd::LineTo(at) => CGContext::add_line_to_point(c, f64::from(at.x), f64::from(at.y)),
                PathCmd::QuadTo(control, at) => {
                    CGContext::add_quad_curve_to_point(c, f64::from(control.x), f64::from(control.y), f64::from(at.x), f64::from(at.y))
                }
                PathCmd::CurveTo(first, second, at) => CGContext::add_curve_to_point(
                    c,
                    f64::from(first.x),
                    f64::from(first.y),
                    f64::from(second.x),
                    f64::from(second.y),
                    f64::from(at.x),
                    f64::from(at.y),
                ),
                PathCmd::Close => CGContext::close_path(c),
            }
        }
        match &shape.style {
            PathStyle::Fill(FillRule::NonZero) => CGContext::fill_path(c),
            PathStyle::Fill(FillRule::EvenOdd) => CGContext::eo_fill_path(c),
            PathStyle::Stroke(stroke) => {
                let cap = match stroke.cap {
                    LineCap::Butt => CGLineCap::Butt,
                    LineCap::Round => CGLineCap::Round,
                    LineCap::Square => CGLineCap::Square,
                };
                let join = match stroke.join {
                    LineJoin::Miter => CGLineJoin::Miter,
                    LineJoin::Round => CGLineJoin::Round,
                    LineJoin::Bevel => CGLineJoin::Bevel,
                };
                CGContext::set_line_width(c, f64::from(stroke.width));
                CGContext::set_line_cap(c, cap);
                CGContext::set_line_join(c, join);
                CGContext::set_miter_limit(c, f64::from(stroke.miter_limit));
                let dash: Vec<_> = stroke.dash.iter().copied().map(f64::from).collect();
                // SAFETY: The borrowed lengths are valid for the duration of the call.
                unsafe { CGContext::set_line_dash(c, f64::from(stroke.dash_offset), dash.as_ptr(), dash.len()) };
                CGContext::stroke_path(c);
            }
        }
    }
    CGBitmapContextCreateImage(c).map(|image| (image, size))
}
