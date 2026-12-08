use super::wide;
use octara_core::model::surface::effect::HostError;
use std::{ptr, slice};
use windows_sys::Win32::Foundation::{GlobalFree, HWND};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};

const UNICODE_TEXT: u32 = 13;

struct Clipboard;

impl Clipboard {
    fn open(owner: HWND) -> Result<Self, HostError> {
        // SAFETY: The handle is null for reads or identifies a live owner on this thread for writes.
        if unsafe { OpenClipboard(owner) } == 0 { Err(HostError::Busy) } else { Ok(Self) }
    }
}

impl Drop for Clipboard {
    fn drop(&mut self) {
        // SAFETY: The guard is only constructed after a successful OpenClipboard.
        unsafe { CloseClipboard() };
    }
}

pub(super) fn read() -> Result<Option<String>, HostError> {
    let _clipboard = Clipboard::open(ptr::null_mut())?;
    // SAFETY: The guard keeps the clipboard open during access.
    if unsafe { IsClipboardFormatAvailable(UNICODE_TEXT) } == 0 {
        return Ok(None);
    }
    let data = unsafe { GetClipboardData(UNICODE_TEXT) };
    if data.is_null() {
        return Err(HostError::Failed);
    }
    let count = unsafe { GlobalSize(data) } / std::mem::size_of::<u16>();
    let contents = unsafe { GlobalLock(data) }.cast::<u16>();
    if contents.is_null() {
        return Err(HostError::Failed);
    }
    // SAFETY: The retained memory is locked and its byte length bounds this UTF-16 slice.
    let codes = unsafe { slice::from_raw_parts(contents, count) };
    let end = codes.iter().position(|code| *code == 0).unwrap_or(count);
    let text = String::from_utf16_lossy(&codes[..end]);
    unsafe { GlobalUnlock(data) };
    Ok(Some(text))
}

pub(super) fn write(owner: HWND, text: &str) -> Result<(), HostError> {
    let codes = wide(text);
    let bytes = codes.len() * std::mem::size_of::<u16>();
    let _clipboard = Clipboard::open(owner)?;
    // SAFETY: Windows transfers ownership of a movable global allocation on success.
    let data = unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes) };
    if data.is_null() {
        return Err(HostError::Failed);
    }
    let contents = unsafe { GlobalLock(data) }.cast::<u16>();
    if contents.is_null() {
        unsafe { GlobalFree(data) };
        return Err(HostError::Failed);
    }
    // SAFETY: Our unique allocation has room for the entire NUL-terminated sequence.
    unsafe {
        ptr::copy_nonoverlapping(codes.as_ptr(), contents, codes.len());
        GlobalUnlock(data);
    }
    if unsafe { EmptyClipboard() } == 0 || unsafe { SetClipboardData(UNICODE_TEXT, data) }.is_null() {
        unsafe { GlobalFree(data) };
        return Err(HostError::Failed);
    }
    Ok(())
}
