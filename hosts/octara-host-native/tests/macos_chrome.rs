//! Exercises the real AppKit window and Metal-backed view from the main thread.

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() -> Result<(), octara_host_native::ShellError> {
    macos::run()
}

#[cfg(target_os = "macos")]
mod macos {
    use objc2::rc::Retained;
    use objc2::{ClassType, MainThreadMarker};
    use objc2_app_kit::{
        NSAppearanceCustomization, NSAppearanceNameDarkAqua, NSApplication, NSScreen, NSSplitView, NSView, NSVisualEffectBlendingMode,
        NSVisualEffectMaterial, NSVisualEffectView, NSWindow, NSWindowButton, NSWindowStyleMask, NSWindowTitleVisibility,
    };
    use objc2_core_graphics::{CGDisplayIsActive, CGMainDisplayID, CGSessionCopyCurrentDictionary};
    use objc2_foundation::{NSObjectProtocol, NSPoint};
    use objc2_quartz_core::CAMetalLayer;
    use octara::Picture;
    use octara::prelude::*;
    use octara_host_native::{ShellError, ShellFrames, ShellHook, run_app_with_hook};
    use std::cell::Cell;
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    const CUSTOM: &str = "Octara AppKit chrome test";
    const NEW_TITLE: &str = "Octara AppKit updated title";
    const STANDARD: &str = "Octara AppKit geometry test";
    const OFFSET: Point = Point::new(24.0, 7.0);
    const POSITION: Point = Point::new(100.0, 100.0);
    const SIZE: Size = Size::new(440.0, 310.0);
    const LIMITS: [Size; 2] = [Size::new(340.0, 260.0), Size::new(540.0, 410.0)];
    const STANDARD_POSITION: Point = Point::new(175.0, 210.0);
    const STANDARD_SIZE: Size = Size::new(600.0, 450.0);
    type Metrics = (ReadSignal<SurfaceGeometry>, ReadSignal<SurfaceChromeMetrics>);

    pub(super) fn run() -> Result<(), ShellError> {
        let display = CGMainDisplayID();
        if CGSessionCopyCurrentDictionary().is_none() || display == 0 || !CGDisplayIsActive(display) {
            eprintln!("Skipped AppKit chrome and geometry test because no desktop display is available");
            return Ok(());
        }
        let metrics = Rc::new(Cell::new(None));
        let toolbar_action = Rc::new(Cell::new(false));
        let materials = Rc::new(Cell::new(None));
        let windows = AppDefinition::new()
            .surface(SurfaceDefinition::new(
                SurfaceOptions {
                    presentation: SurfacePresentation {
                        title: CUSTOM.into(),
                        material: WindowMaterial::Platform(SurfaceMaterial::Sidebar),
                        ..Default::default()
                    },
                    titlebar: TitlebarStyle::HiddenInset { traffic_light_offset: Some(OFFSET) },
                    min_size: Some(LIMITS[0]),
                    max_size: Some(LIMITS[1]),
                    viewport: SurfaceViewport { size: SIZE, scale: 1.0, safe_area: None, keyboard_inset: 0.0, ..Default::default() },
                    position: Some(POSITION),
                    ..Default::default()
                },
                {
                    let metrics = metrics.clone();
                    let toolbar_action = toolbar_action.clone();
                    let materials = materials.clone();
                    move |build| {
                        build.on_chrome_action(move |_, action| {
                            let pressed = matches!(action, ChromeAction::ToolbarButton { id } if id == "run");
                            toolbar_action.set(pressed);
                            pressed
                        });
                        metrics.set(Some((build.window_geometry(), build.window_chrome())));
                        let show_materials = build.signal(false);
                        materials.set(Some(show_materials));
                        let material =
                            |left, material| hstack().absolute().left(left).top(90).width(40).height(70).surface_material(material);
                        vstack().fill().child(hstack().window_drag_region(true).height(32).child(text("Title"))).child(show(
                            move |read| read.get(show_materials),
                            move |_| {
                                vstack().fill().child(material(20, SurfaceMaterial::Sidebar)).child(material(150, SurfaceMaterial::Hud))
                            },
                        ))
                    }
                },
            ))
            .surface(SurfaceDefinition::new(
                SurfaceOptions {
                    presentation: SurfacePresentation { title: STANDARD.into(), ..Default::default() },
                    maximized: true,
                    position: Some(STANDARD_POSITION),
                    viewport: SurfaceViewport {
                        size: STANDARD_SIZE,
                        scale: 1.0,
                        safe_area: None,
                        keyboard_inset: 0.0,
                        ..Default::default()
                    },
                    ..Default::default()
                },
                |_| text("Observer"),
            ));
        run_app_with_hook(
            windows,
            Test { started: Instant::now(), phase: Phase::FirstFrame, metrics, toolbar_action, materials, effect: None },
        )?;
        println!("AppKit chrome, vibrancy, and live multi-window geometry verified");
        Ok(())
    }

