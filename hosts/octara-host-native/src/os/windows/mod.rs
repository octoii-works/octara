//! Win32 window ownership and message dispatch on the UI thread.
mod accessibility;
mod activation;
mod backdrop;
mod clipboard;
mod frame;
mod input;
mod loop_state;
mod modals;
mod snap;
pub(crate) mod symbols;
mod taskbar;
mod text;
mod window;

use crate::os::{HostWake, OsHost, OsWindow, OsWindowContext, ShellDriver};
use octara::{SurfaceId, SurfaceOptions, module::HostSurfaceKind};
use octara_core::model::{
    surface::clipboard::{ClipboardItem, ClipboardKinds},
    surface::effect::HostError,
    surface::host::capabilities::HostCapabilities,
    theme::{Color, ColorScheme, rgb},
};
use std::{ptr::null, rc::Rc, sync::Arc};
use windows_sys::Win32::{
    Foundation::HWND,
    UI::{Input::KeyboardAndMouse::GetActiveWindow, Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
};

pub(super) const SURFACE_KIND: HostSurfaceKind = HostSurfaceKind::Windows;

pub(super) fn create() -> Box<dyn OsHost> {
    Box::new(WindowsHost { wake: Arc::default(), taskbar: Rc::default() })
}

pub(super) fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().map(|code| if code == 0 { 0xfffd } else { code }).chain([0]).collect()
}

pub(super) fn last_error(operation: &str) -> String {
    format!("{operation}: {}", std::io::Error::last_os_error())
}

struct WindowsHost {
    wake: Arc<loop_state::Wake>,
    taskbar: Rc<taskbar::Taskbar>,
}

impl OsHost for WindowsHost {
    fn run(self: Box<Self>, driver: Box<dyn ShellDriver>) -> Result<(), String> {
        loop_state::run(self, driver)
    }

    fn wake(&self) -> HostWake {
        let wake = self.wake.clone();
        Arc::new(move || wake.post())
    }

    fn follows_window_focus(&self) -> bool {
        true
    }

    fn capabilities(&self) -> HostCapabilities {
        HostCapabilities {
            native_popup_menu: true,
            native_alert: true,
            native_symbols: symbols::WindowsSymbols::discover().available(),
            ..HostCapabilities::for_surface(SURFACE_KIND)
        }
    }

    fn color_scheme(&self) -> Option<ColorScheme> {
        backdrop::color_scheme()
    }

    fn accent_color(&self) -> Option<Color> {
        use windows_sys::Win32::Graphics::Dwm::DwmGetColorizationColor;
        let mut color = 0;
        let mut opaque = 0;
        // SAFETY: DWM writes the ARGB value and opacity flag to this call's storage.
        (unsafe { DwmGetColorizationColor(&mut color, &mut opaque) } >= 0).then(|| rgb(color))
    }

    fn create_window(
        &mut self,
        id: SurfaceId,
        options: &SurfaceOptions,
        context: OsWindowContext<'_>,
    ) -> Result<Box<dyn OsWindow>, String> {
        Ok(Box::new(window::Window::new(id, options, context, &self.taskbar)?))
    }

    fn set_app_badge(&mut self, badge: Option<&str>) {
        self.taskbar.set_app_badge(badge);
    }

    fn open_url(&mut self, url: &str) {
        let url = wide(url);
        // SAFETY: The verb and URL remain alive for the synchronous call.
        unsafe { ShellExecuteW(std::ptr::null_mut(), wide("open").as_ptr(), url.as_ptr(), null(), null(), SW_SHOWNORMAL) };
    }

    fn read_clipboard(&mut self, accept: ClipboardKinds) -> Option<Vec<ClipboardItem>> {
        clipboard_items(accept).ok()
    }

    fn write_clipboard(&mut self, items: &[ClipboardItem]) -> Result<(), HostError> {
        let owner = unsafe { GetActiveWindow() };
        let owner = if owner.is_null() { loop_state::clipboard_owner() } else { owner };
        clipboard_write(owner, items)
    }
}

fn clipboard_items(accept: ClipboardKinds) -> Result<Vec<ClipboardItem>, HostError> {
    if accept.contains(ClipboardKinds::TEXT) {
        return clipboard::read().map(|text| text.into_iter().map(ClipboardItem::Text).collect());
    }
    Ok(Vec::new())
}

fn clipboard_write(owner: HWND, items: &[ClipboardItem]) -> Result<(), HostError> {
    let text = items
        .iter()
        .find_map(|item| match item {
            ClipboardItem::Text(text) => Some(text.as_str()),
            _ => None,
        })
        .ok_or(HostError::Unavailable)?;
    clipboard::write(owner, text)
}
