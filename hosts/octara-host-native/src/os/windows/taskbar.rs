//! Shell taskbar state bound to each live HWND.

mod badge;

use super::wide;
use octara_core::model::surface::surface::TaskbarProgress;
use std::{
    cell::{Cell, RefCell},
    ptr,
    rc::{Rc, Weak},
    sync::OnceLock,
};
use windows::{
    Win32::{
        Foundation::HWND as ShellWindow,
        System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize},
        UI::{
            Shell::{ITaskbarList3, TBPF_ERROR, TBPF_INDETERMINATE, TBPF_NOPROGRESS, TBPF_NORMAL, TBPF_PAUSED, TBPFLAG, TaskbarList},
            WindowsAndMessaging::HICON,
        },
    },
    core::PCWSTR,
};
use windows_sys::Win32::{Foundation::HWND, UI::WindowsAndMessaging::RegisterWindowMessageW};

const TOTAL: u64 = 10_000;

pub(super) fn is_button_created(message: u32) -> bool {
    static CREATED: OnceLock<u32> = OnceLock::new();
    // SAFETY: USER32 copies the null-terminated registered message name.
    message != 0 && message == *CREATED.get_or_init(|| unsafe { RegisterWindowMessageW(wide("TaskbarButtonCreated").as_ptr()) })
}

#[derive(Default)]
pub(super) struct Taskbar {
    api: RefCell<Option<Rc<Api>>>,
    badge: RefCell<Option<Rc<str>>>,
    windows: RefCell<Vec<Weak<WindowTaskbar>>>,
}

impl Taskbar {
    pub(super) fn window(self: &Rc<Self>, dpi: u32) -> Rc<WindowTaskbar> {
        let window = Rc::new(WindowTaskbar {
            owner: self.clone(),
            hwnd: Cell::new(ptr::null_mut()),
            closed: Cell::new(false),
            dpi: Cell::new(dpi),
            progress: Cell::new(Progress::None),
            applied_progress: Cell::new(None),
            applied_badge: RefCell::new(None),
        });
        let mut windows = self.windows.borrow_mut();
        windows.retain(|window| window.strong_count() != 0);
        windows.push(Rc::downgrade(&window));
        window
    }

    pub(super) fn set_app_badge(&self, text: Option<&str>) {
        *self.badge.borrow_mut() = text.map(str::trim).filter(|text| !text.is_empty()).map(Rc::from);
        let windows: Vec<_> = self.windows.borrow().iter().filter_map(Weak::upgrade).collect();
        for window in windows {
            window.sync_badge();
        }
    }

    fn api(&self) -> Option<Rc<Api>> {
        if let Some(api) = self.api.borrow().clone() {
            return Some(api);
        }
        let api = Rc::new(Api::new().ok()?);
        *self.api.borrow_mut() = Some(api.clone());
        Some(api)
    }
}

pub(super) struct WindowTaskbar {
    owner: Rc<Taskbar>,
    hwnd: Cell<HWND>,
    closed: Cell<bool>,
    dpi: Cell<u32>,
    progress: Cell<Progress>,
    applied_progress: Cell<Option<Progress>>,
    applied_badge: RefCell<Option<Badge>>,
}

impl WindowTaskbar {
    pub(super) fn ready(&self, hwnd: HWND) {
        if self.closed.get() {
            return;
        }
        // Explorer can recreate the taskbar button for an existing HWND. The
        // replacement starts with no progress or overlay and needs a fresh sync.
        if !self.hwnd.replace(hwnd).is_null() {
            let api = self.owner.api.take();
            drop(api);
        }
        self.applied_progress.set(None);
        self.applied_badge.replace(None);
        self.sync_progress();
        self.sync_badge();
    }

    pub(super) fn set_dpi(&self, dpi: u32) {
        if self.dpi.replace(dpi) != dpi {
            self.sync_badge();
        }
    }

    pub(super) fn set_progress(&self, progress: Option<TaskbarProgress>) {
        self.progress.set(progress.into());
        self.sync_progress();
    }

    pub(super) fn retire(&self) {
        self.closed.set(true);
        let hwnd = self.hwnd.replace(ptr::null_mut());
        let api = self.owner.api.borrow().clone();
        if !hwnd.is_null()
            && let Some(api) = api
        {
            let _ = Progress::None.apply(&api.list, ShellWindow(hwnd));
            let _ = Badge::Cleared.apply(&api.list, ShellWindow(hwnd));
        }
    }

    fn sync_progress(&self) {
        let hwnd = self.hwnd.get();
        let progress = self.progress.get();
        if !hwnd.is_null()
            && self.applied_progress.get() != Some(progress)
            && let Some(api) = self.owner.api()
            && progress.apply(&api.list, ShellWindow(hwnd)).is_ok()
        {
            self.applied_progress.set(Some(progress));
        }
    }

