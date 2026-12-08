use super::common::control_props;
use octara::{
    native_controls::{ProgressProps, SpinnerProps},
    prelude::*,
};

use super::common::{Fields, Projection, names};
use crate::painted;

const PROGRESS_WIDTH: f32 = 144.0;

/// A platform activity indicator.
#[must_use]
pub struct Spinner {
    fields: Fields,
    animating: Prop<bool>,
}

pub fn spinner() -> Spinner {
    Spinner { fields: Fields::new("Loading"), animating: Prop::Static(true) }
}

impl Spinner {
    names!();

    /// Starts or pauses the indicator.
    pub fn animating(mut self, value: impl IntoProp<bool>) -> Self {
        self.animating = value.into_prop();
        self
    }

    pub fn build(self, build: &mut BuildCx<'_>) -> El {
        let Self { fields, mut animating } = self;
        let animating = build.memo(move |read| sample_prop(&mut animating, read));
        let projection = Projection::new::<SpinnerProps>(build);
        let visual = projection.visual(
            |metrics| metrics.spinner,
            move |read| control_props(SpinnerProps { animating: read.get(animating) }, false),
            |_, _| {},
            move |_| painted::indicators::spinner(projection, animating),
        );
        fields.mount(build).apply(hstack().shrink(0.0).semantic_role(SemanticRole::Progress).pointer_events_none().child(visual))
    }
}

impl IntoView for Spinner {
    fn into_view(self) -> View {
        scoped(move |build| self.build(build))
    }
}

/// A determinate or indeterminate platform progress indicator.
#[must_use]
pub struct Progress {
    fields: Fields,
    value: Prop<Option<f32>>,
}

/// Creates a progress indicator. Finite values are clamped to 0–1, and missing
/// or nonfinite values produce an indeterminate indicator.
pub fn progress(value: impl IntoProp<Option<f32>>) -> Progress {
    Progress { fields: Fields::new("Progress"), value: value.into_prop() }
}

impl Progress {
    names!();

    pub fn build(self, build: &mut BuildCx<'_>) -> El {
        let Self { fields, mut value } = self;
        let value =
            build.memo(move |read| sample_prop(&mut value, read).filter(|value| value.is_finite()).map(|value| value.clamp(0.0, 1.0)));
        let projection = Projection::new::<ProgressProps>(build);
        let visual = projection.visual(
            |metrics| Size::new(PROGRESS_WIDTH, metrics.progress_height),
            move |read| control_props(ProgressProps { value: read.get(value) }, false),
            |_, _| {},
            move |_| painted::indicators::progress(projection, value, PROGRESS_WIDTH),
        );
        fields.mount(build).apply(
            hstack()
                .semantic_role(SemanticRole::Progress)
                .numeric_range(move |read: &mut ReadCx<'_>| NumericRange {
                    value: read.get(value).map(f64::from),
                    min: 0.0,
                    max: 1.0,
                    step: None,
                })
                .pointer_events_none()
                .child(visual),
        )
    }
}

impl IntoView for Progress {
    fn into_view(self) -> View {
        scoped(move |build| self.build(build))
    }
}

fn sample_prop<T: Copy>(prop: &mut Prop<T>, read: &mut ReadCx<'_>) -> T {
    match prop {
        Prop::Static(value) => *value,
        Prop::Dyn(get) => get(read),
    }
}