    #[derive(Debug)]
    enum Phase {
        FirstFrame,
        MoveResize,
        Opaque,
        NativeChrome,
        ToolbarAction,
        ClearChrome,
        Retitle,
        StartupUnzoom,
        Zoom,
        Unzoom,
        EnterFullscreen,
        ExitFullscreen,
    }

    struct Test {
        started: Instant,
        phase: Phase,
        metrics: Rc<Cell<Option<Metrics>>>,
        toolbar_action: Rc<Cell<bool>>,
        materials: Rc<Cell<Option<Signal<bool>>>>,
        effect: Option<Retained<NSVisualEffectView>>,
    }

    impl ShellHook for Test {
        fn tick(&mut self, app: &mut App, frames: &ShellFrames<'_>) -> Result<Option<Duration>, ShellError> {
            let mtm = MainThreadMarker::new().expect("AppKit test runs on the main thread");
            let active = NSApplication::sharedApplication(mtm).isActive();
            if self.started.elapsed() >= Duration::from_secs(20) {
                let windows: Vec<_> = app
                    .runtime()
                    .windows()
                    .map(|(_, window)| {
                        let title = window.presentation().title.clone();
                        let key = appkit_window(&title).map(|native| native.isKeyWindow());
                        (title, key, window.window_geometry())
                    })
                    .collect();
                panic!("stalled in {:?}, application active {active}, windows {windows:?}", self.phase);
            }
            let Some(custom) =
                app.runtime().windows().find(|(_, w)| [CUSTOM, NEW_TITLE].contains(&w.presentation().title.as_ref())).map(|(&id, _)| id)
            else {
                return Ok(Some(Duration::from_millis(16)));
            };
            let standard = app.runtime().windows().find(|(_, w)| w.presentation().title.as_ref() == STANDARD).map(|(&id, _)| id).unwrap();
            let (Some(native), Some(other)) = (appkit_window(CUSTOM).or_else(|| appkit_window(NEW_TITLE)), appkit_window(STANDARD)) else {
                return Ok(Some(Duration::from_millis(16)));
            };
            let metrics = self.metrics.get().expect("author observed AppKit metrics");
            let (geometry, chrome) = app.update_surface(custom, |write| (write.get(metrics.0), write.get(metrics.1))).unwrap();
            let standard_geometry = app.runtime().surface(standard).unwrap().window_geometry();
            match self.phase {
                Phase::FirstFrame
                    if frames.presented(custom).is_none()
                        && frames.presented(standard).is_some_and(|frame| frame.gpu_complete)
                        && !native.isKeyWindow() =>
                {
                    // The maximized window can fully cover the custom window before its first display update.
                    app.update_surface(custom, |write| write.focus_window(custom)).unwrap();
                }
                Phase::FirstFrame
                    if [custom, standard].into_iter().all(|id| frames.presented(id).is_some_and(|frame| frame.gpu_complete)) =>
                {
                    verify_chrome(&native, chrome);
                    self.effect = Some(verify_vibrancy(&native));
                    assert!(other.isOpaque());
                    assert!(standard_geometry.maximized && other.isZoomed());
                    assert_eq!(background_pixel(app, custom)[3], 0);
                    verify_geometry(&native, geometry);
                    assert_eq!(geometry.position, Some(POSITION));
                    assert_eq!(geometry.size, SIZE);
                    assert_eq!(native.contentMinSize().width, f64::from(LIMITS[0].width));
                    assert_eq!(native.contentMaxSize().height, f64::from(LIMITS[1].height));
                    app.update_surface(custom, |write| {
                        write.set_window_title(NEW_TITLE);
                        write.set_window_theme(Theme::system(octara::ColorScheme::Dark));
                        write.set_window_material(WindowMaterial::Platform(SurfaceMaterial::Hud));
                        write.set_window_geometry(SurfaceGeometryRequest {
                            position: Some(Point::new(180.0, 140.0)),
                            size: Some(Size::new(460.0, 330.0)),
                            ..Default::default()
                        });
                        write.focus_window(custom);
                    })
                    .unwrap();
                    self.phase = Phase::MoveResize;
                }
                Phase::MoveResize
                    if native.title().to_string() == NEW_TITLE
                        && geometry.size == Size::new(460.0, 330.0)
                        && visual_effect(&native).is_some_and(|view| view.material() == NSVisualEffectMaterial::HUDWindow)
                        // AppKit can decline activation when another app is in the foreground.
                        && (!active || native.isKeyWindow()) =>
                {
                    verify_chrome(&native, chrome);
                    verify_geometry(&native, geometry);
                    assert_eq!(geometry.position, Some(Point::new(180.0, 140.0)));
                    let effect = visual_effect(&native).expect("live window visual effect");
                    assert!(std::ptr::eq(&*effect, self.effect.as_deref().unwrap()));
                    assert_eq!(effect.material(), NSVisualEffectMaterial::HUDWindow);
                    // SAFETY: This is AppKit's static name for Dark Aqua.
                    assert_eq!(&*native.effectiveAppearance().name(), unsafe { NSAppearanceNameDarkAqua });
                    app.update_surface(custom, |write| write.set_window_material(WindowMaterial::Opaque)).unwrap();
                    self.phase = Phase::Opaque;
                }
                Phase::Opaque if native.isOpaque() && visual_effect(&native).is_none() => {
                    assert!(visual_effect(&native).is_none());
                    let runtime = app.runtime().surface(custom).unwrap();
                    let background = runtime.tree().theme().get(ColorToken::Canvas).to_rgba8().to_u8_array();
                    assert_eq!(background_pixel(app, custom), background);
                    app.update_surface(custom, |write| {
                        write.set_window_chrome(SurfaceChrome {
                            toolbar: Some(WindowToolbar::new([
                                ToolbarItem::Button {
                                    shares_background: true,
                                    id: "run".into(),
                                    label: "Run".into(),
                                    icon: Some(SymbolIcon::new().apple("play").into()),
                                    enabled: true,
                                },
                                ToolbarItem::TrackingSeparator { id: "divider".into(), position: 150.0 },
                                ToolbarItem::Search { id: "find".into(), placeholder: "Find".into(), text: "Initial".into() },
                            ])),
                            represented_url: Some("file:///tmp/octara-window.txt".into()),
                            document_edited: true,
                            ..Default::default()
                        });
                    })
                    .unwrap();
                    app.update_surface(custom, |write| write.set(self.materials.get().unwrap(), true)).unwrap();
                    self.phase = Phase::NativeChrome;
                }
                Phase::NativeChrome if !native.isOpaque() && visual_effect(&native).is_some() => {
                    assert!(native.isDocumentEdited());
                    assert_eq!(native.representedURL().unwrap().path().unwrap().to_string(), "/tmp/octara-window.txt");
                    let toolbar = native.toolbar().expect("native toolbar");
                    let items: Vec<_> = toolbar.items().iter().collect();
                    assert_eq!(
                        items.iter().map(|item| item.itemIdentifier().to_string()).collect::<Vec<_>>(),
                        ["dev.octara.button.run", "dev.octara.tracking.divider", "dev.octara.search.find"],
                    );
                    assert!(items[0].image().is_some());
                    let content = native.contentView().unwrap();
                    let bridge =
                        content.subviews().iter().find_map(|child| child.downcast::<NSSplitView>().ok()).expect("tracking split view");
                    assert!(bridge.hitTest(NSPoint::new(150.0, 110.0)).is_none());
                    let splitter = bridge.arrangedSubviews().firstObject().unwrap();
                    assert!(
                        (splitter.frame().max().x - 150.0).abs() < 2.0,
                        "tracking divider at {:?}, bridge {:?}, content {:?}, minimum {}, maximum {}",
                        splitter.frame(),
                        bridge.frame(),
                        content.bounds(),
                        bridge.minPossiblePositionOfDividerAtIndex(0),
                        bridge.maxPossiblePositionOfDividerAtIndex(0),
                    );
                    let sublayers = unsafe { content.layer().unwrap().sublayers() }.unwrap();
                    assert_eq!(sublayers.iter().filter(|layer| layer.isKindOfClass(CAMetalLayer::class())).count(), 1);
                    let mut effects = Vec::new();
                    collect_effects(&content, &mut effects);
                    assert_eq!(effects.len(), 2);
                    assert!(effects.iter().all(|effect| effect.hitTest(NSPoint::new(3.0, 3.0)).is_none()));
                    let picture = capture_background(app, custom);
                    let pixel =
                        |x: f32, y: f32| picture.pixel((x * geometry.scale).round() as u32, (y * geometry.scale).round() as u32).unwrap();
                    assert_eq!(pixel(35.0, 120.0)[3], 0);
                    assert_eq!(pixel(165.0, 120.0)[3], 0);
                    assert_eq!(pixel(95.0, 120.0)[3], 255);
                    let button = &items[0];
                    // SAFETY: The live item's target was installed with this selector by the toolbar host.
                    unsafe {
                        NSApplication::sharedApplication(mtm).sendAction_to_from(
                            button.action().unwrap(),
                            button.target().as_deref(),
                            Some(&**button),
                        )
                    };
                    self.phase = Phase::ToolbarAction;
                }
                Phase::ToolbarAction if self.toolbar_action.get() => {
                    app.update_surface(custom, |write| {
                        write.set(self.materials.get().unwrap(), false);
                        write.set_window_chrome(SurfaceChrome::default());
                    })
                    .unwrap();
                    self.phase = Phase::ClearChrome;
                }
                Phase::ClearChrome if native.toolbar().is_none() && native.isOpaque() && visual_effect(&native).is_none() => {
                    assert!(!native.isDocumentEdited());
                    assert!(native.representedURL().is_none());
                    app.update_surface(custom, |write| write.set_window_title(CUSTOM)).unwrap();
                    self.phase = Phase::Retitle;
                }
                Phase::Retitle if native.title().to_string() == CUSTOM => {
                    verify_chrome(&native, chrome);
                    app.update_surface(standard, |write| write.toggle_maximize_window()).unwrap();
                    self.phase = Phase::StartupUnzoom;
                }
                Phase::StartupUnzoom if !standard_geometry.maximized => {
                    verify_geometry(&other, standard_geometry);
                    assert_eq!(standard_geometry.position, Some(STANDARD_POSITION));
                    assert_eq!(standard_geometry.size, STANDARD_SIZE);
                    app.update_surface(standard, |write| write.toggle_maximize_window()).unwrap();
                    self.phase = Phase::Zoom;
                }
                Phase::Zoom if standard_geometry.maximized => {
                    assert!(other.isZoomed());
                    verify_geometry(&other, standard_geometry);
                    app.update_surface(standard, |write| write.toggle_maximize_window()).unwrap();
                    self.phase = Phase::Unzoom;
                }
                Phase::Unzoom if !standard_geometry.maximized => {
                    app.update_surface(standard, |write| {
                        write.set_window_geometry(SurfaceGeometryRequest { fullscreen: Some(true), ..Default::default() })
                    })
                    .unwrap();
                    self.phase = Phase::EnterFullscreen;
                }
                Phase::EnterFullscreen if standard_geometry.fullscreen => {
                    assert!(other.styleMask().contains(NSWindowStyleMask::FullScreen));
                    app.update_surface(standard, |write| {
                        write.set_window_geometry(SurfaceGeometryRequest {
                            fullscreen: Some(false),
                            position: Some(Point::new(250.0, 160.0)),
                            size: Some(Size::new(470.0, 320.0)),
                            ..Default::default()
                        });
                        write.set_window_geometry(SurfaceGeometryRequest { size: Some(Size::new(490.0, 350.0)), ..Default::default() });
                    })
                    .unwrap();
                    self.phase = Phase::ExitFullscreen;
                }
                Phase::ExitFullscreen if !standard_geometry.fullscreen => {
                    assert!(!other.styleMask().contains(NSWindowStyleMask::FullScreen));
                    assert_eq!(standard_geometry.position, Some(Point::new(250.0, 160.0)));
                    assert_eq!(standard_geometry.size, Size::new(490.0, 350.0));
                    app.close_surface(custom).unwrap();
                    app.close_surface(standard).unwrap();
                    return Ok(None);
                }
                _ => {}
            }
            Ok(Some(Duration::from_millis(16)))
        }
    }

