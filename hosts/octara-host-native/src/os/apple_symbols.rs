//! SF Symbols shared by canvas rendering and native window chrome.

mod vector;

#[cfg(target_os = "macos")]
use objc2::AnyThread;
use objc2::rc::Retained;
use objc2_core_foundation::{CFRetained, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGColorSpace, CGContext, CGImage, CGImageAlphaInfo, CGImageByteOrderInfo, kCGColorSpaceSRGB,
};
use objc2_foundation::{NSArray, NSString};
use octara_core::model::scene::geometry::Size;
use octara_core::model::scene::paint::{Icon, Image, SymbolIcon, SymbolRendering, SymbolScale, SymbolWeight};
use octara_core::model::surface::host::capabilities::HostSurfaceKind;
use octara_pipeline::{ResolvedSymbol, SymbolResolver};

#[cfg(target_os = "macos")]
use objc2_app_kit::{
    NSColor as PlatformColor, NSFontWeightBlack, NSFontWeightBold, NSFontWeightHeavy, NSFontWeightLight, NSFontWeightMedium,
    NSFontWeightRegular, NSFontWeightSemibold, NSFontWeightThin, NSFontWeightUltraLight, NSGraphicsContext, NSImage as PlatformImage,
    NSImageSymbolConfiguration as Configuration, NSImageSymbolScale,
};
#[cfg(target_os = "ios")]
use objc2_ui_kit::{
    UIColor as PlatformColor, UIGraphicsPopContext, UIGraphicsPushContext, UIImage as PlatformImage, UIImageRenderingMode,
    UIImageSymbolConfiguration as Configuration, UIImageSymbolScale, UIImageSymbolWeight,
};

pub(crate) struct AppleSymbols;

impl SymbolResolver for AppleSymbols {
    fn surface(&self) -> HostSurfaceKind {
        if cfg!(target_os = "macos") { HostSurfaceKind::MacOs } else { HostSurfaceKind::Ios }
    }

    fn resolve(&self, symbol: &SymbolIcon, points: f32, backing_scale: f32) -> Option<ResolvedSymbol> {
        let image = native_image(symbol, points)?;
        #[cfg(target_os = "macos")]
        let size = image.size();
        #[cfg(target_os = "ios")]
        // SAFETY: A system symbol has an initialized image size.
        let size = unsafe { image.size() };
        let size = Size::new(size.width as f32, size.height as f32);
        let tint = matches!(symbol.rendering, SymbolRendering::Monochrome | SymbolRendering::Hierarchical);
        let pixels = rasterize(&image, size, backing_scale, tint)?;
        Some(ResolvedSymbol::Raster { size, image: pixels, tint })
    }
}

fn color_configuration(rendering: &SymbolRendering) -> Retained<Configuration> {
    match rendering {
        SymbolRendering::Monochrome => Configuration::configurationPreferringMonochrome(),
        SymbolRendering::Hierarchical => Configuration::configurationWithHierarchicalColor(&PlatformColor::whiteColor()),
        SymbolRendering::Palette(colors) if !colors.is_empty() => {
            let colors: Vec<_> = colors
                .iter()
                .map(|color| {
                    let [r, g, b, a] = color.components.map(f64::from);
                    #[cfg(target_os = "macos")]
                    let color = PlatformColor::colorWithSRGBRed_green_blue_alpha(r, g, b, a);
                    #[cfg(target_os = "ios")]
                    let color = PlatformColor::colorWithRed_green_blue_alpha(r, g, b, a);
                    color
                })
                .collect();
            Configuration::configurationWithPaletteColors(&NSArray::from_retained_slice(&colors))
        }
        SymbolRendering::Palette(_) | SymbolRendering::Multicolor => Configuration::configurationPreferringMulticolor(),
    }
}

