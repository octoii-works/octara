use super::{
    SURFACE_KIND,
    accessibility::Accessibility,
    backdrop::{self, Backdrop},
    frame::outer_rect,
    input, last_error,
    loop_state::NestedLoop,
    modals::{self, Modals, Queue},
    snap::MaximizeRegion,
    taskbar::{self, Taskbar, WindowTaskbar},
    text, wide,
};
use crate::os::{
    OsWindow, OsWindowContext, PlatformEvent, PlatformSender, RequestCleanup, WindowChromeHost, WindowModals, WindowTextInput,
};
use octara::module::CallTicket;
use octara::{
    SurfaceId, SurfaceOptions,
    module::{HostSurface, RawNativeSurface},
};
use octara_core::model::{
    interaction::input::CursorStyle,
    scene::{
        geometry::{Point, Rect, Size, SurfaceViewport},
        identity::FrameStamp,
    },
    surface::effect::{HostError, HostOutcome, PlatformService},
    surface::surface::{SurfaceGeometry, SurfaceGeometryRequest, WindowLevel},
    surface::{
        material::MaterialPlacement,
        surface::{StatusBarStyle, SurfaceChrome, WindowMaterial},
    },
    theme::ColorScheme,
};
use raw_window_handle::{RawDisplayHandle, RawWindowHandle, Win32WindowHandle, WindowsDisplayHandle};
use std::{
    cell::{Cell, RefCell},
    mem::{size_of, zeroed},
    num::NonZeroIsize,
    ptr,
    rc::Rc,
    sync::OnceLock,
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::Gdi::{ClientToScreen, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow, ValidateRect},
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        HiDpi::{GetDpiForSystem, GetDpiForWindow},
        WindowsAndMessaging::*,
    },
};

pub(super) struct WindowState {
    accessibility: Accessibility,
    pub(super) id: SurfaceId,
    pub(super) sender: PlatformSender,
    pub(super) pressed: Cell<Option<octara_core::model::interaction::input::Button>>,
    pub(super) tracking: Cell<bool>,
    pub(super) high_surrogate: Cell<Option<u16>>,
    pub(super) text: Rc<text::State>,
    modals: Rc<Queue>,
    resize_loop: RefCell<Option<NestedLoop>>,
    extended_caption: bool,
    dpi: Cell<u32>,
    live_resize: Cell<bool>,
    maximize: MaximizeRegion,
    taskbar: Rc<WindowTaskbar>,
    cursor: Cell<HCURSOR>,
    min: Option<Size>,
    max: Option<Size>,
}

impl WindowState {
    pub(super) fn scale(&self) -> f32 {
        self.dpi.get().max(1) as f32 / 96.0
    }

    pub(super) fn frame_message(&self, hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        if self.extended_caption && (unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) } as u32) & WS_CAPTION == WS_CAPTION {
            super::frame::message(hwnd, self.dpi.get(), message, w, l)
        } else {
            None
        }
    }
}

pub(super) struct Window {
    hwnd: HWND,
    state: Rc<WindowState>,
    text: text::TextInput,
    start_maximized: bool,
    modals: Modals,
    fullscreen: Option<(u32, RECT)>,
    backdrop: Backdrop,
}

