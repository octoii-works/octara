#![cfg(not(target_arch = "wasm32"))]

use std::{any::Any, cell::RefCell, rc::Rc};

use octara::{
    HostReply, Input,
    model::surface::host::capabilities::{HostControlMetrics, HostSurfaceKind},
    module::{
        CallTicket, HostSurface, ModuleCallCx, ModuleDispatcher, ModuleError, ModuleId, ModuleInstallCx, NativeId, NativePlacement,
        NativeViewEmitter, OctaraModule,
    },
    prelude::*,
};
use octara_inspect::{AgentCommand, AgentRequest, HeadlessDriver, protocol::SoftwareCaptureOutcome};
use octara_native::switch;

use octara::module::{NativeControlCommon, NativeModifier, PropsDiff, TypedNativeView};
use octara::native_controls::{NativeControlEvent, SwitchProps};

const KIND: &str = "octara.native.switch";

#[derive(Default)]
struct MockSwitch {
    emitter: Option<NativeViewEmitter>,
    props: Option<(SwitchProps, bool)>,
    size: Option<Size>,
}

struct Factory(Rc<RefCell<MockSwitch>>);

impl OctaraModule for Factory {
    fn id(&self) -> ModuleId {
        ModuleId("mock-native-switch")
    }

    fn install(&mut self, cx: &mut ModuleInstallCx<'_>) -> Result<(), ModuleError> {
        let state = self.0.clone();
        cx.native_views().register_with::<Mounted>(move |context, _, _, _| {
            assert_eq!(context.slot, NativeSlot::Overlay);
            state.borrow_mut().emitter = Some(context.emitter);
            Ok(Mounted(state.clone()))
        })
    }

    fn call(&mut self, _: CallTicket, _: Box<dyn Any>, _: &mut ModuleCallCx<'_>) {
        unreachable!("switch events use the mounted provider")
    }
}

struct Mounted(Rc<RefCell<MockSwitch>>);

impl TypedNativeView for Mounted {
    const KIND: &'static str = KIND;
    type Props = SwitchProps;
    type Command = ();

    fn create(
        _: HostSurface<'_>,
        _: NativeId,
        _: NativeSlot,
        _: &Self::Props,
        _: &NativeControlCommon,
        _: &[NativeModifier],
        _: NativeViewEmitter,
    ) -> Result<Self, ModuleError> {
        Err(ModuleError::Unavailable)
    }

    fn update(&mut self, diff: PropsDiff<'_, Self::Props>, common: &NativeControlCommon, _: &[NativeModifier]) {
        self.0.borrow_mut().props = Some((diff.new().clone(), !common.disabled));
    }

    fn place(&mut self, placement: &NativePlacement) {
        self.0.borrow_mut().size = Some(Size::new(placement.rect.w, placement.rect.h));
    }

    fn call(&mut self, _: CallTicket, _: (), _: ModuleDispatcher) {
        unreachable!("switch state uses props");
    }

    fn measure(&mut self, _: SurfaceViewport) -> Option<Size> {
        // The layout uses the advertised metrics even if a provider reports a different intrinsic size.
        Some(Size::new(200.0, 100.0))
    }
}

fn capabilities(surface: HostSurfaceKind) -> HostCapabilities {
    HostCapabilities { registered_views: [KIND.into()].into(), ..HostCapabilities::for_surface(surface) }
}

fn metrics(width: f32, height: f32) -> HostControlMetrics {
    HostControlMetrics { switch: Size::new(width, height), ..Default::default() }
}

fn snapshot(driver: &HeadlessDriver, window: SurfaceId) -> (&octara::Tree, octara::NodeId) {
    let tree = driver.app().runtime().surface(window).unwrap().tree();
    (tree, tree.test_ids("switch")[0])
}

fn activate(driver: &mut HeadlessDriver, window: SurfaceId) -> bool {
    let (tree, node) = snapshot(driver, window);
    let target = tree.guard(node);
    driver.dispatch(window, Input::Host(HostReply::SemanticAction { target, action: SemanticAction::Activate })).unwrap().handled
}

fn settle(driver: &mut HeadlessDriver) {
    driver.app_mut().update(|_| ()).unwrap();
    driver.sync_native_views().unwrap();
}

