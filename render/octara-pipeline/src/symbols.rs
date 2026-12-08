//! Platform symbol resolution and reusable renderer resources.

use octara_core::model::scene::geometry::Size;
use octara_core::model::scene::paint::{Image, SymbolIcon, SymbolRendering, SymbolScale, SymbolWeight, VectorIcon};
use octara_core::model::surface::host::capabilities::HostSurfaceKind;
use rustc_hash::FxHashMap;
use std::sync::Arc;

/// Paint data supplied by a native symbol provider. Raster pixels use straight alpha.
#[derive(Clone)]
pub enum ResolvedSymbol {
    Vector(VectorIcon),
    Raster { size: Size, image: Image, tint: bool },
}

impl ResolvedSymbol {
    pub(crate) fn logical_size(&self, points: f32) -> Size {
        match self {
            Self::Vector(vector) if !vector.view_box.is_empty() => {
                let view = vector.view_box;
                let ratio = points / view.w.max(view.h);
                Size::new(view.w * ratio, view.h * ratio)
            }
            Self::Vector(_) => Size::new(points, points),
            Self::Raster { size, .. } => *size,
        }
    }
}

/// Supplies native platform artwork on the projection thread.
pub trait SymbolResolver {
    fn surface(&self) -> HostSurfaceKind;
    fn resolve(&self, symbol: &SymbolIcon, points: f32, backing_scale: f32) -> Option<ResolvedSymbol>;
}

#[derive(Default)]
pub(crate) struct SymbolCache {
    resolver: Option<Box<dyn SymbolResolver>>,
    entries: FxHashMap<SymbolKey, Option<ResolvedSymbol>>,
    raster_bytes: usize,
}

#[derive(PartialEq, Eq, Hash)]
struct SymbolKey {
    name: Arc<str>,
    points: u16,
    backing_scale: u16,
    weight: SymbolWeight,
    scale: SymbolScale,
    rendering: RenderingKey,
}

#[derive(PartialEq, Eq, Hash)]
enum RenderingKey {
    Monochrome,
    Hierarchical,
    Palette(Vec<[u32; 4]>),
    Multicolor,
}

impl SymbolCache {
    pub(crate) fn new(resolver: impl SymbolResolver + 'static) -> Self {
        Self { resolver: Some(Box::new(resolver)), ..Self::default() }
    }

    pub(crate) fn surface(&self) -> HostSurfaceKind {
        self.resolver.as_deref().map_or(HostSurfaceKind::Headless, SymbolResolver::surface)
    }

    pub(crate) fn resolve(&mut self, symbol: &SymbolIcon, points: f32, backing_scale: f32) -> Option<ResolvedSymbol> {
        let resolver = self.resolver.as_deref()?;
        let name = match resolver.surface() {
            HostSurfaceKind::MacOs | HostSurfaceKind::Ios => symbol.apple.clone(),
            HostSurfaceKind::Linux => symbol.linux.clone(),
            HostSurfaceKind::Windows => symbol.windows.map(|code| Arc::from(code.to_string())),
            HostSurfaceKind::Android => symbol.android.clone(),
            HostSurfaceKind::Web | HostSurfaceKind::Tui | HostSurfaceKind::Headless => None,
        }?;
        let rendering = match &symbol.rendering {
            SymbolRendering::Monochrome => RenderingKey::Monochrome,
            SymbolRendering::Hierarchical => RenderingKey::Hierarchical,
            SymbolRendering::Palette(colors) => {
                RenderingKey::Palette(colors.iter().map(|color| color.components.map(f32::to_bits)).collect())
            }
            SymbolRendering::Multicolor => RenderingKey::Multicolor,
        };
        let points = (points.clamp(0.25, 512.0) * 4.0).round() as u16;
        let backing_scale = (backing_scale.clamp(0.0625, 8.0) * 16.0).round() as u16;
        let key = SymbolKey { name, points, backing_scale, weight: symbol.weight, scale: symbol.scale, rendering };
        if let Some(hit) = self.entries.get(&key) {
            return hit.clone();
        }
        let resolved = resolver.resolve(symbol, f32::from(points) / 4.0, f32::from(backing_scale) / 16.0);
        let raster_bytes = match resolved.as_ref() {
            Some(ResolvedSymbol::Raster { image, .. }) => image.frame().rgba.len(),
            _ => 0,
        };
        const CACHE_BYTES: usize = 24 * 1024 * 1024;
        if self.entries.len() >= 512 || self.raster_bytes.saturating_add(raster_bytes) > CACHE_BYTES {
            self.entries.clear();
            self.raster_bytes = 0;
        }
        self.raster_bytes += raster_bytes;
        self.entries.insert(key, resolved.clone());
        resolved
    }
}