impl Window {
    pub(super) fn new(
        id: SurfaceId,
        options: &SurfaceOptions,
        context: OsWindowContext<'_>,
        taskbar: &Rc<Taskbar>,
    ) -> Result<Self, String> {
        register()?;
        // SAFETY: These are process DPI and shared operating-system cursor resources.
        let dpi = unsafe { GetDpiForSystem() }.max(1);
        let cursor = unsafe { LoadCursorW(ptr::null_mut(), IDC_ARROW) };
        let text = text::TextInput::new(context.sender.clone(), id);
        let state = Rc::new(WindowState {
            accessibility: Accessibility::new(id, context.sender.clone(), &options.presentation.title),
            text: text.state.clone(),
            modals: Rc::new(Queue::new(id, context.sender.clone())),
            resize_loop: RefCell::default(),
            extended_caption: matches!(options.titlebar, octara_core::model::surface::surface::TitlebarStyle::HiddenInset { .. }),
            id,
            sender: context.sender.clone(),
            pressed: Cell::new(None),
            tracking: Cell::new(false),
            high_surrogate: Cell::new(None),
            dpi: Cell::new(dpi),
            live_resize: Cell::new(false),
            maximize: MaximizeRegion::default(),
            taskbar: taskbar.window(dpi),
            cursor: Cell::new(cursor),
            min: options.min_size,
            max: options.max_size,
        });
        let mut style = WS_OVERLAPPEDWINDOW;
        if !options.resizable {
            style &= !(WS_THICKFRAME | WS_MAXIMIZEBOX);
        }
        let outer = outer_rect(options.viewport.size, style, dpi, state.extended_caption);
        let origin = options
            .position
            .map(|p| ((p.x * state.scale()) as i32 + outer.left, (p.y * state.scale()) as i32 + outer.top))
            .unwrap_or((CW_USEDEFAULT, CW_USEDEFAULT));
        let title = wide(&options.presentation.title);
        let class = wide("OctaraWin32Window");
        // SAFETY: The registered class copies the title, and the window state stays allocated through destruction.
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                class.as_ptr(),
                title.as_ptr(),
                style,
                origin.0,
                origin.1,
                outer.right - outer.left,
                outer.bottom - outer.top,
                ptr::null_mut(),
                ptr::null_mut(),
                GetModuleHandleW(ptr::null()),
                Rc::as_ptr(&state).cast(),
            )
        };
        if hwnd.is_null() {
            return Err(last_error("create Win32 window"));
        }
        state.accessibility.attach(hwnd);
        let actual_dpi = unsafe { GetDpiForWindow(hwnd) }.max(1);
        state.dpi.set(actual_dpi);
        state.taskbar.set_dpi(actual_dpi);
        if state.extended_caption {
            super::frame::extend(hwnd, actual_dpi);
        }
        if actual_dpi != dpi {
            let outer = outer_rect(options.viewport.size, style, actual_dpi, state.extended_caption);
            unsafe {
                SetWindowPos(
                    hwnd,
                    ptr::null_mut(),
                    0,
                    0,
                    outer.right - outer.left,
                    outer.bottom - outer.top,
                    SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
        }
        let modals = Modals::new(hwnd, state.modals.clone());
        let mut window =
            Self { hwnd, state, text, start_maximized: options.maximized, modals, fullscreen: None, backdrop: Backdrop::default() };
        window.apply_presentation(
            &options.presentation.title,
            options.presentation.theme.scheme,
            options.presentation.material,
            options.presentation.status_bar,
            options.presentation.level,
        );
        Ok(window)
    }

    fn set_fullscreen(&mut self, fullscreen: bool) {
        if fullscreen == self.fullscreen.is_some() {
            return;
        }
        // SAFETY: This window is live on the main thread. Frame changes preserve its HWND.
        unsafe {
            if let Some((style, rect)) = self.fullscreen.take() {
                SetWindowLongPtrW(self.hwnd, GWL_STYLE, style as isize);
                SetWindowPos(
                    self.hwnd,
                    ptr::null_mut(),
                    rect.left,
                    rect.top,
                    rect.right - rect.left,
                    rect.bottom - rect.top,
                    SWP_NOZORDER | SWP_FRAMECHANGED | SWP_NOACTIVATE,
                );
            } else {
                let mut previous: RECT = zeroed();
                GetWindowRect(self.hwnd, &mut previous);
                let style = GetWindowLongPtrW(self.hwnd, GWL_STYLE) as u32;
                let mut monitor = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..zeroed() };
                if GetMonitorInfoW(MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST), &mut monitor) == 0 {
                    return;
                }
                let rect = monitor.rcMonitor;
                self.fullscreen = Some((style, previous));
                SetWindowLongPtrW(self.hwnd, GWL_STYLE, (style & !WS_OVERLAPPEDWINDOW | WS_POPUP) as isize);
                SetWindowPos(
                    self.hwnd,
                    ptr::null_mut(),
                    rect.left,
                    rect.top,
                    rect.right - rect.left,
                    rect.bottom - rect.top,
                    SWP_NOZORDER | SWP_FRAMECHANGED | SWP_NOACTIVATE,
                );
            }
        }
    }
}

