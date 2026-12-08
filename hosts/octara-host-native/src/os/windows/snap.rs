//! Routes an authored maximize button through the Win32 non-client protocol.

use super::window::WindowState;
use octara_core::model::scene::geometry::{Point, Rect};
use std::cell::Cell;
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
    Graphics::Gdi::{ClientToScreen, ScreenToClient},
    UI::{
        Input::KeyboardAndMouse::{GetCapture, IsWindowEnabled, ReleaseCapture, SetCapture},
        WindowsAndMessaging::*,
    },
};

#[derive(Default)]
pub(super) struct MaximizeRegion {
    region: Cell<Option<Rect>>,
    pressed: Cell<bool>,
}

impl MaximizeRegion {
    pub(super) fn publish(&self, region: Option<Rect>) {
        self.region.set(region.filter(|r| !r.is_empty() && [r.x, r.y, r.right(), r.bottom()].into_iter().all(f32::is_finite)));
    }

    pub(super) fn message(&self, hwnd: HWND, state: &WindowState, message: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        match message {
            WM_NCHITTEST if self.region.get().is_some() => {
                let baseline = non_client_hit(hwnd, state, l);
                if baseline == HTCLIENT as isize && self.may_begin(hwnd, state, l) { Some(HTMAXBUTTON as isize) } else { Some(baseline) }
            }
            WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK
                if w == HTMAXBUTTON as WPARAM && self.may_begin(hwnd, state, l) && non_client_hit(hwnd, state, l) == HTCLIENT as isize =>
            {
                // Keep the authored control's click separate from both Win32's stock
                // button tracking and Octara's client-area pointer dispatch.
                unsafe { SetCapture(hwnd) };
                self.pressed.set(unsafe { GetCapture() } == hwnd);
                Some(0)
            }
            WM_LBUTTONUP | WM_NCLBUTTONUP if self.pressed.replace(false) => {
                let captured = unsafe { GetCapture() } == hwnd;
                let non_client = message == WM_NCLBUTTONUP;
                let point = client_point(hwnd, l, state.scale(), non_client);
                if captured {
                    unsafe { ReleaseCapture() };
                }
                if captured && point.is_some_and(|point| contains(self.region.get(), point)) && can_maximize(hwnd) {
                    // Let USER32 handle the same system command as the stock button.
                    let command = if unsafe { IsZoomed(hwnd) } == 0 { SC_MAXIMIZE } else { SC_RESTORE };
                    let position = if non_client { l } else { screen_parameter(hwnd, l) };
                    unsafe { PostMessageW(hwnd, WM_SYSCOMMAND, command as WPARAM, position) };
                }
                Some(0)
            }
            WM_SIZE | WM_DPICHANGED | WM_STYLECHANGED | WM_NCDESTROY => {
                // Wait for geometry from a new submitted frame before claiming the region.
                self.publish(None);
                self.cancel(hwnd);
                None
            }
            WM_CANCELMODE | WM_KILLFOCUS | WM_ENABLE if message != WM_ENABLE || w == 0 => {
                self.cancel(hwnd);
                None
            }
            WM_CAPTURECHANGED => {
                self.pressed.set(false);
                None
            }
            _ => None,
        }
    }

    fn may_begin(&self, hwnd: HWND, state: &WindowState, l: LPARAM) -> bool {
        self.region.get().is_some()
            && !self.pressed.get()
            && state.pressed.get().is_none()
            && (unsafe { GetCapture() }).is_null()
            && can_maximize(hwnd)
            && client_point(hwnd, l, state.scale(), true).is_some_and(|point| contains(self.region.get(), point))
    }

    fn cancel(&self, hwnd: HWND) {
        if self.pressed.replace(false) && unsafe { GetCapture() } == hwnd {
            unsafe { ReleaseCapture() };
        }
    }
}

fn non_client_hit(hwnd: HWND, state: &WindowState, l: LPARAM) -> LRESULT {
    state.frame_message(hwnd, WM_NCHITTEST, 0, l).unwrap_or_else(|| unsafe { DefWindowProcW(hwnd, WM_NCHITTEST, 0, l) })
}

fn can_maximize(hwnd: HWND) -> bool {
    let style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) } as u32;
    let required = WS_THICKFRAME | WS_MAXIMIZEBOX;
    style & (required | WS_POPUP) == required && unsafe { IsWindowEnabled(hwnd) != 0 && IsIconic(hwnd) == 0 }
}

fn mouse_point(l: LPARAM) -> POINT {
    POINT { x: i32::from(l as i16), y: i32::from((l >> 16) as i16) }
}

fn client_point(hwnd: HWND, l: LPARAM, scale: f32, screen: bool) -> Option<Point> {
    let mut point = mouse_point(l);
    // Win32 supplies signed screen pixels for non-client messages, including
    // when the window is on a monitor to the left or above the primary display.
    if screen && unsafe { ScreenToClient(hwnd, &mut point) } == 0 {
        return None;
    }
    Some(Point::new(point.x as f32 / scale, point.y as f32 / scale))
}

fn screen_parameter(hwnd: HWND, l: LPARAM) -> LPARAM {
    let mut point = mouse_point(l);
    if unsafe { ClientToScreen(hwnd, &mut point) } == 0 {
        return 0;
    }
    (u32::from(point.x as u16) | (u32::from(point.y as u16) << 16)) as LPARAM
}

fn contains(region: Option<Rect>, point: Point) -> bool {
    region.is_some_and(|rect| rect.contains(point))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn win32_packs_signed_mouse_coordinates() {
        let l = (u32::from((-300_i16) as u16) | (u32::from((-430_i16) as u16) << 16)) as LPARAM;
        let point = mouse_point(l);
        assert_eq!((point.x, point.y), (-300, -430));
    }

    #[test]
    fn shared_edges_belong_to_only_one_caption_region() {
        let r = Some(Rect::new(100.0, 0.0, 40.0, 30.0));
        assert!(contains(r, Point::new(100.0, 0.0)));
        assert!(contains(r, Point::new(139.99, 29.99)));
        assert!(!contains(r, Point::new(140.0, 10.0)));
        assert!(!contains(r, Point::new(120.0, 30.0)));
        assert!(!contains(None, Point::new(120.0, 10.0)));
    }
}
