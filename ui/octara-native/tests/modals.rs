#![cfg(not(target_arch = "wasm32"))]

use octara::module::{CallTicket, HostEffect, HostOperation};
use octara::{HostReply, Input, InteractionEvent, Tree, module::HostSurfaceKind, prelude::*};
use octara_headless::core::collection::Choice;
use octara_inspect::HeadlessDriver;
use octara_native::{alert, color_picker, context_menu, date_picker, menu_button, popup_menu, select};

fn native_capabilities() -> HostCapabilities {
    HostCapabilities {
        native_popup_menu: true,
        native_alert: true,
        native_date_picker: true,
        native_color_picker: true,
        ..HostCapabilities::for_surface(HostSurfaceKind::MacOs)
    }
}

fn tree(driver: &HeadlessDriver, window: SurfaceId) -> &Tree {
    driver.app().runtime().surface(window).unwrap().tree()
}

fn send(driver: &mut HeadlessDriver, window: SurfaceId, reply: HostReply) -> bool {
    driver.dispatch(window, Input::Host(reply)).unwrap().handled
}

fn action(driver: &mut HeadlessDriver, window: SurfaceId, name: &str, action: SemanticAction) -> bool {
    let tree = tree(driver, window);
    let [node] = tree.test_ids(name) else { panic!("expected one {name}") };
    let target = tree.guard(*node);
    send(driver, window, HostReply::SemanticAction { target, action })
}

fn activate(driver: &mut HeadlessDriver, window: SurfaceId, name: &str) {
    assert!(action(driver, window, name, SemanticAction::Activate), "activate {name}");
}

fn result(driver: &mut HeadlessDriver, window: SurfaceId, id: CallTicket, result: ModalResult) -> bool {
    driver.complete_host_effect(window, id, result).unwrap().handled
}

fn modal(driver: &mut HeadlessDriver) -> (CallTicket, ModalRequest) {
    let requests: Vec<_> = driver
        .take_host_effects()
        .into_iter()
        .filter_map(|command| match command {
            HostEffect::Invoke { ticket: id, operation: HostOperation::Modal(modal), .. } => Some((id, modal)),
            _ => None,
        })
        .collect();
    let [request] = <[_; 1]>::try_from(requests).expect("one native modal");
    request
}

fn assert_custom(driver: &mut HeadlessDriver, window: SurfaceId, id: &str) {
    assert_eq!(tree(driver, window).test_ids(id).len(), 1, "missing rendered {id}");
    assert!(
        !driver.take_host_effects().iter().any(|command| matches!(command, HostEffect::Invoke { operation: HostOperation::Modal(_), .. }))
    );
}

fn commands_menu() -> Menu {
    Menu {
        name: "Actions".into(),
        items: vec![MenuItem::Action {
            id: "save".into(),
            label: "Save".into(),
            enabled: true,
            checked: None,
            shortcut: None,
            icon: None,
            role: MenuItemRole::Default,
            subtitle: None,
        }],
    }
}

#[test]
fn native_single_select_rechecks_choice_availability_and_ignores_cancellation() {
    let mut driver = HeadlessDriver::default();
    driver.app_mut().runtime_mut().set_host_capabilities(native_capabilities(), Default::default()).unwrap();
    let (rows, selected) = driver
        .app_mut()
        .build(|b| {
            (
                b.list_from([("a", Choice::new("First")), ("b", Choice::new("Second")), ("c", Choice::new("Disabled").disabled(true))]),
                b.signal(Some("a")),
            )
        })
        .unwrap();
    let window = driver
        .app_mut()
        .open_surface(SurfaceOptions::default(), move |b| select(rows, selected).test_id("choice").label("Choice").build(b))
        .unwrap();

    activate(&mut driver, window, "choice");
    let (id, ModalRequest::PopupMenu { menu, .. }) = modal(&mut driver) else { panic!("expected a menu") };
    assert!(matches!(menu.items[0], MenuItem::Action { checked: Some(true), .. }));
    assert!(matches!(menu.items[2], MenuItem::Action { enabled: false, .. }));
    assert!(!result(&mut driver, window, id, ModalResult::PopupMenu(Some("2".into()))));
    assert!(result(&mut driver, window, id, ModalResult::PopupMenu(None)));
    assert_eq!(driver.app_mut().update_surface(window, |write| write.get(selected)).unwrap(), Some("a"));

    activate(&mut driver, window, "choice");
    let (id, _) = modal(&mut driver);
    driver
        .app_mut()
        .update_surface(window, |write| {
            write.update_row(rows, &"b", |choice| *choice = Choice::new("Second").disabled(true));
        })
        .unwrap();
    assert!(result(&mut driver, window, id, ModalResult::PopupMenu(Some("1".into()))));
    assert_eq!(driver.app_mut().update_surface(window, |write| write.get(selected)).unwrap(), Some("a"));

    driver
        .app_mut()
        .update_surface(window, |write| {
            write.update_row(rows, &"b", |choice| *choice = Choice::new("Second"));
        })
        .unwrap();
    activate(&mut driver, window, "choice");
    let (id, _) = modal(&mut driver);
    assert!(result(&mut driver, window, id, ModalResult::PopupMenu(Some("1".into()))));
    assert_eq!(driver.app_mut().update_surface(window, |write| write.get(selected)).unwrap(), Some("b"));
}

