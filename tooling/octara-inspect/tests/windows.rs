use octara::module::{HostEffect, HostOperation, SurfaceAction};
use octara::{HostCommand, HostReply, Input, InteractionEvent, PointerId, PointerKind, prelude::*};
use octara_core::model::surface::host::SurfaceChromeUpdate;
use octara_inspect::HeadlessDriver;
use octara_pipeline::{DrawRole, SceneProjector, SceneProjectorConfig};
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

#[test]
fn initial_presentation_resolves_custom_tokens_during_mount() {
    use octara::model::inspect::diagnostics::codes;

    let mut driver = HeadlessDriver::new(Default::default());
    let app = driver.app_mut();
    let token = ColorToken::Custom("fixture-accent");
    let theme = Theme::system(octara::ColorScheme::Dark).color(token, rgb(0x26478c));
    let window = AppDefinition::new()
        .surface(
            SurfaceDefinition::new(SurfaceOptions::default(), move |_| hstack().background(token))
                .presentation_with(move |_| SurfacePresentation { title: "Custom".into(), theme: theme.clone(), ..Default::default() }),
        )
        .launch(app, None)
        .unwrap()[0];
    assert_eq!(app.runtime().surface(window).unwrap().presentation().title.as_ref(), "Custom");
    assert!(app.runtime_mut().take_diagnostics().iter().all(|diagnostic| diagnostic.code != &codes::MISSING_THEME_TOKEN));
}

#[test]
fn reactive_and_imperative_presentation_share_the_published_frame() {
    let mut driver = HeadlessDriver::new(SceneProjectorConfig { supports_surface_materials: true, ..Default::default() });
    let app = driver.app_mut();
    let (title, dark, vibrant, status_bar, level) = app
        .build(|build| {
            (
                build.signal("Initial"),
                build.signal(false),
                build.signal(false),
                build.signal(StatusBarStyle::Auto),
                build.signal(WindowLevel::Normal),
            )
        })
        .unwrap();
    let material = WindowMaterial::Platform(SurfaceMaterial::Sidebar);
    let window = AppDefinition::new()
        .surface(
            SurfaceDefinition::new(SurfaceOptions::default(), |_| hstack())
                .title_with(move |read| read.get(title))
                .theme_with(move |read| {
                    if read.get(dark) { Theme::system(octara::ColorScheme::Dark) } else { Theme::system(octara::ColorScheme::Light) }
                })
                .material_with(move |read| if read.get(vibrant) { material } else { WindowMaterial::Opaque })
                .status_bar_with(move |read| read.get(status_bar))
                .level_with(move |read| read.get(level)),
        )
        .launch(app, None)
        .unwrap()[0];
    let app = driver.app_mut();
    let background = |app: &mut App| {
        let runtime = app.runtime_mut();
        let now = runtime.now();
        runtime
            .with_host_engine_mut::<SceneProjector, _>(window, |tree, engine| {
                let viewport = engine.latest().unwrap().viewport.clone();
                let sample = engine.sample_capture(tree, viewport, now).unwrap();
                let observed = sample.paint.observe().unwrap();
                observed.draws.iter().find(|draw| draw.role == DrawRole::Background).map_or([0; 2], |draw| draw.item.color)
            })
            .unwrap()
    };
    let current = app.runtime().surface(window).unwrap();
    assert_eq!(current.presentation().title.as_ref(), "Initial");
    let initial_color = octara_render::frame::pack_color(current.tree().theme().get(ColorToken::Canvas));
    assert_eq!(background(app), initial_color);
    assert!(matches!(app.runtime_mut().take_host_commands().as_slice(), [
        HostCommand::OpenSurface(opened),
        HostCommand::UpdateSurfaceChrome(SurfaceChromeUpdate::Presentation {
            window: updated, title, color_scheme: ColorScheme::Light, material: WindowMaterial::Opaque, status_bar: StatusBarStyle::Auto, level: WindowLevel::Normal,
        }),
    ] if *opened == window && *updated == window && title.as_ref() == "Initial"));

    app.update_surface(window, |write| {
        write.set_window_title("Intermediate");
        write.set(title, "Reactive");
        write.set(dark, true);
        write.set(vibrant, true);
        write.set(status_bar, StatusBarStyle::Hidden);
        write.set(level, WindowLevel::Floating);
    })
    .unwrap();
    assert!(matches!(app.runtime_mut().take_host_commands().as_slice(), [
        HostCommand::UpdateSurfaceChrome(SurfaceChromeUpdate::Presentation {
            window: updated, title, color_scheme: ColorScheme::Dark, material: updated_material, status_bar: StatusBarStyle::Hidden, level: WindowLevel::Floating,
        }),
    ] if *updated == window && title.as_ref() == "Reactive" && *updated_material == material));
    let current = app.runtime().surface(window).unwrap();
    assert_eq!(current.presentation().theme, Theme::system(octara::ColorScheme::Dark));
    assert_eq!(current.tree().theme(), &current.presentation().theme);
    assert_eq!(background(app), [0; 2]);

    let custom_color = rgb(0x203757);
    let theme = Theme::system(octara::ColorScheme::Dark).color(ColorToken::Canvas, custom_color);
    app.update_surface(window, |write| {
        write.set_window_theme(theme.clone());
        write.set_window_material(WindowMaterial::Opaque);
        write.set_window_title("Final");
        write.set_window_level(WindowLevel::AlwaysOnTop);
    })
    .unwrap();
    let current = app.runtime().surface(window).unwrap();
    assert_eq!(current.options().presentation.title.as_ref(), "Final");
    assert_eq!(current.tree().theme(), &theme);
    assert_eq!(background(app), octara_render::frame::pack_color(custom_color));
    assert!(matches!(app.runtime_mut().take_host_commands().as_slice(), [
        HostCommand::UpdateSurfaceChrome(SurfaceChromeUpdate::Presentation {
            window: updated, title, color_scheme: ColorScheme::Dark, material: WindowMaterial::Opaque, status_bar: StatusBarStyle::Hidden, level: WindowLevel::AlwaysOnTop,
        }),
    ] if *updated == window && title.as_ref() == "Final"));

    app.update_surface(window, |write| {
        write.set_window_title("Temporary");
        write.set_window_title("Final");
    })
    .unwrap();
    assert!(app.runtime_mut().take_host_commands().is_empty());

    app.update_surface(window, |write| write.set_window_status_bar(StatusBarStyle::Light)).unwrap();
    assert_eq!(app.surface(window).unwrap().presentation().status_bar, StatusBarStyle::Light);
    assert!(matches!(app.runtime_mut().take_host_commands().as_slice(), [
        HostCommand::UpdateSurfaceChrome(SurfaceChromeUpdate::Presentation { window: updated, status_bar: StatusBarStyle::Light, .. }),
    ] if *updated == window));
    app.update_surface(window, |write| write.set_window_status_bar(StatusBarStyle::Light)).unwrap();
    assert!(app.runtime_mut().take_host_commands().is_empty());
}

