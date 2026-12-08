#![cfg(all(feature = "native", not(target_arch = "wasm32")))]

use octara::prelude::*;
use octara_inspect::{AgentCommand, AgentRequest, HeadlessDriver};

fn window_options() -> SurfaceOptions {
    SurfaceOptions { viewport: SurfaceViewport { size: Size::new(24.0, 16.0), scale: 1.0, ..Default::default() }, ..Default::default() }
}

#[cfg(not(feature = "software"))]
#[test]
fn default_headless_reports_software_capture_unavailable() {
    let mut driver = HeadlessDriver::default();
    let window = driver.app_mut().open_surface(window_options(), |_| hstack().width(8).height(8)).unwrap();
    let receipt = driver.execute(AgentRequest::new(Some(window), AgentCommand::CaptureSoftware { settle_ms: 0 }));
    assert!(!receipt.ok);
    assert_eq!(receipt.code.as_deref(), Some("CAPTURE_UNAVAILABLE"));
    assert!(receipt.software_capture.is_none());
}

#[cfg(feature = "software")]
#[test]
fn software_capture_has_explicit_complete_and_partial_outcomes() {
    use octara_core::model::{inspect::capture::CaptureSource, scene::backdrop::BackdropFilter};
    use octara_inspect::{AgentReceipt, conformance::verify_receipt, protocol::SoftwareCaptureOutcome};
    use std::time::Duration;

    let mut driver = HeadlessDriver::default();
    let ordinary = driver.app_mut().open_surface(window_options(), |_| hstack().width(10).height(8).background(rgb(0xff0000))).unwrap();
    let partial = driver
        .app_mut()
        .open_surface(window_options(), |_| {
            vstack()
                .child(hstack().width(10).height(8).background(rgb(0xff0000)))
                .child(hstack().width(10).height(6).backdrop_filter(BackdropFilter::new(2.0)))
        })
        .unwrap();
    let mut capture = |window, settle_ms| {
        let request = AgentRequest::new(Some(window), AgentCommand::CaptureSoftware { settle_ms });
        let bytes = driver.exchange(&serde_json::to_vec(&request).unwrap());
        let reply: AgentReceipt = serde_json::from_slice(&bytes).unwrap();
        verify_receipt(&request, &reply).unwrap();
        assert!(reply.capture.is_none());
        reply.software_capture.expect("a scoped software capture")
    };

    let first = capture(ordinary, 0);
    assert_eq!(first, capture(ordinary, 0));
    let SoftwareCaptureOutcome::Complete { picture } = first.outcome else { panic!("an ordinary quad should be complete") };
    assert_eq!(picture.pixel(2, 2), Some([255, 0, 0, 255]));

    let partial = capture(partial, 8);
    assert_eq!(partial.sample.sampled_at, Duration::from_millis(8));
    let SoftwareCaptureOutcome::Partial { picture, unsupported } = partial.outcome else {
        panic!("a backdrop must be reported as partial")
    };
    assert_eq!(unsupported, ["backdrop_blur"]);
    assert_eq!(picture.pixel(2, 2), Some([255, 0, 0, 255]));

    let painted = driver.execute(AgentRequest::new(Some(ordinary), AgentCommand::Capture { source: CaptureSource::Painted, settle_ms: 0 }));
    assert_eq!(painted.code.as_deref(), Some("CAPTURE_UNAVAILABLE"));
    assert!(painted.capture.is_none());
}

#[test]
fn missing_symbol_diagnostic_identifies_the_node_once_and_respects_explicit_fallback() {
    let mut driver = HeadlessDriver::default();
    let active = driver.app_mut().build(|build| build.signal(false)).unwrap();
    let window = driver
        .app_mut()
        .open_surface(window_options(), move |_| {
            let vector = VectorIcon::path(Path::rect(Rect::new(0.0, 0.0, 24.0, 24.0)));
            hstack().child((
                icon(SymbolIcon::new().apple("missing-for-test").into())
                    .test_id("missing-symbol")
                    .size(8.0)
                    .style_with(move |read, style| style.opacity(if read.get(active) { 0.5 } else { 1.0 })),
                icon(SymbolIcon::new().apple("missing-for-test").fallback(vector).into()).test_id("vector-fallback").size(8.0),
            ))
        })
        .unwrap();
    let runtime = driver.app_mut().runtime_mut();
    let diagnostics = runtime.take_diagnostics();
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(diagnostics[0].code.id, "MISSING_PLATFORM_SYMBOL");
    assert!(diagnostics[0].message.contains("Headless"));
    assert!(diagnostics[0].message.contains("missing-symbol"));
    assert!(diagnostics[0].location.is_some());
    assert!(runtime.surface(window).is_some());

    driver.app_mut().update(|write| write.set(active, true)).unwrap();
    assert!(driver.app_mut().runtime_mut().take_diagnostics().is_empty());
}

#[cfg(feature = "software")]
#[test]
fn software_leaves_missing_symbol_blank_and_draws_only_explicit_vector_fallback() {
    use octara_inspect::protocol::SoftwareCaptureOutcome;

    let mut driver = HeadlessDriver::default();
    let window = driver
        .app_mut()
        .open_surface(window_options(), |_| {
            let fallback = VectorIcon::path(Path::rect(Rect::new(0.0, 0.0, 24.0, 24.0)));
            hstack().size(fraction(1.0)).background(Color::WHITE).child((
                icon(SymbolIcon::new().apple("missing-for-test").into()).size(8.0).foreground(rgb(0xff0000)),
                icon(SymbolIcon::new().apple("missing-for-test").fallback(fallback).into()).size(8.0).foreground(rgb(0xff0000)),
            ))
        })
        .unwrap();
    let receipt = driver.execute(AgentRequest::new(Some(window), AgentCommand::CaptureSoftware { settle_ms: 0 }));
    let Some(SoftwareCaptureOutcome::Complete { picture }) = receipt.software_capture.map(|capture| capture.outcome) else {
        panic!("expected complete symbol capture");
    };
    assert_eq!(picture.pixel(4, 4), Some([255, 255, 255, 255]));
    assert_eq!(picture.pixel(12, 4), Some([255, 0, 0, 255]));
}
