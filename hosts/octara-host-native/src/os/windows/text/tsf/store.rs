//! A plain-text ACP store. TSF arguments use UTF-16 code units; Octara edits use UTF-8 bytes.

use super::super::{State, end_acp, range};
use octara::tree::editor::EditorSlot;
use octara_core::model::scene::text::TextEdit;
use std::{
    cell::{Cell, RefCell},
    mem::MaybeUninit,
    ptr,
    rc::{Rc, Weak},
    slice,
};
use windows::{
    Win32::{
        Foundation::{E_FAIL, E_INVALIDARG, E_NOTIMPL, E_POINTER, HWND, POINT, RECT, S_OK},
        System::{
            Com::{FORMATETC, IDataObject},
            Ole::CONNECT_E_NOCONNECTION,
        },
        UI::TextServices::*,
    },
    core::{BOOL, Error, GUID, HRESULT, IUnknown, Interface, PCWSTR, PWSTR, Ref, Result, implement},
};
use windows_sys::Win32::Graphics::Gdi::ClientToScreen;

const VIEW: u32 = 0;

#[derive(Default)]
pub(super) struct Access {
    pub(super) sink: RefCell<Option<(ITextStoreACPSink, u32)>>,
    lock: Cell<u32>,
    deferred: Cell<u32>,
    composing: Cell<bool>,
}

#[implement(ITextStoreACP, ITfContextOwnerCompositionSink)]
pub(super) struct TextStore {
    state: Weak<State>,
    access: Rc<Access>,
}

impl TextStore {
    pub(super) fn interface(state: Weak<State>, access: Rc<Access>) -> ITextStoreACP {
        Self { state, access }.into()
    }

    fn state(&self) -> Result<Rc<State>> {
        self.state.upgrade().ok_or_else(|| TF_E_DISCONNECTED.into())
    }

    fn require_lock(&self, flags: TEXT_STORE_LOCK_FLAGS) -> Result<()> {
        if self.access.lock.get() & flags.0 == flags.0 { Ok(()) } else { Err(TS_E_NOLOCK.into()) }
    }

    fn read<R>(&self, read: impl FnOnce(&EditorSlot) -> Result<R>) -> Result<R> {
        let state = self.state()?;
        let document = state.document.borrow();
        let document = document.as_ref().ok_or(TF_E_DISCONNECTED)?;
        read(document.editor())
    }

    fn replace(&self, start: i32, end: i32, text: String) -> Result<TS_TEXTCHANGE> {
        let state = self.state()?;
        let new_end = units(&text).checked_add(start).ok_or(TS_E_INVALIDPOS)?;
        let edit = self.read(|editor| {
            let rope = editor.displayed_rope();
            let replacement = range(rope, start, end).ok_or(TS_E_INVALIDPOS)?;
            if !self.access.composing.get() {
                return Ok(TextEdit::Insert { text, replacement: Some(replacement) });
            }
            let marked = editor.composition().map(|mark| mark.marked()).unwrap_or_else(|| replacement.clone());
            let start = marked.start.min(replacement.start);
            let end = marked.end.max(replacement.end);
            let before = rope.as_str().get(start..replacement.start).ok_or(TS_E_INVALIDPOS)?;
            let after = rope.as_str().get(replacement.end..end).ok_or(TS_E_INVALIDPOS)?;
            let caret = before.len() + text.len();
            let text = format!("{before}{text}{after}");
            Ok(TextEdit::Mark { text, selection: Some(caret..caret), replacement: Some(start..end), clauses: Default::default() })
        })?;
        state.edit(edit);
        Ok(TS_TEXTCHANGE { acpStart: start, acpOldEnd: end, acpNewEnd: new_end })
    }
}

impl ITextStoreACP_Impl for TextStore_Impl {
    fn AdviseSink(&self, riid: *const GUID, unknown: Ref<IUnknown>, mask: u32) -> Result<()> {
        // SAFETY: COM supplies a readable IID for the duration of the call.
        if unsafe { read(riid)? } != ITextStoreACPSink::IID {
            return Err(TS_E_NOINTERFACE.into());
        }
        let unknown = unknown.ok()?;
        let sink: ITextStoreACPSink = unknown.cast()?;
        let mut retained = self.access.sink.borrow_mut();
        if retained.as_ref().is_some_and(|(prior, _)| prior != &sink) {
            return Err(E_FAIL.into());
        }
        *retained = Some((sink, mask));
        Ok(())
    }

    fn UnadviseSink(&self, unknown: Ref<IUnknown>) -> Result<()> {
        let sink: ITextStoreACPSink = unknown.ok()?.cast()?;
        let retained = self.access.sink.borrow_mut().take();
        if retained.as_ref().is_some_and(|(prior, _)| prior == &sink) {
            Ok(())
        } else {
            *self.access.sink.borrow_mut() = retained;
            Err(CONNECT_E_NOCONNECTION.into())
        }
    }

