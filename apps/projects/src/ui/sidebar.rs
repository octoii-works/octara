use super::state::{Scope, State};
use super::symbols;
use super::toolbar::{separator, titlebar};
use crate::model::Project;
use octara::prelude::*;
use octara_native::{NativeListEvent, NativeListRow, NativeListSection, NativeListStyle, list};
use octara_ui::{button, icon_button};

pub(super) fn view(build: &mut BuildCx<'_>, state: State, vibrant: ReadSignal<bool>) -> El {
    let title = titlebar(build, "projects-sidebar-titlebar", |_| true)
        .child(text("Projects").font(Font::Headline).line_limit(1).min_width(0).semantic_role(SemanticRole::Heading).level(1));
    let content = vstack()
        .grow(1.0)
        .basis(0.0)
        .min_width(0)
        .min_height(0)
        .padding(Edges::horizontal(10.0))
        .padding(Edges::bottom(10.0))
        .spacing(6.0)
        .child(navigation(build, state).grow(1.0).basis(0.0).min_height(0.0))
        .child(separator())
        .child(
            hstack()
                .spacing(spacing_steps(2.0))
                .align(Align::Center)
                .child(icon(symbols::user_circle()).size(18.0).foreground(ColorToken::LabelSecondary).decorative())
                .child(
                    text("Maya · Studio team")
                        .font(Font::Caption)
                        .foreground(ColorToken::LabelSecondary)
                        .line_limit(1)
                        .min_width(0)
                        .grow(1.0),
                )
                .child(
                    icon_button(symbols::gear())
                        .tooltip("Preferences")
                        .label("Preferences")
                        .test_id("projects-settings")
                        .on_tap(move |w| w.set(state.settings, true)),
                ),
        )
        .child(
            button("Back to tasks")
                .ghost()
                .test_id("projects-sidebar-back")
                .on_tap(move |w| {
                    let scope = w.get(state.scope);
                    state.choose(w, scope);
                })
                .build()
                .visible_when(state.window_compact),
        );
    vstack()
        .test_id("projects-sidebar")
        .semantic_role(SemanticRole::Region)
        .label("Workspace navigation")
        .fill()
        .min_width(0)
        .min_height(0)
        .background(move |read: &mut ReadCx<'_>| -> ColorValue {
            if read.get(vibrant) { Color::TRANSPARENT.into() } else { ColorToken::Surface.into() }
        })
        .child(title)
        .child(content)
}

fn navigation(build: &mut BuildCx<'_>, state: State) -> El {
    let selected = build.binding(
        move |r| {
            let row = match r.get(state.scope) {
                Scope::All => "all",
                Scope::Mine => "mine",
                Scope::Cycle => "cycle",
                Scope::Project(Project::Studio) => "studio",
                Scope::Project(Project::Web) => "web",
                Scope::Project(Project::Desktop) => "desktop",
            };
            Some(row.to_owned())
        },
        |_, _| {},
    );
    let expanded = build.signal(vec!["workspace".to_owned()]);
    list([
        NativeListSection::new(
            "quick",
            [
                NativeListRow::new("all", Scope::All.title()).icon(symbols::list_bullets()),
                NativeListRow::new("mine", Scope::Mine.title()).icon(symbols::user_circle()),
            ],
        )
        .title("Quick views"),
        NativeListSection::new(
            "workspaces",
            [NativeListRow::new("workspace", "Studio workspace").icon(symbols::folder()).children([
                NativeListRow::new("studio", "Studio backlog").icon(symbols::folder()),
                NativeListRow::new("web", "Web").icon(symbols::globe()),
                NativeListRow::new("desktop", "Desktop").icon(symbols::device_desktop()),
                NativeListRow::new("cycle", "Current cycle").icon(symbols::calendar_blank()),
            ])],
        )
        .title("Workspaces"),
    ])
    .test_id("projects-navigation")
    .label("Workspace navigation")
    .style(NativeListStyle::Sidebar)
    .selection(selected)
    .expanded(expanded)
    .on_event(move |w, event| {
        let NativeListEvent::Select { id, .. } = event else { return };
        let scope = match id.as_str() {
            "all" | "workspace" => Scope::All,
            "mine" => Scope::Mine,
            "cycle" => Scope::Cycle,
            "studio" => Scope::Project(Project::Studio),
            "web" => Scope::Project(Project::Web),
            "desktop" => Scope::Project(Project::Desktop),
            _ => return,
        };
        state.choose(w, scope);
    })
    .build(build)
}
