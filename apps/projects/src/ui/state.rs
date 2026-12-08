use crate::Options;
use crate::model::{Person, Preferences, Priority, Project, SEED_TASK_COUNT, SortOrder, Task, TaskId, Workspace};
use octara::prelude::*;
use octara_ui::{Pane, SplitPaneOptions, SplitPaneState, SplitPaneValue, ToastOptions, ToastQueue};
use std::collections::BTreeMap;
use std::time::Duration;

pub(super) const ROWS: &str = "projects-task-list";
pub(super) const SEARCH: &str = "projects-search";

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Scope {
    #[default]
    All,
    Mine,
    Cycle,
    Project(Project),
}

impl Scope {
    pub(super) fn title(self) -> &'static str {
        match self {
            Self::All => "All tasks",
            Self::Mine => "Assigned to me",
            Self::Cycle => "Current cycle",
            Self::Project(project) => project.label(),
        }
    }
}

#[derive(Clone, PartialEq)]
struct Filter {
    scope: Scope,
    status: Option<&'static str>,
    priority: Option<Priority>,
    person: Option<Person>,
    mine: bool,
    cycle: bool,
    query: String,
}

impl Filter {
    fn includes(&self, task: &Task) -> bool {
        let in_scope = match self.scope {
            Scope::All => true,
            Scope::Mine => task.assignee == Person::Maya,
            Scope::Cycle => task.current_cycle,
            Scope::Project(project) => task.project == project,
        };
        in_scope
            && match self.status {
                Some("active") => !task.done,
                Some("done") => task.done,
                _ => true,
            }
            && self.priority.is_none_or(|priority| task.priority == priority)
            && self.person.is_none_or(|person| task.assignee == person)
            && (!self.mine || task.assignee == Person::Maya)
            && (!self.cycle || task.current_cycle)
            && (self.query.is_empty() || task.title.to_lowercase().contains(&self.query) || format!("prj-{}", task.id) == self.query)
    }
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum SortKey {
    Recent(i128),
    Priority(Priority, TaskId),
    Title(String, TaskId),
}

impl SortKey {
    fn of(task: &Task, order: SortOrder) -> Self {
        match order {
            SortOrder::Recent => {
                Self::Recent(if task.id <= SEED_TASK_COUNT as TaskId { i128::from(task.id) } else { -i128::from(task.id) })
            }
            SortOrder::Priority => Self::Priority(task.priority, task.id),
            SortOrder::Title => Self::Title(task.title.to_lowercase(), task.id),
        }
    }
}

#[derive(Clone)]
enum Undo {
    Completion(TaskId, bool),
    BatchCompletion(Vec<TaskId>),
    Deletion(Box<Task>),
}

#[derive(Clone, Copy)]
pub(super) struct State {
    pub tasks: StateList<TaskId, Task>,
    pub visible: ReadList<TaskId, Task>,
    pub selected: Signal<Option<TaskId>>,
    pub draft: Signal<String>,
    drafts: Signal<BTreeMap<TaskId, String>>,
    pub detail_scroll: Signal<Vec2>,
    pub scope: Signal<Scope>,
    pub query: Signal<String>,
    pub status: Signal<Option<&'static str>>,
    pub priority: Signal<Option<Priority>>,
    pub person: Signal<Option<Person>>,
    pub mine: Signal<bool>,
    pub cycle: Signal<bool>,
    pub new_task: Signal<bool>,
    pub settings: Signal<bool>,
    pub delete_target: Signal<Option<TaskId>>,
    pub batch_targets: Signal<Vec<TaskId>>,
    pub sort: Signal<SortOrder>,
    next_id: Signal<TaskId>,
    undo: Signal<Option<Undo>>,
    save: Signal<u64>,
    pub toasts: ToastQueue<String>,
    pub syncing: Signal<bool>,
    pub outer: SplitPaneState,
    pub inner: SplitPaneState,
    pub compact: ReadSignal<bool>,
    pub window_compact: ReadSignal<bool>,
    pub work_bounds: Signal<Option<LayoutBox>>,
    pub list_bounds: Signal<Option<LayoutBox>>,
    pub list_narrow: ReadSignal<bool>,
    show_detail: Signal<bool>,
    pub progress: ReadSignal<(usize, usize)>,
    pub task_scroll: Signal<Vec2>,
    pub pending_focus: Signal<Option<TaskId>>,
}

impl State {
    pub(super) fn new(b: &mut BuildCx<'_>, options: Options) -> Self {
        let Workspace { tasks, preferences, next_id } = options.workspace;
        let selected = b.signal(tasks.first().map(|task| task.id));
        let tasks = b.list_from(tasks.into_iter().map(|task| (task.id, task)));
        let scope = b.signal(Scope::All);
        let query = b.signal(String::new());
        let status = b.signal(Some("all"));
        let priority = b.signal(None);
        let person = b.signal(None);
        let mine = b.signal(false);
        let cycle = b.signal(false);
        let sort = b.signal(preferences.sort);
        let filter = b.memo(move |r| Filter {
            scope: r.get(scope),
            status: r.get(status),
            priority: r.get(priority),
            person: r.get(person),
            mine: r.get(mine),
            cycle: r.get(cycle),
            query: r.with(query, |query| query.trim().to_lowercase()),
        });
        let visible =
            tasks
                .read_only()
                .filter_with(b, filter, |task, filter| filter.includes(task))
                .sort_by_with(b, sort, |task, order| SortKey::of(task, *order));
        let current_cycle = tasks.read_only().filter(b, |task| task.current_cycle);
        let completed = current_cycle.filter(b, |task| task.done);
        let progress = b.memo(move |r| (r.len(completed), r.len(current_cycle)));

        let size = b.env().size_class;
        let window_compact = b.memo(move |r| r.get(size) == SizeClass::Compact);
        let work_bounds = b.signal(None::<LayoutBox>);
        let compact = b.memo(move |r| r.get(window_compact) || r.get(work_bounds).is_some_and(|layout| layout.rect.w < 660.0));
        let list_bounds = b.signal(None::<LayoutBox>);
        let list_narrow = b.memo(move |r| r.get(compact) || r.get(list_bounds).is_some_and(|layout| layout.rect.w < 620.0));
        let outer = SplitPaneState::new(
            b,
            SplitPaneValue::new(240.0),
            SplitPaneOptions { min_primary: 196.0, max_primary: 340.0, min_secondary: 255.0, ..Default::default() },
        );
        let show_detail = b.signal(false);
        let inner_size = b.signal(SplitPaneValue::new(791.0));
        let inner_value = b.binding(
            move |r| {
                let mut value = r.get(inner_size);
                if r.get(compact) && !r.get(window_compact) {
                    value.collapsed = Some(if r.get(show_detail) { Pane::Primary } else { Pane::Secondary });
                }
                value
            },
            move |w, value| {
                let mut authored = w.get(inner_size);
                authored.primary_size = value.primary_size;
                authored.collapsed = if w.get(compact) { authored.collapsed } else { value.collapsed };
                w.set_if_changed(inner_size, authored);
            },
        );
        let inner = SplitPaneState::new(
            b,
            inner_value,
            SplitPaneOptions { min_primary: 310.0, max_primary: 1600.0, min_secondary: 315.0, ..Default::default() },
        );
        let state = Self {
            tasks,
            visible,
            selected,
            scope,
            query,
            status,
            priority,
            person,
            mine,
            cycle,
            sort,
            outer,
            inner,
            compact,
            window_compact,
            work_bounds,
            list_bounds,
            list_narrow,
            show_detail,
            progress,
            draft: b.signal(String::new()),
            drafts: b.signal(BTreeMap::new()),
            detail_scroll: b.signal(Vec2::default()),
            task_scroll: b.signal(Vec2::default()),
            new_task: b.signal(false),
            settings: b.signal(false),
            delete_target: b.signal(None),
            batch_targets: b.signal(Vec::new()),
            next_id: b.signal(next_id),
            undo: b.signal(None),
            save: b.signal(0),
            toasts: ToastQueue::new(b),
            syncing: b.signal(false),
            pending_focus: b.signal(None),
        };
        if let Some(store) = options.store {
            b.watch(
                move |r| (r.get(state.save), r.get(state.sort)),
                move |w, _, previous| {
                    if previous.is_some() {
                        let workspace = w.read(|r| state.snapshot(r));
                        if let Err(error) = store.save(&workspace) {
                            state.notice(w, format!("Could not save the workspace. {error}"));
                        }
                    }
                },
            );
        }
        state
    }

