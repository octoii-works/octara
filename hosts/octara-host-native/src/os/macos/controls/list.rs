//! AppKit outline-backed structured lists with a native scrolling viewport.

mod actions;
mod outline;
mod row;

use super::{overlay_parent, place_view};
use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, sel};
use objc2_app_kit::{NSButton, NSColor, NSScrollView, NSTableViewStyle, NSView};
use objc2_foundation::{NSIndexSet, NSPoint, NSRect, NSSize, NSString};
use octara::module::{
    CallTicket, HostSurface, HostSurfaceKind, ModuleDispatcher, ModuleError, NativeControlCommon, NativeId, NativeModifier,
    NativePlacement, NativeSlot, NativeViewEmitter, PropsDiff, TypedNativeView,
};
use octara::native_controls::{NativeListEvent, NativeListProps, NativeListStyle};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeSet,
    rc::Rc,
};

use outline::{Delegate, Item, Outline};

pub(super) struct List {
    root: Retained<NSView>,
    scroll: Retained<NSScrollView>,
    outline: Retained<Outline>,
    delegate: Retained<Delegate>,
    refresh: Retained<NSButton>,
}

struct State {
    emitter: NativeViewEmitter,
    roots: RefCell<Vec<Retained<Item>>>,
    generation: Cell<u64>,
    revision: Cell<u64>,
    active: Cell<bool>,
    enabled: Cell<bool>,
    applying: Cell<bool>,
    refresh_sent: Cell<bool>,
}

impl State {
    fn emit(&self, event: NativeListEvent) -> bool {
        self.active.get() && self.enabled.get() && self.emitter.emit("native-list", event, None).is_ok()
    }
}

impl List {
    fn layout(&self) {
        let bounds = self.root.bounds();
        let header = if self.refresh.isHidden() { 0.0 } else { 32.0_f64.min(bounds.size.height) };
        let height = (bounds.size.height - header).max(0.0);
        self.scroll.setFrame(NSRect::new(bounds.origin, NSSize::new(bounds.size.width, height)));
        if header != 0.0 {
            let width = 104.0_f64.min(bounds.size.width);
            let x = bounds.origin.x + (bounds.size.width - width) * 0.5;
            self.refresh.setFrame(NSRect::new(NSPoint::new(x, bounds.origin.y + height), NSSize::new(width, header)));
        }
        let size = self.scroll.contentSize();
        if self.outline.frame().size.width != size.width {
            self.outline.setFrameSize(NSSize::new(size.width, self.outline.frame().size.height));
            self.outline.sizeLastColumnToFit();
        }
    }
}

impl TypedNativeView for List {
    const KIND: &'static str = "octara.native.list";
    type Props = NativeListProps;
    type Command = ();

    fn supports_slot(surface: HostSurfaceKind, slot: NativeSlot) -> bool {
        surface == HostSurfaceKind::MacOs && slot == NativeSlot::Overlay
    }

    fn create(
        surface: HostSurface<'_>,
        _: NativeId,
        _: NativeSlot,
        props: &NativeListProps,
        _: &NativeControlCommon,
        _: &[NativeModifier],
        emitter: NativeViewEmitter,
    ) -> Result<Self, ModuleError> {
        let parent = overlay_parent(surface).ok_or(ModuleError::Unavailable)?;
        let main = MainThreadMarker::from(parent);
        let state = Rc::new(State {
            emitter,
            roots: RefCell::default(),
            generation: Cell::new(0),
            revision: Cell::new(props.revision),
            active: Cell::new(true),
            enabled: Cell::new(true),
            applying: Cell::new(false),
            refresh_sent: Cell::new(false),
        });
        let delegate = Delegate::new(state, main);
        let outline = Outline::new(&delegate, main);
        let scroll = NSScrollView::initWithFrame(main.alloc(), NSRect::ZERO);
        scroll.setHasVerticalScroller(true);
        scroll.setAutohidesScrollers(true);
        scroll.setDocumentView(Some(&*outline));
        // SAFETY: The retained delegate implements the button's single-argument selector.
        let refresh = unsafe {
            NSButton::buttonWithTitle_target_action(
                &NSString::from_str("Refresh"),
                Some(&*delegate),
                Some(sel!(octaraStructuredListRefresh:)),
                main,
            )
        };
        let root = NSView::initWithFrame(main.alloc(), NSRect::ZERO);
        root.addSubview(&scroll);
        root.addSubview(&refresh);
        root.setHidden(true);
        parent.addSubview(&root);
        Ok(Self { root, scroll, outline, delegate, refresh })
    }

