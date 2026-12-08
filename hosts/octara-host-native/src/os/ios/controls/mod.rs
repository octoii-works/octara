//! UIKit factories for Octara's built-in controls.

use super::super::apple_controls::Apply;
use octara::module::{NativeControlCommon, PropsDiff};
use octara::native_controls::{NativeControlEvent, ProgressProps, SegmentedProps, SliderProps, SpinnerProps, SwitchProps};

mod button;
mod calendar_view;
mod extra_controls;
mod field;
mod forms;
mod group;
mod list;
mod picker_view;
mod tab_accessory;
mod text_area;
mod tooltip;

use crate::os::apple_controls::{Actions, Control, Kind, SliderRange, frame, intrinsic_size, progress_value, register, selected_segment};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::NSString;
use objc2_ui_kit::{
    UIActivityIndicatorView, UIActivityIndicatorViewStyle, UIControl, UIControlEvents, UIProgressView, UISegmentedControl, UISlider,
    UISwitch, UIView,
};
use octara::module::{HostSurface, ModuleError, NativePlacement, NativeViewEmitter, NativeViewRegistry, RawNativeSurface};
use octara_core::model::{scene::geometry::Size, surface::host::capabilities::HostSurfaceKind};
use std::cell::Cell;

pub(super) fn register_switch(registry: &mut NativeViewRegistry) -> Result<(), ModuleError> {
    register::<Widget, SwitchProps>(registry)
}

pub(super) fn register_controls(registry: &mut NativeViewRegistry) -> Result<(), ModuleError> {
    registry.register::<picker_view::Picker>()?;
    registry.register::<calendar_view::Calendar>()?;
    register_switch(registry)?;
    forms::register(registry)?;
    registry.register::<list::List>()?;
    registry.register::<text_area::Area>()?;
    registry.register::<tooltip::Tooltip>()?;
    if tab_accessory::is_available() {
        registry.register::<tab_accessory::Accessory>()?;
    }
    register::<Widget, SliderProps>(registry)?;
    register::<Widget, SegmentedProps>(registry)?;
    register::<Widget, SpinnerProps>(registry)?;
    register::<Widget, ProgressProps>(registry)?;
    registry.register::<group::Group>()?;
    register::<Widget, octara::native_controls::GaugeProps>(registry)?;
    register::<button::Button, octara::native_controls::NativeButtonSpec>(registry)?;
    register::<field::Field, octara::native_controls::NativeTextFieldSpec>(registry)
}

enum Widget {
    Switch(Retained<UISwitch>),
    Slider(Retained<UISlider>),
    Segmented(Retained<UISegmentedControl>),
    Spinner(Indicator),
    Progress(Indicator),
}

impl Widget {
    fn view(&self) -> &UIView {
        match self {
            Self::Switch(view) => view,
            Self::Slider(view) => view,
            Self::Segmented(view) => view,
            Self::Spinner(indicator) | Self::Progress(indicator) => &indicator.view,
        }
    }

