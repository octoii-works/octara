use std::{fmt::Display, hash::Hash};

use octara::prelude::*;
use octara_headless::SelectionModel;
use octara_ui::{Choice, FormRowInfo, ListboxState, ModalAction, OverlayExt, form_row, radio_group, secure_field, select, text_field};

use super::State;
use crate::model::{Person, Priority, Project, SortOrder};

const TITLE_LIMIT: usize = 120;

pub(super) fn view(b: &mut BuildCx<'_>, state: State) -> El {
    vstack()
        .position(Position::Absolute)
        .size(0)
        .child(create_dialog(b, state))
        .child(delete_dialog(b, state))
        .child(batch_dialog(b, state))
        .child(settings_dialog(b, state))
}

fn create_dialog(b: &mut BuildCx<'_>, state: State) -> El {
    let title = b.signal(String::new());
    let submitted = b.signal(false);
    let project = b.signal(Project::default());
    let priority = b.signal(Priority::default());
    let assignee = b.signal(Person::default());
    b.watch(
        move |r| r.get(state.new_task),
        move |w, open, _| {
            if !open {
                w.set(title, String::new());
                w.set(submitted, false);
                w.set(project, Project::default());
                w.set(priority, Priority::default());
                w.set(assignee, Person::default());
            }
        },
    );

    let submit = move |w: &mut WriteCx<'_>| {
        if !w.get(state.new_task) {
            return;
        }
        let draft = w.get(title);
        let title = draft.trim();
        if title_error(title, true).is_some() {
            w.set(submitted, true);
            w.focus("projects-create-title");
            return;
        }
        let (project, priority, assignee) = (w.get(project), w.get(priority), w.get(assignee));
        state.create(w, title.to_owned(), project, priority, assignee);
    };

    vstack().size(0).sheet(state.new_task.into(), move |sheet| {
        sheet
            .test_id("projects-create-dialog")
            .title("New task")
            .dismiss_on_outside_press(false)
            .cancel_action("Cancel")
            .primary_action_config(ModalAction::new("Create task", submit).test_id("projects-create-submit").closes_on_tap(false))
            .content(move |b| {
                let title_input = text_field(title.into())
                    .autofocus()
                    .submit_on_enter()
                    .on_submit(submit)
                    .fill_width()
                    .build()
                    .semantic_role(SemanticRole::Input);
                let title_field = form_row("Task title")
                    .test_id("projects-create-title")
                    .info(move |r: &mut ReadCx<'_>| {
                        let submitted = r.get(submitted);
                        FormRowInfo {
                            error: r.with(title, |title| title_error(title.trim(), submitted)),
                            required: true,
                            ..FormRowInfo::default()
                        }
                    })
                    .control(title_input);

                vstack()
                    .fill_width()
                    .spacing(spacing_steps(4.0))
                    .child(title_field)
                    .child(choice_field(b, "projects-create-project", "Project", project, Project::ALL, Project::label))
                    .child(
                        hstack()
                            .fill_width()
                            .wrap(FlexWrap::Wrap)
                            .spacing(spacing_steps(3.0))
                            .child(
                                choice_field(b, "projects-create-priority", "Priority", priority, Priority::ALL, Priority::label)
                                    .grow(1.0)
                                    .basis(144.0),
                            )
                            .child(
                                choice_field(b, "projects-create-assignee", "Assignee", assignee, Person::ALL, Person::label)
                                    .grow(1.0)
                                    .basis(144.0),
                            ),
                    )
            })
    })
}

fn title_error(title: &str, submitted: bool) -> Option<String> {
    if title.is_empty() && submitted {
        return Some("Enter a task title.".into());
    }

    title.chars().nth(TITLE_LIMIT).map(|_| format!("Use {TITLE_LIMIT} characters or fewer."))
}

fn single_choice<K: Copy + 'static>(b: &mut BuildCx<'_>, value: Signal<K>) -> Binding<Option<K>> {
    b.binding(
        move |r| Some(r.get(value)),
        move |w, selected| {
            if let Some(selected) = selected {
                w.set(value, selected);
            }
        },
    )
}

fn choice_field<K, L>(
    b: &mut BuildCx<'_>,
    id: &'static str,
    label: &'static str,
    value: Signal<K>,
    options: impl AsRef<[K]>,
    caption: impl Fn(K) -> L,
) -> El
where
    K: Copy + Eq + Hash + Display + 'static,
    L: Into<String>,
{
    let choices = b.list_from(options.as_ref().iter().copied().map(|option| (option, Choice::new(caption(option)))));
    let selected = single_choice(b, value);
    let picker = ListboxState::new(b, choices, SelectionModel::Single(selected));
    let control = select(picker).test_id(id).label(label).fill_width().build(b);
    form_row(label).test_id(id).control(control).build(b)
}