#[test]
fn native_confirmation_and_pickers_only_commit_returned_values() {
    let mut driver = HeadlessDriver::default();
    driver.app_mut().runtime_mut().set_host_capabilities(native_capabilities(), Default::default()).unwrap();
    let (open, confirmed, date, color) =
        driver.app_mut().build(|b| (b.signal(true), b.signal(false), b.signal(0), b.signal(Color::new([0.0, 0.0, 0.0, 0.5])))).unwrap();
    let window = driver
        .app_mut()
        .open_surface(SurfaceOptions::default(), move |_| {
            vstack()
                .child(
                    alert(open, "Delete?")
                        .test_id("confirmation")
                        .detail("This removes the item.")
                        .buttons([
                            AlertButton::new("Cancel").role(MenuItemRole::Cancel),
                            AlertButton::new("Delete").role(MenuItemRole::Destructive),
                        ])
                        .on_result(move |write, index| write.set(confirmed, index == Some(1))),
                )
                .child(date_picker(date).test_id("date").bounds(Some(0), Some(172_800)))
                .child(color_picker(color).test_id("color"))
        })
        .unwrap();

    let (id, ModalRequest::Alert { buttons, .. }) = modal(&mut driver) else { panic!("expected an alert") };
    assert_eq!(buttons[0].role, MenuItemRole::Cancel);
    assert_eq!(buttons[1].role, MenuItemRole::Destructive);
    assert!(result(&mut driver, window, id, ModalResult::Alert(Some(0))));
    assert_eq!(driver.app_mut().update_surface(window, |write| (write.get(open), write.get(confirmed))).unwrap(), (false, false));
    driver.app_mut().update_surface(window, |write| write.set(open, true)).unwrap();
    let (id, _) = modal(&mut driver);
    assert!(result(&mut driver, window, id, ModalResult::Alert(Some(1))));
    assert!(driver.app_mut().update_surface(window, |write| write.get(confirmed)).unwrap());

    activate(&mut driver, window, "date");
    let (id, ModalRequest::DatePicker { spec, .. }) = modal(&mut driver) else { panic!("expected a date picker") };
    assert_eq!((spec.value, spec.maximum), (0, Some(172_800)));
    assert!(!result(&mut driver, window, id, ModalResult::DatePicker(Some(-1))));
    assert!(result(&mut driver, window, id, ModalResult::DatePicker(Some(86_400))));
    assert_eq!(driver.app_mut().update_surface(window, |write| write.get(date)).unwrap(), 86_400);

    activate(&mut driver, window, "color");
    let (id, ModalRequest::ColorPicker { spec, .. }) = modal(&mut driver) else { panic!("expected a color picker") };
    assert!(!spec.alpha);
    assert!(result(&mut driver, window, id, ModalResult::ColorPicker(Some(rgb(0xff0000)))));
    assert_eq!(driver.app_mut().update_surface(window, |write| write.get(color)).unwrap().components, [1.0, 0.0, 0.0, 0.5]);
}