    fn update(&mut self, diff: PropsDiff<'_, NativeListProps>, common: &NativeControlCommon, _: &[NativeModifier]) {
        let props = diff.new();
        let state = self.delegate.ivars().clone();
        let enabled_changed = state.enabled.replace(!common.disabled) == common.disabled;
        state.applying.set(true);
        let _programmatic = std::mem::DropGuard::new((), |()| state.applying.set(false));
        let style_changed = diff.is_initial() || diff.old().is_some_and(|old| old.style != props.style);
        if style_changed {
            let style = match props.style {
                NativeListStyle::Plain => NSTableViewStyle::Plain,
                NativeListStyle::InsetGrouped => NSTableViewStyle::Inset,
                NativeListStyle::Sidebar => NSTableViewStyle::SourceList,
            };
            self.outline.setStyle(style);
            let sidebar = props.style == NativeListStyle::Sidebar;
            self.scroll.setDrawsBackground(!sidebar);
            let background = if sidebar { NSColor::clearColor() } else { NSColor::controlBackgroundColor() };
            self.outline.setBackgroundColor(&background);
        }

        if style_changed
            || enabled_changed
            || diff
                .old()
                .is_some_and(|old| old.sections != props.sections || old.expanded != props.expanded || old.revision != props.revision)
        {
            let generation = state.generation.get().wrapping_add(1);
            state.generation.set(generation);
            state.revision.set(props.revision);
            let roots = outline::items(props, generation, self.delegate.mtm());
            let old = state.roots.replace(roots);
            self.outline.reloadData();
            // AppKit can consult the previous items while replacing the visible rows.
            drop(old);
        }
        let roots = state.roots.borrow().clone();
        let expanded: BTreeSet<_> = props.expanded.iter().map(String::as_str).collect();
        let mut pending = roots;
        let mut selected = None;
        while let Some(item) = pending.pop() {
            let data = item.ivars();
            if data.row.as_ref().is_none_or(|row| expanded.contains(row.id.as_str())) {
                // SAFETY: The live data source owns this item.
                unsafe { self.outline.expandItem(Some(&item)) };
                pending.extend(data.children.iter().cloned());
            } else {
                // SAFETY: The live data source owns this item.
                unsafe { self.outline.collapseItem(Some(&item)) };
            }
            if !common.disabled
                && let Some(row) = &data.row
                && row.enabled
                && props.selected.as_ref() == Some(&row.id)
            {
                // SAFETY: The item is retained by the current data source.
                selected = usize::try_from(unsafe { self.outline.rowForItem(Some(&item)) }).ok();
            }
        }

        if let Some(selected) = selected {
            if self.outline.selectedRow() != selected as isize {
                self.outline.selectRowIndexes_byExtendingSelection(&NSIndexSet::indexSetWithIndex(selected), false);
            }
        } else if self.outline.selectedRow() >= 0 {
            // SAFETY: This action accepts a nullable sender.
            unsafe { self.outline.deselectAll(None) };
        }
        self.refresh.setHidden(!props.refreshable);
        if !props.refreshable || diff.old().is_some_and(|old| old.revision != props.revision || old.refreshing != props.refreshing) {
            state.refresh_sent.set(false);
        }
        self.refresh.setTitle(&NSString::from_str(if props.refreshing { "Refreshing…" } else { "Refresh" }));
        self.refresh.setEnabled(props.refreshable && !props.refreshing && !common.disabled && !state.refresh_sent.get());
        self.layout();
    }

    fn place(&mut self, placement: &NativePlacement) {
        if place_view(&self.root, placement) {
            self.layout();
        }
    }

    fn call(&mut self, _: CallTicket, _: (), _: ModuleDispatcher) {}
}

impl Drop for List {
    fn drop(&mut self) {
        self.delegate.ivars().active.set(false);
        self.refresh.setEnabled(false);
        // SAFETY: The button and outline outlive each cleared weak target.
        unsafe {
            self.refresh.setTarget(None);
            self.refresh.setAction(None);
            self.outline.setDelegate(None);
            self.outline.setDataSource(None);
        }
        self.root.removeFromSuperview();
    }
}
