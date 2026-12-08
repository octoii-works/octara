//! Retained AppKit and UIKit effects below the Metal canvas.

mod glass;

use objc2::{
    MainThreadMarker,
    rc::{Retained, Weak},
};
use objc2_core_foundation::{CFRetained, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{CGMutablePath, CGPath};
use octara_core::model::{
    scene::{geometry::Rect, identity::NodeId},
    surface::material::{MaterialPlacement, SurfaceMaterial},
};
use std::{
    collections::{HashMap, HashSet},
    ptr,
};

use platform::{EffectView, NativeMaterial, PlatformView};

/// Stages placements independently of the last successfully presented frame.
#[derive(Default)]
pub(super) struct SurfaceMaterials {
    mounts: HashMap<NodeId, Mount>,
    glass: glass::GlassMounts,
    staged: Vec<MaterialPlacement>,
    presented: Vec<MaterialPlacement>,
    container: Option<Weak<PlatformView>>,
    bounds: Option<CGRect>,
}

impl SurfaceMaterials {
    /// Returns whether the staged scene differs from the last committed scene.
    pub(super) fn stage(&mut self, placements: &[MaterialPlacement]) -> bool {
        if self.staged != placements {
            self.staged.clear();
            self.staged.extend(placements.iter().filter_map(|placement| {
                if !finite(placement.rect) || !finite(placement.clip) {
                    return None;
                }
                let mut placement = placement.clone();
                placement.radius = placement.radius.map(|radius| if radius.is_finite() { radius.max(0.0) } else { 0.0 });
                Some(placement)
            }));
        }
        self.staged != self.presented
    }

    /// Checks bounds changes even when the projected placements are unchanged.
    pub(super) fn needs_transaction(&self, container: &PlatformView) -> bool {
        self.staged != self.presented
            || (!self.staged.is_empty() && (!self.is_container(container) || self.bounds != Some(container.bounds())))
    }

    /// Mounts the staged effect views inside the same transaction as the drawable.
    /// The container shares the canvas viewport and sits below any native overlays.
    pub(super) fn present(&mut self, container: &PlatformView) {
        if !self.needs_transaction(container) {
            return;
        }
        let main = MainThreadMarker::from(container);
        let bounds = container.bounds();
        let flipped = platform::is_flipped(container);
        self.glass.present(container, &self.staged);
        let present: HashSet<_> = self.staged.iter().map(|placement| placement.id).collect();
        self.mounts.retain(|id, mount| {
            if present.contains(id) && !self.glass.owns(*id) {
                true
            } else {
                mount.view.removeFromSuperview();
                false
            }
        });
        if !self.is_container(container) {
            for mount in self.mounts.values() {
                mount.view.removeFromSuperview();
            }
            self.container = Some(Weak::new(container));
        }

        for (index, placement) in self.staged.iter().enumerate() {
            if self.glass.owns(placement.id) {
                continue;
            }
            let Some(geometry) = Geometry::resolve(placement, bounds, flipped) else {
                if let Some(mount) = self.mounts.get(&placement.id) {
                    mount.view.setHidden(true);
                }
                continue;
            };
            let material = platform::material(&placement.material);
            let mount = self.mounts.entry(placement.id).or_insert_with(|| Mount::new(material, main));
            // Later paint entries appear above earlier ones, below the canvas and native views.
            let z = index as f64 - self.staged.len() as f64;
            mount.present(container, material, geometry, z);
        }
        self.bounds = Some(bounds);
        self.presented.clone_from(&self.staged);
    }

    pub(super) fn clear(&mut self) {
        for (_, mount) in self.mounts.drain() {
            mount.view.removeFromSuperview();
        }
        self.glass.clear();
        self.staged.clear();
        self.presented.clear();
        self.container = None;
        self.bounds = None;
    }

    fn is_container(&self, container: &PlatformView) -> bool {
        self.container.as_ref().and_then(Weak::load).is_some_and(|current| ptr::eq(&*current, container))
    }
}

impl Drop for SurfaceMaterials {
    fn drop(&mut self) {
        self.clear();
    }
}

struct Mount {
    view: Retained<EffectView>,
    material: NativeMaterial,
    mask: Option<MaskGeometry>,
}

impl Mount {
    fn new(material: NativeMaterial, main: MainThreadMarker) -> Self {
        let view = platform::new_effect(material, main);
        view.setHidden(true);
        Self { view, material, mask: None }
    }

    fn present(&mut self, container: &PlatformView, material: NativeMaterial, geometry: Geometry, z: f64) {
        let material_changed = self.material != material;
        if material_changed {
            platform::set_material(&self.view, material);
            self.material = material;
        }
        if self.view.frame() != geometry.frame {
            self.view.setFrame(geometry.frame);
        }
        if self.mask != geometry.mask || (material_changed && geometry.mask.is_some()) {
            let mask = if let Some(geometry) = geometry.mask {
                let Some(path) = geometry.path() else {
                    self.view.setHidden(true);
                    return;
                };
                Some((geometry.size, path))
            } else {
                None
            };
            platform::set_mask(&self.view, mask);
            self.mask = geometry.mask;
        }
        platform::place(&self.view, container, z);
        if self.view.isHidden() {
            self.view.setHidden(false);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Geometry {
    frame: CGRect,
    mask: Option<MaskGeometry>,
}

impl Geometry {
    fn resolve(placement: &MaterialPlacement, bounds: CGRect, flipped: bool) -> Option<Self> {
        let viewport = Rect::new(0.0, 0.0, bounds.size.width as f32, bounds.size.height as f32);
        if !placement.visible || !finite(viewport) || ![bounds.origin.x, bounds.origin.y].into_iter().all(f64::is_finite) {
            return None;
        }
        let node = placement.rect;
        let visible = node.intersect(&placement.clip).intersect(&viewport);
        if visible.is_empty() {
            return None;
        }
        let size = CGSize::new(f64::from(visible.w), f64::from(visible.h));
        let x = bounds.origin.x + f64::from(visible.x);
        let y = if flipped { f64::from(visible.y) } else { bounds.size.height - f64::from(visible.y) - size.height };
        let frame = CGRect::new(CGPoint::new(x, bounds.origin.y + y), size);
        let radii = node.corner_radii(placement.radius).map(f64::from);
        let mask = (radii != [0.0; 4]).then(|| MaskGeometry {
            // Keep the original corners, even when the clipping rectangle crops a side.
            node: CGRect::new(
                CGPoint::new(f64::from(node.x) - f64::from(visible.x), f64::from(node.y) - f64::from(visible.y)),
                CGSize::new(f64::from(node.w), f64::from(node.h)),
            ),
            size,
            radii,
        });
        Some(Self { frame, mask })
    }
}

fn finite(rect: Rect) -> bool {
    [rect.x, rect.y, rect.w, rect.h, rect.right(), rect.bottom()].into_iter().all(f32::is_finite)
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct MaskGeometry {
    /// Original outline in top-down coordinates relative to the clipped frame.
    node: CGRect,
    size: CGSize,
    radii: [f64; 4],
}

impl MaskGeometry {
    fn path(self) -> Option<CFRetained<CGPath>> {
        let outline = CGMutablePath::new();
        let left = self.node.origin.x;
        let top = self.node.origin.y;
        let right = left + self.node.size.width;
        let bottom = top + self.node.size.height;
        let [tl, tr, br, bl] = self.radii;
        let path = Some(&*outline);
        let transform = ptr::null();
        // SAFETY: The path is live and a null transform uses its local coordinates.
        unsafe {
            CGMutablePath::move_to_point(path, transform, left + tl, top);
            for ((x, y), (next_x, next_y), radius) in [
                ((right, top), (right, bottom), tr),
                ((right, bottom), (left, bottom), br),
                ((left, bottom), (left, top), bl),
                ((left, top), (right, top), tl),
            ] {
                if radius == 0.0 {
                    CGMutablePath::add_line_to_point(path, transform, x, y);
                } else {
                    CGMutablePath::add_arc_to_point(path, transform, x, y, next_x, next_y, radius);
                }
            }
        }
        CGMutablePath::close_subpath(path);
        let path = Some(&**outline);
        let bounds = CGRect::new(CGPoint::ZERO, self.size);
        if self.node == bounds {
            return CGPath::new_copy(path);
        }
        // SAFETY: The clipping rectangle uses the same local coordinates as the outline.
        let clip = unsafe { CGPath::with_rect(bounds, transform) };
        CGPath::new_copy_by_intersecting_path(path, Some(&clip), false)
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use block2::RcBlock;
    use objc2::{MainThreadOnly, define_class, msg_send, runtime::Bool};
    use objc2_app_kit::{NSGraphicsContext, NSImage, NSVisualEffectBlendingMode, NSVisualEffectState, NSWindowOrderingMode};
    pub(super) use objc2_app_kit::{NSView as PlatformView, NSVisualEffectMaterial as NativeMaterial, NSVisualEffectView as EffectView};
    use objc2_core_graphics::CGContext;

    define_class!(
        // SAFETY: The view is created and initialized on the AppKit main thread.
        #[unsafe(super(EffectView, PlatformView))]
        #[thread_kind = MainThreadOnly]
        #[name = "OctaraSurfaceMaterialEffect"]
        struct MaterialEffect;

        impl MaterialEffect {
            #[unsafe(method_id(hitTest:))]
            fn hit_test(&self, _: CGPoint) -> Option<Retained<PlatformView>> {
                None
            }
        }
    );

    pub(super) fn material(material: &SurfaceMaterial) -> NativeMaterial {
        // Windows-only materials use the closest AppKit window or popover material.
        match material {
            SurfaceMaterial::Sidebar | SurfaceMaterial::Glass { .. } => NativeMaterial::Sidebar,
            SurfaceMaterial::UnderWindow | SurfaceMaterial::Mica => NativeMaterial::UnderWindowBackground,
            SurfaceMaterial::Popover | SurfaceMaterial::Acrylic => NativeMaterial::Popover,
            SurfaceMaterial::Hud => NativeMaterial::HUDWindow,
            SurfaceMaterial::MicaAlt => NativeMaterial::WindowBackground,
        }
    }

    pub(super) fn new_effect(material: NativeMaterial, main: MainThreadMarker) -> Retained<EffectView> {
        let view = main.alloc::<MaterialEffect>().set_ivars(());
        // SAFETY: Dispatch the NSView initializer to the subclass's AppKit superclass.
        let view: Retained<MaterialEffect> = unsafe { msg_send![super(view), initWithFrame: CGRect::ZERO] };
        let view = view.into_super();
        view.setWantsLayer(true);
        view.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
        view.setState(NSVisualEffectState::FollowsWindowActiveState);
        view.setMaterial(material);
        view
    }

    pub(super) fn set_material(view: &EffectView, material: NativeMaterial) {
        view.setMaterial(material);
    }

    pub(super) fn set_mask(view: &EffectView, mask: Option<(CGSize, CFRetained<CGPath>)>) {
        // AppKit uses the image alpha to mask the behind-window material itself.
        let image = mask.map(|(size, path)| {
            let draw = RcBlock::new(move |_: CGRect| {
                let Some(context) = NSGraphicsContext::currentContext() else { return Bool::NO };
                let context = context.CGContext();
                CGContext::set_gray_fill_color(Some(&context), 1.0, 1.0);
                CGContext::add_path(Some(&context), Some(&path));
                CGContext::fill_path(Some(&context));
                Bool::YES
            });
            NSImage::imageWithSize_flipped_drawingHandler(size, true, &draw)
        });
        view.setMaskImage(image.as_deref());
    }

    pub(super) fn place(view: &EffectView, container: &PlatformView, z: f64) {
        // SAFETY: The view hierarchy remains live on the AppKit main thread.
        let parent = unsafe { view.superview() };
        if !parent.as_deref().is_some_and(|parent| ptr::eq(parent, container)) {
            container.addSubview_positioned_relativeTo(view, NSWindowOrderingMode::Below, None);
        }
        if let Some(layer) = view.layer()
            && layer.zPosition() != z
        {
            layer.setZPosition(z);
        }
    }

    pub(super) fn is_flipped(container: &PlatformView) -> bool {
        container.isFlipped()
    }
}

#[cfg(target_os = "ios")]
mod platform {
    use super::*;
    use objc2::{ClassType, MainThreadOnly, define_class, msg_send, runtime::AnyClass};
    use objc2_quartz_core::CAShapeLayer;
    use objc2_ui_kit::{NSObjectUIAccessibility, UIBlurEffect};
    pub(super) use objc2_ui_kit::{UIBlurEffectStyle as NativeMaterial, UIView as PlatformView, UIVisualEffectView as EffectView};

    define_class!(
        // SAFETY: UIView creates a CAShapeLayer for this main-thread mask view.
        #[unsafe(super(PlatformView))]
        #[thread_kind = MainThreadOnly]
        #[name = "OctaraSurfaceMaterialMask"]
        struct ShapeMask;

        impl ShapeMask {
            #[unsafe(method(layerClass))]
            fn layer_class() -> &'static AnyClass {
                CAShapeLayer::class()
            }
        }
    );

    pub(super) fn material(material: &SurfaceMaterial) -> NativeMaterial {
        // UIKit uses its own system blur styles for AppKit and Windows materials.
        match material {
            SurfaceMaterial::Sidebar | SurfaceMaterial::MicaAlt => NativeMaterial::SystemChromeMaterial,
            SurfaceMaterial::UnderWindow | SurfaceMaterial::Mica => NativeMaterial::SystemMaterial,
            SurfaceMaterial::Popover => NativeMaterial::SystemThickMaterial,
            SurfaceMaterial::Hud => NativeMaterial::SystemThickMaterialDark,
            SurfaceMaterial::Acrylic | SurfaceMaterial::Glass { .. } => NativeMaterial::SystemThinMaterial,
        }
    }

    pub(super) fn new_effect(material: NativeMaterial, main: MainThreadMarker) -> Retained<EffectView> {
        let effect = UIBlurEffect::effectWithStyle(material, main);
        let view = EffectView::initWithEffect(main.alloc::<EffectView>(), Some(&effect));
        view.setUserInteractionEnabled(false);
        view.setAccessibilityElementsHidden(true, main);
        view
    }

    pub(super) fn set_material(view: &EffectView, material: NativeMaterial) {
        let effect = UIBlurEffect::effectWithStyle(material, MainThreadMarker::from(view));
        view.setEffect(Some(&effect));
    }

    pub(super) fn set_mask(view: &EffectView, mask: Option<(CGSize, CFRetained<CGPath>)>) {
        let previous = view.maskView();
        if previous.is_some() {
            view.setMaskView(None);
        }
        let Some((size, path)) = mask else { return };
        let frame = CGRect::new(CGPoint::ZERO, size);
        let mask = previous.and_then(|mask| mask.downcast::<ShapeMask>().ok()).unwrap_or_else(|| {
            let main = MainThreadMarker::from(view);
            // SAFETY: UIKit initializes the view and its shape layer on the main thread.
            unsafe { msg_send![super(main.alloc::<ShapeMask>().set_ivars(())), initWithFrame: frame] }
        });
        mask.setFrame(frame);
        let layer = mask.layer().downcast::<CAShapeLayer>().expect("material mask uses a shape layer");
        layer.setPath(Some(&path));
        // UIKit forwards masks applied directly to the effect view to its internal views.
        view.setMaskView(Some(&mask));
    }

    pub(super) fn place(view: &EffectView, container: &PlatformView, z: f64) {
        if !view.superview().as_deref().is_some_and(|parent| ptr::eq(parent, container)) {
            container.insertSubview_atIndex(view, 0);
        }
        let layer = view.layer();
        if layer.zPosition() != z {
            layer.setZPosition(z);
        }
    }

    pub(super) fn is_flipped(_: &PlatformView) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn placement() -> MaterialPlacement {
        MaterialPlacement {
            id: NodeId::new(1, 1).unwrap(),
            rect: Rect::new(10.0, 10.0, 80.0, 60.0),
            radius: [24.0, 4.0, 0.0, 12.0],
            clip: Rect::new(18.0, 12.0, 40.0, 35.0),
            visible: true,
            material: SurfaceMaterial::Sidebar,
        }
    }

    #[test]
    fn clipped_shape_keeps_the_original_asymmetric_corners() {
        let bounds = CGRect::new(CGPoint::new(30.0, 40.0), CGSize::new(80.0, 60.0));
        let flipped = Geometry::resolve(&placement(), bounds, true).unwrap();
        let unflipped = Geometry::resolve(&placement(), bounds, false).unwrap();
        assert_eq!(flipped.frame, CGRect::new(CGPoint::new(48.0, 52.0), CGSize::new(40.0, 35.0)));
        assert_eq!(unflipped.frame.origin, CGPoint::new(48.0, 53.0));
        assert_eq!(unflipped.mask, flipped.mask);
        let path = flipped.mask.unwrap().path().unwrap();
        let contains = |x, y| {
            // SAFETY: The outline is live and tested without a transform.
            unsafe { CGPath::contains_point(Some(&path), ptr::null(), CGPoint::new(x, y), false) }
        };
        assert!(!contains(0.1, 0.1));
        assert!(contains(1.0, 22.0));
        assert!(contains(39.0, 1.0));
        assert!(!contains(40.1, 22.0));
    }

    #[test]
    fn staging_remains_dirty_until_commit_and_sanitizes_invalid_geometry() {
        let mut materials = SurfaceMaterials::default();
        let mut rounded = placement();
        rounded.radius[1] = f32::NAN;
        let mut invalid = placement();
        invalid.clip.x = f32::INFINITY;
        assert!(materials.stage(&[rounded.clone(), invalid]));
        assert_eq!(materials.staged.len(), 1);
        assert_eq!(materials.staged[0].radius, [24.0, 0.0, 0.0, 12.0]);
        assert!(materials.stage(std::slice::from_ref(&rounded)));
        materials.presented.clone_from(&materials.staged);
        assert!(!materials.stage(&[rounded]));
        assert!(materials.stage(&[]));
    }
}
