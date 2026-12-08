#![cfg(not(target_arch = "wasm32"))]

use octara::{HostReply, Input, InteractionEvent, NodeId, PointerId, PointerKind, SurfaceRuntime, prelude::*};
use octara_inspect::HeadlessDriver;
use octara_ui::{DialogState, ModalAction, OverlayExt, PopupOptions, SheetEdge, SheetState, button, dialog, sheet};
use std::time::Duration;

#[test]
fn themed_slide_overs_follow_window_edges_and_the_sheet_scrim_dismisses() {
    let mut driver = HeadlessDriver::default();
    let (sheet_open, drawer_open) = driver.app_mut().build(|build| (build.signal(true), build.signal(false))).unwrap();
    let viewport =
        SurfaceViewport { size: Size::new(400.0, 300.0), scale: 1.0, safe_area: None, keyboard_inset: 60.0, ..Default::default() };
    let id = driver
        .app_mut()
        .open_surface(SurfaceOptions { viewport, ..Default::default() }, move |build| {
            vstack().size(fraction(1.0)).child((
                sheet(SheetState::new(build, sheet_open, SheetEdge::Bottom, 160.0))
                    .test_id("sheet")
                    .title("Filters")
                    .extent(160.0)
                    .content(|_| text("Filters go here")),
                sheet(SheetState::new(build, drawer_open, SheetEdge::Trailing, 160.0))
                    .test_id("drawer")
                    .title("Details")
                    .extent(160.0)
                    .content(|_| text("A selected item")),
            ))
        })
        .unwrap();
    {
        let window = driver.app().runtime().surface(id).unwrap();
        let [panel] = window.tree().test_ids("sheet") else { panic!("expected one sheet") };
        assert_eq!(window.geometry(*panel).unwrap().rect, Rect::new(0.0, 80.0, 400.0, 160.0));
        assert_eq!(window.tree().semantics(*panel).unwrap().role, Some(SemanticRole::Dialog));
        let pos = point(20.0, 30.0);
        let contact = PointerId(1);
        let mods = Modifiers::empty();
        let target = window.hit_test(pos).unwrap();
        let event = InteractionEvent::PointerDown { id: contact, kind: PointerKind::Mouse, target, pos, button: Button::Primary, mods };
        driver.dispatch(id, Input::Interaction(event)).unwrap();
        let target = driver.app().runtime().surface(id).unwrap().hit_test(pos);
        driver.dispatch(id, Input::Interaction(InteractionEvent::PointerUp { id: contact, target, pos, mods })).unwrap();
    }
    assert!(!driver.app_mut().update(|write| write.get(sheet_open)).unwrap());
    driver.advance_to(Duration::from_secs(1)).unwrap();
    driver.app_mut().update(|write| write.set(drawer_open, true)).unwrap();
    driver.advance_to(Duration::from_secs(2)).unwrap();
    let window = driver.app().runtime().surface(id).unwrap();
    assert!(window.tree().test_ids("sheet").is_empty());
    let [panel] = window.tree().test_ids("drawer") else { panic!("expected one drawer") };
    assert_eq!(window.geometry(*panel).unwrap().rect, Rect::new(240.0, 0.0, 160.0, 240.0));
    driver.app_mut().runtime_mut().set_system_preferences(SystemPreferences { reduced_motion: true, ..Default::default() }).unwrap();
    driver.app_mut().update(|write| write.set(drawer_open, false)).unwrap();
    assert!(driver.app().runtime().surface(id).unwrap().tree().test_ids("drawer").is_empty());
}