#[test]
fn overlay_uses_host_metrics_and_rejects_duplicate_disabled_and_retired_events() {
    let mut driver = HeadlessDriver::default();
    driver.app_mut().runtime_mut().set_host_capabilities(capabilities(HostSurfaceKind::MacOs), metrics(43.0, 27.0)).unwrap();
    let mock = Rc::new(RefCell::new(MockSwitch::default()));
    let (value, disabled, notifications) =
        driver.app_mut().build(|build| (build.signal(false), build.signal(false), build.signal(0))).unwrap();
    let windows = driver
        .launch(AppDefinition::new().with_module(Factory(mock.clone())).surface(SurfaceDefinition::new(
            SurfaceOptions::default(),
            move |_| {
                switch(value)
                    .label("Enable sound")
                    .disabled(disabled)
                    .test_id("switch")
                    .on_toggle(move |write| write.update(notifications, |count| *count += 1))
            },
        )))
        .unwrap();
    let window = windows[0];
    let (tree, owner) = snapshot(&driver, window);
    let native = tree.native_nodes().next().expect("one projected switch");
    assert_eq!(tree.native(native).unwrap().kind, KIND);
    assert_eq!(mock.borrow().size, Some(Size::new(43.0, 27.0)));
    assert_eq!(mock.borrow().props, Some((SwitchProps { checked: false }, true)));
    let semantics = tree.semantics(owner).unwrap();
    assert_eq!(semantics.label.as_deref(), Some("Enable sound"));
    assert_eq!(semantics.checked, Some(Checked::Unchecked));

    let emitter = mock.borrow().emitter.clone().expect("mounted switch");
    let emit = |name, value| emitter.emit(name, NativeControlEvent::Switch(value), None).unwrap();
    emit("native-control", true);
    emit("native-control", true);
    emit("wrong-event", false);
    settle(&mut driver);
    assert_eq!(driver.app_mut().update(|write| (write.get(value), write.get(notifications))).unwrap(), (true, 1));
    assert_eq!(mock.borrow().props, Some((SwitchProps { checked: true }, true)));

    driver.app_mut().update(|write| write.set(disabled, true)).unwrap();
    driver.sync_native_views().unwrap();
    assert!(!snapshot(&driver, window).0.is_interactive(owner));
    assert!(!activate(&mut driver, window));
    assert_eq!(mock.borrow().props, Some((SwitchProps { checked: true }, false)));
    emit("native-control", false);
    settle(&mut driver);
    assert_eq!(driver.app_mut().update(|write| (write.get(value), write.get(notifications))).unwrap(), (true, 1));

    driver.app_mut().update(|write| write.set(disabled, false)).unwrap();
    driver.app_mut().runtime_mut().set_host_capabilities(capabilities(HostSurfaceKind::MacOs), metrics(47.0, 29.0)).unwrap();
    driver.sync_native_views().unwrap();
    assert_eq!(snapshot(&driver, window).0.native_nodes().next(), Some(native));
    assert_eq!(mock.borrow().size, Some(Size::new(47.0, 29.0)));

    driver.app_mut().runtime_mut().set_host_capabilities(HostCapabilities::default(), HostControlMetrics::default()).unwrap();
    driver.sync_native_views().unwrap();
    assert_eq!(snapshot(&driver, window).1, owner);
    assert_eq!(snapshot(&driver, window).0.native_nodes().count(), 0);
    let _ = emitter.emit("native-control", NativeControlEvent::Switch(false), None);
    settle(&mut driver);
    assert_eq!(driver.app_mut().update(|write| (write.get(value), write.get(notifications))).unwrap(), (true, 1));
    assert!(activate(&mut driver, window));
    assert_eq!(driver.app_mut().update(|write| (write.get(value), write.get(notifications))).unwrap(), (false, 2));

    driver.app_mut().runtime_mut().set_host_capabilities(capabilities(HostSurfaceKind::MacOs), metrics(43.0, 27.0)).unwrap();
    settle(&mut driver);
    let (tree, same_owner) = snapshot(&driver, window);
    assert_eq!(same_owner, owner);
    assert_ne!(tree.native_nodes().next().unwrap(), native);
    let _ = emitter.emit("native-control", NativeControlEvent::Switch(true), None);
    settle(&mut driver);
    assert_eq!(driver.app_mut().update(|write| (write.get(value), write.get(notifications))).unwrap(), (false, 2));
}

#[test]
fn unsupported_hosts_use_the_platform_look_and_invalid_native_sizes_fall_back() {
    for (caps, advertised, expected_width) in [
        (HostCapabilities::default(), HostControlMetrics::default(), 36.0),
        (capabilities(HostSurfaceKind::Headless), metrics(43.0, 27.0), 36.0),
        (HostCapabilities::for_surface(HostSurfaceKind::Windows), HostControlMetrics::default(), 40.0),
        (HostCapabilities::for_surface(HostSurfaceKind::Android), HostControlMetrics::default(), 52.0),
        (capabilities(HostSurfaceKind::MacOs), metrics(f32::NAN, 20.0), 32.0),
    ] {
        let mut driver = HeadlessDriver::default();
        driver.app_mut().runtime_mut().set_host_capabilities(caps, advertised).unwrap();
        let window = driver
            .app_mut()
            .open_surface(SurfaceOptions::default(), |build| {
                let value = build.signal(false);
                switch(value).test_id("switch").build(build)
            })
            .unwrap();
        let (tree, owner) = snapshot(&driver, window);
        assert_eq!(tree.native_nodes().count(), 0);
        let [track] = tree.children(owner) else { panic!("one painted track") };
        assert_eq!(tree.node_bounds(*track).unwrap().w, expected_width);
        assert!(activate(&mut driver, window));
        assert_eq!(snapshot(&driver, window).0.semantics(owner).unwrap().checked, Some(Checked::Checked));
    }
}

#[test]
fn software_capture_renders_a_complete_and_repeatable_switch() {
    let mut driver = HeadlessDriver::default();
    let options = SurfaceOptions { viewport: SurfaceViewport { size: Size::new(80.0, 48.0), ..Default::default() }, ..Default::default() };
    let window = driver
        .app_mut()
        .open_surface(options, |build| {
            let value = build.signal(false);
            hstack().padding(6.0).child(switch(value).label("Notifications").test_id("switch"))
        })
        .unwrap();
    let capture = |driver: &mut HeadlessDriver| {
        let receipt = driver.execute(AgentRequest::new(Some(window), AgentCommand::CaptureSoftware { settle_ms: 0 }));
        let outcome = receipt.software_capture.expect("software capture supported").outcome;
        let SoftwareCaptureOutcome::Complete { picture } = outcome else { panic!("switch capture must be complete") };
        picture
    };
    let off = capture(&mut driver);
    assert_eq!(off, capture(&mut driver));
    assert!(activate(&mut driver, window));
    assert_ne!(off, capture(&mut driver));
    assert_eq!(snapshot(&driver, window).0.native_nodes().count(), 0);
}
