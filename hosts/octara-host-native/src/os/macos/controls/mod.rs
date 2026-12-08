//! AppKit factories for Octara's built-in controls.

use super::super::apple_controls::Apply;
use octara::module::{NativeControlCommon, PropsDiff};
use octara::native_controls::{
    CheckboxProps, NativeControlEvent, ProgressProps, RadioProps, SegmentedProps, SliderProps, SpinnerProps, SwitchProps,
};

mod button;
mod extra_controls;
mod field;
mod forms;
mod group;
mod list;
mod text_area;
mod titlebar_accessory;
mod tooltip;

use crate::os::apple_controls::{Actions, Control, Kind, SliderRange, frame, intrinsic_size, progress_value, register, selected_segment};
use objc2::rc::Retained;
use objc2::runtime::{NSObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSButton, NSControl, NSControlStateValueMixed, NSControlStateValueOff, NSControlStateValueOn, NSProgressIndicator,
    NSProgressIndicatorStyle, NSSegmentSwitchTracking, NSSegmentedControl, NSSlider, NSSwitch, NSView,
};
use objc2_foundation::{NSPoint, NSRect, NSString};
use octara::module::{HostSurface, ModuleError, NativePlacement, NativeViewEmitter, NativeViewRegistry, RawNativeSurface};
use octara_core::model::{interaction::state::Checked, scene::geometry::Size, surface::host::capabilities::HostSurfaceKind};
use std::cell::Cell;

pub(super) fn register_switch(registry: &mut NativeViewRegistry) -> Result<(), ModuleError> {
    register::<Widget, SwitchProps>(registry)
}

pub(super) fn register_controls(registry: &mut NativeViewRegistry) -> Result<(), ModuleError> {
    register_switch(registry)?;
    forms::register(registry)?;
    registry.register::<list::List>()?;
    registry.register::<text_area::Area>()?;
    registry.register::<tooltip::Tooltip>()?;
    registry.register::<titlebar_accessory::Accessory>()?;
    register::<Widget, SliderProps>(registry)?;
    register::<Widget, SegmentedProps>(registry)?;
    register::<Widget, SpinnerProps>(registry)?;
    register::<Widget, ProgressProps>(registry)?;
    registry.register::<group::Group>()?;
    register::<Widget, octara::native_controls::GaugeProps>(registry)?;
    register::<Widget, CheckboxProps>(registry)?;
    register::<Widget, RadioProps>(registry)?;
    register::<button::Button, octara::native_controls::NativeButtonSpec>(registry)?;
    register::<field::Field, octara::native_controls::NativeTextFieldSpec>(registry)
}

enum Widget {
    Switch(Retained<NSSwitch>),
    Slider(Retained<NSSlider>),
    Segmented(Retained<NSSegmentedControl>),
    Spinner(Indicator),
    Progress(Indicator),
    Checkbox(Retained<NSButton>),
    Radio(Retained<NSButton>),
}

impl Widget {
    fn view(&self) -> &NSView {
        match self {
            Self::Switch(view) => view,
            Self::Slider(view) => view,
            Self::Segmented(view) => view,
            Self::Spinner(indicator) | Self::Progress(indicator) => &indicator.view,
            Self::Checkbox(view) | Self::Radio(view) => view,
        }
    }

    fn action(&self) -> Option<(&NSControl, Sel)> {
        Some(match self {
            Self::Switch(view) => (view, sel!(octaraSwitchChanged:)),
            Self::Slider(view) => (view, sel!(octaraSliderChanged:)),
            Self::Segmented(view) => (view, sel!(octaraSegmentChanged:)),
            Self::Checkbox(view) => (view, sel!(octaraCheckboxChanged:)),
            Self::Radio(view) => (view, sel!(octaraRadioChanged:)),
            Self::Spinner(_) | Self::Progress(_) => return None,
        })
    }

    fn sync_animation(&self) {
        if let Self::Spinner(indicator) | Self::Progress(indicator) = self {
            indicator.sync_animation();
        }
    }
}

impl Control for Widget {
    const SURFACE: HostSurfaceKind = HostSurfaceKind::MacOs;
    type Parent = NSView;
    type Target = Retained<Target>;

    fn parent(surface: HostSurface<'_>) -> Option<&NSView> {
        overlay_parent(surface)
    }