    fn snapshot(self, r: &mut ReadCx<'_>) -> Workspace {
        let tasks = r.keys(self.tasks).into_iter().filter_map(|id| r.get_row(self.tasks, &id)).collect();
        Workspace { tasks, preferences: Preferences { sort: r.get(self.sort) }, next_id: r.get(self.next_id) }
    }

    fn changed(self, w: &mut WriteCx<'_>) {
        w.update(self.save, |revision| *revision = revision.wrapping_add(1));
    }

    pub(super) fn notice(self, w: &mut WriteCx<'_>, message: impl Into<String>) {
        self.toasts.push(w, message.into(), ToastOptions::default());
    }

    pub(super) fn choose(self, w: &mut WriteCx<'_>, scope: Scope) {
        w.set_if_changed(self.scope, scope);
        self.outer.show_secondary(w, true);
        self.close_detail(w);
        w.scroll_to_id(ROWS, Vec2::default());
    }

    pub(super) fn show_sidebar(self, w: &mut WriteCx<'_>) {
        if w.get(self.window_compact) {
            self.outer.show_secondary(w, false);
        } else {
            self.outer.toggle(w, Pane::Primary);
        }
    }

    pub(super) fn focus_search(self, w: &mut WriteCx<'_>) {
        self.outer.show_secondary(w, true);
        if w.get(self.compact) {
            self.close_detail(w);
        } else if w.read(|r| self.inner.is_collapsed(r, Pane::Primary)) {
            self.inner.toggle(w, Pane::Primary);
        }
        w.request_command_after_commit("projects.focus-search");
    }

