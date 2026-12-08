use super::state::{SEARCH, State};
use super::symbols;
use crate::model::{Person, Priority, SortOrder};
use octara::prelude::*;
use octara_headless::SelectionModel;
use octara_native::{popup_button, search_field, switch};
use octara_ui::{
    Choice, ControlSize, ListboxState, OverlayExt, Pane, PopupOptions, Select, button, icon_button, segmented, select, toggle_button,
};
use std::{fmt, hash::Hash};

pub(super) fn view(build: &mut BuildCx<'_>, state: State) -> El {
    let filters = filters(build, state);
    let search = search_field(state.query)
        .test_id(SEARCH)
        .placeholder("Find a task")
        .label("Find a task")
        .on_submit(move |write| {
            let scope = write.get(state.scope);
            state.choose(write, scope);
        })
        .build(build)
        .test_id("projects-show-search")
        .label("Find tasks")
        .width(200.0)
        .min_width(66.0)
        .shrink(1.0)
        .on_tap(move |w| state.focus_search(w));
    let header = titlebar(build, "projects-list-titlebar", move |r| workspace_owns_titlebar(state, r))
        .for_input_mode(InputMode::Touch, |p| p.wrap(FlexWrap::Wrap))
        .child(
            icon_button(symbols::sidebar())
                .tooltip("Show or hide sidebar")
                .label("Show or hide sidebar")
                .test_id("projects-toggle-sidebar")
                .on_tap(move |w| state.show_sidebar(w)),
        )
        .child(
            text(move |r: &mut ReadCx<'_>| r.get(state.scope).title())
                .test_id("projects-collection-title")
                .font(Font::Title3)
                .font_weight(600)
                .semantic_role(SemanticRole::Heading)
                .level(1)
                .grow(1.0)
                .min_width(0)
                .line_limit(1)
                .text_overflow(TextOverflow::Ellipsis),
        )
        .child(
            icon_button(symbols::plus())
                .label("New task")
                .tooltip("New task")
                .on_tap(move |w| w.set(state.new_task, true))
                .build()
                .test_id(
                    move |r: &mut ReadCx<'_>| {
                        if r.get(state.window_compact) { "projects-new-task-compact" } else { "projects-new-task" }
                    },
                ),
        )
        .child(
            icon_button(symbols::arrow_clockwise())
                .label("Sync workspace")
                .tooltip("Sync workspace")
                .test_id("projects-sync")
                .on_tap(move |w| state.sync(w))
                .build()
                .busy(state.syncing),
        )
        .child(filters)
        .child(search);
    vstack().test_id("projects-toolbar").shrink(0.0).min_width(0).child(header).child(separator()).child(filter_bar(build, state))
}