// SAFETY: HWND creation, use, and destruction are confined to the Win32 UI thread.
unsafe impl OsWindow for Window {
    fn raw_handles(&self) -> Result<(RawDisplayHandle, RawWindowHandle), String> {
        let hwnd = NonZeroIsize::new(self.hwnd as isize).ok_or("invalid Win32 HWND")?;
        let mut handle = Win32WindowHandle::new(hwnd);
        handle.hinstance = NonZeroIsize::new(unsafe { GetModuleHandleW(ptr::null()) } as isize);
        Ok((WindowsDisplayHandle::new().into(), handle.into()))
    }

    fn host_surface(&self) -> HostSurface<'_> {
        let native = RawNativeSurface::Win32 {
            hwnd: std::ptr::NonNull::new(self.hwnd.cast()).expect("Win32 window"),
            hinstance: std::ptr::NonNull::new(unsafe { GetModuleHandleW(ptr::null()) }.cast()),
        };
        // SAFETY: The HWND is retained by this window and its module belongs to the process.
        unsafe { HostSurface::new(SURFACE_KIND, Some(self.state.id)).with_raw_native(native) }
    }

    fn physical_size(&self) -> [u32; 2] {
        let mut rect: RECT = unsafe { zeroed() };
        if unsafe { IsIconic(self.hwnd) } != 0 {
            return [0, 0];
        }
        unsafe { GetClientRect(self.hwnd, &mut rect) };
        [(rect.right - rect.left).max(0) as u32, (rect.bottom - rect.top).max(0) as u32]
    }

    fn scale_factor(&self) -> f32 {
        self.state.scale()
    }

    fn window_chrome(&mut self) -> octara_core::model::surface::surface::SurfaceChromeMetrics {
        if self.state.extended_caption && self.fullscreen.is_none() {
            super::frame::metrics(self.hwnd, self.state.dpi.get(), self.state.scale())
        } else {
            octara_core::model::surface::surface::SurfaceChromeMetrics::default()
        }
    }

    fn chrome_host(&mut self) -> Option<&mut dyn WindowChromeHost> {
        Some(self)
    }

    fn update_accessibility(&mut self, runtime: &mut octara::runtime::AppRuntime) {
        self.state.accessibility.publish(runtime);
    }

    fn set_maximize_hit_region(&mut self, region: Option<Rect>) {
        self.state.maximize.publish(region);
    }

    fn stage_surface_materials(&mut self, placements: &[MaterialPlacement]) -> bool {
        let [width, height] = self.physical_size();
        let scale = self.scale_factor();
        self.backdrop.stage(placements, Size::new(width as f32 / scale, height as f32 / scale), scale)
    }

    fn pre_present_notify(&mut self, _: FrameStamp) {
        self.backdrop.present(self.hwnd);
    }

    fn request_redraw(&mut self) {
        self.state.sender.send_event(PlatformEvent::WindowRedrawRequested(self.state.id));
    }

    fn in_live_resize(&self) -> bool {
        self.state.live_resize.get()
    }

    fn window_geometry(&mut self, viewport: SurfaceViewport) -> SurfaceGeometry {
        let mut origin = POINT { x: 0, y: 0 };
        let scale = self.scale_factor();
        let position = (unsafe { ClientToScreen(self.hwnd, &mut origin) } != 0)
            .then_some(Point::new(origin.x as f32 / scale, origin.y as f32 / scale));
        SurfaceGeometry {
            position,
            size: viewport.size,
            scale,
            maximized: unsafe { IsZoomed(self.hwnd) } != 0,
            fullscreen: self.fullscreen.is_some(),
            ..Default::default()
        }
    }

    fn set_window_geometry(&mut self, geometry: SurfaceGeometryRequest) {
        if let Some(fullscreen) = geometry.fullscreen {
            self.set_fullscreen(fullscreen);
        }
        if let Some(maximized) = geometry.maximized {
            if unsafe { IsWindowVisible(self.hwnd) } == 0 {
                self.start_maximized = maximized;
            } else {
                unsafe { ShowWindow(self.hwnd, if maximized { SW_MAXIMIZE } else { SW_RESTORE }) };
            }
        }
        if geometry.position.is_none() && geometry.size.is_none() {
            return;
        }
        let scale = self.scale_factor();
        let physical_size = self.physical_size();
        let size = geometry.size.unwrap_or(Size::new(physical_size[0] as f32 / scale, physical_size[1] as f32 / scale));
        let style = unsafe { GetWindowLongPtrW(self.hwnd, GWL_STYLE) } as u32;
        let outer = outer_rect(size, style, self.state.dpi.get(), self.state.extended_caption);
        let position = geometry.position.map_or((0, 0), |p| ((p.x * scale) as i32 + outer.left, (p.y * scale) as i32 + outer.top));
        let flags = SWP_NOZORDER
            | SWP_NOACTIVATE
            | if geometry.position.is_none() { SWP_NOMOVE } else { 0 }
            | if geometry.size.is_none() { SWP_NOSIZE } else { 0 };
        unsafe {
            SetWindowPos(self.hwnd, ptr::null_mut(), position.0, position.1, outer.right - outer.left, outer.bottom - outer.top, flags)
        };
    }

    fn set_cursor(&mut self, style: CursorStyle) {
        let identifier = match style {
            CursorStyle::PointingHand => IDC_HAND,
            CursorStyle::IBeam => IDC_IBEAM,
            CursorStyle::Crosshair => IDC_CROSS,
            CursorStyle::ResizeLeftRight | CursorStyle::ResizeColumn | CursorStyle::ResizeEast | CursorStyle::ResizeWest => IDC_SIZEWE,
            CursorStyle::ResizeUpDown | CursorStyle::ResizeRow | CursorStyle::ResizeNorth | CursorStyle::ResizeSouth => IDC_SIZENS,
            CursorStyle::ResizeNorthEast | CursorStyle::ResizeSouthWest => IDC_SIZENESW,
            CursorStyle::ResizeNorthWest | CursorStyle::ResizeSouthEast => IDC_SIZENWSE,
            CursorStyle::OperationNotAllowed | CursorStyle::NoDrop => IDC_NO,
            CursorStyle::Wait => IDC_WAIT,
            CursorStyle::Progress => IDC_APPSTARTING,
            CursorStyle::Move | CursorStyle::AllScroll => IDC_SIZEALL,
            CursorStyle::Help => IDC_HELP,
            CursorStyle::None => ptr::null(),
            _ => IDC_ARROW,
        };
        self.state.cursor.set(if identifier.is_null() { ptr::null_mut() } else { unsafe { LoadCursorW(ptr::null_mut(), identifier) } });
    }

    fn is_focused(&self) -> bool {
        (unsafe { GetForegroundWindow() }) == self.hwnd
    }

    fn focus(&mut self) {
        unsafe {
            if IsIconic(self.hwnd) != 0 {
                ShowWindow(self.hwnd, SW_RESTORE);
            }
            SetForegroundWindow(self.hwnd);
        }
    }

    fn minimize(&mut self) {
        unsafe { ShowWindow(self.hwnd, SW_MINIMIZE) };
    }

    fn toggle_maximize(&mut self) {
        unsafe { ShowWindow(self.hwnd, if IsZoomed(self.hwnd) != 0 { SW_RESTORE } else { SW_MAXIMIZE }) };
    }

    fn apply_presentation(&mut self, title: &str, scheme: ColorScheme, material: WindowMaterial, _: StatusBarStyle, level: WindowLevel) {
        backdrop::apply_window_style(self.hwnd, title, scheme, level);
        self.backdrop.set_window(self.hwnd, material);
    }

    fn show(&mut self) {
        unsafe { ShowWindow(self.hwnd, if self.start_maximized && self.fullscreen.is_none() { SW_MAXIMIZE } else { SW_SHOWNORMAL }) };
    }

    fn start_window_drag(&mut self) {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
        let mut cursor = POINT::default();
        // SAFETY: Let the system run the normal caption drag once the shell releases its borrow.
        unsafe {
            if GetCursorPos(&mut cursor) != 0 {
                let lparam = isize::try_from(u32::from(cursor.x as u16) | (u32::from(cursor.y as u16) << 16)).unwrap_or_default();
                ReleaseCapture();
                PostMessageW(self.hwnd, WM_NCLBUTTONDOWN, HTCAPTION as WPARAM, lparam);
            }
        }
    }

    fn close(&mut self) {
        self.state.accessibility.retire();
        self.modals.close();
        self.state.taskbar.retire();
        unsafe { ShowWindow(self.hwnd, SW_HIDE) };
    }

    fn text_input(&mut self) -> &mut dyn WindowTextInput {
        &mut self.text
    }

    fn send_request(&mut self, id: CallTicket, request: PlatformService) -> Option<RequestCleanup> {
        let outcome = match request {
            PlatformService::ReadClipboard { accept } => super::clipboard_items(accept).map(HostOutcome::Clipboard),
            PlatformService::WriteClipboard { items } => super::clipboard_write(self.hwnd, &items).map(|()| HostOutcome::ClipboardWritten),
            PlatformService::Print { .. } => Err(HostError::Unavailable),
        };
        crate::os::complete_effect(&self.state.sender, self.state.id, id, outcome.unwrap_or_else(HostOutcome::Error));
        Some(Box::new(|| {}))
    }

    fn modals(&mut self) -> Option<&mut dyn WindowModals> {
        Some(&mut self.modals)
    }
}

