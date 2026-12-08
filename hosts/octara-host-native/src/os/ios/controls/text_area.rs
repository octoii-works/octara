//! Multiline UIKit editor with system composition and a native Done accessory.

use super::{
    field::{content_type, set_content_type},
    overlay_parent, place_view,
};
use crate::os::apple_controls::Editing;
use objc2::rc::{Retained, Weak};
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSArray, NSString};
use objc2_ui_kit::{
    NSObjectUIAccessibility, UIBarButtonItem, UIBarButtonSystemItem, UIColor, UIFont, UILabel, UIScrollViewDelegate,
    UIScrollViewKeyboardDismissMode, UITextInput, UITextView, UITextViewDelegate, UIToolbar, UIView,
};
use octara::module::{
    CallTicket, HostSurface, HostSurfaceKind, ModuleDispatcher, ModuleError, NativeControlCommon, NativeId, NativeModifier,
    NativePlacement, NativeSlot, NativeViewEmitter, PropsDiff, TypedNativeView,
};
use octara::native_controls::{ControlProps, NativeControlEvent, NativeTextAreaSpec};

pub(super) struct Area {
    root: Retained<UIView>,
    text: Retained<UITextView>,
    delegate: Retained<Delegate>,
}

struct State {
    editing: Editing,
    text: Weak<UITextView>,
    placeholder: Retained<UILabel>,
}

impl State {
    fn sync_placeholder(&self, text: &UITextView) {
        self.placeholder.setHidden(!text.text().is_empty());
    }

    fn report(&self, text: &UITextView) {
        if !self.editing.actions.active() {
            return;
        }
        let composing = text.markedTextRange().is_some();
        if !composing {
            self.editing.changed(text.text().to_string(), false);
        }
        self.editing.apply_pending(composing, |value| write_text(text, value));
        self.sync_placeholder(text);
    }
}

define_class!(
    // SAFETY: UIKit calls these delegates and targets on its owning thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OctaraNativeTextAreaDelegate"]
    #[ivars = State]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}
    unsafe impl UIScrollViewDelegate for Delegate {}

    // SAFETY: UITextView supplies the editor with UIKit's declared callback signatures.
    unsafe impl UITextViewDelegate for Delegate {
        #[unsafe(method(textViewDidBeginEditing:))]
        fn began(&self, _: &UITextView) {
            self.ivars().editing.focused(true);
        }

        #[unsafe(method(textViewDidChange:))]
        fn changed(&self, text: &UITextView) {
            self.ivars().report(text);
        }

        #[unsafe(method(textViewDidChangeSelection:))]
        fn selection(&self, text: &UITextView) {
            self.ivars().report(text);
        }

        #[unsafe(method(textViewDidEndEditing:))]
        fn ended(&self, text: &UITextView) {
            self.ivars().report(text);
            self.ivars().editing.focused(false);
        }
    }

    impl Delegate {
        #[unsafe(method(octaraTextAreaDone:))]
        fn done(&self, _: &UIBarButtonItem) {
            let state = self.ivars();
            if let Some(text) = state.text.load()
                && text.isFirstResponder()
                && state.editing.actions.active()
            {
                text.unmarkText();
                state.report(&text);
                state.editing.actions.emit(NativeControlEvent::Submit);
                text.resignFirstResponder();
            }
        }
    }
);

fn write_text(text: &UITextView, value: &str) {
    let value = NSString::from_str(value);
    if *text.text() != *value {
        let old = text.selectedTextRange().map(|range| {
            let start = text.beginningOfDocument();
            (text.offsetFromPosition_toPosition(&start, &range.start()), text.offsetFromPosition_toPosition(&start, &range.end()))
        });
        text.setText(Some(&value));
        if let Some((start, end)) = old {
            let base = text.beginningOfDocument();
            let length = value.length() as isize;
            if let (Some(start), Some(end)) = (
                text.positionFromPosition_offset(&base, start.clamp(0, length)),
                text.positionFromPosition_offset(&base, end.clamp(0, length)),
            ) {
                text.setSelectedTextRange(text.textRangeFromPosition_toPosition(&start, &end).as_deref());
            }
        }
    }
}

fn done_accessory(delegate: &Delegate, width: f64, main: MainThreadMarker) -> Retained<UIToolbar> {
    let toolbar = UIToolbar::initWithFrame(main.alloc(), CGRect::new(CGPoint::ZERO, CGSize::new(width.max(44.0), 44.0)));
    // SAFETY: The retained delegate handles the Done button's one-argument selector.
    let (space, done) = unsafe {
        let space =
            UIBarButtonItem::initWithBarButtonSystemItem_target_action(main.alloc(), UIBarButtonSystemItem::FlexibleSpace, None, None);
        let done = UIBarButtonItem::initWithBarButtonSystemItem_target_action(
            main.alloc(),
            UIBarButtonSystemItem::Done,
            Some(delegate),
            Some(sel!(octaraTextAreaDone:)),
        );
        (space, done)
    };
    toolbar.setItems_animated(Some(&NSArray::from_retained_slice(&[space, done])), false);
    toolbar
}

impl TypedNativeView for Area {
    const KIND: &'static str = NativeTextAreaSpec::KIND;
    type Props = NativeTextAreaSpec;
    type Command = ();

