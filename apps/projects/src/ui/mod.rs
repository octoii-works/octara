mod detail;
mod dialogs;
mod list_view;
mod sidebar;
mod state;
mod symbols;
mod toolbar;

use crate::Options;
use octara::prelude::*;
use octara_ui::{AdaptiveCollapse, split_pane, toast_viewport};
use state::State;

const TASK_LINK: &str = "octara-projects://task/";

pub(super) fn root(build: &mut BuildCx<'_>, options: Options) -> El {
    let state = State::new(build, options);
    commands(build);
    build.on_open_url(move |w, url| {
        let Some(id) = url.as_str().strip_prefix(TASK_LINK).and_then(|value| value.parse().ok()) else { return false };
        if w.with_row(state.tasks, &id, |task| task.is_some()) {
            state.choose(w, state::Scope::All);
            state.reset_filters(w);
            w.set(state.query, String::new());
            state.open(w, id);
            w.reveal_row(state::ROWS, id);
        } else {
            state.notice(w, "This task could not be found in the workspace.");
        }
        true
    });
    let env = build.env();
    let vibrant = build.memo(move |read| read.get(env.host_capabilities).surface_materials && !read.get(env.reduce_transparency));
    let navigation = sidebar::view(build, state, vibrant)
        .style_with(move |read, style| if read.get(vibrant) { style.surface_material(SurfaceMaterial::Sidebar) } else { style });
    let list = list_view::view(build, state);
    let detail = detail::view(build, state);
    let workspace = split_pane(state.inner)
        .id("projects-workspace")
        .style_divider(|p| p.background(ColorToken::Canvas))
        .adaptive_collapse(AdaptiveCollapse::Primary)
        .align_to_fold(false)
        .primary(list)
        .secondary(detail)
        .fill()
        .min_width(0)
        .min_height(0)
        .build(build)
        .observe_geometry(state.work_bounds);
    let split = split_pane(state.outer)
        .id("projects-split")
        .style_divider(|p| p.background(ColorToken::Canvas))
        .adaptive_collapse(AdaptiveCollapse::Secondary)
        .align_to_fold(true)
        .follow_fold_orientation(true)
        .primary(navigation)
        .secondary(workspace)
        .fill()
        .min_height(0)
        .build(build);

    let viewport = build.viewport();
    vstack()
        .test_id("projects-root")
        .relative()
        .fill()
        .background(move |read: &mut ReadCx<'_>| -> ColorValue {
            if read.get(vibrant) { Color::TRANSPARENT.into() } else { ColorToken::Canvas.into() }
        })
        .foreground(ColorToken::Label)
        .style_with(move |read, style| {
            let viewport = read.get(viewport);
            let visible = viewport.visible_bounds();
            style.padding(Edges::from([
                Some(Length::Px(visible.y)),
                Some(Length::Px((viewport.size.width - visible.right()).max(0.0))),
                Some(Length::Px((viewport.unobscured_size().height - visible.bottom()).max(0.0))),
                Some(Length::Px(visible.x)),
            ]))
        })
        .on_command("projects.new", move |w| w.set(state.new_task, true))
        .on_command("projects.search", move |w| state.focus_search(w))
        .on_command("projects.settings", move |w| w.set(state.settings, true))
        .on_command("projects.undo", move |w| state.undo(w))
        .on_command("projects.focus-search", |w| w.focus(state::SEARCH))
        .on_command("navigation.back", move |w| state.back(w))
        .on_key(move |w, key| {
            if key.key == Key::Escape && w.get(state.compact) {
                state.back(w);
                true
            } else {
                false
            }
        })
        .child(split)
        .child(toast_viewport(state.toasts).test_id("projects-toasts"))
        .child(dialogs::view(build, state))
}

fn commands(b: &mut BuildCx<'_>) {
    const ACTIONS: &[(&str, &str, &str)] = &[
        ("New task", "projects.new", "mod+n"),
        ("Find tasks", "projects.search", "mod+f"),
        ("Preferences…", "projects.settings", "mod+,"),
        ("Undo task change", "projects.undo", "mod+z"),
    ];
    b.menus(|_| {
        let items = ACTIONS
            .iter()
            .map(|&(label, id, shortcut)| MenuItem::Action {
                id: id.into(),
                label: label.into(),
                enabled: true,
                checked: None,
                shortcut: Some(shortcut.into()),
                icon: None,
                role: Default::default(),
                subtitle: None,
            })
            .collect();
        vec![Menu { name: "Projects".into(), items }]
    });
    for &(_, command, shortcut) in ACTIONS {
        b.on_chord(shortcut.parse().expect("valid Projects shortcut"), move |w| w.request_command(command));
    }
    b.on_chord("mod+k".parse().expect("valid Projects shortcut"), |w| w.request_command("projects.search"));
}
