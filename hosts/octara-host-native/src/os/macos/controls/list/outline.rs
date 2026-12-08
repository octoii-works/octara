//! Outline data source, native selection and expansion.

use super::{NativeListEvent, NativeListProps, State, actions, row};
use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSButton, NSControlTextEditingDelegate, NSEvent, NSMenu, NSOutlineView, NSOutlineViewDataSource, NSOutlineViewDelegate, NSTableColumn,
    NSTableColumnResizingOptions, NSTableRowActionEdge, NSTableView, NSTableViewColumnAutoresizingStyle, NSTableViewDelegate,
    NSTableViewRowAction, NSView,
};
use objc2_foundation::{NSArray, NSNotification, NSRect, NSString};
use octara::native_controls::NativeListRow;
use std::rc::Rc;

pub(super) struct ItemData {
    pub generation: u64,
    pub revision: u64,
    pub title: String,
    pub row: Option<NativeListRow>,
    pub children: Vec<Retained<Item>>,
}

define_class!(
    // SAFETY: All outline items are created and accessed on the AppKit thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OctaraStructuredOutlineItem"]
    #[ivars = ItemData]
    pub(super) struct Item;
);

impl Item {
    fn new(data: ItemData, main: MainThreadMarker) -> Retained<Self> {
        // SAFETY: NSObject is initialized after the ivars have been installed.
        unsafe { msg_send![super(main.alloc::<Self>().set_ivars(data)), init] }
    }
}

pub(super) fn items(props: &NativeListProps, generation: u64, main: MainThreadMarker) -> Vec<Retained<Item>> {
    let mut roots = Vec::new();
    for section in &props.sections {
        let children: Vec<_> = section.rows.iter().map(|row| item(row, generation, props.revision, main)).collect();
        if let Some(title) = &section.title {
            roots.push(Item::new(ItemData { generation, revision: props.revision, title: title.clone(), row: None, children }, main));
        } else {
            roots.extend(children);
        }
    }
    roots
}

fn item(row: &NativeListRow, generation: u64, revision: u64, main: MainThreadMarker) -> Retained<Item> {
    let NativeListRow { id, title, subtitle, icon, children, accessory, swipe_actions, context_menu, enabled } = row;
    let children = children.iter().map(|row| item(row, generation, revision, main)).collect();
    let row = NativeListRow {
        id: id.clone(),
        title: title.clone(),
        subtitle: subtitle.clone(),
        icon: icon.clone(),
        children: Vec::new(),
        accessory: *accessory,
        swipe_actions: swipe_actions.clone(),
        context_menu: context_menu.clone(),
        enabled: *enabled,
    };
    Item::new(ItemData { generation, revision, title: title.clone(), row: Some(row), children }, main)
}

define_class!(
    // SAFETY: The NSOutlineView subclass is used on AppKit's main thread.
    #[unsafe(super(NSOutlineView, NSTableView, NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "OctaraStructuredOutline"]
    #[ivars = Weak<Delegate>]
    pub(super) struct Outline;

    impl Outline {
        #[unsafe(method_id(menuForEvent:))]
        fn menu_for_event(&self, event: &NSEvent) -> Option<Retained<NSMenu>> {
            self.ivars().load().and_then(|delegate| {
                let point = self.convertPoint_fromView(event.locationInWindow(), None);
                let row = self.rowAtPoint(point);
                let item = (row >= 0).then(|| self.itemAtRow(row)).flatten()?.downcast::<Item>().ok()?;
                actions::context_menu(&delegate, &item)
            })
        }
    }
);

impl Outline {
    pub(super) fn new(delegate: &Delegate, main: MainThreadMarker) -> Retained<Self> {
        // SAFETY: Initialize the allocated AppKit view with its designated frame initializer.
        let outline: Retained<Self> =
            unsafe { msg_send![super(main.alloc::<Self>().set_ivars(Weak::new(delegate))), initWithFrame: NSRect::ZERO] };
        let column = NSTableColumn::initWithIdentifier(main.alloc(), &NSString::from_str("OctaraStructuredList"));
        column.setResizingMask(NSTableColumnResizingOptions::AutoresizingMask);
        outline.addTableColumn(&column);
        outline.setHeaderView(None);
        outline.setColumnAutoresizingStyle(NSTableViewColumnAutoresizingStyle::LastColumnOnlyAutoresizingStyle);
        outline.setAllowsEmptySelection(true);
        outline.setAllowsMultipleSelection(false);
        // SAFETY: The first column belongs to this view. The owner retains the delegate.
        unsafe {
            outline.setOutlineTableColumn(Some(&column));
            outline.setDataSource(Some(ProtocolObject::from_ref(delegate)));
            outline.setDelegate(Some(ProtocolObject::from_ref(delegate)));
        }
        outline
    }
}

