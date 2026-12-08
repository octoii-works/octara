use super::window::WindowState;
use crate::os::{PlatformEvent, PlatformKey, PointerPhase};
use octara_core::model::{
    interaction::input::{Button, InteractionEvent, Key, KeyEvent, Modifiers, PointerId, PointerKind, WheelPhase},
    scene::geometry::{Point, Vec2},
};
use std::cell::Cell;
use windows_sys::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, MAPVK_VK_TO_CHAR, MapVirtualKeyW, ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_APPS,
    VK_BACK, VK_CONTROL, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_F1, VK_F24, VK_HOME, VK_LEFT, VK_LWIN, VK_MENU, VK_NEXT, VK_PRIOR,
    VK_RETURN, VK_RIGHT, VK_RWIN, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP,
};

use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub(super) fn process(state: &WindowState, hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> bool {
    let mods = modifiers();
    let point = || logical(mouse_point(l), state.scale());
    let sender = &state.sender;
    let window = state.id;
    match message {
        WM_MOUSEMOVE => {
            if !state.tracking.replace(true) {
                let mut request = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                // SAFETY: The window is valid and this request is fully initialized.
                unsafe { TrackMouseEvent(&mut request) };
            }
            if let Some(button) = state.pressed.get() {
                pointer(state, PointerPhase::Moved, Some(point()), button, mods);
            } else {
                sender.send_event(PlatformEvent::CursorMoved { window, position: point(), modifiers: mods, timestamp: None });
            }
        }
        WM_MOUSELEAVE => {
            state.tracking.set(false);
            sender.send_event(PlatformEvent::CursorLeft(window));
        }
        WM_LBUTTONDOWN | WM_MBUTTONDOWN | WM_RBUTTONDOWN => {
            if state.pressed.get().is_some() {
                return true;
            }
            let button = button(message);
            state.pressed.set(Some(button));
            // SAFETY: The active pointer is captured by exactly this HWND until release or cancellation.
            unsafe { SetCapture(hwnd) };
            pointer(state, PointerPhase::Started, Some(point()), button, mods);
        }
        WM_LBUTTONUP | WM_MBUTTONUP | WM_RBUTTONUP => {
            if state.pressed.get() != Some(button(message)) {
                return true;
            }
            state.pressed.take();
            // SAFETY: ReleaseCapture releases the current thread's pointer capture.
            unsafe { ReleaseCapture() };
            pointer(state, PointerPhase::Ended, Some(point()), button(message), mods);
        }
        WM_CANCELMODE | WM_CAPTURECHANGED => {
            if let Some(button) = state.pressed.take() {
                pointer(state, PointerPhase::Cancelled, None, button, mods);
            }
        }
        WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
            let mut pt = mouse_point(l);
            unsafe { ScreenToClient(hwnd, &mut pt) };
            let amount = f32::from((w >> 16) as i16) * (40.0 / 120.0);
            let delta = if message == WM_MOUSEWHEEL { Vec2::new(0.0, -amount) } else { Vec2::new(amount, 0.0) };
            sender.send_event(PlatformEvent::Interaction {
                window,
                event: InteractionEvent::Wheel { pos: logical(pt, state.scale()), delta, phase: WheelPhase::Discrete, mods },
                timestamp: None,
            });
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            if let Some(key) = virtual_key(w as u16) {
                let code = match key {
                    Key::Char(code) => Some(code),
                    _ => None,
                };
                let event = KeyEvent { key, code, modifiers: mods, repeat: l & (1 << 30) != 0 };
                sender.send_event(PlatformEvent::Key { window, event: PlatformKey { event: Some(event), text: None } });
            }
            if message == WM_SYSKEYDOWN {
                return false;
            }
        }
        WM_KILLFOCUS => {
            state.high_surrogate.set(None);
            return false;
        }
        WM_CHAR => {
            if let Some(text) = character(&state.high_surrogate, w as u16) {
                sender.send_event(PlatformEvent::Key { window, event: PlatformKey { event: None, text: Some(text) } });
            }
        }
        _ => return false,
    }
    true
}

fn pointer(state: &WindowState, phase: PointerPhase, position: Option<Point>, button: Button, modifiers: Modifiers) {
    state.sender.send_event(PlatformEvent::Pointer {
        window: state.id,
        phase,
        position,
        id: PointerId(0),
        kind: PointerKind::Mouse,
        button,
        modifiers,
        timestamp: None,
    });
}

fn button(message: u32) -> Button {
    match message {
        WM_MBUTTONDOWN | WM_MBUTTONUP => Button::Middle,
        WM_RBUTTONDOWN | WM_RBUTTONUP => Button::Secondary,
        _ => Button::Primary,
    }
}

fn mouse_point(l: LPARAM) -> POINT {
    POINT { x: i32::from(l as i16), y: i32::from((l >> 16) as i16) }
}

fn logical(point: POINT, scale: f32) -> Point {
    Point::new(point.x as f32 / scale, point.y as f32 / scale)
}

fn modifiers() -> Modifiers {
    let held = |key: u16| unsafe { GetKeyState(i32::from(key)) } < 0;
    let mut mods = Modifiers::empty();
    mods.set(Modifiers::SHIFT, held(VK_SHIFT));
    mods.set(Modifiers::CTRL, held(VK_CONTROL));
    mods.set(Modifiers::ALT, held(VK_MENU));
    mods.set(Modifiers::META, held(VK_LWIN) || held(VK_RWIN));
    mods
}

fn virtual_key(key: u16) -> Option<Key> {
    Some(match key {
        VK_TAB => Key::Tab,
        VK_RETURN => Key::Enter,
        VK_ESCAPE => Key::Escape,
        VK_BACK => Key::Backspace,
        VK_DELETE => Key::Delete,
        VK_SPACE => Key::Space,
        VK_UP => Key::Up,
        VK_DOWN => Key::Down,
        VK_LEFT => Key::Left,
        VK_RIGHT => Key::Right,
        VK_HOME => Key::Home,
        VK_END => Key::End,
        VK_PRIOR => Key::PageUp,
        VK_NEXT => Key::PageDown,
        VK_APPS => Key::Menu,
        VK_F1..=VK_F24 => Key::F((key - VK_F1 + 1) as u8),
        _ => {
            // SAFETY: This is a stateless lookup in the current thread's keyboard layout.
            let mapped = unsafe { MapVirtualKeyW(u32::from(key), MAPVK_VK_TO_CHAR) };
            let character = char::from_u32(mapped & 0xffff)?;
            if character.is_control() || mapped & 0x8000_0000 != 0 {
                return None;
            }
            Key::Char(character.to_lowercase().next()?)
        }
    })
}

fn character(high: &Cell<Option<u16>>, code: u16) -> Option<String> {
    if (0xd800..=0xdbff).contains(&code) {
        high.set(Some(code));
        return None;
    }
    if let Some(high) = high.take()
        && (0xdc00..=0xdfff).contains(&code)
    {
        return String::from_utf16(&[high, code]).ok();
    }
    let character = char::from_u32(u32::from(code))?;
    (!character.is_control()).then(|| character.to_string())
}
