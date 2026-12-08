//! Shared factory, pool, and action lifetime for Apple native controls.

use objc2::MainThreadMarker;
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use octara::module::{
    CallTicket, HostSurface, ModuleDispatcher, ModuleError, NativeControlCommon, NativeId, NativeModifier, NativeMountContext,
    NativePlacement, NativeSlot, NativeViewEmitter, NativeViewRegistry, PropsDiff, TypedNativeView,
};
use octara::native_controls::{ControlProps, NativeControlEvent};
use octara_core::model::{
    scene::geometry::{Rect, Size, SurfaceViewport},
    surface::host::capabilities::HostSurfaceKind,
};
use std::cell::{Cell, RefCell};
use std::marker::PhantomData;

const CONTROL_EVENT: &str = "native-control";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Switch,
    Slider,
    Segmented,
    Spinner,
    Progress,
    #[cfg(target_os = "macos")]
    Checkbox,
    #[cfg(target_os = "macos")]
    Radio,
    Button,
    PopupButton,
    SearchField,
    ColorWell,
    DatePicker,
    Stepper,
    TextField,
    SecureField,
}

/// The platform operations for an individual native widget.
pub(super) trait Control: Sized + 'static {
    const SURFACE: HostSurfaceKind;
    type Parent;
    type Target;

    fn parent(surface: HostSurface<'_>) -> Option<&Self::Parent>;
    fn new(main: MainThreadMarker, kind: Kind) -> Self;
    fn mount(&self, main: MainThreadMarker, parent: &Self::Parent, emitter: NativeViewEmitter) -> Option<Self::Target>;
    fn place(&self, placement: &NativePlacement, target: Option<&Self::Target>);
    fn unmount(&self, target: Option<&Self::Target>);
    fn measure(&self) -> Option<Size>;
    fn set_focus(&self, _focused: bool) -> bool {
        false
    }

    fn text_input_focused(&self) -> Option<bool> {
        None
    }

    fn focus_requested(&self, _target: Option<&Self::Target>) -> bool {
        false
    }
}

pub(super) trait Apply<P: ControlProps>: Control {
    fn kind(props: &P) -> Kind;
    fn apply(&self, diff: PropsDiff<'_, P>, common: &NativeControlCommon, target: Option<&Self::Target>);
}

pub(super) fn register<C: Apply<P>, P: ControlProps>(registry: &mut NativeViewRegistry) -> Result<(), ModuleError> {
    registry.register::<Mounted<C, P>>()
}

struct Mounted<C: Apply<P>, P: ControlProps> {
    kind: Kind,
    widget: C,
    target: Option<C::Target>,
    mounted: bool,
    props: PhantomData<P>,
}

impl<C: Apply<P>, P: ControlProps> Mounted<C, P> {
    fn unmount(&mut self) {
        if self.mounted {
            self.widget.unmount(self.target.as_ref());
            self.target.take();
            self.mounted = false;
        }
    }
}

impl<C: Apply<P>, P: ControlProps> TypedNativeView for Mounted<C, P> {
    const KIND: &'static str = P::KIND;
    type Props = P;
    type Command = ();

    fn supports_slot(surface: HostSurfaceKind, slot: NativeSlot) -> bool {
        surface == C::SURFACE && slot == NativeSlot::Overlay
    }

    fn create(
        surface: HostSurface<'_>,
        _: NativeId,
        _: NativeSlot,
        props: &P,
        _: &NativeControlCommon,
        _: &[NativeModifier],
        emitter: NativeViewEmitter,
    ) -> Result<Self, ModuleError> {
        let main = MainThreadMarker::new().ok_or(ModuleError::Unavailable)?;
        let parent = C::parent(surface).ok_or(ModuleError::Unavailable)?;
        let kind = C::kind(props);
        let widget = C::new(main, kind);
        let target = widget.mount(main, parent, emitter);
        Ok(Self { kind, widget, target, mounted: true, props: PhantomData })
    }

    fn update(&mut self, diff: PropsDiff<'_, P>, common: &NativeControlCommon, _: &[NativeModifier]) {
        self.widget.apply(diff, common, self.target.as_ref());
    }

    fn place(&mut self, placement: &NativePlacement) {
        self.widget.place(placement, self.target.as_ref());
    }

    fn call(&mut self, _: CallTicket, _: (), _: ModuleDispatcher) {}

    fn prepare_for_reuse(&mut self) -> bool {
        self.unmount();
        true
    }

    fn reuse(
        &mut self,
        context: NativeMountContext<'_>,
        props: &P,
        _: &NativeControlCommon,
        _: &[NativeModifier],
    ) -> Result<bool, ModuleError> {
        if self.kind != C::kind(props) {
            return Ok(false);
        }
        let main = MainThreadMarker::new().ok_or(ModuleError::Unavailable)?;
        let parent = C::parent(context.surface).ok_or(ModuleError::Unavailable)?;
        self.target = self.widget.mount(main, parent, context.emitter);
        self.mounted = true;
        Ok(true)
    }

    fn set_focus(&mut self, focused: bool) -> bool {
        self.widget.set_focus(focused)
    }

    fn text_input_focused(&self) -> Option<bool> {
        self.widget.text_input_focused()
    }

    fn focus_on_place(&self) -> bool {
        matches!(self.kind, Kind::TextField | Kind::SecureField) || self.widget.focus_requested(self.target.as_ref())
    }