#[test]
fn adaptive_dialog_keeps_its_panel_on_resize_and_dismisses_with_a_swipe() {
    let mut driver = HeadlessDriver::default();
    let open = driver.app_mut().build(|build| build.signal(true)).unwrap();
    let wide = SurfaceViewport { size: Size::new(900.0, 600.0), ..Default::default() };
    let id = driver
        .app_mut()
        .open_surface(SurfaceOptions { viewport: wide.clone(), ..Default::default() }, move |_| {
            vstack().size(fraction(1.0)).child(
                dialog(DialogState::controlled(open.into()))
                    .test_id("adaptive")
                    .title("Filters")
                    .adaptive_sheet(true)
                    .content(|_| vstack().height(160).child("Filters go here")),
            )
        })
        .unwrap();
    let panel = {
        let window = driver.app().runtime().surface(id).unwrap();
        let [panel] = window.tree().test_ids("adaptive") else { panic!("expected one centered dialog") };
        assert!(window.geometry(*panel).unwrap().rect.x > 0.0);
        assert_eq!(window.tree().visual(*panel).translation.unwrap().offset(0.0), Vec2::default());
        *panel
    };

    let compact = SurfaceViewport { size: Size::new(420.0, 600.0), keyboard_inset: 72.0, ..wide };
    driver.dispatch(id, Input::Host(HostReply::ViewportChanged(compact.clone()))).unwrap();
    let (start, end, target) = {
        let window = driver.app().runtime().surface(id).unwrap();
        assert_eq!(window.tree().test_ids("adaptive"), &[panel]);
        let rect = window.geometry(panel).unwrap().rect;
        assert_eq!(rect.w, compact.size.width);
        assert_eq!(rect.bottom(), compact.unobscured_size().height);
        let [handle] = window.tree().test_ids("adaptive-handle") else { panic!("expected a sheet handle") };
        let expected = *handle;
        let handle = window.geometry(expected).unwrap().rect;
        let start = point(rect.x + handle.x + 30.0, rect.y + handle.y + 12.0);
        let end = point(start.x, start.y + rect.h * 0.60);
        let hit = window.hit_test(start).expect("the sheet handle can be grabbed");
        assert_eq!(hit.hit.node(), Some(expected), "expected the header at {start:?}; panel {rect:?}, header {handle:?}");
        (start, end, hit)
    };
    let id_pointer = PointerId(1);
    let mods = Modifiers::empty();
    driver
        .dispatch(
            id,
            Input::Interaction(InteractionEvent::PointerDown {
                id: id_pointer,
                kind: PointerKind::Touch,
                target,
                pos: start,
                button: Button::Primary,
                mods,
            }),
        )
        .unwrap();
    driver.advance_to(Duration::from_millis(120)).unwrap();
    driver.dispatch(id, Input::Interaction(InteractionEvent::PointerMove { id: id_pointer, pos: end, mods })).unwrap();
    let window = driver.app().runtime().surface(id).unwrap();
    assert!(window.tree().visual(panel).translation.unwrap().distance.value(0.12) > 0.0);
    let target = window.hit_test(end);
    driver.dispatch(id, Input::Interaction(InteractionEvent::PointerUp { id: id_pointer, target, pos: end, mods })).unwrap();
    assert!(!driver.app_mut().update(|write| write.get(open)).unwrap());
    driver.advance_to(Duration::from_secs(1)).unwrap();
    assert!(driver.app().runtime().surface(id).unwrap().tree().test_ids("adaptive").is_empty());
}

#[test]
fn alerts_distribute_actions_and_prefer_cancel_for_the_keyboard() {
    let mut driver = HeadlessDriver::default();
    let (open, stacked, destroyed) = driver.app_mut().build(|build| (build.signal(true), build.signal(false), build.signal(0))).unwrap();
    let id = driver
        .app_mut()
        .open_surface(SurfaceOptions::default(), move |_| {
            vstack()
                .alert(open.into(), move |alert| {
                    alert
                        .test_id("confirm")
                        .title("Delete draft?")
                        .description("The draft is removed immediately.")
                        .cancel_action("Keep draft")
                        .destructive_action("Delete", move |write| write.update(destroyed, |count| *count += 1))
                })
                .alert(stacked.into(), |alert| {
                    alert.test_id("multiple").cancel_action("Cancel").primary_action("Move", |_| {}).destructive_action("Delete", |_| {})
                })
        })
        .unwrap();
    let window = driver.app().runtime().surface(id).unwrap();
    let cancel = node(window, "confirm-cancel");
    let cancel_rect = rect(window, "confirm-cancel");
    let delete_rect = rect(window, "confirm-destructive");
    assert_eq!(window.tree().focus(), Some(cancel));
    assert!(window.tree().test_ids("confirm-close").is_empty());
    assert_eq!(rect(window, "confirm").w, 320.0);
    assert!((cancel_rect.w - delete_rect.w).abs() <= 1.0, "cancel {cancel_rect:?}, delete {delete_rect:?}");
    assert_eq!(cancel_rect.y, delete_rect.y);

    key(&mut driver, id, Key::Enter);
    let status = driver.app_mut().update_surface(id, |write| (write.get(open), write.get(destroyed))).unwrap();
    assert_eq!(status, (false, 0));

    driver.app_mut().update_surface(id, |write| write.set(stacked, true)).unwrap();
    let window = driver.app().runtime().surface(id).unwrap();
    let cancel = rect(window, "multiple-cancel");
    let primary = rect(window, "multiple-primary");
    let destructive = rect(window, "multiple-destructive");
    assert_eq!((cancel.x, cancel.w), (primary.x, primary.w));
    assert_eq!((primary.x, primary.w), (destructive.x, destructive.w));
    assert!(primary.bottom() <= destructive.y);
    assert!(cancel.bottom() <= primary.y || destructive.bottom() <= cancel.y);
    key(&mut driver, id, Key::Escape);
    assert!(!driver.app_mut().update_surface(id, |write| write.get(stacked)).unwrap());
}

