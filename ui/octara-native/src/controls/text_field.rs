use super::common::control_props;
use std::{rc::Rc, sync::Arc};

use octara::{
    model::surface::host::capabilities::HostControlMetrics,
    native_controls::{NativeControlEvent, NativeTextFieldSpec},
    prelude::*,
};

use super::common::{Change, Fields, Projection, controlled, interactive_methods, names};
use crate::painted;

const WIDTH: f32 = 208.0;

type FocusChange = Rc<dyn Fn(&mut WriteCx<'_>, bool)>;

/// A one-line controlled field that mounts its platform editor while focused.
#[must_use]
pub struct TextField {
    value: Binding<String>,
    fields: Fields,
    appearance: EditorOptions,
    autofocus: bool,
    change: Option<Change>,
    focus_change: Option<FocusChange>,
    submit: Option<Change>,
}

#[derive(Clone, Default)]
struct EditorOptions {
    secure: bool,
    placeholder: Option<String>,
    content_type: TextContentType,
    return_key: ReturnKeyType,
}

/// Creates a controlled one-line text field.
pub fn text_field(value: impl Into<Binding<String>>) -> TextField {
    TextField::new(value.into(), false)
}

/// Creates a controlled password field whose visible text is masked.
pub fn secure_field(value: impl Into<Binding<String>>) -> TextField {
    TextField::new(value.into(), true)
}

impl TextField {
    fn new(value: Binding<String>, secure: bool) -> Self {
        let (label, content_type) = if secure { ("Password", TextContentType::Password) } else { ("Text field", TextContentType::None) };
        Self {
            value,
            fields: Fields::new(label),
            appearance: EditorOptions { secure, content_type, ..Default::default() },
            autofocus: false,
            change: None,
            focus_change: None,
            submit: None,
        }
    }

    interactive_methods!(on_change);

    pub fn placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.appearance.placeholder = Some(placeholder.into());
        self
    }

    pub fn content_type(mut self, content_type: TextContentType) -> Self {
        self.appearance.content_type = content_type;
        self
    }

    pub fn return_key(mut self, return_key: ReturnKeyType) -> Self {
        self.appearance.return_key = return_key;
        self
    }

    pub fn autofocus(mut self) -> Self {
        self.autofocus = true;
        self
    }

    pub fn on_focus_change(mut self, focus: impl Fn(&mut WriteCx<'_>, bool) + 'static) -> Self {
        self.focus_change = Some(Rc::new(focus));
        self
    }

    pub fn on_submit(mut self, submit: impl Fn(&mut WriteCx<'_>) + 'static) -> Self {
        self.submit = Some(Rc::new(submit));
        self
    }

    pub fn build(self, build: &mut BuildCx<'_>) -> El {
        let Self { value, fields, appearance, autofocus, change, focus_change, submit } = self;
        let fields = fields.mount(build);
        let mut label = fields.label;
        let focus = build.signal(false);
        let editor = Editor {
            value: controlled(build, value, fields.disabled, change),
            label: build.memo(move |read| match &mut label {
                Prop::Static(label) => label.clone(),
                Prop::Dyn(get) => get(read),
            }),
            disabled: fields.disabled,
            id: fields.id.map(Into::into),
            appearance: Rc::new(appearance),
            focus,
            focus_name: format!("octara.native.field.{:?}", focus.id()).into(),
            focus_change,
            submit,
        };
        let projection = Projection::new::<NativeTextFieldSpec>(build);
        let native = move |read: &mut ReadCx<'_>| projection.uses_native(read, dimensions);
        let focus_name = editor.focus_name.clone();
        let disabled = editor.disabled;
        build.watch(native, move |write, _, previous| {
            // A capability change replaces the focusable node. Restore logical
            // focus after the new editor or native owner has been committed.
            if previous.is_some() && write.get(focus) && !write.get(disabled) {
                write.focus(&focus_name);
            }
        });
        let control = keyed(native, move |build, &native| {
            if native { editor.native(build, projection, autofocus).into_view() } else { editor.painted(projection, autofocus).into_view() }
        });
        hstack().width(WIDTH).max_width(fraction(1.0)).child(control)
    }
}

impl IntoView for TextField {
    fn into_view(self) -> View {
        scoped(move |build| self.build(build))
    }
}

#[derive(Clone)]
struct Editor {
    value: Binding<String>,
    label: ReadSignal<Arc<str>>,
    disabled: ReadSignal<bool>,
    id: Option<Arc<str>>,
    appearance: Rc<EditorOptions>,
    focus: Signal<bool>,
    focus_name: Arc<str>,
    focus_change: Option<FocusChange>,
    submit: Option<Change>,
}

impl Editor {
    fn apply<C>(&self, element: El<C>, autofocus: bool) -> El<C> {
        let on_focus = self.clone();
        let on_blur = self.clone();
        let element = element
            .fill_width()
            .min_width(0.0)
            .id(self.focus_name.clone())
            .label(self.label)
            .disabled(self.disabled)
            .on_focus(move |write| on_focus.update_focus(write, true))
            .on_blur(move |write| on_blur.update_focus(write, false));
        let sensitive = self.appearance.secure || self.appearance.content_type == TextContentType::CreditCardNumber;
        let element = if sensitive { element.sensitive() } else { element };
        let element = if autofocus { element.autofocus() } else { element };
        match &self.id {
            Some(id) => element.test_id(id.clone()),
            None => element,
        }
    }

    fn update_focus(&self, write: &mut WriteCx<'_>, focused: bool) {
        if write.set_if_changed(self.focus, focused)
            && let Some(notify) = &self.focus_change
        {
            notify(write, focused);
        }
    }

    fn native(&self, build: &mut BuildCx<'_>, projection: Projection, autofocus: bool) -> El {
        let Self { focus, value, disabled, label, appearance, .. } = self.clone();
        let active = build.env().appears_active;
        let metrics = build.env().host_control_metrics;
        let responder = build.signal(false);
        let ready = move |read: &mut ReadCx<'_>| read.get(focus) && !read.get(disabled) && read.get(active);
        build.watch(
            move |read| ready(read) && projection.uses_native(read, dimensions),
            move |write, &ready, _| {
                if !ready {
                    write.set_if_changed(responder, false);
                }
            },
        );
        let visual = projection.visual_when(
            dimensions,
            ready,
            {
                let appearance = appearance.clone();
                move |read| {
                    control_props(
                        NativeTextFieldSpec {
                            value: read.get(value),
                            label: Some(read.get(label).to_string()),
                            placeholder: appearance.placeholder.clone(),
                            content_type: appearance.content_type,
                            return_key_type: appearance.return_key,
                            secure: appearance.secure,
                        },
                        read.get(disabled),
                    )
                }
            },
            {
                let id = self.id.clone();
                let submit = self.submit.clone();
                move |write, event| {
                    if id.as_ref().is_some_and(|id| write.focused_test_id().as_ref() != Some(id)) {
                        return;
                    }
                    match event {
                        NativeControlEvent::FocusChanged(true) => {
                            write.set_if_changed(responder, true);
                        }
                        NativeControlEvent::FocusChanged(false) => {
                            write.set_if_changed(responder, false);
                            write.blur();
                        }
                        NativeControlEvent::TextChanged(text) if write.get(responder) => {
                            write.set(value, text.clone());
                        }
                        NativeControlEvent::Submit if write.get(responder) => {
                            if let Some(submit) = &submit {
                                submit(write);
                            }
                        }
                        _ => {}
                    }
                }
            },
            {
                let placeholder = appearance.placeholder.clone();
                move |_| painted::field::resting(projection, value, appearance.secure, placeholder.clone())
            },
        );
        let owner = hstack()
            .semantic_role(SemanticRole::Input)
            .focusable()
            .align(Align::Center)
            .style_with(move |read, style| style.height(read.get(metrics).text_field_height))
            .child(visual);
        let owner = if self.appearance.secure { owner } else { owner.semantic_value(value) };
        self.apply(owner, autofocus)
    }

    fn painted(&self, projection: Projection, autofocus: bool) -> TextInput {
        let appearance = &self.appearance;
        let mut field = painted::field::editor(self.value)
            .content_type(appearance.content_type)
            .return_key(appearance.return_key)
            .secure(appearance.secure)
            .style_with(move |read, style| painted::field::chrome(style, projection.look(read)));
        if let Some(placeholder) = &appearance.placeholder {
            field = field.placeholder(placeholder.clone());
        }
        if let Some(submit) = self.submit.clone() {
            field = field.submit_on_enter().on_submit(move |write| submit(write));
        }
        self.apply(field, autofocus)
    }
}

fn dimensions(metrics: HostControlMetrics) -> Size {
    Size::new(WIDTH, metrics.text_field_height)
}
