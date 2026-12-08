use super::super::super::apple_controls::Apply;
use super::{overlay_parent, place_view};
use crate::os::apple_controls::{Control, Editing, Kind, intrinsic_size};
use dispatch2::{DispatchQueue, MainThreadBound};
use objc2::rc::{Retained, Weak};
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAccessibility, NSControl, NSControlTextEditingDelegate, NSSecureTextField, NSTextContent, NSTextContentType,
    NSTextContentTypeCreditCardNumber, NSTextContentTypeEmailAddress, NSTextContentTypeNewPassword, NSTextContentTypeOneTimeCode,
    NSTextContentTypePassword, NSTextContentTypeStreetAddressLine1, NSTextContentTypeTelephoneNumber, NSTextContentTypeURL,
    NSTextContentTypeUsername, NSTextField, NSTextFieldDelegate, NSTextInputClient, NSTextView, NSView,
};
use objc2_foundation::{NSNotification, NSRange, NSString};
use octara::module::{HostSurface, NativePlacement, NativeViewEmitter};
use octara::module::{NativeControlCommon, PropsDiff};
use octara::native_controls::{NativeControlEvent, NativeTextFieldSpec};
use octara_core::model::{scene::geometry::Size, scene::text::TextContentType, surface::host::capabilities::HostSurfaceKind};

pub(super) struct Field(Retained<NSTextField>);

impl Control for Field {
    const SURFACE: HostSurfaceKind = HostSurfaceKind::MacOs;
    type Parent = NSView;
    type Target = Retained<Delegate>;

    fn parent(surface: HostSurface<'_>) -> Option<&NSView> {
        overlay_parent(surface)
    }

    fn new(main: MainThreadMarker, kind: Kind) -> Self {
        let view = if kind == Kind::SecureField { Retained::into_super(NSSecureTextField::new(main)) } else { NSTextField::new(main) };
        view.setEditable(true);
        view.setSelectable(true);
        view.setAllowsEditingTextAttributes(false);
        view.setUsesSingleLineMode(true);
        Self(view)
    }

    fn mount(&self, main: MainThreadMarker, parent: &NSView, emitter: NativeViewEmitter) -> Option<Self::Target> {
        self.0.setHidden(true);
        // SAFETY: The delegate is initialized with its per-mount state and retained by the instance.
        let target: Retained<Delegate> = unsafe { msg_send![super(main.alloc::<Delegate>().set_ivars(Editing::new(emitter))), init] };
        // SAFETY: This live delegate implements the AppKit text field delegate protocol.
        unsafe { self.0.setDelegate(Some(ProtocolObject::from_ref(&*target))) };
        parent.addSubview(&self.0);
        Some(target)
    }

    fn place(&self, placement: &NativePlacement, target: Option<&Self::Target>) {
        let visible = place_view(&self.0, placement);
        let Some(target) = target else { return };
        if visible && self.0.isEnabled() && target.ivars().queue_focus() {
            let pending = MainThreadBound::new((Weak::new(&*self.0), Weak::new(&**target)), MainThreadMarker::from(&*self.0));
            DispatchQueue::main().exec_async(move || {
                let main = MainThreadMarker::new().expect("main dispatch queue");
                let (view, delegate) = pending.into_inner(main);
                let (Some(view), Some(delegate)) = (view.load(), delegate.load()) else { return };
                if delegate.ivars().take_focus_request()
                    && view.isEnabled()
                    && !view.isHiddenOrHasHiddenAncestor()
                    && let Some(window) = view.window()
                {
                    window.makeFirstResponder(Some(&view));
                    if view.currentEditor().is_some() {
                        delegate.ivars().focused(true);
                    }
                }
            });
        } else if !visible || !self.0.isEnabled() {
            finish(&self.0);
            if self.0.currentEditor().is_none() {
                target.ivars().focused(false);
            }
        }
    }

    fn unmount(&self, target: Option<&Self::Target>) {
        if let Some(target) = target {
            target.ivars().retire();
        }
        // SAFETY: Clear the delegate before ending editing or wiping the pooled field.
        unsafe { self.0.setDelegate(None) };
        finish(&self.0);
        if self.0.currentEditor().is_some() {
            self.0.abortEditing();
        }
        self.0.setStringValue(&NSString::new());
        self.0.setContentType(None);
        self.0.setEnabled(false);
        self.0.setHidden(true);
        self.0.removeFromSuperview();
    }

    fn set_focus(&self, focused: bool) -> bool {
        if focused {
            self.0.isEnabled()
                && !self.0.isHiddenOrHasHiddenAncestor()
                && self.0.window().is_some_and(|window| window.makeFirstResponder(Some(&self.0)) && self.0.currentEditor().is_some())
        } else {
            finish(&self.0);
            self.0.currentEditor().is_none()
        }
    }

    fn text_input_focused(&self) -> Option<bool> {
        Some(self.0.currentEditor().is_some())
    }

    fn measure(&self) -> Option<Size> {
        intrinsic_size(self.0.intrinsicContentSize())
    }
}

