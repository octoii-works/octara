//! Native group, wheel picker and gauge with deterministic painted layouts.

use super::common::{Change, Fields, Projection, control_props, controlled, interactive_methods, names};
use crate::painted;
use octara::{
    native_controls::{ControlGroupProps, ControlProps, GaugeProps, NativeControlEvent, PickerViewProps},
    prelude::*,
};
use std::rc::Rc;

#[must_use]
pub struct ControlGroup {
    fields: Fields,
    selected: Binding<Option<usize>>,
    labels: Vec<String>,
    change: Option<Change>,
}

/// A joined single-selection control.
pub fn control_group(selected: impl Into<Binding<Option<usize>>>, labels: impl IntoIterator<Item = impl Into<String>>) -> ControlGroup {
    ControlGroup {
        fields: Fields::new("Options"),
        selected: selected.into(),
        labels: labels.into_iter().map(Into::into).collect(),
        change: None,
    }
}

impl ControlGroup {
    interactive_methods!(on_change);

    pub fn build(self, build: &mut BuildCx<'_>) -> El {
        let projection = Projection::new::<ControlGroupProps>(build);
        let width = self.labels.iter().map(|label| (24.0 + label.chars().count() as f32 * 7.0).clamp(44.0, 200.0)).sum::<f32>();
        let height = build.env().host_control_metrics;
        choices(
            build,
            self.fields,
            self.selected,
            self.labels,
            self.change,
            ChoicePresentation {
                projection,
                size: move |read| Size::new(width, read.get(height).segmented_height),
                props: |labels, selected| ControlGroupProps { labels, selected },
                paint: move |labels, value, _| painted::segmented::track(projection, labels, value, width),
            },
        )
    }
}

#[must_use]
pub struct PickerView {
    fields: Fields,
    selected: Binding<Option<usize>>,
    labels: Vec<String>,
    change: Option<Change>,
}

/// Picks a row from a platform wheel or its painted list.
pub fn picker_view(selected: impl Into<Binding<Option<usize>>>, labels: impl IntoIterator<Item = impl Into<String>>) -> PickerView {
    PickerView {
        fields: Fields::new("Choose an option"),
        selected: selected.into(),
        labels: labels.into_iter().map(Into::into).collect(),
        change: None,
    }
}

impl PickerView {
    interactive_methods!(on_change);

    pub fn build(self, build: &mut BuildCx<'_>) -> El {
        let projection = Projection::new::<PickerViewProps>(build);
        choices(
            build,
            self.fields,
            self.selected,
            self.labels,
            self.change,
            ChoicePresentation {
                projection,
                size: |_| Size::new(216.0, 156.0),
                props: |labels, selected| PickerViewProps { labels, selected },
                paint: |labels, value, disabled| {
                    vstack().width(216.0).height(156.0).scroll(Axis::Vertical).spacing(2.0).children(labels.iter().enumerate().map(
                        |(index, label)| {
                            hstack()
                                .min_height(32.0)
                                .shrink(0.0)
                                .padding(6.0)
                                .semantic_role(SemanticRole::Item)
                                .selected(move |read: &mut ReadCx<'_>| read.get(value) == Some(index))
                                .background(move |read: &mut ReadCx<'_>| {
                                    if read.get(value) == Some(index) { ColorToken::AccentSubtle } else { ColorToken::ControlSurface }
                                })
                                .disabled(disabled)
                                .child(text(label.clone()))
                                .on_tap(move |write| write.set(value, Some(index)))
                        },
                    ))
                },
            },
        )
    }
}