fn delete_dialog(b: &mut BuildCx<'_>, state: State) -> El {
    let target = state.delete_target;
    let open = b.binding(
        move |r| r.get(target).is_some(),
        move |w, open| {
            if !open {
                w.set(target, None);
            }
        },
    );

    vstack().size(0).alert(open, move |alert| {
        alert
            .test_id("projects-delete-dialog")
            .title("Delete task?")
            .description("This will remove the task from its project.")
            .cancel_action("Cancel")
            .destructive_action_config(
                ModalAction::new("Delete task", move |w| {
                    if let Some(id) = w.get(target) {
                        state.delete(w, id);
                    }
                })
                .test_id("projects-delete-confirm")
                .closes_on_tap(false),
            )
            .content(move |b| {
                let task_title = b.memo(move |r| {
                    let id = r.get(target)?;
                    r.with_row(state.tasks, &id, |task| task.map(|task| task.title.clone()))
                });
                text(move |r: &mut ReadCx<'_>| r.get(task_title).unwrap_or_else(|| "This task is no longer available.".into()))
                    .test_id("projects-delete-task")
                    .fill_width()
                    .text_align(TextAlign::Center)
                    .font(Font::Subheadline)
                    .font_weight(600)
                    .line_limit(3)
                    .text_overflow(TextOverflow::Ellipsis)
            })
    })
}

fn batch_dialog(b: &mut BuildCx<'_>, state: State) -> El {
    let targets = state.batch_targets;
    let open = b.binding(
        move |r| r.with(targets, |targets| !targets.is_empty()),
        move |w, open| {
            if !open {
                w.set(targets, Vec::new());
            }
        },
    );
    vstack().size(0).alert(open, move |alert| {
        alert
            .test_id("projects-batch-dialog")
            .title("Complete matching tasks?")
            .cancel_action("Cancel")
            .primary_action_config(
                ModalAction::new("Complete tasks", move |w| state.complete_batch(w)).test_id("projects-batch-confirm").closes_on_tap(false),
            )
            .content(move |_| {
                text(move |r: &mut ReadCx<'_>| match r.with(targets, Vec::len) {
                    1 => "Mark 1 active task in this view as done.".into(),
                    count => format!("Mark {count} active tasks in this view as done."),
                })
                .font(Font::Subheadline)
            })
    })
}

fn settings_dialog(b: &mut BuildCx<'_>, state: State) -> El {
    let saved_token = b.signal(String::new());
    let token_draft = b.signal(String::new());
    let sort_draft = b.signal(SortOrder::default());
    b.watch(
        move |r| r.get(state.settings),
        move |w, open, _| {
            if *open {
                let sort = w.get(state.sort);
                let token = w.get(saved_token);
                w.set(sort_draft, sort);
                w.set(token_draft, token);
            }
        },
    );

    vstack().size(0).sheet(state.settings.into(), move |sheet| {
        sheet
            .test_id("projects-settings-dialog")
            .title("Preferences")
            .cancel_action("Cancel")
            .primary_action_config(
                ModalAction::new("Done", move |w| {
                    let sort = w.get(sort_draft);
                    let token = w.get(token_draft);
                    w.set_if_changed(state.sort, sort);
                    w.set(saved_token, token);
                })
                .test_id("projects-settings-done"),
            )
            .content(move |b| {
                let sort = single_choice(b, sort_draft);
                let options = b.list_from(SortOrder::ALL.iter().copied().map(|order| (order, Choice::new(order.label()))));
                let token = secure_field(token_draft.into())
                    .input_id("projects-settings-token")
                    .label("Mock sync token")
                    .configure_editor(|editor| editor.semantic_role(SemanticRole::Input).described_by("projects-settings-token-help"))
                    .fill_width()
                    .build(b);

                vstack()
                    .fill_width()
                    .spacing(spacing_steps(4.0))
                    .child(radio_group(sort).test_id("projects-settings-sort").label("Task order").options(options).fill_width())
                    .child(
                        vstack()
                            .fill_width()
                            .spacing(spacing_steps(1.5))
                            .child(text("Mock sync token").font(Font::Subheadline).font_weight(500))
                            .child(token)
                            .child(
                                text("Kept for this session only.")
                                    .id("projects-settings-token-help")
                                    .font(Font::Subheadline)
                                    .foreground(ColorToken::LabelSecondary),
                            ),
                    )
            })
    })
}