    fn RequestLock(&self, flags: u32) -> Result<HRESULT> {
        let Some((sink, _)) = self.access.sink.borrow().clone() else { return Err(E_FAIL.into()) };
        if self.access.lock.get() != 0 {
            if flags & TS_LF_SYNC != 0 {
                return Ok(TS_E_SYNCHRONOUS);
            }
            self.access.deferred.set(self.access.deferred.get() | (flags & TS_LF_READWRITE.0));
            return Ok(TS_S_ASYNC);
        }

        let mut next = flags & TS_LF_READWRITE.0;
        let mut first = None;
        // SAFETY: After releasing all RefCell borrows, TSF may synchronously query this store under the lock.
        // A request to upgrade a read lock is deferred until the sink returns from its current grant.
        while next != 0 {
            self.access.lock.set(next);
            let result = unsafe { sink.OnLockGranted(TEXT_STORE_LOCK_FLAGS(next)) };
            self.access.lock.set(0);
            first.get_or_insert_with(|| result.map_or_else(|error| error.code(), |()| S_OK));
            next = self.access.deferred.replace(0);
        }
        Ok(first.unwrap_or(S_OK))
    }

    fn GetStatus(&self) -> Result<TS_STATUS> {
        Ok(TS_STATUS { dwDynamicFlags: 0, dwStaticFlags: TS_SS_NOHIDDENTEXT })
    }

    fn QueryInsert(&self, start: i32, end: i32, _: u32, first: *mut i32, last: *mut i32) -> Result<()> {
        self.read(|editor| {
            range(editor.displayed_rope(), start, end).ok_or(TS_E_INVALIDPOS)?;
            // SAFETY: Required result positions are writable for this call.
            unsafe {
                write(first, start)?;
                write(last, end)
            }
        })
    }

    fn GetSelection(&self, index: u32, count: u32, selection: *mut TS_SELECTION_ACP, fetched: *mut u32) -> Result<()> {
        self.require_lock(TS_LF_READ)?;
        // SAFETY: The caller supplies the output counter and a buffer of count entries.
        unsafe { write(fetched, 0)? };
        if count == 0 {
            return Ok(());
        }
        if index != TS_DEFAULT_SELECTION && index != 0 {
            return Err(TS_E_NOSELECTION.into());
        }
        let selection_value = self.read(|editor| {
            let (anchor, caret) = editor.displayed_selection().ok_or(TS_E_NOSELECTION)?;
            let rope = editor.displayed_rope();
            let acp = |byte| rope.byte_to_utf16(byte).and_then(|offset| i32::try_from(offset).ok()).ok_or(TS_E_INVALIDPOS);
            Ok(TS_SELECTION_ACP {
                acpStart: acp(anchor.min(caret))?,
                acpEnd: acp(anchor.max(caret))?,
                style: TS_SELECTIONSTYLE { ase: if caret < anchor { TS_AE_START } else { TS_AE_END }, fInterimChar: false.into() },
            })
        })?;
        // SAFETY: At least one selection slot is available.
        unsafe {
            write(selection, selection_value)?;
            write(fetched, 1)
        }
    }

    fn SetSelection(&self, count: u32, selection: *const TS_SELECTION_ACP) -> Result<()> {
        self.require_lock(TS_LF_READWRITE)?;
        if count != 1 {
            return Err(E_INVALIDARG.into());
        }
        // SAFETY: The interface supplies one initialized selection record.
        let selection = unsafe { read(selection)? };
        let proposed = self.read(|editor| {
            let bytes = range(editor.displayed_rope(), selection.acpStart, selection.acpEnd).ok_or(TS_E_INVALIDPOS)?;
            Ok(if selection.style.ase == TS_AE_START { (bytes.end, bytes.start) } else { (bytes.start, bytes.end) })
        })?;
        self.state()?.select(proposed);
        Ok(())
    }

