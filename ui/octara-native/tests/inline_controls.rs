#![cfg(not(target_arch = "wasm32"))]

use octara::module::{HostEffect, HostOperation};
use std::{any::Any, cell::RefCell, collections::BTreeMap, rc::Rc};

use octara::{
    HostReply, Input, InteractionEvent, NodeId, PointerId, PointerKind, Tree,
    model::surface::host::capabilities::{HostControlMetrics, HostSurfaceKind},
    module::{
        CallTicket, HostSurface, ModuleCallCx, ModuleDispatcher, ModuleError, ModuleId, ModuleInstallCx, NativeId, NativePlacement,
        NativeViewEmitter, OctaraModule,
    },
    prelude::*,
};
use octara_inspect::{AgentCommand, AgentRequest, HeadlessDriver, protocol::SoftwareCaptureOutcome};
use octara_native::{
    ButtonRole, NativeButtonStyle, NativeControlSize, button, checkbox, progress, radio, secure_field, segmented, slider, spinner,
    text_field,
};

use octara::module::{NativeControlCommon, NativeModifier, PropsDiff, TypedNativeView};
use octara::native_controls::ControlProps;
use octara::native_controls::{
    CheckboxProps, NativeButtonSpec, NativeControlEvent, NativeTextFieldSpec, ProgressProps, RadioProps, SegmentedProps, SliderProps,
    SpinnerProps,
};

#[path = "inline_controls/structured.rs"]
mod structured;
#[path = "inline_controls/text_area.rs"]
mod text_area;
const SLIDER: &str = "octara.native.slider";
const SEGMENTED: &str = "octara.native.segmented";
const SPINNER: &str = "octara.native.spinner";
const PROGRESS: &str = "octara.native.progress";
const CHECKBOX: &str = "octara.native.checkbox";
const RADIO: &str = "octara.native.radio";
const BUTTON: &str = "octara.native.button";
const FIELD: &str = "octara.native.text_field";
const KINDS: [&str; 6] = [SLIDER, SEGMENTED, SPINNER, PROGRESS, CHECKBOX, RADIO];

type Records = Rc<RefCell<BTreeMap<&'static str, Record>>>;

struct Record {
    emitter: NativeViewEmitter,
    props: TypedNativeProps,
    placement: Option<Rect>,
}

struct Module(Records);

impl OctaraModule for Module {
    fn id(&self) -> ModuleId {
        ModuleId("mock-native-controls")
    }

    fn install(&mut self, cx: &mut ModuleInstallCx<'_>) -> Result<(), ModuleError> {
        register::<SliderProps>(cx, self.0.clone())?;
        register::<SegmentedProps>(cx, self.0.clone())?;
        register::<SpinnerProps>(cx, self.0.clone())?;
        register::<ProgressProps>(cx, self.0.clone())?;
        register::<CheckboxProps>(cx, self.0.clone())?;
        register::<RadioProps>(cx, self.0.clone())?;
        register::<NativeButtonSpec>(cx, self.0.clone())?;
        register::<NativeTextFieldSpec>(cx, self.0.clone())?;
        register::<octara::native_controls::NativeTextAreaSpec>(cx, self.0.clone())?;
        structured::register(cx, self.0.clone())?;
        Ok(())
    }

    fn call(&mut self, _: CallTicket, _: Box<dyn Any>, _: &mut ModuleCallCx<'_>) {
        unreachable!("control callbacks use the mounted provider")
    }
}

fn register<P: ControlProps>(cx: &mut ModuleInstallCx<'_>, records: Records) -> Result<(), ModuleError> {
    cx.native_views().register_with::<MockView<P>>(move |context, data, common, _| {
        assert_eq!(context.slot, NativeSlot::Overlay);
        let props = TypedNativeProps::new(data.clone(), None).with_common(common.clone());
        records.borrow_mut().insert(P::KIND, Record { emitter: context.emitter, props, placement: None });
        Ok(MockView { records: records.clone(), _props: std::marker::PhantomData })
    })
}

struct MockView<P> {
    records: Records,
    _props: std::marker::PhantomData<P>,
}

impl<P: ControlProps> TypedNativeView for MockView<P> {
    const KIND: &'static str = P::KIND;
    type Props = P;
    type Command = ();