    pub(super) fn select(self, w: &mut WriteCx<'_>, id: TaskId) {
        if w.get(self.selected) == Some(id) {
            return;
        }
        let draft = w.get(self.draft);
        if let Some(previous) = w.get(self.selected) {
            w.update(self.drafts, |drafts| {
                if draft.is_empty() {
                    drafts.remove(&previous);
                } else {
                    drafts.insert(previous, draft);
                }
            });
        }
        let next = w.with(self.drafts, |drafts| drafts.get(&id).cloned()).unwrap_or_default();
        w.set(self.draft, next);
        w.set(self.selected, Some(id));
    }

    pub(super) fn open(self, w: &mut WriteCx<'_>, id: TaskId) {
        self.select(w, id);
        self.outer.show_secondary(w, true);
        self.inner.show_secondary(w, true);
        w.set_if_changed(self.show_detail, true);
    }

    pub(super) fn close_detail(self, w: &mut WriteCx<'_>) {
        self.inner.show_secondary(w, false);
        w.set_if_changed(self.show_detail, false);
    }

    pub(super) fn back(self, w: &mut WriteCx<'_>) {
        if w.read(|r| self.outer.active_pane(r) == Some(Pane::Primary)) {
            self.outer.show_secondary(w, true);
        } else if w.get(self.show_detail) {
            self.close_detail(w);
        } else if w.get(self.window_compact) {
            self.outer.show_secondary(w, false);
        }
    }

    pub(super) fn edit(self, w: &mut WriteCx<'_>, id: TaskId, update: impl FnOnce(&mut Task)) {
        w.update_row(self.tasks, &id, update);
        self.changed(w);
    }

    pub(super) fn create(self, w: &mut WriteCx<'_>, title: String, project: Project, priority: Priority, assignee: Person) {
        let id = w.get(self.next_id);
        let Some(next_id) = id.checked_add(1) else {
            self.notice(w, "Task identifiers are exhausted.");
            return;
        };
        w.set(self.next_id, next_id);
        w.push_row(self.tasks, id, Task::new(id, title, project, priority, assignee));
        self.choose(w, Scope::All);
        self.reset_filters(w);
        w.set(self.query, String::new());
        self.open(w, id);
        w.set(self.new_task, false);
        w.reveal_row(ROWS, id);
        self.changed(w);
        self.notice(w, "Task created");
    }

    pub(super) fn set_done(self, w: &mut WriteCx<'_>, id: TaskId, done: bool) {
        let Some(previous) = w.with_row(self.tasks, &id, |task| task.map(|task| task.done)) else { return };
        if previous != done {
            self.edit(w, id, |task| task.done = done);
            w.set(self.undo, Some(Undo::Completion(id, previous)));
            self.notice(w, if done { "Task completed" } else { "Task reopened" });
        }
    }