#[test]
fn all_menu_invocations_route_and_programmatic_dismissal_rejects_a_late_result() {
    let mut driver = HeadlessDriver::default();
    driver.app_mut().runtime_mut().set_host_capabilities(native_capabilities(), Default::default()).unwrap();
    let (open, saves) = driver.app_mut().build(|build| (build.signal(false), build.signal(0))).unwrap();
    let window = driver
        .app_mut()
        .open_surface(SurfaceOptions::default(), move |build| {
            vstack()
                .on_command("save", move |write| write.update(saves, |saves| *saves += 1))
                .child(menu_button("Actions", |_| commands_menu()).test_id("action-button").build(build))
                .child(context_menu(build, text("Canvas").size(80.0).test_id("context"), |_| commands_menu()))
                .child(popup_menu(open, |_| commands_menu(), point(36.0, 72.0)))
        })
        .unwrap();

    activate(&mut driver, window, "action-button");
    let (id, request) = modal(&mut driver);
    assert!(matches!(request, ModalRequest::PopupMenu { ref menu, at } if *menu == commands_menu() && at.y > 0.0), "{request:?}");
    assert!(result(&mut driver, window, id, ModalResult::PopupMenu(None)));

    let node = tree(&driver, window).test_ids("context")[0];
    let target = tree(&driver, window).guard(node);
    assert!(send(&mut driver, window, HostReply::ContextMenuRequested { target }));
    let (id, request) = modal(&mut driver);
    assert!(matches!(request, ModalRequest::PopupMenu { at, .. } if at.y > 80.0), "{request:?}");
    assert!(result(&mut driver, window, id, ModalResult::PopupMenu(Some("save".into()))));

    driver.app_mut().update_surface(window, |write| write.set(open, true)).unwrap();
    let (id, request) = modal(&mut driver);
    assert!(matches!(request, ModalRequest::PopupMenu { at, .. } if at == point(36.0, 72.0)));
    driver.app_mut().update_surface(window, |write| write.set(open, false)).unwrap();
    assert!(
        driver
            .take_host_effects()
            .iter()
            .any(|command| matches!(command, HostEffect::Cancel { ticket: dismissed, .. } if *dismissed == id))
    );
    assert!(!result(&mut driver, window, id, ModalResult::PopupMenu(Some("save".into()))));
    assert_eq!(driver.app_mut().update_surface(window, |write| write.get(saves)).unwrap(), 1);
}

