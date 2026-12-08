#![cfg(not(target_arch = "wasm32"))]

use octara::module::{HostEffect, HostOperation, SurfaceAction};

use octara::prelude::*;
use octara::{HostReply, Input, InteractionEvent, PointerId, PointerKind};
use octara_inspect::HeadlessDriver;
use octara_native::titlebar_drag_area;

#[test]
fn native_chrome_reserves_the_reported_band_and_collapses_without_lights() {
    let mut driver = HeadlessDriver::default();
    let window = driver
        .app_mut()
        .open_surface(SurfaceOptions::default(), |b| {
            vstack().fill().child(titlebar_drag_area(b).test_id("drag-area")).child(text("Content").test_id("content"))
        })
        .unwrap();
    let top = |driver: &HeadlessDriver| {
        let runtime = driver.app().runtime().surface(window).unwrap();
        let node = |id| runtime.tree().test_ids(id)[0];
        (runtime.tree().is_shown(node("drag-area")), runtime.geometry(node("content")).unwrap().rect.y)
    };
    assert_eq!(top(&driver), (false, 0.0));
    driver
        .dispatch(
            window,
            Input::Host(HostReply::ChromeChanged(SurfaceChromeMetrics {
                titlebar_height: 26.0,
                traffic_light_rect: Some(Rect::new(14.0, 14.0, 54.0, 14.0)),
                leading_inset: 68.0,
                trailing_inset: 0.0,
                ..Default::default()
            })),
        )
        .unwrap();
    assert_eq!(top(&driver), (true, 28.0));
    let position = point(100.0, 8.0);
    let target = driver.with_sampled_frame(window, |frame| frame.hit_test(position)).unwrap().unwrap();
    driver
        .dispatch(
            window,
            Input::Interaction(InteractionEvent::PointerDown {
                id: PointerId(1),
                kind: PointerKind::Mouse,
                target,
                pos: position,
                button: Button::Primary,
                mods: Modifiers::empty(),
            }),
        )
        .unwrap();
    assert!(
        driver.take_host_effects().iter().any(|effect| matches!(effect, HostEffect::Invoke { anchor, operation: HostOperation::System(SurfaceAction::StartWindowDrag), .. } if anchor.surface == window))
    );
    driver.dispatch(window, Input::Host(HostReply::ChromeChanged(SurfaceChromeMetrics::default()))).unwrap();
    assert_eq!(top(&driver), (false, 0.0));
}

#[test]
fn tracking_separator_follows_the_committed_split_pane_divider() {
    use octara_headless::data::split_pane::{SplitPaneOptions, SplitPaneState, SplitPaneValue};
    use octara_native::tracking_separator;

    let mut driver = HeadlessDriver::default();
    let (state, observed) = driver
        .app_mut()
        .build(|build| (SplitPaneState::new(build, SplitPaneValue::new(150.0), SplitPaneOptions::default()), build.signal(None::<f32>)))
        .unwrap();
    let window = driver
        .app_mut()
        .open_surface(SurfaceOptions::default(), move |build| {
            build.watch(
                move |read| tracking_separator("split", state, read),
                move |write, item, _| {
                    let position = item.as_ref().and_then(|item| match item {
                        ToolbarItem::TrackingSeparator { position, .. } => Some(*position),
                        _ => None,
                    });
                    write.set(observed, position);
                },
            );
            let panes = state.root(
                hstack()
                    .width(460.0)
                    .height(80.0)
                    .child(text("First").shrink(0.0).style_with(move |read, style| style.width(state.primary_size(read))))
                    .child(state.divider(hstack().width(12.0).fill_height().shrink(0.0).test_id("panes-divider")))
                    .child(text("Second").grow(1.0)),
            );
            hstack().padding(Edges::left(75)).child(panes)
        })
        .unwrap();
    let center = |driver: &HeadlessDriver| {
        let tree = driver.app().runtime().surface(window).unwrap().tree();
        let node = tree.test_ids("panes-divider")[0];
        let rect = tree.node_bounds(node).expect("committed divider");
        rect.x + rect.w * 0.5
    };
    let initial = center(&driver);
    assert_eq!(driver.app_mut().update(|write| write.get(observed)).unwrap(), Some(initial));
    assert!(initial > 200.0);
    driver.app_mut().update_surface(window, |write| write.update(state.value(), |value| value.primary_size = 200.0)).unwrap();
    assert_eq!(driver.app_mut().update(|write| write.get(observed)).unwrap(), Some(center(&driver)));
    assert!(center(&driver) > initial);
}

#[test]
fn chrome_builders_keep_toolbar_order() {
    use octara_native::window_toolbar;

    let items = [ToolbarItem::FlexibleSpace, ToolbarItem::TrackingSeparator { id: "split".into(), position: 199.0 }];
    assert_eq!(window_toolbar(items.clone()).items, items);
}