    fn appkit_window(title: &str) -> Option<Retained<NSWindow>> {
        let mtm = MainThreadMarker::new().expect("native harness must run on its main thread");
        NSApplication::sharedApplication(mtm).windows().iter().find(|window| window.title().to_string() == title)
    }

    fn background_pixel(app: &mut App, window: SurfaceId) -> [u8; 4] {
        let picture = capture_background(app, window);
        picture.pixel(picture.width() - 1, picture.height() - 1).expect("viewport background pixel")
    }

    fn capture_background(app: &mut App, window: SurfaceId) -> Picture {
        use octara_render::frame::{RamFrameWriter, assets::CpuAssetResolver};
        let (frame, assets) = app
            .runtime_mut()
            .with_host_engine_mut::<octara_pipeline::SceneProjector, _>(window, |tree, engine| {
                let latest = engine.latest().expect("published frame");
                let viewport = latest.viewport.clone();
                let sample = engine.sample_capture(tree, viewport.clone(), latest.sampled_at).expect("sampled frame");
                let mut writer = RamFrameWriter::new(sample.paint.viewport_px(), viewport.scale);
                let mut assets = CpuAssetResolver::default();
                sample.paint.emit(&mut writer, &mut assets).expect("frame streams");
                (writer.finish().unwrap(), assets.finish())
            })
            .expect("native engine");
        let context = octara_render_metal::RenderDevice::system_default_frame().expect("Metal device");
        let mut capture = octara_render_metal::MetalFrameSession::new(context).expect("Metal capture session");
        capture.capture(frame.view(), &assets).expect("Metal frame readback")
    }