    pub(super) fn delete(self, w: &mut WriteCx<'_>, id: TaskId) {
        w.set(self.delete_target, None);
        if let Some(task) = w.remove_row(self.tasks, &id) {
            if w.get(self.selected) == Some(id) {
                self.select_after_deletion(w);
            }
            w.set(self.undo, Some(Undo::Deletion(Box::new(task))));
            self.changed(w);
            self.notice(w, "Task deleted");
        }
    }

    fn select_after_deletion(self, w: &mut WriteCx<'_>) {
        let next = w.read(|r| r.row(self.visible, 0));
        if let Some(next) = next {
            self.select(w, next);
        } else {
            w.set(self.selected, None);
            w.set(self.draft, String::new());
            self.close_detail(w);
        }
    }

    pub(super) fn prepare_batch(self, w: &mut WriteCx<'_>) {
        let pending = w.read(|r| {
            r.keys(self.visible)
                .into_iter()
                .filter(|id| r.with_row(self.tasks, id, |task| task.is_some_and(|task| !task.done)))
                .collect::<Vec<_>>()
        });
        if pending.is_empty() {
            self.notice(w, "All matching tasks are complete");
        } else {
            w.set(self.batch_targets, pending);
        }
    }

    pub(super) fn complete_batch(self, w: &mut WriteCx<'_>) {
        let targets = w.update(self.batch_targets, std::mem::take);
        let mut completed = Vec::new();
        for id in targets {
            if w.with_row(self.tasks, &id, |task| task.is_some_and(|task| !task.done)) {
                w.update_row(self.tasks, &id, |task| task.done = true);
                completed.push(id);
            }
        }
        if !completed.is_empty() {
            let count = completed.len();
            w.set(self.undo, Some(Undo::BatchCompletion(completed)));
            self.changed(w);
            self.notice(w, format!("Completed {count} matching tasks"));
        }
    }

    pub(super) fn has_undo(self, r: &mut ReadCx<'_>) -> bool {
        r.with(self.undo, Option::is_some)
    }

    pub(super) fn undo(self, w: &mut WriteCx<'_>) {
        match w.update(self.undo, Option::take) {
            Some(Undo::Completion(id, done)) => self.edit(w, id, |task| task.done = done),
            Some(Undo::BatchCompletion(ids)) => {
                for id in ids {
                    w.update_row(self.tasks, &id, |task| task.done = false);
                }
                self.changed(w);
            }
            Some(Undo::Deletion(task)) => {
                w.push_row(self.tasks, task.id, *task);
                self.changed(w);
            }
            None => return,
        }
        self.notice(w, "Change undone");
    }

    pub(super) fn reset_filters(self, w: &mut WriteCx<'_>) {
        w.set_if_changed(self.status, Some("all"));
        w.set_if_changed(self.priority, None);
        w.set_if_changed(self.person, None);
        w.set_if_changed(self.mine, false);
        w.set_if_changed(self.cycle, false);
    }

    pub(super) fn sync(self, w: &mut WriteCx<'_>) {
        if w.get(self.syncing) {
            return;
        }
        w.set(self.syncing, true);
        w.spawn("workspace sync", move |task| async move {
            task.sleep(Duration::from_millis(700)).await;
            task.write(|w| {
                w.set(self.syncing, false);
                self.notice(w, "Workspace is up to date");
            });
        });
    }

    pub(super) fn navigate(self, w: &mut WriteCx<'_>, key: &KeyEvent) -> bool {
        if !key.modifiers.is_empty() || !matches!(key.key, Key::Up | Key::Down | Key::Home | Key::End) {
            return false;
        }
        let selected = w.get(self.selected);
        let next = w.read(|r| {
            let last = r.len(self.visible).checked_sub(1)?;
            let rank = selected.and_then(|id| r.rank(self.visible, &id));
            let index = match key.key {
                Key::Up => rank.map_or(last, |rank| rank.saturating_sub(1)),
                Key::Down => rank.map_or(0, |rank| (rank + 1).min(last)),
                Key::Home => 0,
                Key::End => last,
                _ => unreachable!(),
            };
            r.row(self.visible, index)
        });
        if let Some(next) = next {
            self.select(w, next);
            w.set(self.pending_focus, Some(next));
            w.reveal_row(ROWS, next);
        }
        true
    }
}