    fn create(
        _: HostSurface<'_>,
        _: NativeId,
        _: NativeSlot,
        _: &P,
        _: &NativeControlCommon,
        _: &[NativeModifier],
        _: NativeViewEmitter,
    ) -> Result<Self, ModuleError> {
        Err(ModuleError::Unavailable)
    }

    fn update(&mut self, diff: PropsDiff<'_, P>, common: &NativeControlCommon, _: &[NativeModifier]) {
        self.records.borrow_mut().get_mut(P::KIND).unwrap().props =
            TypedNativeProps::new(diff.new().clone(), None).with_common(common.clone());
    }

    fn place(&mut self, placement: &NativePlacement) {
        self.records.borrow_mut().get_mut(P::KIND).unwrap().placement = Some(placement.rect);
    }

    fn call(&mut self, _: CallTicket, _: (), _: ModuleDispatcher) {
        unreachable!("inline controls use props and events")
    }
}

#[derive(Clone, Copy)]
struct State {
    value: Signal<f32>,
    selected: Signal<Option<usize>>,
    active: Signal<bool>,
    progress: Signal<Option<f32>>,
    checked: Signal<Checked>,
    radio: Signal<bool>,
    disabled: Signal<bool>,
    changes: Signal<usize>,
}

impl State {
    fn new(build: &mut BuildCx<'_>) -> Self {
        Self {
            value: build.signal(0.2),
            selected: build.signal(None),
            active: build.signal(false),
            progress: build.signal(Some(0.25)),
            checked: build.signal(Checked::Mixed),
            radio: build.signal(false),
            disabled: build.signal(false),
            changes: build.signal(0),
        }
    }

    fn view(self) -> El {
        let changed = move |write: &mut WriteCx<'_>| write.update(self.changes, |count| *count += 1);
        vstack()
            .align(Align::Start)
            .spacing(4.0)
            .child(slider(self.value).step(0.1).label("Volume").disabled(self.disabled).test_id("slider").on_change(changed))
            .child(
                segmented(self.selected, ["First", "Second"]).label("View").disabled(self.disabled).test_id("segmented").on_change(changed),
            )
            .child(spinner().animating(self.active).label("Busy").test_id("spinner"))
            .child(progress(self.progress).label("Upload").test_id("progress"))
            .child(checkbox(self.checked).label("Check all").disabled(self.disabled).test_id("checkbox").on_toggle(changed))
            .child(radio(self.radio).label("Radio option").disabled(self.disabled).test_id("radio").on_select(changed))
    }

    fn controls(self, write: &mut WriteCx<'_>) -> (f32, Option<usize>, Checked, bool, usize) {
        (write.get(self.value), write.get(self.selected), write.get(self.checked), write.get(self.radio), write.get(self.changes))
    }
}

fn tree(driver: &HeadlessDriver, window: SurfaceId) -> &Tree {
    driver.app().runtime().surface(window).unwrap().tree()
}

fn node(tree: &Tree, id: &str) -> NodeId {
    tree.test_ids(id)[0]
}

fn action(driver: &mut HeadlessDriver, window: SurfaceId, node: NodeId, action: SemanticAction) -> bool {
    let target = tree(driver, window).guard(node);
    driver.dispatch(window, Input::Host(HostReply::SemanticAction { target, action })).unwrap().handled
}

