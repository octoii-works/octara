//! Exercises a hosted native overlay and pooled control through the real AppKit window.

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() -> Result<(), octara_host_native::ShellError> {
    macos::run()
}

#[cfg(target_os = "macos")]
mod macos {
    use objc2::rc::Retained;
    use objc2::{DowncastTarget, MainThreadMarker};
    use objc2_app_kit::{
        NSApplication, NSColorWell, NSColorWellStyle, NSDatePicker, NSDatePickerStyle, NSPopUpButton, NSSearchField, NSStepper, NSSwitch,
        NSTextField, NSView,
    };
    use objc2_core_graphics::{CGDisplayIsActive, CGMainDisplayID, CGPath, CGSessionCopyCurrentDictionary};
    use objc2_quartz_core::CAShapeLayer;
    use octara::module::TypedNativeProps;
    use octara::native_controls::{
        ColorWellProps, ColorWellStyle, ControlProps, DatePickerProps, NativeControlEvent, PopupButtonProps, StepperProps,
    };
    use octara::prelude::*;
    use octara_host_native::{ShellError, ShellFrames, ShellHook, run_app_with_hook};
    use std::{
        cell::Cell,
        rc::Rc,
        time::{Duration, Instant},
    };

    const TITLE: &str = "Octara native controls test";

    pub(super) fn run() -> Result<(), ShellError> {
        let display = CGMainDisplayID();
        if CGSessionCopyCurrentDictionary().is_none() || display == 0 || !CGDisplayIsActive(display) {
            eprintln!("Skipping AppKit controls test without a desktop display");
            return Ok(());
        }
        let options = SurfaceOptions {
            presentation: SurfacePresentation { title: TITLE.into(), ..Default::default() },
            viewport: SurfaceViewport { size: Size::new(380.0, 370.0), ..Default::default() },
            ..Default::default()
        };
        let signals = Rc::new(Cell::new(None));
        let state = signals.clone();
        let definition = AppDefinition::new().surface(SurfaceDefinition::new(options, move |build| {
            let checked = build.signal(false);
            let visible = build.signal(true);
            let covered = build.signal(false);
            let native_events = build.signal((false, false));
            state.set(Some((checked, visible, covered, native_events)));
            let first = build.signal("First native field".to_owned());
            let second = build.signal("Second native field".to_owned());
            hstack().fill().relative().child((
                hstack().absolute().left(10.0).top(20.0).child(show(
                    move |read| read.get(visible),
                    move |_| octara_native::switch(checked).label("Native switch").test_id("switch"),
                )),
                show(
                    move |read| read.get(covered),
                    |_| hstack().absolute().left(0.0).top(0.0).width(30.0).height(90.0).background(ColorToken::Danger),
                ),
                hstack().absolute().left(10.0).right(10.0).top(108.0).child(octara_native::text_field(first).test_id("first")),
                hstack().absolute().left(10.0).right(10.0).top(158.0).child(octara_native::text_field(second).test_id("second")),
                form_controls(native_events, build.signal("Query".to_owned())),
            ))
        }));
        run_app_with_hook(definition, Probe { stage: Stage::Start, state: signals, start: Instant::now() })?;
        println!("AppKit form actions, overlay transactions, and text input focus transfer verified");
        Ok(())
    }

    type State = (Signal<bool>, Signal<bool>, Signal<bool>, Signal<(bool, bool)>);

    #[derive(Debug)]
    enum Stage {
        Start,
        Pressed(Retained<NSSwitch>, f64),
        Covered(Retained<NSSwitch>, f64),
        Retired(Retained<NSSwitch>),
        FirstResponder,
        SecondResponder(u64),
        ReleaseResponder,
        SearchResponder,
        FormEvents,
        Done,
    }

    struct Probe {
        stage: Stage,
        state: Rc<Cell<Option<State>>>,
        start: Instant,
    }