impl WindowChromeHost for Window {
    fn apply_window_chrome(&mut self, chrome: &SurfaceChrome) {
        self.state.taskbar.set_progress(chrome.taskbar_progress);
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        self.state.accessibility.retire();
        self.modals.close();
        // SAFETY: This is the unique HWND owner, and the callback state is still allocated.
        unsafe { DestroyWindow(self.hwnd) };
    }
}

fn register() -> Result<(), String> {
    static CLASS: OnceLock<Result<(), String>> = OnceLock::new();
    CLASS
        .get_or_init(|| {
            let name = wide("OctaraWin32Window");
            let class = WNDCLASSW {
                style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
                lpfnWndProc: Some(window_proc),
                hInstance: unsafe { GetModuleHandleW(ptr::null()) },
                lpszClassName: name.as_ptr(),
                ..unsafe { zeroed() }
            };
            if unsafe { RegisterClassW(&class) } == 0 { Err(last_error("register Win32 window class")) } else { Ok(()) }
        })
        .clone()
}

unsafe extern "system" fn window_proc(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if message == WM_NCCREATE {
        // SAFETY: WM_NCCREATE supplies a CREATESTRUCTW for this registered class.
        let creation = unsafe { &*(l as *const CREATESTRUCTW) };
        unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, creation.lpCreateParams as isize) };
    }
    let state = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const WindowState;
    // SAFETY: The HWND borrows an Rc allocation owned by the Window through WM_NCDESTROY.
    let Some(state) = (unsafe { state.as_ref() }) else { return unsafe { DefWindowProcW(hwnd, message, w, l) } };
    // Keep the state alive when nested USER32 messages let the shell retire this owner.
    unsafe { Rc::increment_strong_count(state as *const WindowState) };
    let state = unsafe { Rc::from_raw(state as *const WindowState) };
    if taskbar::is_button_created(message) {
        state.taskbar.ready(hwnd);
        return 0;
    }
    if let Some(result) = state.maximize.message(hwnd, &state, message, w, l).or_else(|| state.frame_message(hwnd, message, w, l)) {
        return result;
    }
    if message == WM_GETOBJECT
        && let Some(result) = state.accessibility.get_object(hwnd, w, l)
    {
        return result;
    }
    if matches!(message, WM_WINDOWPOSCHANGED | WM_SIZE | WM_SHOWWINDOW) {
        state.accessibility.place(hwnd, state.scale());
    }
    if message == WM_ENABLE {
        state.accessibility.enabled(w != 0);
    }
    if matches!(message, WM_SETFOCUS | WM_KILLFOCUS) {
        state.accessibility.focused(message == WM_SETFOCUS);
    }
    if message == modals::PRESENT_MODAL {
        state.modals.present(hwnd);
        return 0;
    }
    text::message(&state.text, hwnd, message);
    if input::process(&state, hwnd, message, w, l) {
        return 0;
    }
    let event = match message {
        WM_CLOSE => Some(PlatformEvent::WindowCloseRequested(state.id)),
        WM_SIZE => Some(PlatformEvent::WindowResized(state.id)),
        WM_MOVE => Some(PlatformEvent::WindowMoved(state.id)),
        WM_DESTROY => Some(PlatformEvent::WindowDestroyed(state.id)),
        WM_SETFOCUS | WM_KILLFOCUS => Some(PlatformEvent::WindowFocused { window: state.id, active: message == WM_SETFOCUS }),
        WM_ENTERSIZEMOVE | WM_EXITSIZEMOVE => {
            state.live_resize.set(message == WM_ENTERSIZEMOVE);
            if message == WM_ENTERSIZEMOVE {
                *state.resize_loop.borrow_mut() = Some(NestedLoop::enter());
            } else {
                state.resize_loop.borrow_mut().take();
            }
            Some(PlatformEvent::WindowResized(state.id))
        }
        WM_DPICHANGED => {
            state.dpi.set((w as u32 & 0xffff).max(1));
            state.taskbar.set_dpi(state.dpi.get());
            if state.extended_caption {
                super::frame::extend(hwnd, state.dpi.get());
            }
            // SAFETY: WM_DPICHANGED supplies a RECT valid for this callback.
            let rect = unsafe { &*(l as *const RECT) };
            unsafe {
                SetWindowPos(
                    hwnd,
                    ptr::null_mut(),
                    rect.left,
                    rect.top,
                    rect.right - rect.left,
                    rect.bottom - rect.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                )
            };
            Some(PlatformEvent::RefreshViewport { window: state.id })
        }
        WM_PAINT => {
            unsafe { ValidateRect(hwnd, ptr::null()) };
            Some(PlatformEvent::WindowRedrawRequested(state.id))
        }
        WM_SETTINGCHANGE | WM_THEMECHANGED => Some(PlatformEvent::RefreshSystemPreferences),
        WM_SETCURSOR if (l & 0xffff) == HTCLIENT as isize => {
            unsafe { SetCursor(state.cursor.get()) };
            return 1;
        }
        WM_ERASEBKGND => return 1,
        WM_NCDESTROY => {
            state.taskbar.retire();
            state.accessibility.destroyed(hwnd);
            unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) };
            None
        }
        WM_GETMINMAXINFO => {
            let limits = unsafe { &mut *(l as *mut MINMAXINFO) };
            let style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) } as u32;
            let point = |size| {
                let rect = outer_rect(size, style, state.dpi.get(), state.extended_caption);
                POINT { x: rect.right - rect.left, y: rect.bottom - rect.top }
            };
            if let Some(minimum) = state.min {
                limits.ptMinTrackSize = point(minimum);
            }
            if let Some(maximum) = state.max {
                limits.ptMaxTrackSize = point(maximum);
            }
            return 0;
        }
        _ => None,
    };
    if let Some(event) = event {
        state.sender.send_event(event);
        0
    } else {
        unsafe { DefWindowProcW(hwnd, message, w, l) }
    }
}

pub(super) fn scale(hwnd: HWND) -> f32 {
    unsafe { GetDpiForWindow(hwnd) }.max(1) as f32 / 96.0
}
