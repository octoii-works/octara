//! Builds a DPI-scaled, premultiplied taskbar overlay from a badge label.

use super::super::wide;
use std::{mem::size_of, ptr, slice};
use windows_sys::Win32::{
    Foundation::RECT,
    Graphics::Gdi::{
        ANTIALIASED_QUALITY, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CLIP_DEFAULT_PRECIS, CreateBitmap, CreateCompatibleDC, CreateDIBSection,
        CreateFontW, DEFAULT_CHARSET, DEFAULT_PITCH, DIB_RGB_COLORS, DT_CENTER, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DeleteDC,
        DeleteObject, DrawTextW, FW_BOLD, GdiFlush, HDC, HGDIOBJ, OUT_DEFAULT_PRECIS, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
    },
    UI::{
        HiDpi::GetSystemMetricsForDpi,
        WindowsAndMessaging::{CreateIconIndirect, DestroyIcon, HICON, ICONINFO, SM_CXSMICON},
    },
};

pub(super) struct Icon(HICON);

impl Icon {
    pub(super) fn new(text: &str, dpi: u32) -> Option<Self> {
        // SAFETY: These constructors allocate resources owned by this call on the UI thread.
        let size = (unsafe { GetSystemMetricsForDpi(SM_CXSMICON, dpi) }).clamp(16, 64);
        let dc = unsafe { CreateCompatibleDC(ptr::null_mut()) };
        if dc.is_null() {
            return None;
        }
        let dc = DrawingContext(dc);
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size,
                biHeight: -size,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = ptr::null_mut();
        let color = Object::new(unsafe { CreateDIBSection(dc.0, &info, DIB_RGB_COLORS, &mut bits, ptr::null_mut(), 0) })?;
        if bits.is_null() {
            return None;
        }
        // SAFETY: A 32-bit top-down DIB has four bytes per pixel with no row padding.
        // Access the allocation before it is selected into the device context.
        unsafe { slice::from_raw_parts_mut(bits.cast::<u32>(), (size * size) as usize).fill(0) };
        draw_label(&dc, &color, size, &visible_label(text));
        // SAFETY: The DIB is no longer selected and pending GDI writes have completed.
        let pixels = unsafe { slice::from_raw_parts_mut(bits.cast::<u32>(), (size * size) as usize) };
        let mask = paint_badge(pixels, size as usize);
        // SAFETY: The monochrome mask buffer is word-aligned per scanline and
        // CreateIconIndirect copies both bitmaps into the new icon.
        let mask = Object::new(unsafe { CreateBitmap(size, size, 1, 1, mask.as_ptr().cast()) })?;
        let icon = unsafe { CreateIconIndirect(&ICONINFO { fIcon: 1, hbmMask: mask.0, hbmColor: color.0, ..Default::default() }) };
        (!icon.is_null()).then(|| Self(icon))
    }

    pub(super) fn raw(&self) -> HICON {
        self.0
    }
}

impl Drop for Icon {
    fn drop(&mut self) {
        // SAFETY: This value uniquely owns the icon returned by CreateIconIndirect.
        unsafe { DestroyIcon(self.0) };
    }
}

/// Small taskbar icons have room for two digits or two short characters. The
/// Shell gets the full authored label separately as its accessible description.
fn visible_label(text: &str) -> String {
    if text.bytes().all(|byte| byte.is_ascii_digit()) {
        let significant = text.trim_start_matches('0');
        return match significant.len() {
            0 => "0".into(),
            1..=2 => significant.into(),
            _ => "99+".into(),
        };
    }
    text.chars().take(2).collect()
}

