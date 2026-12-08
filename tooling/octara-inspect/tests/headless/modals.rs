use super::*;
use octara::module::{HostEffect, HostOperation};
use std::{cell::Cell, rc::Rc};

#[test]
fn a_modal_validates_results_and_then_rejects_results_after_dismissal() {
    let mut driver = driver();
    let selection = Rc::new(Cell::new(None));
    let pending = Rc::new(Cell::new(None));
    let report = selection.clone();
    let active = pending.clone();
    let window = driver
        .app_mut()
        .open_surface(options(), move |_| {
            let current = active.clone();
            let start = hstack().width(100).height(40).test_id("pick").child(text("Pick date")).on_tap(move |write| {
                let report = report.clone();
                let spec = DatePickerSpec { value: 60, minimum: Some(0), maximum: Some(120), mode: DatePickerMode::DateAndTime };
                current.set(write.pick_date(spec, Point::new(20.0, 40.0), move |_, value| report.set(value)));
            });
            let stop = hstack().width(100).height(40).test_id("dismiss").child(text("Dismiss date picker")).on_tap(move |write| {
                if let Some(id) = active.take() {
                    write.dismiss_modal(id);
                }
            });
            vstack().child((start, stop))
        })
        .unwrap();

    let tap = |driver: &mut HeadlessDriver, name, y| {
        let target = target(driver, window, name);
        let receipt = run(
            driver,
            window,
            AgentCommand::Act { target, action: AgentAction::Tap { pos: Point::new(20.0, y), modifiers: Modifiers::default() } },
        );
        assert!(receipt.ok, "{receipt:?}");
    };
    tap(&mut driver, "pick", 20.0);
    let first = pending.get().expect("modal id at request time");
    assert!(driver.take_host_effects().into_iter().any(|command| {
        matches!(command, HostEffect::Invoke { anchor, ticket, operation: HostOperation::Modal(ModalRequest::DatePicker { .. }) } if anchor.surface == window && ticket == first)
    }));
    let reply = |driver: &mut HeadlessDriver, id, value| {
        driver.complete_host_effect(window, id, ModalResult::DatePicker(Some(value))).unwrap();
    };
    reply(&mut driver, first, 121);
    assert_eq!(selection.get(), None);
    tap(&mut driver, "dismiss", 60.0);
    assert!(
        driver
            .take_host_effects()
            .into_iter()
            .any(|command| { matches!(command, HostEffect::Cancel { anchor, ticket } if anchor.surface == window && ticket == first) })
    );
    reply(&mut driver, first, 30);
    assert_eq!(selection.get(), None);

    tap(&mut driver, "pick", 20.0);
    let second = pending.get().expect("new modal id");
    assert_ne!(first, second);
    reply(&mut driver, second, 90);
    assert_eq!(selection.get(), Some(90));
    reply(&mut driver, second, 100);
    assert_eq!(selection.get(), Some(90));
}

#[test]
fn action_sheet_carries_its_surface_anchor_and_resolves_by_ticket() {
    use octara::module::{HostEffect, HostOperation, SurfaceAnchor};
    let mut driver = driver();
    let window = driver.app_mut().open_surface(options(), |_| hstack()).unwrap();
    let anchor = Rect::new(10.0, 20.0, 30.0, 40.0);
    let result = Rc::new(Cell::new(None));
    let observed = result.clone();
    let presentation = AlertPresentation::ActionSheet { anchor };
    let ticket = driver
        .app_mut()
        .update_surface(window, move |write| {
            write
                .present_modal(
                    ModalRequest::Alert {
                        presentation,
                        level: AlertLevel::Info,
                        message: "Choose an action".into(),
                        detail: None,
                        buttons: vec![AlertButton::new("Apply")],
                    },
                    move |_, response| {
                        if let ModalResult::Alert(selected) = response {
                            observed.set(selected);
                        }
                    },
                )
                .unwrap()
        })
        .unwrap();

    assert!(matches!(driver.take_host_effects().as_slice(), [
        HostEffect::Invoke { anchor: SurfaceAnchor { surface, rect: Some(rect) }, ticket: id, operation: HostOperation::Modal(ModalRequest::Alert { presentation: offered, .. }) }
    ] if *surface == window && *rect == anchor && *id == ticket && *offered == presentation));
    assert!(driver.complete_host_effect(window, ticket, ModalResult::Alert(Some(0))).unwrap().handled);
    assert_eq!(result.get(), Some(0));
}
