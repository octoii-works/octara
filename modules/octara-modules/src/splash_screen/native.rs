use super::{HoldUntilFirstFrame, ID};
use crate::platform::{
    completion::{self, Completion},
    lease::Restore,
};
use octara::SurfaceId;
use octara::module::{
    CallTicket, HostLifecycleEvent, HostLifecycleHook, HostSurfaceKind, ModuleCallCx, ModuleError, ModuleId, ModuleLifecycleCx,
    OctaraModule,
};
use std::{
    any::Any,
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex},
};

#[derive(Default)]
struct State {
    presented: BTreeSet<SurfaceId>,
    held: BTreeMap<SurfaceId, (CallTicket, Completion<()>)>,
}

struct Splash(Arc<Mutex<State>>);

pub fn module() -> impl OctaraModule {
    Splash(Arc::default())
}

impl OctaraModule for Splash {
    fn id(&self) -> ModuleId {
        ID
    }

    fn lifecycle_hooks(&mut self) -> Vec<Box<dyn HostLifecycleHook>> {
        vec![Box::new(FirstFrame(self.0.clone()))]
    }

    fn call(&mut self, ticket: CallTicket, request: Box<dyn Any>, cx: &mut ModuleCallCx<'_>) {
        let result = cx.downcast::<HoldUntilFirstFrame>(request).and_then(|_| self.hold(ticket, cx));
        if let Err(error) = result {
            let _ = cx.reply_erased(Err(error));
        }
    }
}

impl Splash {
    fn hold(&self, ticket: CallTicket, cx: &mut ModuleCallCx<'_>) -> Result<(), ModuleError> {
        let window = cx.window().ok_or(ModuleError::Unavailable)?;
        let supported = match cx.host_kind() {
            HostSurfaceKind::Ios => cfg!(all(feature = "platform", target_os = "ios")),
            HostSurfaceKind::Android => cfg!(all(feature = "platform", target_os = "android")),
            _ => false,
        };
        if !supported {
            return Err(ModuleError::Unavailable);
        }

        let state = self.0.lock().expect("startup cover state");
        if state.presented.contains(&window) {
            return cx.reply::<HoldUntilFirstFrame>(Ok(()));
        }
        if state.held.contains_key(&window) {
            return Err(ModuleError::Busy);
        }
        drop(state);

        let cover = cover(cx)?;
        let (complete, receive) = Completion::channel();
        self.0.lock().expect("startup cover state").held.insert(window, (ticket, complete));
        let state = self.0.clone();
        let restore = Restore::new(move || {
            let mut state = state.lock().expect("startup cover state");
            if state.held.get(&window).is_some_and(|(current, _)| *current == ticket) {
                state.held.remove(&window);
            }
            drop(state);
            drop(cover);
        });
        completion::wait::<HoldUntilFirstFrame>(cx, ticket, receive, restore)
    }
}

struct FirstFrame(Arc<Mutex<State>>);

impl HostLifecycleHook for FirstFrame {
    fn on_lifecycle(&mut self, event: &HostLifecycleEvent, _: &mut ModuleLifecycleCx<'_>) {
        match event {
            HostLifecycleEvent::FirstFramePresented { window } => {
                let callback = {
                    let mut state = self.0.lock().expect("startup cover state");
                    state.presented.insert(*window);
                    state.held.remove(window)
                };
                if let Some((_, callback)) = callback {
                    callback.finish(Ok(()));
                }
            }
            HostLifecycleEvent::WindowDetached { window } => {
                let mut state = self.0.lock().expect("startup cover state");
                state.presented.remove(window);
                state.held.remove(window);
            }
            _ => {}
        }
    }
}

fn cover(cx: &ModuleCallCx<'_>) -> Result<Restore, ModuleError> {
    match cx.host_kind() {
        #[cfg(all(feature = "platform", target_os = "ios"))]
        HostSurfaceKind::Ios => ios(cx),
        #[cfg(all(feature = "platform", target_os = "android"))]
        HostSurfaceKind::Android => crate::platform::android::hold(cx, "octaraModuleHoldSplash", None),
        _ => Err(ModuleError::Unavailable),
    }
}

#[cfg(all(feature = "platform", target_os = "ios"))]
fn ios(cx: &ModuleCallCx<'_>) -> Result<Restore, ModuleError> {
    use objc2::MainThreadMarker;
    use objc2_ui_kit::{UIColor, UIView, UIViewAutoresizing, UIViewController};
    use octara::module::RawNativeSurface;

    let mtm = MainThreadMarker::new().ok_or(ModuleError::Unavailable)?;
    let Some(RawNativeSurface::UiKit { ui_view_controller, .. }) = cx.surface().and_then(|surface| surface.raw_native()) else {
        return Err(ModuleError::Unavailable);
    };
    // SAFETY: The host vends a live controller on the UIKit thread.
    let presenter: &UIViewController = unsafe { ui_view_controller.cast().as_ref() };
    let host = presenter.view().ok_or(ModuleError::Unavailable)?;
    let view = UIView::initWithFrame(mtm.alloc(), host.bounds());
    view.setAutoresizingMask(UIViewAutoresizing::FlexibleWidth | UIViewAutoresizing::FlexibleHeight);
    view.setBackgroundColor(Some(&UIColor::whiteColor()));
    host.addSubview(&view);
    Ok(Restore::new(move || view.removeFromSuperview()))
}
