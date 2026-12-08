use std::rc::Rc;

use super::{Route, watch_modal};
use crate::painted;
use octara::prelude::*;
use octara_headless::DialogState;
use painted::{
    actions::{Emphasis, activate, button},
    modal,
};

type Completion = Rc<dyn Fn(&mut WriteCx<'_>, Option<usize>)>;

/// A controlled alert with structured buttons and a selection callback.
#[must_use]
pub struct Alert {
    open: Binding<bool>,
    message: String,
    detail: Option<String>,
    buttons: Vec<AlertButton>,
    level: AlertLevel,
    presentation: AlertPresentation,
    id: String,
    done: Completion,
}

pub fn alert(open: impl Into<Binding<bool>>, message: impl Into<String>) -> Alert {
    Alert {
        open: open.into(),
        message: message.into(),
        detail: None,
        buttons: vec![AlertButton::new("OK")],
        level: AlertLevel::Info,
        presentation: AlertPresentation::Dialog,
        id: "alert".into(),
        done: Rc::new(|_, _| {}),
    }
}

impl Alert {
    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub fn level(mut self, level: AlertLevel) -> Self {
        self.level = level;
        self
    }

    pub fn presentation(mut self, presentation: AlertPresentation) -> Self {
        self.presentation = presentation;
        self
    }

    pub fn buttons(mut self, buttons: impl IntoIterator<Item = AlertButton>) -> Self {
        self.buttons = buttons.into_iter().collect();
        if self.buttons.is_empty() {
            self.buttons.push(AlertButton::new("OK"));
        }
        self
    }

    /// Invoked with the chosen button index or `None` when a user dismisses the alert.
    pub fn on_result(mut self, done: impl Fn(&mut WriteCx<'_>, Option<usize>) + 'static) -> Self {
        self.done = Rc::new(done);
        self
    }

    pub fn test_id(mut self, id: impl Into<String>) -> Self {
        self.id = id.into();
        self
    }

    pub fn build(self, build: &mut BuildCx<'_>) -> El {
        let Self { open, message, detail, buttons, level, presentation, id, done } = self;
        let action_sheet = matches!(presentation, AlertPresentation::ActionSheet { .. });
        let route = if action_sheet {
            Route::new(build, |caps| {
                caps.native_alert && matches!(caps.surface, octara::module::HostSurfaceKind::MacOs | octara::module::HostSurfaceKind::Ios)
            })
        } else {
            Route::new(build, |caps| caps.native_alert)
        };
        let fallback_done = done.clone();
        let fallback_open = build.binding(
            move |read| read.get(open) && !route.native(read),
            move |write, next| {
                if !next && write.get(open) {
                    write.set(open, false);
                    fallback_done(write, None);
                }
            },
        );
        let request =
            ModalRequest::Alert { presentation, level, message: message.clone(), detail: detail.clone(), buttons: buttons.clone() };
        let native_done = done.clone();
        watch_modal(
            build,
            move |read| read.get(open) && route.native(read),
            move |_| Some((request.clone(), ())),
            move |write, result, ()| {
                write.set(open, false);
                if let ModalResult::Alert(index) = result {
                    native_done(write, index);
                }
            },
        );

        let first_cancel = buttons.iter().position(|button| button.role == MenuItemRole::Cancel);
        let initial_focus = first_cancel.or_else(|| buttons.iter().position(|button| button.role == MenuItemRole::Default));
        let look = build.read(|read| route.look(read));
        let state = DialogState::controlled(fallback_open).alert().dismiss_on_outside_press(action_sheet);
        let viewport = build.viewport();
        state.root(modal::owner(), move |_| {
            let inset = spacing_steps(6.0);
            let title =
                state.title(text(message.clone()).test_id(format!("{id}-title")).level(2).font_weight(600).text_align(TextAlign::Center));
            let description = detail.as_ref().filter(|text| !text.trim().is_empty()).map(|detail| {
                state.description(
                    text(detail.clone())
                        .test_id(format!("{id}-description"))
                        .font(Font::Subheadline)
                        .foreground(ColorToken::LabelSecondary)
                        .text_align(TextAlign::Center),
                )
            });
            let actions = vstack()
                .test_id(format!("{id}-footer"))
                .spacing(spacing_steps(2.0))
                .padding(Edges::horizontal(inset))
                .padding(Edges::bottom(inset))
                .children(buttons.iter().enumerate().map(|(index, item)| {
                    let emphasis = match item.role {
                        MenuItemRole::Cancel => Emphasis::Secondary,
                        MenuItemRole::Default => Emphasis::Primary,
                        MenuItemRole::Destructive => Emphasis::Destructive,
                    };
                    let control = button(item.label.clone(), emphasis).fill_width().test_id(format!("{id}-button-{index}"));
                    let control = if action_sheet { control.shadow(Shadows::None) } else { control };
                    let control = if initial_focus == Some(index) { control.autofocus() } else { control };
                    let done = done.clone();
                    activate(control, move |write| {
                        if write.get(open) {
                            write.set(open, false);
                            done(write, Some(index));
                        }
                    })
                }));
            let shape = if action_sheet { modal::sheet_panel(&id, look) } else { modal::panel(&id, look) };
            let panel = state.panel(
                shape
                    .fill_width()
                    .max_width(320)
                    .transition(Transition::dialog())
                    .style_with(move |read, style| {
                        let bounds = modal::usable_bounds(&read.get(viewport));
                        style.max_width((bounds.w - 32.0).clamp(0.0, 320.0)).max_height((bounds.h - 32.0).max(0.0))
                    })
                    .child(vstack().padding(Edges::top(inset)).padding(Edges::bottom(spacing_steps(3.5))).child(title))
                    .child(
                        vstack()
                            .test_id(format!("{id}-body"))
                            .grow(1.0)
                            .min_height(0)
                            .padding(Edges::horizontal(inset))
                            .padding(Edges::bottom(inset))
                            .scroll(Axis::Vertical)
                            .child(description),
                    )
                    .child(actions),
            );
            if action_sheet { modal::bottom_sheet(state, &id, panel) } else { modal::frame(state, &id, panel) }
        })
    }
}

impl IntoView for Alert {
    fn into_view(self) -> View {
        scoped(move |build| self.build(build))
    }
}