    fn GetText(
        &self,
        start: i32,
        end: i32,
        plain: PWSTR,
        requested: u32,
        plain_count: *mut u32,
        runs: *mut TS_RUNINFO,
        requested_runs: u32,
        run_count: *mut u32,
        next: *mut i32,
    ) -> Result<()> {
        self.require_lock(TS_LF_READ)?;
        let text: Vec<u16> = self.read(|editor| Ok(editor.displayed_rope().as_str().encode_utf16().collect()))?;
        let start = usize::try_from(start).map_err(|_| TS_E_INVALIDPOS)?;
        let end = if end == -1 { text.len() } else { usize::try_from(end).map_err(|_| TS_E_INVALIDPOS)? };
        let text = text.get(start..end).ok_or(TS_E_INVALIDPOS)?;
        let plain_len = text.len().min(requested as usize);
        let represented = if requested == 0 && requested_runs != 0 { text.len() } else { plain_len };
        let run_len = u32::from(requested_runs != 0 && represented != 0);
        if plain_len != 0 && plain.is_null() {
            return Err(E_POINTER.into());
        }
        // SAFETY: COM supplies requested writable code units and requested_runs writable entries.
        unsafe {
            if plain_len != 0 {
                ptr::copy_nonoverlapping(text.as_ptr(), plain.0, plain_len);
            }
            if run_len != 0 {
                write(runs, TS_RUNINFO { uCount: represented as u32, r#type: TS_RT_PLAIN })?;
            }
            write(plain_count, plain_len as u32)?;
            write(run_count, run_len)?;
            write(next, i32::try_from(start + represented).map_err(|_| TS_E_INVALIDPOS)?)
        }
    }

    fn SetText(&self, _: u32, start: i32, end: i32, input: &PCWSTR, count: u32) -> Result<TS_TEXTCHANGE> {
        self.require_lock(TS_LF_READWRITE)?;
        // SAFETY: COM supplies the explicit number of readable UTF-16 code units.
        let text = unsafe { read_text(*input, count)? };
        self.replace(start, end, text)
    }

    fn GetFormattedText(&self, _: i32, _: i32) -> Result<IDataObject> {
        Err(E_NOTIMPL.into())
    }

    fn GetEmbedded(&self, _: i32, _: *const GUID, _: *const GUID) -> Result<IUnknown> {
        Err(TS_E_NOOBJECT.into())
    }

    fn QueryInsertEmbedded(&self, _: *const GUID, _: *const FORMATETC) -> Result<BOOL> {
        Ok(false.into())
    }

    fn InsertEmbedded(&self, _: u32, _: i32, _: i32, _: Ref<IDataObject>) -> Result<TS_TEXTCHANGE> {
        Err(E_NOTIMPL.into())
    }

    fn InsertTextAtSelection(
        &self,
        flags: u32,
        input: &PCWSTR,
        count: u32,
        first: *mut i32,
        last: *mut i32,
        change: *mut TS_TEXTCHANGE,
    ) -> Result<()> {
        self.require_lock(if flags & TS_IAS_QUERYONLY != 0 { TS_LF_READ } else { TS_LF_READWRITE })?;
        let (start, end) = self.read(|editor| {
            let (anchor, caret) = editor.displayed_selection().ok_or(TS_E_NOSELECTION)?;
            let rope = editor.displayed_rope();
            let acp = |byte| rope.byte_to_utf16(byte).and_then(|offset| i32::try_from(offset).ok()).ok_or(TS_E_INVALIDPOS);
            Ok((acp(anchor.min(caret))?, acp(anchor.max(caret))?))
        })?;
        // SAFETY: Optional results, when nonnull, are writable.
        unsafe {
            if flags & TS_IAS_QUERYONLY != 0 {
                write_optional(first, start);
                write_optional(last, end);
            } else {
                let change_value = self.replace(start, end, read_text(*input, count)?)?;
                write_optional(change, change_value);
                if flags & TS_IAS_NOQUERY == 0 {
                    write_optional(first, change_value.acpStart);
                    write_optional(last, change_value.acpNewEnd);
                }
            }
        }
        Ok(())
    }

    fn InsertEmbeddedAtSelection(&self, _: u32, _: Ref<IDataObject>, _: *mut i32, _: *mut i32, _: *mut TS_TEXTCHANGE) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn RequestSupportedAttrs(&self, _: u32, _: u32, _: *const GUID) -> Result<()> {
        Ok(())
    }

    fn RequestAttrsAtPosition(&self, _: i32, _: u32, _: *const GUID, _: u32) -> Result<()> {
        Ok(())
    }

    fn RequestAttrsTransitioningAtPosition(&self, _: i32, _: u32, _: *const GUID, _: u32) -> Result<()> {
        Ok(())
    }

    fn FindNextAttrTransition(
        &self,
        _: i32,
        halt: i32,
        _: u32,
        _: *const GUID,
        _: u32,
        next: *mut i32,
        found: *mut BOOL,
        offset: *mut i32,
    ) -> Result<()> {
        // SAFETY: These required output slots are writable.
        unsafe {
            write(next, halt)?;
            write(found, false.into())?;
            write(offset, 0)
        }
    }

    fn RetrieveRequestedAttrs(&self, _: u32, _: *mut TS_ATTRVAL, fetched: *mut u32) -> Result<()> {
        // SAFETY: No attributes are exposed by this plain text store.
        unsafe { write(fetched, 0) }
    }

    fn GetEndACP(&self) -> Result<i32> {
        self.require_lock(TS_LF_READ)?;
        self.read(|editor| Ok(end_acp(editor.displayed_rope())))
    }

    fn GetActiveView(&self) -> Result<u32> {
        Ok(VIEW)
    }

    fn GetACPFromPoint(&self, view: u32, _: *const POINT, _: u32) -> Result<i32> {
        check_view(view)?;
        Err(TS_E_INVALIDPOINT.into())
    }

    fn GetTextExt(&self, view: u32, start: i32, end: i32, rect: *mut RECT, clipped: *mut BOOL) -> Result<()> {
        self.require_lock(TS_LF_READ)?;
        check_view(view)?;
        self.read(|editor| {
            range(editor.displayed_rope(), start, end).ok_or(TS_E_INVALIDPOS)?;
            Ok(())
        })?;
        let state = self.state()?;
        let caret = state.document.borrow().as_ref().and_then(|document| document.caret).ok_or(TS_E_NOLAYOUT)?;
        let hwnd = state.hwnd.get();
        let scale = super::super::super::window::scale(hwnd);
        let mut origin = windows_sys::Win32::Foundation::POINT::default();
        // SAFETY: ClientToScreen fills a valid point for the live target window.
        if unsafe { ClientToScreen(hwnd, &mut origin) } == 0 {
            return Err(TS_E_NOLAYOUT.into());
        }
        let left = origin.x.saturating_add((caret.x * scale).round() as i32);
        let top = origin.y.saturating_add((caret.y * scale).round() as i32);
        let right = left.saturating_add(((caret.w * scale).round() as i32).max(1));
        let bottom = top.saturating_add(((caret.h * scale).round() as i32).max(1));
        // SAFETY: The rectangle and clipping flag are required writable outputs.
        unsafe {
            write(rect, RECT { left, top, right, bottom })?;
            write(clipped, false.into())
        }
    }

    fn GetScreenExt(&self, view: u32) -> Result<RECT> {
        check_view(view)?;
        let hwnd = self.state()?.hwnd.get();
        let mut rect = MaybeUninit::<windows_sys::Win32::Foundation::RECT>::uninit();
        // SAFETY: GetClientRect initializes RECT when successful.
        if unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd, rect.as_mut_ptr()) } == 0 {
            return Err(TS_E_NOLAYOUT.into());
        }
        let rect = unsafe { rect.assume_init() };
        let mut origin = windows_sys::Win32::Foundation::POINT::default();
        // SAFETY: The rectangle was just read from this HWND.
        if unsafe { ClientToScreen(hwnd, &mut origin) } == 0 {
            return Err(TS_E_NOLAYOUT.into());
        }
        Ok(RECT { left: origin.x, top: origin.y, right: origin.x + rect.right, bottom: origin.y + rect.bottom })
    }

