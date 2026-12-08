//! Retained task inspector and comment composer.

use super::symbols;

use std::{fmt::Display, hash::Hash, sync::Arc};

use octara::prelude::*;
use octara_headless::SelectionModel;
use octara_markdown::{MarkdownComposer, MarkdownConfig, MarkdownTheme, markdown_with};
use octara_native::{NativeButtonStyle, NativeControlSize, button, checkbox, slider, switch};
use octara_ui::theme::parts::{input_group_outline, plain_editor_style};
use octara_ui::{Choice, ControlSize, ListboxState, Pane, disclosure, form_row, form_section, icon_button, select, tabs};

use super::State;
use super::toolbar::{separator, titlebar, workspace_owns_titlebar};
use crate::model::{Person, Priority, Task, TaskId};

const INSET: Length = spacing_steps(4.0);
const ACTIVITY_SCROLL: &str = "projects-activity-scroll";

#[derive(Clone, Copy)]
struct Inspector {
    state: State,
    id: TaskId,
    task: RowSignal<Task>,
}

impl Inspector {
    fn field<T: Copy + 'static>(self, b: &mut BuildCx<'_>, read: fn(&Task) -> T, write: fn(&mut Task, T), fallback: T) -> Binding<T> {
        b.binding(
            move |r| r.try_with(self.task, read).unwrap_or(fallback),
            move |w, value| self.state.edit(w, self.id, |task| write(task, value)),
        )
    }
}

pub(super) fn view(b: &mut BuildCx<'_>, state: State) -> El {
    let bounds = b.signal(None::<LayoutBox>);
    let short = b.memo(move |r| r.get(bounds).is_some_and(|layout| layout.rect.h < 380.0));
    vstack()
        .test_id("projects-detail")
        .semantic_role(SemanticRole::Region)
        .label("Task details")
        .observe_geometry(bounds)
        .fill_width()
        .grow(1.0)
        .min_width(0)
        .min_height(0)
        .background(ColorToken::Surface)
        .child(keyed(
            move |r| {
                r.get(state.selected)
                    .filter(|id| r.with_row(state.tasks, id, |task| task.is_some()))
                    .map_or_else(String::new, |id| id.to_string())
            },
            move |b, key| match key.parse() {
                Ok(id) => {
                    let task = b.row_signal(state.tasks, id);
                    task_view(b, Inspector { state, id, task }, short)
                }
                Err(_) => vstack().grow(1.0).child(inspector_titlebar(b, state)).child(separator()).child(
                    vstack()
                        .grow(1.0)
                        .align(Align::Center)
                        .distribute(Distribute::Center)
                        .spacing(spacing_steps(2.0))
                        .child(icon(symbols::list_checks()).size(spacing_steps(7.0)).foreground(ColorToken::LabelTertiary).decorative())
                        .child(text("Select a task").font(Font::Headline).foreground(ColorToken::LabelSecondary)),
                ),
            },
        ))
}

fn task_view(b: &mut BuildCx<'_>, inspector: Inspector, short: ReadSignal<bool>) -> El {
    let active = b.signal(Some("overview"));
    let sections = b.list_from([
        ("overview", Choice::new("Overview")),
        ("activity", Choice::new("Activity")),
        ("properties", Choice::new("Properties")),
    ]);
    let subtasks_open = b.signal(true);
    vstack()
        .grow(1.0)
        .min_width(0)
        .min_height(0)
        .child(breadcrumb(b, inspector))
        .child(separator())
        .child(task_header(b, inspector, short))
        .child(
            tabs(active.into(), sections)
                .id("projects-detail-tabs")
                .label("Task sections")
                .control_size(ControlSize::Small)
                .style_list(|p| p.padding(Edges::all(2.0)).spacing(2.0).corner_radius(RadiusToken::Medium).background(ColorToken::Recessed))
                .style_tab(|p| p.grow(1.0).basis(0).min_width(0))
                .style_indicator(|p| p.background(ColorToken::Elevated).shadow(Elevation::Subtle))
                .configure(|el| el.grow(1.0).basis(0).min_height(0).spacing(4.0).padding(Edges::horizontal(INSET)))
                .panel(move |b, key, _| match *key {
                    "activity" => tab_panel(scrollport(ACTIVITY_SCROLL, activity(b, inspector.task))),
                    "properties" => tab_panel(scrollport("projects-properties-scroll", properties(b, inspector))),
                    _ => tab_panel(
                        scrollport("projects-detail-scroll", overview(b, inspector, subtasks_open))
                            .observe_scroll(inspector.state.detail_scroll),
                    ),
                }),
        )
        .child(composer(b, inspector, active, short))
}

