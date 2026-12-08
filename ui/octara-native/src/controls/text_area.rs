//! Controlled multiline editing using the host's native text system.

use super::common::{Change, Fields, Projection, control_props, controlled, interactive_methods, names};
use crate::painted;
use octara::{
    model::surface::host::capabilities::HostSurfaceKind,
    native_controls::{NativeControlEvent, NativeTextAreaSpec},
    prelude::*,
};
use std::{rc::Rc, sync::Arc};

/// A multiline native editor with a painted fallback.
#[must_use]
pub struct TextArea {
    value: Binding<String>,
    fields: Fields,
    placeholder: Option<String>,
    content_type: TextContentType,
    accessory: bool,
    change: Option<Change>,
    submit: Option<Change>,
}

pub fn text_area(value: impl Into<Binding<String>>) -> TextArea {
    TextArea {
        value: value.into(),
        fields: Fields::new("Text area"),
        placeholder: None,
        content_type: TextContentType::None,
        accessory: false,
        change: None,
        submit: None,
    }
}

impl TextArea {
    interactive_methods!(on_change);

    pub fn placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = Some(placeholder.into());
        self
    }

    pub fn content_type(mut self, content_type: TextContentType) -> Self {
        self.content_type = content_type;
        self
    }

    /// Provides a Done button with the platform keyboard when available.
    pub fn accessory(mut self, enabled: bool) -> Self {
        self.accessory = enabled;
        self
    }

    pub fn on_submit(mut self, callback: impl Fn(&mut WriteCx<'_>) + 'static) -> Self {
        self.submit = Some(Rc::new(callback));
        self
    }

    pub fn build(self, build: &mut BuildCx<'_>) -> El {
        let Self { value, fields, placeholder, content_type, accessory, change, submit } = self;
        let fields = fields.mount(build);
        let disabled = fields.disabled;
        let mut label = fields.label;
        let label = build.memo(move |read| match &mut label {
            Prop::Static(value) => value.clone(),
            Prop::Dyn(get) => get(read),
        });
        let value = controlled(build, value, disabled, change);
        let projection = Projection::new::<NativeTextAreaSpec>(build);
        let native = move |read: &mut ReadCx<'_>| projection.supports_native(read);
        let env = build.env();
        let focus = build.signal(false);
        // Android lends a single activity editor to the currently focused logical control.
        let attach_editor = move |read: &mut ReadCx<'_>| {
            read.get(env.host_capabilities).surface != HostSurfaceKind::Android
                || (read.get(focus) && !read.get(disabled) && read.get(env.appears_active))
        };
        let focus_id: Arc<str> = format!("octara.native.area.{:?}", focus.id()).into();
        let id = fields.id.map(Arc::<str>::from);
        let editor = keyed(native, move |_, &is_native| {
            if is_native {
                let submit = submit.clone();
                let focus_id = focus_id.clone();
                let focus_name = focus_id.clone();
                let overlay = projection.visual_when(
                    |_| Size::new(248.0, 120.0),
                    attach_editor,
                    {
                        let placeholder = placeholder.clone();
                        move |read| {
                            control_props(
                                NativeTextAreaSpec {
                                    value: read.get(value),
                                    label: Some(read.get(label).to_string()),
                                    placeholder: placeholder.clone(),
                                    content_type,
                                    accessory,
                                    focused: read.get(focus),
                                },
                                read.get(disabled),
                            )
                        }
                    },
                    move |write, event| match event {
                        NativeControlEvent::TextChanged(text) => write.set(value, text.clone()),
                        NativeControlEvent::Submit if !write.get(disabled) => {
                            if let Some(submit) = &submit {
                                submit(write);
                            }
                        }
                        NativeControlEvent::FocusChanged(true) => {
                            write.focus(&focus_name);
                        }
                        NativeControlEvent::FocusChanged(false) if write.get(focus) => {
                            write.blur();
                        }
                        _ => {}
                    },
                    {
                        let placeholder = placeholder.clone();
                        move |_| {
                            let placeholder = placeholder.clone();
                            vstack()
                                .fill()
                                .height(120.0)
                                .padding(8.0)
                                .border(hairline())
                                .border_color(ColorToken::ControlBorder)
                                .background(ColorToken::ControlSurface)
                                .style_with(move |read, style| painted::field::chrome(style, projection.look(read)))
                                .child(
                                    text(move |read: &mut ReadCx<'_>| {
                                        read.with(value, |value| {
                                            if value.is_empty() { placeholder.clone().unwrap_or_default() } else { value.clone() }
                                        })
                                    })
                                    .line_limit(4)
                                    .foreground(move |read: &mut ReadCx<'_>| {
                                        if read.with(value, String::is_empty) { ColorToken::LabelTertiary } else { ColorToken::Label }
                                    }),
                                )
                                .decorative()
                        }
                    },
                );
                let owner = hstack()
                    .semantic_role(SemanticRole::Input)
                    .fill_width()
                    .height(120.0)
                    .focusable()
                    .id(focus_id)
                    .label(label)
                    .semantic_value(value)
                    .disabled(disabled)
                    .on_focus(move |write| {
                        write.set_if_changed(focus, true);
                    })
                    .on_blur(move |write| {
                        write.set_if_changed(focus, false);
                    })
                    .child(overlay);
                return match &id {
                    Some(id) => owner.test_id(id.clone()).into_view(),
                    None => owner.into_view(),
                };
            }

            let mut area = textarea()
                .value(value)
                .on_input(move |write, text| write.set(value, text.into()))
                .fill_width()
                .height(120.0)
                .label(label)
                .disabled(disabled)
                .content_type(content_type)
                .border(hairline())
                .border_color(ColorToken::ControlBorder)
                .background(ColorToken::ControlSurface)
                .style_with(move |read, style| painted::field::chrome(style, projection.look(read)));
            if let Some(placeholder) = &placeholder {
                area = area.placeholder(placeholder.clone());
            }
            if let Some(id) = &id {
                area = area.test_id(id.clone());
            }
            if accessory {
                let submit = submit.clone();
                return vstack()
                    .fill_width()
                    .child(area)
                    .child(
                        hstack()
                            .semantic_role(SemanticRole::Button)
                            .focusable()
                            .disabled(disabled)
                            .padding(4.0)
                            .child(text("Done"))
                            .on_tap(move |write| {
                                if !write.get(disabled) {
                                    if let Some(submit) = &submit {
                                        submit(write);
                                    }
                                    write.blur();
                                }
                            }),
                    )
                    .into_view();
            }
            area.into_view()
        });
        hstack().width(248.0).max_width(fraction(1.0)).child(editor)
    }
}

impl IntoView for TextArea {
    fn into_view(self) -> View {
        scoped(move |build| self.build(build))
    }
}
