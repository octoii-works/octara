//! Win32 menus and task dialogs, dispatched outside the shell's runtime borrow.

use super::{activation, loop_state, wide, window::scale};
use crate::os::{PlatformSender, WindowModals};
use octara::SurfaceId;
use octara::module::CallTicket;
use octara_core::model::{
    scene::geometry::Point,
    surface::menu::{Menu, MenuItem, MenuItemRole},
    surface::modal::{AlertButton, AlertLevel, ModalRequest, ModalResult},
};
use std::{
    cell::{Cell, RefCell},
    mem::size_of,
    ptr,
    rc::Rc,
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, POINT, WPARAM},
    Graphics::Gdi::ClientToScreen,
    UI::{
        Controls::{
            TASKDIALOG_BUTTON, TASKDIALOGCONFIG, TASKDIALOGCONFIG_0, TD_ERROR_ICON, TD_INFORMATION_ICON, TD_WARNING_ICON,
            TDF_ALLOW_DIALOG_CANCELLATION, TDF_POSITION_RELATIVE_TO_WINDOW, TDM_CLICK_BUTTON, TDN_CREATED, TDN_DESTROYED,
        },
        WindowsAndMessaging::*,
    },
};

pub(super) const PRESENT_MODAL: u32 = WM_APP + 2;

thread_local! {
    static MODAL_OPEN: Cell<bool> = const { Cell::new(false) };
    static DEFERRED: RefCell<Vec<HWND>> = const { RefCell::new(Vec::new()) };
}

struct ModalLoop {
    _timer: loop_state::NestedLoop,
}

impl ModalLoop {
    fn enter() -> Self {
        debug_assert!(!MODAL_OPEN.get());
        MODAL_OPEN.set(true);
        Self { _timer: loop_state::NestedLoop::enter() }
    }
}

impl Drop for ModalLoop {
    fn drop(&mut self) {
        MODAL_OPEN.set(false);
        resume_deferred();
    }
}

pub(super) fn resume_deferred() {
    if !MODAL_OPEN.get() && loop_state::can_run_modal() {
        for window in DEFERRED.take() {
            post_present(window);
        }
    }
}

fn post_present(owner: HWND) -> bool {
    // SAFETY: A window message with no borrowed payload can be posted while the shell owns this window.
    (unsafe { PostMessageW(owner, PRESENT_MODAL, 0, 0) }) != 0
}

pub(super) struct Modals {
    owner: HWND,
    queue: Rc<Queue>,
}

impl Modals {
    pub(super) fn new(owner: HWND, queue: Rc<Queue>) -> Self {
        Self { owner, queue }
    }

    pub(super) fn close(&self) {
        DEFERRED.with_borrow_mut(|windows| windows.retain(|&window| window != self.owner));
        self.queue.pending.borrow_mut().take();
        let active = self.queue.active.borrow().clone();
        if let Some(active) = active {
            active.cancel();
        }
    }
}

impl WindowModals for Modals {
    fn present_modal(&mut self, id: CallTicket, modal: ModalRequest) -> Option<ModalRequest> {
        if self.queue.active.borrow().is_some()
            || self.queue.pending.borrow().is_some()
            || !matches!(modal, ModalRequest::PopupMenu { .. } | ModalRequest::Alert { .. })
        {
            return Some(modal);
        }
        if !post_present(self.owner) {
            return Some(modal);
        }
        *self.queue.pending.borrow_mut() = Some((id, modal));
        None
    }

    fn dismiss_modal(&mut self, id: CallTicket) {
        if self.queue.pending.borrow().as_ref().is_some_and(|(queued, _)| *queued == id) {
            self.queue.pending.borrow_mut().take();
        }
        let active = self.queue.active.borrow().clone();
        if let Some(active) = active.filter(|active| active.id == id) {
            active.cancel();
        }
    }
}