fn inspector_titlebar(b: &BuildCx<'_>, state: State) -> El {
    titlebar(b, "projects-detail-titlebar", move |r| {
        workspace_owns_titlebar(state, r) && (r.get(state.compact) || state.inner.is_collapsed(r, Pane::Primary))
    })
    .child(
        icon_button(symbols::caret_left())
            .label("Back to tasks")
            .tooltip("Back to tasks")
            .test_id("projects-detail-back")
            .on_tap(move |w| state.close_detail(w))
            .build()
            .visible_when(state.compact),
    )
}

fn breadcrumb(b: &BuildCx<'_>, Inspector { state, id, task }: Inspector) -> El {
    inspector_titlebar(b, state)
        .child(meta_icon(symbols::folder()))
        .child(
            text(move |r: &mut ReadCx<'_>| r.try_with(task, |task| task.project.label()).unwrap_or_default())
                .font(Font::Subheadline)
                .font_weight(500)
                .foreground(ColorToken::LabelSecondary)
                .line_limit(1)
                .grow(1.0),
        )
        .child(text(format!("#{id}")).font(Font::Caption).monospaced().foreground(ColorToken::LabelTertiary))
}

fn task_header(b: &mut BuildCx<'_>, Inspector { state, id, task }: Inspector, short: ReadSignal<bool>) -> El {
    let done = b.binding(move |r| r.try_with(task, |task| task.done).unwrap_or_default(), move |w, done| state.set_done(w, id, done));
    vstack()
        .padding(Edges::horizontal(INSET))
        .padding(Edges::vertical(spacing_steps(2.5)))
        .spacing(spacing_steps(2.0))
        .style_with(
            move |r, style| {
                if r.get(short) { style.padding(Edges::vertical(spacing_steps(1.5))).spacing(spacing_steps(1.0)) } else { style }
            },
        )
        .shrink(0.0)
        .child(
            text(move |r: &mut ReadCx<'_>| r.try_with(task, |task| task.title.clone()).unwrap_or_default())
                .test_id("projects-detail-title")
                .semantic_role(SemanticRole::Heading)
                .level(1)
                .font(Font::Title2)
                .font_weight(600)
                .min_width(0)
                .line_limit(3),
        )
        .child(
            hstack()
                .align(Align::Center)
                .wrap(FlexWrap::Wrap)
                .spacing(spacing_steps(2.0))
                .padding(Edges::top(spacing_steps(1.5)))
                .style_with(move |r, p| if r.get(short) { p.padding(Edges::top(spacing_steps(0.5))) } else { p })
                .child((
                    hstack()
                        .align(Align::Center)
                        .spacing(spacing_steps(1.5))
                        .child(checkbox(done).test_id("projects-detail-done").label("Task complete"))
                        .child(
                            text(move |r: &mut ReadCx<'_>| if r.get(done) { "Completed" } else { "Open" })
                                .font(Font::Caption)
                                .foreground(ColorToken::LabelSecondary),
                        ),
                    show(
                        move |r| r.try_with(task, |task| !task.due.trim().is_empty()).unwrap_or(false),
                        move |_| {
                            hstack().align(Align::Center).spacing(spacing_steps(1.5)).child(meta_icon(symbols::calendar_blank())).child(
                                text(move |r: &mut ReadCx<'_>| r.try_with(task, |task| format!("Due {}", task.due)).unwrap_or_default())
                                    .font(Font::Caption)
                                    .foreground(ColorToken::LabelSecondary),
                            )
                        },
                    ),
                )),
        )
}

fn meta_icon(symbol: Icon) -> El {
    icon(symbol).size(spacing_steps(3.5)).foreground(ColorToken::LabelSecondary).fixed().decorative()
}

fn scrollport(id: &'static str, content: El) -> El {
    vstack()
        .test_id(id)
        .grow(1.0)
        .basis(0)
        .min_height(0)
        .min_width(0)
        .overflow_y(Overflow::Scroll)
        .child(content.shrink(0.0).padding(Edges::vertical(INSET)))
}

fn tab_panel(scrollport: El) -> El {
    vstack()
        .grow(1.0)
        .min_height(0)
        .child(hstack().fill_width().height(hairline()).shrink(0.0).background(ColorToken::Separator).decorative())
        .child(scrollport)
}

fn overview(b: &mut BuildCx<'_>, inspector: Inspector, subtasks_open: Signal<bool>) -> El {
    let task = inspector.task;
    let description = b.memo(move |r| r.try_with(task, |task| task.description.clone()).unwrap_or_default());
    vstack().spacing(spacing_steps(5.0)).child((
        vstack().spacing(spacing_steps(2.0)).child((
            text("Description").semantic_role(SemanticRole::Heading).level(2).font(Font::Headline),
            show(
                move |r| r.with(description, |body| !body.trim().is_empty()),
                move |b| {
                    let mut theme = MarkdownTheme::chat();
                    theme.code_block.background = ColorToken::Recessed.into();
                    theme.code_block.header_background = ColorToken::Recessed.into();
                    theme.code_block.border_color = Color::TRANSPARENT.into();
                    theme.code_block.padding = spacing_steps(2.5);
                    markdown_with(b, move |r: &mut ReadCx<'_>| r.get(description), MarkdownConfig::chat().theme(theme))
                        .test_id("projects-detail-description")
                        .min_width(0)
                },
            ),
            show(
                move |r| r.with(description, |body| body.trim().is_empty()),
                |_| text("No description").font(Font::Subheadline).foreground(ColorToken::LabelSecondary),
            ),
        )),
        subtasks(b, inspector, subtasks_open),
    ))
}

fn subtasks(b: &mut BuildCx<'_>, inspector: Inspector, open: Signal<bool>) -> El {
    let task = inspector.task;
    let titles = b.derive_list(move |r| {
        r.try_with(task, |task| task.subtasks.iter().map(|subtask| subtask.title.clone()).enumerate().collect::<Vec<_>>())
            .unwrap_or_default()
    });
    let progress = b.memo(move |r| {
        r.try_with(task, |task| (task.subtasks.iter().filter(|subtask| subtask.done).count(), task.subtasks.len())).unwrap_or_default()
    });
    disclosure(open)
        .id("projects-subtasks")
        .header(
            hstack().align(Align::Center).spacing(spacing_steps(2.0)).grow(1.0).child((
                text("Subtasks").font(Font::Subheadline).font_weight(600).grow(1.0),
                text(move |r: &mut ReadCx<'_>| {
                    let (done, total) = r.get(progress);
                    format!("{done} of {total}")
                })
                .test_id("projects-subtasks-count")
                .font(Font::Caption)
                .monospaced_digits(true)
                .foreground(ColorToken::LabelSecondary),
            )),
        )
        .style_trigger(|p| p.fill_width().padding(spacing_steps(2.0)))
        .style_panel(|p| p.padding(spacing_steps(2.0)).padding(Edges::top(0)))
        .content(move |_| {
            vstack()
                .semantic_role(SemanticRole::List)
                .spacing(spacing_steps(1.0))
                .child(each(titles, move |b, index, title| subtask_row(b, inspector, *index, title)))
                .child(show(
                    move |r| r.len(titles) == 0,
                    |_| text("No subtasks").font(Font::Subheadline).foreground(ColorToken::LabelSecondary),
                ))
        })
        .build(b)
        .background(ColorToken::Recessed)
        .corner_radius(RadiusToken::Medium)
}

fn subtask_row(b: &mut BuildCx<'_>, Inspector { state, id, task }: Inspector, index: usize, title: RowSignal<String>) -> El {
    let done = b.binding(
        move |r| r.try_with(task, |task| task.subtasks.get(index).is_some_and(|subtask| subtask.done)).unwrap_or(false),
        move |w, done| {
            state.edit(w, id, |task| {
                if let Some(subtask) = task.subtasks.get_mut(index) {
                    subtask.done = done;
                }
            });
        },
    );
    hstack()
        .semantic_role(SemanticRole::Item)
        .align(Align::Center)
        .min_height(spacing_steps(7.0))
        .spacing(spacing_steps(2.0))
        .padding(Edges::horizontal(spacing_steps(2.0)))
        .child(
            checkbox(done)
                .test_id(format!("projects-subtask-{index}"))
                .label(move |r: &mut ReadCx<'_>| r.try_with(title, |title| Arc::<str>::from(title.as_str())).unwrap_or_default()),
        )
        .child(text(move |r: &mut ReadCx<'_>| r.try_with(title, String::clone).unwrap_or_default()).font(Font::Subheadline).min_width(0))
}

fn activity(b: &mut BuildCx<'_>, task: RowSignal<Task>) -> El {
    let comments = b.derive_list(move |r| {
        r.try_with(task, |task| task.comments.iter().cloned().enumerate().rev().collect::<Vec<_>>()).unwrap_or_default()
    });
    vstack().spacing(spacing_steps(3.0)).child((
        text("Comments").semantic_role(SemanticRole::Heading).level(2).font(Font::Headline),
        show(move |r| r.len(comments) == 0, |_| text("No comments yet").font(Font::Subheadline).foreground(ColorToken::LabelSecondary)),
        vstack().test_id("projects-comments").semantic_role(SemanticRole::List).spacing(spacing_steps(3.0)).child(each(
            comments,
            |b, index, comment| {
                hstack()
                    .test_id(format!("projects-comment-{index}"))
                    .semantic_role(SemanticRole::Item)
                    .align(Align::Start)
                    .spacing(spacing_steps(2.0))
                    .padding(spacing_steps(3.0))
                    .background(ColorToken::Canvas)
                    .corner_radius(RadiusToken::Medium)
                    .border(hairline())
                    .border_color(ColorToken::Border)
                    .child(meta_icon(symbols::chat_circle()))
                    .child(
                        markdown_with(
                            b,
                            move |r: &mut ReadCx<'_>| r.try_with(comment, String::clone).unwrap_or_default(),
                            MarkdownConfig::chat().theme(MarkdownTheme::chat()),
                        )
                        .min_width(0)
                        .grow(1.0),
                    )
            },
        )),
    ))
}

fn properties(b: &mut BuildCx<'_>, inspector: Inspector) -> El {
    let assignee = inspector.field(b, |task| Some(task.assignee), |task, value| task.assignee = value.unwrap_or(task.assignee), None);
    let priority = inspector.field(b, |task| Some(task.priority), |task, value| task.priority = value.unwrap_or(task.priority), None);
    let subscribed = inspector.field(b, |task| task.subscribed, |task, value| task.subscribed = value, false);
    let weight = inspector.field(b, |task| task.weight, |task, value| task.weight = value, 0.0);
    let slider_weight = b.binding(move |read| read.get(weight) as f32, move |write, value| write.set(weight, f64::from(value)));
    form_section("Task properties")
        .test_id("projects-properties")
        .content(move |b| {
            let assignee = picker(b, "projects-assignee", "Assignee", Person::ALL.into_iter().map(|item| (item, item.label())), assignee);
            let priority = picker(b, "projects-priority", "Priority", Priority::ALL.into_iter().map(|item| (item, item.label())), priority);
            let slider = slider(slider_weight).range(0.0, 1.0).step(0.005).label("Weight").build(b);
            vstack().spacing(spacing_steps(4.0)).child((
                assignee,
                priority,
                divider(),
                hstack()
                    .align(Align::Center)
                    .spacing(spacing_steps(2.0))
                    .child(text("Subscribe to updates").font(Font::Subheadline).min_width(0).grow(1.0))
                    .child(switch(subscribed).test_id("projects-subscribed").label("Subscribe to updates")),
                form_row(bind(move |r| format!("Weight · {:.1}%", r.get(weight) * 100.0))).test_id("projects-weight").control(slider),
            ))
        })
        .build(b)
}

fn picker<K: Copy + Eq + Hash + Display + 'static>(
    b: &mut BuildCx<'_>,
    id: &'static str,
    label: &'static str,
    options: impl IntoIterator<Item = (K, &'static str)>,
    value: Binding<Option<K>>,
) -> View {
    let options = b.list_from(options.into_iter().map(|(key, name)| (key, Choice::new(name))));
    let state = ListboxState::new(b, options, SelectionModel::Single(value));
    let control = select(state).test_id(id).label(label).build(b).fill_width();
    form_row(label).test_id(id).control(control).into_view()
}

fn composer(
    b: &mut BuildCx<'_>,
    Inspector { state, id, .. }: Inspector,
    active: Signal<Option<&'static str>>,
    short: ReadSignal<bool>,
) -> El {
    let post = move |w: &mut WriteCx<'_>| {
        let comment = w.get(state.draft);
        if comment.trim().is_empty() || !w.with_row(state.tasks, &id, |task| task.is_some()) {
            return;
        }
        state.edit(w, id, |task| task.comments.push(comment));
        w.set(state.draft, String::new());
        w.set(active, Some("activity"));
        w.scroll_to_id(ACTIVITY_SCROLL, Vec2::default());
    };
    let composer = MarkdownComposer::bind(b, state.draft);
    let editor = plain_editor_style(textarea())
        .test_id("projects-comment")
        .label("Comment")
        .placeholder("Add a comment…")
        .rows(1, 4)
        .min_width(0)
        .grow(1.0);
    let editor = composer.editor(b, editor, |_, _| Vec::new());
    let send = button("Post")
        .control_size(NativeControlSize::Small)
        .style(NativeButtonStyle::Filled)
        .test_id("projects-comment-send")
        .label("Post comment")
        .disabled(move |r: &mut ReadCx<'_>| r.with(state.draft, |draft| draft.trim().is_empty()))
        .on_tap(post)
        .build(b)
        .fixed();
    vstack().shrink(0.0).child(divider()).child(
        vstack()
            .padding(INSET)
            .style_with(move |r, style| if r.get(short) { style.padding(Edges::vertical(spacing_steps(1.5))) } else { style })
            .child(
                input_group_outline(hstack())
                    .align(Align::End)
                    .padding(spacing_steps(1.5))
                    .border(hairline())
                    .border_color(ColorToken::Border)
                    .corner_radius(RadiusToken::Large)
                    .background(ColorToken::Canvas)
                    .child((editor, send)),
            ),
    )
}
