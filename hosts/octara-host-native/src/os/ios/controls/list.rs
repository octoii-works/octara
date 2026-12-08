//! A native UIKit table with revision-bound row actions.

mod actions;

use super::{overlay_parent, place_view};
use dispatch2::{DispatchQueue, MainThreadBound};
use objc2::rc::{Retained, Weak};
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_core_foundation::{CGPoint, CGRect};
use objc2_foundation::{NSIndexPath, NSString};
use objc2_ui_kit::{
    NSIndexPathUIKitAdditions, UIColor, UIContextMenuConfiguration, UIControlEvents, UIRefreshControl, UIScrollViewDelegate,
    UISwipeActionsConfiguration, UITableView, UITableViewCell, UITableViewCellAccessoryType, UITableViewCellSelectionStyle,
    UITableViewCellStyle, UITableViewDataSource, UITableViewDelegate, UITableViewScrollPosition, UITableViewStyle, UIView,
    UIViewAutoresizing,
};
use octara::module::{
    CallTicket, HostSurface, HostSurfaceKind, ModuleDispatcher, ModuleError, NativeControlCommon, NativeId, NativeModifier,
    NativePlacement, NativeSlot, NativeViewEmitter, PropsDiff, TypedNativeView,
};
use octara::native_controls::{NativeListEvent, NativeListProps, NativeListRow, NativeListStyle, NativeRowAccessory};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeSet,
    rc::Rc,
};

pub(super) struct List {
    view: Retained<UIView>,
    table: Retained<UITableView>,
    delegate: Retained<Delegate>,
    style: NativeListStyle,
    refresh: Option<Retained<UIRefreshControl>>,
}

struct State {
    emitter: NativeViewEmitter,
    active: Cell<bool>,
    enabled: Cell<bool>,
    generation: Cell<u64>,
    revision: Cell<u64>,
    refresh_sent: Cell<bool>,
    refreshing: Cell<bool>,
    refresh_queued: Cell<bool>,
    data: RefCell<Vec<Section>>,
    selection: RefCell<Option<(Retained<NSIndexPath>, actions::Target)>>,
}

impl State {
    fn emit(&self, event: NativeListEvent) -> bool {
        self.active.get() && self.enabled.get() && self.emitter.emit("native-list", event, None).is_ok()
    }

    fn row(&self, path: &NSIndexPath) -> Option<Row> {
        let section = usize::try_from(path.section()).ok()?;
        let row = usize::try_from(path.row()).ok()?;
        self.data.borrow().get(section)?.rows.get(row).cloned()
    }

    fn can_use(&self, row: &Row) -> bool {
        self.active.get() && self.enabled.get() && row.content.enabled
    }
}

struct Section {
    title: Option<String>,
    rows: Vec<Row>,
}

#[derive(Clone)]
struct Row {
    content: NativeListRow,
    depth: usize,
    branch: Option<bool>,
}

fn sections(props: &NativeListProps) -> Vec<Section> {
    let expanded: BTreeSet<_> = props.expanded.iter().map(String::as_str).collect();
    props
        .sections
        .iter()
        .map(|section| {
            let mut rows = Vec::new();
            let mut pending: Vec<_> = section.rows.iter().rev().map(|row| (row, 0)).collect();
            while let Some((row, depth)) = pending.pop() {
                let branch = (!row.children.is_empty()).then(|| expanded.contains(row.id.as_str()));
                let NativeListRow { id, title, subtitle, icon, children, accessory, swipe_actions, context_menu, enabled } = row;
                rows.push(Row {
                    content: NativeListRow {
                        id: id.clone(),
                        title: title.clone(),
                        subtitle: subtitle.clone(),
                        icon: icon.clone(),
                        children: Vec::new(),
                        accessory: *accessory,
                        swipe_actions: swipe_actions.clone(),
                        context_menu: context_menu.clone(),
                        enabled: *enabled,
                    },
                    depth,
                    branch,
                });
                if branch == Some(true) {
                    pending.extend(children.iter().rev().map(|child| (child, depth + 1)));
                }
            }
            Section { title: section.title.clone(), rows }
        })
        .collect()
}

