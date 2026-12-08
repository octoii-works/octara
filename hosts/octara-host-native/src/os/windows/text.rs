//! Native IME input and revision-fenced edits for the retained editor.

mod tsf;
pub(super) use tsf::Session as TsfSession;

use crate::os::{ActiveEditorView, PlatformEvent, PlatformSender, WindowTextInput};
use octara::{
    EditorRope, SurfaceId,
    tree::editor::{EditorMirror, EditorSlot},
};
use octara_core::model::{interaction::input::EditorEvent, scene::geometry::Rect, scene::identity::EditorSessionId, scene::text::TextEdit};
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    ops::Range,
    ptr,
    rc::{Rc, Weak},
};
use windows_sys::Win32::{
    Foundation::HWND,
    UI::WindowsAndMessaging::{MSG, WM_KILLFOCUS, WM_SETFOCUS},
};

thread_local! {
    static FOCUSED: RefCell<Weak<State>> = const { RefCell::new(Weak::new()) };
}

pub(super) struct TextInput {
    pub(super) state: Rc<State>,
}

impl TextInput {
    pub(super) fn new(sender: PlatformSender, window: SurfaceId) -> Self {
        Self {
            state: Rc::new(State {
                hwnd: Cell::new(ptr::null_mut()),
                document: RefCell::default(),
                tsf: RefCell::default(),
                sender,
                window,
            }),
        }
    }
}

impl WindowTextInput for TextInput {
    fn sync_text_input(&mut self, active: Option<&ActiveEditorView<'_>>) {
        self.state.sync(active);
    }

    fn is_composing(&self) -> bool {
        self.state.document.borrow().as_ref().is_some_and(|document| document.editor().composition().is_some())
    }

    fn inspect_text_input(&self) -> serde_json::Value {
        serde_json::json!({
            "backend": "tsf",
            "composing": self.is_composing(),
        })
    }
}

pub(super) struct State {
    hwnd: Cell<HWND>,
    document: RefCell<Option<Editing>>,
    tsf: RefCell<Option<tsf::Document>>,
    sender: PlatformSender,
    window: SurfaceId,
}

impl State {
    fn sync(self: &Rc<Self>, active: Option<&ActiveEditorView<'_>>) {
        let Some(active) = active.filter(|_| !self.hwnd.get().is_null()) else {
            self.drop_tsf();
            self.document.borrow_mut().take();
            return;
        };

        let session_changed = self.document.borrow().as_ref().is_none_or(|document| document.session != active.session);
        if session_changed || active.secure {
            self.drop_tsf();
        }

        let changes = {
            let mut document = self.document.borrow_mut();
            if let Some(document) = document.as_mut().filter(|document| document.session == active.session) {
                document.reconcile(active)
            } else {
                *document = Some(Editing::new(active));
                Changes::default()
            }
        };
        // Do not expose secure documents to third-party text services.
        if !active.secure && self.tsf.borrow().is_none() {
            let document = tsf::Document::attach(self);
            *self.tsf.borrow_mut() = document;
        } else {
            let notifications = self.tsf.borrow().as_ref().map(tsf::Document::notifications);
            if let Some(notifications) = notifications {
                notifications.changed(changes);
            }
        }
    }

    fn drop_tsf(&self) {
        // Releasing the context can call its sink, so end the RefCell borrow first.
        let doc = self.tsf.borrow_mut().take();
        drop(doc);
    }

    fn apply(&self, make: impl FnOnce(EditorSessionId, u64) -> EditorEvent) -> bool {
        let event = {
            let mut document = self.document.borrow_mut();
            let Some(document) = document.as_mut() else { return false };
            let event = make(document.session, document.editor().document_rev());
            if !document.current.apply(event.clone()) {
                return false;
            }
            document.predictions.push_back(document.current.clone());
            event
        };
        self.sender.send_event(PlatformEvent::Editor { window: self.window, event });
        true
    }

    fn edit(&self, edit: TextEdit) -> bool {
        self.apply(|session, expected_rev| EditorEvent::Edit { session, expected_rev, edit })
    }

    fn select(&self, selection: (usize, usize)) -> bool {
        self.apply(|session, expected_rev| EditorEvent::Select { session, expected_rev, selection })
    }
}

pub(super) fn message(state: &Rc<State>, hwnd: HWND, message: u32) {
    match message {
        WM_SETFOCUS => {
            state.hwnd.set(hwnd);
            FOCUSED.with_borrow_mut(|focused| *focused = Rc::downgrade(state));
        }
        WM_KILLFOCUS => {
            state.drop_tsf();
            state.hwnd.set(ptr::null_mut());
            state.document.borrow_mut().take();
        }
        _ => {}
    }
}

pub(super) fn filter_message(message: &MSG) -> bool {
    let state = FOCUSED.with_borrow(Weak::upgrade);
    let Some(state) = state.filter(|state| state.hwnd.get() == message.hwnd) else { return false };
    let keys = state.tsf.borrow().as_ref().map(tsf::Document::keys);
    keys.is_some_and(|keys| keys.filter(message))
}

#[derive(Default)]
struct Changes {
    text: Option<(i32, i32)>,
    selection: bool,
    layout: bool,
}

struct Editing {
    session: EditorSessionId,
    current: EditorMirror,
    confirmed: EditorMirror,
    predictions: VecDeque<EditorMirror>,
    caret: Option<Rect>,
}

impl Editing {
    fn new(active: &ActiveEditorView<'_>) -> Self {
        let current = EditorMirror::new(active.editor);
        Self { session: active.session, confirmed: current.clone(), current, predictions: VecDeque::new(), caret: active.caret }
    }

    fn reconcile(&mut self, active: &ActiveEditorView<'_>) -> Changes {
        let accepted = EditorMirror::new(active.editor);
        let layout = self.caret != active.caret;
        self.caret = active.caret;
        if active.editor.document_rev() == self.confirmed.editor().document_rev() && accepted.same_editing_state(&self.confirmed) {
            return Changes { layout, ..Default::default() };
        }
        self.confirmed = accepted.clone();
        if let Some(index) = self
            .predictions
            .iter()
            .position(|next| next.editor().document_rev() == active.editor.document_rev() && next.same_editing_state(&accepted))
        {
            self.predictions.drain(..=index);
            if self.predictions.is_empty() {
                self.current = accepted;
            }
            return Changes { layout, ..Default::default() };
        }

        let old = self.editor();
        let new = accepted.editor();
        let text = (old.displayed_rope() != new.displayed_rope()).then(|| (end_acp(old.displayed_rope()), end_acp(new.displayed_rope())));
        let selection = old.displayed_selection() != new.displayed_selection();
        self.current = accepted;
        self.predictions.clear();
        Changes { text, selection, layout }
    }

    fn editor(&self) -> &EditorSlot {
        self.current.editor()
    }
}

fn end_acp(rope: &EditorRope) -> i32 {
    i32::try_from(rope.byte_to_utf16(rope.len()).unwrap_or(0)).unwrap_or(i32::MAX)
}

fn byte(rope: &EditorRope, offset: i32) -> Option<usize> {
    let (floor, ceiling) = rope.utf16_byte_bounds(usize::try_from(offset).ok()?)?;
    (floor == ceiling).then_some(floor)
}

fn range(rope: &EditorRope, start: i32, end: i32) -> Option<Range<usize>> {
    (start <= end).then(|| Some(byte(rope, start)?..byte(rope, end)?)).flatten()
}

pub(super) fn start_tsf() -> TsfSession {
    TsfSession::start()
}
