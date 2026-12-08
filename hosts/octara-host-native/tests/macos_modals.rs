//! Exercises AppKit modal appearance and one-shot completion on the main thread.

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() -> Result<(), octara_host_native::ShellError> {
    macos::run()
}

#[cfg(target_os = "macos")]
mod macos {
    use objc2::{MainThreadMarker, rc::Retained};
    use objc2_app_kit::{NSApplication, NSButton, NSColor, NSColorPanel, NSDatePicker, NSView};
    use objc2_core_graphics::{CGDisplayIsActive, CGMainDisplayID, CGSessionCopyCurrentDictionary};
    use objc2_foundation::NSDate;
    use octara::prelude::*;
    use octara_host_native::{ShellError, ShellFrames, ShellHook, run_app_with_hook};
    use std::{
        cell::Cell,
        rc::Rc,
        time::{Duration, Instant},
    };

    const TITLE: &str = "Octara native modality test";
    const DATE: i64 = 1_700_000_040;
    const POSITION: Point = Point::new(90.0, 100.0);

    pub(super) fn run() -> Result<(), ShellError> {
        let display = CGMainDisplayID();
        if CGSessionCopyCurrentDictionary().is_none() || display == 0 || !CGDisplayIsActive(display) {
            eprintln!("Skipping AppKit modal tests without a desktop display");
            return Ok(());
        }
        let options = SurfaceOptions {
            presentation: SurfacePresentation { title: TITLE.into(), ..Default::default() },
            viewport: SurfaceViewport { size: Size::new(340.0, 280.0), ..Default::default() },
            ..Default::default()
        };
        let definition = AppDefinition::new().surface(SurfaceDefinition::new(options, |_| text("Native modal test")));
        run_app_with_hook(definition, Probe { stage: Stage::Start, start: Instant::now() })?;
        println!("AppKit alert, date picker, and color picker round trips verified");
        Ok(())
    }

    #[derive(Debug)]
    enum Stage {
        Start,
        Alert(Rc<Cell<Option<Option<usize>>>>),
        Date(Rc<Cell<Option<Option<i64>>>>),
        Color(Rc<Cell<Option<Option<Color>>>>),
        Finished,
    }

    struct Probe {
        stage: Stage,
        start: Instant,
    }

    impl ShellHook for Probe {
        fn tick(&mut self, app: &mut App, frames: &ShellFrames<'_>) -> Result<Option<Duration>, ShellError> {
            let Some((&window, _)) = app.runtime().windows().find(|(_, window)| window.presentation().title.as_ref() == TITLE) else {
                return Ok(Some(Duration::from_millis(10)));
            };
            let mtm = MainThreadMarker::new().unwrap();
            let application = NSApplication::sharedApplication(mtm);
            let windows = application.windows();
            assert!(self.start.elapsed() < Duration::from_secs(15), "AppKit modal probe timed out at {:?}", self.stage);
            match &self.stage {
                Stage::Start if frames.presented(window).is_some_and(|frame| frame.gpu_complete) => {
                    let result = Rc::new(Cell::new(None));
                    let capture = result.clone();
                    app.update_surface(window, |w| {
                        w.alert(
                            AlertLevel::Info,
                            "Verify one-shot results",
                            None,
                            vec![AlertButton::new("Cancel").role(MenuItemRole::Cancel), AlertButton::new("Continue")],
                            move |_, result| capture.set(Some(result)),
                        );
                    })
                    .unwrap();
                    self.stage = Stage::Alert(result);
                }
                Stage::Alert(result) => match result.get() {
                    Some(result) => {
                        assert_eq!(result, Some(1));
                        let result = Rc::new(Cell::new(None));
                        let capture = result.clone();
                        app.update_surface(window, |w| {
                            w.pick_date(DatePickerSpec::new(DATE - 86_400), POSITION, move |_, result| capture.set(Some(result)));
                        })
                        .unwrap();
                        self.stage = Stage::Date(result);
                    }
                    None => {
                        if let Some(button) = windows.iter().find_map(|window| {
                            let sheet = window.attachedSheet()?;
                            let content = sheet.contentView()?;
                            find_button(&content, "Continue")
                        }) {
                            click(&button);
                        }
                    }
                },
                Stage::Date(result) => match result.get() {
                    Some(result) => {
                        assert_eq!(result, Some(DATE));
                        let result = Rc::new(Cell::new(None));
                        let capture = result.clone();
                        app.update_surface(window, |w| {
                            w.pick_color(ColorPickerSpec::new(Color::WHITE), POSITION, move |_, result| capture.set(Some(result)));
                        })
                        .unwrap();
                        self.stage = Stage::Color(result);
                    }
                    None => {
                        if let Some((picker, done)) = windows.iter().find_map(|window| {
                            let content = window.contentView()?;
                            Some((find_date(&content)?, find_button(&content, "Done")?))
                        }) {
                            picker.setDateValue(&NSDate::dateWithTimeIntervalSince1970(DATE as f64));
                            click(&done);
                        }
                    }
                },
                Stage::Color(result) => match result.get() {
                    Some(result) => {
                        let expected = [0.25, 0.5, 0.75, 1.0];
                        let measured = result.expect("color picker selection");
                        assert!(expected.into_iter().zip(measured.components).all(|(a, b)| (a - b).abs() < 1.0e-5));
                        app.update_surface(window, |w| w.close_surface(window)).unwrap();
                        self.stage = Stage::Finished;
                    }
                    None => {
                        let panel = NSColorPanel::sharedColorPanel(mtm);
                        if panel.isVisible()
                            && let Some(button) = panel.accessoryView().and_then(|view| find_button(&view, "Done"))
                        {
                            panel.setColor(&NSColor::colorWithSRGBRed_green_blue_alpha(0.25, 0.5, 0.75, 1.0));
                            click(&button);
                        }
                    }
                },
                _ => {}
            }
            Ok(Some(Duration::from_millis(10)))
        }
    }

    fn click(button: &NSButton) {
        // SAFETY: These live AppKit buttons have targets supplied by the modal host.
        unsafe { button.performClick(None) };
    }

    fn find_button(view: &NSView, title: &str) -> Option<Retained<NSButton>> {
        view.subviews().iter().find_map(|child| match child.downcast::<NSButton>() {
            Ok(button) if button.title().to_string() == title => Some(button),
            Ok(_) => None,
            Err(child) => find_button(&child, title),
        })
    }

    fn find_date(view: &NSView) -> Option<Retained<NSDatePicker>> {
        view.subviews().iter().find_map(|child| match child.downcast::<NSDatePicker>() {
            Ok(picker) => Some(picker),
            Err(child) => find_date(&child),
        })
    }
}
