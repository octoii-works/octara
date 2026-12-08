//! UIKit wheel picker for structured, single-column choices.

use super::{overlay_parent, place_view};
use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_foundation::NSString;
use objc2_ui_kit::{UIPickerView, UIPickerViewDataSource, UIPickerViewDelegate};
use octara::module::{
    CallTicket, HostSurface, HostSurfaceKind, ModuleDispatcher, ModuleError, NativeControlCommon, NativeId, NativeModifier,
    NativePlacement, NativeSlot, NativeViewEmitter, PropsDiff, TypedNativeView,
};
use octara::native_controls::{ControlProps, NativeControlEvent, PickerViewProps};
use std::cell::{Cell, RefCell};

pub(super) struct Picker {
    view: Retained<UIPickerView>,
    delegate: Retained<Delegate>,
}

struct State {
    labels: RefCell<Vec<String>>,
    shows_empty_row: Cell<bool>,
    enabled: Cell<bool>,
    emitter: NativeViewEmitter,
}

impl State {
    fn option_index(&self, row: isize) -> Option<usize> {
        usize::try_from(row).ok()?.checked_sub(usize::from(self.shows_empty_row.get()))
    }
}

define_class!(
    // SAFETY: UIPickerView calls its data source and delegate on the main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OctaraWheelPickerDelegate"]
    #[ivars = State]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl UIPickerViewDataSource for Delegate {
        #[unsafe(method(numberOfComponentsInPickerView:))]
        fn components(&self, _: &UIPickerView) -> isize {
            1
        }

        #[unsafe(method(pickerView:numberOfRowsInComponent:))]
        fn rows(&self, _: &UIPickerView, _: isize) -> isize {
            let state = self.ivars();
            (state.labels.borrow().len() + usize::from(state.shows_empty_row.get())) as isize
        }
    }

    unsafe impl UIPickerViewDelegate for Delegate {
        #[unsafe(method_id(pickerView:titleForRow:forComponent:))]
        fn title(&self, _: &UIPickerView, row: isize, _: isize) -> Option<Retained<NSString>> {
            let state = self.ivars();
            match state.option_index(row) {
                Some(index) => state.labels.borrow().get(index).map(|title| NSString::from_str(title)),
                None => Some(NSString::new()),
            }
        }

        #[unsafe(method(pickerView:didSelectRow:inComponent:))]
        fn selected(&self, _: &UIPickerView, row: isize, _: isize) {
            let state = self.ivars();
            if state.enabled.get()
                && let Some(index) = state.option_index(row).filter(|&index| index < state.labels.borrow().len())
            {
                let _ = state.emitter.emit("native-control", NativeControlEvent::Segmented(index), None);
            }
        }
    }
);

impl TypedNativeView for Picker {
    const KIND: &'static str = PickerViewProps::KIND;
    type Props = PickerViewProps;
    type Command = ();

    fn supports_slot(surface: HostSurfaceKind, slot: NativeSlot) -> bool {
        surface == HostSurfaceKind::Ios && slot == NativeSlot::Overlay
    }

    fn create(
        surface: HostSurface<'_>,
        _: NativeId,
        _: NativeSlot,
        _: &PickerViewProps,
        _: &NativeControlCommon,
        _: &[NativeModifier],
        emitter: NativeViewEmitter,
    ) -> Result<Self, ModuleError> {
        let parent = overlay_parent(surface).ok_or(ModuleError::Unavailable)?;
        let main = MainThreadMarker::from(parent);
        let view = UIPickerView::new(main);
        view.setHidden(true);
        let state = State { labels: RefCell::default(), shows_empty_row: Cell::new(false), enabled: Cell::new(false), emitter };
        // SAFETY: UIKit's weak delegate and data source are retained by Picker.
        let delegate: Retained<Delegate> = unsafe { msg_send![super(main.alloc::<Delegate>().set_ivars(state)), init] };
        view.setDataSource(Some(ProtocolObject::from_ref(&*delegate)));
        view.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        parent.addSubview(&view);
        Ok(Self { view, delegate })
    }

    fn update(&mut self, diff: PropsDiff<'_, PickerViewProps>, common: &NativeControlCommon, _: &[NativeModifier]) {
        let state = self.delegate.ivars();
        let props = diff.new();
        state.enabled.set(!common.disabled);
        self.view.setUserInteractionEnabled(!common.disabled);
        let selected = props.selected.filter(|&row| row < props.labels.len());
        // UIKit wheels always show a selected row. Reserve an empty row while the
        // author has no selection so the first real option remains selectable.
        let shows_empty_row = !props.labels.is_empty() && selected.is_none();
        let changed_empty_row = state.shows_empty_row.replace(shows_empty_row) != shows_empty_row;
        let changed_labels = diff.changed(PickerViewProps::LABELS);
        if changed_labels {
            state.labels.replace(props.labels.clone());
        }
        if changed_empty_row || changed_labels {
            self.view.reloadAllComponents();
        }
        if !props.labels.is_empty() {
            self.view.selectRow_inComponent_animated(selected.unwrap_or(0) as isize, 0, false);
        }
    }

    fn place(&mut self, placement: &NativePlacement) {
        place_view(&self.view, placement);
    }

    fn call(&mut self, _: CallTicket, _: (), _: ModuleDispatcher) {}
}

impl Drop for Picker {
    fn drop(&mut self) {
        self.delegate.ivars().enabled.set(false);
        self.view.setDelegate(None);
        self.view.setDataSource(None);
        self.view.removeFromSuperview();
    }
}
