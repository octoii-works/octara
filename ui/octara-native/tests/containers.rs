#![cfg(not(target_arch = "wasm32"))]

use octara::prelude::*;
use octara::{HostCommand, HostReply, Input, model::surface::host::capabilities::HostSurfaceKind};
use octara_inspect::HeadlessDriver;
use octara_native::{popover, sheet};

#[test]
fn native_sheets_close_from_the_surface_and_with_their_authoring_scope() {
    let mut driver = HeadlessDriver::default();
    driver
        .app_mut()
        .runtime_mut()
        .set_host_capabilities(
            HostCapabilities { native_sheet: true, ..HostCapabilities::for_surface(HostSurfaceKind::MacOs) },
            Default::default(),
        )
        .unwrap();
    let (open, mounted) = driver.app_mut().build(|build| (build.signal(true), build.signal(true))).unwrap();
    let parent = driver
        .app_mut()
        .open_surface(SurfaceOptions::default(), move |_| {
            vstack().child(show(move |read| read.get(mounted), move |_| sheet(open, |_| text("Child content"))))
        })
        .unwrap();

    let opened_child = |driver: &mut HeadlessDriver| {
        driver
            .take_host_commands()
            .into_iter()
            .find_map(|command| match command {
                HostCommand::OpenSurface(window) if window != parent => Some(window),
                _ => None,
            })
            .expect("independent child window")
    };
    let child = opened_child(&mut driver);
    let options = driver.app().runtime().surface(child).unwrap().options();
    assert_eq!(options.kind.parent(), Some(parent));
    driver.dispatch(child, Input::Host(HostReply::CloseRequested)).unwrap();
    assert!(driver.app().runtime().surface(child).is_none());
    assert!(!driver.app_mut().update(|write| write.get(open)).unwrap());

    driver.app_mut().update_surface(parent, |write| write.set(open, true)).unwrap();
    let child = opened_child(&mut driver);
    driver.app_mut().update_surface(parent, |write| write.set(mounted, false)).unwrap();
    assert!(driver.app().runtime().surface(child).is_none());
}

#[test]
fn unsupported_popovers_keep_their_anchored_content_in_the_parent() {
    let mut driver = HeadlessDriver::default();
    let window = driver
        .app_mut()
        .open_surface(SurfaceOptions::default(), |build| {
            let open = build.signal(true);
            vstack().child(popover(open, text("Anchor").test_id("anchor"), |_| text("Popover content").test_id("popover-content")))
        })
        .unwrap();
    let tree = driver.app().runtime().surface(window).unwrap().tree();
    assert!(!tree.test_ids("popover-content").is_empty());
    for command in driver.take_host_commands() {
        if let HostCommand::OpenSurface(id) = command {
            assert_eq!(id, window);
        }
    }
}

#[test]
fn nested_surfaces_keep_local_geometry_and_close_from_the_leaves() {
    let mut driver = HeadlessDriver::default();
    let open = |driver: &mut HeadlessDriver, kind| {
        driver
            .app_mut()
            .open_surface(SurfaceOptions { kind, ..Default::default() }, |_| {
                vstack().test_id("local-root").width(180).height(72).child(input().label("Editor").test_id("local-focus").autofocus())
            })
            .unwrap()
    };
    let parent = open(&mut driver, SurfaceKind::default());
    let sheet = open(
        &mut driver,
        SurfaceKind::Sheet {
            parent,
            spec: SheetSpec {
                detents: vec![SheetDetent::FitContent],
                selected_detent: Some(SheetDetent::FitContent),
                ..Default::default()
            },
        },
    );
    let popover =
        open(&mut driver, SurfaceKind::Popover { parent: sheet, anchor: Rect::new(45.0, 30.0, 20.0, 15.0), spec: PopoverSpec::default() });
    let surface_tree = driver.app().runtime().surface_tree();
    assert_eq!(surface_tree.roots().collect::<Vec<_>>(), [parent]);
    assert_eq!(surface_tree.children(parent).collect::<Vec<_>>(), [sheet]);
    assert_eq!(surface_tree.parent(popover), Some(sheet));
    for surface in [parent, sheet, popover] {
        let runtime = driver.app().runtime().surface(surface).unwrap();
        let tree = runtime.tree();
        let [root] = tree.test_ids("local-root") else { panic!("local root for {surface:?}") };
        let rect = runtime.geometry(*root).unwrap().rect;
        assert_eq!((rect.x, rect.y), (0.0, 0.0));
        assert_eq!(tree.focus(), tree.test_ids("local-focus").first().copied());
    }
    assert_eq!(driver.app().runtime().surface(sheet).unwrap().content_height(), Some(72.0));
    assert_eq!(SheetDetent::FitContent.resolve(400.0, 72.0), 72.0);
    assert_eq!(SheetDetent::FitContent.resolve(48.0, 72.0), 48.0);

    let rect = Rect::new(2.0, 3.0, 20.0, 10.0);
    driver.app_mut().update_surface(popover, move |write| write.set_transition_anchor("details", Some(rect))).unwrap();
    assert_eq!(driver.app().runtime().transition_anchors().get("details"), Some((popover, rect)));
    driver.take_host_commands();
    driver.app_mut().runtime_mut().close_surface(parent).unwrap();
    let closed: Vec<_> = driver
        .take_host_commands()
        .into_iter()
        .filter_map(|command| if let HostCommand::CloseSurface(surface) = command { Some(surface) } else { None })
        .collect();
    assert_eq!(closed, [popover, sheet, parent]);
    assert!(driver.app().runtime().surface_tree().roots().next().is_none());
    assert!(driver.app().runtime().transition_anchors().get("details").is_none());
}