#[cfg(target_os = "macos")]
pub(super) fn native_image(symbol: &SymbolIcon, points: f32) -> Option<Retained<PlatformImage>> {
    let name = NSString::from_str(symbol.apple.as_deref()?);
    let scale = match symbol.scale {
        SymbolScale::Small => NSImageSymbolScale::Small,
        SymbolScale::Medium => NSImageSymbolScale::Medium,
        SymbolScale::Large => NSImageSymbolScale::Large,
    };
    // SAFETY: AppKit exports immutable font weight constants.
    let weight = unsafe {
        match symbol.weight {
            SymbolWeight::UltraLight => NSFontWeightUltraLight,
            SymbolWeight::Thin => NSFontWeightThin,
            SymbolWeight::Light => NSFontWeightLight,
            SymbolWeight::Regular => NSFontWeightRegular,
            SymbolWeight::Medium => NSFontWeightMedium,
            SymbolWeight::Semibold => NSFontWeightSemibold,
            SymbolWeight::Bold => NSFontWeightBold,
            SymbolWeight::Heavy => NSFontWeightHeavy,
            SymbolWeight::Black => NSFontWeightBlack,
        }
    };
    let configuration = Configuration::configurationWithPointSize_weight_scale(f64::from(points), weight, scale);
    let configuration = configuration.configurationByApplyingConfiguration(&color_configuration(&symbol.rendering));
    PlatformImage::imageWithSystemSymbolName_accessibilityDescription(&name, None)?.imageWithSymbolConfiguration(&configuration)
}

#[cfg(target_os = "ios")]
pub(super) fn native_image(symbol: &SymbolIcon, points: f32) -> Option<Retained<PlatformImage>> {
    let name = NSString::from_str(symbol.apple.as_deref()?);
    let scale = match symbol.scale {
        SymbolScale::Small => UIImageSymbolScale::Small,
        SymbolScale::Medium => UIImageSymbolScale::Medium,
        SymbolScale::Large => UIImageSymbolScale::Large,
    };
    let weight = match symbol.weight {
        SymbolWeight::UltraLight => UIImageSymbolWeight::UltraLight,
        SymbolWeight::Thin => UIImageSymbolWeight::Thin,
        SymbolWeight::Light => UIImageSymbolWeight::Light,
        SymbolWeight::Regular => UIImageSymbolWeight::Regular,
        SymbolWeight::Medium => UIImageSymbolWeight::Medium,
        SymbolWeight::Semibold => UIImageSymbolWeight::Semibold,
        SymbolWeight::Bold => UIImageSymbolWeight::Bold,
        SymbolWeight::Heavy => UIImageSymbolWeight::Heavy,
        SymbolWeight::Black => UIImageSymbolWeight::Black,
    };
    let configuration = Configuration::configurationWithPointSize_weight_scale(f64::from(points), weight, scale);
    PlatformImage::systemImageNamed_withConfiguration(&name, Some(&configuration))?
        .imageByApplyingSymbolConfiguration(&color_configuration(&symbol.rendering))
}

pub(crate) fn icon_image(icon: &Icon, points: f32) -> Option<Retained<PlatformImage>> {
    let vector = match icon {
        Icon::Vector(vector) => vector,
        Icon::Symbol(symbol) => {
            if let Some(image) = native_image(symbol, points) {
                return Some(image);
            }
            symbol.fallback.as_ref()?
        }
        Icon::Resource(resource) => {
            let image = resource.downcast_ref::<CFRetained<CGImage>>()?;
            let width = CGImage::width(Some(image));
            let height = CGImage::height(Some(image));
            let scale = width.max(height) as f64 / f64::from(points);
            if !scale.is_finite() || scale <= 0.0 {
                return None;
            }
            #[cfg(target_os = "macos")]
            return Some(PlatformImage::initWithCGImage_size(
                PlatformImage::alloc(),
                image,
                CGSize::new(width as f64 / scale, height as f64 / scale),
            ));
            #[cfg(target_os = "ios")]
            return Some(PlatformImage::imageWithCGImage_scale_orientation(image, scale, objc2_ui_kit::UIImageOrientation::Up));
        }
    };
    let (image, size) = vector::rasterize(vector, points)?;
    #[cfg(target_os = "macos")]
    {
        let image = PlatformImage::initWithCGImage_size(PlatformImage::alloc(), &image, size);
        image.setTemplate(true);
        Some(image)
    }
    #[cfg(target_os = "ios")]
    {
        use objc2_ui_kit::UIImageOrientation;
        let _ = size;
        let image = PlatformImage::imageWithCGImage_scale_orientation(&image, 2.0, UIImageOrientation::Up);
        Some(image.imageWithRenderingMode(UIImageRenderingMode::AlwaysTemplate))
    }
}

