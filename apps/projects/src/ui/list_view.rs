use super::state::{ROWS, State};
use super::symbols;
use crate::model::{Priority, Task, TaskId};
use octara::prelude::*;
use octara_native::spinner;
use octara_ui::{ContextMenuState, MenuState, checkbox, context_menu, list, progress};

const ROW_HEIGHT: f32 = 34.0;
const TOUCH_ROW_HEIGHT: f32 = 44.0;
const ROW_INSET: Length = logical_pixels(8.0);
const COLUMN_GAP: Length = spacing_steps(2.0);

pub(super) fn view(build: &mut BuildCx<'_>, state: State) -> El {
    let progress_value = build.memo(move |r| {
        let (done, total) = r.get(state.progress);
        Some(if total == 0 { 0.0 } else { done as f64 / total as f64 })
    });
    let empty = build.memo(move |r| r.len(state.visible) == 0);
    let options = VirtualOptions { estimated_row_height: ROW_HEIGHT, prefetch_viewports: 0.55, park_capacity: 36, ..Default::default() };
    let toolbar = super::toolbar::view(build, state);
    let total = move |r: &mut ReadCx<'_>| match r.len(state.visible) {
        1 => "1 task".into(),
        count => format!("{count} tasks"),
    };
    let header = hstack()
        .test_id("projects-list-header")
        .fill_width()
        .shrink(0.0)
        .min_width(0)
        .align(Align::Center)
        .spacing(COLUMN_GAP)
        .padding(Edges::xy(ROW_INSET, spacing_steps(1.5)))
        .child(check_column(hstack()))
        .child(reference_column(hstack(), state))
        .child(
            text(total).test_id("projects-result-count").font(Font::Caption).foreground(ColorToken::LabelSecondary).grow(1.0).min_width(0),
        )
        .child(metadata_columns(
            state,
            [
                text("Priority").test_id("projects-column-priority"),
                text("Owner").test_id("projects-column-owner"),
                text("Due").test_id("projects-column-due"),
            ],
        ));
    let tasks = list()
        .test_id(ROWS)
        .label("Tasks")
        .grow(1.0)
        .basis(0.0)
        .min_height(0)
        .min_width(0)
        .overflow_y(Overflow::Scroll)
        .observe_scroll(state.task_scroll)
        .child(virtual_each(state.visible, options, move |b, &id, row| task_row(b, state, id, row)))
        .build(build)
        .id(ROWS)
        .on_key(move |w, key| state.navigate(w, key));
    let cycle = vstack()
        .spacing(spacing_steps(1.0))
        .child(
            hstack()
                .align(Align::Center)
                .distribute(Distribute::Between)
                .spacing(spacing_steps(2.0))
                .child(text("Current cycle").font(Font::Subheadline).font_weight(550))
                .child(
                    text(move |r: &mut ReadCx<'_>| {
                        let (done, total) = r.get(state.progress);
                        format!("{done} of {total} done")
                    })
                    .test_id("projects-cycle-summary")
                    .font(Font::Caption)
                    .monospaced_digits(true)
                    .foreground(ColorToken::LabelSecondary),
                ),
        )
        .child(
            progress(progress_value)
                .min_height(2.0)
                .style_track(|p| p.height(2.0))
                .label("Current cycle completion")
                .test_id("projects-cycle-progress"),
        );
    let sync_status = hstack()
        .test_id("projects-sync-status")
        .visible_when(state.syncing)
        .align(Align::Center)
        .spacing(spacing_steps(2.0))
        .semantic_role(SemanticRole::Status)
        .child(spinner().label("Synchronizing"))
        .child(text("Synchronizing workspace").font(Font::Caption).foreground(ColorToken::LabelSecondary));

    let content = vstack()
        .grow(1.0)
        .basis(0.0)
        .min_width(0)
        .min_height(0)
        .padding(Edges::horizontal(ROW_INSET))
        .spacing(4.0)
        .child(cycle.padding(Edges::all(ROW_INSET)))
        .child(sync_status)
        .child(vstack().child(header).child(super::toolbar::separator()))
        .child(tasks.visible_when(move |r: &mut ReadCx<'_>| !r.get(empty)))
        .child(
            vstack()
                .grow(1.0)
                .min_height(0)
                .align(Align::Center)
                .distribute(Distribute::Center)
                .spacing(spacing_steps(2.0))
                .visible_when(empty)
                .child(text("No matching tasks").font(Font::Headline))
                .child(
                    text("Try a different search or reset your filters.").font(Font::Subheadline).foreground(ColorToken::LabelSecondary),
                ),
        );
    vstack()
        .test_id("projects-list-pane")
        .observe_geometry(state.list_bounds)
        .fill()
        .min_width(0)
        .min_height(0)
        .background(ColorToken::Canvas)
        .child(toolbar)
        .child(content)
}

fn task_row(build: &mut BuildCx<'_>, state: State, id: TaskId, task: RowSignal<Task>) -> El {
    let row_id = format!("projects-task-{id}");
    let geometry = build.signal(None::<LayoutBox>);
    let focus_id = row_id.clone();
    build.watch(
        move |r| r.get(state.pending_focus) == Some(id) && r.get(geometry).is_some(),
        move |w, pending, _| {
            if *pending {
                w.set(state.pending_focus, None);
                w.focus(&focus_id);
            }
        },
    );
    let completion =
        build.binding(move |r| r.try_with(task, |task| task.done).unwrap_or(false), move |w, done| state.set_done(w, id, done));
    let title = bind(move |r| r.try_with(task, |task| task.title.clone()).unwrap_or_default());
    let checkbox = checkbox(completion)
        .label(bind(move |r| {
            r.try_with(task, |task| {
                let action = if task.done { "Reopen" } else { "Complete" };
                format!("{action} {}", task.title)
            })
            .unwrap_or_default()
        }))
        .test_id(format!("projects-complete-{id}"))
        .build()
        .on_key(move |w, key| state.navigate(w, key));
    let metadata = metadata_columns(
        state,
        [
            text(bind(move |r| r.try_with(task, |task| task.priority.label()).unwrap_or_default()))
                .test_id(format!("projects-task-priority-{id}"))
                .foreground(move |r: &mut ReadCx<'_>| match r.try_with(task, |task| task.priority).unwrap_or_default() {
                    Priority::Urgent => ColorToken::Danger,
                    Priority::High => ColorToken::Warning,
                    Priority::Normal => ColorToken::LabelSecondary,
                    Priority::Low => ColorToken::LabelTertiary,
                }),
            text(bind(move |r| r.try_with(task, |task| task.assignee.label()).unwrap_or_default()))
                .test_id(format!("projects-task-owner-{id}")),
            text(bind(move |r| r.try_with(task, |task| short_due(&task.due).to_owned()).unwrap_or_default()))
                .test_id(format!("projects-task-due-{id}")),
        ],
    );

    let open = build.signal(false);
    let toggle = format!("projects.task.toggle.{id}");
    let copy = format!("projects.task.link.{id}");
    let delete = format!("projects.task.delete.{id}");
    let menu = {
        let toggle = toggle.clone();
        let copy = copy.clone();
        let delete = delete.clone();
        MenuState::new(build, open, move |r| {
            let done = r.try_with(task, |task| task.done).unwrap_or_default();
            Menu {
                name: "Task actions".into(),
                items: vec![
                    action(&toggle, if done { "Reopen task" } else { "Mark complete" }),
                    action(&copy, "Copy task link"),
                    MenuItem::Separator,
                    action(&delete, "Delete task…"),
                ],
            }
        })
    };
    let row = hstack()
        .observe_geometry(geometry)
        .semantic_key(format!("task:{id}"))
        .semantic_role(SemanticRole::Item)
        .label(move |r: &mut ReadCx<'_>| r.try_with(task, |task| std::sync::Arc::<str>::from(task.title.as_str())).unwrap_or_default())
        .focusable()
        .select_none()
        .height(ROW_HEIGHT)
        .for_input_mode(InputMode::Touch, |p| p.height(TOUCH_ROW_HEIGHT))
        .fill_width()
        .min_width(0)
        .align(Align::Center)
        .padding(Edges::horizontal(ROW_INSET))
        .spacing(COLUMN_GAP)
        .corner_radius(RadiusToken::Small)
        .selected(move |r: &mut ReadCx<'_>| r.get(state.selected) == Some(id))
        .hover(|p| p.background(ColorToken::FillHover))
        .for_state(octara::State::SELECTED, |p| p.background(ColorToken::FillSelected))
        .focus_visible(|p| p.ring(2).ring_color(ColorToken::Focus.alpha(0.55)))
        .on_tap(move |w| state.open(w, id))
        .on_key(move |w, key| {
            if key.modifiers.is_empty() && key.key == Key::Enter {
                state.open(w, id);
                true
            } else {
                state.navigate(w, key)
            }
        })
        .on_command(toggle, move |w| {
            let done = w.get(completion);
            state.set_done(w, id, !done);
        })
        .on_command(copy, move |w| copy_link(state, w, id))
        .on_command(delete, move |w| w.set(state.delete_target, Some(id)))
        .child(check_column(checkbox))
        .child(reference_column(
            text(format!("PRJ-{id}")).font(Font::Caption).monospaced_digits(true).foreground(ColorToken::LabelSecondary),
            state,
        ))
        .child(
            text(title)
                .test_id(format!("projects-task-title-{id}"))
                .font(Font::Subheadline)
                .foreground(move |r: &mut ReadCx<'_>| if r.get(completion) { ColorToken::LabelSecondary } else { ColorToken::Label })
                .grow(1.0)
                .min_width(0)
                .line_limit(2),
        )
        .child(icon(symbols::caret_right()).size(13.0).foreground(ColorToken::LabelSecondary).decorative().visible_when(state.list_narrow))
        .child(metadata);
    context_menu(ContextMenuState::new(build, menu)).test_id(format!("projects-task-{id}")).trigger(row).build(build)
}

fn check_column(control: El) -> El {
    hstack().width(20.0).fixed().align(Align::Center).for_input_mode(InputMode::Touch, |p| p.width(44.0)).child(control)
}

fn reference_column(element: El, state: State) -> El {
    element.width(62.0).fixed().visible_when(move |r: &mut ReadCx<'_>| !r.get(state.list_narrow))
}

fn metadata_columns(state: State, columns: [El; 3]) -> El {
    hstack()
        .fixed()
        .align(Align::Center)
        .spacing(COLUMN_GAP)
        .font(Font::Caption)
        .foreground(ColorToken::LabelSecondary)
        .visible_when(move |r: &mut ReadCx<'_>| !r.get(state.list_narrow))
        .children(columns.into_iter().zip([68.0, 77.0, 62.0]).map(|(column, width)| column.width(width).fixed().line_limit(1)))
}

fn short_due(due: &str) -> &str {
    if due.is_empty() { "—" } else { due.split(',').next().unwrap_or(due) }
}

pub(super) fn action(id: &str, label: &str) -> MenuItem {
    MenuItem::Action {
        id: id.into(),
        label: label.into(),
        enabled: true,
        checked: None,
        shortcut: None,
        icon: None,
        role: Default::default(),
        subtitle: None,
    }
}

fn copy_link(state: State, w: &mut WriteCx<'_>, id: TaskId) {
    w.write_clipboard(vec![ClipboardItem::Text(format!("{}{id}", super::TASK_LINK))], move |w, outcome| {
        state.notice(
            w,
            match outcome {
                HostOutcome::ClipboardWritten => "Task link copied",
                HostOutcome::ClipboardSentOsc52 => "Task link sent to the terminal clipboard",
                _ => "Could not copy the task link",
            },
        );
    });
}
