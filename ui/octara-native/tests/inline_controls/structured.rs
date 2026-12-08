use super::*;
use octara::native_controls::{ColorWellProps, DatePickerProps, NativeListProps, PopupButtonProps, SearchFieldProps, StepperProps};
use octara_native::{
    NativeListAction, NativeListEvent, NativeListRow, NativeListSection, NativeListStyle, NativeRowAccessory, color_well, date_picker,
    list, popup_button, search_field, stepper,
};

pub(super) fn register(cx: &mut ModuleInstallCx<'_>, records: Records) -> Result<(), ModuleError> {
    super::register::<PopupButtonProps>(cx, records.clone())?;
    super::register::<SearchFieldProps>(cx, records.clone())?;
    super::register::<ColorWellProps>(cx, records.clone())?;
    super::register::<DatePickerProps>(cx, records.clone())?;
    super::register::<StepperProps>(cx, records.clone())?;
    super::register::<NativeListProps>(cx, records)
}

fn native_driver() -> HeadlessDriver {
    let mut driver = HeadlessDriver::default();
    driver
        .app_mut()
        .runtime_mut()
        .set_host_capabilities(
            HostCapabilities::for_surface(HostSurfaceKind::MacOs),
            HostControlMetrics { button_height: 30.0, text_field_height: 34.0, ..Default::default() },
        )
        .unwrap();
    driver
}

fn activate_id(driver: &mut HeadlessDriver, window: SurfaceId, id: &str) -> bool {
    let node = node(tree(driver, window), id);
    action(driver, window, node, SemanticAction::Activate)
}

#[test]
fn ios_button_leaves_width_for_native_measurement() {
    let mut driver = HeadlessDriver::default();
    driver
        .app_mut()
        .runtime_mut()
        .set_host_capabilities(
            HostCapabilities::for_surface(HostSurfaceKind::Ios),
            HostControlMetrics { button_height: 30.0, ..Default::default() },
        )
        .unwrap();
    let [window] = driver
        .launch(
            AppDefinition::new()
                .with_module(Module(Records::default()))
                .surface(SurfaceDefinition::new(SurfaceOptions::default(), |_| hstack().child(button("Close")))),
        )
        .unwrap()
        .try_into()
        .unwrap();
    let tree = tree(&driver, window);
    let button = tree.native_nodes().find(|&node| tree.native(node).unwrap().kind == BUTTON).unwrap();
    let layout = tree.layout_style(button);
    assert!(layout.size.width.is_none());
    assert!(layout.size.height.is_some());
}