    fn new(main: MainThreadMarker, kind: Kind) -> Self {
        match kind {
            Kind::Switch => Self::Switch(NSSwitch::new(main)),
            Kind::Slider => {
                let slider = NSSlider::new(main);
                slider.setContinuous(true);
                Self::Slider(slider)
            }
            Kind::Segmented => {
                let control = NSSegmentedControl::new(main);
                control.setTrackingMode(NSSegmentSwitchTracking::SelectOne);
                Self::Segmented(control)
            }
            Kind::Spinner => Self::Spinner(Indicator::new(main, NSProgressIndicatorStyle::Spinning)),
            Kind::Progress => Self::Progress(Indicator::new(main, NSProgressIndicatorStyle::Bar)),
            Kind::Checkbox => {
                // SAFETY: The mount installs the target and action once the button is initialized.
                Self::Checkbox(unsafe { NSButton::checkboxWithTitle_target_action(&NSString::new(), None, None, main) })
            }
            Kind::Radio => {
                // SAFETY: The mount installs the target and action once the button is initialized.
                Self::Radio(unsafe { NSButton::radioButtonWithTitle_target_action(&NSString::new(), None, None, main) })
            }
            _ => unreachable!("structured controls have their own factories"),
        }
    }

    fn mount(&self, main: MainThreadMarker, parent: &NSView, emitter: NativeViewEmitter) -> Option<Self::Target> {
        let view = self.view();
        view.setHidden(true);
        let target = self.action().map(|(control, action)| {
            // SAFETY: The fresh target owns this mount's emitter, and the selector matches the control's sender type.
            unsafe {
                let target: Retained<Target> = msg_send![super(main.alloc::<Target>().set_ivars(Actions::new(emitter))), init];
                control.setTarget(Some(&target));
                control.setAction(Some(action));
                target
            }
        });
        parent.addSubview(view);
        target
    }

    fn place(&self, placement: &NativePlacement, _: Option<&Self::Target>) {
        place_view(self.view(), placement);
        self.sync_animation();
    }

    fn unmount(&self, target: Option<&Self::Target>) {
        if let Some(target) = target {
            target.ivars().retire();
        }
        if let Some((control, _)) = self.action() {
            // SAFETY: Clear the action and target installed by this mount.
            unsafe {
                control.setAction(None);
                control.setTarget(None);
            }
            control.setEnabled(false);
        }
        self.view().setHidden(true);
        self.sync_animation();
        self.view().removeFromSuperview();
    }

    fn measure(&self) -> Option<Size> {
        intrinsic_size(self.view().intrinsicContentSize()).or_else(|| intrinsic_size(self.view().fittingSize()))
    }
}

fn overlay_parent(surface: HostSurface<'_>) -> Option<&NSView> {
    let RawNativeSurface::AppKit { overlay_view: ns_view, .. } = surface.raw_native()? else { return None };
    // SAFETY: The host lends its live overlay slot on the AppKit thread.
    Some(unsafe { ns_view.cast().as_ref() })
}

fn place_view(view: &NSView, placement: &NativePlacement) -> bool {
    // SAFETY: The view hierarchy is accessed on AppKit's main thread.
    let parent = unsafe { view.superview() };
    let frame = parent.and_then(|parent| frame(parent.bounds(), placement.rect, parent.isFlipped()));
    if let Some(frame) = frame {
        view.setFrame(frame);
        view.setAlphaValue(f64::from(placement.opacity));
    }
    let visible = placement.visible && frame.is_some();
    view.setHidden(!visible);
    visible
}

define_class!(
    // SAFETY: AppKit initializes and invokes this NSObject target on the main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OctaraAppKitControlTarget"]
    #[ivars = Actions]
    struct Target;

    impl Target {
        #[unsafe(method(octaraSwitchChanged:))]
        fn switch_changed(&self, sender: &NSSwitch) {
            if self.accepts(sender) {
                self.ivars().emit(NativeControlEvent::Switch(sender.state() == NSControlStateValueOn));
            }
        }

        #[unsafe(method(octaraSliderChanged:))]
        fn slider_changed(&self, sender: &NSSlider) {
            if self.accepts(sender)
                && let Some(range) = self.ivars().slider.get()
            {
                let value = range.normalize(sender.doubleValue() as f32);
                set_slider_value(sender, value);
                self.ivars().emit(NativeControlEvent::Slider(value));
            }
        }

        #[unsafe(method(octaraSegmentChanged:))]
        fn segment_changed(&self, sender: &NSSegmentedControl) {
            let selected = sender.selectedSegment();
            if self.accepts(sender) && (0..sender.segmentCount()).contains(&selected) {
                self.ivars().emit(NativeControlEvent::Segmented(selected as usize));
            }
        }

        #[unsafe(method(octaraCheckboxChanged:))]
        fn checkbox_changed(&self, sender: &NSButton) {
            if self.accepts(sender) {
                // A mixed value is authored state. A user activation moves it to checked.
                let checked = sender.allowsMixedState() || sender.state() == NSControlStateValueOn;
                sender.setAllowsMixedState(false);
                sender.setState(boolean_state(checked));
                self.ivars().emit(NativeControlEvent::Checkbox(Checked::from(checked)));
            }
        }

        #[unsafe(method(octaraRadioChanged:))]
        fn radio_changed(&self, sender: &NSButton) {
            if self.accepts(sender) {
                self.ivars().emit(NativeControlEvent::Radio);
            }
        }
    }
);

