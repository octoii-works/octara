use super::*;
use octara::module::{HostEffect, HostOperation, PlatformService};
use octara_core::model::surface::print::{PrintDocument, PrintOutcome};
use std::sync::{Arc, Mutex};

#[test]
fn mock_print_delivers_the_typed_outcome_to_the_requesting_window() {
    let result = Arc::new(Mutex::new(None));
    let reported = result.clone();
    let mut driver = driver();
    let window = driver
        .app_mut()
        .open_surface(options(), move |_| {
            let reported = reported.clone();
            hstack().width(100).height(40).test_id("print").child(text("Print")).on_tap(move |w| {
                let reported = reported.clone();
                w.print(PrintDocument::new("Report", "Private document"), move |_, outcome| {
                    *reported.lock().unwrap() = Some(outcome);
                });
            })
        })
        .unwrap();
    let button = target(&driver, window, "print");
    let receipt = run(
        &mut driver,
        window,
        AgentCommand::Act { target: button, action: AgentAction::Tap { pos: Point::new(20.0, 20.0), modifiers: Default::default() } },
    );
    assert!(receipt.ok, "{receipt:?}");
    let (id, document) =
        driver
            .take_host_effects()
            .into_iter()
            .find_map(|command| match command {
                HostEffect::Invoke {
                    anchor, ticket: id, operation: HostOperation::Service(PlatformService::Print { document }), ..
                } if anchor.surface == window => Some((id, document)),
                _ => None,
            })
            .expect("submitted print job");
    assert_eq!(document, PrintDocument::new("Report", "Private document"));
    assert!(!format!("{document:?}").contains("Private document"));
    assert_eq!(*result.lock().unwrap(), None);
    driver.complete_print(window, id, Ok(PrintOutcome::Submitted)).unwrap();
    assert_eq!(*result.lock().unwrap(), Some(Ok(PrintOutcome::Submitted)));
}

#[test]
fn clipboard_calls_share_stub_resolution_and_redacted_module_observation() {
    use octara::model::surface::clipboard::{ClipboardItem, ClipboardKinds};
    use octara::module::{HostOutcome, ModuleObservationKind, ReadClipboard};

    let mut driver = driver();
    let window = driver.app_mut().open_surface(options(), |_| hstack()).unwrap();
    let observations = Arc::new(Mutex::new(Vec::new()));
    let observe = observations.clone();
    driver.app_mut().runtime_mut().set_module_observer(Some(Box::new(move |event| observe.lock().unwrap().push(event))));
    driver.app_mut().runtime_mut().stub_module_call(|call: ReadClipboard| {
        assert_eq!(call.accept, ClipboardKinds::TEXT);
        Ok(HostOutcome::Clipboard(vec![ClipboardItem::Text("private clipboard content".into())]))
    });
    let result = Arc::new(Mutex::new(None));
    let received = result.clone();
    driver
        .app_mut()
        .update_surface(window, move |cx| {
            cx.read_clipboard(ClipboardKinds::TEXT, move |_, outcome| {
                *received.lock().unwrap() = outcome.clipboard_text().map(str::to_owned);
            });
        })
        .unwrap();
    assert!(driver.take_host_effects().is_empty());
    assert_eq!(result.lock().unwrap().as_deref(), Some("private clipboard content"));
    let events = observations.lock().unwrap();
    let [call, reply] = events.as_slice() else { panic!("expected one call and reply: {events:?}") };
    assert_eq!(call.module, "octara.clipboard");
    assert_eq!(call.kind, ModuleObservationKind::Call);
    assert_eq!(reply.kind, ModuleObservationKind::Reply);
    assert_eq!(call.ticket, reply.ticket);
    assert_eq!(call.payload, reply.payload);
    assert_eq!(reply.payload.as_ref().and_then(serde_json::Value::as_str), Some(octara_core::model::inspect::privacy::REDACTION_MARKER));
}
