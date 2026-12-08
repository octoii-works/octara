use super::{button, overlay_parent, place_view};
use crate::os::apple_controls::{Actions, Apply, Control, Kind, intrinsic_size, register as register_control};
use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_foundation::{NSDate, NSString};
use objc2_ui_kit::{
    UIBarPositioningDelegate, UIColor, UIColorWell, UIControl, UIControlEvents, UIDatePicker, UIDatePickerMode, UIDatePickerStyle,
    UISearchBar, UISearchBarDelegate, UISearchBarStyle, UIStepper, UIView,
};
use octara::module::{
    HostSurface, HostSurfaceKind, ModuleError, NativeControlCommon, NativePlacement, NativeViewEmitter, NativeViewRegistry, PropsDiff,
};
use octara::native_controls::{ColorWellProps, DatePickerProps, NativeControlEvent, PopupButtonProps, SearchFieldProps, StepperProps};
use octara::{Color, DatePickerMode, DatePickerStyle, Size};

pub(super) fn register(registry: &mut NativeViewRegistry) -> Result<(), ModuleError> {
    register_control::<button::Button, PopupButtonProps>(registry)?;
    register_control::<Form, SearchFieldProps>(registry)?;
    register_control::<Form, ColorWellProps>(registry)?;
    register_control::<Form, DatePickerProps>(registry)?;
    register_control::<Form, StepperProps>(registry)
}

enum Form {
    Search(Retained<UISearchBar>),
    Color(Retained<UIColorWell>),
    Date(Retained<UIDatePicker>),
    Stepper(Retained<UIStepper>),
}

impl Form {
    fn view(&self) -> &UIView {
        match self {
            Self::Search(view) => view,
            Self::Color(view) => view,
            Self::Date(view) => view,
            Self::Stepper(view) => view,
        }
    }

    fn action(&self) -> Option<(&UIControl, Sel)> {
        Some(match self {
            Self::Search(_) => return None,
            Self::Color(view) => (view, sel!(octaraColorChange:)),
            Self::Date(view) => (view, sel!(octaraDateChange:)),
            Self::Stepper(view) => (view, sel!(octaraStepChange:)),
        })
    }
}

impl Control for Form {
    const SURFACE: HostSurfaceKind = HostSurfaceKind::Ios;
    type Parent = UIView;
    type Target = Retained<Target>;

    fn parent(surface: HostSurface<'_>) -> Option<&UIView> {
        overlay_parent(surface)
    }

    fn new(main: MainThreadMarker, kind: Kind) -> Self {
        match kind {
            Kind::SearchField => {
                let search = UISearchBar::new(main);
                search.setSearchBarStyle(UISearchBarStyle::Minimal);
                Self::Search(search)
            }
            Kind::ColorWell => Self::Color(UIColorWell::new(main)),
            Kind::DatePicker => Self::Date(UIDatePicker::new(main)),
            Kind::Stepper => Self::Stepper(UIStepper::new(main)),
            _ => unreachable!("form control registered with its own props"),
        }
    }

    fn mount(&self, main: MainThreadMarker, parent: &UIView, emitter: NativeViewEmitter) -> Option<Self::Target> {
        let view = self.view();
        view.setHidden(true);
        // SAFETY: These selectors match the value-changed sender and the mount retains its target.
        let target: Retained<Target> = unsafe {
            let target: Retained<Target> = msg_send![super(main.alloc::<Target>().set_ivars(Actions::new(emitter))), init];
            if let Some((control, action)) = self.action() {
                control.addTarget_action_forControlEvents(Some(&target), action, UIControlEvents::ValueChanged);
            }
            target
        };
        if let Self::Search(search) = self {
            search.setDelegate(Some(ProtocolObject::from_ref(&*target)));
        }
        parent.addSubview(view);
        Some(target)
    }

    fn place(&self, placement: &NativePlacement, _: Option<&Self::Target>) {
        place_view(self.view(), placement);
    }

    fn unmount(&self, target: Option<&Self::Target>) {
        if let Some(target) = target {
            target.ivars().retire();
            if let Some((control, action)) = self.action() {
                // SAFETY: Remove only the target/action installed for this mount.
                unsafe { control.removeTarget_action_forControlEvents(Some(target), Some(action), UIControlEvents::ValueChanged) };
            }
        }
        if let Self::Search(search) = self {
            search.setDelegate(None);
            search.searchTextField().resignFirstResponder();
            search.setText(None);
        }
        self.view().setHidden(true);
        self.view().removeFromSuperview();
    }

    fn measure(&self) -> Option<Size> {
        intrinsic_size(self.view().intrinsicContentSize())
    }

    fn text_input_focused(&self) -> Option<bool> {
        let Self::Search(search) = self else { return None };
        Some(search.searchTextField().isFirstResponder())
    }

