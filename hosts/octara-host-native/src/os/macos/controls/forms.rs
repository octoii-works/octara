use super::{button, field, overlay_parent, place_view};
use crate::os::apple_controls::{Actions, Apply, Control, Kind, intrinsic_size, register as register_control};
use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAccessibility, NSColor, NSColorSpace, NSColorWell, NSColorWellStyle, NSControl, NSControlTextEditingDelegate, NSDatePicker,
    NSDatePickerElementFlags, NSDatePickerStyle, NSPopUpButton, NSSearchField, NSSearchFieldDelegate, NSStepper, NSTextFieldDelegate,
    NSView,
};
use objc2_foundation::{NSDate, NSNotification, NSRect, NSString};
use octara::module::{
    HostSurface, HostSurfaceKind, ModuleError, NativeControlCommon, NativePlacement, NativeViewEmitter, NativeViewRegistry, PropsDiff,
};
use octara::native_controls::{
    ColorWellProps, ColorWellStyle, DatePickerProps, NativeControlEvent, PopupButtonProps, SearchFieldProps, StepperProps,
};
use octara::{Color, DatePickerMode, DatePickerStyle, Size};

pub(super) fn register(registry: &mut NativeViewRegistry) -> Result<(), ModuleError> {
    register_control::<Popup, PopupButtonProps>(registry)?;
    register_control::<Form, SearchFieldProps>(registry)?;
    register_control::<Form, ColorWellProps>(registry)?;
    register_control::<Form, DatePickerProps>(registry)?;
    register_control::<Form, StepperProps>(registry)
}

struct Popup(Retained<NSPopUpButton>);

impl Control for Popup {
    const SURFACE: HostSurfaceKind = HostSurfaceKind::MacOs;
    type Parent = NSView;
    type Target = Retained<button::Target>;

    fn parent(surface: HostSurface<'_>) -> Option<&NSView> {
        overlay_parent(surface)
    }

    fn new(main: MainThreadMarker, _: Kind) -> Self {
        Self(NSPopUpButton::initWithFrame_pullsDown(main.alloc(), NSRect::ZERO, false))
    }

    fn mount(&self, main: MainThreadMarker, parent: &NSView, emitter: NativeViewEmitter) -> Option<Self::Target> {
        self.0.setHidden(true);
        parent.addSubview(&self.0);
        Some(button::Target::menu_target(main, emitter))
    }

    fn place(&self, placement: &NativePlacement, _: Option<&Self::Target>) {
        place_view(&self.0, placement);
    }

    fn unmount(&self, target: Option<&Self::Target>) {
        if let Some(target) = target {
            target.retire_menu();
        }
        if let Some(menu) = self.0.menu() {
            menu.cancelTracking();
        }
        self.0.setMenu(None);
        self.0.setEnabled(false);
        self.0.removeFromSuperview();
    }

    fn measure(&self) -> Option<Size> {
        intrinsic_size(self.0.intrinsicContentSize())
    }
}

impl Apply<PopupButtonProps> for Popup {
    fn kind(_: &PopupButtonProps) -> Kind {
        Kind::PopupButton
    }

    fn apply(&self, diff: PropsDiff<'_, PopupButtonProps>, common: &NativeControlCommon, target: Option<&Self::Target>) {
        let props = diff.new();
        let enabled = !common.disabled && !props.menu.items.is_empty();
        self.0.setEnabled(enabled);
        if let Some(target) = target
            && let Some(menu) = target.popup_menu(props.selection_menu(), enabled)
        {
            self.0.setMenu(Some(&menu));
        }
        let title = NSString::from_str(props.selected_label().unwrap_or(&props.menu.name));
        let selection = props.selected.as_deref().and_then(|id| {
            let menu = self.0.menu()?;
            let id = NSString::from_str(id);
            menu.itemArray()
                .iter()
                .find(|item| item.representedObject().and_then(|value| value.downcast::<NSString>().ok()).as_deref() == Some(&*id))
        });
        if let Some(selection) = selection {
            self.0.selectItem(Some(&selection));
        } else {
            self.0.setTitle(&title);
        }
        self.0.setAccessibilityLabel(Some(&title));
    }
}

enum Form {
    Search(Retained<NSSearchField>),
    Color(Retained<NSColorWell>),
    Date(Retained<NSDatePicker>),
    Stepper(Retained<NSStepper>),
}

impl Form {
    fn control(&self) -> &NSControl {
        match self {
            Self::Search(view) => view,
            Self::Color(view) => view,
            Self::Date(view) => view,
            Self::Stepper(view) => view,
        }
    }

