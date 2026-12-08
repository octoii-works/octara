use super::common::control_props;
use crate::painted::actions::focus_outline;
use octara::{
    InteractionPayload,
    model::surface::host::capabilities::HostControlMetrics,
    native_controls::{NativeControlEvent, SliderProps},
    prelude::*,
};

use super::common::{Change, Fields, Projection, controlled, interactive_methods, names};
use crate::painted;

const WIDTH: f32 = 160.0;

fn slider_size(metrics: HostControlMetrics) -> Size {
    Size::new(WIDTH, metrics.slider_height)
}

/// A controlled horizontal slider with optional discrete stepping.
#[must_use]
pub struct Slider {
    value: Binding<f32>,
    bounds: Bounds,
    fields: Fields,
    change: Option<Change>,
}

pub fn slider(value: impl Into<Binding<f32>>) -> Slider {
    Slider { value: value.into(), bounds: Bounds { min: 0.0, max: 1.0, step: None }, fields: Fields::new("Slider"), change: None }
}

impl Slider {
    interactive_methods!(on_change);

    /// Sets finite, increasing bounds.
    pub fn range(mut self, min: f32, max: f32) -> Self {
        assert!(min.is_finite() && max.is_finite() && min < max, "slider requires finite, increasing bounds");
        self.bounds.min = min;
        self.bounds.max = max;
        self
    }

    /// Snaps user values to a positive, finite step.
    pub fn step(mut self, step: f32) -> Self {
        assert!(step.is_finite() && step > 0.0, "slider requires a positive, finite step");
        self.bounds.step = Some(step);
        self
    }

    pub fn build(self, build: &mut BuildCx<'_>) -> El {
        let Self { value, bounds, fields, change } = self;
        let fields = fields.mount(build);
        let disabled = fields.disabled;
        let control = controlled(build, value, disabled, change);
        let projection = Projection::new::<SliderProps>(build);
        let drag = build.signal(None);
        let geometry = build.signal(None::<LayoutBox>);
        let position = build.memo(move |read| bounds.fraction(read.get(value)));
        let visual = projection.visual(
            slider_size,
            move |read| {
                control_props(
                    SliderProps {
                        value: bounds.normalize(f64::from(read.get(value))),
                        minimum: bounds.min,
                        maximum: bounds.max,
                        step: bounds.step,
                    },
                    read.get(disabled),
                )
            },
            move |write, event| {
                if let NativeControlEvent::Slider(next) = event {
                    bounds.propose(write, control, f64::from(*next));
                }
            },
            move |_| painted::slider::track(projection, position, WIDTH),
        );

        let pointer = move |write: &mut WriteCx<'_>, x: f32| {
            let Some(layout) = write.get(geometry) else { return };
            let thumb_radius = write.read(|read| painted::slider::thumb(projection.look(read)) / 2.0);
            let width = layout.rect.w - 2.0 * thumb_radius;
            if width > 0.0 {
                let fraction = f64::from(((x - thumb_radius) / width).clamp(0.0, 1.0));
                bounds.propose(write, control, bounds.span().mul_add(fraction, f64::from(bounds.min)));
            }
        };
        let track = focus_outline(hstack().width(WIDTH).max_width(fraction(1.0)))
            .align(Align::Center)
            .for_input_mode(InputMode::Touch, |style| style.min_height(44.0))
            .semantic_role(SemanticRole::Input)
            .focusable()
            .observe_geometry(geometry)
            .numeric_range(move |read: &mut ReadCx<'_>| bounds.expose(read.get(value)))
            .semantic_action("set_value", "set_value(number)", move |write, args| {
                args.and_then(SemanticValue::as_f64).is_some_and(|number| bounds.propose(write, control, number))
            })
            .semantic_action("step", "step(integer)", move |write, args| {
                let Some(steps) = args.and_then(SemanticValue::as_i64).and_then(|steps| i32::try_from(steps).ok()) else {
                    return false;
                };
                let current = write.get(value);
                write.set(control, bounds.step_by(current, steps));
                true
            })
            .behavior_first(|behavior| {
                behavior
                    .on_key(move |write, key| {
                        if !key.modifiers.is_empty() {
                            return false;
                        }
                        let current = write.get(value);
                        let next = match key.key {
                            Key::Left | Key::Down => bounds.step_by(current, -1),
                            Key::Right | Key::Up => bounds.step_by(current, 1),
                            Key::PageDown => bounds.step_by(current, -10),
                            Key::PageUp => bounds.step_by(current, 10),
                            Key::Home => bounds.min,
                            Key::End => bounds.max,
                            _ => return false,
                        };
                        write.set(control, next);
                        true
                    })
                    .on(HandlerKind::Press, move |write, event| {
                        if !write.read(|read| projection.uses_native(read, slider_size))
                            && let HandlerEvent::Interaction { local_pos: Some(at), .. } = event
                        {
                            pointer(write, at.x);
                        }
                    })
                    .on(HandlerKind::Drag, move |write, event| {
                        if write.read(|read| projection.uses_native(read, slider_size)) {
                            write.set(drag, None);
                            return;
                        }
                        let HandlerEvent::Interaction { payload: InteractionPayload::Drag(motion), local_pos, .. } = event else { return };
                        if motion.phase == DragPhase::Start {
                            let previous = write.get(value);
                            write.set(drag, Some(previous));
                        }
                        if motion.phase == DragPhase::Cancel {
                            if let Some(value) = write.get(drag) {
                                write.set(control, value);
                            }
                        } else if let Some(at) = local_pos {
                            pointer(write, at.x);
                        }
                        if matches!(motion.phase, DragPhase::Cancel | DragPhase::End) {
                            write.set(drag, None);
                        }
                    })
            })
            .child(visual);
        fields.apply(track)
    }
}