#[test]
fn destructive_only_alert_has_neutral_initial_focus_and_can_override_close_button() {
    let mut driver = HeadlessDriver::default();
    let open = driver.app_mut().build(|build| build.signal(true)).unwrap();
    let id = driver
        .app_mut()
        .open_surface(SurfaceOptions::default(), move |_| {
            hstack().alert(open.into(), |alert| {
                alert
                    .test_id("warning")
                    .show_close_button(true)
                    .destructive_action("Delete", |_| panic!("unfocused destructive action activated"))
            })
        })
        .unwrap();
    let window = driver.app().runtime().surface(id).unwrap();
    assert_eq!(window.tree().focus(), Some(node(window, "warning")));
    let enter = InteractionEvent::Key(KeyEvent::new(Key::Enter, Modifiers::empty()));
    driver.dispatch(id, Input::Interaction(enter)).unwrap();
    assert!(driver.app_mut().update_surface(id, |write| write.get(open)).unwrap());
    assert!(activate(&mut driver, id, "warning-close"));
    assert!(!driver.app_mut().update_surface(id, |write| write.get(open)).unwrap());
}

#[test]
fn dialog_footer_stays_fixed_and_action_handlers_control_dismissal() {
    let mut driver = HeadlessDriver::default();
    let (open, presses) = driver.app_mut().build(|build| (build.signal(true), build.signal(0))).unwrap();
    let viewport = SurfaceViewport::new(Size::new(800.0, 390.0), 2.0);
    let id = driver
        .app_mut()
        .open_surface(SurfaceOptions { viewport, ..Default::default() }, move |_| {
            let mut count = 0;
            vstack().sheet(open.into(), move |sheet| {
                sheet
                    .test_id("editor")
                    .title("Preferences")
                    .cancel_action("Cancel")
                    .primary_action_config(
                        ModalAction::new("Save", move |write| {
                            count += 1;
                            write.set(presses, count);
                        })
                        .test_id("save")
                        .closes_on_tap(false),
                    )
                    .destructive_action_config(ModalAction::new("Reset", |_| panic!("busy action activated")).busy(true))
                    .leading_action("Revert", move |write| write.set(presses, 0))
                    .content(|_| vstack().height(900).shrink(0.0).child("Form"))
                    .footer(|_| text("Settings are shared across devices.").test_id("caption"))
            })
        })
        .unwrap();
    let window = driver.app().runtime().surface(id).unwrap();
    let panel = rect(window, "editor");
    let body = node(window, "editor-body");
    let footer = rect(window, "editor-footer");
    let cancel = rect(window, "editor-cancel");
    let reset = rect(window, "editor-destructive");
    let revert = rect(window, "editor-leading");
    let save = rect(window, "save");
    assert!(window.tree().test_ids("editor-close").is_empty());
    assert!(rect(window, "editor-body").h < 900.0);
    assert!(footer.bottom() <= panel.h);
    assert!(revert.x < cancel.x.min(save.x));
    assert!(if cfg!(windows) { reset.right() <= cancel.x } else { cancel.right() <= save.x });
    driver.app_mut().update_surface(id, |write| write.scroll_to(body, Vec2::new(0.0, 200.0))).unwrap();
    let window = driver.app().runtime().surface(id).unwrap();
    assert_eq!(rect(window, "editor-footer"), footer);

    assert!(!activate(&mut driver, id, "editor-destructive"));
    assert!(activate(&mut driver, id, "save"));
    assert!(activate(&mut driver, id, "save"));
    assert_eq!(driver.app_mut().update_surface(id, |write| (write.get(open), write.get(presses))).unwrap(), (true, 2));
    assert!(activate(&mut driver, id, "editor-leading"));
    assert_eq!(driver.app_mut().update_surface(id, |write| (write.get(open), write.get(presses))).unwrap(), (true, 0));
    assert!(activate(&mut driver, id, "editor-cancel"));
    assert!(!driver.app_mut().update_surface(id, |write| write.get(open)).unwrap());
    driver.app_mut().update_surface(id, |write| write.set(open, true)).unwrap();
    assert!(activate(&mut driver, id, "save"));
    assert_eq!(driver.app_mut().update_surface(id, |write| write.get(presses)).unwrap(), 3);
}

