use octara::{
    model::surface::host::capabilities::HostControlMetrics,
    native_controls::{NativeControlEvent, StepperProps},
    prelude::*,
};

use super::common::{Change, Fields, Projection, control_props, controlled, interactive_methods, names};
use crate::painted::{
    self,
    actions::{Emphasis, activate, button, focus_outline},
};

/// A controlled numeric stepper.
#[must_use]
pub struct Stepper {
    value: Binding<f64>,
    range: StepRange,
    fields: Fields,
    change: Option<Change>,
}

pub fn stepper(value: impl Into<Binding<f64>>) -> Stepper {
    Stepper {
        value: value.into(),
        range: StepRange { min: 0.0, max: 100.0, step: 1.0, wraps: false },
        fields: Fields::new("Stepper"),
        change: None,
    }
}

impl Stepper {
    interactive_methods!(on_change);

    pub fn range(mut self, min: f64, max: f64) -> Self {
        assert!(min.is_finite() && max.is_finite() && min < max, "stepper requires finite, increasing bounds");
        self.range.min = min;
        self.range.max = max;
        self
    }

    pub fn step(mut self, step: f64) -> Self {
        assert!(step.is_finite() && step > 0.0, "stepper requires a positive, finite step");
        self.range.step = step;
        self
    }

    pub fn wraps(mut self, wraps: bool) -> Self {
        self.range.wraps = wraps;
        self
    }

    pub fn build(self, build: &mut BuildCx<'_>) -> El {
        let Self { value, range, fields, change } = self;
        let fields = fields.mount(build);
        let disabled = fields.disabled;
        let id = fields.id.clone().unwrap_or_else(|| "stepper".into());
        let control = controlled(build, value, disabled, change);
        let projection = Projection::new::<StepperProps>(build);
        let visual = projection.visual(
            dimensions,
            move |read| control_props(range.props(read.get(value)), read.get(disabled)),
            move |write, event| {
                if let NativeControlEvent::StepperChanged(next) = event
                    && (range.min..=range.max).contains(next)
                {
                    write.set(control, *next);
                }
            },
            move |_| {
                let step_button = |forward, title, label, suffix| {
                    activate(button(title, Emphasis::Ghost).label(label).test_id(format!("{id}-{suffix}")), move |write| {
                        let next = range.advance(write.get(value), forward);
                        write.set(control, next);
                    })
                    .disabled(move |read: &mut ReadCx<'_>| {
                        let current = read.get(value);
                        read.get(disabled) || range.advance(current, forward) == current
                    })
                };
                hstack()
                    .align(Align::Center)
                    .spacing(4.0)
                    .style_with(move |read, style| painted::field::chrome(style, projection.look(read)))
                    .border(hairline())
                    .border_color(ColorToken::ControlBorder)
                    .background(ColorToken::ControlSurface)
                    .child(step_button(false, "−", "Decrease", "decrease"))
                    .child(
                        text(move |read: &mut ReadCx<'_>| range.normalize(read.get(value)).to_string())
                            .monospaced_digits(true)
                            .decorative(),
                    )
                    .child(step_button(true, "+", "Increase", "increase"))
            },
        );
        fields.apply(
            focus_outline(hstack())
                .align(Align::Center)
                .semantic_role(SemanticRole::Input)
                .focusable()
                .numeric_range(move |read: &mut ReadCx<'_>| NumericRange {
                    value: Some(range.normalize(read.get(value))),
                    min: range.min,
                    max: range.max,
                    step: Some(range.step),
                })
                .on_key(move |write, key| {
                    if !key.modifiers.is_empty() || write.get(disabled) {
                        return false;
                    }
                    let current = write.get(value);
                    let next = match key.key {
                        Key::Left | Key::Down => range.advance(current, false),
                        Key::Right | Key::Up => range.advance(current, true),
                        Key::Home => range.min,
                        Key::End => range.max,
                        _ => return false,
                    };
                    write.set(control, next);
                    true
                })
                .child(visual),
        )
    }
}

impl IntoView for Stepper {
    fn into_view(self) -> View {
        scoped(move |build| self.build(build))
    }
}

fn dimensions(metrics: HostControlMetrics) -> Size {
    Size::new(84.0, metrics.button_height)
}

#[derive(Clone, Copy)]
struct StepRange {
    min: f64,
    max: f64,
    step: f64,
    wraps: bool,
}

impl StepRange {
    fn props(self, current: f64) -> StepperProps {
        StepperProps { value: current, min: self.min, max: self.max, step: self.step, wraps: self.wraps }.normalized()
    }

    fn normalize(self, current: f64) -> f64 {
        self.props(current).value
    }

    fn advance(self, current: f64, forward: bool) -> f64 {
        let current = self.normalize(current);
        match (forward, self.wraps) {
            (true, true) if current == self.max => self.min,
            (false, true) if current == self.min => self.max,
            (true, _) => (current + self.step).min(self.max),
            (false, _) => (current - self.step).max(self.min),
        }
    }
}
