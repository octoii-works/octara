use super::*;
use octara::HostCommand;
use octara_core::model::surface::host::SurfaceChromeUpdate;

fn appearance_view(build: &mut BuildCx<'_>) -> El {
    let env = build.env();
    hstack().test_id("canvas").background(ColorToken::Canvas).child(
        text(move |read: &mut ReadCx<'_>| {
            let theme = read.get(env.theme);
            assert_eq!(read.get(env.color_scheme), theme.scheme);
            assert_eq!(read.get(env.tint), theme.get(ColorToken::Accent));
            assert_eq!(read.get(env.density), theme.density());
            format!("{:?}", theme.scheme)
        })
        .test_id("appearance"),
    )
}

fn observe(app: &App, window: SurfaceId, expected: &Theme) {
    let runtime = app.surface(window).unwrap().runtime();
    let tree = runtime.tree();
    assert_eq!(runtime.presentation().theme.scheme, expected.scheme);
    assert_eq!(tree.theme().palette, expected.palette);
    assert_eq!(tree.visual(tree.test_ids("canvas")[0]).background, Some(expected.palette.canvas));
    assert_eq!(tree.text(tree.test_ids("appearance")[0]).unwrap().text.as_ref(), format!("{:?}", expected.scheme));
}

fn chrome(app: &mut App) -> Vec<(SurfaceId, ColorScheme)> {
    app.runtime_mut()
        .take_host_commands()
        .into_iter()
        .filter_map(|command| match command {
            HostCommand::UpdateSurfaceChrome(SurfaceChromeUpdate::Presentation { window, color_scheme, .. }) => {
                Some((window, color_scheme))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn default_window_updates_retained_theme_environment_and_host_chrome_until_pinned() {
    let (mut app, _) = app();
    let preferences = |color_scheme| SystemPreferences { color_scheme, ..Default::default() };
    let dark = Theme::system(ColorScheme::Dark);
    let light = Theme::system(ColorScheme::Light);
    let fixed = light.clone().color(ColorToken::Canvas, rgb(0xfff5da));
    app.runtime_mut().set_system_preferences(preferences(ColorScheme::Dark)).unwrap();
    let following = app.open_surface(SurfaceOptions::default(), appearance_view).unwrap();
    let mut options = SurfaceOptions::default();
    options.presentation.theme = fixed.clone();
    let pinned = app.open_surface(options, appearance_view).unwrap();

    observe(&app, following, &dark);
    observe(&app, pinned, &fixed);
    assert_eq!(chrome(&mut app), [(following, ColorScheme::Dark), (pinned, ColorScheme::Light)]);
    for expected in [&light, &dark] {
        app.dispatch(following, Input::Host(HostReply::SystemPreferencesChanged(preferences(expected.scheme)))).unwrap();
        observe(&app, following, expected);
        observe(&app, pinned, &fixed);
        assert_eq!(chrome(&mut app), [(following, expected.scheme)]);
    }

    // An authored replacement with the current polarity must still pin the window.
    app.update_surface(following, |write| write.set_window_theme(dark.clone())).unwrap();
    chrome(&mut app);
    app.dispatch(following, Input::Host(HostReply::SystemPreferencesChanged(preferences(ColorScheme::Light)))).unwrap();
    observe(&app, following, &dark);
    observe(&app, pinned, &fixed);
    assert!(chrome(&mut app).is_empty());
}

fn accent_sample(id: &'static str) -> View {
    scoped(move |build| {
        let tint = build.env().tint;
        text(move |read: &mut ReadCx<'_>| format!("{:?}", read.get(tint).to_rgba8())).test_id(id).background(ColorToken::Accent)
    })
}

fn assert_accent_sample(tree: &Tree, id: &str) {
    let node = tree.test_ids(id)[0];
    let accent = tree.theme_at(node).palette.accent;
    assert_eq!(tree.visual(node).background, Some(accent));
    assert_eq!(tree.text(node).unwrap().text.as_ref(), format!("{:?}", accent.to_rgba8()));
}

#[test]
fn host_accent_updates_window_tokens_and_inherited_scopes() {
    let (mut app, probe) = app();
    let purple = rgb(0x9855cd);
    let green = rgb(0x258461);
    let local_tint = rgb(0xc74426);
    let prefs = |color_scheme, accent_color| SystemPreferences { color_scheme, accent_color, ..Default::default() };
    app.runtime_mut().set_system_preferences(prefs(ColorScheme::Light, Some(purple))).unwrap();
    let root = app.build(|build| build.env()).unwrap();
    let window = app
        .open_surface(SurfaceOptions::default(), move |_| {
            vstack()
                .child(accent_sample("accent"))
                .child(
                    vstack()
                        .environment(EnvOverrides { color_scheme: Some(ColorScheme::Dark), ..Default::default() })
                        .child(accent_sample("dark")),
                )
                .child(vstack().environment(EnvOverrides { tint: Some(local_tint), ..Default::default() }).child(accent_sample("tint")))
        })
        .unwrap();
    assert_eq!(chrome(&mut app), [(window, ColorScheme::Light)]);

    let palette = |app: &App| app.surface(window).unwrap().runtime().tree().theme().palette;
    let initial = palette(&app);
    assert_ne!(initial.accent, Theme::system(ColorScheme::Light).palette.accent);
    assert_eq!(app.update(|write| write.get(root.tint)).unwrap(), initial.accent);
    assert_accent_sample(app.surface(window).unwrap().runtime().tree(), "accent");

    for (scheme, seed) in [(ColorScheme::Light, Some(green)), (ColorScheme::Dark, Some(green)), (ColorScheme::Dark, None)] {
        let before = palette(&app);
        let preferences = prefs(scheme, seed);
        app.dispatch(window, Input::Host(HostReply::SystemPreferencesChanged(preferences.clone()))).unwrap();
        assert_eq!(chrome(&mut app), [(window, scheme)]);
        let runtime = app.surface(window).unwrap().runtime();
        let tree = runtime.tree();
        assert_eq!(runtime.presentation().theme.scheme, scheme);
        assert_eq!(runtime.presentation().theme.palette, tree.theme().palette);
        assert_eq!(tree.system_preferences(), &preferences);
        for id in ["accent", "dark", "tint"] {
            assert_accent_sample(tree, id);
        }
        let dark = tree.theme_at(tree.test_ids("dark")[0]);
        assert_eq!(dark.scheme, ColorScheme::Dark);
        assert_eq!(dark.palette.accent, tree.theme().palette.accent);
        assert_eq!(tree.theme_at(tree.test_ids("tint")[0]).palette.accent, local_tint);
        assert_ne!(tree.theme().palette.selection, before.selection);
        if seed.is_none() {
            assert_eq!(tree.theme().palette, Theme::system(scheme).palette);
        }
        let accent = tree.theme().palette.accent;
        assert_eq!(app.update(|write| write.get(root.tint)).unwrap(), accent);

        let projects = probe.lock().unwrap().projects;
        app.dispatch(window, Input::Host(HostReply::SystemPreferencesChanged(preferences))).unwrap();
        assert_eq!(probe.lock().unwrap().projects, projects);
        assert!(chrome(&mut app).is_empty());
    }
}

#[test]
fn window_replacements_with_explicit_accents_take_precedence() {
    let (mut app, _) = app();
    let preferences = |accent_color| SystemPreferences { accent_color: Some(accent_color), ..Default::default() };
    app.runtime_mut().set_system_preferences(preferences(rgb(0x9855cd))).unwrap();
    let window = app.open_surface(SurfaceOptions::default(), appearance_view).unwrap();

    for theme in [Theme::default().color(ColorToken::Accent, rgb(0xc74426)), Theme::default().with_accent(oklch(0.55, 0.14, 40.0))] {
        app.update_surface(window, |write| write.set_window_theme(theme.clone())).unwrap();
        chrome(&mut app);
        for accent in [rgb(0x258461), rgb(0x9855cd)] {
            app.dispatch(window, Input::Host(HostReply::SystemPreferencesChanged(preferences(accent)))).unwrap();
            observe(&app, window, &theme);
            assert!(chrome(&mut app).is_empty());
        }
    }
    app.update_surface(window, |write| write.set_window_theme(Theme::default())).unwrap();
    assert_ne!(app.surface(window).unwrap().runtime().tree().theme().palette.accent, Theme::default().palette.accent);
}
