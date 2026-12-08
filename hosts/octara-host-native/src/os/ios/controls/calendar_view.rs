//! UIKit Gregorian calendar with controlled single, multiple and range selection.

use super::{overlay_parent, place_view};
use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_foundation::{NSArray, NSCalendar, NSCalendarIdentifierGregorian, NSDateComponents};
use objc2_ui_kit::{
    UICalendarSelectionMultiDate, UICalendarSelectionMultiDateDelegate, UICalendarSelectionSingleDate,
    UICalendarSelectionSingleDateDelegate, UICalendarView, UICalendarViewDelegate,
};
use octara::module::{
    CallTicket, HostSurface, HostSurfaceKind, ModuleDispatcher, ModuleError, NativeControlCommon, NativeId, NativeModifier,
    NativePlacement, NativeSlot, NativeViewEmitter, PropsDiff, TypedNativeView,
};
use octara::native_controls::{CalendarDay, CalendarEvent, CalendarSelectionMode, CalendarViewProps, ControlProps};
use std::cell::Cell;

pub(super) struct Calendar {
    view: Retained<UICalendarView>,
    delegate: Retained<Delegate>,
    selection: Option<Selection>,
    mode: Option<CalendarSelectionMode>,
}

enum Selection {
    Single(Retained<UICalendarSelectionSingleDate>),
    Multiple(Retained<UICalendarSelectionMultiDate>),
}

struct State {
    emitter: NativeViewEmitter,
    enabled: Cell<bool>,
    applying: Cell<bool>,
    single: Cell<Option<CalendarDay>>,
}

impl State {
    fn can_select(&self) -> bool {
        self.enabled.get() && !self.applying.get()
    }

    fn emit(&self, event: CalendarEvent) {
        if self.can_select() {
            let _ = self.emitter.emit("native-calendar", event, None);
        }
    }
}

define_class!(
    // SAFETY: UIKit invokes the view and selection delegates on the main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OctaraNativeCalendarDelegate"]
    #[ivars = State]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl UICalendarViewDelegate for Delegate {
        #[unsafe(method(calendarView:didChangeVisibleDateComponentsFrom:))]
        fn moved(&self, view: &UICalendarView, _: &NSDateComponents) {
            if let Some(month) = month(&view.visibleDateComponents()) {
                self.ivars().emit(CalendarEvent::Month(month));
            }
        }
    }

    unsafe impl UICalendarSelectionSingleDateDelegate for Delegate {
        #[unsafe(method(dateSelection:canSelectDate:))]
        fn can_select(&self, _: &UICalendarSelectionSingleDate, _: Option<&NSDateComponents>) -> bool {
            self.ivars().enabled.get()
        }

        #[unsafe(method(dateSelection:didSelectDate:))]
        fn selected(&self, _: &UICalendarSelectionSingleDate, components: Option<&NSDateComponents>) {
            let state = self.ivars();
            if !state.can_select() {
                return;
            }
            let day = components.and_then(date);
            let old = state.single.replace(day);
            if let Some(day) = day.or(old) {
                state.emit(CalendarEvent::Select { day, on: components.is_some() });
            }
        }
    }

    unsafe impl UICalendarSelectionMultiDateDelegate for Delegate {
        #[unsafe(method(multiDateSelection:canSelectDate:))]
        fn can_add(&self, _: &UICalendarSelectionMultiDate, _: &NSDateComponents) -> bool {
            self.ivars().enabled.get()
        }

        #[unsafe(method(multiDateSelection:canDeselectDate:))]
        fn can_remove(&self, _: &UICalendarSelectionMultiDate, _: &NSDateComponents) -> bool {
            self.ivars().enabled.get()
        }

        #[unsafe(method(multiDateSelection:didSelectDate:))]
        fn added(&self, _: &UICalendarSelectionMultiDate, value: &NSDateComponents) {
            if let Some(day) = date(value) {
                self.ivars().emit(CalendarEvent::Select { day, on: true });
            }
        }

        #[unsafe(method(multiDateSelection:didDeselectDate:))]
        fn removed(&self, _: &UICalendarSelectionMultiDate, value: &NSDateComponents) {
            if let Some(day) = date(value) {
                self.ivars().emit(CalendarEvent::Select { day, on: false });
            }
        }
    }
);

fn date(components: &NSDateComponents) -> Option<CalendarDay> {
    month(components)?.with_day(components.day().try_into().ok()?)
}

fn month(components: &NSDateComponents) -> Option<CalendarDay> {
    CalendarDay::new(components.year().try_into().ok()?, components.month().try_into().ok()?, 1)
}

fn components(day: CalendarDay) -> Retained<NSDateComponents> {
    let components = NSDateComponents::new();
    components.setYear(day.year() as isize);
    components.setMonth(day.month() as isize);
    components.setDay(day.day() as isize);
    components
}