#[test]
fn native_overlays_keep_typed_props_metrics_and_controlled_events_in_sync() {
    let mut driver = HeadlessDriver::default();
    let capabilities =
        HostCapabilities { registered_views: KINDS.map(str::to_owned).into(), ..HostCapabilities::for_surface(HostSurfaceKind::MacOs) };
    let metrics = HostControlMetrics {
        slider_height: 29.0,
        segmented_height: 33.0,
        spinner: Size::new(24.0, 25.0),
        progress_height: 9.0,
        checkbox: Size::new(21.0, 23.0),
        radio: Size::new(19.0, 21.0),
        ..Default::default()
    };
    driver.app_mut().runtime_mut().set_host_capabilities(capabilities.clone(), metrics).unwrap();
    let state = driver.app_mut().build(State::new).unwrap();
    let records = Records::default();
    let window = driver
        .launch(
            AppDefinition::new()
                .with_module(Module(records.clone()))
                .surface(SurfaceDefinition::new(SurfaceOptions::default(), move |_| state.view())),
        )
        .unwrap()[0];
    {
        let records = records.borrow();
        assert_eq!(records.len(), KINDS.len());
        for (kind, height) in [(SLIDER, 29.0), (SEGMENTED, 33.0), (SPINNER, 25.0), (PROGRESS, 9.0), (CHECKBOX, 23.0), (RADIO, 21.0)] {
            assert_eq!(records[kind].placement.unwrap().h, height, "{kind}");
        }
        assert_eq!(
            records[SLIDER].props.downcast_ref::<SliderProps>(),
            Some(&SliderProps { value: 0.2, minimum: 0.0, maximum: 1.0, step: Some(0.1) })
        );
        assert_eq!(
            records[SEGMENTED].props.downcast_ref::<SegmentedProps>(),
            Some(&SegmentedProps { labels: vec!["First".into(), "Second".into()], selected: None })
        );
        assert_eq!(records[CHECKBOX].props.downcast_ref::<CheckboxProps>(), Some(&CheckboxProps { checked: Checked::Mixed }));
        assert_eq!(records[RADIO].props.downcast_ref::<RadioProps>(), Some(&RadioProps { selected: false }));
        assert_eq!(records[SPINNER].props.downcast_ref::<SpinnerProps>(), Some(&SpinnerProps { animating: false }));
        assert_eq!(records[PROGRESS].props.downcast_ref::<ProgressProps>(), Some(&ProgressProps { value: Some(0.25) }));
    }

    let emit = |kind, name, event| {
        records.borrow()[kind].emitter.emit(name, event, None).unwrap();
    };
    emit(SLIDER, "wrong-event", NativeControlEvent::Slider(1.0));
    emit(SLIDER, "native-control", NativeControlEvent::Slider(f32::NAN));
    emit(SLIDER, "native-control", NativeControlEvent::Slider(0.87));
    emit(SEGMENTED, "native-control", NativeControlEvent::Segmented(42));
    emit(SEGMENTED, "native-control", NativeControlEvent::Segmented(1));
    emit(CHECKBOX, "native-control", NativeControlEvent::Checkbox(Checked::Checked));
    emit(RADIO, "native-control", NativeControlEvent::Radio);
    emit(RADIO, "native-control", NativeControlEvent::Radio);
    driver.app_mut().update(|_| ()).unwrap();
    driver.sync_native_views().unwrap();
    let (value, segment, checked, radio, changes) = driver.app_mut().update(|write| state.controls(write)).unwrap();
    assert!((value - 0.9).abs() < 1e-6);
    assert_eq!((segment, checked, radio, changes), (Some(1), Checked::Checked, true, 4));
    assert_eq!(tree(&driver, window).semantics(node(tree(&driver, window), "segmented")).unwrap().value.as_deref(), Some("Second"));

    driver
        .app_mut()
        .update(|write| {
            write.set(state.disabled, true);
            write.set(state.active, true);
            write.set(state.progress, Some(f32::INFINITY));
        })
        .unwrap();
    driver.sync_native_views().unwrap();
    assert_eq!(records.borrow()[SPINNER].props.downcast_ref::<SpinnerProps>(), Some(&SpinnerProps { animating: true }));
    assert_eq!(records.borrow()[PROGRESS].props.downcast_ref::<ProgressProps>(), Some(&ProgressProps { value: None }));
    emit(CHECKBOX, "native-control", NativeControlEvent::Checkbox(Checked::Unchecked));
    emit(SEGMENTED, "native-control", NativeControlEvent::Segmented(0));
    emit(SLIDER, "native-control", NativeControlEvent::Slider(0.0));
    driver.app_mut().update(|_| ()).unwrap();
    let (value, segment, checked, radio, changes) = driver.app_mut().update(|write| state.controls(write)).unwrap();
    assert!((value - 0.9).abs() < 1e-6);
    assert_eq!((segment, checked, radio, changes), (Some(1), Checked::Checked, true, 4));
    let tree = tree(&driver, window);
    assert!(!tree.is_interactive(node(tree, "slider")));
    assert_eq!(tree.semantics(node(tree, "checkbox")).unwrap().label.as_deref(), Some("Check all"));
    assert_eq!(tree.semantics(node(tree, "progress")).unwrap().numeric_range.unwrap().value, None);

    let capabilities = HostCapabilities { registered_views: [RADIO.into()].into(), ..capabilities };
    driver.app_mut().runtime_mut().set_host_capabilities(capabilities, metrics).unwrap();
    let tree = self::tree(&driver, window);
    let kinds: Vec<_> = tree.native_nodes().map(|node| tree.native(node).unwrap().kind).collect();
    assert_eq!(kinds, [RADIO]);
}

