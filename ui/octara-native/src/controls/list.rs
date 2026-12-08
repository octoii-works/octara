mod painted;

use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
};

use octara::{
    native_controls::{ControlProps, NativeListProps},
    prelude::*,
};
use octara_headless::collection::recycling::RecycledWindow;

use super::common::{Fields, Projection, control_props, disabling, names};
use crate::modals::action_label;

pub use octara::native_controls::{
    NativeListAction, NativeListEvent, NativeListRow, NativeListSection, NativeListStyle, NativeRowAccessory,
};

const EVENT: &str = "native-list";
const DETAIL_ACTION: &str = "detail";
type ListEvent = Rc<dyn Fn(&mut WriteCx<'_>, &NativeListEvent)>;

/// A structured native list with its own vertical viewport.
///
/// Section IDs and row IDs identify retained data across updates. Row IDs must
/// be unique across all sections and descendants. Use the list's viewport to
/// scroll its contents and place the list directly in a non-scrolling container.
#[must_use]
pub struct NativeList {
    sections: Prop<Vec<NativeListSection>>,
    selected: Option<Binding<Option<String>>>,
    expanded: Option<Binding<Vec<String>>>,
    style: NativeListStyle,
    height: f32,
    refreshing: Prop<bool>,
    refreshable: bool,
    fields: Fields,
    event: Option<ListEvent>,
}

pub fn list(sections: impl IntoIterator<Item = NativeListSection>) -> NativeList {
    NativeList {
        sections: Prop::Static(sections.into_iter().collect()),
        selected: None,
        expanded: None,
        style: NativeListStyle::default(),
        height: 288.0,
        refreshing: Prop::Static(false),
        refreshable: false,
        fields: Fields::new("List"),
        event: None,
    }
}

impl NativeList {
    names!();
    disabling!();

    /// Supplies sections from a signal or another tracked computation.
    pub fn sections(mut self, sections: impl IntoProp<Vec<NativeListSection>>) -> Self {
        self.sections = sections.into_prop();
        self
    }

    pub fn selection(mut self, selected: impl Into<Binding<Option<String>>>) -> Self {
        self.selected = Some(selected.into());
        self
    }

    pub fn expanded(mut self, expanded: impl Into<Binding<Vec<String>>>) -> Self {
        self.expanded = Some(expanded.into());
        self
    }

    pub fn style(mut self, style: NativeListStyle) -> Self {
        self.style = style;
        self
    }

    /// Sets the height of the owned viewport in logical pixels.
    pub fn height(mut self, height: f32) -> Self {
        assert!(height.is_finite() && height > 0.0, "native list requires a positive, finite viewport height");
        self.height = height;
        self
    }

    pub fn refreshable(mut self, enabled: bool) -> Self {
        self.refreshable = enabled;
        self
    }

    pub fn refreshing(mut self, refreshing: impl IntoProp<bool>) -> Self {
        self.refreshing = refreshing.into_prop();
        self
    }

    /// Observes validated user actions after applying selection and expansion.
    /// Without a handler, row actions dispatch their IDs as window commands.
    pub fn on_event(mut self, event: impl Fn(&mut WriteCx<'_>, &NativeListEvent) + 'static) -> Self {
        self.event = Some(Rc::new(event));
        self
    }

    pub fn build(self, build: &mut BuildCx<'_>) -> El {
        let Self { sections, selected, expanded, style, height, refreshing, refreshable, fields, event } = self;
        let projection = Projection::new::<NativeListProps>(build);
        let fields = fields.mount(build);
        let disabled = fields.disabled;
        let id = fields.id.clone().unwrap_or_else(|| "native-list".into());
        let selected = selected.unwrap_or_else(|| build.signal(None).into());
        let expanded = expanded.unwrap_or_else(|| build.signal(Vec::new()).into());
        let sections = tracked(build, sections);
        let refreshing = tracked(build, refreshing);
        let refresh_epoch = build.signal(0_u64);
        let state = build.memo({
            let mut previous: Option<Rc<ListSnapshot>> = None;
            let mut previous_refresh = 0;
            move |read| {
                let sections = read.get(sections);
                let expanded = read.get(expanded);
                let refresh = read.get(refresh_epoch);
                if let Some(snapshot) = &previous
                    && snapshot.sections == sections
                    && snapshot.expanded == expanded
                    && previous_refresh == refresh
                {
                    return snapshot.clone();
                }
                let revision = previous
                    .as_ref()
                    .map_or(1, |snapshot| snapshot.window.revision.checked_add(1).expect("native list revision exhausted"));
                let next = Rc::new(ListSnapshot::new(sections, expanded, revision));
                previous_refresh = refresh;
                previous = Some(next.clone());
                next
            }
        });
        let dispatch = Dispatch { disabled, state, selected, expanded, refreshing, refresh_epoch, refreshable, event };
        let native = move |read: &mut ReadCx<'_>| projection.supports_native(read);
        let role = if style == NativeListStyle::Sidebar { SemanticRole::Tree } else { SemanticRole::List };
        fields.apply(hstack().fill_width().height(height).min_width(0.0).semantic_role(role).child(keyed(
            native,
            move |build, &uses_native| {
                if !uses_native {
                    return painted::viewport(build, projection, style, &id, dispatch.clone());
                }
                let props = build.memo(move |read| {
                    let snapshot = read.get(state);
                    let data = NativeListProps {
                        style,
                        sections: snapshot.sections.clone(),
                        selected: read.get(selected),
                        expanded: snapshot.expanded.clone(),
                        refreshable,
                        refreshing: refreshable && read.get(refreshing),
                        revision: snapshot.window.revision,
                    };
                    control_props(data, read.get(disabled))
                });
                let dispatch = dispatch.clone();
                typed_native_view(NativeListProps::KIND, move |read: &mut ReadCx<'_>| {
                    let (data, common) = read.get(props);
                    TypedNativeProps::new(data, None).with_common(common)
                })
                .native_slot(NativeSlot::Overlay)
                .fill()
                .min_width(0.0)
                .decorative()
                .on_typed_native(move |write, name, event: &NativeListEvent| {
                    if name == EVENT && write.read(native) {
                        dispatch.event(write, event);
                    }
                })
            },
        )))
    }
}

impl IntoView for NativeList {
    fn into_view(self) -> View {
        scoped(move |build| self.build(build))
    }
}

fn tracked<T: Clone + PartialEq + 'static>(build: &mut BuildCx<'_>, mut prop: Prop<T>) -> ReadSignal<T> {
    build.memo(move |read| match &mut prop {
        Prop::Static(value) => value.clone(),
        Prop::Dyn(value) => value(read),
    })
}