#[test]
fn native_form_props_and_events_share_the_controlled_bindings() {
    let mut driver = native_driver();
    let (choice, query, search_submits, color, date, count, disabled) = driver
        .app_mut()
        .build(|b| {
            (
                b.signal(None::<String>),
                b.signal(String::new()),
                b.signal(0),
                b.signal(Color::new([0.0, 0.0, 0.0, 0.5])),
                b.signal(0),
                b.signal(1.0),
                b.signal(false),
            )
        })
        .unwrap();
    let records = Records::default();
    driver
        .launch(AppDefinition::new().with_module(Module(records.clone())).surface(SurfaceDefinition::new(
            SurfaceOptions::default(),
            move |_| {
                vstack()
                    .align(Align::Start)
                    .child(popup_button(command_menu(), choice).disabled(disabled))
                    .child(search_field(query).placeholder("Find").disabled(disabled).on_submit(move |write| {
                        write.update(search_submits, |count| *count += 1);
                    }))
                    .child(color_well(color).style(octara_native::ColorWellStyle::Expanded))
                    .child(date_picker(date).mode(DatePickerMode::DateAndTime).style(DatePickerStyle::Compact).bounds(Some(0), Some(60)))
                    .child(stepper(count).range(0.0, 2.0).step(0.5).wraps(true))
            },
        )))
        .unwrap();
    let emit = |kind, event| records.borrow()[kind].emitter.emit("native-control", event, None).unwrap();
    {
        let mounted = records.borrow();
        let search = mounted[SearchFieldProps::KIND].props.downcast_ref::<SearchFieldProps>().unwrap();
        assert_eq!(search.placeholder.as_deref(), Some("Find"));
        assert_eq!(mounted[DatePickerProps::KIND].props.downcast_ref::<DatePickerProps>().unwrap().style, DatePickerStyle::Compact);
        assert!(mounted[StepperProps::KIND].props.downcast_ref::<StepperProps>().unwrap().wraps);
    }
    emit(PopupButtonProps::KIND, NativeControlEvent::ButtonMenu("Reject".into()));
    emit(PopupButtonProps::KIND, NativeControlEvent::ButtonMenu("Accept".into()));
    emit(SearchFieldProps::KIND, NativeControlEvent::TextChanged("swift".into()));
    emit(SearchFieldProps::KIND, NativeControlEvent::Submit);
    emit(ColorWellProps::KIND, NativeControlEvent::ColorChanged(Color::new([1.0, 0.0, 0.0, 1.0])));
    emit(DatePickerProps::KIND, NativeControlEvent::DateChanged(60));
    emit(DatePickerProps::KIND, NativeControlEvent::DateChanged(61));
    emit(StepperProps::KIND, NativeControlEvent::StepperChanged(1.5));
    emit(StepperProps::KIND, NativeControlEvent::StepperChanged(f64::INFINITY));
    settle(&mut driver);
    driver
        .app_mut()
        .update(|write| {
            assert_eq!(write.get(choice).as_deref(), Some("Accept"));
            assert_eq!(write.get(query), "swift");
            assert_eq!(write.get(search_submits), 1);
            assert_eq!(write.get(color).components, [1.0, 0.0, 0.0, 0.5]);
            assert_eq!(write.get(date), 60);
            assert_eq!(write.get(count), 1.5);
            write.set(disabled, true);
        })
        .unwrap();
    emit(SearchFieldProps::KIND, NativeControlEvent::TextChanged("late".into()));
    emit(SearchFieldProps::KIND, NativeControlEvent::Submit);
    settle(&mut driver);
    assert_eq!(driver.app_mut().update(|write| (write.get(query), write.get(search_submits))).unwrap(), ("swift".into(), 1));
}

#[test]
fn painted_forms_apply_menu_choices_wrapping_and_inline_date_changes() {
    let mut driver = HeadlessDriver::default();
    let (choice, count, calendar, wheel, query) =
        driver.app_mut().build(|b| (b.signal(None::<String>), b.signal(2.0), b.signal(0), b.signal(0), b.signal(String::new()))).unwrap();
    let window = driver
        .app_mut()
        .open_surface(SurfaceOptions::default(), move |_| {
            vstack()
                .child(popup_button(command_menu(), choice).test_id("choice"))
                .child(stepper(count).range(0.0, 2.0).wraps(true).test_id("count"))
                .child(date_picker(calendar).style(DatePickerStyle::Graphical).test_id("calendar"))
                .child(date_picker(wheel).style(DatePickerStyle::Wheel).test_id("wheel"))
                .child(search_field(query).test_id("search"))
        })
        .unwrap();
    assert!(activate_id(&mut driver, window, "choice"));
    assert!(activate_id(&mut driver, window, "choice-action-Accept"));
    assert!(activate_id(&mut driver, window, "count-increase"));
    assert!(activate_id(&mut driver, window, "calendar-day-1"));
    assert!(activate_id(&mut driver, window, "wheel-next-day"));
    let search = node(tree(&driver, window), "search");
    assert!(action(&mut driver, window, search, SemanticAction::SetText("ten".into())));
    driver
        .app_mut()
        .update(|write| {
            assert_eq!(write.get(choice).as_deref(), Some("Accept"));
            assert_eq!(write.get(count), 0.0);
            assert_eq!(write.get(calendar), 86_400);
            assert_eq!(write.get(wheel), 86_400);
            assert_eq!(write.get(query), "ten");
        })
        .unwrap();
}