    fn verify_chrome(window: &NSWindow, chrome: SurfaceChromeMetrics) {
        assert!(window.styleMask().contains(NSWindowStyleMask::FullSizeContentView));
        assert_eq!(window.titleVisibility(), NSWindowTitleVisibility::Hidden);
        assert!(window.titlebarAppearsTransparent());
        let content = window.contentView().unwrap();
        for kind in [NSWindowButton::CloseButton, NSWindowButton::MiniaturizeButton, NSWindowButton::ZoomButton] {
            let button = window.standardWindowButton(kind).expect("system traffic light");
            // SAFETY: These are live AppKit controls on their owning thread.
            let parent = unsafe { button.superview() }.unwrap();
            let frame = content.convertRect_fromView(button.frame(), Some(&parent));
            let x = frame.origin.x as f32;
            let y = if content.isFlipped() { frame.origin.y } else { content.bounds().size.height - frame.max().y } as f32;
            let traffic_lights = chrome.traffic_light_rect.expect("AppKit advertised traffic lights");
            assert!(
                traffic_lights.contains(Point::new(x + 1.0, y + 1.0)),
                "{} {kind:?} has content origin ({x}, {y}), outside {chrome:?}",
                window.title(),
            );
            if kind == NSWindowButton::CloseButton {
                assert!((x - OFFSET.x).abs() < 1.0 && (y - OFFSET.y).abs() < 1.0, "traffic light origin {x}, {y}");
            }
            assert!(chrome.titlebar_height >= traffic_lights.bottom());
            assert_eq!(chrome.leading_inset, traffic_lights.right());
            assert_eq!(chrome.trailing_inset, 0.0);
        }
    }