define_class!(
    // SAFETY: UIKit invokes this data source, delegate and refresh target on the main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OctaraStructuredTableDelegate"]
    #[ivars = Rc<State>]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    // SAFETY: The table holds a weak delegate. The list retains this object through teardown.
    unsafe impl UIScrollViewDelegate for Delegate {}

    // SAFETY: Each selector uses UITableView's declared signatures.
    unsafe impl UITableViewDataSource for Delegate {
        #[unsafe(method(numberOfSectionsInTableView:))]
        fn number_of_sections(&self, _: &UITableView) -> isize {
            self.ivars().data.borrow().len() as isize
        }

        #[unsafe(method(tableView:numberOfRowsInSection:))]
        fn number_of_rows(&self, _: &UITableView, section: isize) -> isize {
            self.ivars().data.borrow().get(section as usize).map_or(0, |section| section.rows.len() as isize)
        }

        #[unsafe(method_id(tableView:titleForHeaderInSection:))]
        fn header(&self, _: &UITableView, section: isize) -> Option<Retained<NSString>> {
            let data = self.ivars().data.borrow();
            data.get(section as usize).and_then(|section| section.title.as_deref()).map(NSString::from_str)
        }

        #[unsafe(method_id(tableView:cellForRowAtIndexPath:))]
        fn cell(&self, table: &UITableView, path: &NSIndexPath) -> Retained<UITableViewCell> {
            let reuse = NSString::from_str("OctaraNativeListRow");
            let cell = table.dequeueReusableCellWithIdentifier(&reuse).unwrap_or_else(|| {
                UITableViewCell::initWithStyle_reuseIdentifier(self.mtm().alloc(), UITableViewCellStyle::Default, Some(&reuse))
            });
            let config = cell.defaultContentConfiguration();
            cell.setAccessoryView(None);
            cell.setAccessoryType(UITableViewCellAccessoryType::None);
            cell.setUserInteractionEnabled(false);
            cell.setSelectionStyle(UITableViewCellSelectionStyle::None);
            if let Some(row) = self.ivars().row(path) {
                let enabled = self.ivars().can_use(&row);
                let content = &row.content;
                config.setText(Some(&NSString::from_str(&content.title)));
                config.setSecondaryText(content.subtitle.as_deref().map(NSString::from_str).as_deref());
                config.setImage(content.icon.as_ref().and_then(|icon| crate::os::apple_symbols::icon_image(icon, 16.0)).as_deref());
                cell.setIndentationLevel(row.depth as isize);
                cell.setUserInteractionEnabled(enabled);
                cell.setAlpha(if enabled { 1.0 } else { 0.5 });
                if enabled {
                    cell.setSelectionStyle(UITableViewCellSelectionStyle::Default);
                }
                match (row.branch, &content.accessory) {
                    (Some(expanded), _) => cell.setAccessoryView(Some(&actions::accessory(self.ivars(), &row, Some(expanded), self.mtm()))),
                    (_, NativeRowAccessory::Detail) => cell.setAccessoryView(Some(&actions::accessory(self.ivars(), &row, None, self.mtm()))),
                    (_, NativeRowAccessory::Disclosure) => cell.setAccessoryType(UITableViewCellAccessoryType::DisclosureIndicator),
                    (_, NativeRowAccessory::Checkmark) => cell.setAccessoryType(UITableViewCellAccessoryType::Checkmark),
                    (_, NativeRowAccessory::None) => {}
                }
            }
            cell.setContentConfiguration(Some(ProtocolObject::from_ref(&*config)));
            cell
        }
    }

    // SAFETY: UIKit supplies live table views and index paths on the main thread.
    unsafe impl UITableViewDelegate for Delegate {
        #[unsafe(method_id(tableView:willSelectRowAtIndexPath:))]
        fn will_select(&self, _: &UITableView, path: &NSIndexPath) -> Option<Retained<NSIndexPath>> {
            let state = self.ivars();
            state.row(path).filter(|row| state.can_use(row)).map(|row| {
                let path = objc2::Message::retain(path);
                state.selection.replace(Some((path.clone(), actions::Target::new(state, &row))));
                path
            })
        }

        #[unsafe(method(tableView:didSelectRowAtIndexPath:))]
        fn selected(&self, _: &UITableView, path: &NSIndexPath) {
            if let Some((selected, action)) = self.ivars().selection.take()
                && &*selected == path
            {
                action.select();
            }
        }

        #[unsafe(method_id(tableView:trailingSwipeActionsConfigurationForRowAtIndexPath:))]
        fn swipe(&self, _: &UITableView, path: &NSIndexPath) -> Option<Retained<UISwipeActionsConfiguration>> {
            let state = self.ivars();
            state.row(path).filter(|row| state.can_use(row)).and_then(|row| actions::swipe(state, &row, self.mtm()))
        }

        #[unsafe(method_id(tableView:contextMenuConfigurationForRowAtIndexPath:point:))]
        fn context_menu(&self, _: &UITableView, path: &NSIndexPath, _: CGPoint) -> Option<Retained<UIContextMenuConfiguration>> {
            let state = self.ivars();
            state.row(path).filter(|row| state.can_use(row)).and_then(|row| actions::context_menu(state, &row, self.mtm()))
        }
    }

    impl Delegate {
        #[unsafe(method(octaraStructuredListRefresh:))]
        fn refresh(&self, control: &UIRefreshControl) {
            let state = self.ivars();
            if state.refreshing.get() || state.refresh_sent.replace(true) {
                return;
            }
            if !state.emit(NativeListEvent::Refresh { revision: state.revision.get() }) {
                state.refresh_sent.set(false);
                control.endRefreshing();
            }
        }
    }
);