#[derive(Clone)]
struct Dispatch {
    disabled: ReadSignal<bool>,
    state: ReadSignal<Rc<ListSnapshot>>,
    selected: Binding<Option<String>>,
    expanded: Binding<Vec<String>>,
    refreshing: ReadSignal<bool>,
    refresh_epoch: Signal<u64>,
    refreshable: bool,
    event: Option<ListEvent>,
}

impl Dispatch {
    fn event(&self, write: &mut WriteCx<'_>, event: &NativeListEvent) {
        if write.get(self.disabled) || !write.with(self.state, |snapshot| snapshot.accepts(event)) {
            return;
        }
        match event {
            NativeListEvent::Select { id, .. } => {
                write.set_if_changed(self.selected, Some(id.clone()));
            }
            NativeListEvent::Expand { id, expanded, .. } => {
                let mut value = write.get(self.expanded);
                if *expanded {
                    if !value.contains(id) {
                        value.push(id.clone());
                    }
                } else {
                    value.retain(|row| row != id);
                }
                if !write.set_if_changed(self.expanded, value) {
                    return;
                }
            }
            NativeListEvent::Refresh { .. } => {
                if !self.refreshable || write.get(self.refreshing) {
                    return;
                }
                // A synchronous refresh may leave the data and loading state unchanged.
                // Advancing the revision acknowledges the request to the host either way.
                write.update(self.refresh_epoch, |epoch| *epoch = epoch.checked_add(1).expect("list refresh epoch exhausted"));
            }
            NativeListEvent::Action { .. } => {}
        }
        if let Some(notify) = &self.event {
            notify(write, event);
        } else if let NativeListEvent::Action { action, .. } = event {
            write.request_command_after_commit(action);
        }
    }

