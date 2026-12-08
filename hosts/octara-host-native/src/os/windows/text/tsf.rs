//! Text Services Framework thread and document ownership.

mod store;

use super::{Changes, State};
use std::{cell::RefCell, rc::Rc};
use windows::{
    Win32::{
        Foundation::{LPARAM, WPARAM},
        System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize},
        UI::TextServices::{
            CLSID_TF_ThreadMgr, ITfDocumentMgr, ITfKeystrokeMgr, ITfThreadMgr, TF_POPF_ALL, TS_AS_LAYOUT_CHANGE, TS_AS_SEL_CHANGE,
            TS_AS_TEXT_CHANGE, TS_LC_CHANGE, TS_TEXTCHANGE,
        },
    },
    core::{Interface, Result},
};
use windows_sys::Win32::UI::WindowsAndMessaging::{MSG, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP};

thread_local! {
    static THREAD: RefCell<Option<Rc<Thread>>> = const { RefCell::new(None) };
}

pub(in crate::os::windows) struct Session;

impl Session {
    pub(in crate::os::windows) fn start() -> Self {
        THREAD.with_borrow_mut(|thread| *thread = Thread::new().ok().map(Rc::new));
        Self
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let thread = THREAD.with_borrow_mut(Option::take);
        drop(thread);
    }
}

struct Thread {
    manager: ITfThreadMgr,
    keys: ITfKeystrokeMgr,
    client: u32,
    _apartment: Apartment,
}

impl Thread {
    fn new() -> Result<Self> {
        // SAFETY: TSF owns its context and receives callbacks on the Win32 UI thread.
        let apartment = unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
            Apartment
        };
        unsafe {
            let manager: ITfThreadMgr = CoCreateInstance(&CLSID_TF_ThreadMgr, None, CLSCTX_INPROC_SERVER)?;
            let keys = manager.cast()?;
            let client = manager.Activate()?;
            Ok(Self { manager, keys, client, _apartment: apartment })
        }
    }
}

impl Drop for Thread {
    fn drop(&mut self) {
        // SAFETY: Activation is balanced on the thread that performed it.
        let _ = unsafe { self.manager.Deactivate() };
    }
}

struct Apartment;

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: This guard exists only after a successful CoInitializeEx.
        unsafe { CoUninitialize() };
    }
}

pub(super) struct Document {
    document: ITfDocumentMgr,
    thread: Rc<Thread>,
    access: Rc<store::Access>,
}

impl Document {
    pub(super) fn attach(state: &Rc<State>) -> Option<Self> {
        let thread = THREAD.with_borrow(|thread| thread.clone())?;
        let access = Rc::new(store::Access::default());
        let store = store::TextStore::interface(Rc::downgrade(state), access.clone());
        // SAFETY: The text store and context belong to the same initialized apartment.
        unsafe {
            let document = thread.manager.CreateDocumentMgr().ok()?;
            let mut context = None;
            let mut cookie = 0;
            document.CreateContext(thread.client, 0, &store, &mut context, &mut cookie).ok()?;
            document.Push(context.as_ref()?).ok()?;
            let result = Self { document, thread, access };
            result.thread.manager.SetFocus(&result.document).ok()?;
            Some(result)
        }
    }

    pub(super) fn keys(&self) -> Keys {
        Keys(self.thread.keys.clone())
    }

    pub(super) fn notifications(&self) -> Notifications {
        Notifications(self.access.clone())
    }
}

impl Drop for Document {
    fn drop(&mut self) {
        // SAFETY: These COM references stay in the creating apartment. Clear only our own focus.
        unsafe {
            if self.thread.manager.GetFocus().is_ok_and(|focused| focused == self.document) {
                let _ = self.thread.manager.SetFocus(None::<&ITfDocumentMgr>);
            }
            let _ = self.document.Pop(TF_POPF_ALL);
        }
    }
}

pub(super) struct Keys(ITfKeystrokeMgr);

impl Keys {
    pub(super) fn filter(&self, message: &MSG) -> bool {
        let (w, l) = (WPARAM(message.wParam), LPARAM(message.lParam));
        // SAFETY: The arguments are copied from a message to the focused HWND on this thread.
        unsafe {
            let eaten = match message.message {
                WM_KEYDOWN | WM_SYSKEYDOWN if self.0.TestKeyDown(w, l).is_ok_and(|eaten| eaten.as_bool()) => self.0.KeyDown(w, l),
                WM_KEYUP | WM_SYSKEYUP if self.0.TestKeyUp(w, l).is_ok_and(|eaten| eaten.as_bool()) => self.0.KeyUp(w, l),
                _ => return false,
            };
            eaten.is_ok_and(|eaten| eaten.as_bool())
        }
    }
}

pub(super) struct Notifications(Rc<store::Access>);

impl Notifications {
    pub(super) fn changed(&self, changes: Changes) {
        let Some((sink, mask)) = self.0.sink.borrow().clone() else { return };
        // SAFETY: The sink is retained and no RefCell borrow spans a COM callback.
        unsafe {
            if mask & TS_AS_TEXT_CHANGE != 0
                && let Some((old, new)) = changes.text
            {
                let change = TS_TEXTCHANGE { acpStart: 0, acpOldEnd: old, acpNewEnd: new };
                let _ = sink.OnTextChange(Default::default(), &change);
            }
            if mask & TS_AS_SEL_CHANGE != 0 && changes.selection {
                let _ = sink.OnSelectionChange();
            }
            if mask & TS_AS_LAYOUT_CHANGE != 0 && changes.layout {
                let _ = sink.OnLayoutChange(TS_LC_CHANGE, 0);
            }
        }
    }
}
