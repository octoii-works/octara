//! One-shot AppKit date and color pickers.

use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSButton, NSColor, NSColorPanel, NSColorSpace, NSDatePicker, NSDatePickerElementFlags, NSDatePickerStyle, NSPopover, NSPopoverBehavior,
    NSPopoverDelegate, NSView, NSViewController, NSWindowDelegate,
};
use objc2_foundation::{NSDate, NSNotification, NSPoint, NSRect, NSRectEdge, NSSize, NSString};
use octara_core::model::scene::geometry::Point;
use octara_core::model::surface::modal::{ColorPickerSpec, DatePickerMode, DatePickerSpec, ModalResult};
use octara_core::model::theme::Color;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

struct Actions {
    accept: Box<dyn Fn()>,
    cancel: Box<dyn Fn()>,
    did_close: RefCell<Option<Box<dyn FnOnce()>>>,
}

define_class!(
    // SAFETY: AppKit calls these delegates on the main thread, and the picker retains the target.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OctaraAppKitPickerTarget"]
    #[ivars = Actions]
    struct Target;

    unsafe impl NSObjectProtocol for Target {}

    impl Target {
        #[unsafe(method(accept:))]
        fn accept(&self, _: &NSButton) {
            let receiver = objc2::Message::retain(self);
            (receiver.ivars().accept)();
        }

        #[unsafe(method(cancel:))]
        fn cancel(&self, _: &NSButton) {
            let receiver = objc2::Message::retain(self);
            (receiver.ivars().cancel)();
        }
    }

    unsafe impl NSPopoverDelegate for Target {
        #[unsafe(method(popoverDidClose:))]
        #[allow(non_snake_case)]

        fn popoverDidClose(&self, _: &NSNotification) {
            self.complete();
        }
    }

    unsafe impl NSWindowDelegate for Target {
        #[unsafe(method(windowWillClose:))]
        #[allow(non_snake_case)]

        fn windowWillClose(&self, _: &NSNotification) {
            self.complete();
        }
    }
);

impl Target {
    fn new(
        mtm: MainThreadMarker,
        accept: impl Fn() + 'static,
        cancel: impl Fn() + 'static,
        done: impl FnOnce() + 'static,
    ) -> Retained<Self> {
        let ivars = Actions { accept: Box::new(accept), cancel: Box::new(cancel), did_close: RefCell::new(Some(Box::new(done))) };
        // SAFETY: The class has NSObject's initializer and all ivars are initialized.
        unsafe { msg_send![super(Self::alloc(mtm).set_ivars(ivars)), init] }
    }

    fn complete(&self) {
        let receiver = objc2::Message::retain(self);
        let complete = receiver.ivars().did_close.borrow_mut().take();
        if let Some(complete) = complete {
            complete();
        }
    }
}

pub(super) struct Picker {
    window: PickerWindow,
    _target: Retained<Target>,
}

enum PickerWindow {
    Date(Retained<NSPopover>),
    Color(Retained<NSColorPanel>),
}

impl Picker {
    pub(super) fn dismiss(&self) {
        match &self.window {
            PickerWindow::Date(popover) => popover.close(),
            PickerWindow::Color(panel) => panel.close(),
        }
    }
}

fn buttons(view: &NSView, target: &Target, width: f64) {
    for (label, action, key, x) in [("Cancel", sel!(cancel:), "\u{1b}", width - 176.0), ("Done", sel!(accept:), "\r", width - 88.0)] {
        // SAFETY: Both selectors are implemented by the retained target.
        let button = unsafe {
            NSButton::buttonWithTitle_target_action(&NSString::from_str(label), Some(target), Some(action), MainThreadMarker::from(view))
        };
        button.setFrame(NSRect::new(NSPoint::new(x, 7.0), NSSize::new(80.0, 26.0)));
        button.setKeyEquivalent(&NSString::from_str(key));
        view.addSubview(&button);
    }
}

