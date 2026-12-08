use super::super::super::apple_controls::Apply;
use super::{overlay_parent, place_view};
use crate::os::apple_controls::{Control, Editing, Kind, intrinsic_size};
use dispatch2::{DispatchQueue, MainThreadBound};
use objc2::rc::{Retained, Weak};
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_foundation::NSString;
use objc2_ui_kit::{
    NSObjectUIAccessibility, UIControlEvents, UIReturnKeyType, UITextContentType, UITextContentTypeCreditCardNumber,
    UITextContentTypeEmailAddress, UITextContentTypeNewPassword, UITextContentTypeOneTimeCode, UITextContentTypePassword,
    UITextContentTypeStreetAddressLine1, UITextContentTypeTelephoneNumber, UITextContentTypeURL, UITextContentTypeUsername, UITextField,
    UITextFieldDelegate, UITextInput, UITextInputTraits, UIView,
};
use octara::module::{HostSurface, NativePlacement, NativeViewEmitter};
use octara::module::{NativeControlCommon, PropsDiff};
use octara::native_controls::{NativeControlEvent, NativeTextFieldSpec};
use octara_core::model::{
    scene::geometry::Size,
    scene::text::{ReturnKeyType, TextContentType},
    surface::host::capabilities::HostSurfaceKind,
};
use std::cell::Cell;

pub(super) struct Field {
    view: Retained<UITextField>,
    content_type: Cell<TextContentType>,
    return_key: Cell<ReturnKeyType>,
}

impl Control for Field {
    const SURFACE: HostSurfaceKind = HostSurfaceKind::Ios;
    type Parent = UIView;
    type Target = Retained<Delegate>;

    fn parent(surface: HostSurface<'_>) -> Option<&UIView> {
        overlay_parent(surface)
    }

    fn new(main: MainThreadMarker, kind: Kind) -> Self {
        let view = UITextField::new(main);
        view.setSecureTextEntry(kind == Kind::SecureField);
        Self { view, content_type: Cell::new(TextContentType::None), return_key: Cell::new(ReturnKeyType::Default) }
    }

    fn mount(&self, main: MainThreadMarker, parent: &UIView, emitter: NativeViewEmitter) -> Option<Self::Target> {
        self.view.setHidden(true);
        // SAFETY: The retained delegate implements this editing-changed action for UITextField.
        let delegate: Retained<Delegate> = unsafe {
            let delegate: Retained<Delegate> = msg_send![super(main.alloc::<Delegate>().set_ivars(Editing::new(emitter))), init];
            self.view.addTarget_action_forControlEvents(Some(&delegate), sel!(octaraNativeTextChanged:), UIControlEvents::EditingChanged);
            delegate
        };
        self.view.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        parent.addSubview(&self.view);
        Some(delegate)
    }

    fn place(&self, placement: &NativePlacement, target: Option<&Self::Target>) {
        let visible = place_view(&self.view, placement);
        let Some(target) = target else { return };
        if visible && self.view.isEnabled() && target.ivars().queue_focus() {
            let pending = MainThreadBound::new((Weak::new(&*self.view), Weak::new(&**target)), MainThreadMarker::from(&*self.view));
            DispatchQueue::main().exec_async(move || {
                let main = MainThreadMarker::new().expect("main dispatch queue");
                let (view, delegate) = pending.into_inner(main);
                let (Some(view), Some(delegate)) = (view.load(), delegate.load()) else { return };
                if delegate.ivars().take_focus_request()
                    && view.isEnabled()
                    && !view.isHidden()
                    && view.window().is_some()
                    && view.superview().is_some_and(|parent| !parent.isHidden())
                {
                    view.becomeFirstResponder();
                }
            });
        } else if !visible || !self.view.isEnabled() {
            self.view.resignFirstResponder();
        }
    }

