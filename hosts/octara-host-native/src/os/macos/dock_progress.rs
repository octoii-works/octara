//! Application Dock progress with per-window ownership and the standard badge.

use dispatch2::{DispatchQueue, DispatchTime, MainThreadBound};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained};
use objc2_app_kit::{NSApplication, NSAutoresizingMaskOptions, NSBezierPath, NSColor, NSDockTile, NSImageScaling, NSImageView, NSView};
use objc2_foundation::{NSPoint, NSRect, NSSize};
use octara_core::model::{scene::identity::SurfaceId, surface::surface::TaskbarProgress};
use std::{
    cell::{Cell, RefCell},
    ptr,
    rc::Rc,
    time::Instant,
};

#[derive(Default)]
pub(super) struct DockProgress {
    requests: Vec<(SurfaceId, Progress)>,
    display: Option<Display>,
    tick_queued: bool,
}

impl DockProgress {
    pub(super) fn update(shared: &Rc<RefCell<Self>>, window: SurfaceId, progress: Option<TaskbarProgress>, main: MainThreadMarker) {
        let progress = progress.map(Progress::from);
        let mut state = shared.borrow_mut();
        let previous = state.requests.iter().position(|(owner, _)| *owner == window);
        let current = previous.map(|index| state.requests[index].1);
        if current == progress {
            return;
        }
        if let Some(index) = previous {
            state.requests.remove(index);
        }
        if let Some(progress) = progress {
            state.requests.push((window, progress));
        }
        if let Some(&(_, progress)) = state.requests.last() {
            let display = state.display.get_or_insert_with(|| Display::new(progress, main));
            display.update(progress);
        } else {
            state.display.take();
        }
        drop(state);
        Self::animate(shared, main);
    }