    impl ShellHook for Probe {
        fn tick(&mut self, app: &mut App, frames: &ShellFrames<'_>) -> Result<Option<Duration>, ShellError> {
            let Some((&id, _)) = app.runtime().windows().find(|(_, state)| state.presentation().title.as_ref() == TITLE) else {
                return Ok(Some(Duration::from_millis(10)));
            };
            let mtm = MainThreadMarker::new().unwrap();
            let Some(native) = NSApplication::sharedApplication(mtm).windows().iter().find(|window| window.title().to_string() == TITLE)
            else {
                return Ok(Some(Duration::from_millis(10)));
            };
            assert!(self.start.elapsed() < Duration::from_secs(20), "AppKit switch fixture stalled in {:?}", self.stage);
            let (checked, visible, covered, native_events) = self.state.get().expect("mounted application state");
            let content = native.contentView().unwrap();
            let switch = find_switch(&content);
            match &self.stage {
                Stage::Start if frames.presented(id).is_some_and(|frame| frame.gpu_complete) => {
                    if let Some(switch) = switch
                        && let Some(width) = mask_width(&switch)
                    {
                        click(&switch);
                        self.stage = Stage::Pressed(switch, width);
                    }
                }
                Stage::Pressed(switch, width) => {
                    let checked = app.update_surface(id, |write| write.get(checked)).unwrap();
                    if checked {
                        app.update_surface(id, |write| write.set(covered, true)).unwrap();
                        self.stage = Stage::Covered(switch.clone(), *width);
                    }
                }
                Stage::Covered(switch, start_width) => {
                    if let Some(width) = mask_width(switch)
                        && width + 5.0 < *start_width
                    {
                        app.update_surface(id, |write| {
                            write.set(covered, false);
                            write.set(visible, false);
                        })
                        .unwrap();
                        self.stage = Stage::Retired(switch.clone());
                    }
                }
                Stage::Retired(_) if switch.is_none() => {
                    let was_visible = app.update_surface(id, |write| write.get(visible)).unwrap();
                    if !was_visible {
                        app.update_surface(id, |write| write.set(visible, true)).unwrap();
                    }
                }
                Stage::Retired(previous) => {
                    if let Some(switch) = switch
                        && mask_width(&switch).is_some()
                    {
                        assert!(std::ptr::eq(&*switch, &**previous));
                        app.update_surface(id, |write| write.focus("first")).unwrap();
                        self.stage = Stage::FirstResponder;
                    }
                }
                Stage::FirstResponder => {
                    if focused_text(&content).as_deref() == Some("First native field")
                        && let Some(presented) = frames.presented(id)
                    {
                        app.update_surface(id, |write| write.focus("second")).unwrap();
                        self.stage = Stage::SecondResponder(presented.stamp.frame);
                    }
                }
                Stage::SecondResponder(previous) if frames.presented(id).is_some_and(|frame| frame.stamp.frame > *previous) => {
                    assert_eq!(focused_text(&content).as_deref(), Some("Second native field"));
                    app.update_surface(id, |write| write.blur()).unwrap();
                    self.stage = Stage::ReleaseResponder;
                }
                Stage::ReleaseResponder if focused_text(&content).is_none() => {
                    verify_forms(&content);
                    app.update_surface(id, |write| write.focus("search")).unwrap();
                    self.stage = Stage::SearchResponder;
                }
                Stage::SearchResponder if focused_text(&content).as_deref() == Some("Query") => {
                    self.stage = Stage::FormEvents;
                }
                Stage::FormEvents if app.update_surface(id, |write| write.get(native_events)).unwrap() == (true, true) => {
                    app.update_surface(id, |write| write.close_surface(id)).unwrap();
                    self.stage = Stage::Done;
                }
                _ => {}
            }
            Ok(Some(Duration::from_millis(10)))
        }
    }

