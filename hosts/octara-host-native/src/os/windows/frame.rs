//! DWM caption geometry for windows whose content extends into the titlebar.

use octara_core::model::scene::geometry::Size;
use octara_core::model::surface::surface::SurfaceChromeMetrics;
use std::mem::size_of;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_CAPTION_BUTTON_BOUNDS, DwmDefWindowProc, DwmExtendFrameIntoClientArea, DwmGetWindowAttribute,
};
use windows_sys::Win32::UI::Controls::MARGINS;
use windows_sys::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetSystemMetricsForDpi};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub(super) fn outer_rect(size: Size, style: u32, dpi: u32, extended: bool) -> RECT {
    let scale = dpi.max(1) as f32 / 96.0;
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: (size.width.max(1.0) * scale).round() as i32,
        bottom: (size.height.max(1.0) * scale).round() as i32,
    };
    // SAFETY: The API adjusts the initialized rectangle using only the given style and DPI.
    unsafe { AdjustWindowRectExForDpi(&mut rect, style, 0, 0, dpi) };
    if extended && style & WS_CAPTION == WS_CAPTION {
        rect.top += title_height(dpi);
    }
    rect
}

pub(super) fn extend(window: HWND, dpi: u32) {
    let margins = MARGINS { cxLeftWidth: 0, cxRightWidth: 0, cyTopHeight: title_height(dpi), cyBottomHeight: 0 };
    // SAFETY: DWM reads the initialized margins for the owning live HWND.
    unsafe { DwmExtendFrameIntoClientArea(window, &margins) };
}

pub(super) fn metrics(window: HWND, dpi: u32, scale: f32) -> SurfaceChromeMetrics {
    let mut buttons = RECT::default();
    // SAFETY: The attributes fill a RECT for the live window.
    let measured =
        unsafe { DwmGetWindowAttribute(window, DWMWA_CAPTION_BUTTON_BOUNDS as u32, (&raw mut buttons).cast(), size_of::<RECT>() as u32) }
            >= 0;
    let width = if measured && buttons.right > buttons.left {
        buttons.right - buttons.left
    } else {
        // Before the first show, DWM has no realized caption bounds yet.
        unsafe { GetSystemMetricsForDpi(SM_CXSIZE, dpi) }.saturating_mul(3)
    };
    let height = if measured { buttons.bottom.max(title_height(dpi)) } else { title_height(dpi) };
    SurfaceChromeMetrics { titlebar_height: height as f32 / scale, trailing_inset: width as f32 / scale, ..SurfaceChromeMetrics::default() }
}

fn title_height(dpi: u32) -> i32 {
    // SAFETY: The queries return system metrics for this window's DPI.
    unsafe { GetSystemMetricsForDpi(SM_CYCAPTION, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi) }
}

pub(super) fn message(window: HWND, dpi: u32, message: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
    if message == WM_NCCALCSIZE && w != 0 {
        // SAFETY: A TRUE WPARAM supplies an initialized NCCALCSIZE_PARAMS. Keep
        // the native side/bottom frame and reclaim the caption's vertical inset.
        let params = l as *mut NCCALCSIZE_PARAMS;
        unsafe {
            let top = (*params).rgrc[0].top;
            DefWindowProcW(window, message, w, l);
            let maximized = IsZoomed(window) != 0;
            let client_top = (*params).rgrc[0].top;
            (*params).rgrc[0].top = if maximized { (client_top - title_height(dpi)).max(top) } else { top };
        }
        return Some(0);
    }
    let mut result = 0;
    // SAFETY: Forward the original message and provide writable result storage.
    if unsafe { DwmDefWindowProc(window, message, w, l, &mut result) } != 0 {
        return Some(result);
    }
    if message != WM_NCHITTEST {
        return None;
    }

    // SAFETY: Read the current window frame and style on its owning thread.
    let native_hit = unsafe { DefWindowProcW(window, message, w, l) };
    if native_hit != HTCAPTION as isize {
        return Some(native_hit);
    }
    let style = unsafe { GetWindowLongPtrW(window, GWL_STYLE) } as u32;
    let mut rect = RECT::default();
    let can_resize = style & WS_THICKFRAME != 0 && unsafe { IsZoomed(window) } == 0;
    if can_resize && unsafe { GetWindowRect(window, &mut rect) } != 0 {
        let y = ((l >> 16) as i16) as i32;
        let top_border = unsafe { GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi) };
        if y - rect.top < top_border {
            return Some(HTTOP as isize);
        }
    }
    // Octara's retained hit tree decides which client content can drag.
    Some(HTCLIENT as isize)
}