fn displayed_dates(props: &CalendarViewProps) -> Vec<CalendarDay> {
    if props.mode == CalendarSelectionMode::Range && props.selected.len() >= 2 {
        // UIKit selects individual dates. Send the current month's span rather
        // than allocating the entire range when endpoints are years apart.
        let mut visible: Vec<_> = (1..=props.month.days_in_month())
            .filter_map(|day| props.month.with_day(day))
            .filter(|&day| props.mode.contains(&props.selected, day))
            .collect();
        visible.extend(props.selected.iter().take(2).copied());
        visible.sort_unstable();
        visible.dedup();
        visible
    } else {
        props.selected.clone()
    }
}

impl TypedNativeView for Calendar {
    const KIND: &'static str = CalendarViewProps::KIND;
    type Props = CalendarViewProps;
    type Command = ();

    fn supports_slot(surface: HostSurfaceKind, slot: NativeSlot) -> bool {
        surface == HostSurfaceKind::Ios && slot == NativeSlot::Overlay
    }

    fn create(
        surface: HostSurface<'_>,
        _: NativeId,
        _: NativeSlot,
        _: &CalendarViewProps,
        _: &NativeControlCommon,
        _: &[NativeModifier],
        emitter: NativeViewEmitter,
    ) -> Result<Self, ModuleError> {
        let parent = overlay_parent(surface).ok_or(ModuleError::Unavailable)?;
        let main = MainThreadMarker::from(parent);
        let view = UICalendarView::new(main);
        view.setHidden(true);
        // SAFETY: Foundation exports a permanent calendar identifier.
        let calendar = NSCalendar::calendarWithIdentifier(unsafe { NSCalendarIdentifierGregorian }).ok_or(ModuleError::Unavailable)?;
        view.setCalendar(&calendar);
        let state = State { emitter, enabled: Cell::new(false), applying: Cell::new(false), single: Cell::new(None) };
        // SAFETY: Initialize the retained UIKit delegate with its main-thread state.
        let delegate: Retained<Delegate> = unsafe { msg_send![super(main.alloc::<Delegate>().set_ivars(state)), init] };
        view.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        parent.addSubview(&view);
        Ok(Self { view, delegate, selection: None, mode: None })
    }

    fn update(&mut self, diff: PropsDiff<'_, CalendarViewProps>, common: &NativeControlCommon, _: &[NativeModifier]) {
        let props = diff.new();
        let state = self.delegate.ivars();
        state.enabled.set(!common.disabled);
        self.view.setUserInteractionEnabled(!common.disabled);
        state.applying.set(true);
        let _applying = std::mem::DropGuard::new((), |()| state.applying.set(false));
        if self.mode != Some(props.mode) {
            let main = self.delegate.mtm();
            self.selection = Some(if props.mode == CalendarSelectionMode::Single {
                let selection =
                    UICalendarSelectionSingleDate::initWithDelegate(main.alloc(), Some(ProtocolObject::from_ref(&*self.delegate)));
                self.view.setSelectionBehavior(Some(&selection));
                Selection::Single(selection)
            } else {
                let selection =
                    UICalendarSelectionMultiDate::initWithDelegate(main.alloc(), Some(ProtocolObject::from_ref(&*self.delegate)));
                self.view.setSelectionBehavior(Some(&selection));
                Selection::Multiple(selection)
            });
            self.mode = Some(props.mode);
        }
        let calendar = self.view.calendar();
        let interval = self.view.availableDateRange();
        let available = |value: &NSDateComponents| calendar.dateFromComponents(value).is_some_and(|date| interval.containsDate(&date));
        if month(&self.view.visibleDateComponents()) != Some(props.month.start_of_month()) {
            let month = components(props.month.start_of_month());
            if available(&month) {
                self.view.setVisibleDateComponents_animated(&month, false);
            }
        }
        match self.selection.as_ref().expect("installed date selection") {
            Selection::Single(selection) => {
                let day = props.selected.first().copied();
                state.single.set(day);
                let date = day.map(components).filter(|date| available(date));
                selection.setSelectedDate_animated(date.as_deref(), false);
            }
            Selection::Multiple(selection) => {
                let dates: Vec<_> = displayed_dates(props).into_iter().map(components).filter(|date| available(date)).collect();
                selection.setSelectedDates_animated(&NSArray::from_retained_slice(&dates), false);
            }
        }
    }

    fn place(&mut self, placement: &NativePlacement) {
        place_view(&self.view, placement);
    }

    fn call(&mut self, _: CallTicket, _: (), _: ModuleDispatcher) {}
}

impl Drop for Calendar {
    fn drop(&mut self) {
        self.delegate.ivars().enabled.set(false);
        self.view.setDelegate(None);
        self.view.setSelectionBehavior(None);
        self.view.removeFromSuperview();
    }
}