    fn form_controls(events: Signal<(bool, bool)>, query: Signal<String>) -> El {
        let options = ["One", "Two"]
            .into_iter()
            .map(|label| MenuItem::Action {
                id: label.to_lowercase(),
                label: label.into(),
                enabled: true,
                checked: None,
                shortcut: None,
                icon: None,
                role: MenuItemRole::Default,
                subtitle: None,
            })
            .collect();
        let popup = form(PopupButtonProps { menu: Menu { name: "Number".into(), items: options }, selected: Some("two".into()) })
            .on_typed_native(move |write, _, event: &NativeControlEvent| {
                if *event == NativeControlEvent::ButtonMenu("one".into()) {
                    write.update(events, |values| values.0 = true);
                }
            });
        let stepper = form(StepperProps { value: 4.0, min: 0.0, max: 10.0, step: 2.0, wraps: true }).on_typed_native(
            move |write, _, event: &NativeControlEvent| {
                if *event == NativeControlEvent::StepperChanged(6.0) {
                    write.update(events, |values| values.1 = true);
                }
            },
        );
        vstack().absolute().left(10.0).top(213.0).spacing(6.0).child((
            hstack().spacing(4.0).child((
                popup,
                stepper,
                form(ColorWellProps { value: Color::WHITE, alpha: true, style: ColorWellStyle::Expanded }),
            )),
            hstack().spacing(4.0).child((
                hstack().width(110.0).child(octara_native::search_field(query).placeholder("Search").test_id("search")),
                form(DatePickerProps { spec: DatePickerSpec::new(1_700_000_000), style: DatePickerStyle::Textual }),
            )),
        ))
    }

    fn form<P: ControlProps>(props: P) -> El {
        typed_native_view(P::KIND, TypedNativeProps::new(props, None)).width(110.0).height(32.0)
    }

    fn verify_forms(content: &NSView) {
        let popup = find_view::<NSPopUpButton>(content).expect("system popup button");
        assert_eq!(popup.titleOfSelectedItem().unwrap().to_string(), "Two");
        popup.menu().unwrap().performActionForItemAtIndex(0);
        let stepper = find_view::<NSStepper>(content).expect("system stepper");
        assert_eq!(stepper.doubleValue(), 4.0);
        assert_eq!(stepper.increment(), 2.0);
        assert!(stepper.valueWraps());
        stepper.setDoubleValue(6.0);
        // SAFETY: The native factory binds this NSStepper to its retained action target.
        assert!(unsafe { stepper.sendAction_to(stepper.action(), stepper.target().as_deref()) });
        let color = find_view::<NSColorWell>(content).expect("system color well");
        assert_eq!(color.colorWellStyle(), NSColorWellStyle::Expanded);
        assert!(color.supportsAlpha());
        let search = find_view::<NSSearchField>(content).expect("system search field");
        assert_eq!(search.stringValue().to_string(), "Query");
        let date = find_view::<NSDatePicker>(content).expect("system date picker");
        assert_eq!(date.datePickerStyle(), NSDatePickerStyle::TextField);
        assert_eq!(date.dateValue().timeIntervalSince1970(), 1_700_000_000.0);
    }

    fn find_view<T: DowncastTarget>(view: &NSView) -> Option<Retained<T>> {
        view.subviews().iter().find_map(|child| match child.downcast::<T>() {
            Ok(view) => Some(view),
            Err(child) => find_view(&child),
        })
    }

    fn find_switch(view: &NSView) -> Option<Retained<NSSwitch>> {
        view.subviews().iter().find_map(|child| match child.downcast::<NSSwitch>() {
            Ok(switch) => Some(switch),
            Err(child) => find_switch(&child),
        })
    }

    fn focused_text(view: &NSView) -> Option<String> {
        view.subviews().iter().find_map(|child| {
            if let Ok(field) = child.clone().downcast::<NSTextField>()
                && let Some(editor) = field.currentEditor()
            {
                return Some(editor.string().to_string());
            }
            focused_text(&child)
        })
    }

    fn mask_width(switch: &NSSwitch) -> Option<f64> {
        // SAFETY: The fixture uses an AppKit control on its owning main thread.
        let parent = unsafe { switch.superview()? };
        let mask = parent.layer()?.mask()?.downcast::<CAShapeLayer>().ok()?;
        let path = mask.path()?;
        Some(CGPath::bounding_box(Some(&path)).size.width)
    }

    fn click(switch: &NSSwitch) {
        // SAFETY: The native factory installed this live control's action target.
        unsafe { switch.performClick(None) };
    }
}