fn draw_label(dc: &DrawingContext, color: &Object, size: i32, label: &str) {
    let name = wide("Segoe UI");
    let long = label.chars().count() > 2;
    let font = Object::new(unsafe {
        CreateFontW(
            -(size * if long { 5 } else { 6 } / 10),
            0,
            0,
            0,
            FW_BOLD as i32,
            0,
            0,
            0,
            u32::from(DEFAULT_CHARSET),
            u32::from(OUT_DEFAULT_PRECIS),
            u32::from(CLIP_DEFAULT_PRECIS),
            u32::from(ANTIALIASED_QUALITY),
            u32::from(DEFAULT_PITCH),
            name.as_ptr(),
        )
    });
    let Some(font) = font else { return };
    let Some(_color) = Selection::new(dc, color) else { return };
    let Some(_font) = Selection::new(dc, &font) else { return };
    let text = wide(label);
    let mut rect = RECT { left: 0, top: 0, right: size, bottom: size };
    // SAFETY: The small bounded DIB and font are selected into the live context.
    // Flush the batch before Rust reads the bitmap as a grayscale coverage mask.
    unsafe {
        SetBkMode(dc.0, TRANSPARENT as i32);
        SetTextColor(dc.0, 0xff_ff_ff);
        DrawTextW(dc.0, text.as_ptr(), -1, &mut rect, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
        GdiFlush();
    }
}

fn paint_badge(pixels: &mut [u32], size: usize) -> Vec<u8> {
    let stride = size.div_ceil(16) * 2;
    let mut mask = vec![0; stride * size];
    let center = size as f32 * 0.5;
    let radius = center - 0.5;
    for (index, pixel) in pixels.iter_mut().enumerate() {
        let x = index % size;
        let y = index / size;
        let distance = (x as f32 + 0.5 - center).hypot(y as f32 + 0.5 - center);
        let alpha = (255.0 * (radius + 0.5 - distance).clamp(0.0, 1.0)).round() as u32;
        let foreground = (*pixel & 0xff) * alpha / 255;
        let background = alpha - foreground;
        let red = foreground + 187 * background / 255;
        let green = foreground + 27 * background / 255;
        let blue = foreground + 56 * background / 255;
        *pixel = (alpha << 24) | (red << 16) | (green << 8) | blue;
        if alpha == 0 {
            mask[y * stride + x / 8] |= 0x80 >> (x % 8);
        }
    }
    mask
}

struct DrawingContext(HDC);

impl Drop for DrawingContext {
    fn drop(&mut self) {
        // SAFETY: This is the compatible memory context owned by the badge renderer.
        unsafe { DeleteDC(self.0) };
    }
}

struct Object(HGDIOBJ);

impl Object {
    fn new(object: HGDIOBJ) -> Option<Self> {
        (!object.is_null()).then(|| Self(object))
    }
}

impl Drop for Object {
    fn drop(&mut self) {
        // SAFETY: The object is owned here and any selection guard has restored the old object.
        unsafe { DeleteObject(self.0) };
    }
}

struct Selection<'a> {
    dc: &'a DrawingContext,
    previous: HGDIOBJ,
    _object: &'a Object,
}

impl<'a> Selection<'a> {
    fn new(dc: &'a DrawingContext, object: &'a Object) -> Option<Self> {
        // SAFETY: Both handles are live. This guard restores the previous object.
        let previous = unsafe { SelectObject(dc.0, object.0) };
        (!previous.is_null() && previous as isize != -1).then(|| Self { dc, previous, _object: object })
    }
}

impl Drop for Selection<'_> {
    fn drop(&mut self) {
        // SAFETY: SelectObject previously returned the handle of the object this restores.
        unsafe { SelectObject(self.dc.0, self.previous) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn badge_labels_fit_the_overlay_without_losing_the_numeric_scale() {
        assert_eq!(visible_label("008"), "8");
        assert_eq!(visible_label("99"), "99");
        assert_eq!(visible_label("100"), "99+");
        assert_eq!(visible_label("100000000000000000000"), "99+");
        assert_eq!(visible_label("待处理"), "待处");
    }

    #[test]
    fn badge_has_transparent_corners_and_premultiplied_pixels() {
        let mut pixels = [0; 16 * 16];
        pixels[8 * 16 + 8] = 0xffffff;
        let mask = paint_badge(&mut pixels, 16);
        assert_eq!(pixels[0], 0);
        assert_eq!(pixels[8 * 16 + 8], 0xffffffff);
        assert!(mask[0] & 0x80 != 0);
        for pixel in pixels {
            let alpha = pixel >> 24;
            assert!([(pixel >> 16) & 255, (pixel >> 8) & 255, pixel & 255].into_iter().all(|component| component <= alpha));
        }
    }
}