    fn unmount(&self, target: Option<&Self::Target>) {
        if let Some(target) = target {
            target.ivars().retire();
            // SAFETY: Unbind the action registered by this mount before clearing native text.
            unsafe {
                self.view.removeTarget_action_forControlEvents(
                    Some(target),
                    Some(sel!(octaraNativeTextChanged:)),
                    UIControlEvents::EditingChanged,
                );
            }
        }
        self.view.setDelegate(None);
        self.view.resignFirstResponder();
        self.view.setText(None);
        set_content_type(&*self.view, None);
        self.content_type.set(TextContentType::None);
        set_return_key(&self.view, ReturnKeyType::Default);
        self.return_key.set(ReturnKeyType::Default);
        self.view.setEnabled(false);
        self.view.setHidden(true);
        self.view.removeFromSuperview();
    }

    fn set_focus(&self, focused: bool) -> bool {
        if focused {
            self.view.isEnabled() && !self.view.isHidden() && self.view.window().is_some() && self.view.becomeFirstResponder()
        } else {
            self.view.resignFirstResponder()
        }
    }

    fn text_input_focused(&self) -> Option<bool> {
        Some(self.view.isFirstResponder())
    }

    fn measure(&self) -> Option<Size> {
        intrinsic_size(self.view.intrinsicContentSize())
    }
}

pub(super) fn content_type(kind: TextContentType) -> Option<&'static UITextContentType> {
    // SAFETY: These are immutable UIKit strings.
    unsafe {
        match kind {
            TextContentType::None => None,
            TextContentType::Username => Some(UITextContentTypeUsername),
            TextContentType::Password => Some(UITextContentTypePassword),
            TextContentType::NewPassword => Some(UITextContentTypeNewPassword),
            TextContentType::OneTimeCode => Some(UITextContentTypeOneTimeCode),
            TextContentType::Email => Some(UITextContentTypeEmailAddress),
            TextContentType::Url => Some(UITextContentTypeURL),
            TextContentType::Telephone => Some(UITextContentTypeTelephoneNumber),
            TextContentType::CreditCardNumber => Some(UITextContentTypeCreditCardNumber),
            TextContentType::StreetAddress => Some(UITextContentTypeStreetAddressLine1),
        }
    }
}

pub(super) fn set_content_type(view: &(impl UITextInputTraits + Message), content: Option<&UITextContentType>) {
    let selector = sel!(setTextContentType:);
    if !view.respondsToSelector(selector) {
        return;
    }
    // SAFETY: The public UITextInputTraits setter takes a nullable NSString pointer.
    unsafe { set_forwarded_trait(view, selector, content.map_or(std::ptr::null(), std::ptr::from_ref)) };
}

fn set_return_key(view: &UITextField, kind: ReturnKeyType) {
    // SAFETY: The public UITextInputTraits setter takes a UIReturnKeyType.
    unsafe { set_forwarded_trait(view, sel!(setReturnKeyType:), return_key(kind)) };
}

/// UIKit forwards some text-input setters, so objc2 cannot verify a concrete method entry.
/// The caller supplies the argument type of a public void-returning UIKit setter.
unsafe fn set_forwarded_trait<V: UITextInputTraits + Message, T>(view: &V, selector: Sel, value: T) {
    // SAFETY: The caller provides the exact ABI for the selector's parameter and return value.
    unsafe {
        let send: unsafe extern "C-unwind" fn(*const V, Sel, T) =
            std::mem::transmute(objc2::ffi::objc_msgSend as unsafe extern "C-unwind" fn());
        send(view, selector, value);
    }
}

fn return_key(kind: ReturnKeyType) -> UIReturnKeyType {
    match kind {
        ReturnKeyType::Default => UIReturnKeyType::Default,
        ReturnKeyType::Done => UIReturnKeyType::Done,
        ReturnKeyType::Go => UIReturnKeyType::Go,
        ReturnKeyType::Next => UIReturnKeyType::Next,
        ReturnKeyType::Search => UIReturnKeyType::Search,
        ReturnKeyType::Send => UIReturnKeyType::Send,
    }
}

