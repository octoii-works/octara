use std::{fmt::Display, hash::Hash};

use super::{Route, below, watch_modal};
use crate::{interaction::disabled_signal, painted};
use octara::prelude::*;
use octara_headless::{SelectionModel, core::collection::Choice, input::listbox::ListboxState, locale::KitLocale};
use painted::{
    Glyph,
    actions::{Emphasis, button_content},
};

/// A controlled single-select menu with keyed, possibly disabled choices.
#[must_use]
pub struct Select<K: Eq + Hash + 'static> {
    rows: ReadList<K, Choice>,
    value: Binding<Option<K>>,
    label: Option<String>,
    disabled: Prop<bool>,
    id: String,
}

pub fn select<K: Clone + Eq + Hash + Display + 'static>(
    rows: impl IntoReadList<K, Choice>,
    value: impl Into<Binding<Option<K>>>,
) -> Select<K> {
    Select { rows: rows.into_read_list(), value: value.into(), label: None, disabled: Prop::Static(false), id: "select".into() }
}

impl<K: Clone + Eq + Hash + Display + 'static> Select<K> {
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn test_id(mut self, id: impl Into<String>) -> Self {
        self.id = id.into();
        self
    }

    pub fn disabled(mut self, disabled: impl IntoProp<bool>) -> Self {
        self.disabled = disabled.into_prop();
        self
    }

    pub fn build(self, build: &mut BuildCx<'_>) -> El {
        let Self { rows, value, label, disabled, id } = self;
        let label = label.unwrap_or_else(|| KitLocale::get(build).value.into());
        let state = ListboxState::new(build, rows, SelectionModel::Single(value));
        let collection = state.collection();
        let selection = state.selection();
        let disabled = disabled_signal(build, disabled);
        build.watch(
            move |read| read.get(disabled),
            move |write, &disabled, _| {
                if disabled {
                    state.close(write);
                }
            },
        );
        let route = Route::new(build, |caps| caps.native_popup_menu);
        let bounds = build.signal(None::<Rect>);
        let menu_name = label.clone();
        watch_modal(
            build,
            move |read| state.is_open(read) && !read.get(disabled) && route.native(read) && read.get(bounds).is_some(),
            move |write| {
                let at = below(write.get(bounds)?);
                let (menu, keys) = write.read(|read| {
                    let keys = read.keys(rows);
                    let items = keys
                        .iter()
                        .enumerate()
                        .map(|(index, key)| MenuItem::Action {
                            id: index.to_string(),
                            label: collection.label(read, key).unwrap_or_default(),
                            enabled: collection.is_enabled(read, key),
                            checked: Some(selection.contains(read, key)),
                            shortcut: None,
                            icon: None,
                            role: MenuItemRole::Default,
                            subtitle: None,
                        })
                        .collect();
                    (Menu { name: menu_name.clone(), items }, keys)
                });
                Some((ModalRequest::PopupMenu { menu, at }, keys))
            },
            move |write, result, keys| {
                state.close(write);
                if let ModalResult::PopupMenu(Some(id)) = result
                    && let Ok(index) = id.parse::<usize>()
                    && let Some(key) = keys.get(index)
                    && write.read(|read| collection.is_enabled(read, key))
                {
                    selection.select(write, key.clone());
                }
            },
        );

        let placeholder = label.clone();
        let caption =
            build.memo(move |read| read.get(value).and_then(|key| collection.label(read, &key)).unwrap_or_else(|| placeholder.clone()));
        let trigger = button_content(
            hstack()
                .align(Align::Center)
                .spacing(spacing_steps(2.0))
                .child(text(move |read: &mut ReadCx<'_>| read.get(caption)).select_none())
                .child(icon(Glyph::UpDown.into()).size(12.0).decorative()),
            Emphasis::Secondary,
        )
        .label(label.clone());
        state
            .button(trigger)
            .semantic_role(SemanticRole::Select)
            .semantic_value(caption)
            .test_id(id.clone())
            .disabled(move |read: &mut ReadCx<'_>| read.get(disabled) || collection.is_empty(read))
            .observe_layout_bounds(bounds)
            .overlay_part(
                Placement::BELOW.fit(true),
                move |read| state.is_open(read) && !read.get(disabled) && !route.native(read),
                move |_| {
                    let panel = painted::surface(vstack().min_width(spacing_steps(36.0)).test_id(format!("{id}-list")), route);
                    let id = id.clone();
                    state.options(
                        panel.spacing(spacing_steps(0.5)).shrink(1.0).scroll(Axis::Vertical).label(label.clone()),
                        move |_, key, row| {
                            let active_key = key.clone();
                            let key = key.clone();
                            let option_id = format!("{id}-option-{key}");
                            option_row(
                                hstack()
                                    .align(Align::Center)
                                    .child(
                                        text(move |read: &mut ReadCx<'_>| {
                                            read.try_with(row, |choice| choice.label.clone()).unwrap_or_default()
                                        })
                                        .min_width(0)
                                        .grow(1.0)
                                        .text_overflow(TextOverflow::Ellipsis),
                                    )
                                    .child(icon(Glyph::Check.into()).size(12.0).decorative().opacity(move |read: &mut ReadCx<'_>| {
                                        if selection.contains(read, &key) { 1.0_f32 } else { 0.0_f32 }
                                    })),
                            )
                            .test_id(option_id)
                            .style_with(move |read, style| {
                                if collection.active(read).as_ref() == Some(&active_key) {
                                    style.background(ColorToken::FillPressed)
                                } else {
                                    style
                                }
                            })
                        },
                    )
                },
            )
    }
}

impl<K: Clone + Eq + Hash + Display + 'static> IntoView for Select<K> {
    fn into_view(self) -> View {
        scoped(move |build| self.build(build))
    }
}

fn option_row(element: El) -> El {
    element
        .fill_width()
        .min_width(0)
        .shrink(0.0)
        .padding(Edges::xy(spacing_steps(3.0), spacing_steps(1.5)))
        .for_input_mode(InputMode::Touch, |style| style.min_height(44.0))
        .shape(Shape::Concentric)
        .monospaced_digits(true)
        .font(Font::Subheadline)
        .font_weight(500)
        .foreground(ColorToken::Label)
        .for_state(State::SELECTED, |style| style.foreground(ColorToken::Accent))
        .disabled_style(|style| style.opacity(0.5))
        .hover(|style| style.background(ColorToken::FillHover))
}