#[test]
fn painted_controls_keep_semantics_and_render_a_complete_software_frame() {
    let mut driver = HeadlessDriver::default();
    let state = driver.app_mut().build(State::new).unwrap();
    let options =
        SurfaceOptions { viewport: SurfaceViewport { size: Size::new(220.0, 180.0), ..Default::default() }, ..Default::default() };
    let window = driver.app_mut().open_surface(options, move |_| state.view()).unwrap();
    let (slider_node, segmented_node, checkbox_node, radio_node) = {
        let tree = tree(&driver, window);
        assert_eq!(tree.native_nodes().count(), 0);
        let progress_node = tree.semantics(node(tree, "progress")).unwrap();
        assert_eq!(progress_node.role, Some(SemanticRole::Progress));
        assert_eq!(progress_node.numeric_range.unwrap().value, Some(0.25));
        (node(tree, "slider"), node(tree, "segmented"), node(tree, "checkbox"), node(tree, "radio"))
    };
    let capture = |driver: &mut HeadlessDriver| {
        let receipt = driver.execute(AgentRequest::new(Some(window), AgentCommand::CaptureSoftware { settle_ms: 0 }));
        let SoftwareCaptureOutcome::Complete { picture } = receipt.software_capture.unwrap().outcome else {
            panic!("painted inline controls should produce complete software frames");
        };
        picture
    };
    let before = capture(&mut driver);
    assert_eq!(before, capture(&mut driver));
    assert!(action(
        &mut driver,
        window,
        slider_node,
        SemanticAction::Invoke { command: "set_value".into(), args: Some(SemanticValue::from(0.76)) }
    ));
    assert!(action(
        &mut driver,
        window,
        segmented_node,
        SemanticAction::Invoke { command: "select_segment".into(), args: Some(SemanticValue::from(0)) }
    ));
    assert!(action(&mut driver, window, checkbox_node, SemanticAction::Activate));
    assert!(action(&mut driver, window, radio_node, SemanticAction::Activate));
    assert_eq!(driver.app_mut().update(|write| state.controls(write)).unwrap(), (0.8, Some(0), Checked::Checked, true, 4));
    let after = capture(&mut driver);
    assert_ne!(before, after);

    driver
        .app_mut()
        .runtime_mut()
        .set_host_capabilities(HostCapabilities::for_surface(HostSurfaceKind::Android), Default::default())
        .unwrap();
    assert_eq!(tree(&driver, window).native_nodes().count(), 0);
    assert_ne!(after, capture(&mut driver));
}

#[test]
fn painted_continuous_slider_accepts_pointer_values_across_its_visible_width() {
    let mut driver = HeadlessDriver::default();
    let value = driver.app_mut().build(|build| build.signal(0.0_f32)).unwrap();
    let window =
        driver.app_mut().open_surface(SurfaceOptions::default(), move |_| slider(value).test_id("continuous").range(-1.0, 1.0)).unwrap();
    let runtime = driver.app().runtime().surface(window).unwrap();
    let tree = runtime.tree();
    let node = node(tree, "continuous");
    let track = tree.children(node)[0];
    let rect = tree.node_bounds(track).unwrap();
    let point = point(rect.right() - 19.0, rect.y + rect.h / 2.0);
    let target = runtime.hit_test(point).unwrap();
    let input = Input::Interaction(InteractionEvent::PointerDown {
        id: PointerId(1),
        kind: PointerKind::Mouse,
        target,
        pos: point,
        button: Button::Primary,
        mods: Modifiers::empty(),
    });
    assert!(driver.dispatch(window, input).unwrap().delivered);
    let release =
        Input::Interaction(InteractionEvent::PointerUp { id: PointerId(1), target: Some(target), pos: point, mods: Modifiers::empty() });
    assert!(driver.dispatch(window, release).unwrap().delivered);
    let value = driver.app_mut().update(|write| write.get(value)).unwrap();
    assert!((0.80..0.90).contains(&value), "continuous pointer value was {value}");
}

