//! Regression coverage for retained tab and segment indicators.

#![cfg(not(target_arch = "wasm32"))]

use octara::{NodeId, SurfaceRuntime, prelude::*};
use octara_inspect::HeadlessDriver;
use octara_ui::{Choice, ControlSize, segmented, tabs};

fn node(window: &SurfaceRuntime, name: &str) -> NodeId {
    let [node] = window.tree().test_ids(name) else { panic!("expected one node named {name}") };
    *node
}

#[test]
fn tabs_and_segments_move_the_indicator_between_selected_controls() {
    let mut driver = HeadlessDriver::default();
    let selected = driver.app_mut().build(|build| build.signal(Some("a"))).unwrap();
    let id = driver
        .app_mut()
        .open_surface(SurfaceOptions::default(), move |build| {
            let choices = build.list_from([("a", Choice::new("Short")), ("b", Choice::new("Much longer option"))]);
            vstack()
                .child(tabs(selected.into(), choices).id("tabs").label("Example tabs"))
                .child(segmented(selected.into(), choices).id("segments").label("Example segments"))
        })
        .unwrap();

    let assert_target = |window: &SurfaceRuntime, indicator: NodeId, option: &str| {
        let actual = window.geometry(indicator).unwrap().rect;
        let expected = window.geometry(node(window, option)).unwrap().rect;
        assert_eq!((actual.w, actual.h), (expected.w, expected.h), "{option} indicator size");
        assert_eq!(window.tree().physical_parent(indicator), Some(node(window, option)));
        assert!(matches!(window.tree().visual(indicator).layout_animation, Animation::Spring(_)));
        assert!(window.tree().scales_layout_animation(indicator));
    };

    let window = driver.app().runtime().surface(id).unwrap();
    let tab_indicator = node(window, "tabs-indicator");
    let segment_indicator = node(window, "segments-indicator");
    assert_target(window, tab_indicator, "tabs-tab-a");
    assert_target(window, segment_indicator, "segments-option-a");

    driver.app_mut().update_surface(id, |write| write.set(selected, Some("b"))).unwrap();

    let window = driver.app().runtime().surface(id).unwrap();
    let new_tab = node(window, "tabs-indicator");
    let new_segment = node(window, "segments-indicator");
    assert_ne!(new_tab, tab_indicator);
    assert_ne!(new_segment, segment_indicator);
    assert_target(window, new_tab, "tabs-tab-b");
    assert_target(window, new_segment, "segments-option-b");
}

#[test]
fn segment_dividers_follow_unselected_neighbors_through_selection_and_reorder() {
    let mut driver = HeadlessDriver::default();
    let (choices, selected) = driver
        .app_mut()
        .build(|b| (b.list_from([("a", Choice::new("A")), ("b", Choice::new("B")), ("c", Choice::new("C"))]), b.signal(Some("a"))))
        .unwrap();
    let id = driver
        .app_mut()
        .open_surface(SurfaceOptions::default(), move |_| {
            segmented(selected.into(), choices).id("segments").control_size(ControlSize::Small)
        })
        .unwrap();
    let assert_dividers = |driver: &HeadlessDriver, expected: [bool; 3]| {
        let window = driver.app().runtime().surface(id).unwrap();
        let tree = window.tree();
        let theme = tree.theme();
        let track = tree.physical_parent(node(window, "segments-option-a")).unwrap();
        let thumb = node(window, "segments-indicator");
        assert_eq!(tree.layout_style_ref(track).border, Edges::default());
        assert_eq!(tree.visual(track).background, Some(theme.get(ColorToken::Recessed)));
        assert_eq!(window.geometry(track).unwrap().rect.h, 26.0);
        assert_eq!(tree.layout_style_ref(thumb).border, Edges::default());
        assert_eq!(tree.visual(thumb).background, Some(theme.get(ColorToken::Elevated)));
        assert_eq!(tree.visual(thumb).shadow, Elevation::Subtle.into());
        for (key, expected) in ["a", "b", "c"].into_iter().zip(expected) {
            let option = node(window, &format!("segments-option-{key}"));
            let divider = tree
                .children(option)
                .iter()
                .copied()
                .find(|child| tree.is_shown(*child) && tree.visual(*child).background == Some(theme.get(ColorToken::Separator)));
            assert_eq!(divider.is_some(), expected, "{key}");
            if let Some(divider) = divider {
                let rect = window.geometry(divider).unwrap().rect;
                let option = window.geometry(option).unwrap().rect;
                assert_eq!((rect.w, rect.h), (1.0, 12.0));
                assert!((rect.right() - option.w).abs() < 0.001);
                assert_eq!(rect.y, (option.h - rect.h) * 0.5);
                assert_eq!(tree.visual(divider).pointer_events, Some(false));
            }
        }
    };

    assert_dividers(&driver, [false, true, false]);
    driver.app_mut().update_surface(id, |w| w.set(selected, Some("b"))).unwrap();
    assert_dividers(&driver, [false, false, false]);
    driver.app_mut().update_surface(id, |w| w.move_row(choices, &"b", 0)).unwrap();
    assert_dividers(&driver, [true, false, false]);
}
