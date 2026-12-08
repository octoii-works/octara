use std::rc::Rc;

use octara::{
    model::surface::host::capabilities::HostControlMetrics,
    native_controls::{NativeControlEvent, PopupButtonProps},
    prelude::*,
};
use octara_headless::overlay::command_menu::CommandMenuState;

use super::common::{Change, Fields, Projection, control_props, controlled, interactive_methods, names};
use crate::{modals, painted};

/// A controlled picker for the enabled actions in a structured menu.
#[must_use]
pub struct PopupButton {
    menu: Menu,
    selected: Binding<Option<String>>,
    fields: Fields,
    change: Option<Change>,
}

pub fn popup_button(menu: Menu, selected: impl Into<Binding<Option<String>>>) -> PopupButton {
    let label = if menu.name.is_empty() { "Options".to_owned() } else { menu.name.clone() };
    PopupButton { menu, selected: selected.into(), fields: Fields::new(label), change: None }
}

impl PopupButton {
    interactive_methods!(on_change);

    pub fn build(self, build: &mut BuildCx<'_>) -> El {
        let Self { menu, selected, fields, change } = self;
        let fields = fields.mount(build);
        let disabled = fields.disabled;
        let selected = controlled(build, selected, disabled, change);
        let projection = Projection::new::<PopupButtonProps>(build);
        let props = build.memo(move |read| PopupButtonProps { menu: menu.clone(), selected: read.get(selected) });
        let state = CommandMenuState::new(build, false, move |read| read.with(props, PopupButtonProps::selection_menu));
        let select: modals::MenuAction = Rc::new(move |write: &mut WriteCx<'_>, action: &str| {
            if write.with(props, |props| modals::action_label(&props.menu, action).is_some()) {
                write.set(selected, Some(action.to_owned()));
            }
        });
        let caption = move |read: &mut ReadCx<'_>| read.with(props, |props| props.selected_label().unwrap_or(&props.menu.name).to_owned());
        let visual = projection.visual(
            dimensions,
            move |read| control_props(read.get(props), read.get(disabled)),
            {
                let select = select.clone();
                move |write, event| {
                    if let NativeControlEvent::ButtonMenu(id) = event {
                        select(write, id);
                    }
                }
            },
            move |_| {
                hstack()
                    .width(180.0)
                    .max_width(fraction(1.0))
                    .align(Align::Center)
                    .spacing(8.0)
                    .style_with(move |read, style| painted::field::chrome(style, projection.look(read)))
                    .background(ColorToken::ControlSurface)
                    .border(hairline())
                    .border_color(ColorToken::ControlBorder)
                    .child(text(caption).min_width(0.0).grow(1.0).truncate())
                    .child(icon(painted::Glyph::UpDown.into()).size(14.0).shrink(0.0))
                    .decorative()
            },
        );
        build.watch(
            move |read| read.get(disabled),
            move |write, &disabled, _| {
                if disabled {
                    state.set_open(write, false);
                }
            },
        );
        let id = fields.id.clone().unwrap_or_else(|| "popup-button".into());
        let owner = painted::actions::focus_outline(hstack())
            .semantic_role(SemanticRole::Select)
            .semantic_value(caption)
            .focusable()
            .on_tap(move |write| {
                if !write.get(disabled) {
                    let open = write.read(|read| state.is_open(read));
                    state.set_open(write, !open);
                }
            })
            .on_key(move |write, event| {
                if event.modifiers.is_empty() && matches!(event.key, Key::Down | Key::Up) && !write.get(disabled) {
                    state.set_open(write, true);
                    return true;
                }
                false
            })
            .child(visual);
        modals::attach_with_action(build, state, state.anchor(fields.apply(owner)), id, |_| None, |_| false, Some(select))
    }
}

impl IntoView for PopupButton {
    fn into_view(self) -> View {
        scoped(move |build| self.build(build))
    }
}

fn dimensions(metrics: HostControlMetrics) -> Size {
    Size::new(180.0, metrics.button_height)
}
