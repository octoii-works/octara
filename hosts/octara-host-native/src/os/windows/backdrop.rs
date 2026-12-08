//! Window-wide DWM backdrops selected by the projected surface material.
//!
//! DWM exposes one backdrop per HWND on Windows 11 build 22621 and later.
//! Clipped, rounded, or local materials use the scene's painted fallback.
//! Even when an HWND accepts a backdrop, an opaque Win32 Vulkan swapchain can
//! cover it. Keep the painted client fallback and let DWM draw the exposed chrome.

use super::wide;
use octara_core::model::{
    scene::geometry::Size,
    surface::{
        material::{MaterialPlacement, SurfaceMaterial},
        surface::{WindowLevel, WindowMaterial},
    },
    theme::ColorScheme,
};
use std::mem::size_of;
use windows_sys::Win32::{
    Foundation::HWND,
    Graphics::Dwm::{
        DWM_SYSTEMBACKDROP_TYPE, DWMSBT_AUTO, DWMSBT_MAINWINDOW, DWMSBT_TABBEDWINDOW, DWMSBT_TRANSIENTWINDOW, DWMWA_SYSTEMBACKDROP_TYPE,
        DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute,
    },
    UI::WindowsAndMessaging::{HWND_NOTOPMOST, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos, SetWindowTextW},
};

pub(super) struct Backdrop {
    window: DWM_SYSTEMBACKDROP_TYPE,
    staged: Option<DWM_SYSTEMBACKDROP_TYPE>,
    presented: Option<DWM_SYSTEMBACKDROP_TYPE>,
    requested: Option<DWM_SYSTEMBACKDROP_TYPE>,
}

impl Default for Backdrop {
    fn default() -> Self {
        Self { window: DWMSBT_MAINWINDOW, staged: None, presented: None, requested: None }
    }
}

impl Backdrop {
    pub(super) fn set_window(&mut self, hwnd: HWND, material: WindowMaterial) {
        self.window = match material {
            WindowMaterial::Platform(SurfaceMaterial::Popover | SurfaceMaterial::Hud) => DWMSBT_TRANSIENTWINDOW,
            WindowMaterial::Platform(material) => system_type(material).unwrap_or(DWMSBT_MAINWINDOW),
            WindowMaterial::Opaque => DWMSBT_MAINWINDOW,
        };
        self.apply(hwnd);
    }

    pub(super) fn stage(&mut self, placements: &[MaterialPlacement], size: Size, scale: f32) -> bool {
        self.staged = window_backdrop(placements, size, scale);
        self.staged != self.presented
    }

    pub(super) fn present(&mut self, hwnd: HWND) {
        self.presented = self.staged;
        self.apply(hwnd);
    }

    fn apply(&mut self, hwnd: HWND) {
        let desired = self.presented.unwrap_or(self.window);
        if self.requested == Some(desired) {
            return;
        }
        self.requested = Some(desired);
        // Downlevel DWM and unsupported configurations retain their default
        // chrome. Cache the request so the compositor isn't probed every frame.
        if !set_attribute(hwnd, DWMWA_SYSTEMBACKDROP_TYPE as u32, desired) {
            set_attribute(hwnd, DWMWA_SYSTEMBACKDROP_TYPE as u32, DWMSBT_AUTO);
        }
    }
}

pub(super) fn apply_window_style(hwnd: HWND, title: &str, scheme: ColorScheme, level: WindowLevel) {
    let title = wide(title);
    set_attribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE as u32, i32::from(scheme == ColorScheme::Dark));
    set_attribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE as u32, DWMWCP_ROUND);
    // SAFETY: The window is live and the title buffer is null terminated for this call.
    unsafe {
        SetWindowTextW(hwnd, title.as_ptr());
        SetWindowPos(
            hwnd,
            if level == WindowLevel::Normal { HWND_NOTOPMOST } else { HWND_TOPMOST },
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

pub(super) fn color_scheme() -> Option<ColorScheme> {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    let path = wide("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
    let name = wide("AppsUseLightTheme");
    let mut light = 1_u32;
    let mut size = size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            path.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&raw mut light).cast(),
            &mut size,
        )
    };
    (status == 0).then_some(if light == 0 { ColorScheme::Dark } else { ColorScheme::Light })
}

fn set_attribute(hwnd: HWND, attribute: u32, value: i32) -> bool {
    // SAFETY: The window is live and these attributes consume a single four-byte value.
    (unsafe { DwmSetWindowAttribute(hwnd, attribute, (&raw const value).cast(), size_of::<i32>() as u32) }) >= 0
}

fn system_type(material: SurfaceMaterial) -> Option<DWM_SYSTEMBACKDROP_TYPE> {
    match material {
        SurfaceMaterial::Mica => Some(DWMSBT_MAINWINDOW),
        SurfaceMaterial::MicaAlt => Some(DWMSBT_TABBEDWINDOW),
        SurfaceMaterial::Acrylic => Some(DWMSBT_TRANSIENTWINDOW),
        _ => None,
    }
}

fn window_backdrop(placements: &[MaterialPlacement], size: Size, scale: f32) -> Option<DWM_SYSTEMBACKDROP_TYPE> {
    if size.width <= 0.0 || size.height <= 0.0 {
        return None;
    }
    // Allow one physical pixel of rounding between the projected logical bounds
    // and the client rectangle measured by Win32.
    let tolerance = scale.recip();
    placements.iter().rev().find_map(|placement| {
        let visible = placement.rect.intersect(&placement.clip);
        if !placement.visible
            || visible.is_empty()
            || placement.radius != [0.0; 4]
            || visible.x > tolerance
            || visible.y > tolerance
            || visible.right() < size.width - tolerance
            || visible.bottom() < size.height - tolerance
        {
            return None;
        }
        system_type(placement.material)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use octara_core::model::scene::geometry::Rect;

    #[test]
    fn only_window_wide_materials_change_the_hwnd_backdrop() {
        let size = Size::new(500.0, 290.0);
        let rect = Rect::new(0.0, 0.0, size.width, size.height);
        let mica = MaterialPlacement {
            id: Default::default(),
            rect,
            radius: [0.0; 4],
            clip: rect,
            visible: true,
            material: SurfaceMaterial::Mica,
        };
        let acrylic = MaterialPlacement { material: SurfaceMaterial::Acrylic, ..mica.clone() };
        let local = MaterialPlacement { clip: Rect::new(0.0, 0.0, 100.0, 100.0), ..acrylic.clone() };
        let hidden = MaterialPlacement { visible: false, ..acrylic.clone() };
        let rounded = MaterialPlacement { radius: [6.0; 4], ..acrylic.clone() };

        assert_eq!(window_backdrop(&[local.clone(), hidden.clone(), rounded.clone()], size, 1.5), None);
        assert_eq!(window_backdrop(&[mica.clone(), local, hidden, rounded], size, 1.5), Some(DWMSBT_MAINWINDOW));
        assert_eq!(window_backdrop(&[mica.clone(), acrylic.clone()], size, 1.5), Some(DWMSBT_TRANSIENTWINDOW));
        let alt = MaterialPlacement { material: SurfaceMaterial::MicaAlt, ..mica };
        assert_eq!(window_backdrop(&[acrylic, alt], size, 1.5), Some(DWMSBT_TABBEDWINDOW));
    }
}
