use super::{Controller, Ticket, on_main_after};
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_foundation::{NSArray, NSDate};
use objc2_ui_kit::{
    NSLayoutConstraint, UIAction, UIAdaptivePresentationControllerDelegate, UIBarButtonItem, UIBarButtonSystemItem, UIColor,
    UIColorPickerViewController, UIColorPickerViewControllerDelegate, UIDatePicker, UIDatePickerMode, UIDatePickerStyle,
    UIModalPresentationStyle, UINavigationController, UIPresentationController, UIViewController,
};
use octara_core::model::surface::modal::{ColorPickerSpec, DatePickerMode, DatePickerSpec, ModalResult};
use octara_core::model::theme::Color;
use std::ptr::NonNull;

define_class!(
    // SAFETY: UIKit calls this NSObject delegate on the main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OctaraModalPickerDelegate"]
    #[ivars = Ticket]
    pub(super) struct Delegate;

    // SAFETY: NSObject provides the protocol methods.
    unsafe impl NSObjectProtocol for Delegate {}

    // SAFETY: The selector matches UIKit's delegate signature.
    unsafe impl UIAdaptivePresentationControllerDelegate for Delegate {
        #[unsafe(method(presentationControllerDidDismiss:))]
        fn did_dismiss(&self, _: &UIPresentationController) {
            let ticket = self.ivars().clone();
            on_main_after(0, move || ticket.finish());
        }
    }

    // SAFETY: The selector matches UIKit's delegate signature.
    unsafe impl UIColorPickerViewControllerDelegate for Delegate {
        #[unsafe(method(colorPickerViewControllerDidFinish:))]
        fn did_finish_color(&self, picker: &UIColorPickerViewController) {
            self.ivars().auto_dismissed(ModalResult::ColorPicker(selected_color(picker)));
        }
    }
);

impl Delegate {
    pub(super) fn new(main: MainThreadMarker, ticket: &Ticket) -> Retained<Self> {
        // SAFETY: Initialize NSObject after installing the retained delegate's ivars.
        unsafe { msg_send![super(main.alloc::<Self>().set_ivars(ticket.clone())), init] }
    }
}

fn sheet(view: Retained<UIViewController>, delegate: Retained<Delegate>) -> Option<Controller> {
    view.setModalPresentationStyle(UIModalPresentationStyle::PageSheet);
    let presentation = view.presentationController()?;
    // SAFETY: Controller retains the delegate through dismissal.
    unsafe { presentation.setDelegate(Some(ProtocolObject::from_ref(&*delegate))) };
    Some(Controller { view, _delegate: Some(delegate) })
}

pub(super) fn date(main: MainThreadMarker, spec: &DatePickerSpec, ticket: &Ticket) -> Option<Controller> {
    let minimum = spec.minimum.unwrap_or(i64::MIN);
    let maximum = spec.maximum.unwrap_or(i64::MAX);
    if minimum > maximum {
        return None;
    }
    let picker = UIDatePicker::new(main);
    picker.setDatePickerMode(match spec.mode {
        DatePickerMode::Date => UIDatePickerMode::Date,
        DatePickerMode::Time => UIDatePickerMode::Time,
        DatePickerMode::DateAndTime => UIDatePickerMode::DateAndTime,
    });
    picker.setPreferredDatePickerStyle(UIDatePickerStyle::Wheels);
    picker.setMinimumDate(spec.minimum.map(date_from_seconds).as_deref());
    picker.setMaximumDate(spec.maximum.map(date_from_seconds).as_deref());
    picker.setDate(&date_from_seconds(spec.value.clamp(minimum, maximum)));

    let page = UIViewController::new(main);
    let view = page.view()?;
    view.setBackgroundColor(Some(&UIColor::systemBackgroundColor()));
    picker.setTranslatesAutoresizingMaskIntoConstraints(false);
    view.addSubview(&picker);
    let safe = view.safeAreaLayoutGuide();
    let constraints = NSArray::from_retained_slice(&[
        picker.centerXAnchor().constraintEqualToAnchor(&safe.centerXAnchor()),
        picker.centerYAnchor().constraintEqualToAnchor(&safe.centerYAnchor()),
    ]);
    NSLayoutConstraint::activateConstraints(&constraints, main);

    let cancel = ticket.clone();
    let done = ticket.clone();
    let item = page.navigationItem();
    item.setLeftBarButtonItem(Some(&bar_button(main, UIBarButtonSystemItem::Cancel, move || {
        cancel.dismiss_with(ModalResult::DatePicker(None));
    })));
    item.setRightBarButtonItem(Some(&bar_button(main, UIBarButtonSystemItem::Done, move || {
        let seconds = picker.date().timeIntervalSince1970().round();
        let value = seconds.is_finite().then(|| (seconds as i64).clamp(minimum, maximum));
        done.dismiss_with(ModalResult::DatePicker(value));
    })));
    let navigation = UINavigationController::initWithRootViewController(main.alloc(), &page);
    sheet(Retained::into_super(navigation), Delegate::new(main, ticket))
}

fn date_from_seconds(seconds: i64) -> Retained<NSDate> {
    NSDate::dateWithTimeIntervalSince1970(seconds as f64)
}

fn bar_button(main: MainThreadMarker, item: UIBarButtonSystemItem, handler: impl Fn() + 'static) -> Retained<UIBarButtonItem> {
    let block = RcBlock::new(move |_: NonNull<UIAction>| handler());
    // SAFETY: UIKit copies this live handler and invokes it on the main thread.
    let action = unsafe { UIAction::actionWithHandler(RcBlock::as_ptr(&block), main) };
    UIBarButtonItem::initWithBarButtonSystemItem_primaryAction(main.alloc(), item, Some(&action))
}

pub(super) fn color(main: MainThreadMarker, spec: &ColorPickerSpec, ticket: &Ticket) -> Option<Controller> {
    let [red, green, blue, alpha] = spec.value.components.map(f64::from);
    if ![red, green, blue, alpha].into_iter().all(f64::is_finite) {
        return None;
    }
    let picker = UIColorPickerViewController::new(main);
    picker.setSupportsAlpha(spec.alpha);
    picker.setSelectedColor(&UIColor::colorWithRed_green_blue_alpha(red, green, blue, if spec.alpha { alpha } else { 1.0 }));
    let delegate = Delegate::new(main, ticket);
    picker.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    sheet(Retained::into_super(picker), delegate)
}

fn selected_color(picker: &UIColorPickerViewController) -> Option<Color> {
    let mut red = 0.0;
    let mut green = 0.0;
    let mut blue = 0.0;
    let mut alpha = 0.0;
    // SAFETY: All output components are valid writable CGFloat pointers.
    let converted = unsafe { picker.selectedColor().getRed_green_blue_alpha(&mut red, &mut green, &mut blue, &mut alpha) };
    converted.then_some(Color::new([red as f32, green as f32, blue as f32, alpha as f32]))
}