    fn supports_slot(surface: HostSurfaceKind, slot: NativeSlot) -> bool {
        surface == HostSurfaceKind::Ios && slot == NativeSlot::Overlay
    }

    fn create(
        surface: HostSurface<'_>,
        _: NativeId,
        _: NativeSlot,
        _: &NativeTextAreaSpec,
        _: &NativeControlCommon,
        _: &[NativeModifier],
        emitter: NativeViewEmitter,
    ) -> Result<Self, ModuleError> {
        let parent = overlay_parent(surface).ok_or(ModuleError::Unavailable)?;
        let main = MainThreadMarker::from(parent);
        let root = UIView::new(main);
        root.setHidden(true);
        let text = UITextView::initWithFrame(main.alloc(), CGRect::ZERO);
        let font = UIFont::systemFontOfSize(UIFont::systemFontSize());
        text.setFont(Some(&font));
        text.setKeyboardDismissMode(UIScrollViewKeyboardDismissMode::Interactive);
        text.setBackgroundColor(Some(&UIColor::secondarySystemBackgroundColor()));
        text.layer().setCornerRadius(8.0);
        let placeholder = UILabel::new(main);
        // SAFETY: Both UIKit objects remain live during the setters.
        unsafe {
            placeholder.setFont(Some(&font));
            placeholder.setTextColor(Some(&UIColor::placeholderTextColor()));
        }
        placeholder.setUserInteractionEnabled(false);
        placeholder.setAccessibilityElementsHidden(true, main);
        root.addSubview(&text);
        root.addSubview(&placeholder);
        parent.addSubview(&root);
        let state = State { editing: Editing::new(emitter), text: Weak::new(&*text), placeholder };
        // SAFETY: The initialized object supplies UITextView's weak delegate.
        let delegate: Retained<Delegate> = unsafe { msg_send![super(main.alloc::<Delegate>().set_ivars(state)), init] };
        unsafe { text.setDelegate(Some(ProtocolObject::from_ref(&*delegate))) };
        Ok(Self { root, text, delegate })
    }

    fn update(&mut self, diff: PropsDiff<'_, NativeTextAreaSpec>, common: &NativeControlCommon, _: &[NativeModifier]) {
        let props = diff.new();
        self.text.setEditable(!common.disabled);
        self.text.setSelectable(!common.disabled);
        if common.disabled {
            self.text.resignFirstResponder();
        }
        let main = self.delegate.mtm();
        let label = props.label.as_deref().map(NSString::from_str);
        self.text.setAccessibilityLabel(label.as_deref(), main);
        let placeholder = props.placeholder.as_deref().map(NSString::from_str);
        if diff.changed(NativeTextAreaSpec::FOCUSED) {
            let requested = props.focused && !common.disabled;
            let accepted = self.set_focus(requested);
            self.delegate.ivars().editing.actions.focus_requested.set(requested && !accepted);
        }
        let state = self.delegate.ivars();
        state.placeholder.setText(placeholder.as_deref());
        if diff.changed(NativeTextAreaSpec::CONTENT_TYPE) {
            set_content_type(&*self.text, content_type(props.content_type));
        }
        if props.accessory != self.text.inputAccessoryView().is_some() {
            let toolbar = props.accessory.then(|| done_accessory(&self.delegate, self.root.bounds().size.width, main));
            self.text.setInputAccessoryView(toolbar.as_ref().map(|toolbar| toolbar as &UIView));
            if self.text.isFirstResponder() {
                self.text.reloadInputViews();
            }
        }
        state.editing.refresh(props.value.clone(), self.text.markedTextRange().is_some(), |value| write_text(&self.text, value));
        state.sync_placeholder(&self.text);
    }

    fn place(&mut self, placement: &NativePlacement) {
        if place_view(&self.root, placement) {
            let bounds = self.root.bounds();
            self.text.setFrame(bounds);
            let inset = self.text.textContainerInset();
            let origin = CGPoint::new(inset.left + 5.0, inset.top);
            let width = (bounds.size.width - inset.left - inset.right - 10.0).max(0.0);
            self.delegate.ivars().placeholder.setFrame(CGRect::new(origin, CGSize::new(width, 22.0)));
        } else {
            self.text.resignFirstResponder();
        }
    }

    fn call(&mut self, _: CallTicket, _: (), _: ModuleDispatcher) {}

    fn set_focus(&mut self, focused: bool) -> bool {
        if focused {
            self.text.isEditable() && self.text.window().is_some() && !self.root.isHidden() && self.text.becomeFirstResponder()
        } else {
            self.text.resignFirstResponder()
        }
    }

    fn text_input_focused(&self) -> Option<bool> {
        Some(self.text.isFirstResponder())
    }

    fn focus_on_place(&self) -> bool {
        self.delegate.ivars().editing.actions.focus_requested.replace(false)
    }
}

impl Drop for Area {
    fn drop(&mut self) {
        self.delegate.ivars().editing.retire();
        // SAFETY: Clearing the weak delegate prevents callbacks during teardown.
        unsafe { self.text.setDelegate(None) };
        self.text.setInputAccessoryView(None);
        self.text.resignFirstResponder();
        self.root.removeFromSuperview();
    }
}