    fn control(&self) -> Option<&UIControl> {
        Some(match self {
            Self::Switch(view) => view,
            Self::Slider(view) => view,
            Self::Segmented(view) => view,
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
    const SURFACE: HostSurfaceKind = HostSurfaceKind::Ios;
    type Parent = UIView;
    type Target = Retained<Target>;

    fn parent(surface: HostSurface<'_>) -> Option<&UIView> {
        overlay_parent(surface)
    }

    fn new(main: MainThreadMarker, kind: Kind) -> Self {
        match kind {
            Kind::Switch => Self::Switch(UISwitch::new(main)),
            Kind::Slider => {
                let slider = UISlider::new(main);
                slider.setContinuous(true);
                Self::Slider(slider)
            }
            Kind::Segmented => Self::Segmented(UISegmentedControl::new(main)),
            Kind::Spinner => Self::Spinner(Indicator::new(main, None)),
            Kind::Progress => Self::Progress(Indicator::new(main, Some(UIProgressView::new(main)))),
            _ => unreachable!("only UIKit's atomic control factories use this widget"),
        }
    }

    fn mount(&self, main: MainThreadMarker, parent: &UIView, emitter: NativeViewEmitter) -> Option<Self::Target> {
        let view = self.view();
        view.setHidden(true);
        let target = self.control().map(|control| {
            // SAFETY: The fresh target owns this mount's emitter and handles UIControl value changes.
            unsafe {
                let target: Retained<Target> = msg_send![super(main.alloc::<Target>().set_ivars(Actions::new(emitter))), init];
                control.addTarget_action_forControlEvents(Some(&target), sel!(octaraControlChanged:), UIControlEvents::ValueChanged);
                target
            }
        });
        parent.addSubview(view);
        target
    }

    fn place(&self, placement: &NativePlacement, _: Option<&Self::Target>) {
        if place_view(self.view(), placement)
            && let Self::Spinner(indicator) | Self::Progress(indicator) = self
        {
            indicator.layout();
        }
        self.sync_animation();
    }

    fn unmount(&self, target: Option<&Self::Target>) {
        if let Some(target) = target {
            target.ivars().retire();
            if let Some(control) = self.control() {
                // SAFETY: Remove only the action installed by this mount.
                unsafe {
                    control.removeTarget_action_forControlEvents(
                        Some(target),
                        Some(sel!(octaraControlChanged:)),
                        UIControlEvents::ValueChanged,
                    );
                }
                control.cancelTrackingWithEvent(None);
                control.setEnabled(false);
            }
        }
        self.view().setHidden(true);
        self.sync_animation();
        self.view().removeFromSuperview();
    }

    fn measure(&self) -> Option<Size> {
        let size = match self {
            Self::Spinner(indicator) => indicator.spinner.intrinsicContentSize(),
            Self::Progress(indicator) => indicator.bar.as_ref()?.intrinsicContentSize(),
            _ => self.view().intrinsicContentSize(),
        };
        intrinsic_size(size)
    }
}

fn overlay_parent(surface: HostSurface<'_>) -> Option<&UIView> {
    let RawNativeSurface::UiKit { overlay_view: ui_view, .. } = surface.raw_native()? else { return None };
    // SAFETY: The host lends its live overlay slot on the UIKit thread.
    Some(unsafe { ui_view.cast().as_ref() })
}

fn place_view(view: &UIView, placement: &NativePlacement) -> bool {
    let frame = view.superview().and_then(|parent| frame(parent.bounds(), placement.rect, true));
    if let Some(frame) = frame {
        view.setFrame(frame);
        view.setAlpha(f64::from(placement.opacity));
    }
    let visible = placement.visible && frame.is_some();
    view.setHidden(!visible);
    visible
}

define_class!(
    // SAFETY: The target is initialized and invoked on UIKit's main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OctaraUIKitControlTarget"]
    #[ivars = Actions]
    struct Target;

    impl Target {
        #[unsafe(method(octaraControlChanged:))]
        fn changed(&self, sender: &UIControl) {
            if self.ivars().active() && sender.isEnabled() && !sender.isHidden()
                && let Some(event) = self.event(sender)
            {
                self.ivars().emit(event);
            }
        }
    }
);

impl Target {
    fn event(&self, sender: &AnyObject) -> Option<NativeControlEvent> {
        if let Some(view) = sender.downcast_ref::<UISwitch>() {
            Some(NativeControlEvent::Switch(view.isOn()))
        } else if let Some(view) = sender.downcast_ref::<UISlider>() {
            let value = self.ivars().slider.get()?.normalize(view.value());
            set_slider_value(view, value);
            Some(NativeControlEvent::Slider(value))
        } else if let Some(view) = sender.downcast_ref::<UISegmentedControl>() {
            let selected = usize::try_from(view.selectedSegmentIndex()).ok()?;
            (selected < view.numberOfSegments()).then_some(NativeControlEvent::Segmented(selected))
        } else {
            None
        }
    }
}

fn set_slider(view: &UISlider, range: SliderRange, value: f32) {
    if view.minimumValue() != range.minimum {
        view.setMinimumValue(range.minimum);
    }
    if view.maximumValue() != range.maximum {
        view.setMaximumValue(range.maximum);
    }
    set_slider_value(view, range.normalize(value));
}

fn set_slider_value(view: &UISlider, value: f32) {
    if view.value() != value {
        view.setValue_animated(value, false);
    }
}

fn set_segments(view: &UISegmentedControl, labels: &[String], selected: Option<usize>) {
    let previous_count = view.numberOfSegments();
    for index in (labels.len()..previous_count).rev() {
        view.removeSegmentAtIndex_animated(index, false);
    }
    for (index, label) in labels.iter().enumerate() {
        let label = NSString::from_str(label);
        if index >= previous_count {
            view.insertSegmentWithTitle_atIndex_animated(Some(&label), index, false);
        } else if view.titleForSegmentAtIndex(index).as_deref() != Some(&*label) {
            view.setTitle_forSegmentAtIndex(Some(&label), index);
        }
    }
    let selected = selected_segment(selected, labels.len());
    if view.selectedSegmentIndex() != selected {
        view.setSelectedSegmentIndex(selected);
    }
}

// UIKit represents indeterminate progress using an activity indicator.
struct Indicator {
    view: Retained<UIView>,
    spinner: Retained<UIActivityIndicatorView>,
    bar: Option<Retained<UIProgressView>>,
    wanted: Cell<bool>,
}

impl Indicator {
    fn new(main: MainThreadMarker, bar: Option<Retained<UIProgressView>>) -> Self {
        let view = UIView::new(main);
        view.setUserInteractionEnabled(false);
        let spinner = UIActivityIndicatorView::initWithActivityIndicatorStyle(main.alloc(), UIActivityIndicatorViewStyle::Medium);
        spinner.setHidesWhenStopped(true);
        if let Some(bar) = &bar {
            view.addSubview(bar);
        }
        view.addSubview(&spinner);
        Self { view, spinner, bar, wanted: Cell::new(false) }
    }

    fn set_progress(&self, value: Option<f32>) {
        if let Some(bar) = &self.bar {
            bar.setHidden(value.is_none());
            if let Some(value) = value {
                bar.setProgress_animated(value, false);
            }
        }
        self.wanted.set(value.is_none());
        self.sync_animation();
    }

    fn sync_animation(&self) {
        let animate = self.wanted.get() && !self.view.isHidden();
        if animate && !self.spinner.isAnimating() {
            self.spinner.startAnimating();
        } else if !animate && self.spinner.isAnimating() {
            self.spinner.stopAnimating();
        }
    }

    fn layout(&self) {
        let bounds = self.view.bounds();
        self.spinner.setCenter(bounds.mid());
        if let Some(bar) = &self.bar {
            let height = bar.intrinsicContentSize().height.clamp(0.0, bounds.size.height);
            let origin = CGPoint::new(bounds.origin.x, bounds.mid().y - height / 2.0);
            bar.setFrame(CGRect::new(origin, CGSize::new(bounds.size.width, height)));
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
        if diff.changed(SwitchProps::CHECKED) && view.isOn() != checked {
            view.setOn_animated(checked, false);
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