fn apply_focus(driver: &mut HeadlessDriver, window: SurfaceId, id: &str) {
    let tree = tree(driver, window);
    let target = tree.guard(node(tree, id));
    let reply = HostReply::FocusChanged { target: Some(target), visible: true };
    assert!(driver.dispatch(window, Input::Host(reply)).unwrap().handled);
}

fn settle(driver: &mut HeadlessDriver) {
    driver.app_mut().update(|_| ()).unwrap();
    driver.sync_native_views().unwrap();
}

fn native_kinds(driver: &HeadlessDriver, window: SurfaceId) -> Vec<&'static str> {
    let tree = tree(driver, window);
    tree.native_nodes().map(|node| tree.native(node).unwrap().kind).collect()
}

fn command_menu() -> Menu {
    let action = |id: &str, enabled| MenuItem::Action {
        id: id.into(),
        label: id.into(),
        role: MenuItemRole::Default,
        enabled,
        checked: None,
        icon: None,
        shortcut: None,
        subtitle: None,
    };
    Menu {
        name: "Choices".into(),
        items: vec![
            action("Accept", true),
            MenuItem::Submenu { enabled: false, menu: Menu { name: "Unavailable".into(), items: vec![action("Reject", true)] } },
        ],
    }
}

#[test]
fn structured_native_button_transmits_its_spec_and_validates_menu_commands() {
    let mut driver = HeadlessDriver::default();
    let caps = HostCapabilities { registered_views: [BUTTON.into()].into(), ..HostCapabilities::for_surface(HostSurfaceKind::MacOs) };
    driver.app_mut().runtime_mut().set_host_capabilities(caps, HostControlMetrics { button_height: 30.0, ..Default::default() }).unwrap();
    let records = Records::default();
    let (commands, disabled) = driver.app_mut().build(|build| (build.signal(0), build.signal(false))).unwrap();
    let glyph: Icon = VectorIcon::path(Path::rect(Rect::new(0.0, 0.0, 10.0, 10.0))).into();
    let accent = rgb(0x3060a0);
    let window = driver
        .launch(AppDefinition::new().with_module(Module(records.clone())).surface(SurfaceDefinition::new(SurfaceOptions::default(), {
            let glyph = glyph.clone();
            move |_| {
                vstack()
                    .on_command("Accept", move |write| write.update(commands, |commands| *commands += 1))
                    .on_command("Reject", move |write| write.update(commands, |commands| *commands += 10))
                    .child(
                        button("Choose")
                            .subtitle("Select an action")
                            .icon(glyph)
                            .style(NativeButtonStyle::Tinted)
                            .role(ButtonRole::Destructive)
                            .control_size(NativeControlSize::Large)
                            .accent(accent)
                            .menu(command_menu())
                            .disabled(disabled)
                            .test_id("structured"),
                    )
            }
        })))
        .unwrap()[0];
    {
        let records = records.borrow();
        let record = &records[BUTTON];
        let spec = record.props.downcast_ref::<NativeButtonSpec>().expect("expected a structured button");
        assert_eq!(spec.title, "Choose");
        assert_eq!(spec.subtitle.as_deref(), Some("Select an action"));
        assert_eq!(spec.icon.as_ref(), Some(&glyph));
        assert_eq!(spec.style, NativeButtonStyle::Tinted);
        assert_eq!(spec.role, ButtonRole::Destructive);
        assert_eq!(record.props.common().control_size, NativeControlSize::Large);
        assert_eq!(record.props.common().accent, Some(accent));
        assert_eq!(spec.menu, Some(command_menu()));
        assert!(!record.props.common().disabled);
    }
    let emitter = records.borrow()[BUTTON].emitter.clone();
    emitter.emit("native-control", NativeControlEvent::ButtonMenu("Reject".into()), None).unwrap();
    emitter.emit("native-control", NativeControlEvent::ButtonMenu("Accept".into()), None).unwrap();
    settle(&mut driver);
    assert_eq!(driver.app_mut().update(|write| write.get(commands)).unwrap(), 1);
    driver.app_mut().update(|write| write.set(disabled, true)).unwrap();
    driver.sync_native_views().unwrap();
    emitter.emit("native-control", NativeControlEvent::ButtonMenu("Accept".into()), None).unwrap();
    settle(&mut driver);
    assert_eq!(driver.app_mut().update(|write| write.get(commands)).unwrap(), 1);
    let tree = tree(&driver, window);
    assert!(!tree.is_interactive(node(tree, "structured")));
}

