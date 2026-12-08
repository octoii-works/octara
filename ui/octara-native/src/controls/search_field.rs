use std::{rc::Rc, sync::Arc};

use octara::{
    model::surface::host::capabilities::HostControlMetrics,
    native_controls::{NativeControlEvent, SearchFieldProps},
    prelude::*,
};

use super::common::{Change, Fields, Projection, control_props, controlled, interactive_methods, names};
use crate::painted;

const WIDTH: f32 = 208.0;

/// A controlled search editor with separate notifications for changes and submission.
#[must_use]
pub struct SearchField {
    value: Binding<String>,
    placeholder: Option<String>,
    fields: Fields,
    change: Option<Change>,
    submit: Option<Change>,
}

pub fn search_field(value: impl Into<Binding<String>>) -> SearchField {
    SearchField { value: value.into(), placeholder: None, fields: Fields::new("Search"), change: None, submit: None }
}

impl SearchField {
    interactive_methods!(on_change);

    pub fn placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = Some(placeholder.into());
        self
    }

    pub fn on_submit(mut self, submit: impl Fn(&mut WriteCx<'_>) + 'static) -> Self {
        self.submit = Some(Rc::new(submit));
        self
    }

    pub fn build(self, build: &mut BuildCx<'_>) -> El {
        let Self { value, placeholder, fields, change, submit } = self;
        let fields = fields.mount(build);
        let disabled = fields.disabled;
        let mut label = fields.label;
        let label = build.memo(move |read| match &mut label {
            Prop::Static(label) => label.clone(),
            Prop::Dyn(label) => label(read),
        });
        let id = fields.id.map(Arc::<str>::from);
        let value = controlled(build, value, disabled, change);
        let projection = Projection::new::<SearchFieldProps>(build);
        let native = move |read: &mut ReadCx<'_>| projection.uses_native(read, dimensions);
        hstack().width(WIDTH).max_width(fraction(1.0)).child(keyed(native, move |build, &uses_native| {
            if uses_native {
                let placeholder = placeholder.clone();
                let submit = submit.clone();
                let focus_request = build.signal(0_u64);
                let focus_id = id.clone();
                let visual = projection.overlay(
                    build,
                    dimensions,
                    native,
                    move |read| {
                        control_props(
                            SearchFieldProps {
                                value: read.get(value),
                                placeholder: placeholder.clone(),
                                focus_request: read.get(focus_request),
                            },
                            read.get(disabled),
                        )
                    },
                    move |write, event| match event {
                        NativeControlEvent::TextChanged(text) => write.set(value, text.clone()),
                        NativeControlEvent::Submit if !write.get(disabled) => {
                            if let Some(submit) = &submit {
                                submit(write);
                            }
                        }
                        NativeControlEvent::FocusChanged(false) if write.focused_test_id() == focus_id && focus_id.is_some() => {
                            write.blur();
                        }
                        _ => {}
                    },
                );
                let owner = hstack()
                    .fill_width()
                    .align(Align::Center)
                    .semantic_role(SemanticRole::Input)
                    .focusable()
                    .label(label)
                    .disabled(disabled)
                    .semantic_value(value)
                    .on_focus(move |write| {
                        let next = write.get(focus_request).wrapping_add(1);
                        write.set(focus_request, next);
                    })
                    .child(visual);
                return match &id {
                    Some(id) => owner.test_id(id.clone()).into_view(),
                    None => owner.into_view(),
                };
            }

            let mut editor = painted::field::editor(value)
                .return_key(ReturnKeyType::Search)
                .fill_width()
                .min_width(0.0)
                .label(label)
                .disabled(disabled)
                .style_with(move |read, style| painted::field::chrome(style, projection.look(read)));
            if let Some(id) = &id {
                editor = editor.test_id(id.clone());
            }
            if let Some(placeholder) = &placeholder {
                editor = editor.placeholder(placeholder.clone());
            }
            if let Some(submit) = submit.clone() {
                editor = editor.submit_on_enter().on_submit(move |write| {
                    if !write.get(disabled) {
                        submit(write);
                    }
                });
            }
            editor.into_view()
        }))
    }
}

impl IntoView for SearchField {
    fn into_view(self) -> View {
        scoped(move |build| self.build(build))
    }
}

fn dimensions(metrics: HostControlMetrics) -> Size {
    Size::new(WIDTH, metrics.text_field_height)
}