    fn animate(shared: &Rc<RefCell<Self>>, main: MainThreadMarker) {
        let mut state = shared.borrow_mut();
        if state.tick_queued || !state.display.as_ref().is_some_and(|display| display.bar.ivars().get() == Progress::Indeterminate) {
            return;
        }
        state.tick_queued = true;
        drop(state);
        let state = MainThreadBound::new(Rc::downgrade(shared), main);
        let _ = DispatchQueue::main().after(DispatchTime::NOW.time(80_000_000), move || {
            let main = MainThreadMarker::new().expect("Dock animation runs on the main queue");
            let Some(shared) = state.into_inner(main).upgrade() else { return };
            {
                let mut state = shared.borrow_mut();
                state.tick_queued = false;
                if let Some(display) = &state.display
                    && display.bar.ivars().get() == Progress::Indeterminate
                {
                    display.redraw();
                }
            }
            Self::animate(&shared, main);
        });
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Progress {
    Indeterminate,
    Normal(f64),
    Paused(f64),
    Error(f64),
}

impl From<TaskbarProgress> for Progress {
    fn from(progress: TaskbarProgress) -> Self {
        fn fraction(value: f32) -> f64 {
            if value.is_finite() { f64::from(value.clamp(0.0, 1.0)) } else { 0.0 }
        }
        match progress {
            TaskbarProgress::Indeterminate => Self::Indeterminate,
            TaskbarProgress::Normal(value) => Self::Normal(fraction(value)),
            TaskbarProgress::Paused(value) => Self::Paused(fraction(value)),
            TaskbarProgress::Error(value) => Self::Error(fraction(value)),
        }
    }
}

struct Display {
    tile: Retained<NSDockTile>,
    root: Retained<NSView>,
    bar: Retained<DockBar>,
    previous: Option<(Retained<NSView>, NSRect, NSAutoresizingMaskOptions)>,
}

impl Display {
    fn new(progress: Progress, main: MainThreadMarker) -> Self {
        let app = NSApplication::sharedApplication(main);
        let tile = app.dockTile();
        let size = tile.size();
        let frame = NSRect::new(NSPoint::ZERO, size);
        let root = NSView::initWithFrame(main.alloc(), frame);
        let mask = NSAutoresizingMaskOptions::ViewHeightSizable | NSAutoresizingMaskOptions::ViewWidthSizable;
        root.setAutoresizingMask(mask);
        let previous = tile.contentView(main).map(|view| {
            let frame = view.frame();
            let mask = view.autoresizingMask();
            (view, frame, mask)
        });
        if let Some((original, _, _)) = &previous {
            tile.setContentView(None);
            original.setFrame(root.bounds());
            original.setAutoresizingMask(mask);
            root.addSubview(original);
        } else {
            let icon = NSImageView::initWithFrame(main.alloc(), frame);
            icon.setImageScaling(NSImageScaling::ScaleProportionallyUpOrDown);
            icon.setImage(app.applicationIconImage().as_deref());
            icon.setAutoresizingMask(mask);
            root.addSubview(&icon);
        }
        // SAFETY: The NSView subclass is initialized on the AppKit thread with its progress value.
        let bar: Retained<DockBar> =
            unsafe { msg_send![super(main.alloc::<DockBar>().set_ivars(Cell::new(progress))), initWithFrame: frame] };
        bar.setAutoresizingMask(mask);
        root.addSubview(&bar);
        tile.setContentView(Some(&root));
        let display = Self { tile, root, bar, previous };
        display.redraw();
        display
    }

    fn update(&self, progress: Progress) {
        if self.bar.ivars().replace(progress) != progress {
            self.redraw();
        }
    }

    fn redraw(&self) {
        self.bar.setNeedsDisplay(true);
        // Dock content is snapshotted on demand, independently of the window render loop.
        self.tile.display();
    }
}

impl Drop for Display {
    fn drop(&mut self) {
        if let Some((original, frame, mask)) = &self.previous {
            original.removeFromSuperview();
            original.setFrame(*frame);
            original.setAutoresizingMask(*mask);
        }
        let main = MainThreadMarker::from(&*self.root);
        if self.tile.contentView(main).as_deref().is_some_and(|view| ptr::eq(view, &*self.root)) {
            self.tile.setContentView(self.previous.as_ref().map(|(view, _, _)| &**view));
            self.tile.display();
        }
    }
}

define_class!(
    // SAFETY: NSDockTile draws this view on the AppKit main thread.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "OctaraDockProgressBar"]
    #[ivars = Cell<Progress>]
    struct DockBar;

    impl DockBar {
        #[unsafe(method(drawRect:))]
        fn draw(&self, _: NSRect) {
            let progress = self.ivars().get();
            let bounds = self.bounds();
            let width = bounds.size.width * 0.74;
            let height = bounds.size.height * 0.085;
            if width <= 0.0 || height <= 0.0 {
                return;
            }
            let x = bounds.origin.x + (bounds.size.width - width) * 0.5;
            let y = bounds.origin.y + bounds.size.height * 0.11;
            let track = NSRect::new(NSPoint::new(x, y), NSSize::new(width, height));
            NSColor::colorWithSRGBRed_green_blue_alpha(0.06, 0.06, 0.06, 0.88).setFill();
            fill(track);

            let (start, end, color) = match progress {
                Progress::Indeterminate => {
                    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
                    let advance = (START.get_or_init(Instant::now).elapsed().as_secs_f64() * 0.85).rem_euclid(1.0);
                    let start = 0.70 * (1.0 - (2.0 * advance - 1.0).abs());
                    (start, start + 0.30, NSColor::controlAccentColor())
                }
                Progress::Normal(value) => (0.0, value, NSColor::controlAccentColor()),
                Progress::Paused(value) => (0.0, value, NSColor::systemOrangeColor()),
                Progress::Error(value) => (0.0, value, NSColor::systemRedColor()),
            };
            let inset = height * 0.13;
            let inner = (width - 2.0 * inset).max(0.0);
            if end > start {
                let bar = NSRect::new(
                    NSPoint::new(x + inset + inner * start, y + inset),
                    NSSize::new(inner * (end - start), height - 2.0 * inset),
                );
                color.setFill();
                fill(bar);
            }
        }
    }
);

fn fill(rect: NSRect) {
    let radius = 0.5 * rect.size.width.min(rect.size.height);
    NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(rect, radius, radius).fill();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_stays_in_range_and_preserves_its_status() {
        assert_eq!(Progress::from(TaskbarProgress::Normal(0.5)), Progress::Normal(0.5));
        assert_eq!(Progress::from(TaskbarProgress::Paused(1.5)), Progress::Paused(1.0));
        assert_eq!(Progress::from(TaskbarProgress::Error(f32::NAN)), Progress::Error(0.0));
        assert_eq!(Progress::from(TaskbarProgress::Indeterminate), Progress::Indeterminate);
    }
}