#[test]
fn native_editors_mount_only_for_the_focused_field_and_redact_secure_values() {
    let mut driver = HeadlessDriver::default();
    let caps = HostCapabilities { registered_views: [FIELD.into()].into(), ..HostCapabilities::for_surface(HostSurfaceKind::MacOs) };
    driver
        .app_mut()
        .runtime_mut()
        .set_host_capabilities(caps.clone(), HostControlMetrics { text_field_height: 34.0, ..Default::default() })
        .unwrap();
    let records = Records::default();
    let (value, password, submits, focus_log) = driver
        .app_mut()
        .build(|build| (build.signal(String::new()), build.signal(String::new()), build.signal(0), build.signal(Vec::new())))
        .unwrap();
    let window = driver
        .launch(AppDefinition::new().with_module(Module(records.clone())).surface(SurfaceDefinition::new(
            SurfaceOptions::default(),
            move |_| {
                vstack()
                    .child(
                        text_field(value)
                            .test_id("title")
                            .label("Title")
                            .placeholder("Enter a title")
                            .return_key(ReturnKeyType::Done)
                            .on_focus_change(move |write, focused| write.update(focus_log, |log| log.push(focused)))
                            .on_submit(move |write| write.update(submits, |submits| *submits += 1)),
                    )
                    .child(secure_field(password).test_id("password").label("Password").content_type(TextContentType::NewPassword))
            },
        )))
        .unwrap()[0];
    assert!(native_kinds(&driver, window).is_empty());

    apply_focus(&mut driver, window, "title");
    assert_eq!(native_kinds(&driver, window), [FIELD]);
    {
        let tree = tree(&driver, window);
        let title = node(tree, "title");
        assert_eq!(tree.focus(), Some(title));
        assert!(tree.editor(title).is_none(), "the logical owner must leave editing to the overlay");
        let records = records.borrow();
        let record = &records[FIELD];
        assert_eq!(record.placement.unwrap().h, 34.0);
        let spec = record.props.downcast_ref::<NativeTextFieldSpec>().expect("expected a field");
        assert_eq!(spec.label.as_deref(), Some("Title"));
        assert_eq!(spec.placeholder.as_deref(), Some("Enter a title"));
        assert_eq!(spec.return_key_type, ReturnKeyType::Done);
    }

    let title = records.borrow()[FIELD].emitter.clone();
    title.emit("native-control", NativeControlEvent::TextChanged("premature".into()), None).unwrap();
    settle(&mut driver);
    assert!(driver.app_mut().update(|write| write.get(value).is_empty()).unwrap());
    title.emit("native-control", NativeControlEvent::FocusChanged(true), None).unwrap();
    title.emit("native-control", NativeControlEvent::TextChanged("Octara".into()), None).unwrap();
    title.emit("native-control", NativeControlEvent::Submit, None).unwrap();
    settle(&mut driver);
    assert_eq!(driver.app_mut().update(|write| (write.get(value), write.get(submits))).unwrap(), ("Octara".into(), 1));

    let metrics = HostControlMetrics { text_field_height: 34.0, ..Default::default() };
    let painted_title = HostCapabilities { registered_views: Default::default(), ..caps.clone() };
    driver.app_mut().runtime_mut().set_host_capabilities(painted_title, metrics).unwrap();
    driver.sync_native_views().unwrap();
    {
        let tree = tree(&driver, window);
        let title = node(tree, "title");
        assert_eq!(tree.focus(), Some(title));
        assert!(tree.editor(title).is_some());
    }
    driver.app_mut().runtime_mut().set_host_capabilities(caps, metrics).unwrap();
    driver.sync_native_views().unwrap();
    assert_eq!(native_kinds(&driver, window), [FIELD]);

    apply_focus(&mut driver, window, "password");
    assert_eq!(native_kinds(&driver, window), [FIELD]);
    let _ = title.emit("native-control", NativeControlEvent::FocusChanged(false), None);
    let secret = "test-only-private-value";
    let secure = records.borrow()[FIELD].emitter.clone();
    secure.emit("native-control", NativeControlEvent::FocusChanged(true), None).unwrap();
    secure.emit("native-control", NativeControlEvent::TextChanged(secret.into()), None).unwrap();
    settle(&mut driver);
    assert!(driver.app_mut().update(|write| write.get(password) == secret).unwrap());
    assert_eq!(driver.app_mut().update(|write| write.get(focus_log)).unwrap(), [true, false]);
    assert_eq!(tree(&driver, window).focus(), Some(node(tree(&driver, window), "password")));
    {
        let records = records.borrow();
        let spec = records[FIELD].props.downcast_ref::<NativeTextFieldSpec>().expect("expected a secure field");
        assert!(spec.secure);
        assert_eq!(spec.label.as_deref(), Some("Password"));
        assert_eq!(spec.content_type, TextContentType::NewPassword);
        assert!(!format!("{spec:?}").contains(secret));
    }
    let window_tree = tree(&driver, window);
    let secure_node = window_tree.native_nodes().find(|&node| window_tree.native(node).unwrap().kind == FIELD).unwrap();
    assert!(window_tree.native(secure_node).unwrap().props.as_ref().unwrap().inspect.is_none());
    let observation = driver.execute(AgentRequest::new(Some(window), AgentCommand::Observe));
    assert!(!format!("{observation:?}").contains(secret));
    secure.emit("native-control", NativeControlEvent::FocusChanged(false), None).unwrap();
    settle(&mut driver);
    assert!(native_kinds(&driver, window).is_empty());
    assert_eq!(tree(&driver, window).focus(), None);
}