    fn action(&self) -> Sel {
        match self {
            Self::Search(_) => sel!(octaraSearchSubmit:),
            Self::Color(_) => sel!(octaraColorChange:),
            Self::Date(_) => sel!(octaraDateChange:),
            Self::Stepper(_) => sel!(octaraStepChange:),
        }
    }
}

impl Control for Form {
    const SURFACE: HostSurfaceKind = HostSurfaceKind::MacOs;
    type Parent = NSView;
    type Target = Retained<Target>;

    fn parent(surface: HostSurface<'_>) -> Option<&NSView> {
        overlay_parent(surface)
    }

    fn new(main: MainThreadMarker, kind: Kind) -> Self {
        match kind {
            Kind::SearchField => {
                let view = NSSearchField::new(main);
                view.setSendsWholeSearchString(true);
                Self::Search(view)
            }
            Kind::ColorWell => Self::Color(NSColorWell::new(main)),
            Kind::DatePicker => Self::Date(NSDatePicker::new(main)),
            Kind::Stepper => Self::Stepper(NSStepper::new(main)),
            _ => unreachable!("form control registered with its own props"),
        }
    }

    fn mount(&self, main: MainThreadMarker, parent: &NSView, emitter: NativeViewEmitter) -> Option<Self::Target> {
        let control = self.control();
        control.setHidden(true);
        // SAFETY: The action selector matches the control and the mount retains the target.
        let target: Retained<Target> = unsafe {
            let target: Retained<Target> = msg_send![super(main.alloc::<Target>().set_ivars(Actions::new(emitter))), init];
            control.setTarget(Some(&target));
            control.setAction(Some(self.action()));
            target
        };
        if let Self::Search(search) = self {
            // SAFETY: The mounted target implements NSTextFieldDelegate for this field.
            unsafe { search.setDelegate(Some(ProtocolObject::from_ref(&*target))) };
        }
        parent.addSubview(control);
        Some(target)
    }

    fn place(&self, placement: &NativePlacement, _: Option<&Self::Target>) {
        place_view(self.control(), placement);
    }

    fn unmount(&self, target: Option<&Self::Target>) {
        if let Some(target) = target {
            target.ivars().retire();
        }
        let control = self.control();
        // SAFETY: Clear AppKit's weak targets before dropping the mount's strong reference.
        unsafe {
            control.setTarget(None);
            control.setAction(None);
            if let Self::Search(search) = self {
                search.setDelegate(None);
            }
        }
        if let Self::Search(search) = self {
            search.abortEditing();
            search.setStringValue(&NSString::new());
        }
        if let Self::Color(color) = self {
            color.deactivate();
        }
        control.setEnabled(false);
        control.setHidden(true);
        control.removeFromSuperview();
    }

    fn measure(&self) -> Option<Size> {
        intrinsic_size(self.control().intrinsicContentSize())
    }

    fn text_input_focused(&self) -> Option<bool> {
        let Self::Search(search) = self else { return None };
        Some(search.currentEditor().is_some())
    }

    fn focus_requested(&self, target: Option<&Self::Target>) -> bool {
        target.is_some_and(|target| target.ivars().focus_requested.replace(false))
    }

    fn set_focus(&self, focused: bool) -> bool {
        let Self::Search(search) = self else { return false };
        let Some(window) = search.window() else { return false };
        if focused { window.makeFirstResponder(Some(search)) } else { search.currentEditor().is_none() || window.makeFirstResponder(None) }
    }
}

impl Apply<SearchFieldProps> for Form {
    fn kind(_: &SearchFieldProps) -> Kind {
        Kind::SearchField
    }

    fn apply(&self, diff: PropsDiff<'_, SearchFieldProps>, common: &NativeControlCommon, target: Option<&Self::Target>) {
        let Self::Search(view) = self else { unreachable!() };
        let props = diff.new();
        field::set_value(view, &props.value);
        view.setPlaceholderString(props.placeholder.as_deref().map(NSString::from_str).as_deref());
        view.setEnabled(!common.disabled);
        if let Some(target) = target
            && (common.disabled || diff.old().is_none_or(|old| old.focus_request != props.focus_request))
        {
            let requested = !common.disabled && props.focus_request != 0;
            target.ivars().focus_requested.set(requested && (view.isHidden() || !self.set_focus(true)));
        }
    }
}

impl Apply<ColorWellProps> for Form {
    fn kind(_: &ColorWellProps) -> Kind {
        Kind::ColorWell
    }

    fn apply(&self, diff: PropsDiff<'_, ColorWellProps>, common: &NativeControlCommon, _: Option<&Self::Target>) {
        let Self::Color(view) = self else { unreachable!() };
        let props = diff.new();
        let [r, g, b, a] = props.value.components.map(f64::from);
        view.setColor(&NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, if props.alpha { a } else { 1.0 }));
        view.setSupportsAlpha(props.alpha);
        view.setColorWellStyle(match props.style {
            ColorWellStyle::Minimal => NSColorWellStyle::Minimal,
            ColorWellStyle::Expanded => NSColorWellStyle::Expanded,
        });
        view.setEnabled(!common.disabled);
    }
}

