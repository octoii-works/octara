use super::{Module, Records, apply_focus, native_kinds, settle};
use octara::model::surface::host::capabilities::HostSurfaceKind;
use octara::native_controls::{ControlProps, NativeControlEvent, NativeTextAreaSpec};
use octara::prelude::*;
use octara_inspect::HeadlessDriver;

#[test]
fn android_text_areas_lend_the_system_editor_to_one_focused_owner() {
    let mut driver = HeadlessDriver::default();
    driver
        .app_mut()
        .runtime_mut()
        .set_host_capabilities(HostCapabilities::for_surface(HostSurfaceKind::Android), Default::default())
        .unwrap();
    let records = Records::default();
    let (first, second, submitted) =
        driver.app_mut().build(|b| (b.signal(String::new()), b.signal(String::new()), b.signal(false))).unwrap();
    let window = driver
        .launch(AppDefinition::new().with_module(Module(records.clone())).surface(SurfaceDefinition::new(
            SurfaceOptions::default(),
            move |_| {
                vstack()
                    .child(
                        octara_native::text_area(first)
                            .test_id("first")
                            .label("First")
                            .accessory(true)
                            .on_submit(move |w| w.set(submitted, true)),
                    )
                    .child(octara_native::text_area(second).test_id("second").label("Second"))
            },
        )))
        .unwrap()[0];
    let kind = NativeTextAreaSpec::KIND;
    assert!(native_kinds(&driver, window).is_empty());

    apply_focus(&mut driver, window, "first");
    assert_eq!(native_kinds(&driver, window), [kind]);
    let emitter = {
        let records = records.borrow();
        let spec = records[kind].props.downcast_ref::<NativeTextAreaSpec>().unwrap();
        assert!(spec.accessory && spec.focused);
        assert_eq!(spec.label.as_deref(), Some("First"));
        records[kind].emitter.clone()
    };
    emitter.emit("native-control", NativeControlEvent::TextChanged("one\ntwo".into()), None).unwrap();
    emitter.emit("native-control", NativeControlEvent::Submit, None).unwrap();
    settle(&mut driver);
    assert_eq!(driver.app_mut().update(|w| (w.get(first), w.get(submitted))).unwrap(), ("one\ntwo".into(), true));

    apply_focus(&mut driver, window, "second");
    assert_eq!(native_kinds(&driver, window), [kind]);
    let records = records.borrow();
    let spec = records[kind].props.downcast_ref::<NativeTextAreaSpec>().unwrap();
    assert!(!spec.accessory);
    assert_eq!(spec.label.as_deref(), Some("Second"));
}