#[test]
fn sheet_actions_follow_size_class_while_body_nodes_stay_mounted() {
    let mut driver = HeadlessDriver::default();
    let (open, saved) = driver.app_mut().build(|build| (build.signal(true), build.signal(false))).unwrap();
    let wide = SurfaceViewport::new(Size::new(900.0, 600.0), 1.0);
    let id = driver
        .app_mut()
        .open_surface(SurfaceOptions { viewport: wide.clone(), ..Default::default() }, move |_| {
            hstack().sheet(open.into(), move |sheet| {
                sheet
                    .test_id("form")
                    .title("New task")
                    .cancel_action("Cancel")
                    .primary_action("Done", move |write| {
                        let was_open = write.get(open);
                        write.set(saved, was_open);
                    })
                    .leading_action("Reset", |_| {})
                    .content(|_| input().test_id("draft"))
            })
        })
        .unwrap();
    let window = driver.app().runtime().surface(id).unwrap();
    let body = node(window, "draft");
    let panel = node(window, "form");
    assert!(window.tree().is_within(node(window, "form-primary"), node(window, "form-footer")));

    let compact = SurfaceViewport { horizontal_size_class: Some(SizeClass::Compact), keyboard_inset: 200.0, ..wide };
    driver.dispatch(id, Input::Host(HostReply::ViewportChanged(compact.clone()))).unwrap();
    let window = driver.app().runtime().surface(id).unwrap();
    assert_eq!((node(window, "form"), node(window, "draft")), (panel, body));
    let visual = window.tree().visual(panel);
    assert_eq!(visual.material, Some(Material::Elevated));
    assert!(visual.radius[0] > 0.0 && visual.radius[1] > 0.0);
    assert_eq!(&visual.radius[2..], &[0.0, 0.0]);
    let header = node(window, "form-handle");
    assert!(window.tree().is_within(node(window, "form-primary"), header));
    assert!(window.tree().is_within(node(window, "form-cancel"), header));
    assert!(window.tree().is_within(node(window, "form-leading"), node(window, "form-footer")));
    let title = rect(window, "form-title");
    let in_header = |id| {
        let mut child = node(window, id);
        while let Some(parent) = window.tree().physical_parent(child) {
            let row = window.tree().physical_parent(parent);
            if row == Some(header) {
                return window.geometry(child).unwrap().rect;
            }
            child = parent;
        }
        panic!("expected a header slot for {id}");
    };
    assert!(in_header("form-cancel").right() <= title.x);
    assert!(title.right() <= in_header("form-primary").x);
    let title_row = window.tree().physical_parent(node(window, "form-title")).unwrap();
    let row_x = window.geometry(title_row).unwrap().rect.x;
    let form_width = rect(window, "form").w;
    assert!((row_x + title.x + title.w / 2.0 - form_width / 2.0).abs() <= 1.0, "row offset {row_x}, title {title:?}");
    assert_eq!(rect(window, "form").bottom(), compact.unobscured_size().height);
    assert!(activate(&mut driver, id, "form-primary"));
    assert_eq!(driver.app_mut().update_surface(id, |write| (write.get(open), write.get(saved))).unwrap(), (false, true));
}