pub(super) fn date(view: &NSView, spec: DatePickerSpec, at: Point, complete: impl FnOnce(ModalResult) + 'static) -> Option<Picker> {
    if !spec.accepts(spec.value) || !at.x.is_finite() || !at.y.is_finite() {
        return None;
    }
    let mtm = MainThreadMarker::from(view);
    let picker = NSDatePicker::initWithFrame(NSDatePicker::alloc(mtm), NSRect::ZERO);
    let elements = match spec.mode {
        DatePickerMode::Date => NSDatePickerElementFlags::YearMonthDay,
        DatePickerMode::Time => NSDatePickerElementFlags::HourMinute,
        DatePickerMode::DateAndTime => NSDatePickerElementFlags::YearMonthDay | NSDatePickerElementFlags::HourMinute,
    };
    picker.setDatePickerStyle(NSDatePickerStyle::ClockAndCalendar);
    picker.setDatePickerElements(elements);
    let date = |value: i64| NSDate::dateWithTimeIntervalSince1970(value as f64);
    picker.setMinDate(spec.minimum.map(date).as_deref());
    picker.setMaxDate(spec.maximum.map(date).as_deref());
    picker.setDateValue(&date(spec.value));
    let size = picker.fittingSize();
    let width = (size.width + 24.0).max(200.0);
    let height = size.height + 50.0;
    let root = NSView::initWithFrame(NSView::alloc(mtm), NSRect::new(NSPoint::ZERO, NSSize::new(width, height)));
    picker.setFrame(NSRect::new(NSPoint::new((width - size.width) * 0.5, 37.0), size));
    root.addSubview(&picker);
    let controller = NSViewController::new(mtm);
    controller.setView(&root);
    let popover = NSPopover::new(mtm);
    popover.setContentViewController(Some(&controller));
    popover.setContentSize(NSSize::new(width, height));
    popover.setBehavior(NSPopoverBehavior::Transient);
    let value = Rc::new(Cell::new(None));
    let button_value = value.clone();
    let accept = popover.clone();
    let cancel = popover.clone();
    let target = Target::new(
        mtm,
        move || {
            button_value.set(Some(picker.dateValue().timeIntervalSince1970().round() as i64));
            accept.close();
        },
        move || cancel.close(),
        move || complete(ModalResult::DatePicker(value.get())),
    );
    buttons(&root, &target, width);
    popover.setDelegate(Some(ProtocolObject::from_ref(&*target)));
    let x = f64::from(at.x).clamp(0.0, view.bounds().size.width);
    let y = f64::from(at.y).clamp(0.0, view.bounds().size.height);
    let y = if view.isFlipped() { y } else { view.bounds().size.height - y };
    let anchor = NSRect::new(NSPoint::new(x, y), NSSize::new(1.0, 1.0));
    popover.showRelativeToRect_ofView_preferredEdge(anchor, view, NSRectEdge::MaxY);
    popover.isShown().then_some(Picker { window: PickerWindow::Date(popover), _target: target })
}

pub(super) fn color(view: &NSView, spec: ColorPickerSpec, complete: impl FnOnce(ModalResult) + 'static) -> Option<Picker> {
    if !spec.value.components.into_iter().all(f32::is_finite) {
        return None;
    }
    let mtm = MainThreadMarker::from(view);
    let panel = NSColorPanel::sharedColorPanel(mtm);
    if panel.isVisible() {
        return None;
    }
    let [r, g, b, a] = spec.value.components.map(f64::from);
    panel.setShowsAlpha(spec.alpha);
    panel.setColor(&NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, if spec.alpha { a } else { 1.0 }));
    let value = Rc::new(Cell::new(None));
    let button_value = value.clone();
    let accept = panel.clone();
    let cancel = panel.clone();
    let closed = panel.clone();
    let target = Target::new(
        mtm,
        move || {
            if let Some(color) = accept.color().colorUsingColorSpace(&NSColorSpace::sRGBColorSpace()) {
                let [r, g, b, a] = [color.redComponent(), color.greenComponent(), color.blueComponent(), color.alphaComponent()];
                button_value.set(Some(Color::new([r as f32, g as f32, b as f32, a as f32])));
            }
            accept.close();
        },
        move || cancel.close(),
        move || {
            closed.setDelegate(None);
            closed.setAccessoryView(None);
            complete(ModalResult::ColorPicker(value.get()));
        },
    );
    let accessory = NSView::initWithFrame(NSView::alloc(mtm), NSRect::new(NSPoint::ZERO, NSSize::new(200.0, 40.0)));
    buttons(&accessory, &target, 200.0);
    panel.setAccessoryView(Some(&accessory));
    panel.setDelegate(Some(ProtocolObject::from_ref(&*target)));
    panel.makeKeyAndOrderFront(None);
    Some(Picker { window: PickerWindow::Color(panel), _target: target })
}