impl Target {
    fn accepts(&self, sender: &NSControl) -> bool {
        self.ivars().active() && sender.isEnabled() && !sender.isHidden()
    }
}

fn boolean_state(checked: bool) -> isize {
    if checked { NSControlStateValueOn } else { NSControlStateValueOff }
}

fn set_slider(view: &NSSlider, range: SliderRange, value: f32) {
    let minimum = f64::from(range.minimum);
    let maximum = f64::from(range.maximum);
    if minimum > view.maxValue() {
        view.setMaxValue(maximum);
        view.setMinValue(minimum);
    } else {
        if minimum != view.minValue() {
            view.setMinValue(minimum);
        }
        if maximum != view.maxValue() {
            view.setMaxValue(maximum);
        }
    }
    set_slider_value(view, range.normalize(value));
}

fn set_slider_value(view: &NSSlider, value: f32) {
    if f64::from(value) != view.doubleValue() {
        view.setDoubleValue(f64::from(value));
    }
}

fn set_segments(view: &NSSegmentedControl, labels: &[String], selected: Option<usize>) {
    let count = labels.len() as isize;
    if view.segmentCount() != count {
        view.setSegmentCount(count);
    }
    for (index, label) in labels.iter().enumerate() {
        let label = NSString::from_str(label);
        if view.labelForSegment(index as isize).as_deref() != Some(&*label) {
            view.setLabel_forSegment(&label, index as isize);
        }
    }
    let selected = selected_segment(selected, labels.len());
    let previous = view.selectedSegment();
    if selected >= 0 && selected != previous {
        view.setSelectedSegment(selected);
    } else if selected < 0 && (0..count).contains(&previous) {
        view.setSelected_forSegment(false, previous);
    }
}

define_class!(
    // SAFETY: AppKit owns the progress indicator and its hit testing on the main thread.
    #[unsafe(super(NSProgressIndicator, NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "OctaraPassiveProgressIndicator"]
    struct PassiveIndicator;

    impl PassiveIndicator {
        #[unsafe(method_id(hitTest:))]
        fn hit_test(&self, _: NSPoint) -> Option<Retained<NSView>> { None }
    }
);

struct Indicator {
    view: Retained<PassiveIndicator>,
    wanted: Cell<bool>,
    animating: Cell<bool>,
}

impl Indicator {
    fn new(main: MainThreadMarker, style: NSProgressIndicatorStyle) -> Self {
        // SAFETY: The allocated subclass completes NSView's designated initializer on the main thread.
        let view: Retained<PassiveIndicator> =
            unsafe { msg_send![super(main.alloc::<PassiveIndicator>().set_ivars(())), initWithFrame: NSRect::ZERO] };
        view.setStyle(style);
        view.setIndeterminate(style == NSProgressIndicatorStyle::Spinning);
        view.setMinValue(0.0);
        view.setMaxValue(1.0);
        view.setDisplayedWhenStopped(style == NSProgressIndicatorStyle::Bar);
        Self { view, wanted: Cell::new(false), animating: Cell::new(false) }
    }

    fn set_progress(&self, value: Option<f32>) {
        let indeterminate = value.is_none();
        if self.view.isIndeterminate() != indeterminate {
            self.wanted.set(false);
            self.sync_animation();
            self.view.setIndeterminate(indeterminate);
        }
        if let Some(value) = value {
            self.view.setDoubleValue(f64::from(value));
        }
        self.wanted.set(indeterminate);
        self.sync_animation();
    }

