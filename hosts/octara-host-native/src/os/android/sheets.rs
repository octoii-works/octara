//! Android child sheets wait for the Jetpack Compose SurfaceView before attaching the renderer.

use super::{AndroidHost, window::WindowState};
use jni::objects::JValue;
use octara::native_controls::NativeControlEvent;
use octara::runtime::SurfaceId;
use octara::{DragIndicatorVisibility, SheetDetent, SheetSpec};
use std::rc::Rc;

impl AndroidHost {
    pub(super) fn prepare_sheet(
        &mut self,
        id: SurfaceId,
        parent: SurfaceId,
        spec: &SheetSpec,
        preferred_height: f32,
    ) -> Result<bool, String> {
        if let Some(sheet) = self.sheets.get(&id) {
            return Ok(sheet.geometry.get().is_some());
        }
        let parent = self.sheets.get(&parent).or_else(|| (self.window.id.get() == Some(parent)).then_some(&self.window));
        let Some(geometry) = parent.and_then(|parent| parent.geometry.get()) else { return Ok(false) };
        let available = geometry.size[1] as f32 / geometry.density;
        let preferred = if preferred_height.is_finite() { preferred_height.clamp(1.0, available.max(1.0)) } else { available };
        let initial = spec.selected_detent.or_else(|| spec.detents.first().copied()).unwrap_or_default();
        let initial_height = initial.resolve(available, preferred);
        let maximum = spec.detents.iter().map(|detent| detent.resolve(available, preferred)).fold(initial_height, f32::max);
        let partial = initial_height <= available * 0.55 && maximum > available * 0.55;
        let display_height = if partial { maximum } else { initial_height };
        let fit_content = initial == SheetDetent::FitContent && !partial;
        let drag_handle = spec.drag_indicator != DragIndicatorVisibility::Hidden;
        let corner = spec.corner_radius.filter(|radius| radius.is_finite() && *radius >= 0.0).unwrap_or(-1.0);
        self.next_sheet = self.next_sheet.checked_add(1).ok_or("Android sheet identities exhausted")?;
        let peer = self.next_sheet;
        let activity = self.activity.as_ref().ok_or("Android Activity is unavailable")?;
        let mut env = activity.vm.attach_current_thread().map_err(|error| error.to_string())?;
        let state = Rc::new(WindowState { peer, fit_content, ..Default::default() });
        state.id.set(Some(id));
        state.active.set(true);
        state.sender.replace(self.window.sender.borrow().clone());
        self.sheets.insert(id, state);
        if let Err(error) = env.call_method(
            activity.object.as_obj(),
            "openOctaraSheet",
            "(JFZZF)V",
            &[
                JValue::Long(peer),
                JValue::Float(display_height),
                JValue::Bool(u8::from(partial)),
                JValue::Bool(u8::from(drag_handle)),
                JValue::Float(corner),
            ],
        ) {
            self.sheets.remove(&id);
            let _ = env.exception_clear();
            return Err(format!("Could not mount the Android sheet: {error}"));
        }
        Ok(false)
    }

    pub(super) fn peers(&self) -> impl Iterator<Item = &Rc<WindowState>> {
        std::iter::once(&self.window).chain(self.sheets.values())
    }

    pub(super) fn emit_editor(&self, incarnation: i64, event: NativeControlEvent) -> Result<(), String> {
        if let Some(window) = self.peers().find(|window| window.overlay.is_current(incarnation as u64)) {
            return window.overlay.emit(incarnation, event);
        }
        Ok(())
    }

    pub(super) fn peer(&self, peer: i64) -> Option<Rc<WindowState>> {
        if peer == 0 {
            return Some(self.window.clone());
        }
        self.sheets.values().find(|sheet| sheet.peer == peer).cloned()
    }
}
