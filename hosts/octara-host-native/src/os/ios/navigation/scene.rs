//! UIKit scene geometry and actions for the app-managed navigation chrome.

use super::super::{IosWindow, scene};
use crate::os::{SurfaceScene, WindowChromeHost, WindowHostEvent};
use octara_core::model::{
    scene::geometry::{Rect, SurfaceViewport},
    scene::identity::TargetGuard,
    surface::surface::SurfaceChrome,
};

impl WindowChromeHost for IosWindow {
    fn apply_window_chrome(&mut self, chrome: &SurfaceChrome) {
        self.bars.update(&self.content, chrome.nav_bar.as_ref(), chrome.tab_bar.as_ref());
    }
}

impl SurfaceScene for IosWindow {
    fn viewport(&self, fallback: SurfaceViewport) -> SurfaceViewport {
        let Some(mut viewport) = self.content.viewport() else {
            // UIKit can briefly clear the root view's bounds while showing the window.
            return self.last_viewport.borrow().clone().unwrap_or(fallback);
        };
        let insets = self.bars.layout(&self.content);
        if insets.top > 0.0 || insets.bottom > 0.0 {
            let base = viewport.safe_area.unwrap_or(Rect::new(0.0, 0.0, viewport.size.width, viewport.size.height));
            viewport.safe_area = Some(Rect::new(base.x, base.y + insets.top, base.w, (base.h - insets.top - insets.bottom).max(0.0)));
        }
        self.last_viewport.replace(Some(viewport.clone()));
        viewport
    }

    fn keyboard_open(&self) -> bool {
        scene::keyboard_inset(&self.content) > 0.0
    }

    fn sync_back(&mut self, owner: Option<TargetGuard>) {
        self.sync_modal_back(owner);
    }

    fn did_present(&mut self) {
        if let Some(back) = &mut self.back {
            back.did_present();
        }
    }

    fn set_suspended(&mut self, suspended: bool) {
        self.suspended = suspended;
        if suspended {
            self.modals.interrupt();
        }
        self.refresh_activity();
    }

    fn drain_scene_events(&mut self, out: &mut Vec<WindowHostEvent>) {
        self.refresh_activity();
        self.restore_modal_back();
        if !self.owns_presentation()
            && let Some(back) = &mut self.back
        {
            back.drain(out);
        }
    }
}