define_class!(
    // SAFETY: AppKit calls the data source and delegate on the main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OctaraStructuredOutlineDelegate"]
    #[ivars = Rc<State>]
    pub(super) struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}
    unsafe impl NSControlTextEditingDelegate for Delegate {}

    // SAFETY: All item arguments come from this data source.
    unsafe impl NSOutlineViewDataSource for Delegate {
        #[unsafe(method(outlineView:numberOfChildrenOfItem:))]
        fn children(&self, _: &NSOutlineView, item: Option<&AnyObject>) -> isize {
            match item {
                None => self.ivars().roots.borrow().len() as isize,
                Some(item) => item.downcast_ref::<Item>().map_or(0, |item| item.ivars().children.len() as isize),
            }
        }

        #[unsafe(method_id(outlineView:child:ofItem:))]
        fn child(&self, _: &NSOutlineView, index: isize, item: Option<&AnyObject>) -> Retained<AnyObject> {
            let child = match item {
                None => self.ivars().roots.borrow().get(index as usize).cloned(),
                Some(item) => item.downcast_ref::<Item>().and_then(|item| item.ivars().children.get(index as usize)).cloned(),
            };
            let child = child.expect("AppKit requested a valid child index from the current outline data");
            child.into_super().into_super()
        }

        #[unsafe(method(outlineView:isItemExpandable:))]
        fn expandable(&self, _: &NSOutlineView, item: &AnyObject) -> bool {
            item.downcast_ref::<Item>().is_some_and(|item| !item.ivars().children.is_empty())
        }
    }

    // SAFETY: AppKit passes live items and sends notifications on the main thread.
    unsafe impl NSOutlineViewDelegate for Delegate {
        #[unsafe(method_id(outlineView:viewForTableColumn:item:))]
        fn cell(&self, outline: &NSOutlineView, _: Option<&NSTableColumn>, item: &AnyObject) -> Option<Retained<NSView>> {
            item.downcast_ref::<Item>().map(|item| row::view(outline, item.ivars(), self.ivars().enabled.get(), self.mtm()))
        }

        #[unsafe(method(outlineView:heightOfRowByItem:))]
        fn row_height(&self, _: &NSOutlineView, item: &AnyObject) -> f64 {
            item.downcast_ref::<Item>().map_or(24.0, |item| {
                if item.ivars().row.as_ref().is_some_and(|row| row.subtitle.is_some()) { 40.0 } else { 24.0 }
            })
        }

        #[unsafe(method(outlineView:isGroupItem:))]
        fn group(&self, _: &NSOutlineView, item: &AnyObject) -> bool {
            item.downcast_ref::<Item>().is_some_and(|item| item.ivars().row.is_none())
        }

        #[unsafe(method(outlineView:shouldSelectItem:))]
        fn should_select(&self, _: &NSOutlineView, item: &AnyObject) -> bool {
            item.downcast_ref::<Item>().is_some_and(|item| self.accepts(item.ivars()))
        }

        #[unsafe(method(outlineViewSelectionDidChange:))]
        fn selected(&self, notice: &NSNotification) {
            let state = self.ivars();
            if state.applying.get() {
                return;
            }
            let Some(table) = notice.object().and_then(|table| table.downcast::<NSOutlineView>().ok()) else { return };
            let row = table.selectedRow();
            let Some(item) = (row >= 0).then(|| table.itemAtRow(row)).flatten().and_then(|item| item.downcast::<Item>().ok()) else { return };
            if self.accepts(item.ivars()) && let Some(row) = &item.ivars().row {
                state.emit(NativeListEvent::Select { id: row.id.clone(), revision: item.ivars().revision });
            }
        }

        #[unsafe(method(outlineView:shouldExpandItem:))]
        fn should_expand(&self, _: &NSOutlineView, item: &AnyObject) -> bool {
            self.expand(item, true)
        }

        #[unsafe(method(outlineView:shouldCollapseItem:))]
        fn should_collapse(&self, _: &NSOutlineView, item: &AnyObject) -> bool {
            self.expand(item, false)
        }
    }

    // SAFETY: NSOutlineView inherits AppKit's row swipe delegate callback.
    unsafe impl NSTableViewDelegate for Delegate {
        #[unsafe(method_id(tableView:rowActionsForRow:edge:))]
        fn swipe(&self, table: &NSTableView, row: isize, edge: NSTableRowActionEdge) -> Retained<NSArray<NSTableViewRowAction>> {
            if edge == NSTableRowActionEdge::Trailing && row >= 0
                && let Some(outline) = table.downcast_ref::<NSOutlineView>()
                && let Some(item) = outline.itemAtRow(row).and_then(|item| item.downcast::<Item>().ok())
            {
                actions::swipe(self, &item)
            } else {
                NSArray::new()
            }
        }
    }

    impl Delegate {
        #[unsafe(method(octaraStructuredListRefresh:))]
        fn refresh(&self, button: &NSButton) {
            let state = self.ivars();
            if button.isEnabled() && !state.refresh_sent.get()
                && state.emit(NativeListEvent::Refresh { revision: state.revision.get() })
            {
                state.refresh_sent.set(true);
                button.setEnabled(false);
            }
        }

        #[unsafe(method(octaraStructuredListAction:))]
        fn menu_action(&self, item: &objc2_app_kit::NSMenuItem) {
            actions::run_menu_action(item);
        }
    }
);

impl Delegate {
    pub(super) fn new(state: Rc<State>, main: MainThreadMarker) -> Retained<Self> {
        // SAFETY: NSObject is initialized on the main thread with the state installed.
        unsafe { msg_send![super(main.alloc::<Self>().set_ivars(state)), init] }
    }

    pub(super) fn accepts(&self, item: &ItemData) -> bool {
        let state = self.ivars();
        state.active.get()
            && state.enabled.get()
            && state.generation.get() == item.generation
            && item.row.as_ref().is_some_and(|row| row.enabled)
    }

    fn expand(&self, item: &AnyObject, expanded: bool) -> bool {
        let Some(item) = item.downcast_ref::<Item>() else { return false };
        let state = self.ivars();
        if state.applying.get() {
            return true;
        }
        let Some(row) = &item.ivars().row else { return expanded };
        self.accepts(item.ivars()) && state.emit(NativeListEvent::Expand { id: row.id.clone(), expanded, revision: item.ivars().revision })
    }
}