#[test]
fn unsupported_hosts_render_deterministic_look_specific_fallbacks() {
    for (surface, radius) in [
        (HostSurfaceKind::Headless, 6.0),
        (HostSurfaceKind::Web, 6.0),
        (HostSurfaceKind::MacOs, 12.0),
        (HostSurfaceKind::Windows, 8.0),
        (HostSurfaceKind::Android, 24.0),
    ] {
        let mut driver = HeadlessDriver::default();
        driver.app_mut().runtime_mut().set_host_capabilities(HostCapabilities::for_surface(surface), Default::default()).unwrap();
        let (date, color, open, answer, saves, choice) = driver
            .app_mut()
            .build(|build| {
                (
                    build.signal(0),
                    build.signal(rgb(0x000000)),
                    build.signal(false),
                    build.signal(None),
                    build.signal(0),
                    build.signal(None::<&str>),
                )
            })
            .unwrap();
        let window = driver
            .app_mut()
            .open_surface(SurfaceOptions::default(), move |build| {
                let rows = build.list_from([("first", Choice::new("First")), ("second", Choice::new("Second"))]);
                vstack()
                    .on_command("save", move |write| write.update(saves, |saves| *saves += 1))
                    .child(menu_button("Actions", |_| commands_menu()).test_id("actions"))
                    .child(select(rows, choice).test_id("choice"))
                    .child(date_picker(date).test_id("date").bounds(Some(0), Some(86_400)))
                    .child(color_picker(color).test_id("color").alpha(true))
                    .child(alert(open, "Confirm?").test_id("fallback-alert").on_result(move |write, index| write.set(answer, Some(index))))
            })
            .unwrap();

        activate(&mut driver, window, "actions");
        assert_custom(&mut driver, window, "actions-menu");
        let node = tree(&driver, window).test_ids("actions-menu")[0];
        assert_eq!(tree(&driver, window).visual(node).radius, [radius; 4]);
        activate(&mut driver, window, "actions-action-save");
        assert_eq!(driver.app_mut().update_surface(window, |write| write.get(saves)).unwrap(), 1);
        driver.advance_to(std::time::Duration::from_millis(70)).unwrap();

        activate(&mut driver, window, "choice");
        assert_custom(&mut driver, window, "choice-list");
        activate(&mut driver, window, "choice-option-second");
        assert_eq!(driver.app_mut().update_surface(window, |write| write.get(choice)).unwrap(), Some("second"));

        activate(&mut driver, window, "date");
        assert_custom(&mut driver, window, "date-popover");
        activate(&mut driver, window, "date-previous-day");
        assert!(!action(&mut driver, window, "date-apply", SemanticAction::Activate));
        activate(&mut driver, window, "date-next-day");
        activate(&mut driver, window, "date-next-day");
        activate(&mut driver, window, "date-apply");
        assert_eq!(driver.app_mut().update_surface(window, |write| write.get(date)).unwrap(), 86_400);

        activate(&mut driver, window, "color");
        assert_custom(&mut driver, window, "color-popover");
        let node = tree(&driver, window).test_ids("color-red")[0];
        let target = tree(&driver, window).guard(node);
        send(&mut driver, window, HostReply::FocusChanged { target: Some(target), visible: true });
        let key = Input::Interaction(InteractionEvent::Key(KeyEvent::new(Key::Right, Modifiers::empty())));
        assert!(driver.dispatch(window, key).unwrap().handled);
        assert_eq!(driver.app_mut().update_surface(window, |write| write.get(color)).unwrap(), rgb(0x000000));
        activate(&mut driver, window, "color-apply");
        assert!(driver.app_mut().update_surface(window, |write| write.get(color)).unwrap().components[0] > 0.0);

        driver.app_mut().update_surface(window, |write| write.set(open, true)).unwrap();
        assert_custom(&mut driver, window, "fallback-alert");
        activate(&mut driver, window, "fallback-alert-button-0");
        assert_eq!(driver.app_mut().update_surface(window, |write| write.get(answer)).unwrap(), Some(Some(0)));
        driver.app_mut().update_surface(window, |write| write.set(open, true)).unwrap();
        let escape = Input::Interaction(InteractionEvent::Key(KeyEvent::new(Key::Escape, Modifiers::empty())));
        assert!(driver.dispatch(window, escape).unwrap().handled);
        assert_eq!(driver.app_mut().update_surface(window, |write| write.get(answer)).unwrap(), Some(None));
    }
}

#[test]
fn a_capability_change_keeps_the_open_menu_available_in_the_fallback() {
    let mut driver = HeadlessDriver::default();
    driver.app_mut().runtime_mut().set_host_capabilities(native_capabilities(), Default::default()).unwrap();
    let open = driver.app_mut().build(|build| build.signal(false)).unwrap();
    let window = driver
        .app_mut()
        .open_surface(SurfaceOptions::default(), move |build| {
            vstack().child(popup_menu(open, |_| commands_menu(), point(50.0, 70.0)).test_id("point-popup")).child(context_menu(
                build,
                text("Source").size(120.0).test_id("context-source"),
                |_| commands_menu(),
            ))
        })
        .unwrap();
    driver.app_mut().update_surface(window, |write| write.set(open, true)).unwrap();
    let (native_id, _) = modal(&mut driver);
    driver
        .app_mut()
        .runtime_mut()
        .set_host_capabilities(HostCapabilities::for_surface(HostSurfaceKind::Windows), Default::default())
        .unwrap();
    assert!(driver.take_host_effects().iter().any(|command| matches!(command, HostEffect::Cancel { ticket: id, .. } if *id == native_id)));
    assert!(!result(&mut driver, window, native_id, ModalResult::PopupMenu(Some("save".into()))));
    assert_custom(&mut driver, window, "point-popup-menu");
    let node = tree(&driver, window).test_ids("point-popup-menu")[0];
    let bounds = tree(&driver, window).node_bounds(node).unwrap();
    assert_eq!(bounds.x, 50.0);
    assert!(bounds.y >= 70.0);

    driver.app_mut().update_surface(window, |write| write.set(open, false)).unwrap();
    let node = tree(&driver, window).test_ids("context-source")[0];
    let target = tree(&driver, window).guard(node);
    assert!(send(&mut driver, window, HostReply::ContextMenuRequested { target }));
    assert_custom(&mut driver, window, "context-menu");
}