    fn measure(&mut self, _: SurfaceViewport) -> Option<Size> {
        self.widget.measure()
    }
}

impl<C: Apply<P>, P: ControlProps> Drop for Mounted<C, P> {
    fn drop(&mut self) {
        self.unmount();
    }
}

pub(super) struct Actions {
    emitter: RefCell<Option<NativeViewEmitter>>,
    pub(super) slider: Cell<Option<SliderRange>>,
    pub(super) focus_requested: Cell<bool>,
}

impl Actions {
    pub(super) fn new(emitter: NativeViewEmitter) -> Self {
        Self { emitter: RefCell::new(Some(emitter)), slider: Cell::new(None), focus_requested: Cell::new(false) }
    }

    pub(super) fn retire(&self) {
        self.emitter.take();
    }

    pub(super) fn active(&self) -> bool {
        self.emitter.borrow().is_some()
    }

    pub(super) fn emit(&self, event: NativeControlEvent) {
        let emitter = self.emitter.borrow().clone();
        if let Some(emitter) = emitter {
            let _ = emitter.emit(CONTROL_EVENT, event, None);
        }
    }
}

/// Per-mount editor state. Text stays in the typed payload and is never attached to inspect data.
pub(super) struct Editing {
    pub(super) actions: Actions,
    authored: RefCell<Option<String>>,
    reported: RefCell<Option<String>>,
    pending: Cell<bool>,
    applying: Cell<bool>,
    focused: Cell<bool>,
    needs_focus: Cell<bool>,
    queued_focus: Cell<bool>,
}

impl Editing {
    pub(super) fn new(emitter: NativeViewEmitter) -> Self {
        Self {
            actions: Actions::new(emitter),
            authored: RefCell::default(),
            reported: RefCell::default(),
            pending: Cell::new(false),
            applying: Cell::new(false),
            focused: Cell::new(false),
            needs_focus: Cell::new(true),
            queued_focus: Cell::new(false),
        }
    }

    pub(super) fn refresh(&self, value: String, composing: bool, apply: impl FnOnce(&str)) {
        if self.authored.borrow().as_deref() != Some(value.as_str()) {
            self.authored.replace(Some(value));
            self.pending.set(true);
        }
        self.apply_pending(composing, apply);
    }

    pub(super) fn apply_pending(&self, composing: bool, apply: impl FnOnce(&str)) {
        if composing || !self.pending.replace(false) {
            return;
        }
        let value = self.authored.borrow().clone().unwrap_or_default();
        self.reported.replace(Some(value.clone()));
        self.applying.set(true);
        let _guard = std::mem::DropGuard::new((), |()| self.applying.set(false));
        apply(&value);
    }

    pub(super) fn changed(&self, value: String, composing: bool) {
        if composing || self.applying.get() || self.reported.borrow().as_deref() == Some(value.as_str()) {
            return;
        }
        self.pending.set(false);
        self.reported.replace(Some(value.clone()));
        self.actions.emit(NativeControlEvent::TextChanged(value));
    }

    pub(super) fn focused(&self, focused: bool) {
        if focused {
            self.needs_focus.set(false);
        }
        if self.focused.replace(focused) != focused {
            self.actions.emit(NativeControlEvent::FocusChanged(focused));
        }
    }

    pub(super) fn queue_focus(&self) -> bool {
        self.needs_focus.get() && self.actions.active() && !self.queued_focus.replace(true)
    }

    pub(super) fn take_focus_request(&self) -> bool {
        self.queued_focus.set(false);
        self.needs_focus.get() && self.actions.active()
    }

    pub(super) fn retire(&self) {
        self.actions.retire();
        self.authored.take();
        self.reported.take();
        self.pending.set(false);
    }
}

#[derive(Clone, Copy)]
pub(super) struct SliderRange {
    pub(super) minimum: f32,
    pub(super) maximum: f32,
    step: Option<f32>,
}

impl SliderRange {
    pub(super) fn new(minimum: f32, maximum: f32, step: Option<f32>) -> Self {
        let minimum = if minimum.is_finite() { minimum } else { 0.0 };
        let maximum = if maximum.is_finite() { maximum.max(minimum) } else { minimum };
        Self { minimum, maximum, step: step.filter(|step| step.is_finite() && *step > 0.0) }
    }

    pub(super) fn normalize(self, value: f32) -> f32 {
        let value = if value.is_nan() { self.minimum } else { value.clamp(self.minimum, self.maximum) };
        let Some(step) = self.step else { return value };
        if value == self.minimum || value == self.maximum {
            return value;
        }
        let minimum = f64::from(self.minimum);
        let step = f64::from(step);
        (((f64::from(value) - minimum) / step).round().mul_add(step, minimum) as f32).clamp(self.minimum, self.maximum)
    }
}

pub(super) fn progress_value(value: Option<f32>) -> Option<f32> {
    value.map(|value| if value.is_nan() { 0.0 } else { value.clamp(0.0, 1.0) })
}

pub(super) fn selected_segment(selected: Option<usize>, count: usize) -> isize {
    selected.filter(|&index| index < count).and_then(|index| isize::try_from(index).ok()).unwrap_or(-1)
}

pub(super) fn frame(bounds: CGRect, rect: Rect, flipped: bool) -> Option<CGRect> {
    if rect.is_empty() || ![rect.x, rect.y, rect.right(), rect.bottom()].into_iter().all(f32::is_finite) {
        return None;
    }
    let x = bounds.origin.x + f64::from(rect.x);
    let top = f64::from(rect.y);
    let height = f64::from(rect.h);
    let y = if flipped { bounds.origin.y + top } else { bounds.max().y - top - height };
    Some(CGRect::new(CGPoint::new(x, y), CGSize::new(f64::from(rect.w), height)))
}

pub(super) fn intrinsic_size(size: CGSize) -> Option<Size> {
    let width = size.width as f32;
    let height = size.height as f32;
    (width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0).then(|| Size::new(width, height))
}
