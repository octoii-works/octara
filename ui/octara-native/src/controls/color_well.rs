use octara::{
    model::surface::host::capabilities::HostControlMetrics,
    native_controls::{ColorWellProps, NativeControlEvent},
    prelude::*,
};

use super::common::{Change, Fields, Projection, control_props, controlled, interactive_methods, names};
use crate::{modals, painted};

pub use octara::native_controls::ColorWellStyle;

/// A controlled color well with optional opacity editing.
#[must_use]
pub struct ColorWell {
    value: Binding<Color>,
    fields: Fields,
    alpha: bool,
    style: ColorWellStyle,
    change: Option<Change>,
}

pub fn color_well(value: impl Into<Binding<Color>>) -> ColorWell {
    ColorWell { value: value.into(), fields: Fields::new("Color"), alpha: false, style: ColorWellStyle::Minimal, change: None }
}

impl ColorWell {
    interactive_methods!(on_change);

    pub fn alpha(mut self, enabled: bool) -> Self {
        self.alpha = enabled;
        self
    }

    pub fn style(mut self, style: ColorWellStyle) -> Self {
        self.style = style;
        self
    }

    pub fn build(self, build: &mut BuildCx<'_>) -> El {
        let Self { value, fields, alpha, style, change } = self;
        let fields = fields.mount(build);
        let id = fields.id.unwrap_or_else(|| "color-well".into());
        let disabled = fields.disabled;
        let mut label = fields.label;
        let label = build.memo(move |read| match &mut label {
            Prop::Static(label) => label.clone(),
            Prop::Dyn(label) => label(read),
        });
        let value = controlled(build, value, disabled, change);
        let projection = Projection::new::<ColorWellProps>(build);
        let dimensions = move |metrics: HostControlMetrics| {
            let width = match style {
                ColorWellStyle::Minimal => 48.0,
                ColorWellStyle::Expanded => 108.0,
            };
            Size::new(width, metrics.button_height)
        };
        let native = move |read: &mut ReadCx<'_>| projection.uses_native(read, dimensions);
        hstack().child(keyed(native, move |build, &uses_native| {
            if !uses_native {
                return modals::color_picker(value)
                    .test_id(id.clone())
                    .disabled(disabled)
                    .alpha(alpha)
                    .build_with_style(build, style)
                    .shadow(Shadows::None)
                    .label(label);
            }
            let visual = projection.overlay(
                build,
                dimensions,
                native,
                move |read| control_props(ColorWellProps { value: read.get(value), alpha, style }, read.get(disabled)),
                move |write, event| {
                    if let NativeControlEvent::ColorChanged(color) = event
                        && color.components.iter().all(|component| component.is_finite())
                    {
                        modals::commit_color(write, value, *color, alpha);
                    }
                },
            );
            painted::actions::focus_outline(hstack())
                .semantic_role(SemanticRole::Button)
                .label(label)
                .test_id(id.clone())
                .disabled(disabled)
                .focusable()
                .child(visual)
        }))
    }
}

impl IntoView for ColorWell {
    fn into_view(self) -> View {
        scoped(move |build| self.build(build))
    }
}