fn content_type(kind: TextContentType) -> Option<&'static NSTextContentType> {
    // SAFETY: These are immutable AppKit strings.
    unsafe {
        match kind {
            TextContentType::None => None,
            TextContentType::Username => Some(NSTextContentTypeUsername),
            TextContentType::Password => Some(NSTextContentTypePassword),
            TextContentType::NewPassword => Some(NSTextContentTypeNewPassword),
            TextContentType::OneTimeCode => Some(NSTextContentTypeOneTimeCode),
            TextContentType::Email => Some(NSTextContentTypeEmailAddress),
            TextContentType::Url => Some(NSTextContentTypeURL),
            TextContentType::Telephone => Some(NSTextContentTypeTelephoneNumber),
            TextContentType::CreditCardNumber => Some(NSTextContentTypeCreditCardNumber),
            TextContentType::StreetAddress => Some(NSTextContentTypeStreetAddressLine1),
        }
    }
}

fn composing(view: &NSTextField) -> bool {
    view.currentEditor().and_then(|editor| editor.downcast::<NSTextView>().ok()).is_some_and(|editor| editor.hasMarkedText())
}

fn finish(view: &NSTextField) {
    if view.currentEditor().is_some()
        && let Some(window) = view.window()
    {
        window.makeFirstResponder(None);
    }
}

pub(super) fn set_value(view: &NSTextField, value: &str) {
    let value = NSString::from_str(value);
    if let Some(editor) = view.currentEditor() {
        if *editor.string() != *value {
            let selection = editor.selectedRange();
            let location = selection.location.min(value.length());
            let length = selection.length.min(value.length() - location);
            editor.setString(&value);
            editor.setSelectedRange(NSRange::new(location, length));
        }
    } else if *view.stringValue() != *value {
        view.setStringValue(&value);
    }
}

fn report_change(state: &Editing, view: &NSTextField) {
    if !state.actions.active() {
        return;
    }
    let marked = composing(view);
    if !marked {
        let value = view.currentEditor().map_or_else(|| view.stringValue(), |editor| editor.string());
        state.changed(value.to_string(), false);
    }
    state.apply_pending(marked, |value| set_value(view, value));
}

define_class!(
    // SAFETY: AppKit calls these delegate methods on the main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OctaraSecureFieldDelegate"]
    #[ivars = Editing]
    pub(super) struct Delegate;

    // SAFETY: NSObject supplies these protocol methods.
    unsafe impl NSObjectProtocol for Delegate {}

    // SAFETY: The selectors match AppKit's editing callbacks and use borrowed native objects.
    unsafe impl NSControlTextEditingDelegate for Delegate {
        #[unsafe(method(controlTextDidBeginEditing:))]
        fn began(&self, _: &NSNotification) {
            self.ivars().focused(true);
        }

        #[unsafe(method(controlTextDidChange:))]
        fn changed(&self, notification: &NSNotification) {
            if let Some(view) = notification.object().and_then(|object| object.downcast::<NSTextField>().ok()) {
                report_change(self.ivars(), &view);
            }
        }

        #[unsafe(method(controlTextDidEndEditing:))]
        fn ended(&self, notification: &NSNotification) {
            if let Some(view) = notification.object().and_then(|object| object.downcast::<NSTextField>().ok()) {
                report_change(self.ivars(), &view);
            }
            self.ivars().focused(false);
        }

        #[unsafe(method(control:textView:doCommandBySelector:))]
        fn command(&self, control: &NSControl, editor: &NSTextView, command: Sel) -> bool {
            if command == sel!(insertNewline:)
                && self.ivars().actions.active()
                && !editor.hasMarkedText()
                && let Some(view) = control.downcast_ref::<NSTextField>()
            {
                report_change(self.ivars(), view);
                self.ivars().actions.emit(NativeControlEvent::Submit);
                finish(view);
                if view.currentEditor().is_none() {
                    self.ivars().focused(false);
                }
                true
            } else {
                false
            }
        }
    }

    // SAFETY: The field uses AppKit defaults for the other NSTextFieldDelegate methods.
    unsafe impl NSTextFieldDelegate for Delegate {}
);

impl Apply<NativeTextFieldSpec> for Field {
    fn kind(props: &NativeTextFieldSpec) -> Kind {
        if props.secure { Kind::SecureField } else { Kind::TextField }
    }
    fn apply(&self, diff: PropsDiff<'_, NativeTextFieldSpec>, common: &NativeControlCommon, target: Option<&Self::Target>) {
        let spec = diff.new().clone();
        let view = &self.0;
        view.setEnabled(!common.disabled);
        let placeholder = spec.placeholder.as_deref().map(NSString::from_str);
        let label = spec.label.as_deref().map(NSString::from_str);
        view.setPlaceholderString(placeholder.as_deref());
        view.setAccessibilityLabel(label.as_deref());
        let content = content_type(spec.content_type);
        if view.contentType().as_deref() != content {
            view.setContentType(content);
        }
        if let Some(target) = target {
            target.ivars().refresh(spec.value, composing(view), |value| set_value(view, value));
        }
    }
}
