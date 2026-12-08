use crate::clipboard::ClipboardFormat;
use crate::integration::{Handoff, Integration};
use crate::tty::{Ready, Startup, Terminal};
use crate::wheel::{WheelFrames, WheelRoute};
use crate::{InputDecoder, MouseEvent, TerminalEvent, TuiOptions, TuiSession};
use octara::module::{CallTicket, HostEffect, HostEffectResult, HostOperation, SurfaceAction};
use octara::tui::{
    ClipboardContent, ClipboardOutcome, TuiDirectory, TuiDirectoryKey, TuiNotificationKey, TuiPointer, TuiProcessHandoffKey,
    TuiProgramStatusKey, TuiUrlOpener, TuiUrlOpenerKey, TuiWindowKey,
};
use octara::{BuildCx, IntoView, SurfaceId};
use octara_core::model::surface::clipboard::ClipboardItem;
use octara_core::model::surface::effect::{HostError, HostOutcome, PlatformService};
use octara_core::model::surface::modal::ModalResult;
use std::time::{Duration, Instant};
use std::{io, sync::Arc};

const ESCAPE_DELAY: Duration = Duration::from_millis(25);
const CLIPBOARD_DELAY: Duration = Duration::from_millis(150);

/// Runs a single Octara window on the controlling terminal.
pub fn run<V: IntoView>(options: TuiOptions, build: impl FnOnce(&mut BuildCx<'_>) -> V + 'static) -> io::Result<()> {
    let Startup { terminal, capabilities, input, cursor_row, pending } = Terminal::open(options)?;
    if pending.closed {
        return Ok(());
    }
    let wake = terminal.wake();
    let handoff = Arc::new(Handoff::new(wake.clone()));
    let integration = Arc::new(Integration::new(terminal.output(), wake));
    let terminal_services = integration.clone();
    let process = handoff.clone();
    #[cfg(all(unix, feature = "inspect"))]
    let inspector = crate::inspect::Inspector::open(options, terminal.wake())?;
    let mut driver = Driver {
        #[cfg(all(unix, feature = "inspect"))]
        inspector,
        session: TuiSession::start(options, capabilities, terminal.size()?, cursor_row, terminal.output(), move |cx| {
            cx.provide_env::<TuiProcessHandoffKey>(process);
            cx.provide_env::<TuiWindowKey>(terminal_services.clone());
            cx.provide_env::<TuiNotificationKey>(terminal_services.clone());
            cx.provide_env::<TuiDirectoryKey>(terminal_services.clone());
            cx.provide_env::<TuiProgramStatusKey>(terminal_services.clone());
            cx.provide_env::<TuiUrlOpenerKey>(terminal_services);
            build(cx)
        })
        .map_err(io::Error::other)?,
        handoff,
        integration,
        stop_requested: pending.suspend,
        deferred: Ready { resize: pending.resize, resumed: pending.resumed, ..Ready::default() },
        terminal,
        decoder: InputDecoder::default(),
        events: Vec::new(),
        clipboard: None,
        escape: None,
        wheel: WheelFrames::default(),
        scroll_speed: options.scroll_speed,
        pointer: TuiPointer::Default,
        pointer_enabled: options.mouse() && capabilities.pointer_shapes,
        cursor_supported: cursor_row.is_some() && !options.alternate(),
    };
    if let Ok(directory) = std::env::current_dir() {
        driver.integration.set_directory(&directory);
    }
    driver.session.app_mut().runtime_mut().set_wake(Some(driver.terminal.wake()));
    driver.decoder.feed(&input, &mut driver.events);
    if pending.interrupt {
        driver.events.insert(0, TerminalEvent::Interrupt);
    }
    if driver.decoder.escape_pending() {
        driver.escape = Some(Instant::now() + ESCAPE_DELAY);
    }
    driver.drive()
}

struct Driver {
    session: TuiSession,
    terminal: Terminal,
    handoff: Arc<Handoff>,
    integration: Arc<Integration>,
    stop_requested: bool,
    deferred: Ready,
    #[cfg(all(unix, feature = "inspect"))]
    inspector: Option<crate::inspect::Inspector>,
    decoder: InputDecoder,
    events: Vec<TerminalEvent>,
    clipboard: Option<(SurfaceId, CallTicket, Instant)>,
    escape: Option<Instant>,
    wheel: WheelFrames,
    scroll_speed: f32,
    pointer: TuiPointer,
    pointer_enabled: bool,
    cursor_supported: bool,
}

impl Driver {
    fn drive(&mut self) -> io::Result<()> {
        let epoch = Instant::now();
        let mut bytes = [0; 16 * 1024];
        let mut burst = Burst::new(self.session.frame_interval());
        self.deliver()?;
        while self.session.is_open() {
            self.commands()?;
            self.integration.flush_program_status(false)?;
            self.foreground_work(&mut bytes)?;
            if let Some(error) = self.session.take_output_error() {
                return Err(error);
            }
            let now = Instant::now();
            let deadline = self.session.app().runtime().next_deadline().and_then(|time| epoch.checked_add(time));
            let timeout = [
                deadline,
                self.escape,
                burst.deadline(),
                self.wheel.deadline(),
                self.clipboard.map(|(_, _, until)| until),
                (self.session.pending_output() || self.deferred.has_signals()).then_some(now),
                #[cfg(all(unix, feature = "inspect"))]
                self.inspector.as_ref().and_then(crate::inspect::Inspector::deadline),
            ]
            .into_iter()
            .flatten()
            .min()
            .map(|when| when.saturating_duration_since(now));
            let mut ready = self.terminal.read(timeout, &mut bytes)?;
            ready.merge_signals(std::mem::take(&mut self.deferred));
            #[cfg(all(unix, feature = "inspect"))]
            let cpu_before =
                self.inspector.as_ref().filter(|inspector| inspector.watching()).and_then(|_| crate::inspect::thread_cpu_micros());
            if ready.interrupt {
                self.events.push(TerminalEvent::Interrupt);
            }
            if ready.closed {
                self.events.push(TerminalEvent::Close);
            }
            if ready.count > 0 {
                self.decoder.feed(&bytes[..ready.count], &mut self.events);
            }
            self.stop_requested |= ready.suspend;
            if ready.resize || ready.resumed || ready.suspend {
                self.flush_wheel()?;
            }
            if ready.resumed && !ready.closed {
                self.resume(&mut bytes)?;
            } else if ready.resize && !ready.closed {
                let cursor = self.resized_cursor(&mut bytes)?;
                let (cols, rows) = self.terminal.size()?;
                self.session.resize_at(cols, rows, cursor).map_err(io::Error::other)?;
            }
            let now = Instant::now();
            if self.decoder.escape_pending() {
                if self.escape.is_some_and(|until| now >= until) {
                    self.decoder.expire_escape(&mut self.events);
                    self.escape = None;
                } else {
                    self.escape.get_or_insert(now + ESCAPE_DELAY);
                }
            } else {
                self.escape = None;
            }
            if let Some((window, id, until)) = self.clipboard
                && now >= until
            {
                self.clipboard = None;
                self.complete_effect(window, id, HostOutcome::Error(HostError::Unavailable))?;
            }
            let focus = self.events.iter().take_while(|event| matches!(event, TerminalEvent::Focus(_))).count();
            if focus != 0 {
                self.flush_wheel()?;
            }
            if self.events[..focus].iter().any(|event| matches!(event, TerminalEvent::Focus(false))) {
                self.set_pointer(TuiPointer::Default)?;
            }
            for event in self.events.drain(..focus) {
                self.session.event(event).map_err(io::Error::other)?;
            }
            let elapsed = now.duration_since(epoch);
            let has_work = self.session.app().runtime().has_host_work_at(elapsed);
            let urgent = ready.count != 0
                || ready.resize
                || ready.interrupt
                || ready.closed
                || deadline.is_some_and(|deadline| now >= deadline)
                || !self.events.is_empty();
            if burst.ready(now, has_work, urgent) {
                self.session.app_mut().runtime_mut().advance_host_to(elapsed).map_err(io::Error::other)?;
            }
            self.deliver()?;
            #[cfg(all(unix, feature = "inspect"))]
            if let Some(inspector) = &self.inspector {
                inspector.dispatch_actions(&mut self.session).map_err(io::Error::other)?;
            }
            self.session.flush_history().map_err(io::Error::other)?;
            #[cfg(all(unix, feature = "inspect"))]
            if let Some(inspector) = &mut self.inspector {
                let cpu = cpu_before.and_then(|start| crate::inspect::thread_cpu_micros().map(|end| end.saturating_sub(start)));
                inspector.observe(&mut self.session, cpu);
            }
        }
        if let Some(error) = self.session.take_output_error() {
            return Err(error);
        }
        self.integration.flush_program_status(false)?;
        Ok(())
    }

    fn foreground_work(&mut self, bytes: &mut [u8]) -> io::Result<()> {
        #[cfg(unix)]
        if std::mem::take(&mut self.stop_requested) {
            self.session.prepare_handoff()?;
            self.terminal.send_cleanup(&self.session.exit_sequence())?;
            self.terminal.stop()?;
            self.resume(bytes)?;
        }
        if let Some(work) = self.handoff.take() {
            self.session.prepare_handoff()?;
            self.terminal.send_cleanup(&self.session.exit_sequence())?;
            self.terminal.suspend_for(work)?;
            self.resume(bytes)?;
        }
        Ok(())
    }

    fn resume(&mut self, bytes: &mut [u8]) -> io::Result<()> {
        self.integration.resumed();
        self.integration.flush_program_status(true)?;
        self.pointer = TuiPointer::Default;
        self.terminal.send(crate::protocol::SCHEME_QUERY)?;
        self.terminal.send(crate::protocol::PALETTE_QUERY)?;
        let size = self.terminal.size()?;
        let cursor = self.resized_cursor(bytes)?;
        self.session.after_handoff(Some(size), cursor).map_err(io::Error::other)
    }

    fn resized_cursor(&mut self, bytes: &mut [u8]) -> io::Result<Option<usize>> {
        if !self.cursor_supported || !self.decoder.request_cursor() {
            return Ok(None);
        }
        let until = Instant::now() + ESCAPE_DELAY;
        let result = self.cursor_reply(until, bytes);
        self.decoder.cancel_cursor();
        result
    }

    fn cursor_reply(&mut self, until: Instant, bytes: &mut [u8]) -> io::Result<Option<usize>> {
        match self.terminal.query_cursor(until) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::TimedOut => return Ok(None),
            Err(error) => return Err(error),
        }
        loop {
            let remaining = until.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Ok(None);
            }
            let ready = self.terminal.read(Some(remaining), bytes)?;
            self.deferred.merge_signals(Ready { resize: ready.resize, suspend: ready.suspend, resumed: ready.resumed, ..Ready::default() });
            if ready.closed {
                self.events.push(TerminalEvent::Close);
                return Ok(None);
            }
            if ready.interrupt {
                self.events.push(TerminalEvent::Interrupt);
            }
            self.decoder.feed(&bytes[..ready.count], &mut self.events);
            if let Some(index) = self.events.iter().position(|event| matches!(event, TerminalEvent::CursorPosition { .. }))
                && let TerminalEvent::CursorPosition { row, .. } = self.events.remove(index)
            {
                return Ok(Some(row));
            }
        }
    }

    fn flush_wheel(&mut self) -> io::Result<()> {
        if let Some(pending) = self.wheel.take() {
            self.session.wheel(pending).map_err(io::Error::other)?;
        }
        Ok(())
    }

    fn set_pointer(&mut self, shape: TuiPointer) -> io::Result<()> {
        if self.pointer_enabled && self.pointer != shape {
            self.terminal.send(crate::protocol::pointer(shape))?;
            self.pointer = shape;
        }
        Ok(())
    }

    fn deliver(&mut self) -> io::Result<()> {
        let now = Instant::now();
        if self.wheel.deadline().is_some_and(|deadline| now >= deadline) {
            self.flush_wheel()?;
        }
        let mut events = std::mem::take(&mut self.events);
        for event in events.drain(..) {
            if let TerminalEvent::Mouse { col, row, kind: MouseEvent::Wheel { x, y }, modifiers } = event {
                let route = WheelRoute { col, row, modifiers, direction: (x.signum(), y.signum()) };
                let report = self.session.sample_wheel(route, x, y);
                for report in self.wheel.push(now, self.session.frame_interval(), report, self.scroll_speed).into_iter().flatten() {
                    self.session.wheel(report).map_err(io::Error::other)?;
                }
                continue;
            }
            self.flush_wheel()?;
            match event {
                TerminalEvent::Mouse { col, row, kind: MouseEvent::Move, .. } if self.pointer_enabled => {
                    self.set_pointer(self.session.pointer_shape(col, row))?;
                }
                TerminalEvent::Focus(false) => self.set_pointer(TuiPointer::Default)?,
                TerminalEvent::Appearance(_) => self.terminal.send(crate::protocol::PALETTE_QUERY)?,
                _ => {}
            }
            #[cfg(unix)]
            if let TerminalEvent::Key { event, phase: crate::KeyPhase::Press, .. } = &event
                && event.key == octara::Key::Char('z')
                && event.modifiers == octara::Modifiers::CTRL
            {
                self.stop_requested = true;
                continue;
            }
            if let TerminalEvent::Clipboard(text) = event {
                if let Some((window, id, _)) = self.clipboard.take() {
                    let outcome = HostOutcome::Clipboard(vec![ClipboardItem::Text(text)]);
                    self.complete_effect(window, id, outcome)?;
                }
            } else {
                self.session.event(event).map_err(io::Error::other)?;
            }
        }
        self.events = events;
        Ok(())
    }

    fn commands(&mut self) -> io::Result<()> {
        // Replies can enqueue further commands within the same runtime cycle.
        loop {
            let runtime = self.session.app_mut().runtime_mut();
            runtime.take_host_commands();
            let effects = runtime.take_host_effects();
            if effects.is_empty() {
                return Ok(());
            }
            for effect in effects {
                if let HostEffect::Invoke { anchor, ticket, operation } = effect {
                    let window = anchor.surface;
                    match operation {
                        HostOperation::Service(request) => self.send_request(window, ticket, request)?,
                        HostOperation::Modal(modal) => self.complete_effect(window, ticket, ModalResult::dismissed(&modal))?,
                        HostOperation::TextActions(_) => self.complete_effect(window, ticket, HostEffectResult::TextActions(None))?,
                        HostOperation::System(action) => {
                            if let SurfaceAction::OpenUrl(url) = action {
                                self.integration.open_url(&url);
                            }
                            self.complete_effect(window, ticket, HostEffectResult::System)?;
                        }
                    }
                }
            }
        }
    }

    fn send_request(&mut self, window: SurfaceId, id: CallTicket, request: PlatformService) -> io::Result<()> {
        let outcome = match request {
            PlatformService::WriteClipboard { items } => {
                if let Some(text) = items.into_iter().find_map(|item| match item {
                    ClipboardItem::Text(text) => Some(text),
                    _ => None,
                }) {
                    match self.session.copy(&text) {
                        ClipboardOutcome::Confirmed => HostOutcome::ClipboardWritten,
                        ClipboardOutcome::SentOsc52 => HostOutcome::ClipboardSentOsc52,
                        ClipboardOutcome::Unsupported => HostOutcome::Error(HostError::Unavailable),
                    }
                } else {
                    HostOutcome::Error(HostError::Unavailable)
                }
            }
            PlatformService::ReadClipboard { accept } => {
                use octara_core::model::surface::clipboard::ClipboardKinds;
                match self.session.read_clipboard() {
                    ClipboardContent::Image { png_bytes, .. } if accept.contains(ClipboardKinds::IMAGE) => {
                        HostOutcome::Clipboard(vec![ClipboardItem::Image { media_type: "image/png".into(), bytes: png_bytes }])
                    }
                    ClipboardContent::Text(text) if accept.contains(ClipboardKinds::TEXT) => {
                        HostOutcome::Clipboard(vec![ClipboardItem::Text(text)])
                    }
                    ClipboardContent::Empty => HostOutcome::Clipboard(Vec::new()),
                    ClipboardContent::Unsupported if accept.contains(ClipboardKinds::TEXT) => {
                        if self.clipboard.is_some() {
                            HostOutcome::Error(HostError::Busy)
                        } else {
                            self.terminal.send(&ClipboardFormat::detect().read_request())?;
                            self.clipboard = Some((window, id, Instant::now() + CLIPBOARD_DELAY));
                            return Ok(());
                        }
                    }
                    _ => HostOutcome::Error(HostError::Unavailable),
                }
            }
            _ => HostOutcome::Error(HostError::Unavailable),
        };
        self.complete_effect(window, id, outcome)
    }

    fn complete_effect(&mut self, window: SurfaceId, ticket: CallTicket, result: impl Into<HostEffectResult>) -> io::Result<()> {
        self.session.app_mut().runtime_mut().complete_host_effect(window, ticket, result.into()).map_err(io::Error::other)?;
        Ok(())
    }
}

/// The first asynchronous update after idle renders immediately. Wakes that
/// arrive within the same frame share its next deadline.
struct Burst {
    interval: Duration,
    next: Option<Instant>,
    pending: bool,
}

impl Burst {
    fn new(interval: Duration) -> Self {
        Self { interval, next: None, pending: false }
    }

    fn deadline(&self) -> Option<Instant> {
        self.next.filter(|_| self.pending)
    }

    fn ready(&mut self, now: Instant, work: bool, urgent: bool) -> bool {
        self.pending = work;
        if urgent || work && self.next.is_none_or(|next| now >= next) {
            self.pending = false;
            if work {
                self.next = Some(now + self.interval);
            }
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asynchronous_bursts_wait_for_cadence_but_input_always_advances_the_clock() {
        let start = Instant::now();
        let interval = Duration::from_millis(8);
        let mut burst = Burst::new(interval);
        assert!(burst.ready(start, false, true));
        assert_eq!(burst.deadline(), None);
        assert!(burst.ready(start, true, false));
        assert!(!burst.ready(start + Duration::from_millis(1), true, false));
        assert_eq!(burst.deadline(), Some(start + interval));
        assert!(burst.ready(start + interval, true, false));
        assert_eq!(burst.deadline(), None);
    }
}