fn set_value(view: &UITextField, value: &str) {
    let text = NSString::from_str(value);
    if view.text().as_deref() != Some(&*text) {
        let selection = view.selectedTextRange().map(|range| {
            let start = view.beginningOfDocument();
            (view.offsetFromPosition_toPosition(&start, &range.start()), view.offsetFromPosition_toPosition(&start, &range.end()))
        });
        view.setText(Some(&text));
        if let Some((start, end)) = selection {
            let base = view.beginningOfDocument();
            let length = text.length() as isize;
            if let (Some(start), Some(end)) = (
                view.positionFromPosition_offset(&base, start.clamp(0, length)),
                view.positionFromPosition_offset(&base, end.clamp(0, length)),
            ) {
                view.setSelectedTextRange(view.textRangeFromPosition_toPosition(&start, &end).as_deref());
            }
        }
    }
}

fn report_change(state: &Editing, view: &UITextField) {
    if !state.actions.active() {
        return;
    }
    let marked = view.markedTextRange().is_some();
    if !marked {
        state.changed(view.text().map_or_else(String::new, |text| text.to_string()), false);
    }
    state.apply_pending(marked, |value| set_value(view, value));
}

define_class!(
    // SAFETY: UIKit calls this target and delegate on the main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OctaraNativeTextFieldDelegate"]
    #[ivars = Editing]
    pub(super) struct Delegate;

    // SAFETY: NSObject supplies the protocol methods.
    unsafe impl NSObjectProtocol for Delegate {}

    impl Delegate {
        #[unsafe(method(octaraNativeTextChanged:))]
        fn changed(&self, view: &UITextField) {
            report_change(self.ivars(), view);
        }
    }

    // SAFETY: The delegate signatures match UIKit's borrowed main-thread callbacks.
    unsafe impl UITextFieldDelegate for Delegate {
        #[unsafe(method(textFieldDidBeginEditing:))]
        fn began(&self, _: &UITextField) {
            self.ivars().focused(true);
        }

        #[unsafe(method(textFieldDidEndEditing:))]
        fn ended(&self, view: &UITextField) {
            report_change(self.ivars(), view);
            self.ivars().focused(false);
        }

        #[unsafe(method(textFieldShouldReturn:))]
        fn submit(&self, view: &UITextField) -> bool {
            if !self.ivars().actions.active() || view.markedTextRange().is_some() {
                false
            } else {
                report_change(self.ivars(), view);
                self.ivars().actions.emit(NativeControlEvent::Submit);
                view.resignFirstResponder();
                true
            }
        }
    }
);

impl Apply<NativeTextFieldSpec> for Field {
    fn kind(props: &NativeTextFieldSpec) -> Kind {
        if props.secure { Kind::SecureField } else { Kind::TextField }
    }
    fn apply(&self, diff: PropsDiff<'_, NativeTextFieldSpec>, common: &NativeControlCommon, target: Option<&Self::Target>) {
        let spec = diff.new().clone();
        let view = &self.view;
        view.setEnabled(!common.disabled);
        let placeholder = spec.placeholder.as_deref().map(NSString::from_str);
        let label = spec.label.as_deref().map(NSString::from_str);
        view.setPlaceholder(placeholder.as_deref());
        view.setAccessibilityLabel(label.as_deref(), MainThreadMarker::from(&**view));
        if self.content_type.replace(spec.content_type) != spec.content_type {
            set_content_type(&**view, content_type(spec.content_type));
        }
        if self.return_key.replace(spec.return_key_type) != spec.return_key_type {
            set_return_key(view, spec.return_key_type);
        }
        if let Some(target) = target {
            target.ivars().refresh(spec.value, view.markedTextRange().is_some(), |value| set_value(view, value));
        }
    }
}
