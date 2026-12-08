//! AppKit multiline editing with a native scroll view and text responder.

use super::{overlay_parent, place_view};
use crate::os::apple_controls::Editing;
use objc2::rc::{Retained, Weak};
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAccessibility, NSButton, NSColor, NSScrollView, NSTextDelegate, NSTextField, NSTextInputClient, NSTextView, NSTextViewDelegate,
    NSView,
};
use objc2_foundation::{NSNotification, NSPoint, NSRange, NSRect, NSSize, NSString};
use octara::module::{
    CallTicket, HostSurface, HostSurfaceKind, ModuleDispatcher, ModuleError, NativeControlCommon, NativeId, NativeModifier,
    NativePlacement, NativeSlot, NativeViewEmitter, PropsDiff, TypedNativeView,
};
use octara::native_controls::{ControlProps, NativeControlEvent, NativeTextAreaSpec};

pub(super) struct Area {
    root: Retained<NSView>,
    scroll: Retained<NSScrollView>,
    text: Retained<NSTextView>,
    done: Retained<NSButton>,
    delegate: Retained<Delegate>,
}

struct State {
    editing: Editing,
    text: Weak<NSTextView>,
    placeholder: Retained<Placeholder>,
}

impl State {
    fn sync_placeholder(&self, text: &NSTextView) {
        self.placeholder.setHidden(!text.string().is_empty());
    }

    fn report(&self, text: &NSTextView) {
        if !self.editing.actions.active() {
            return;
        }
        let composing = text.hasMarkedText();
        if !composing {
            self.editing.changed(text.string().to_string(), false);
        }
        self.editing.apply_pending(composing, |value| write_text(text, value));
        self.sync_placeholder(text);
    }
}

define_class!(
    // SAFETY: AppKit installs this passive label on the main thread.
    #[unsafe(super(NSTextField, NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "OctaraTextAreaPlaceholder"]
    struct Placeholder;

    impl Placeholder {
        #[unsafe(method_id(hitTest:))]
        fn hit_test(&self, _: NSPoint) -> Option<Retained<NSView>> {
            None
        }
    }
);

define_class!(
    // SAFETY: The scroll view and Done button deliver their events on AppKit's main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OctaraAppKitTextAreaDelegate"]
    #[ivars = State]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    // SAFETY: NSText supplies the matching notification objects.
    unsafe impl NSTextDelegate for Delegate {
        #[unsafe(method(textDidBeginEditing:))]
        fn began(&self, _: &NSNotification) {
            self.ivars().editing.focused(true);
        }

        #[unsafe(method(textDidChange:))]
        fn changed(&self, _: &NSNotification) {
            if let Some(text) = self.ivars().text.load() {
                self.ivars().report(&text);
            }
        }

        #[unsafe(method(textDidEndEditing:))]
        fn ended(&self, _: &NSNotification) {
            if let Some(text) = self.ivars().text.load() {
                self.ivars().report(&text);
            }
            self.ivars().editing.focused(false);
        }
    }

    unsafe impl NSTextViewDelegate for Delegate {
        #[unsafe(method(textViewDidChangeSelection:))]
        fn selection(&self, _: &NSNotification) {
            if let Some(text) = self.ivars().text.load() {
                self.ivars().report(&text);
            }
        }
    }

    impl Delegate {
        #[unsafe(method(octaraTextAreaDone:))]
        fn done(&self, _: &NSButton) {
            let state = self.ivars();
            if let Some(text) = state.text.load()
                && state.editing.actions.active()
            {
                text.unmarkText();
                state.report(&text);
                state.editing.actions.emit(NativeControlEvent::Submit);
                finish(&text);
            }
        }
    }
);

fn write_text(text: &NSTextView, value: &str) {
    let value = NSString::from_str(value);
    if *text.string() != *value {
        let selection = text.selectedRange();
        let location = selection.location.min(value.length());
        let length = selection.length.min(value.length() - location);
        text.setString(&value);
        text.setSelectedRange(NSRange::new(location, length));
    }
}

fn focused(text: &NSTextView) -> bool {
    text.window()
        .and_then(|window| window.firstResponder())
        .as_deref()
        .is_some_and(|responder| std::ptr::from_ref(responder).cast::<()>() == std::ptr::from_ref(text).cast())
}

fn finish(text: &NSTextView) -> bool {
    !focused(text) || text.window().is_some_and(|window| window.makeFirstResponder(None))
}

impl TypedNativeView for Area {
    const KIND: &'static str = NativeTextAreaSpec::KIND;
    type Props = NativeTextAreaSpec;
    type Command = ();