#[test]
fn textual_dates_validate_the_draft_and_compact_and_color_controls_open_painted_pickers() {
    let mut driver = HeadlessDriver::default();
    let (date, color) = driver.app_mut().build(|b| (b.signal(0), b.signal(Color::BLACK))).unwrap();
    let window = driver
        .app_mut()
        .open_surface(SurfaceOptions::default(), move |_| {
            vstack()
                .child(date_picker(date).style(DatePickerStyle::Textual).mode(DatePickerMode::DateAndTime).test_id("textual"))
                .child(date_picker(date).style(DatePickerStyle::Compact).test_id("compact"))
                .child(color_well(color).test_id("color"))
        })
        .unwrap();
    let set = |driver: &mut HeadlessDriver, id, value: &str| {
        let node = node(tree(driver, window), id);
        assert!(action(driver, window, node, SemanticAction::SetText(value.into())));
    };
    set(&mut driver, "textual-date", "1970-01-02");
    set(&mut driver, "textual-time", "25:00");
    assert!(!activate_id(&mut driver, window, "textual-apply"));
    set(&mut driver, "textual-time", "00:01");
    assert!(activate_id(&mut driver, window, "textual-apply"));
    assert_eq!(driver.app_mut().update(|write| write.get(date)).unwrap(), 86_460);
    assert!(activate_id(&mut driver, window, "compact"));
    assert_eq!(tree(&driver, window).test_ids("compact-popover").len(), 1);
    assert!(activate_id(&mut driver, window, "compact-cancel"));
    assert!(activate_id(&mut driver, window, "color"));
    assert_eq!(tree(&driver, window).test_ids("color-popover").len(), 1);
}

fn rows() -> Vec<NativeListSection> {
    let child = NativeListRow {
        accessory: NativeRowAccessory::Detail,
        swipe_actions: vec![NativeListAction { id: "remove".into(), label: "Remove".into(), destructive: true }],
        ..NativeListRow::new("child", "Child")
    };
    vec![NativeListSection::new("top", [NativeListRow::new("parent", "Parent").children([child])]).title("Section")]
}

#[test]
fn native_list_owns_one_view_and_rejects_events_from_previous_row_revisions() {
    let mut driver = native_driver();
    let (source, selected, expanded, actions) =
        driver.app_mut().build(|b| (b.signal(rows()), b.signal(None::<String>), b.signal(Vec::new()), b.signal(Vec::new()))).unwrap();
    let records = Records::default();
    let window = driver
        .launch(AppDefinition::new().with_module(Module(records.clone())).surface(SurfaceDefinition::new(
            SurfaceOptions::default(),
            move |_| {
                list([])
                    .sections(source)
                    .selection(selected)
                    .expanded(expanded)
                    .style(NativeListStyle::Sidebar)
                    .test_id("list")
                    .refreshable(true)
                    .on_event(move |write, event| write.update(actions, |events| events.push(event.clone())))
            },
        )))
        .unwrap()[0];
    let tree = tree(&driver, window);
    let [native] = tree.native_nodes().collect::<Vec<_>>()[..] else { panic!("one mounted native list") };
    assert!(tree.children(native).is_empty());
    assert!(tree.test_ids("list-viewport").is_empty());
    assert!(tree.test_ids("list-row-parent").is_empty());

    let props = || records.borrow()[NativeListProps::KIND].props.downcast_ref::<NativeListProps>().unwrap().clone();
    let emitter = records.borrow()[NativeListProps::KIND].emitter.clone();
    let emit = |name, event| emitter.emit(name, event, None).unwrap();
    let initial = props().revision;
    emit("native-list", NativeListEvent::Select { id: "child".into(), revision: initial });
    emit("native-list", NativeListEvent::Expand { id: "parent".into(), expanded: true, revision: initial });
    settle(&mut driver);
    assert_eq!(props().expanded, ["parent"]);
    assert_eq!(props().selected, None);
    let opened = props().revision;
    assert!(opened > initial);
    emit("native-list", NativeListEvent::Select { id: "child".into(), revision: initial });
    emit("native-control", NativeListEvent::Select { id: "child".into(), revision: opened });
    emit("native-list", NativeListEvent::Action { id: "child".into(), action: "unknown".into(), revision: opened });
    let remove = NativeListEvent::Action { id: "child".into(), action: "remove".into(), revision: opened };
    emit("native-list", remove.clone());
    let detail = NativeListEvent::Action { id: "child".into(), action: "detail".into(), revision: opened };
    emit("native-list", detail.clone());
    settle(&mut driver);
    assert_eq!(props().selected, None);
    let select = NativeListEvent::Select { id: "child".into(), revision: opened };
    emit("native-list", select.clone());
    settle(&mut driver);
    assert_eq!(props().selected.as_deref(), Some("child"));
    assert_eq!(props().revision, opened);
    driver
        .app_mut()
        .update(|write| {
            write.update(source, |sections| sections[0].rows[0].children[0].title = "Renamed".into());
        })
        .unwrap();
    settle(&mut driver);
    assert!(props().revision > opened);
    emit("native-list", select.clone());
    settle(&mut driver);
    let revision = props().revision;
    let refresh = NativeListEvent::Refresh { revision };
    emit("native-list", refresh.clone());
    emit("native-list", refresh.clone());
    settle(&mut driver);
    assert!(props().revision > revision);
    assert!(!props().refreshing);
    let events = driver.app_mut().update(|write| write.get(actions)).unwrap();
    assert_eq!(
        events,
        [NativeListEvent::Expand { id: "parent".into(), expanded: true, revision: initial }, remove, detail, select, refresh]
    );
}