fn rasterize(image: &PlatformImage, size: Size, scale: f32, tint: bool) -> Option<Image> {
    let width = (size.width * scale).ceil() as usize;
    let height = (size.height * scale).ceil() as usize;
    if !(1..=2048).contains(&width) || !(1..=2048).contains(&height) {
        return None;
    }
    let mut rgba = vec![0; width * height * 4];
    // SAFETY: Core Graphics exports the sRGB color space name as a static CFString.
    let space = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }))?;
    let bitmap = CGImageByteOrderInfo::Order32Big.0 | CGImageAlphaInfo::PremultipliedLast.0;
    // SAFETY: The pixel buffer stays allocated until after the bitmap context is dropped.
    let context = unsafe { CGBitmapContextCreate(rgba.as_mut_ptr().cast(), width, height, 8, width * 4, Some(&space), bitmap) }?;
    let bounds = CGRect::new(CGPoint::ZERO, CGSize::new(width as f64, height as f64));
    draw(image, &context, bounds);
    drop(context);
    for pixel in rgba.as_chunks_mut::<4>().0 {
        let alpha = u32::from(pixel[3]);
        for component in &mut pixel[..3] {
            *component =
                if tint { 255 } else { ((u32::from(*component) * 255 + alpha / 2).checked_div(alpha).unwrap_or(0)).min(255) as u8 };
        }
    }
    Some(Image::rgba(width as u32, height as u32, rgba))
}

#[cfg(target_os = "macos")]
fn draw(image: &PlatformImage, context: &CGContext, bounds: CGRect) {
    let graphics = NSGraphicsContext::graphicsContextWithCGContext_flipped(context, false);
    NSGraphicsContext::saveGraphicsState_class();
    NSGraphicsContext::setCurrentContext(Some(&graphics));
    image.drawInRect(bounds);
    NSGraphicsContext::restoreGraphicsState_class();
}

#[cfg(target_os = "ios")]
fn draw(image: &PlatformImage, context: &CGContext, bounds: CGRect) {
    CGContext::translate_ctm(Some(context), 0.0, bounds.size.height);
    CGContext::scale_ctm(Some(context), 1.0, -1.0);
    // SAFETY: The live bitmap context is pushed and popped on the same thread.
    unsafe {
        UIGraphicsPushContext(context);
        image.imageWithRenderingMode(UIImageRenderingMode::AlwaysOriginal).drawInRect(bounds);
        UIGraphicsPopContext();
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn appkit_symbol_raster_has_real_metrics_and_a_tintable_mask() {
        let spec = SymbolIcon::new().apple("arrow.left.and.right");
        let Some(ResolvedSymbol::Raster { size, image, tint }) = AppleSymbols.resolve(&spec, 24.0, 2.0) else {
            panic!("SF Symbols should include the horizontal arrow");
        };
        assert!(size.width > size.height);
        assert!(tint);
        let frame = image.frame();
        assert!(frame.rgba.as_chunks::<4>().0.iter().any(|pixel| pixel[3] > 0));
        assert!(frame.rgba.as_chunks::<4>().0.iter().all(|pixel| pixel[..3] == [255, 255, 255]));
        assert!(AppleSymbols.resolve(&SymbolIcon::new().apple("octara.test.missing"), 24.0, 2.0).is_none());
    }
}