impl IntoView for Slider {
    fn into_view(self) -> View {
        scoped(move |build| self.build(build))
    }
}

#[derive(Clone, Copy)]
struct Bounds {
    min: f32,
    max: f32,
    step: Option<f32>,
}

impl Bounds {
    fn span(self) -> f64 {
        f64::from(self.max) - f64::from(self.min)
    }

    fn normalize(self, value: f64) -> f32 {
        let min = f64::from(self.min);
        let max = f64::from(self.max);
        let value = if value.is_nan() { min } else { value.clamp(min, max) };
        if let Some(step) = self.step.map(f64::from).filter(|_| value > min && value < max) {
            (((value - min) / step).round().mul_add(step, min)).clamp(min, max) as f32
        } else {
            value as f32
        }
    }

    fn fraction(self, value: f32) -> f32 {
        ((f64::from(self.normalize(f64::from(value))) - f64::from(self.min)) / self.span()) as f32
    }

    fn step_by(self, value: f32, steps: i32) -> f32 {
        let value = f64::from(self.normalize(f64::from(value)));
        let steps = f64::from(steps);
        if let Some(step) = self.step.map(f64::from) {
            let min = f64::from(self.min);
            let index = (value - min) / step;
            let nearest = index.round();
            let aligned = nearest.mul_add(step, min) as f32 == self.max;
            let index = if value == f64::from(self.max) && !aligned { index.ceil() } else { nearest };
            self.normalize((index + steps).mul_add(step, min))
        } else {
            self.normalize((self.span() / 100.0).mul_add(steps, value))
        }
    }

    fn expose(self, value: f32) -> NumericRange {
        NumericRange {
            value: Some(f64::from(self.normalize(f64::from(value)))),
            min: f64::from(self.min),
            max: f64::from(self.max),
            step: self.step.map(f64::from),
        }
    }

    fn propose(self, write: &mut WriteCx<'_>, binding: Binding<f32>, value: f64) -> bool {
        if !value.is_finite() {
            return false;
        }
        write.set(binding, self.normalize(value));
        true
    }
}