    fn focus_requested(&self, target: Option<&Self::Target>) -> bool {
        target.is_some_and(|target| target.ivars().focus_requested.replace(false))
    }

    fn set_focus(&self, focused: bool) -> bool {
        let Self::Search(search) = self else { return false };
        let field = search.searchTextField();
        if focused { field.becomeFirstResponder() } else { field.resignFirstResponder() }
    }
}

impl Apply<SearchFieldProps> for Form {
    fn kind(_: &SearchFieldProps) -> Kind {
        Kind::SearchField
    }

    fn apply(&self, diff: PropsDiff<'_, SearchFieldProps>, common: &NativeControlCommon, target: Option<&Self::Target>) {
        let Self::Search(view) = self else { unreachable!() };
        let props = diff.new();
        let value = NSString::from_str(&props.value);
        if view.text().as_deref() != Some(&*value) {
            view.setText(Some(&value));
        }
        view.setPlaceholder(props.placeholder.as_deref().map(NSString::from_str).as_deref());
        view.searchTextField().setEnabled(!common.disabled);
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
        view.setSelectedColor(Some(&UIColor::colorWithRed_green_blue_alpha(r, g, b, if props.alpha { a } else { 1.0 })));
        view.setSupportsAlpha(props.alpha);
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
        view.setDatePickerMode(match props.spec.mode {
            DatePickerMode::Date => UIDatePickerMode::Date,
            DatePickerMode::Time => UIDatePickerMode::Time,
            DatePickerMode::DateAndTime => UIDatePickerMode::DateAndTime,
        });
        view.setPreferredDatePickerStyle(match props.style {
            DatePickerStyle::Compact => UIDatePickerStyle::Compact,
            DatePickerStyle::Graphical if props.spec.mode != DatePickerMode::Time => UIDatePickerStyle::Inline,
            DatePickerStyle::Textual => UIDatePickerStyle::Compact,
            _ => UIDatePickerStyle::Wheels,
        });
        let date = |value: i64| NSDate::dateWithTimeIntervalSince1970(value as f64);
        view.setMinimumDate(props.spec.minimum.map(date).as_deref());
        view.setMaximumDate(props.spec.maximum.map(date).as_deref());
        view.setDate(&date(props.spec.value));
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
        if props.min > view.maximumValue() {
            view.setMaximumValue(props.max);
        }
        view.setMinimumValue(props.min);
        view.setMaximumValue(props.max);
        view.setStepValue(props.step);
        view.setWraps(props.wraps);
        view.setValue(props.value);
        view.setEnabled(!common.disabled);
    }
}

define_class!(
    // SAFETY: Control and search delegate callbacks run on UIKit's main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OctaraUIKitFormControlTarget"]
    #[ivars = Actions]
    struct Target;

    unsafe impl NSObjectProtocol for Target {}
    unsafe impl UIBarPositioningDelegate for Target {}

    // SAFETY: These callbacks match UIKit's UISearchBarDelegate protocol.
    unsafe impl UISearchBarDelegate for Target {
        #[unsafe(method(searchBarTextDidEndEditing:))]
        fn editing_ended(&self, _: &UISearchBar) {
            self.ivars().emit(NativeControlEvent::FocusChanged(false));
        }

        #[unsafe(method(searchBar:textDidChange:))]
        fn search_changed(&self, _: &UISearchBar, text: &NSString) {
            self.ivars().emit(NativeControlEvent::TextChanged(text.to_string()));
        }

        #[unsafe(method(searchBarSearchButtonClicked:))]
        fn submit(&self, _: &UISearchBar) {
            self.ivars().emit(NativeControlEvent::Submit);
        }
    }

    impl Target {
        #[unsafe(method(octaraColorChange:))]
        fn color(&self, view: &UIColorWell) {
            let Some(color) = view.selectedColor() else { return };
            let (mut red, mut green, mut blue, mut alpha) = (0.0, 0.0, 0.0, 0.0);
            // SAFETY: UIKit writes CGFloat components to the four live pointers.
            if unsafe { color.getRed_green_blue_alpha(&mut red, &mut green, &mut blue, &mut alpha) } {
                self.ivars().emit(NativeControlEvent::ColorChanged(Color::new([red as f32, green as f32, blue as f32, alpha as f32])));
            }
        }

        #[unsafe(method(octaraDateChange:))]
        fn date(&self, view: &UIDatePicker) {
            self.ivars().emit(NativeControlEvent::DateChanged(view.date().timeIntervalSince1970().round() as i64));
        }

        #[unsafe(method(octaraStepChange:))]
        fn step(&self, view: &UIStepper) {
            self.ivars().emit(NativeControlEvent::StepperChanged(view.value()));
        }
    }
);