fn table(style: &NativeListStyle, delegate: &Delegate, main: MainThreadMarker) -> Retained<UITableView> {
    let style = match style {
        NativeListStyle::Plain => UITableViewStyle::Plain,
        NativeListStyle::InsetGrouped => UITableViewStyle::InsetGrouped,
        NativeListStyle::Sidebar => UITableViewStyle::Grouped,
    };
    let table = UITableView::initWithFrame_style(main.alloc(), CGRect::ZERO, style);
    if style == UITableViewStyle::Grouped {
        table.setBackgroundColor(Some(&UIColor::clearColor()));
    }
    table.setAutoresizingMask(UIViewAutoresizing::FlexibleWidth | UIViewAutoresizing::FlexibleHeight);
    table.setDataSource(Some(ProtocolObject::from_ref(delegate)));
    // SAFETY: The list retains its delegate across all table callbacks.
    unsafe { table.setDelegate(Some(ProtocolObject::from_ref(delegate))) };
    table
}

impl List {
    fn disconnect(&self) {
        self.delegate.ivars().refresh_queued.set(false);
        self.table.setDataSource(None);
        // SAFETY: Clearing a weak delegate leaves no borrowed target.
        unsafe { self.table.setDelegate(None) };
        self.table.setRefreshControl(None);
        self.table.removeFromSuperview();
    }

    fn sync_refresh(&mut self, props: &NativeListProps) {
        let state = self.delegate.ivars();
        state.refreshing.set(props.refreshing);
        if !props.refreshable {
            self.end_refresh();
            return;
        }
        let refresh = self.refresh.get_or_insert_with(|| {
            let control = UIRefreshControl::new(self.delegate.mtm());
            // SAFETY: The list owns the target and it handles UIRefreshControl value changes.
            unsafe {
                control.addTarget_action_forControlEvents(
                    Some(&*self.delegate),
                    sel!(octaraStructuredListRefresh:),
                    UIControlEvents::ValueChanged,
                );
            }
            control
        });
        if self.table.refreshControl().as_deref() != Some(&*refresh) {
            self.table.setRefreshControl(Some(refresh));
        }
        if !props.refreshing {
            state.refresh_sent.set(false);
            refresh.endRefreshing();
        }
        self.begin_visible_refresh();
    }

    fn begin_visible_refresh(&self) {
        let state = self.delegate.ivars();
        let Some(refresh) = &self.refresh else { return };
        if !state.refreshing.get() || self.view.isHidden() || refresh.isRefreshing() || state.refresh_queued.replace(true) {
            return;
        }
        // The overlay plane becomes visible when the host finishes publishing its frame.
        let pending = MainThreadBound::new((Rc::downgrade(state), Weak::new(&*self.table), Weak::new(&**refresh)), self.delegate.mtm());
        DispatchQueue::main().exec_async(move || {
            let main = MainThreadMarker::new().expect("UIKit refresh runs on the main queue");
            let (state, table, refresh) = pending.into_inner(main);
            let Some(state) = state.upgrade() else { return };
            state.refresh_queued.set(false);
            let (Some(table), Some(refresh)) = (table.load(), refresh.load()) else { return };
            if !state.active.get()
                || !state.refreshing.get()
                || table.refreshControl().as_deref() != Some(&*refresh)
                || refresh.isRefreshing()
                || table.window().is_none_or(|window| window.isHidden())
            {
                return;
            }
            let mut ancestor = Some(Retained::into_super(Retained::into_super(table.clone())));
            while let Some(view) = ancestor {
                if view.isHidden() {
                    return;
                }
                ancestor = view.superview();
            }
            table.layoutIfNeeded();
            refresh.beginRefreshing();
        });
    }

    fn end_refresh(&mut self) {
        let state = self.delegate.ivars();
        state.refresh_sent.set(false);
        state.refresh_queued.set(false);
        if let Some(refresh) = self.refresh.take() {
            // SAFETY: The target-selector pair was installed by this list.
            unsafe {
                refresh.removeTarget_action_forControlEvents(
                    Some(&*self.delegate),
                    Some(sel!(octaraStructuredListRefresh:)),
                    UIControlEvents::ValueChanged,
                );
            }
            refresh.endRefreshing();
            self.table.setRefreshControl(None);
        }
    }
}

impl TypedNativeView for List {
    const KIND: &'static str = "octara.native.list";
    type Props = NativeListProps;
    type Command = ();