    fn refresh(&self, write: &mut WriteCx<'_>) {
        let revision = write.with(self.state, |snapshot| snapshot.window.revision);
        self.event(write, &NativeListEvent::Refresh { revision });
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum EntryKey {
    Header(String, usize),
    Row(String, usize),
}

#[derive(Clone, PartialEq)]
enum Entry {
    Header(String),
    Row(Rc<VisibleRow>),
}

#[derive(Clone, PartialEq)]
struct VisibleRow {
    id: String,
    title: String,
    subtitle: Option<String>,
    icon: Option<Icon>,
    depth: usize,
    has_children: bool,
    expanded: bool,
    accessory: NativeRowAccessory,
    swipe_actions: Vec<NativeListAction>,
    context_menu: Option<Menu>,
    enabled: bool,
}

#[derive(PartialEq)]
struct ListSnapshot {
    window: RecycledWindow,
    sections: Vec<NativeListSection>,
    expanded: Vec<String>,
    entries: Vec<(EntryKey, Entry)>,
    rows: HashMap<String, Option<usize>>,
}

impl ListSnapshot {
    fn new(sections: Vec<NativeListSection>, expanded: Vec<String>, revision: u64) -> Self {
        let mut entries = Vec::new();
        let mut rows = HashMap::new();
        let mut occurrences = HashMap::new();
        let mut section_occurrences = HashMap::new();
        let open: HashSet<_> = expanded.iter().map(String::as_str).collect();
        for section in &sections {
            if let Some(title) = &section.title {
                let occurrence = next_occurrence(&mut section_occurrences, &section.id);
                entries.push((EntryKey::Header(section.id.clone(), occurrence), Entry::Header(title.clone())));
            }
            let mut stack: Vec<_> = section.rows.iter().rev().map(|row| (row, 0, true)).collect();
            while let Some((row, depth, visible)) = stack.pop() {
                let has_children = !row.children.is_empty();
                let expanded = has_children && open.contains(row.id.as_str());
                stack.extend(row.children.iter().rev().map(|child| (child, depth + 1, visible && expanded)));
                rows.entry(row.id.clone()).and_modify(|index| *index = None).or_insert(visible.then_some(entries.len()));
                if !visible {
                    continue;
                }
                let occurrence = next_occurrence(&mut occurrences, &row.id);
                entries.push((
                    EntryKey::Row(row.id.clone(), occurrence),
                    Entry::Row(Rc::new(VisibleRow {
                        id: row.id.clone(),
                        title: row.title.clone(),
                        subtitle: row.subtitle.clone(),
                        icon: row.icon.clone(),
                        depth,
                        has_children,
                        expanded,
                        accessory: row.accessory,
                        swipe_actions: row.swipe_actions.clone(),
                        context_menu: row.context_menu.clone(),
                        enabled: row.enabled,
                    })),
                ));
            }
        }
        let window = RecycledWindow { first: 0, last: entries.len(), revision };
        Self { window, sections, expanded, entries, rows }
    }

    fn accepts(&self, event: &NativeListEvent) -> bool {
        if !self.window.is_current_revision(event.revision()) {
            return false;
        }
        let id = match event {
            NativeListEvent::Select { id, .. } | NativeListEvent::Expand { id, .. } | NativeListEvent::Action { id, .. } => id,
            NativeListEvent::Refresh { .. } => return true,
        };
        let Some(Some(index)) = self.rows.get(id) else { return false };
        let Entry::Row(row) = &self.entries[*index].1 else { return false };
        if !row.enabled {
            return false;
        }
        match event {
            NativeListEvent::Expand { .. } => row.has_children,
            NativeListEvent::Action { action, .. } => {
                (row.accessory == NativeRowAccessory::Detail && action == DETAIL_ACTION)
                    || row.swipe_actions.iter().any(|item| item.id == *action)
                    || row.context_menu.as_ref().and_then(|menu| action_label(menu, action)).is_some()
            }
            _ => true,
        }
    }
}

fn next_occurrence<'a>(occurrences: &mut HashMap<&'a str, usize>, id: &'a str) -> usize {
    let count = occurrences.entry(id).or_default();
    let occurrence = *count;
    *count += 1;
    occurrence
}
