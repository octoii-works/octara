use super::*;
use octara::module::{
    CallTicket, HostSurface, HostSurfaceKind, ModuleDispatcher, ModuleError, NativeControlCommon, NativeId, NativeModifier,
    NativeMountContext, NativePlacement, NativeProps, NativeViewEmitter, NativeViewMounts, PropsDiff, TypedNativeView,
};
use octara_core::model::surface::native::NativeChange;
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex},
};

#[derive(Clone, PartialEq, NativeProps)]
struct Props {
    value: u32,
}

#[derive(Default)]
struct ViewState {
    emitter: Option<NativeViewEmitter>,
    created: usize,
    initial_values: Vec<u32>,
}

struct View(Rc<RefCell<ViewState>>);

impl TypedNativeView for View {
    const KIND: &'static str = "test.overlay.recycle";
    type Props = Props;
    type Command = ();

    fn create(
        _: HostSurface<'_>,
        _: NativeId,
        _: NativeSlot,
        _: &Props,
        _: &NativeControlCommon,
        _: &[NativeModifier],
        _: NativeViewEmitter,
    ) -> Result<Self, ModuleError> {
        unreachable!("the fixture is registered with its stateful constructor")
    }

    fn update(&mut self, diff: PropsDiff<'_, Props>, _: &NativeControlCommon, _: &[NativeModifier]) {
        assert!(diff.is_initial());
        assert!(diff.changed(Props::VALUE));
        self.0.borrow_mut().initial_values.push(diff.new().value);
    }

    fn place(&mut self, _: &NativePlacement) {}

    fn call(&mut self, _: CallTicket, _: (), _: ModuleDispatcher) {}

    fn prepare_for_reuse(&mut self) -> bool {
        true
    }

    fn reuse(
        &mut self,
        context: NativeMountContext<'_>,
        _: &Props,
        _: &NativeControlCommon,
        _: &[NativeModifier],
    ) -> Result<bool, ModuleError> {
        self.0.borrow_mut().emitter = Some(context.emitter);
        Ok(true)
    }
}

#[test]
fn a_reused_native_node_discards_queued_events_from_the_retired_incarnation() {
    let mut driver = driver();
    let state = Rc::new(RefCell::new(ViewState::default()));
    let results = Arc::new(Mutex::new(Vec::new()));
    let observed = results.clone();
    let runtime = driver.app_mut().runtime_mut();
    let constructor_state = state.clone();
    runtime
        .native_views_mut()
        .register_with::<View>(move |context, _, _, _| {
            let mut shared = constructor_state.borrow_mut();
            shared.created += 1;
            shared.emitter = Some(context.emitter);
            Ok(View(constructor_state.clone()))
        })
        .unwrap();
    let window = driver
        .app_mut()
        .open_surface(options(), move |_| {
            typed_native_view(View::KIND, TypedNativeProps::new(Props { value: 1 }, None))
                .test_id("overlay")
                .size(24.0)
                .on_typed_native(move |_, _, value: &u32| observed.lock().unwrap().push(*value))
        })
        .unwrap();
    let runtime = driver.app_mut().runtime_mut();
    let id = NativeId::from(runtime.surface(window).unwrap().tree().test_ids("overlay")[0]);
    let dispatcher = runtime.module_dispatcher();
    let surface = HostSurface::new(HostSurfaceKind::Headless, Some(window));
    let mount = |value| NativeChange::Create {
        id,
        kind: View::KIND.into(),
        slot: NativeSlot::Overlay,
        props: TypedNativeProps::new(Props { value }, None),
    };
    let mut mounts = NativeViewMounts::default();
    mounts.apply_change(&mount(1), surface, runtime.native_views_mut(), &dispatcher).unwrap();
    let previous = state.borrow_mut().emitter.take().unwrap();
    previous.emit("change", 1u32, None).unwrap();
    let (retired, _) = mounts.retire(id).expect("first mount");
    mounts.recycle(retired);
    mounts.apply_change(&mount(2), surface, runtime.native_views_mut(), &dispatcher).unwrap();
    let unchanged = NativeChange::Update { id, props: TypedNativeProps::new(Props { value: 2 }, None) };
    mounts.apply_change(&unchanged, surface, runtime.native_views_mut(), &dispatcher).unwrap();
    let current = state.borrow_mut().emitter.take().unwrap();
    assert_eq!(state.borrow().created, 1);
    assert_eq!(state.borrow().initial_values, [1, 2]);
    assert!(current.incarnation() > previous.incarnation());
    assert_eq!(previous.emit("change", 2u32, None), Err(ModuleError::Cancelled));
    current.emit("change", 3u32, None).unwrap();
    runtime.settle().unwrap();
    assert_eq!(*results.lock().unwrap(), [3]);
}
