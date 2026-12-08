//! UIKit frame pacing and transactional native-view placement.

use super::{FrameClockActivity, IosWindow};
use crate::os::{Drawable, DrawableAcquisition, RenderSurface, SurfacePresenter};
use objc2_quartz_core::CATransaction;
use octara_render::OutputColor;

impl SurfacePresenter for IosWindow {
    fn externally_paced(&self) -> bool {
        self.clock.is_some()
    }

    fn set_frame_clock_activity(&mut self, activity: FrameClockActivity) {
        if let Some(clock) = &mut self.clock {
            clock.set_activity(activity);
        }
    }

    fn surface_will_reconfigure(&mut self) -> bool {
        if let Some(clock) = &self.clock {
            clock.discard_drawable();
        }
        self.layer.setPresentsWithTransaction(false);
        true
    }

    fn set_transactional_presentation(&mut self, _: u64, transactional: bool, resizing: bool) {
        self.transactional = transactional || resizing || self.materials.needs_transaction(self.content.native_container());
    }

    fn try_acquire_drawable(
        &mut self,
        surface: &RenderSurface,
        color: OutputColor,
        display_target: Option<std::time::Instant>,
    ) -> DrawableAcquisition {
        if let Some(clock) = &self.clock {
            // A layer attached to CAMetalDisplayLink supplies its drawables through the update.
            return display_target
                .and_then(|target| clock.take_drawable(target))
                .map_or(DrawableAcquisition::WaitingForClock, |drawable| {
                    surface.acquire_display_update(drawable, color, self.transactional)
                });
        }
        surface.acquire_with_transaction(color, self.transactional)
    }

    fn present_with_native_views(
        &mut self,
        drawable: Drawable,
        _: u64,
        commit_native_views: &mut dyn FnMut(),
    ) -> Result<octara_render::presentation::DrawablePresent, String> {
        if !self.transactional {
            return drawable.present();
        }
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        let _transaction = std::mem::DropGuard::new((), |()| CATransaction::commit());
        let presented = drawable.present()?;
        if presented.is_presented() {
            self.materials.present(self.content.native_container());
            // Make the successor eligible for focus before releasing the outgoing responder.
            self.overlays.present_active(self.content.overlay_container());
            commit_native_views();
            self.overlays.release_retired();
        }
        Ok(presented)
    }
}
