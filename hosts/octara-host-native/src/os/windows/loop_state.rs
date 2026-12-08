//! Message-aware scheduling, including Windows' nested move and modal loops.

use super::{WindowsHost, last_error, wide};
use crate::os::{PlatformEvent, PlatformSender, ShellDriver};
use std::{
    cell::{Cell, RefCell},
    mem::MaybeUninit,
    ptr,
    sync::{Arc, Mutex, mpsc},
    time::Instant,
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    System::{LibraryLoader::GetModuleHandleW, Threading::INFINITE},
    UI::{
        HiDpi::{
            DPI_AWARENESS_CONTEXT, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext, SetThreadDpiAwarenessContext,
        },
        WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, HWND_MESSAGE, KillTimer, MSG, MWMO_INPUTAVAILABLE,
            MsgWaitForMultipleObjectsEx, PM_REMOVE, PeekMessageW, PostMessageW, QS_ALLINPUT, RegisterClassW, SetTimer, TranslateMessage,
            WM_APP, WM_QUIT, WM_TIMER, WNDCLASSW,
        },
    },
};

const WAKE: u32 = WM_APP + 1;
const TIMER: usize = 1;
const BATCH: usize = 256;

thread_local! {
    static RUN: RefCell<Option<Run>> = const { RefCell::new(None) };
    static WAKE_TARGET: RefCell<Option<Arc<Wake>>> = const { RefCell::new(None) };
    static WAKE_WINDOW: Cell<HWND> = const { Cell::new(ptr::null_mut()) };
    static NESTING: Cell<usize> = const { Cell::new(0) };
}

#[derive(Default)]
pub(super) struct Wake(Mutex<(usize, bool)>);

impl Wake {
    pub(super) fn post(&self) {
        let mut state = self.0.lock().expect("Win32 wake lock");
        if state.0 != 0 && !state.1 {
            // SAFETY: The lock prevents clearing and destroying this HWND while posting.
            state.1 = unsafe { PostMessageW(state.0 as HWND, WAKE, 0, 0) } != 0;
        }
    }
}

struct WakeWindow {
    hwnd: HWND,
    wake: Arc<Wake>,
}

impl WakeWindow {
    fn new(wake: Arc<Wake>) -> Result<Self, String> {
        use std::sync::OnceLock;
        static CLASS: OnceLock<Result<(), String>> = OnceLock::new();
        let class_name = wide("Octara.Win32.Wake");
        // SAFETY: A null module name retrieves this process's executable module.
        let module = unsafe { GetModuleHandleW(ptr::null()) };
        CLASS
            .get_or_init(|| {
                let class =
                    WNDCLASSW { hInstance: module, lpfnWndProc: Some(wake_proc), lpszClassName: class_name.as_ptr(), ..Default::default() };
                // SAFETY: Windows copies the class data during registration.
                if unsafe { RegisterClassW(&class) } == 0 { Err(last_error("register Win32 wake class")) } else { Ok(()) }
            })
            .clone()?;
        // SAFETY: This invisible message-only window is created and destroyed on this UI thread.
        let hwnd = unsafe {
            CreateWindowExW(0, class_name.as_ptr(), ptr::null(), 0, 0, 0, 0, 0, HWND_MESSAGE, ptr::null_mut(), module, ptr::null())
        };
        if hwnd.is_null() {
            return Err(last_error("create Win32 wake window"));
        }
        *wake.0.lock().expect("Win32 wake lock") = (hwnd as usize, false);
        WAKE_WINDOW.set(hwnd);
        WAKE_TARGET.with_borrow_mut(|target| *target = Some(wake.clone()));
        Ok(Self { hwnd, wake })
    }
}

impl Drop for WakeWindow {
    fn drop(&mut self) {
        WAKE_WINDOW.set(ptr::null_mut());
        WAKE_TARGET.with_borrow_mut(|target| *target = None);
        *self.wake.0.lock().expect("Win32 wake lock") = (0, false);
        // SAFETY: The wake window remains on its creating thread and workers can no longer post to it.
        unsafe { DestroyWindow(self.hwnd) };
    }
}

unsafe extern "system" fn wake_proc(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if message == WAKE || (message == WM_TIMER && w == TIMER) {
        if message == WAKE {
            WAKE_TARGET.with_borrow(|target| {
                if let Some(target) = target {
                    target.0.lock().expect("Win32 wake lock").1 = false;
                }
            });
        }
        pump();
        return 0;
    }
    // SAFETY: Forward the original window message to Win32.
    unsafe { DefWindowProcW(hwnd, message, w, l) }
}

/// Keep runtime deadlines moving while Win32 runs a nested modal loop.
pub(super) struct NestedLoop;

impl NestedLoop {
    pub(super) fn enter() -> Self {
        let previous = NESTING.replace(NESTING.get() + 1);
        let hwnd = WAKE_WINDOW.get();
        if previous == 0 && !hwnd.is_null() {
            // SAFETY: This is the current thread's message-only window.
            unsafe { SetTimer(hwnd, TIMER, 16, None) };
        }
        Self
    }
}

