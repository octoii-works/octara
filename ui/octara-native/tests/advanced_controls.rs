#![cfg(not(target_arch = "wasm32"))]

use octara::prelude::*;
use octara_inspect::{AgentCommand, AgentRequest, HeadlessDriver, protocol::SoftwareCaptureOutcome};
use octara_native::{
    CalendarDay, CalendarSelectionMode, calendar_view, control_group, gauge, picker_view, tab_accessory, text_area, titlebar_accessory,
    tooltip,
};

#[test]
fn advanced_controls_paint_repeatable_software_frames() {
    let mut driver = HeadlessDriver::default();
    let selection = driver.app_mut().build(|build| build.signal(None::<usize>)).unwrap();
    let start = CalendarDay::new(2026, 12, 1).unwrap();
    let end = start.with_day(3).unwrap();
    let options =
        SurfaceOptions { viewport: SurfaceViewport { size: Size::new(640.0, 820.0), ..Default::default() }, ..Default::default() };
    let surface = driver
        .app_mut()
        .open_surface(options, move |build| {
            let days = build.signal(vec![start, end]);
            let note = build.signal("First line\nSecond line".to_owned());
            let choices = ["First", "Second"];
            vstack()
                .align(Align::Start)
                .spacing(6.0)
                .child(control_group(selection, choices))
                .child(gauge(45.0).range(0.0, 100.0))
                .child(picker_view(selection, choices))
                .child(calendar_view(start, days).selection_mode(CalendarSelectionMode::Range))
                .child(text_area(note).accessory(true))
                .child(tooltip("Status explanation").trigger(hstack().child(text("Status"))))
                .child(tab_accessory("Now playing").on_action(|_| {}))
                .child(titlebar_accessory("Titlebar status"))
        })
        .unwrap();

    let tree = driver.app().runtime().surface(surface).unwrap().tree();
    assert_eq!(tree.native_nodes().count(), 0);
    let capture = |driver: &mut HeadlessDriver| {
        let result = driver.execute(AgentRequest::new(Some(surface), AgentCommand::CaptureSoftware { settle_ms: 0 }));
        let SoftwareCaptureOutcome::Complete { picture } = result.software_capture.unwrap().outcome else {
            panic!("advanced controls should paint a complete software frame");
        };
        picture
    };
    let initial = capture(&mut driver);
    assert_eq!(initial, capture(&mut driver));
    driver.app_mut().update(|write| write.set(selection, Some(1))).unwrap();
    assert_ne!(initial, capture(&mut driver));
}