struct ChoicePresentation<P, S, A, F>
where
    P: ControlProps,
    S: Fn(&mut ReadCx<'_>) -> Size,
    A: Fn(Vec<String>, Option<usize>) -> P,
    F: FnMut(&[String], Binding<Option<usize>>, ReadSignal<bool>) -> El,
{
    projection: Projection,
    size: S,
    props: A,
    paint: F,
}

fn choices<P: ControlProps>(
    build: &mut BuildCx<'_>,
    fields: Fields,
    selected: Binding<Option<usize>>,
    labels: Vec<String>,
    change: Option<Change>,
    presentation: ChoicePresentation<
        P,
        impl Fn(&mut ReadCx<'_>) -> Size + Copy + 'static,
        impl Fn(Vec<String>, Option<usize>) -> P + Copy + 'static,
        impl FnMut(&[String], Binding<Option<usize>>, ReadSignal<bool>) -> El + 'static,
    >,
) -> El {
    let ChoicePresentation { projection, size, props, mut paint } = presentation;
    let mut fields = fields;
    let count = labels.len();
    if count == 0 {
        fields.disabled = Prop::Static(true);
    }
    let fields = fields.mount(build);
    let disabled = fields.disabled;
    let value = controlled(build, selected, disabled, change);
    let labels = Rc::new(labels);
    let semantic_labels = labels.clone();
    let current = move |read: &mut ReadCx<'_>| read.get(value).filter(|&index| index < count);
    let native = move |read: &mut ReadCx<'_>| projection.supports_native(read) && size(read).width > 0.0;
    let visual = keyed(native, move |_, &enabled| {
        if enabled {
            let labels = labels.clone();
            typed_native_view(P::KIND, move |read: &mut ReadCx<'_>| {
                let (data, common) = control_props(props((*labels).clone(), current(read)), read.get(disabled));
                TypedNativeProps::new(data, None).with_common(common)
            })
            .native_slot(NativeSlot::Overlay)
            .style_with(move |read, style| {
                let size = size(read);
                style.width(size.width).height(size.height).max_width(fraction(1.0))
            })
            .decorative()
            .on_typed_native(move |write, _, event: &NativeControlEvent| {
                if let NativeControlEvent::Segmented(index) = event
                    && *index < count
                {
                    write.set(value, Some(*index));
                }
            })
        } else {
            paint(&labels, value, disabled)
        }
    });
    fields.apply(
        hstack()
            .semantic_role(SemanticRole::Select)
            .focusable()
            .semantic_value(move |read: &mut ReadCx<'_>| current(read).map(|i| semantic_labels[i].clone()).unwrap_or_default())
            .on_key(move |write, event| {
                if count == 0 || !event.modifiers.is_empty() {
                    return false;
                }
                let current = write.read(current);
                let next = match event.key {
                    Key::Left | Key::Up => current.map_or(count - 1, |i| i.saturating_sub(1)),
                    Key::Right | Key::Down => current.map_or(0, |i| (i + 1).min(count - 1)),
                    Key::Home => 0,
                    Key::End => count - 1,
                    _ => return false,
                };
                write.set(value, Some(next));
                true
            })
            .semantic_action("select_option", "select_option(index)", move |write, args| {
                let Some(index) =
                    args.and_then(SemanticValue::as_i64).and_then(|index| usize::try_from(index).ok()).filter(|&index| index < count)
                else {
                    return false;
                };
                write.set(value, Some(index));
                true
            })
            .child(visual),
    )
}

#[must_use]
pub struct Gauge {
    fields: Fields,
    value: Prop<f32>,
    minimum: f32,
    maximum: f32,
}

/// A read-only gauge with a default range from zero to one.
pub fn gauge(value: impl IntoProp<f32>) -> Gauge {
    Gauge { fields: Fields::new("Gauge"), value: value.into_prop(), minimum: 0.0, maximum: 1.0 }
}

impl Gauge {
    names!();

    pub fn range(mut self, minimum: f32, maximum: f32) -> Self {
        if minimum.is_finite() && maximum.is_finite() && maximum > minimum {
            self.minimum = minimum;
            self.maximum = maximum;
        }
        self
    }

    pub fn build(self, build: &mut BuildCx<'_>) -> El {
        let Self { fields, mut value, minimum, maximum } = self;
        let value = build.memo(move |read| {
            let value = match &mut value {
                Prop::Static(value) => *value,
                Prop::Dyn(get) => get(read),
            };
            if value.is_finite() { value.clamp(minimum, maximum) } else { minimum }
        });
        let fraction = build.memo(move |read| {
            let ratio = (f64::from(read.get(value)) - f64::from(minimum)) / (f64::from(maximum) - f64::from(minimum));
            Some(ratio as f32)
        });
        let projection = Projection::new::<GaugeProps>(build);
        let width = 144.0;
        let visual = projection.visual(
            move |metrics| Size::new(width, metrics.progress_height),
            move |read| control_props(GaugeProps { fraction: read.get(fraction).unwrap_or_default() }, false),
            |_, _| {},
            move |_| painted::indicators::progress(projection, fraction, width),
        );
        fields.mount(build).apply(
            hstack()
                .semantic_role(SemanticRole::Progress)
                .pointer_events_none()
                .numeric_range(move |read: &mut ReadCx<'_>| NumericRange {
                    value: Some(f64::from(read.get(value))),
                    min: f64::from(minimum),
                    max: f64::from(maximum),
                    step: None,
                })
                .child(visual),
        )
    }
}

impl IntoView for ControlGroup {
    fn into_view(self) -> View {
        scoped(move |build| self.build(build))
    }
}

impl IntoView for PickerView {
    fn into_view(self) -> View {
        scoped(move |build| self.build(build))
    }
}

impl IntoView for Gauge {
    fn into_view(self) -> View {
        scoped(move |build| self.build(build))
    }
}