#[test]
fn painted_list_virtualizes_its_own_viewport_and_delivers_expansion_and_refresh() {
    let mut driver = HeadlessDriver::default();
    let (selected, expanded, refreshing, did_refresh, did_action) = driver
        .app_mut()
        .build(|b| (b.signal(None::<String>), b.signal(Vec::new()), b.signal(false), b.signal(0), b.signal(false)))
        .unwrap();
    let window = driver
        .app_mut()
        .open_surface(SurfaceOptions::default(), move |build| {
            let mut rows = rows();
            rows[0].rows.extend((0..200).map(|index| NativeListRow::new(format!("row-{index}"), format!("Row {index}"))));
            list(rows)
                .style(NativeListStyle::Sidebar)
                .height(240.0)
                .selection(selected)
                .expanded(expanded)
                .test_id("list")
                .refreshable(true)
                .refreshing(refreshing)
                .on_event(move |write, event| {
                    if matches!(event, NativeListEvent::Refresh { .. }) {
                        write.update(did_refresh, |value| *value += 1);
                        write.set(refreshing, true);
                    } else if matches!(event, NativeListEvent::Action { id, action, .. } if id == "child" && action == "remove") {
                        write.set(did_action, true);
                    }
                })
                .build(build)
        })
        .unwrap();
    settle(&mut driver);
    assert_eq!(tree(&driver, window).test_ids("list-viewport").len(), 1);
    assert!(tree(&driver, window).test_ids("list-row-row-199").is_empty());
    assert!(tree(&driver, window).test_ids("list-row-child").is_empty());
    assert!(activate_id(&mut driver, window, "list-row-parent-disclosure"));
    settle(&mut driver);
    assert!(activate_id(&mut driver, window, "list-row-child"));
    assert!(activate_id(&mut driver, window, "list-row-child-actions"));
    assert!(activate_id(&mut driver, window, "list-row-child-action-remove"));
    assert!(activate_id(&mut driver, window, "list-refresh"));
    assert!(!activate_id(&mut driver, window, "list-refresh"));
    driver
        .app_mut()
        .update(|write| {
            assert_eq!(write.get(selected).as_deref(), Some("child"));
            assert_eq!(write.get(expanded), ["parent"]);
            assert_eq!(write.get(did_refresh), 1);
            assert!(write.get(did_action));
        })
        .unwrap();
}
