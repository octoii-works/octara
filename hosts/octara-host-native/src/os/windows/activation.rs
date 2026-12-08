//! Process-local Common Controls 6 activation for applications without an embedded manifest.

use super::{last_error, wide};
use std::{io::Write, os::windows::ffi::OsStrExt};
use windows_sys::Win32::{
    Foundation::{FreeLibrary, HANDLE, HMODULE, INVALID_HANDLE_VALUE},
    System::{
        ApplicationInstallationAndServicing::{ACTCTXW, ActivateActCtx, CreateActCtxW, DeactivateActCtx, ReleaseActCtx},
        LibraryLoader::{GetProcAddress, LoadLibraryW},
    },
    UI::Controls::TASKDIALOGCONFIG,
};

const MANIFEST: &[u8] = br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity version="1.0.0.0" processorArchitecture="*" name="Octara.CommonControls" type="win32"/>
  <dependency><dependentAssembly>
    <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0"
      processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
  </dependentAssembly></dependency>
</assembly>"#;

struct Context {
    handle: HANDLE,
    _manifest: tempfile::TempPath,
}

impl Context {
    fn create() -> Result<Self, String> {
        let mut file = tempfile::Builder::new().prefix("octara-controls-").suffix(".manifest").tempfile().map_err(|e| e.to_string())?;
        file.write_all(MANIFEST).and_then(|()| file.flush()).map_err(|e| e.to_string())?;
        let path = file.into_temp_path();
        let source: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
        let config = ACTCTXW { cbSize: size_of::<ACTCTXW>() as u32, lpSource: source.as_ptr(), ..Default::default() };
        // SAFETY: The XML file and nul-terminated path remain alive through CreateActCtxW.
        let handle = unsafe { CreateActCtxW(&config) };
        if handle == INVALID_HANDLE_VALUE {
            Err(last_error("create Common Controls activation context"))
        } else {
            Ok(Self { handle, _manifest: path })
        }
    }

    fn activate(&self) -> Result<Active, String> {
        let mut cookie = 0;
        // SAFETY: The activation guard is dropped before its context on the same thread.
        if unsafe { ActivateActCtx(self.handle, &mut cookie) } == 0 {
            return Err(last_error("activate Common Controls 6"));
        }
        Ok(Active(cookie))
    }
}

impl Drop for Context {
    fn drop(&mut self) {
        // SAFETY: Context owns this activation handle.
        unsafe { ReleaseActCtx(self.handle) };
    }
}

struct Active(usize);

impl Drop for Active {
    fn drop(&mut self) {
        // SAFETY: This guard owns the active stack entry on the calling thread.
        unsafe { DeactivateActCtx(0, self.0) };
    }
}

struct Library(HMODULE);

impl Drop for Library {
    fn drop(&mut self) {
        // SAFETY: This balances the reference acquired by LoadLibraryW.
        unsafe { FreeLibrary(self.0) };
    }
}

type TaskDialog = unsafe extern "system" fn(*const TASKDIALOGCONFIG, *mut i32, *mut i32, *mut i32) -> i32;

pub(super) fn task_dialog(config: &TASKDIALOGCONFIG) -> Result<i32, String> {
    let context = Context::create()?;
    let _active = context.activate()?;
    // SAFETY: Load through the active side-by-side context so the symbol comes from v6.
    let module = unsafe { LoadLibraryW(wide("comctl32.dll").as_ptr()) };
    if module.is_null() {
        return Err(last_error("load Common Controls 6"));
    }
    let library = Library(module);
    // SAFETY: The module remains loaded through the call.
    let function =
        unsafe { GetProcAddress(library.0, c"TaskDialogIndirect".as_ptr().cast()) }.ok_or_else(|| last_error("load TaskDialogIndirect"))?;
    // SAFETY: This exported symbol is documented to have the TaskDialog signature.
    let function = unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, TaskDialog>(function) };
    let mut result = 0;
    // SAFETY: The caller retains the strings, buttons and callback state pointed to by config.
    let status = unsafe { function(config, &mut result, std::ptr::null_mut(), std::ptr::null_mut()) };
    if status < 0 { Err(format!("TaskDialogIndirect returned HRESULT {status:#010x}")) } else { Ok(result) }
}