impl Drop for NestedLoop {
    fn drop(&mut self) {
        let count = NESTING.get() - 1;
        NESTING.set(count);
        let hwnd = WAKE_WINDOW.get();
        if count == 0 && !hwnd.is_null() {
            // SAFETY: Kill only the periodic wake timer used by this nested pump.
            unsafe { KillTimer(hwnd, TIMER) };
        }
    }
}

struct Run {
    host: Box<WindowsHost>,
    driver: Box<dyn ShellDriver>,
    events: mpsc::Receiver<PlatformEvent>,
    deadline: Option<Instant>,
    result: Option<Result<(), String>>,
}

fn pump() {
    let Some(mut state) = RUN.with_borrow_mut(Option::take) else { return };
    if state.result.is_none() {
        let mut processed = 0;
        let result = (|| {
            while processed < BATCH {
                let Ok(event) = state.events.try_recv() else { break };
                state.driver.event(&mut *state.host, event)?;
                processed += 1;
            }
            state.driver.idle(&mut *state.host)
        })();
        match result {
            Ok(loop_state) if !loop_state.exit => state.deadline = loop_state.deadline,
            Ok(_) => state.result = Some(Ok(())),
            Err(error) => state.result = Some(Err(error)),
        }
        if processed == BATCH {
            state.host.wake.post();
        }
    }
    RUN.with_borrow_mut(|run| *run = Some(state));
    super::modals::resume_deferred();
    super::accessibility::flush_disconnects();
}

pub(super) fn can_run_modal() -> bool {
    RUN.with_borrow(|run| run.as_ref().is_some_and(|state| state.result.is_none()))
}

pub(super) fn run(mut host: Box<WindowsHost>, mut driver: Box<dyn ShellDriver>) -> Result<(), String> {
    if !WAKE_WINDOW.get().is_null() {
        return Err("Win32 host is already running on this thread".into());
    }
    let _dpi = Dpi::enter()?;
    let _tsf = super::text::start_tsf();
    let _window = WakeWindow::new(host.wake.clone())?;
    let (send, events) = mpsc::channel();
    let wake = host.wake.clone();
    let sender = PlatformSender::new(move |event| {
        if send.send(event).is_ok() {
            wake.post();
        }
    });
    let started = driver.start(&mut *host, sender).and_then(|()| driver.event(&mut *host, PlatformEvent::Launched).map(|_| ()));
    if let Err(error) = started {
        let _ = driver.shutdown(&mut *host);
        return Err(error);
    }

    RUN.with_borrow_mut(|run| *run = Some(Run { host, driver, events, deadline: None, result: None }));
    let result = messages();
    let mut state = RUN.with_borrow_mut(Option::take).expect("Win32 loop state");
    let termination = if result.is_ok() { state.driver.event(&mut *state.host, PlatformEvent::WillTerminate).map(|_| ()) } else { Ok(()) };
    let shutdown = state.driver.shutdown(&mut *state.host);
    drop(state);
    super::accessibility::flush_disconnects();
    result.and(termination).and(shutdown)
}

fn messages() -> Result<(), String> {
    let mut message = MaybeUninit::<MSG>::uninit();
    loop {
        let mut count = 0;
        // SAFETY: PeekMessageW initializes MSG on success.
        while count < BATCH && unsafe { PeekMessageW(message.as_mut_ptr(), ptr::null_mut(), 0, 0, PM_REMOVE) } != 0 {
            let message = unsafe { message.assume_init_ref() };
            if message.message == WM_QUIT {
                return Ok(());
            }
            if !super::text::filter_message(message) {
                // SAFETY: Dispatch a message copied from this thread's own queue.
                unsafe {
                    TranslateMessage(message);
                    DispatchMessageW(message);
                }
            }
            count += 1;
            if RUN.with_borrow(|run| run.as_ref().is_some_and(|state| state.result.is_some())) {
                break;
            }
        }
        pump();
        let (result, deadline) = RUN.with_borrow_mut(|run| {
            let run = run.as_mut().expect("Win32 loop state");
            (run.result.take(), run.deadline)
        });
        if let Some(result) = result {
            return result;
        }
        if count == BATCH {
            continue;
        }
        let timeout = deadline.map_or(INFINITE, |deadline| {
            let nanos = deadline.saturating_duration_since(Instant::now()).as_nanos();
            nanos.div_ceil(1_000_000).min(u128::from(INFINITE - 1)) as u32
        });
        // SAFETY: There are no event handles, only the Win32 message queue.
        let status = unsafe { MsgWaitForMultipleObjectsEx(0, ptr::null(), timeout, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
        if status == u32::MAX {
            return Err(last_error("wait for Win32 messages"));
        }
    }
}

struct Dpi(DPI_AWARENESS_CONTEXT);

impl Dpi {
    fn enter() -> Result<Self, String> {
        // SAFETY: Set the process baseline if still possible, and always establish it for this UI thread.
        unsafe {
            SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let previous = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            if previous.is_null() { Err(last_error("set per-monitor Win32 DPI awareness")) } else { Ok(Self(previous)) }
        }
    }
}

impl Drop for Dpi {
    fn drop(&mut self) {
        // SAFETY: Restore the prior context on the thread that installed this guard.
        unsafe { SetThreadDpiAwarenessContext(self.0) };
    }
}

pub(super) fn clipboard_owner() -> HWND {
    WAKE_WINDOW.get()
}
