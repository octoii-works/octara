//! A Gregorian calendar with single, multiple and range selection.

use super::common::{Change, Fields, Projection, controlled, interactive_methods, names};
pub use octara::native_controls::{CalendarDay, CalendarSelectionMode};
use octara::{
    module::NativeControlCommon,
    native_controls::{CalendarEvent, CalendarViewProps, ControlProps},
    prelude::*,
};

const WIDTH: f32 = 320.0;
const HEIGHT: f32 = 330.0;

#[must_use]
pub struct CalendarView {
    fields: Fields,
    month: CalendarDay,
    selected: Binding<Vec<CalendarDay>>,
    mode: CalendarSelectionMode,
    change: Option<Change>,
}

/// Creates a calendar starting in the given civil month.
pub fn calendar_view(month: CalendarDay, selected: impl Into<Binding<Vec<CalendarDay>>>) -> CalendarView {
    CalendarView {
        fields: Fields::new("Calendar"),
        month: month.start_of_month(),
        selected: selected.into(),
        mode: CalendarSelectionMode::Single,
        change: None,
    }
}

impl CalendarView {
    interactive_methods!(on_change);

    pub fn selection_mode(mut self, mode: CalendarSelectionMode) -> Self {
        self.mode = mode;
        self
    }

    pub fn build(self, build: &mut BuildCx<'_>) -> El {
        let Self { fields, month, selected, mode, change } = self;
        let fields = fields.mount(build);
        let disabled = fields.disabled;
        let selected = controlled(build, selected, disabled, change);
        let month = build.signal(month);
        let projection = Projection::new::<CalendarViewProps>(build);
        let visual = keyed(
            move |read| projection.supports_native(read),
            move |build, &native| {
                if native {
                    return typed_native_view(CalendarViewProps::KIND, move |read: &mut ReadCx<'_>| {
                        TypedNativeProps::new(CalendarViewProps { month: read.get(month), selected: read.get(selected), mode }, None)
                            .with_common(NativeControlCommon { disabled: read.get(disabled), ..Default::default() })
                    })
                    .native_slot(NativeSlot::Overlay)
                    .width(WIDTH)
                    .height(HEIGHT)
                    .max_width(fraction(1.0))
                    .on_typed_native(move |write, name, event: &CalendarEvent| {
                        if name == "native-calendar" && !write.get(disabled) {
                            match *event {
                                CalendarEvent::Select { day, on } => {
                                    let next = mode.edit(&write.get(selected), day, on);
                                    write.set(selected, next);
                                }
                                CalendarEvent::Month(next) => {
                                    write.set_if_changed(month, next.start_of_month());
                                }
                            }
                        }
                    })
                    .into_view();
                }
                let _ = build;
                calendar_grid(month, selected, mode, disabled).into_view()
            },
        );
        fields.apply(vstack().width(WIDTH).max_width(fraction(1.0)).child(visual))
    }
}

impl IntoView for CalendarView {
    fn into_view(self) -> View {
        scoped(move |build| self.build(build))
    }
}

fn calendar_grid(
    month: Signal<CalendarDay>,
    selected: Binding<Vec<CalendarDay>>,
    mode: CalendarSelectionMode,
    disabled: ReadSignal<bool>,
) -> El {
    vstack()
        .spacing(4.0)
        .child(hstack().align(Align::Center).distribute(Distribute::Between).child((
            month_button(month, disabled, -1, "Previous month", "‹"),
            text(move |read: &mut ReadCx<'_>| {
                let month = read.get(month);
                format!("{:04}-{:02}", month.year(), month.month())
            }),
            month_button(month, disabled, 1, "Next month", "›"),
        )))
        .child(
            hstack().children(
                ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
                    .map(|day| hstack().grow(1.0).basis(0.0).distribute(Distribute::Center).child(text(day).font(Font::Caption))),
            ),
        )
        .child(keyed(
            move |read| read.get(month),
            move |_, &month| {
                let first = month.weekday();
                let count = (first + usize::from(month.days_in_month())).div_ceil(7);
                vstack().children((0..count).map(|week| {
                    hstack().children((0..7).map(move |weekday| {
                        let index = week * 7 + weekday;
                        let square = hstack().grow(1.0).basis(0.0).min_height(34.0).align(Align::Center).distribute(Distribute::Center);
                        let Some(day) = index.checked_sub(first).and_then(|i| month.with_day((i + 1) as u8)) else { return square };
                        let picked = move |read: &mut ReadCx<'_>| read.with(selected, |dates| mode.contains(dates, day));
                        square
                            .semantic_role(SemanticRole::Button)
                            .focusable()
                            .disabled(disabled)
                            .selected(picked)
                            .label(format!("{:04}-{:02}-{:02}", day.year(), day.month(), day.day()))
                            .background(
                                move |read: &mut ReadCx<'_>| {
                                    if picked(read) { ColorToken::AccentSubtle } else { ColorToken::ControlSurface }
                                },
                            )
                            .child(text(day.day().to_string()).select_none())
                            .on_tap(move |write| {
                                let current = write.get(selected);
                                let on = !mode.contains(&current, day);
                                write.set(selected, mode.edit(&current, day, on));
                            })
                    }))
                }))
            },
        ))
}

fn month_button(month: Signal<CalendarDay>, disabled: ReadSignal<bool>, offset: i32, label: &'static str, symbol: &'static str) -> El {
    hstack().padding(6.0).semantic_role(SemanticRole::Button).focusable().label(label).disabled(disabled).child(text(symbol)).on_tap(
        move |write| {
            if let Some(next) = write.get(month).offset_month(offset) {
                write.set(month, next);
            }
        },
    )
}