    fn GetWnd(&self, view: u32) -> Result<HWND> {
        check_view(view)?;
        Ok(HWND(self.state()?.hwnd.get()))
    }
}

impl ITfContextOwnerCompositionSink_Impl for TextStore_Impl {
    fn OnStartComposition(&self, _: Ref<ITfCompositionView>) -> Result<BOOL> {
        let ready = self.state().is_ok_and(|state| state.document.borrow().is_some());
        self.access.composing.set(ready);
        Ok(ready.into())
    }

    fn OnUpdateComposition(&self, _: Ref<ITfCompositionView>, _: Ref<ITfRange>) -> Result<()> {
        Ok(())
    }

    fn OnEndComposition(&self, _: Ref<ITfCompositionView>) -> Result<()> {
        self.access.composing.set(false);
        self.state()?.edit(TextEdit::Unmark);
        Ok(())
    }
}

fn check_view(view: u32) -> Result<()> {
    if view == VIEW { Ok(()) } else { Err(E_INVALIDARG.into()) }
}

fn units(text: &str) -> i32 {
    i32::try_from(text.encode_utf16().count()).unwrap_or(i32::MAX)
}

// COM owns the indicated buffer; callers validate the accompanying length and call lifetime.
unsafe fn read<T: Copy>(pointer: *const T) -> Result<T> {
    unsafe { pointer.as_ref() }.copied().ok_or(Error::from_hresult(E_POINTER))
}

unsafe fn write<T>(pointer: *mut T, value: T) -> Result<()> {
    if pointer.is_null() {
        return Err(E_POINTER.into());
    }
    unsafe { pointer.write(value) };
    Ok(())
}

unsafe fn write_optional<T>(pointer: *mut T, value: T) {
    if !pointer.is_null() {
        unsafe { pointer.write(value) };
    }
}

unsafe fn read_text(input: PCWSTR, count: u32) -> Result<String> {
    if count == 0 {
        return Ok(String::new());
    }
    if input.is_null() {
        return Err(E_POINTER.into());
    }
    let input = unsafe { slice::from_raw_parts(input.0, count as usize) };
    Ok(String::from_utf16_lossy(input))
}
