use objc2::{MainThreadMarker, rc::Retained};
use objc2_ui_kit::UIViewController;
use octara::module::{ModuleCallCx, ModuleError, RawNativeSurface};

use super::lease::Restore;

pub(crate) fn presenter(cx: &ModuleCallCx<'_>) -> Result<(MainThreadMarker, Retained<UIViewController>), ModuleError> {
    let mtm = MainThreadMarker::new().ok_or(ModuleError::Unavailable)?;
    let Some(RawNativeSurface::UiKit { ui_view_controller, .. }) = cx.surface().and_then(|surface| surface.raw_native()) else {
        return Err(ModuleError::Unavailable);
    };
    // SAFETY: The host lends this live presenter only on its owning UIKit thread.
    let presenter = unsafe { Retained::retain(ui_view_controller.cast::<UIViewController>().as_ptr()) }.ok_or(ModuleError::Unavailable)?;
    if presenter.view().and_then(|view| view.window()).is_none() {
        return Err(ModuleError::Unavailable);
    }
    if presenter.presentedViewController().is_some() {
        return Err(ModuleError::Busy);
    }
    Ok((mtm, presenter))
}

pub(crate) fn present<D: 'static>(presenter: &UIViewController, controller: Retained<UIViewController>, delegate: D) -> Restore {
    // Make dismissals explicit through the view controller's own controls and delegate.
    controller.setModalInPresentation(true);
    presenter.presentViewController_animated_completion(&controller, true, None);
    Restore::new(move || {
        if controller.presentingViewController().is_some() {
            controller.dismissViewControllerAnimated_completion(false, None);
        }
        drop(delegate);
    })
}
