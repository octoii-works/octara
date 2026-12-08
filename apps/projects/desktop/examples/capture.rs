//! Capture Projects reference frames into the supplied directory on macOS.
//!
//! `cargo run -p octara-projects-desktop --example capture -- /path/to/output`
//! Add `--system-dark` to source the dark main frame's appearance from macOS.
//! Add `--overlays` to capture the sheet, alert, and edge-popover matrix.
//! Use `capture --live light` or `capture --live dark` to open the seeded Projects
//! window in AppKit for a `screencapture -l` readback.

fn main() -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(target_os = "macos")]
    {
        macos::run()
    }

    #[cfg(not(target_os = "macos"))]
    {
        Err("Projects reference captures require macOS and Metal".into())
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use octara::prelude::*;
    use octara::{CaptureSource, Input, InteractionEvent, Picture};
    use octara_inspect::{AgentAction, AgentCommand, AgentRequest, HeadlessDriver, driver::PaintedCapture, protocol::TreeSnapshot};
    use octara_render_metal::{MetalFrameSession, RenderDevice};
    use std::{error::Error, fs, path::PathBuf, process::Command, time::Duration};

    const SCALE: f32 = 2.0;

    struct Case {
        name: &'static str,
        scheme: ColorScheme,
        size: Option<Size>,
        scene: Scene,
        accent: Option<Color>,
    }

    #[derive(Clone, Copy)]
    enum Scene {
        Workspace,
        Modal(&'static str),
        DeleteAlert,
        EdgePopover,
        CompactSheet,
    }

    pub fn run() -> Result<(), Box<dyn Error>> {
        let mut args = std::env::args_os().skip(1);
        let first = args.next().ok_or("supply a capture directory or --live [light|dark]")?;
        if first == "--live" {
            let scheme = match args.next().as_deref().and_then(std::ffi::OsStr::to_str) {
                Some("light") if args.next().is_none() => ColorScheme::Light,
                Some("dark") if args.next().is_none() => ColorScheme::Dark,
                _ => return Err("usage: capture --live light|dark".into()),
            };
            let app = octara_projects_desktop::startup().map_windows(move |window| {
                window.configure_options(move |options| {
                    options.viewport.size = Size::new(1230.0, 840.0);
                    options.presentation.theme = Theme::system(scheme);
                })
            });
            octara_host_native::run_app(app)?;
            return Ok(());
        }
        let directory = PathBuf::from(first);
        let cases = match args.next() {
            None => workspace_cases(ColorScheme::Dark),
            Some(flag) if flag == "--system-dark" && args.next().is_none() => workspace_cases(system_dark_scheme()?),
            Some(flag) if flag == "--overlays" && args.next().is_none() => overlay_cases(),
            Some(_) => return Err("usage: capture OUTPUT_DIR [--system-dark | --overlays]".into()),
        };
        fs::create_dir_all(&directory)?;

        let mut session = MetalFrameSession::new(RenderDevice::system_default_frame()?)?;
        let mut capture = PaintedCapture::new(move |frame, assets| session.capture(frame, assets).map_err(|error| error.to_string()));
        for case in cases {
            let picture = paint(&mut capture, &case).map_err(|error| format!("{}: {error}", case.name))?;
            let path = directory.join(format!("{}.png", case.name));
            let mut encoder = png::Encoder::new(fs::File::create(&path)?, picture.width(), picture.height());
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header()?;
            writer.write_image_data(picture.rgba())?;
            writer.finish()?;
            println!("{}", path.display());
        }
        Ok(())
    }

    impl Case {
        fn new(name: &'static str, scheme: ColorScheme, scene: Scene) -> Self {
            Self { name, scheme, size: None, scene, accent: None }
        }
    }

    fn workspace_cases(dark_main_scheme: ColorScheme) -> [Case; 6] {
        use ColorScheme::{Dark, Light};
        [
            Case::new("projects-dark-main", dark_main_scheme, Scene::Workspace),
            Case::new("projects-light-main", Light, Scene::Workspace),
            Case::new("projects-dark-overlay", Dark, Scene::Modal("projects-new-task")),
            Case::new("projects-light-overlay", Light, Scene::Modal("projects-settings")),
            Case { size: Some(Size::new(430.0, 892.0)), ..Case::new("projects-dark-compact", Dark, Scene::Workspace) },
            Case { accent: Some(Color::from_rgba8(175, 82, 222, 255)), ..Case::new("projects-accent-override", Dark, Scene::Workspace) },
        ]
    }

    fn overlay_cases() -> [Case; 6] {
        use ColorScheme::{Dark, Light};
        [
            Case::new("projects-dark-sheet", Dark, Scene::Modal("projects-new-task")),
            Case::new("projects-light-sheet", Light, Scene::Modal("projects-new-task")),
            Case::new("projects-dark-alert", Dark, Scene::DeleteAlert),
            Case::new("projects-light-alert", Light, Scene::DeleteAlert),
            Case::new("projects-dark-popover", Dark, Scene::EdgePopover),
            Case { size: Some(Size::new(430.0, 892.0)), ..Case::new("projects-compact-sheet", Dark, Scene::CompactSheet) },
        ]
    }

    fn system_dark_scheme() -> Result<ColorScheme, Box<dyn Error>> {
        let appearance = Command::new("/usr/bin/defaults").args(["read", "-g", "AppleInterfaceStyle"]).output()?;
        match std::str::from_utf8(&appearance.stdout)?.trim() {
            "Dark" if appearance.status.success() => {
                println!("macOS system appearance: Dark");
                Ok(ColorScheme::Dark)
            }
            _ => Err("--system-dark requires the macOS system appearance to be Dark".into()),
        }
    }

    fn paint(capture: &mut PaintedCapture, case: &Case) -> Result<Picture, Box<dyn Error>> {
        let mut driver = HeadlessDriver::default();
        driver.app_mut().runtime_mut().set_system_preferences(SystemPreferences {
            color_scheme: case.scheme,
            accent_color: case.accent,
            ..Default::default()
        })?;
        let windows = octara_projects_desktop::startup().launch_with_window_options(driver.app_mut(), None, |options| {
            options.viewport.size = case.size.unwrap_or(options.viewport.size);
            options.viewport.scale = SCALE;
        })?;
        let [window] = windows.as_slice() else {
            return Err("Projects did not open exactly one window".into());
        };
        let window = *window;
        if case.accent.is_some() {
            let theme = driver.app().runtime().surface(window).expect("Projects window").tree().theme();
            let baseline = Theme::system(case.scheme).get(ColorToken::Accent);
            let accent = theme.get(ColorToken::Accent);
            let [red, green, blue, _] = accent.components;
            if accent == baseline || !(blue > red && red > green) {
                return Err("Projects did not derive the requested host purple accent".into());
            }
        }
        let initial = observe(&mut driver, window)?;
        if !initial.nodes.iter().any(|node| node.shown && node.test_id.as_deref() == Some("projects-root")) || initial.modal.is_some() {
            return Err("the Projects workspace did not start in its main view".into());
        }
        show_scene(&mut driver, window, case.scene)?;

        let picture = capture.capture_window(driver.app_mut(), window, CaptureSource::Painted)?.picture;
        let size = initial.viewport.size;
        if (picture.width(), picture.height()) != ((size.width * SCALE) as u32, (size.height * SCALE) as u32) {
            return Err("Metal readback did not match the 2× viewport".into());
        }
        if matches!(case.scene, Scene::Workspace) {
            verify_appearance(&picture, case.scheme)?;
        }
        Ok(picture)
    }

    fn show_scene(driver: &mut HeadlessDriver, window: SurfaceId, scene: Scene) -> Result<(), Box<dyn Error>> {
        match scene {
            Scene::Workspace => {}
            Scene::Modal(id) => activate(driver, window, id)?,
            Scene::DeleteAlert => {
                driver.app_mut().update_surface(window, |w| w.focus("projects-task-1"))?;
                key(driver, window, Key::F(10), Modifiers::SHIFT)?;
                activate(driver, window, "projects-task-1-action-projects.task.delete.1")?;
            }
            Scene::EdgePopover => {
                driver.app_mut().update_surface(window, |w| w.focus("projects-workspace-divider"))?;
                key(driver, window, Key::Enter, Modifiers::SHIFT)?;
                activate(driver, window, "projects-filters")?;
            }
            Scene::CompactSheet => key(driver, window, Key::Char(','), Modifiers::META)?,
        }
        let settle = driver.app().runtime().now() + Duration::from_millis(500);
        driver.advance_to(settle)?;

        match scene {
            Scene::Workspace => {}
            Scene::EdgePopover => {
                let snapshot = observe(driver, window)?;
                let trigger = bounds(driver, window, "projects-filters")?;
                let panel = bounds(driver, window, "projects-filters-popover")?;
                let safe = snapshot.viewport.overlay_bounds_for(Some(Point::new(trigger.x + trigger.w * 0.5, trigger.y + trigger.h * 0.5)));
                if safe.right() - trigger.right() > safe.w * 0.25 || safe.intersect(&panel) != panel {
                    return Err(format!("expected a fitted edge popover: trigger {trigger:?}, panel {panel:?}, safe {safe:?}").into());
                }
            }
            _ if observe(driver, window)?.modal.is_some() => {}
            _ => return Err("opening the overlay did not make it modal".into()),
        }
        Ok(())
    }

    fn activate(driver: &mut HeadlessDriver, window: SurfaceId, id: &str) -> Result<(), Box<dyn Error>> {
        let snapshot = observe(driver, window)?;
        let target = snapshot.nodes.iter().find(|node| node.shown && node.test_id.as_deref() == Some(id)).ok_or(id)?.target;
        let receipt = driver.execute(AgentRequest::new(
            Some(window),
            AgentCommand::Act { target, action: AgentAction::Semantic { action: SemanticAction::Activate } },
        ));
        if !receipt.ok || receipt.handled != Some(true) {
            return Err(format!("could not activate {id}: {:?}", receipt.message).into());
        }
        Ok(())
    }

    fn key(driver: &mut HeadlessDriver, window: SurfaceId, key: Key, modifiers: Modifiers) -> Result<(), Box<dyn Error>> {
        let receipt = driver.dispatch(window, Input::Interaction(InteractionEvent::Key(KeyEvent::new(key, modifiers))))?;
        if !receipt.handled {
            return Err(format!("capture interaction was not handled: {key:?} {modifiers:?}").into());
        }
        Ok(())
    }

    fn bounds(driver: &mut HeadlessDriver, window: SurfaceId, id: &str) -> Result<Rect, Box<dyn Error>> {
        let runtime = driver.app().runtime().surface(window).ok_or("missing capture window")?;
        let node = runtime.tree().test_ids(id).first().copied().ok_or(id)?;
        driver.with_sampled_frame(window, |frame| frame.visual_bounds(node))?.ok_or_else(|| format!("{id} has no visual bounds").into())
    }

    fn observe(driver: &mut HeadlessDriver, window: SurfaceId) -> Result<TreeSnapshot, Box<dyn Error>> {
        let receipt = driver.execute(AgentRequest::new(Some(window), AgentCommand::Observe));
        receipt.snapshot.ok_or_else(|| receipt.message.unwrap_or_else(|| "could not observe the window".into()).into())
    }

    fn verify_appearance(picture: &Picture, scheme: ColorScheme) -> Result<(), Box<dyn Error>> {
        let (total, opaque) =
            picture.rgba().as_chunks::<4>().0.iter().filter(|pixel| pixel[3] == 255).fold((0_u64, 0_u64), |acc, pixel| {
                let brightness = u64::from(pixel[0]) + u64::from(pixel[1]) + u64::from(pixel[2]);
                (acc.0 + brightness, acc.1 + 1)
            });
        if opaque == 0 || (total >= opaque * 3 * 128) != (scheme == ColorScheme::Light) {
            return Err(format!("painted workspace did not follow the {scheme:?} system preference").into());
        }
        Ok(())
    }
}