impl Apply<DatePickerProps> for Form {
    fn kind(_: &DatePickerProps) -> Kind {
        Kind::DatePicker
    }

    fn apply(&self, diff: PropsDiff<'_, DatePickerProps>, common: &NativeControlCommon, _: Option<&Self::Target>) {
        let Self::Date(view) = self else { unreachable!() };
        let props = diff.new();
        view.setDatePickerStyle(match props.style {
            DatePickerStyle::Graphical => NSDatePickerStyle::ClockAndCalendar,
            DatePickerStyle::Textual => NSDatePickerStyle::TextField,
            _ => NSDatePickerStyle::TextFieldAndStepper,
        });
        let date = NSDatePickerElementFlags::YearMonthDay;
        let time = NSDatePickerElementFlags::HourMinute;
        view.setDatePickerElements(match props.spec.mode {
            DatePickerMode::Date => date,
            DatePickerMode::Time => time,
            DatePickerMode::DateAndTime => date | time,
        });
        let date = |value: i64| NSDate::dateWithTimeIntervalSince1970(value as f64);
        view.setMinDate(props.spec.minimum.map(date).as_deref());
        view.setMaxDate(props.spec.maximum.map(date).as_deref());
        view.setDateValue(&date(props.spec.value));
        view.setEnabled(!common.disabled);
    }
}

impl Apply<StepperProps> for Form {
    fn kind(_: &StepperProps) -> Kind {
        Kind::Stepper
    }

    fn apply(&self, diff: PropsDiff<'_, StepperProps>, common: &NativeControlCommon, _: Option<&Self::Target>) {
        let Self::Stepper(view) = self else { unreachable!() };
        let props = diff.new().normalized();
        if props.min > view.maxValue() {
            view.setMaxValue(props.max);
        }
        view.setMinValue(props.min);
        view.setMaxValue(props.max);
        view.setIncrement(props.step);
        view.setValueWraps(props.wraps);
        view.setDoubleValue(props.value);
        view.setEnabled(!common.disabled);
    }
}

define_class!(
    // SAFETY: Control and search delegate callbacks run on AppKit's main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OctaraAppKitFormControlTarget"]
    #[ivars = Actions]
    struct Target;

    // SAFETY: The superclass implements the standard object protocol.
    unsafe impl NSObjectProtocol for Target {}

    // SAFETY: These callbacks match the AppKit text field delegate selectors.
    unsafe impl NSControlTextEditingDelegate for Target {
        #[unsafe(method(controlTextDidEndEditing:))]
        fn editing_ended(&self, _: &NSNotification) {
            self.ivars().emit(NativeControlEvent::FocusChanged(false));
        }

        #[unsafe(method(controlTextDidChange:))]
        fn text_changed(&self, event: &NSNotification) {
            if let Some(search) = event.object().and_then(|object| object.downcast::<NSSearchField>().ok()) {
                let text = search.currentEditor().map_or_else(|| search.stringValue(), |editor| editor.string());
                self.ivars().emit(NativeControlEvent::TextChanged(text.to_string()));
            }
        }
    }

    unsafe impl NSTextFieldDelegate for Target {}
    unsafe impl NSSearchFieldDelegate for Target {}

    impl Target {
        #[unsafe(method(octaraSearchSubmit:))]
        fn search(&self, view: &NSSearchField) {
            let text = view.stringValue();
            self.ivars().emit(NativeControlEvent::TextChanged(text.to_string()));
            self.ivars().emit(NativeControlEvent::Submit);
        }

        #[unsafe(method(octaraColorChange:))]
        fn color(&self, view: &NSColorWell) {
            if let Some(color) = view.color().colorUsingColorSpace(&NSColorSpace::sRGBColorSpace()) {
                self.ivars().emit(NativeControlEvent::ColorChanged(Color::new([
                    color.redComponent() as f32, color.greenComponent() as f32, color.blueComponent() as f32, color.alphaComponent() as f32,
                ])));
            }
        }

        #[unsafe(method(octaraDateChange:))]
        fn date(&self, view: &NSDatePicker) {
            self.ivars().emit(NativeControlEvent::DateChanged(view.dateValue().timeIntervalSince1970().round() as i64));
        }

        #[unsafe(method(octaraStepChange:))]
        fn step(&self, view: &NSStepper) {
            self.ivars().emit(NativeControlEvent::StepperChanged(view.doubleValue()));
        }
    }
);
