use octara::{HostReply, Input, NodeId, SurfaceRuntime, prelude::*};
use octara_headless::SelectionModel;
use octara_inspect::HeadlessDriver;
use octara_ui::{
    Choice, ControlSize, ListboxState, button, checkbox, icon_button, radio_group, search_field, secure_field, select, text_area,
    text_field, toggle_button,
};

fn node(window: &SurfaceRuntime, name: &str) -> NodeId {
    let [node] = window.tree().test_ids(name) else { panic!("expected one node named {name}") };
    *node
}

fn bounds(window: &SurfaceRuntime, name: &str) -> Rect {
    window.geometry(node(window, name)).unwrap().rect
}

#[test]
fn pointer_controls_use_compact_metrics_and_touch_controls_keep_their_targets() {
    for touch in [false, true] {
        let mut driver = HeadlessDriver::default();
        let id = driver
            .app_mut()
            .open_surface(SurfaceOptions { touch, ..Default::default() }, |b| {
                let query = b.signal("Filter".to_owned());
                let choices = b.list_from([("one", Choice::new("One"))]);
                let selected = b.signal(Some("one"));
                let picker = ListboxState::new(b, choices, SelectionModel::Single(selected.into()));
                vstack()
                    .child(
                        hstack()
                            .align(Align::Center)
                            .child(button("Small").control_size(ControlSize::Small).test_id("small"))
                            .child(button("Regular").test_id("regular"))
                            .child(button("Large").control_size(ControlSize::Large).test_id("large"))
                            .child(icon_button(octara_ui::UiGlyph::Close).label("Close").test_id("icon"))
                            .child(select(picker).test_id("select").build(b)),
                    )
                    .child(hstack().child(select(picker).control_size(ControlSize::Small).test_id("small-select").build(b)))
                    .child(text_field(query.into()).test_id("text"))
                    .child(search_field(query.into()).input_id("query").test_id("search"))
                    .child(secure_field(query.into()).input_id("password").test_id("secure"))
            })
            .unwrap();
        let window = driver.app().runtime().surface(id).unwrap();
        for (name, desktop_height) in [
            ("small", 22.),
            ("regular", 26.),
            ("large", 34.),
            ("icon", 24.),
            ("select", 26.),
            ("small-select", 22.),
            ("text", 26.),
            ("search", 26.),
            ("secure", 26.),
        ] {
            let rect = bounds(window, name);
            if touch {
                assert!(rect.w >= 44.0 && rect.h >= 44.0, "{name}: {rect:?}");
            } else {
                assert_eq!(rect.h, desktop_height, "{name}: {rect:?}");
            }
        }
        assert_eq!(bounds(window, "icon").w, if touch { 44.0 } else { 24.0 });
        assert!(bounds(window, "select").w < 100.0);
    }
}

#[test]
fn native_chrome_resolves_by_token_and_keeps_focus_and_checkable_edges() {
    let mut driver = HeadlessDriver::default();
    let id = driver
        .app_mut()
        .open_surface(SurfaceOptions::default(), |b| {
            let value = b.signal(String::new());
            let checked = b.signal(false);
            let mark = b.signal(Checked::Unchecked);
            let choices = b.list_from([("a", Choice::new("One"))]);
            let selected = b.signal(None::<&str>);
            let picker = ListboxState::new(b, choices, SelectionModel::Single(selected.into()));
            vstack()
                .child(button("Save").test_id("save"))
                .child(button("Delete").destructive().test_id("delete"))
                .child(select(picker).test_id("picker").build(b))
                .child(toggle_button("Pin").ghost().pressed(checked.into()).test_id("pin"))
                .child(text_field(value.into()).test_id("editor"))
                .child(text_area(value.into()).test_id("area"))
                .child(search_field(value.into()).input_id("query").test_id("search"))
                .child(checkbox(mark.into()).test_id("check").label("Check"))
                .child(radio_group(selected).options(choices).test_id("radio"))
        })
        .unwrap();

    for scheme in [ColorScheme::Light, ColorScheme::Dark] {
        let theme = Theme::system(scheme);
        driver.app_mut().update_surface(id, |w| w.set_window_theme(theme.clone())).unwrap();
        let window = driver.app().runtime().surface(id).unwrap();
        let tree = window.tree();
        for name in ["save", "picker", "delete", "pin", "search"] {
            assert_eq!(tree.layout_style_ref(node(window, name)).border, Edges::default(), "{name}");
        }
        for name in ["save", "picker"] {
            let visual = tree.visual(node(window, name));
            assert_eq!(visual.background, Some(theme.get(ColorToken::Fill)));
            assert_eq!(visual.shadow, Elevation::Subtle.into());
        }
        let visual = tree.visual(node(window, "delete"));
        assert_eq!(visual.background, Some(theme.get(ColorToken::Danger).with_alpha(0.10)));
        assert_eq!(visual.text, theme.get(ColorToken::Danger));
        assert_eq!(tree.visual(node(window, "pin")).background, Some(Color::TRANSPARENT));
        for name in ["editor", "area"] {
            let editor = node(window, name);
            assert_ne!(tree.layout_style_ref(editor).border, Edges::default());
            assert_eq!(tree.visual(editor).border, theme.get(ColorToken::Border));
        }
        let search = tree.visual(node(window, "search"));
        assert_eq!(search.background, Some(theme.get(ColorToken::Recessed)));
        assert_eq!(bounds(window, "search").corner_radii(search.radius), [13.0; 4]);
        assert_eq!(search.ring.unwrap().color.components[3], 0.0);
        for name in ["check", "radio-option-a"] {
            let edge = tree.subtree(node(window, name)).find(|mark| tree.visual(*mark).border == theme.get(ColorToken::Outline)).unwrap();
            assert_eq!(window.geometry(edge).unwrap().border, [1.0; 4].into());
        }
    }

    let window = driver.app().runtime().surface(id).unwrap();
    let target = Some(window.tree().guard(node(window, "query")));
    assert!(driver.dispatch(id, Input::Host(HostReply::FocusChanged { target, visible: true })).unwrap().handled);
    let window = driver.app().runtime().surface(id).unwrap();
    let search = window.tree().visual(node(window, "search"));
    assert_eq!(search.ring.unwrap().color, window.tree().theme().get(ColorToken::Focus).with_alpha(0.55));

    let target = window.tree().guard(node(window, "pin"));
    let activation = HostReply::SemanticAction { target, action: SemanticAction::Activate };
    assert!(driver.dispatch(id, Input::Host(activation)).unwrap().handled);
    let window = driver.app().runtime().surface(id).unwrap();
    let tree = window.tree();
    let toggle = node(window, "pin");
    assert_eq!(tree.semantics(toggle).unwrap().checked, Some(Checked::Checked));
    assert_eq!(tree.visual(toggle).background, Some(tree.theme().get(ColorToken::AccentSubtle)));
}