#[test]
fn headless_records_badge_and_attention_commands() {
    let mut driver = HeadlessDriver::new(Default::default());
    let app = driver.app_mut();
    let window = app.open_surface(SurfaceOptions::default(), |_| hstack()).unwrap();
    app.runtime_mut().take_host_commands();
    app.update_surface(window, |write| {
        write.set_app_badge(Some("1".into()));
        write.set_app_badge(Some("2".into()));
        write.request_user_attention(UserAttention::Informational);
        write.request_user_attention(UserAttention::Critical);
    })
    .unwrap();
    assert!(matches!(app.runtime_mut().take_host_commands().as_slice(), [
        HostCommand::RequestAttention { window: Some(first), attention: UserAttention::Informational },
        HostCommand::RequestAttention { window: Some(second), attention: UserAttention::Critical },
        HostCommand::UpdateSurfaceChrome(SurfaceChromeUpdate::AppBadge(Some(badge))),
    ] if *first == window && *second == window && badge.as_ref() == "2"));
    app.update(|write| write.set_app_badge(None)).unwrap();
    assert!(matches!(
        app.runtime_mut().take_host_commands().as_slice(),
        [HostCommand::UpdateSurfaceChrome(SurfaceChromeUpdate::AppBadge(None))]
    ));
}

#[test]
fn titlebar_hit_testing_leaves_child_and_ancestor_controls_available() {
    let mut driver = HeadlessDriver::new(Default::default());
    let app = driver.app_mut();
    let presses = Rc::new(Cell::new(0));
    let drags = Rc::new(Cell::new(0));
    let window = app
        .open_surface(SurfaceOptions::default(), {
            let presses = presses.clone();
            let drags = drags.clone();
            move |_| {
                vstack()
                    .child(
                        hstack()
                            .window_drag_region(true)
                            .height(36)
                            .child(hstack().test_id("blank").width(80).height(36))
                            .child(hstack().width(80).height(36).on_tap(move |_| presses.set(presses.get() + 1)).child(text("Tab")))
                            .child(input().width(100).height(36).test_id("editor"))
                            .child(hstack().width(60).height(36).on_drag(move |_, _| drags.set(drags.get() + 1))),
                    )
                    .child(
                        hstack()
                            .width(100)
                            .height(36)
                            .focusable()
                            .test_id("ancestor")
                            .child(hstack().window_drag_region(true).width(80).height(36)),
                    )
            }
        })
        .unwrap();
    app.runtime_mut().take_host_commands();
    let pointer = PointerId(1);
    let mods = Modifiers::empty();
    let down = |app: &mut App, x, y| {
        let pos = Point::new(x, y);
        let target = app.runtime().surface(window).unwrap().hit_test(pos).expect("real native hit-test");
        app.dispatch(
            window,
            Input::Interaction(InteractionEvent::PointerDown {
                id: pointer,
                kind: PointerKind::Mouse,
                target,
                pos,
                button: Button::Primary,
                mods,
            }),
        )
        .unwrap();
    };
    let up = |app: &mut App, x, y| {
        let pos = Point::new(x, y);
        let target = app.runtime().surface(window).unwrap().hit_test(pos);
        app.dispatch(window, Input::Interaction(InteractionEvent::PointerUp { id: pointer, target, pos, mods })).unwrap();
    };

    down(app, 10.0, 10.0);
    assert!(
        matches!(app.runtime_mut().take_host_effects().as_slice(), [HostEffect::Invoke { anchor, operation: HostOperation::System(SurfaceAction::StartWindowDrag), .. }] if anchor.surface == window)
    );
    up(app, 10.0, 10.0);
    app.advance_to(Duration::from_millis(120)).unwrap();
    down(app, 11.0, 10.0);
    assert!(
        matches!(app.runtime_mut().take_host_effects().as_slice(), [HostEffect::Invoke { anchor, operation: HostOperation::System(SurfaceAction::ToggleMaximize), .. }] if anchor.surface == window)
    );
    up(app, 11.0, 10.0);

    down(app, 85.0, 8.0);
    up(app, 85.0, 8.0);
    assert_eq!(presses.get(), 1);
    down(app, 178.0, 12.0);
    up(app, 178.0, 12.0);
    let tree = app.runtime().surface(window).unwrap().tree();
    assert_eq!(tree.focus(), tree.test_ids("editor").first().copied());
    down(app, 265.0, 12.0);
    app.dispatch(window, Input::Interaction(InteractionEvent::PointerMove { id: pointer, pos: Point::new(283.0, 12.0), mods })).unwrap();
    up(app, 283.0, 12.0);
    assert_eq!(drags.get(), 2);
    down(app, 10.0, 42.0);
    up(app, 10.0, 42.0);
    let tree = app.runtime().surface(window).unwrap().tree();
    assert_eq!(tree.focus(), tree.test_ids("ancestor").first().copied());
    assert!(app.runtime_mut().take_host_commands().is_empty());

    down(app, 10.0, 10.0);
    up(app, 50.0, 10.0);
    down(app, 10.0, 10.0);
    assert!(matches!(
        app.runtime_mut().take_host_effects().as_slice(),
        [
            HostEffect::Invoke { operation: HostOperation::System(SurfaceAction::StartWindowDrag), .. },
            HostEffect::Invoke { operation: HostOperation::System(SurfaceAction::StartWindowDrag), .. },
        ]
    ));
}