/// Every first-row pane shares the native 50pt window titlebar band.
pub(super) fn titlebar(build: &BuildCx<'_>, id: &'static str, owns_chrome: impl Fn(&mut ReadCx<'_>) -> bool + 'static) -> El {
    let chrome = build.window_chrome();
    hstack()
        .test_id(id)
        .window_drag_region(true)
        .fill_width()
        .min_width(0)
        .min_height(50.0)
        .shrink(0.0)
        .align(Align::Center)
        .spacing(6.0)
        .padding(Edges::horizontal(12.0))
        .style_with(move |r, style| {
            let chrome = r.get(chrome);
            if chrome.traffic_light_rect.is_some() && owns_chrome(r) {
                style
                    .padding_start(if chrome.leading_inset > 0.0 { 78.0_f32.max(chrome.leading_inset + 12.0) } else { 12.0 })
                    .padding_end(if chrome.trailing_inset > 0.0 { 78.0_f32.max(chrome.trailing_inset + 12.0) } else { 12.0 })
            } else {
                style
            }
        })
}

pub(super) fn workspace_owns_titlebar(state: State, r: &mut ReadCx<'_>) -> bool {
    r.get(state.window_compact) || state.outer.is_collapsed(r, Pane::Primary)
}

pub(super) fn separator() -> El {
    hstack().height(hairline()).shrink(0.0).background(ColorToken::Separator).decorative()
}

fn filters(build: &mut BuildCx<'_>, state: State) -> El {
    let filtered =
        build.memo(move |r| r.get(state.priority).is_some() || r.get(state.person).is_some() || r.get(state.mine) || r.get(state.cycle));
    let open = build.signal(false);
    icon_button(symbols::funnel_simple())
        .tooltip("Filters")
        .label("Filters")
        .build()
        .selected(filtered)
        .for_state(octara::State::SELECTED, |p| p.background(ColorToken::FillSelected))
        .popover(open.into(), move |popover| {
            popover
                .test_id("projects-filters")
                .popup(PopupOptions::default().placement(Placement::BELOW.align(Align::End)).width(280.0))
                .content(move |b| {
                    vstack()
                        .min_width(0)
                        .padding(spacing_steps(2.0))
                        .spacing(spacing_steps(3.0))
                        .child(text("Filters").font(Font::Headline).semantic_role(SemanticRole::Heading).level(2))
                        .child(priority(b, state, "projects-popover-priority").fill_width())
                        .child(assignee(b, state, "projects-popover-assignee").fill_width())
                        .child(sort_order(b, state))
                        .child(
                            hstack()
                                .align(Align::Center)
                                .distribute(Distribute::Between)
                                .child(text("Current cycle only").font(Font::Subheadline))
                                .child(switch(state.cycle).label("Current cycle only").test_id("projects-cycle-only")),
                        )
                        .child(
                            hstack()
                                .align(Align::Center)
                                .distribute(Distribute::Between)
                                .child(text("Assigned to me").font(Font::Subheadline))
                                .child(switch(state.mine).label("Assigned to me").test_id("projects-filter-mine")),
                        )
                        .child(button("Complete matching tasks…").ghost().fill_width().test_id("projects-batch-complete").on_tap(
                            move |w| {
                                w.set(open, false);
                                state.prepare_batch(w);
                            },
                        ))
                        .child(
                            hstack()
                                .distribute(Distribute::Between)
                                .child(button("Reset").ghost().test_id("projects-reset-filters").on_tap(move |w| state.reset_filters(w)))
                                .child(button("Done").primary().test_id("projects-filter-done").on_tap(move |w| w.set(open, false))),
                        )
                })
        })
}

fn filter_bar(build: &mut BuildCx<'_>, state: State) -> El {
    let choice = build.list_from([("all", Choice::new("All")), ("active", Choice::new("Active")), ("done", Choice::new("Done"))]);
    hstack()
        .min_width(0)
        .min_height(32.0)
        .align(Align::Center)
        .spacing(8.0)
        .padding(Edges::horizontal(16.0))
        .child(
            segmented(state.status.into(), choice)
                .id("projects-status")
                .control_size(ControlSize::Small)
                .width(168.0)
                .max_width(fraction(1.0)),
        )
        .child(
            hstack()
                .align(Align::Center)
                .spacing(6.0)
                .visible_when(move |r: &mut ReadCx<'_>| !r.get(state.list_narrow))
                .child(priority(build, state, "projects-filter-priority").control_size(ControlSize::Small))
                .child(assignee(build, state, "projects-filter-person").control_size(ControlSize::Small))
                .child(
                    toggle_button("Mine")
                        .control_size(ControlSize::Small)
                        .pressed(state.mine.into())
                        .label("Assigned to me")
                        .ghost()
                        .test_id("projects-toggle-mine"),
                ),
        )
        .child(spacer())
        .child(
            button("Undo")
                .ghost()
                .control_size(ControlSize::Small)
                .test_id("projects-undo")
                .on_tap(move |w| state.undo(w))
                .build()
                .visible_when(move |r: &mut ReadCx<'_>| state.has_undo(r)),
        )
}

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
enum FilterChoice<K> {
    Any,
    Value(K),
}

impl<K: fmt::Display> fmt::Display for FilterChoice<K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Any => f.write_str("any"),
            Self::Value(value) => value.fmt(f),
        }
    }
}

fn picker<K: Copy + Eq + Hash + fmt::Display + 'static>(
    build: &mut BuildCx<'_>,
    filter: Signal<Option<K>>,
    options: impl IntoIterator<Item = (K, &'static str)>,
    id: &str,
    label: &str,
    unfiltered: &str,
) -> Select<FilterChoice<K>> {
    let choices = build.list_from(
        std::iter::once((FilterChoice::Any, Choice::new(unfiltered)))
            .chain(options.into_iter().map(|(key, label)| (FilterChoice::Value(key), Choice::new(label)))),
    );
    let selection = build.binding(
        move |r| Some(r.get(filter).map_or(FilterChoice::Any, FilterChoice::Value)),
        move |w, value| {
            w.set_if_changed(filter, if let Some(FilterChoice::Value(value)) = value { Some(value) } else { None });
        },
    );
    let state = ListboxState::new(build, choices, SelectionModel::Single(selection));
    select(state).test_id(id).label(label).searchable(true)
}

fn priority(build: &mut BuildCx<'_>, state: State, id: &str) -> Select<FilterChoice<Priority>> {
    picker(build, state.priority, Priority::ALL.map(|priority| (priority, priority.label())), id, "Priority", "All priorities")
}

fn assignee(build: &mut BuildCx<'_>, state: State, id: &str) -> Select<FilterChoice<Person>> {
    picker(build, state.person, Person::ALL.map(|person| (person, person.label())), id, "Assignee", "Anyone")
}

fn sort_order(build: &mut BuildCx<'_>, state: State) -> El {
    let menu = Menu {
        name: "Task order".to_owned(),
        items: SortOrder::ALL.into_iter().map(|sort| super::list_view::action(&sort.to_string(), sort.label())).collect(),
    };
    let selection = build.binding(
        move |r| Some(r.get(state.sort).to_string()),
        move |w, selected: Option<String>| {
            let sort = match selected.as_deref() {
                Some("recent") => SortOrder::Recent,
                Some("priority") => SortOrder::Priority,
                Some("title") => SortOrder::Title,
                _ => return,
            };
            w.set_if_changed(state.sort, sort);
        },
    );
    popup_button(menu, selection).test_id("projects-filter-sort").build(build).fill_width()
}
