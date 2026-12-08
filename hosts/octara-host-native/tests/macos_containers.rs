//! Runs independently rendered AppKit containers against the desktop compositor.

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() -> Result<(), octara_host_native::ShellError> {
    macos::run()
}

#[cfg(target_os = "macos")]
mod macos {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSApplication, NSView, NSWindow};
    use objc2_core_graphics::{CGDisplayIsActive, CGMainDisplayID, CGSessionCopyCurrentDictionary};
    use objc2_quartz_core::CAMetalLayer;
    use octara::prelude::*;
    use octara::{SurfaceActions, SurfaceId};
    use octara_host_native::{ShellError, ShellFrames, ShellHook, run_app_with_hook};
    use std::time::{Duration, Instant};

    const PARENT: &str = "Octara native containers";

    pub(super) fn run() -> Result<(), ShellError> {
        if CGSessionCopyCurrentDictionary().is_none() || !CGDisplayIsActive(CGMainDisplayID()) {
            eprintln!("Skipping AppKit container tests without a desktop display");
            return Ok(());
        }
        let definition = AppDefinition::new().surface(SurfaceDefinition::new(options(PARENT, 360.0, 260.0), |_| text(PARENT)));
        run_app_with_hook(definition, Probe { start: Instant::now(), stage: Stage::Parent })?;
        println!("AppKit sheet and popover presented independent Metal frames");
        Ok(())
    }

    fn options(title: &str, width: f32, height: f32) -> SurfaceOptions {
        SurfaceOptions {
            presentation: SurfacePresentation { title: title.into(), ..Default::default() },
            viewport: SurfaceViewport { size: Size::new(width, height), ..Default::default() },
            ..Default::default()
        }
    }

    enum Stage {
        Parent,
        Sheet(SurfaceId, usize),
        Popover(SurfaceId, usize),
        Finished,
    }

    struct Probe {
        start: Instant,
        stage: Stage,
    }

    impl ShellHook for Probe {
        fn tick(&mut self, app: &mut App, frames: &ShellFrames<'_>) -> Result<Option<Duration>, ShellError> {
            if matches!(self.stage, Stage::Finished) {
                return Ok(None);
            }
            assert!(self.start.elapsed() < Duration::from_secs(12), "AppKit container presentation timed out");
            let Some((&parent, _)) = app.runtime().windows().find(|(_, window)| window.presentation().title.as_ref() == PARENT) else {
                return Ok(Some(Duration::from_millis(15)));
            };
            let application = NSApplication::sharedApplication(MainThreadMarker::new().unwrap());
            let windows = application.windows();
            let Some(native) = windows.iter().find(|window| window.title().to_string() == PARENT) else {
                return Ok(Some(Duration::from_millis(15)));
            };
            let complete = |window| frames.presented(window).is_some_and(|frame| frame.gpu_complete);
            match self.stage {
                Stage::Parent if complete(parent) => {
                    let layer = layer_address(&native).expect("parent layer");
                    let child = open(
                        app,
                        parent,
                        "RFC sheet",
                        SurfaceKind::Sheet {
                            parent,
                            spec: SheetSpec {
                                detents: vec![SheetDetent::FitContent],
                                selected_detent: Some(SheetDetent::FitContent),
                                drag_indicator: DragIndicatorVisibility::Visible,
                                ..Default::default()
                            },
                        },
                    );
                    self.stage = Stage::Sheet(child, layer);
                }
                Stage::Sheet(child, parent_layer) if complete(child) => {
                    let window = native.attachedSheet().expect("real AppKit sheet");
                    assert_ne!(layer_address(&window).expect("sheet layer"), parent_layer);
                    let height = window.contentRectForFrameRect(window.frame()).size.height;
                    assert!((height - 72.0).abs() <= 1.0, "FitContent sheet height is {height}");
                    app.update_surface(parent, |write| write.close_surface(child)).unwrap();
                    let child = open(
                        app,
                        parent,
                        "RFC popover",
                        SurfaceKind::Popover {
                            parent,
                            anchor: Rect::new(48.0, 45.0, 18.0, 18.0),
                            spec: PopoverSpec { edge: PopoverEdge::Bottom },
                        },
                    );
                    self.stage = Stage::Popover(child, parent_layer);
                }
                Stage::Popover(child, parent_layer) if complete(child) => {
                    assert!(
                        windows
                            .iter()
                            .filter(|window| window.isVisible())
                            .filter_map(|window| layer_address(&window))
                            .any(|layer| layer != parent_layer),
                        "the native popover owns a second onscreen Metal surface"
                    );
                    assert_eq!(layer_address(&native), Some(parent_layer));
                    app.update_surface(parent, |write| write.close_surface(parent)).unwrap();
                    assert!(app.runtime().surface(child).is_none(), "parent close retires the popover");
                    self.stage = Stage::Finished;
                }
                _ => {}
            }
            Ok(Some(Duration::from_millis(15)))
        }
    }

    fn open(app: &mut App, parent: SurfaceId, title: &'static str, kind: SurfaceKind) -> SurfaceId {
        let mut options = options(title, 240.0, 160.0);
        options.kind = kind;
        app.update_surface(parent, move |write| write.open_surface(options, move |_| text(title).height(72.0))).unwrap()
    }

    fn layer_address(window: &NSWindow) -> Option<usize> {
        metal(&*window.contentView()?)
    }

    fn metal(view: &NSView) -> Option<usize> {
        if let Some(layer) = view.layer().and_then(|layer| layer.downcast::<CAMetalLayer>().ok()) {
            return Some(std::ptr::from_ref(&*layer).addr());
        }
        view.subviews().iter().find_map(|view| metal(&view))
    }
}