pub(super) struct Queue {
    window: SurfaceId,
    sender: PlatformSender,
    pending: RefCell<Option<(CallTicket, ModalRequest)>>,
    active: RefCell<Option<Rc<Active>>>,
}

impl Queue {
    pub(super) fn new(window: SurfaceId, sender: PlatformSender) -> Self {
        Self { window, sender, pending: RefCell::default(), active: RefCell::default() }
    }

    pub(super) fn present(&self, owner: HWND) {
        if self.pending.borrow().is_none() {
            return;
        }
        if MODAL_OPEN.get() || !loop_state::can_run_modal() {
            DEFERRED.with_borrow_mut(|windows| {
                if !windows.contains(&owner) {
                    windows.push(owner);
                }
            });
            return;
        }
        let Some((id, modal)) = self.pending.borrow_mut().take() else { return };
        let active = Rc::new(Active {
            id,
            cancelled: Cell::new(false),
            popup: matches!(modal, ModalRequest::PopupMenu { .. }),
            dialog: Cell::new(ptr::null_mut()),
        });
        *self.active.borrow_mut() = Some(active.clone());
        let _nested = ModalLoop::enter();
        let result = match &modal {
            ModalRequest::PopupMenu { menu, at } => ModalResult::PopupMenu(popup(owner, menu, *at)),
            ModalRequest::Alert { level, message, detail, buttons, .. } => {
                ModalResult::Alert(alert(owner, *level, message, detail.as_deref(), buttons, &active))
            }
            _ => ModalResult::dismissed(&modal),
        };
        self.active.borrow_mut().take();
        if !active.cancelled.get() {
            crate::os::complete_effect(&self.sender, self.window, id, result);
        }
    }
}

struct Active {
    id: CallTicket,
    cancelled: Cell<bool>,
    popup: bool,
    dialog: Cell<HWND>,
}

impl Active {
    fn cancel(&self) {
        self.cancelled.set(true);
        if self.popup {
            // SAFETY: The only active native popup belongs to this UI thread.
            unsafe { EndMenu() };
        } else if !self.dialog.get().is_null() {
            post_cancel(self.dialog.get());
        }
    }
}

fn post_cancel(dialog: HWND) {
    // SAFETY: The dialog owns the ID and the message carries no borrowed state.
    unsafe { PostMessageW(dialog, TDM_CLICK_BUTTON as u32, IDCANCEL as WPARAM, 0) };
}

struct MenuHandle(HMENU);

impl MenuHandle {
    fn build(menu: &Menu, actions: &mut Vec<String>) -> Option<Self> {
        // SAFETY: The returned menu is owned by this guard until attached to a parent.
        let handle = unsafe { CreatePopupMenu() };
        if handle.is_null() {
            return None;
        }
        let out = Self(handle);
        let item_flags = |enabled| if enabled { MF_ENABLED } else { MF_GRAYED };
        for item in &menu.items {
            // SAFETY: AppendMenuW copies the supplied labels during the call.
            let success = unsafe {
                match item {
                    MenuItem::Separator => AppendMenuW(handle, MF_SEPARATOR, 0, ptr::null()),
                    MenuItem::Action { id, label, enabled, checked, shortcut, .. } => {
                        let mut label = label.replace('&', "&&");
                        if let Some(shortcut) = shortcut {
                            label.push('\t');
                            label.push_str(shortcut);
                        }
                        actions.push(id.clone());
                        let checked = if *checked == Some(true) { MF_CHECKED } else { MF_UNCHECKED };
                        AppendMenuW(handle, MF_STRING | item_flags(*enabled) | checked, actions.len(), wide(&label).as_ptr())
                    }
                    MenuItem::Submenu { menu, enabled } => {
                        let child = Self::build(menu, actions)?;
                        let label = wide(&menu.name.replace('&', "&&"));
                        let result = AppendMenuW(handle, MF_POPUP | item_flags(*enabled), child.0 as usize, label.as_ptr());
                        if result != 0 {
                            // DestroyMenu on the parent destroys owned submenu handles.
                            std::mem::forget(child);
                        }
                        result
                    }
                }
            };
            if success == 0 {
                return None;
            }
        }
        Some(out)
    }
}