#[test]
fn overlay_attachment_uses_the_receiver_and_fits_inside_its_fold_segment() {
    let mut driver = HeadlessDriver::default();
    let (open, drawer) = driver.app_mut().build(|build| (build.signal(false), build.signal(false))).unwrap();
    let viewport = SurfaceViewport {
        fold: Some(DisplayFold {
            bounds: Rect::new(250.0, 0.0, 20.0, 400.0),
            orientation: Orientation::Vertical,
            state: FoldState::HalfOpened,
            margins: Default::default(),
        }),
        ..SurfaceViewport::new(Size::new(520.0, 400.0), 1.0)
    };
    let id = driver
        .app_mut()
        .open_surface(SurfaceOptions { viewport: viewport.clone(), ..Default::default() }, move |_| {
            vstack().fill().align(Align::End).distribute(Distribute::End).child(
                button("Options")
                    .test_id("options")
                    .build()
                    .popover(open.into(), |popover| {
                        popover.popup(PopupOptions::default().width(400)).content(|_| vstack().height(550).child("Popup"))
                    })
                    .edge_sheet(drawer.into(), SheetEdge::Trailing, |sheet| sheet.title("Inspector").extent(160.0)),
            )
        })
        .unwrap();
    assert!(activate(&mut driver, id, "options"));
    let window = driver.app().runtime().surface(id).unwrap();
    let popup = node(window, "popover-popover");
    let trigger = node(window, "options");
    assert_eq!(window.tree().overlay(popup).unwrap().mount.unwrap().owner, trigger);
    let panel = rect(window, "popover-popover");
    let safe = viewport.overlay_bounds_for(Some(point(500.0, 360.0)));
    assert!(panel.x >= safe.x && panel.right() <= safe.right(), "{panel:?}");
    assert!(panel.y >= safe.y && panel.bottom() < rect(window, "options").y, "{panel:?}");
    key(&mut driver, id, Key::Escape);
    driver.app_mut().update_surface(id, |write| write.set(drawer, true)).unwrap();
    let window = driver.app().runtime().surface(id).unwrap();
    assert_eq!(rect(window, "sheet").w, 160.0);
    assert!(activate(&mut driver, id, "sheet-close"));
    assert!(!driver.app_mut().update_surface(id, |write| write.get(drawer)).unwrap());
}

#[test]
fn matched_popover_width_tracks_receiver_growth_in_the_original_stack() {
    let mut driver = HeadlessDriver::default();
    let viewport = SurfaceViewport::new(Size::new(640.0, 420.0), 1.0);
    let id = driver
        .app_mut()
        .open_surface(SurfaceOptions { viewport: viewport.clone(), ..Default::default() }, move |build| {
            let open = build.signal(true);
            hstack().fill_width().child(hstack().width(200).shrink(0.0)).child(
                button("Options")
                    .test_id("flex-trigger")
                    .grow(1.0)
                    .build()
                    .popover(open.into(), |popover| popover.match_trigger_width(true).content(|_| "Options")),
            )
        })
        .unwrap();
    let assert_width = |driver: &HeadlessDriver, width| {
        let window = driver.app().runtime().surface(id).unwrap();
        let trigger = node(window, "flex-trigger");
        let panel = node(window, "popover-popover");
        assert_eq!(window.tree().overlay(panel).unwrap().mount.unwrap().owner, trigger);
        assert_eq!(rect(window, "flex-trigger").w, width);
        assert_eq!(rect(window, "popover-popover").w, width);
    };
    assert_width(&driver, 440.0);
    let wider = SurfaceViewport { size: Size::new(760.0, 420.0), ..viewport };
    driver.dispatch(id, Input::Host(HostReply::ViewportChanged(wider))).unwrap();
    assert_width(&driver, 560.0);
}

fn node(window: &SurfaceRuntime, name: &str) -> NodeId {
    let [node] = window.tree().test_ids(name) else { panic!("expected one node named {name}") };
    *node
}

fn rect(window: &SurfaceRuntime, name: &str) -> Rect {
    window.geometry(node(window, name)).unwrap().rect
}

fn activate(driver: &mut HeadlessDriver, id: SurfaceId, name: &str) -> bool {
    let window = driver.app().runtime().surface(id).unwrap();
    let target = window.tree().guard(node(window, name));
    driver.dispatch(id, Input::Host(HostReply::SemanticAction { target, action: SemanticAction::Activate })).unwrap().handled
}

fn key(driver: &mut HeadlessDriver, id: SurfaceId, key: Key) {
    assert!(driver.dispatch(id, Input::Interaction(InteractionEvent::Key(KeyEvent::new(key, Modifiers::empty())))).unwrap().handled);
}