    fn supports_slot(surface: HostSurfaceKind, slot: NativeSlot) -> bool {
        surface == HostSurfaceKind::Ios && slot == NativeSlot::Overlay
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
        let view = UIView::new(main);
        view.setHidden(true);
        let state = Rc::new(State {
            emitter,
            active: Cell::new(true),
            enabled: Cell::new(true),
            generation: Cell::new(0),
            revision: Cell::new(props.revision),
            refresh_sent: Cell::new(false),
            refreshing: Cell::new(false),
            refresh_queued: Cell::new(false),
            data: RefCell::default(),
            selection: RefCell::default(),
        });
        // SAFETY: The main-thread NSObject subclass is initialized with its state.
        let delegate: Retained<Delegate> = unsafe { msg_send![super(main.alloc::<Delegate>().set_ivars(state)), init] };
        let table = table(&props.style, &delegate, main);
        view.addSubview(&table);
        parent.addSubview(&view);
        Ok(Self { view, table, delegate, style: props.style, refresh: None })
    }

    fn update(&mut self, diff: PropsDiff<'_, NativeListProps>, common: &NativeControlCommon, _: &[NativeModifier]) {
        let props = diff.new();
        let state = self.delegate.ivars().clone();
        let enabled_changed = state.enabled.replace(!common.disabled) == common.disabled;
        self.table.setUserInteractionEnabled(!common.disabled);
        let style_changed = self.style != props.style;
        if style_changed {
            self.disconnect();
            self.table = table(&props.style, &self.delegate, self.delegate.mtm());
            self.table.setFrame(self.view.bounds());
            self.table.setUserInteractionEnabled(!common.disabled);
            self.view.addSubview(&self.table);
            self.style = props.style;
        }
        let rows_changed =
            diff.is_initial() || diff.old().is_some_and(|old| old.sections != props.sections || old.expanded != props.expanded);
        let revision_changed = state.revision.replace(props.revision) != props.revision;
        if rows_changed || revision_changed || style_changed || enabled_changed {
            state.selection.take();
            state.generation.set(state.generation.get().wrapping_add(1));
            if rows_changed {
                state.data.replace(sections(props));
            }
            self.table.reloadData();
        }
        let selected = props.selected.as_deref().and_then(|selected| {
            state.data.borrow().iter().enumerate().find_map(|(section, data)| {
                let row = data.rows.iter().position(|row| row.content.id == selected && state.can_use(row))?;
                Some(NSIndexPath::indexPathForRow_inSection(row as isize, section as isize))
            })
        });
        if let Some(path) = self.table.indexPathForSelectedRow().filter(|path| Some(path) != selected.as_ref()) {
            self.table.deselectRowAtIndexPath_animated(&path, false);
        }
        if selected.is_some() && self.table.indexPathForSelectedRow() != selected {
            self.table.selectRowAtIndexPath_animated_scrollPosition(selected.as_deref(), false, UITableViewScrollPosition::None);
        }
        if diff.is_initial()
            || revision_changed
            || style_changed
            || diff.old().is_some_and(|old| old.refreshable != props.refreshable || old.refreshing != props.refreshing)
        {
            self.sync_refresh(props);
        }
    }

    fn place(&mut self, placement: &NativePlacement) {
        if place_view(&self.view, placement) {
            self.table.setFrame(self.view.bounds());
            // The initial props can arrive before UIKit has displayed the table.
            self.begin_visible_refresh();
        }
    }

    fn call(&mut self, _: CallTicket, _: (), _: ModuleDispatcher) {}
}

impl Drop for List {
    fn drop(&mut self) {
        self.delegate.ivars().active.set(false);
        self.end_refresh();
        self.disconnect();
        self.view.removeFromSuperview();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use octara::native_controls::NativeListSection;

    #[test]
    fn section_projection_preserves_identity_and_tree_order() {
        let mut props = NativeListProps {
            style: NativeListStyle::Sidebar,
            sections: vec![
                NativeListSection::new(
                    "first",
                    [
                        NativeListRow::new("parent", "Parent")
                            .children([NativeListRow::new("child", "Child").children([NativeListRow::new("hidden", "Hidden")])]),
                        NativeListRow::new("sibling", "Sibling"),
                    ],
                )
                .title("First"),
                NativeListSection::new("empty", []),
            ],
            selected: None,
            expanded: vec!["parent".into()],
            refreshable: false,
            refreshing: false,
            revision: 4,
        };
        let rows = sections(&props);
        assert_eq!(rows[0].title.as_deref(), Some("First"));
        assert!(rows[1].rows.is_empty());
        let order: Vec<_> = rows[0].rows.iter().map(|row| (row.content.id.as_str(), row.depth, row.branch)).collect();
        assert_eq!(order, [("parent", 0, Some(true)), ("child", 1, Some(false)), ("sibling", 0, None)]);

        props.expanded.clear();
        let rows = sections(&props);
        assert_eq!(rows[0].rows.len(), 2);
        assert_eq!(rows[0].rows[0].branch, Some(false));
    }
}