    fn visual_effect(window: &NSWindow) -> Option<Retained<NSVisualEffectView>> {
        let mut effects = Vec::new();
        collect_effects(&*window.contentView()?, &mut effects);
        effects.into_iter().next()
    }

    fn collect_effects(view: &NSView, effects: &mut Vec<Retained<NSVisualEffectView>>) {
        for child in view.subviews().iter() {
            match child.downcast::<NSVisualEffectView>() {
                Ok(effect) => effects.push(effect),
                Err(child) => collect_effects(&child, effects),
            }
        }
    }

    fn verify_vibrancy(window: &NSWindow) -> Retained<NSVisualEffectView> {
        assert!(!window.isOpaque());
        let content = window.contentView().unwrap();
        let effect = visual_effect(window).expect("window visual effect");
        assert_eq!(effect.frame().size, content.bounds().size);
        assert_eq!(effect.material(), NSVisualEffectMaterial::Sidebar);
        assert_eq!(effect.blendingMode(), NSVisualEffectBlendingMode::BehindWindow);
        assert!(effect.hitTest(NSPoint::new(35.0, 35.0)).is_none());
        let backing_layer = effect.layer().unwrap();
        let root = content.layer().unwrap();
        let metal =
            unsafe { root.sublayers() }.unwrap().iter().find_map(|layer| layer.downcast::<CAMetalLayer>().ok()).expect("Metal layer");
        assert!(metal.zPosition() > backing_layer.zPosition());
        assert!(!metal.isOpaque());
        effect
    }

    fn verify_geometry(window: &NSWindow, geometry: SurfaceGeometry) {
        let mtm = MainThreadMarker::new().unwrap();
        let frame = window.frame();
        let content = window.contentView().unwrap().bounds();
        let screen = NSScreen::screens(mtm).firstObject().unwrap();
        let origin = Point::new(frame.origin.x as f32, (screen.frame().max().y - frame.max().y) as f32);
        let position = geometry.position.expect("AppKit window has screen coordinates");
        assert!((position.x - origin.x).abs() < 1.0 && (position.y - origin.y).abs() < 1.0, "{geometry:?} versus frame {frame:?}");
        assert_eq!(geometry.size, Size::new(content.size.width as f32, content.size.height as f32));
        assert_eq!(geometry.scale, window.backingScaleFactor() as f32);
    }
}
