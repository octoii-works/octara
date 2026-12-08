//! Clears the canvas where the OS underlay owns the background.

use super::{CutoutDraw, DrawPayload, EmitError, Emitter, PaintFrame, Transform2D, resolve_clip};

pub(super) fn cutouts(sample: &PaintFrame<'_>, emitter: &mut Emitter<'_>, clips: &[u32]) -> Result<(), EmitError> {
    for &node in &sample.material_cutouts {
        let geometry = &sample.geometry.nodes[node];
        let transform = emitter.writer.push_transform(Transform2D { opacity: 1.0, ..geometry.transform })?;
        let rect = geometry.local;
        emitter.draw(
            rect,
            resolve_clip(geometry.clip, clips),
            transform,
            [0; 2],
            DrawPayload::Cutout(CutoutDraw { radii: rect.corner_radii(geometry.corners), depth: 0.0, flags: 0 }),
        )?;
    }
    Ok(())
}