    fn sync_animation(&self) {
        let animate = self.wanted.get() && !self.view.isHidden();
        if self.animating.replace(animate) != animate {
            // SAFETY: These actions run on the main thread and accept no sender.
            unsafe {
                if animate {
                    self.view.startAnimation(None);
                } else {
                    self.view.stopAnimation(None);
                }
            }
        }
    }
}

impl Apply<SwitchProps> for Widget {
    fn kind(_: &SwitchProps) -> Kind {
        Kind::Switch
    }

    fn apply(&self, diff: PropsDiff<'_, SwitchProps>, common: &NativeControlCommon, _: Option<&Self::Target>) {
        let Self::Switch(view) = self else { return };
        let checked = diff.new().checked;
        let enabled = !common.disabled;
        let state = boolean_state(checked);
        if diff.changed(SwitchProps::CHECKED) && view.state() != state {
            view.setState(state);
        }
        view.setEnabled(enabled);
    }
}

impl Apply<SliderProps> for Widget {
    fn kind(_: &SliderProps) -> Kind {
        Kind::Slider
    }

    fn apply(&self, diff: PropsDiff<'_, SliderProps>, common: &NativeControlCommon, target: Option<&Self::Target>) {
        let Self::Slider(view) = self else { return };
        let SliderProps { value, minimum, maximum, step } = *diff.new();
        let enabled = !common.disabled;
        let range = SliderRange::new(minimum, maximum, step);
        if diff.changed(SliderProps::MINIMUM | SliderProps::MAXIMUM | SliderProps::STEP | SliderProps::VALUE) {
            if let Some(target) = target {
                target.ivars().slider.set(Some(range));
            }
            set_slider(view, range, value);
        }
        view.setEnabled(enabled && range.minimum < range.maximum);
    }
}

impl Apply<SegmentedProps> for Widget {
    fn kind(_: &SegmentedProps) -> Kind {
        Kind::Segmented
    }

    fn apply(&self, diff: PropsDiff<'_, SegmentedProps>, common: &NativeControlCommon, _: Option<&Self::Target>) {
        let Self::Segmented(view) = self else { return };
        let SegmentedProps { labels, selected } = diff.new();
        let selected = *selected;
        let enabled = !common.disabled;
        if diff.changed(SegmentedProps::LABELS | SegmentedProps::SELECTED) {
            set_segments(view, labels, selected);
        }
        view.setEnabled(enabled);
    }
}

impl Apply<SpinnerProps> for Widget {
    fn kind(_: &SpinnerProps) -> Kind {
        Kind::Spinner
    }

    fn apply(&self, diff: PropsDiff<'_, SpinnerProps>, _: &NativeControlCommon, _: Option<&Self::Target>) {
        let Self::Spinner(indicator) = self else { return };
        let animating = diff.new().animating;
        if diff.changed(SpinnerProps::ANIMATING) {
            indicator.wanted.set(animating);
            indicator.sync_animation();
        }
    }
}

impl Apply<ProgressProps> for Widget {
    fn kind(_: &ProgressProps) -> Kind {
        Kind::Progress
    }

    fn apply(&self, diff: PropsDiff<'_, ProgressProps>, _: &NativeControlCommon, _: Option<&Self::Target>) {
        let Self::Progress(indicator) = self else { return };
        let value = diff.new().value;
        if diff.changed(ProgressProps::VALUE) {
            indicator.set_progress(progress_value(value));
        }
    }
}

impl Apply<CheckboxProps> for Widget {
    fn kind(_: &CheckboxProps) -> Kind {
        Kind::Checkbox
    }

    fn apply(&self, diff: PropsDiff<'_, CheckboxProps>, common: &NativeControlCommon, _: Option<&Self::Target>) {
        let Self::Checkbox(view) = self else { return };
        let checked = diff.new().checked;
        let enabled = !common.disabled;
        view.setAllowsMixedState(checked == Checked::Mixed);
        view.setState(match checked {
            Checked::Unchecked => NSControlStateValueOff,
            Checked::Checked => NSControlStateValueOn,
            Checked::Mixed => NSControlStateValueMixed,
        });
        view.setEnabled(enabled);
    }
}

impl Apply<RadioProps> for Widget {
    fn kind(_: &RadioProps) -> Kind {
        Kind::Radio
    }

    fn apply(&self, diff: PropsDiff<'_, RadioProps>, common: &NativeControlCommon, _: Option<&Self::Target>) {
        let Self::Radio(view) = self else { return };
        let selected = diff.new().selected;
        let enabled = !common.disabled;
        view.setState(boolean_state(selected));
        view.setEnabled(enabled);
    }
}