#[test]
fn window_feedback_and_restart_state_are_independent_by_key() {
    let mut driver = HeadlessDriver::new(Default::default());
    let app = driver.app_mut();
    app.runtime_mut().set_state_schema("windows");
    let metrics = Rc::new(Cell::new(None));
    let normal =
        SurfaceGeometry { position: Some(Point::new(40.0, 70.0)), size: Size::new(420.0, 290.0), scale: 2.0, ..Default::default() };
    let full = SurfaceGeometry { position: Some(Point::new(0.0, 0.0)), size: Size::new(1400.0, 920.0), fullscreen: true, ..normal };
    let inspector =
        SurfaceGeometry { position: Some(Point::new(190.0, 80.0)), size: Size::new(300.0, 200.0), scale: 1.0, ..Default::default() };
    let chrome = SurfaceChromeMetrics {
        titlebar_height: 38.0,
        leading_inset: 89.0,
        traffic_light_rect: Some(Rect::new(14.0, 9.0, 75.0, 16.0)),
        ..Default::default()
    };
    let options = |key: &str| SurfaceOptions { persistence_key: Some(key.into()), ..Default::default() };
    let main = app
        .open_surface(options("main"), {
            let metrics = metrics.clone();
            move |build| {
                metrics.set(Some((build.window_geometry(), build.window_chrome(), build.viewport())));
                let geometry = build.window_geometry();
                let viewport = build.viewport();
                vstack()
                    .child(text(move |read: &mut ReadCx<'_>| format!("{}", read.get(geometry).size.width)).test_id("width"))
                    .child(text(move |read: &mut ReadCx<'_>| format!("{}", read.get(viewport).keyboard_inset)).test_id("keyboard"))
            }
        })
        .unwrap();
    let panel = app.open_surface(options("panel"), |_| hstack()).unwrap();
    let startup_max = app.open_surface(SurfaceOptions { maximized: true, ..options("startup-max") }, |_| hstack()).unwrap();
    app.runtime_mut().take_host_commands();
    app.dispatch(main, Input::Host(HostReply::GeometryChanged(normal))).unwrap();
    app.dispatch(main, Input::Host(HostReply::ChromeChanged(chrome))).unwrap();
    app.dispatch(panel, Input::Host(HostReply::GeometryChanged(inspector))).unwrap();
    app.dispatch(main, Input::Host(HostReply::GeometryChanged(full))).unwrap();
    let viewport = SurfaceViewport { size: full.size, scale: full.scale, safe_area: None, keyboard_inset: 270.0, ..Default::default() };
    app.dispatch(main, Input::Host(HostReply::ViewportChanged(viewport.clone()))).unwrap();
    let zoomed = SurfaceGeometry { maximized: true, fullscreen: false, ..full };
    app.dispatch(startup_max, Input::Host(HostReply::GeometryChanged(zoomed))).unwrap();
    let (geometry_signal, chrome_signal, viewport_signal) = metrics.get().unwrap();
    assert_eq!(
        app.update_surface(main, |write| (write.get(geometry_signal), write.get(chrome_signal), write.get(viewport_signal))).unwrap(),
        (full, chrome, viewport.clone())
    );
    assert_eq!(viewport.visible_bounds(), Rect::new(0.0, 0.0, full.size.width, full.size.height - 270.0));
    let main_tree = app.runtime().surface(main).unwrap().tree();
    let width_text = main_tree.text(main_tree.test_ids("width")[0]).unwrap();
    assert_eq!(width_text.text.as_ref(), "1400");
    assert_eq!(main_tree.text(main_tree.test_ids("keyboard")[0]).unwrap().text.as_ref(), "270");
    app.dispatch(main, Input::Host(HostReply::ViewportChanged(SurfaceViewport { keyboard_inset: 0.0, ..viewport }))).unwrap();
    let tree = app.runtime().surface(main).unwrap().tree();
    assert_eq!(tree.text(tree.test_ids("keyboard")[0]).unwrap().text.as_ref(), "0");
    assert_eq!(app.runtime().surface(panel).unwrap().window_geometry(), inspector);

    let request = SurfaceGeometryRequest { size: Some(Size::new(400.0, 300.0)), ..Default::default() };
    app.update_surface(main, |write| {
        write.set_window_title("Renamed");
        write.set_window_geometry(request);
        write.minimize_window();
        write.toggle_maximize_window();
        write.focus_window(panel);
    })
    .unwrap();
    let commands = app.runtime_mut().take_host_commands();
    assert!(matches!(commands.as_slice(), [
        HostCommand::UpdateSurfaceChrome(SurfaceChromeUpdate::Geometry { window: size_window, geometry }),
        HostCommand::UpdateSurfaceChrome(SurfaceChromeUpdate::Presentation { window: title_window, title, .. }),
    ] if *title_window == main && title.as_ref() == "Renamed" && *size_window == main && *geometry == request));
    assert!(matches!(app.runtime_mut().take_host_effects().as_slice(), [
        HostEffect::Invoke { anchor: minimized, operation: HostOperation::System(SurfaceAction::Minimize), .. },
        HostEffect::Invoke { anchor: zoomed, operation: HostOperation::System(SurfaceAction::ToggleMaximize), .. },
        HostEffect::Invoke { anchor: focused, operation: HostOperation::System(SurfaceAction::Focus), .. },
    ] if minimized.surface == main && zoomed.surface == main && focused.surface == panel));
    app.close_surface(main).unwrap();
    let saved: RestartState = serde_json::from_slice(&serde_json::to_vec(&app.export_persisted()).unwrap()).unwrap();
    assert_eq!(saved.window_geometry["main"], full);
    assert_eq!(saved.normal_window_geometry["main"], normal);
    assert_eq!(saved.normal_window_geometry["startup-max"].size, SurfaceOptions::default().viewport.size);

    let mut restarted = HeadlessDriver::new(Default::default());
    let app = restarted.app_mut();
    assert!(!app.import_persisted(saved.clone()));
    app.runtime_mut().set_state_schema("windows");
    assert!(app.import_persisted(saved));
    let reopened_panel = app.open_surface(options("panel"), |_| hstack()).unwrap();
    let reopened_main = app.open_surface(options("main"), |_| hstack()).unwrap();
    let reopened_max = app.open_surface(options("startup-max"), |_| hstack()).unwrap();
    assert_eq!(app.runtime().surface(reopened_panel).unwrap().window_geometry(), inspector);
    let restored = app.runtime().surface(reopened_main).unwrap();
    assert_eq!(restored.window_geometry(), full);
    assert_eq!(restored.options().position, normal.position);
    assert_eq!(restored.options().viewport.size, normal.size);
    let restored_max = app.runtime().surface(reopened_max).unwrap();
    assert_eq!(restored_max.window_geometry(), zoomed);
    assert!(restored_max.options().maximized);
    assert_eq!(restored_max.options().viewport.size, SurfaceOptions::default().viewport.size);
}

#[test]
fn outbound_drag_uses_the_guarded_press_and_offers_private_payload_once() {
    use octara::model::interaction::input::{Button, Modifiers};

    let calls = Rc::new(Cell::new(0));
    let invoked = calls.clone();
    let mut driver = HeadlessDriver::new(Default::default());
    let items = vec![
        DragItem::Text("private drag content".into()),
        DragItem::File("/tmp/private-drag-file".into()),
        DragItem::Image { media_type: "image/png".into(), bytes: vec![211, 221, 231] },
    ];
    let payload = items.clone();
    let window = driver
        .app_mut()
        .open_surface(SurfaceOptions::default(), move |_| {
            hstack()
                .size(80)
                .on_drag_start(move |_| {
                    invoked.set(invoked.get() + 1);
                    Some(payload.clone())
                })
                .child(hstack().size(40).test_id("drag-child"))
        })
        .unwrap();

    driver.take_host_commands();
    let press_at = Point::new(12.0, 12.0);
    let contact = driver.app().runtime().surface(window).unwrap().hit_test(press_at).unwrap();
    let pointer = PointerId(7);
    let modifiers = Modifiers::empty();
    driver
        .dispatch(
            window,
            Input::Interaction(InteractionEvent::PointerDown {
                id: pointer,
                target: contact,
                pos: press_at,
                kind: PointerKind::Mouse,
                button: Button::Primary,
                mods: modifiers,
            }),
        )
        .unwrap();

    for x in [16.0, 17.0, 30.0, 81.0] {
        driver
            .dispatch(window, Input::Interaction(InteractionEvent::PointerMove { id: pointer, pos: Point::new(x, 12.0), mods: modifiers }))
            .unwrap();
        if x == 16.0 {
            assert_eq!(calls.get(), 0);
            assert!(driver.take_host_commands().is_empty());
        }
    }
    assert_eq!(calls.get(), 1);
    let effects = driver.take_host_effects();
    assert!(matches!(effects.as_slice(), [
        HostEffect::Invoke { anchor, operation: HostOperation::System(SurfaceAction::StartDragOut { contact: Some(source), items: offered }), .. }
    ] if anchor.surface == window && *source == pointer && *offered == items));
    let debug = format!("{effects:?}");
    assert_eq!(debug.matches("<redacted>").count(), 3);
    assert!(!debug.contains("private") && !debug.contains("211"));
}