    fn sync_badge(&self) {
        let hwnd = self.hwnd.get();
        if hwnd.is_null() {
            return;
        }
        let badge = self.owner.badge.borrow().clone().map_or(Badge::Cleared, |text| Badge::Text { text, dpi: self.dpi.get() });
        let changed = self.applied_badge.borrow().as_ref() != Some(&badge);
        if changed
            && let Some(api) = self.owner.api()
            && badge.apply(&api.list, ShellWindow(hwnd)).is_ok()
        {
            self.applied_badge.replace(Some(badge));
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Progress {
    None,
    Indeterminate,
    Determinate { flag: TBPFLAG, completed: u64 },
}

impl From<Option<TaskbarProgress>> for Progress {
    fn from(value: Option<TaskbarProgress>) -> Self {
        let (flag, fraction) = match value {
            None => return Self::None,
            Some(TaskbarProgress::Indeterminate) => return Self::Indeterminate,
            Some(TaskbarProgress::Normal(fraction)) => (TBPF_NORMAL, fraction),
            Some(TaskbarProgress::Paused(fraction)) => (TBPF_PAUSED, fraction),
            Some(TaskbarProgress::Error(fraction)) => (TBPF_ERROR, fraction),
        };
        let completed = (f64::from(fraction.clamp(0.0, 1.0)) * TOTAL as f64).round() as u64;
        Self::Determinate { flag, completed }
    }
}

impl Progress {
    fn apply(self, list: &ITaskbarList3, hwnd: ShellWindow) -> windows::core::Result<()> {
        // SAFETY: The app owns the HWND on this thread and has received TaskbarButtonCreated.
        unsafe {
            match self {
                Self::None => list.SetProgressState(hwnd, TBPF_NOPROGRESS),
                Self::Indeterminate => list.SetProgressState(hwnd, TBPF_INDETERMINATE),
                Self::Determinate { flag, completed } => {
                    list.SetProgressValue(hwnd, completed, TOTAL)?;
                    list.SetProgressState(hwnd, flag)
                }
            }
        }
    }
}

#[derive(PartialEq, Eq)]
enum Badge {
    Cleared,
    Text { text: Rc<str>, dpi: u32 },
}

impl Badge {
    fn apply(&self, list: &ITaskbarList3, hwnd: ShellWindow) -> windows::core::Result<()> {
        match self {
            Self::Cleared => {
                // SAFETY: A null icon removes the overlay from this window's taskbar button.
                unsafe { list.SetOverlayIcon(hwnd, HICON::default(), PCWSTR::null()) }
            }
            Self::Text { text, dpi } => {
                let icon = badge::Icon::new(text, *dpi).ok_or_else(windows::core::Error::from_thread)?;
                let description = wide(text);
                // SAFETY: The Shell copies the icon and description during the call.
                unsafe { list.SetOverlayIcon(hwnd, HICON(icon.raw()), PCWSTR(description.as_ptr())) }
            }
        }
    }
}

struct Api {
    list: ITaskbarList3,
    _apartment: Apartment,
}

impl Api {
    fn new() -> windows::core::Result<Self> {
        // SAFETY: Acquire one reference on the host's UI-thread COM apartment.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
        let apartment = Apartment;
        let list: ITaskbarList3 = unsafe { CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER)? };
        unsafe { list.HrInit()? };
        Ok(Self { list, _apartment: apartment })
    }
}

struct Apartment;

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: Balances successful initialization on this UI thread, after releasing ITaskbarList3.
        unsafe { CoUninitialize() };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_keeps_shell_states_and_normalizes_nonfinite_and_out_of_range_fractions() {
        assert_eq!(Progress::from(None), Progress::None);
        assert_eq!(Progress::from(Some(TaskbarProgress::Indeterminate)), Progress::Indeterminate);
        assert_eq!(Progress::from(Some(TaskbarProgress::Normal(0.5))), Progress::Determinate { flag: TBPF_NORMAL, completed: TOTAL / 2 });
        assert_eq!(Progress::from(Some(TaskbarProgress::Paused(-1.0))), Progress::Determinate { flag: TBPF_PAUSED, completed: 0 });
        assert_eq!(Progress::from(Some(TaskbarProgress::Error(2.0))), Progress::Determinate { flag: TBPF_ERROR, completed: TOTAL });
        assert_eq!(Progress::from(Some(TaskbarProgress::Normal(f32::NAN))), Progress::Determinate { flag: TBPF_NORMAL, completed: 0 });
    }
}