#[test]
fn unsupported_fields_are_editable_and_structured_menu_is_painted() {
    let mut driver = HeadlessDriver::default();
    driver
        .app_mut()
        .runtime_mut()
        .set_host_capabilities(
            HostCapabilities { native_popup_menu: true, ..HostCapabilities::for_surface(HostSurfaceKind::MacOs) },
            Default::default(),
        )
        .unwrap();
    let (value, password, commands, taps) = driver
        .app_mut()
        .build(|build| (build.signal(String::new()), build.signal("painted-secret".to_owned()), build.signal(0), build.signal(0)))
        .unwrap();
    let window = driver
        .app_mut()
        .open_surface(
            SurfaceOptions { viewport: SurfaceViewport { size: Size::new(260.0, 240.0), ..Default::default() }, ..Default::default() },
            move |_| {
                vstack()
                    .align(Align::Start)
                    .on_command("Accept", move |write| write.update(commands, |commands| *commands += 1))
                    .child(text_field(value).test_id("text"))
                    .child(secure_field(password).test_id("secure"))
                    .child(button("Press").test_id("press").on_tap(move |write| write.update(taps, |taps| *taps += 1)))
                    .child(button("Menu").test_id("painted-button").menu(command_menu()))
            },
        )
        .unwrap();
    assert!(native_kinds(&driver, window).is_empty());
    let plain = node(tree(&driver, window), "text");
    let secure = node(tree(&driver, window), "secure");
    assert!(tree(&driver, window).editor(plain).is_some());
    assert!(tree(&driver, window).editor(secure).unwrap().is_secure());
    assert!(action(&mut driver, window, plain, SemanticAction::SetText("fallback".into())));
    assert_eq!(driver.app_mut().update(|write| write.get(value)).unwrap(), "fallback");
    let pressed = node(tree(&driver, window), "press");
    assert!(action(&mut driver, window, pressed, SemanticAction::Activate));
    assert_eq!(driver.app_mut().update(|write| write.get(taps)).unwrap(), 1);
    let with_menu = node(tree(&driver, window), "painted-button");
    assert!(action(&mut driver, window, with_menu, SemanticAction::Activate));
    assert!(
        !driver.take_host_effects().iter().any(|command| matches!(command, HostEffect::Invoke { operation: HostOperation::Modal(_), .. }))
    );
    let accept = node(tree(&driver, window), "painted-button-action-Accept");
    assert!(action(&mut driver, window, accept, SemanticAction::Activate));
    assert_eq!(driver.app_mut().update(|write| write.get(commands)).unwrap(), 1);
}