    fn supports_slot(surface: HostSurfaceKind, slot: NativeSlot) -> bool {
        surface == HostSurfaceKind::MacOs && slot == NativeSlot::Overlay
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
        let root = NSView::initWithFrame(main.alloc(), NSRect::ZERO);
        root.setHidden(true);
        let scroll = NSTextView::scrollableTextView(main);
        let text = scroll.documentView().and_then(|document| document.downcast::<NSTextView>().ok()).ok_or(ModuleError::Unavailable)?;
        text.setRichText(false);
        text.setAllowsUndo(true);
        text.setTextContainerInset(NSSize::new(5.0, 5.0));
        // SAFETY: Both subclasses are initialized on AppKit's owning thread.
        let placeholder: Retained<Placeholder> =
            unsafe { msg_send![super(main.alloc::<Placeholder>().set_ivars(())), initWithFrame: NSRect::ZERO] };
        placeholder.setEditable(false);
        placeholder.setSelectable(false);
        placeholder.setBordered(false);
        placeholder.setDrawsBackground(false);
        placeholder.setTextColor(Some(&NSColor::placeholderTextColor()));
        text.addSubview(&placeholder);
        let state = State { editing: Editing::new(emitter), text: Weak::new(&*text), placeholder };
        let delegate: Retained<Delegate> = unsafe { msg_send![super(main.alloc::<Delegate>().set_ivars(state)), init] };
        // SAFETY: The retained delegate is installed as the weak text delegate and Done target.
        let done = unsafe {
            text.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
            NSButton::buttonWithTitle_target_action(&NSString::from_str("Done"), Some(&*delegate), Some(sel!(octaraTextAreaDone:)), main)
        };
        root.addSubview(&scroll);
        root.addSubview(&done);
        parent.addSubview(&root);
        Ok(Self { root, scroll, text, done, delegate })
    }

    fn update(&mut self, diff: PropsDiff<'_, NativeTextAreaSpec>, common: &NativeControlCommon, _: &[NativeModifier]) {
        let props = diff.new();
        self.text.setEditable(!common.disabled);
        self.text.setSelectable(!common.disabled);
        if common.disabled {
            finish(&self.text);
        }
        let label = props.label.as_deref().map(NSString::from_str);
        self.text.setAccessibilityLabel(label.as_deref());
        self.done.setHidden(!props.accessory);
        self.done.setEnabled(!common.disabled);
        if diff.changed(NativeTextAreaSpec::FOCUSED) {
            let requested = props.focused && !common.disabled;
            let accepted = self.set_focus(requested);
            self.delegate.ivars().editing.actions.focus_requested.set(requested && !accepted);
        }
        let state = self.delegate.ivars();
        state.placeholder.setStringValue(&NSString::from_str(props.placeholder.as_deref().unwrap_or_default()));
        state.editing.refresh(props.value.clone(), self.text.hasMarkedText(), |value| write_text(&self.text, value));
        state.sync_placeholder(&self.text);
        self.layout();
    }

    fn place(&mut self, placement: &NativePlacement) {
        if place_view(&self.root, placement) {
            self.layout();
        } else {
            finish(&self.text);
        }
    }

    fn call(&mut self, _: CallTicket, _: (), _: ModuleDispatcher) {}

    fn set_focus(&mut self, requested: bool) -> bool {
        if requested {
            let focused = self.text.isEditable()
                && !self.root.isHidden()
                && self.text.window().is_some_and(|window| window.makeFirstResponder(Some(&self.text)));
            if focused {
                self.delegate.ivars().editing.focused(true);
            }
            focused
        } else {
            let released = finish(&self.text);
            if released {
                self.delegate.ivars().editing.focused(false);
            }
            released
        }
    }

    fn text_input_focused(&self) -> Option<bool> {
        Some(focused(&self.text))
    }

    fn focus_on_place(&self) -> bool {
        self.delegate.ivars().editing.actions.focus_requested.replace(false)
    }
}

impl Area {
    fn layout(&self) {
        let bounds = self.root.bounds();
        let (w, h) = (bounds.size.width, bounds.size.height);
        let footer = if self.done.isHidden() { 0.0 } else { 29.0_f64.min(h) };
        self.scroll.setFrame(NSRect::new(NSPoint::new(0.0, footer), NSSize::new(w, (h - footer).max(0.0))));
        if footer > 0.0 {
            let width = 66.0_f64.min(w);
            self.done.setFrame(NSRect::new(NSPoint::new(w - width, 0.0), NSSize::new(width, footer)));
        }
        self.delegate.ivars().placeholder.setFrame(NSRect::new(NSPoint::new(10.0, 5.0), NSSize::new((w - 20.0).max(0.0), 20.0)));
    }
}

impl Drop for Area {
    fn drop(&mut self) {
        self.delegate.ivars().editing.retire();
        // SAFETY: The weak targets are removed before the controls leave their view hierarchy.
        unsafe {
            self.text.setDelegate(None);
            self.done.setTarget(None);
        }
        finish(&self.text);
        self.root.removeFromSuperview();
    }
}
