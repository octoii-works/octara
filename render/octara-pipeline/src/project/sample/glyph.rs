//! Physical pixel placement for the glyph atlas.

use octara_core::model::{
    scene::geometry::{Point, Rect},
    surface::surface::TextHintingPreference,
};
use octara_render::frame::{
    PackedColor,
    assets::{FontInstanceKey, GlyphHintMode, GlyphPixels, HintSpec},
    unpack_half4,
};

#[cfg(all(target_os = "macos", feature = "system-fonts"))]
pub(super) fn native_dark_text_grade(font: &FontInstanceKey, size: f32) -> Option<Box<FontInstanceKey>> {
    use skrifa::{FontRef, MetadataProvider, Tag, string::StringId};

    // The 2× macOS reference uses SFNS Regular. SFNS's grade changes the
    // outlines while keeping their advances and the authored weight.
    let strength = (size - 11.0).min(14.0 - size).clamp(0.0, 1.0);
    if strength <= 0.0 || font.embolden || font.skew != 0.0 {
        return None;
    }
    let face = FontRef::from_index(font.face.data.as_ref(), font.face.index).ok()?;
    let axes = face.axes();
    let weight = axes.get_by_tag(Tag::new(b"wght"))?;
    let grade = axes.get_by_tag(Tag::new(b"GRAD"))?;
    let coord = |index| font.coords.get(index).copied().unwrap_or_default();
    if weight.default_value() != 400.0 || grade.default_value() != 400.0 || coord(weight.index()) != 0 || coord(grade.index()) != 0 {
        return None;
    }
    let name = face.localized_strings(StringId::POSTSCRIPT_NAME).english_or_first()?;
    if !name.chars().eq(".SFNS-Regular".chars()) {
        return None;
    }

    // A 120-point grade increase matches the reference's integrated ink at
    // 12–13 pt with the existing linear-light coverage compensation.
    let grade_coord = axes.location([("GRAD", 400.0 + 120.0 * strength)]).coords()[grade.index()].to_bits();
    let mut font = font.clone();
    font.coords.resize(axes.len(), 0);
    font.coords[grade.index()] = grade_coord;
    Some(Box::new(font))
}

#[cfg(not(all(target_os = "macos", feature = "system-fonts")))]
pub(super) fn native_dark_text_grade(_: &FontInstanceKey, _: f32) -> Option<Box<FontInstanceKey>> {
    None
}

pub(super) fn uses_native_dark_text_grade(ink: PackedColor, ppem: f32) -> bool {
    let [r, g, b, a] = unpack_half4(ink);
    (21.0..=28.0).contains(&ppem) && a == 1.0 && 0.2126 * r + 0.7152 * g + 0.0722 * b <= 0.03
}

#[derive(Clone, Copy)]
pub(super) struct PixelGrid {
    origin: [f32; 2],
    scale: f32,
    ppem: u16,
    phases: u8,
    mode: GlyphHintMode,
}

impl PixelGrid {
    pub(super) fn for_glyph_run(
        matrix: [f32; 6],
        device_scale: f32,
        size: f32,
        animated: bool,
        hinting: TextHintingPreference,
    ) -> Option<Self> {
        let [xx, yx, xy, yy, tx, ty] = matrix;
        let scale = xx * device_scale;
        let physical_size = size * scale;
        if animated
            || xx <= 0.0
            || yy <= 0.0
            || yx.abs() >= 1e-4
            || xy.abs() >= 1e-4
            || (xx - yy).abs() >= 1e-4
            || !(6.0..=48.0).contains(&physical_size)
        {
            return None;
        }
        let ppem = physical_size.round() as u16;
        let phases = match ppem {
            ..=20 => 4,
            21..=36 => 2,
            _ => 1,
        };
        let mode = if physical_size > 28.0 {
            GlyphHintMode::None
        } else {
            match hinting {
                TextHintingPreference::Auto if scale < 1.75 => GlyphHintMode::SmoothLight,
                TextHintingPreference::Slight => GlyphHintMode::SmoothLight,
                TextHintingPreference::Full => GlyphHintMode::SmoothNormal,
                TextHintingPreference::None | TextHintingPreference::Auto => GlyphHintMode::None,
            }
        };
        Some(Self { origin: [tx * device_scale, ty * device_scale], scale, ppem, phases, mode })
    }

    pub(super) fn physical_x(self, point: Point) -> f32 {
        point.x * self.scale + self.origin[0]
    }

    pub(super) fn spec(self, point: Point) -> HintSpec {
        let phases = f32::from(self.phases);
        let x = self.physical_x(point);
        let phase = (x * phases).round().rem_euclid(phases) as u8;
        HintSpec { ppem_px: self.ppem, subpixel_x: phase * (4 / self.phases), mode: self.mode }
    }

    pub(super) fn rect(self, point: Point, pixel: GlyphPixels) -> Rect {
        let [ox, oy] = self.origin;
        let baseline = point.x * self.scale + ox;
        // Keep the resident phase as close as possible to the authored position,
        // including when the phase belongs to the preceding or following cell.
        let x = (baseline - f32::from(pixel.subpixel_x) * 0.25).round();
        let y = (point.y * self.scale + oy).round();
        Rect::new(
            (x + pixel.origin[0] as f32 - ox) / self.scale,
            (y + pixel.origin[1] as f32 - oy) / self.scale,
            pixel.size[0] as f32 / self.scale,
            pixel.size[1] as f32 / self.scale,
        )
    }
}