impl Drop for MenuHandle {
    fn drop(&mut self) {
        // SAFETY: This guard owns the menu and its submenu handles.
        unsafe { DestroyMenu(self.0) };
    }
}

fn popup(owner: HWND, menu: &Menu, at: Point) -> Option<String> {
    if !at.x.is_finite() || !at.y.is_finite() {
        return None;
    }
    let mut actions = Vec::new();
    let menu = MenuHandle::build(menu, &mut actions)?;
    let scale = scale(owner);
    let mut point = POINT { x: (at.x * scale).round() as i32, y: (at.y * scale).round() as i32 };
    // SAFETY: The menu and point are owned for the duration of the call.
    let command = unsafe {
        if ClientToScreen(owner, &mut point) == 0 {
            return None;
        }
        TrackPopupMenuEx(menu.0, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, point.x, point.y, owner, ptr::null())
    };
    usize::try_from(command).ok().and_then(|command| command.checked_sub(1)).and_then(|command| actions.get(command).cloned())
}

unsafe extern "system" fn dialog_callback(window: HWND, message: u32, _: WPARAM, _: LPARAM, reference: isize) -> i32 {
    // SAFETY: The calling alert owns the active state until TaskDialogIndirect returns.
    let active = unsafe { &*(reference as *const Active) };
    if message == TDN_CREATED as u32 {
        active.dialog.set(window);
        if active.cancelled.get() {
            post_cancel(window);
        }
    } else if message == TDN_DESTROYED as u32 {
        active.dialog.set(ptr::null_mut());
    }
    0
}

fn alert(owner: HWND, level: AlertLevel, message: &str, detail: Option<&str>, buttons: &[AlertButton], active: &Active) -> Option<usize> {
    const FIRST: i32 = 100;
    if buttons.is_empty() || buttons.len() > (i32::MAX - FIRST) as usize {
        return None;
    }
    let message = wide(message);
    let detail = detail.map(wide);
    let labels: Vec<_> = buttons.iter().map(|button| wide(&button.label)).collect();
    let order: Vec<_> = labels
        .iter()
        .enumerate()
        .map(|(index, label)| TASKDIALOG_BUTTON { nButtonID: FIRST + index as i32, pszButtonText: label.as_ptr() })
        .collect();
    let default = buttons.iter().position(|button| button.role != MenuItemRole::Cancel).unwrap_or(0);
    let icon = match level {
        AlertLevel::Info => TD_INFORMATION_ICON,
        AlertLevel::Warning => TD_WARNING_ICON,
        AlertLevel::Critical => TD_ERROR_ICON,
    };
    let config = TASKDIALOGCONFIG {
        cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
        hwndParent: owner,
        dwFlags: TDF_ALLOW_DIALOG_CANCELLATION | TDF_POSITION_RELATIVE_TO_WINDOW,
        Anonymous1: TASKDIALOGCONFIG_0 { pszMainIcon: icon },
        pszMainInstruction: message.as_ptr(),
        pszContent: detail.as_ref().map_or(ptr::null(), |text| text.as_ptr()),
        cButtons: order.len() as u32,
        pButtons: order.as_ptr(),
        nDefaultButton: FIRST + default as i32,
        pfCallback: Some(dialog_callback),
        lpCallbackData: (active as *const Active) as isize,
        ..Default::default()
    };
    match activation::task_dialog(&config) {
        Ok(result) => result.checked_sub(FIRST).and_then(|index| usize::try_from(index).ok()).filter(|&index| index < buttons.len()),
        Err(error) => {
            eprintln!("Octara: {error}");
            None
        }
    }
}
