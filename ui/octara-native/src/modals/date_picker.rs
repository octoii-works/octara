mod inline;

use std::rc::Rc;

use super::picker::{Picker, actions, picker_methods};
use crate::controls::common::{Change, Projection, control_props, controlled};
use crate::interaction::disabled_signal;
use crate::painted::{
    actions::{Emphasis, activate, button},
    field::editor as text_field,
};
use octara::model::surface::host::capabilities::HostControlMetrics;
use octara::native_controls::{DatePickerProps, NativeControlEvent};
use octara::prelude::*;
use octara_headless::locale::KitLocale;

pub use octara::DatePickerStyle;

const DAY: i64 = 86_400;

/// A date picker controlled by a Unix timestamp in seconds.
///
/// The rendered fallback displays and edits the date and time in UTC.
#[must_use]
pub struct DatePicker {
    picker: Picker,
    value: Binding<i64>,
    minimum: Option<i64>,
    maximum: Option<i64>,
    mode: DatePickerMode,
    style: DatePickerStyle,
    change: Option<Change>,
}

#[ui]
pub fn date_picker(value: impl Into<Binding<i64>>) -> DatePicker {
    DatePicker {
        picker: Picker::new("date-picker"),
        value: value.into(),
        minimum: None,
        maximum: None,
        mode: DatePickerMode::Date,
        style: DatePickerStyle::default(),
        change: None,
    }
}

picker_methods!(DatePicker);

impl DatePicker {
    /// Sets inclusive bounds in Unix seconds.
    pub fn bounds(mut self, minimum: Option<i64>, maximum: Option<i64>) -> Self {
        self.minimum = minimum;
        self.maximum = maximum;
        self
    }

    pub fn mode(mut self, mode: DatePickerMode) -> Self {
        self.mode = mode;
        self
    }

    /// Chooses an inline or modal presentation independently of the date and time fields.
    pub fn style(mut self, style: DatePickerStyle) -> Self {
        self.style = style;
        self
    }

    pub fn on_change(mut self, change: impl Fn(&mut WriteCx<'_>) + 'static) -> Self {
        self.change = Some(Rc::new(change));
        self
    }

    pub fn build(self, build: &mut BuildCx<'_>) -> El {
        let Self { mut picker, value, minimum, maximum, mode, style, change } = self;
        let valid_bounds = minimum.zip(maximum).is_none_or(|(min, max)| min <= max);
        if !valid_bounds {
            picker.disabled = Prop::Static(true);
        }
        let disabled = disabled_signal(build, picker.disabled);
        let value = controlled(build, value, disabled, change);
        let spec = DatePickerSpec { value: 0, minimum, maximum, mode };
        let label = label(KitLocale::get(build), mode);
        let picker = Picker { disabled: disabled.into_prop(), ..picker };
        if style == DatePickerStyle::Modal {
            return modal_picker(build, picker, value, spec);
        }

        let projection = Projection::new::<DatePickerProps>(build);
        let dimensions = move |metrics: HostControlMetrics| inline_size(metrics, style, mode);
        let native = move |read: &mut ReadCx<'_>| valid_bounds && projection.uses_native(read, dimensions);
        let display = move |read: &mut ReadCx<'_>| caption(read.get(value), mode);
        hstack().max_width(fraction(1.0)).child(keyed(native, move |build, &uses_native| {
            if uses_native {
                let visual = projection.overlay(
                    build,
                    dimensions,
                    native,
                    move |read| control_props(DatePickerProps { spec: with_value(spec, read.get(value)), style }, read.get(disabled)),
                    move |write, event| {
                        if let NativeControlEvent::DateChanged(timestamp) = event
                            && spec.accepts(*timestamp)
                        {
                            write.set(value, *timestamp);
                        }
                    },
                );
                return hstack()
                    .test_id(picker.id.clone())
                    .label(picker.label.as_deref().unwrap_or(label).to_owned())
                    .semantic_role(SemanticRole::Input)
                    .semantic_value(display)
                    .disabled(disabled)
                    .focusable()
                    .child(visual);
            }
            if style == DatePickerStyle::Compact {
                let picker = Picker { id: picker.id.clone(), label: picker.label.clone(), disabled: disabled.into_prop() };
                return modal_picker(build, picker, value, spec)
                    .style_with(move |read, style| crate::painted::field::chrome(style, projection.look(read)));
            }
            inline::build(build, style, inline::DateInput { value, disabled, spec }, &picker.id)
                .test_id(picker.id.clone())
                .label(picker.label.as_deref().unwrap_or(label).to_owned())
                .semantic_value(display)
                .disabled(disabled)
                .style_with(move |read, style| crate::painted::field::chrome(style, projection.look(read)))
                .max_width(fraction(1.0))
                .background(ColorToken::ControlSurface)
                .border(hairline())
                .border_color(ColorToken::ControlBorder)
        }))
    }
}

fn label(locale: KitLocale, mode: DatePickerMode) -> &'static str {
    match mode {
        DatePickerMode::Date => locale.date,
        DatePickerMode::Time => locale.time,
        DatePickerMode::DateAndTime => locale.date_and_time,
    }
}

fn with_value(spec: DatePickerSpec, value: i64) -> DatePickerSpec {
    let value = value.max(spec.minimum.unwrap_or(i64::MIN)).min(spec.maximum.unwrap_or(i64::MAX));
    DatePickerSpec { value, ..spec }
}

fn inline_size(metrics: HostControlMetrics, style: DatePickerStyle, mode: DatePickerMode) -> Size {
    let combined = mode == DatePickerMode::DateAndTime;
    match style {
        DatePickerStyle::Compact | DatePickerStyle::Modal => Size::new(if combined { 224.0 } else { 146.0 }, metrics.button_height),
        DatePickerStyle::Graphical if mode != DatePickerMode::Time => {
            Size::new(300.0, metrics.button_height * if combined { 10.0 } else { 9.0 })
        }
        DatePickerStyle::Graphical | DatePickerStyle::Wheel => Size::new(if combined { 322.0 } else { 174.0 }, metrics.button_height * 5.0),
        DatePickerStyle::Textual => Size::new(if combined { 272.0 } else { 146.0 }, metrics.text_field_height),
    }
}

fn modal_picker(build: &mut BuildCx<'_>, picker: Picker, value: Binding<i64>, spec: DatePickerSpec) -> El {
    let mode = spec.mode;
    let display = move |read: &mut ReadCx<'_>| caption(read.get(value), mode);
    let trigger = picker.caption(label(KitLocale::get(build), mode), display, None).shadow(Shadows::None).semantic_value(display);
    picker.build(
        build,
        trigger,
        |capabilities| capabilities.native_date_picker,
        move |write, at| ModalRequest::DatePicker { spec: with_value(spec, write.get(value)), at },
        move |write, result| {
            if let ModalResult::DatePicker(Some(new)) = result
                && spec.accepts(new)
            {
                write.set_if_changed(value, new);
            }
        },
        move |build, id, state| {
            let spec = with_value(spec, build.sample(value));
            let days = spec.value.div_euclid(DAY);
            let seconds = spec.value.rem_euclid(DAY);
            let date = build.signal(format_date(days));
            let time = build.signal(format_time(seconds));
            let draft = build.memo(move |read| {
                let day = if mode == DatePickerMode::Time { days } else { read.with(date, |date| parse_date(date))? };
                let second = if mode == DatePickerMode::Date { seconds } else { read.with(time, |time| parse_time(time))? };
                join(day, second).filter(|&timestamp| spec.accepts(timestamp))
            });
            let locale = KitLocale::get(build);
            let date_editor = (mode != DatePickerMode::Time).then(|| {
                hstack()
                    .align(Align::Center)
                    .spacing(spacing_steps(1.0))
                    .child(day_step(id, "previous", locale.previous_day, "−", date, -1))
                    .child(
                        text_field(date.into())
                            .label(locale.date)
                            .test_id(format!("{id}-date"))
                            .placeholder("YYYY-MM-DD")
                            .autofocus()
                            .min_width(0)
                            .grow(1.0),
                    )
                    .child(day_step(id, "next", locale.next_day, "+", date, 1))
            });
            let time_editor = (mode != DatePickerMode::Date).then(|| {
                let field = text_field(time.into()).label(locale.time).test_id(format!("{id}-time")).placeholder("HH:MM:SS").fill_width();
                if mode == DatePickerMode::Time { field.autofocus() } else { field }
            });
            vstack().spacing(spacing_steps(2.0)).child(date_editor).child(time_editor).child(actions(
                build,
                id,
                state,
                move |read: &mut ReadCx<'_>| read.get(draft).is_none(),
                move |write| {
                    if let Some(new) = write.get(draft) {
                        write.set_if_changed(value, new);
                        state.set_open(write, false);
                    }
                },
            ))
        },
    )
}

impl IntoView for DatePicker {
    fn into_view(self) -> View {
        scoped(move |build| self.build(build))
    }
}

fn day_step(id: &str, part: &str, label: &str, glyph: &str, date: Signal<String>, step: i64) -> El {
    let next = move |read: &mut ReadCx<'_>| read.with(date, |date| parse_date(date)?.checked_add(step));
    let control = button(glyph.to_owned(), Emphasis::Secondary)
        .label(label.to_owned())
        .test_id(format!("{id}-{part}-day"))
        .disabled(move |read: &mut ReadCx<'_>| next(read).is_none());
    activate(control, move |write| {
        if let Some(days) = write.read(next) {
            write.set(date, format_date(days));
        }
    })
}

fn caption(value: i64, mode: DatePickerMode) -> String {
    let date = || format_date(value.div_euclid(DAY));
    let time = || format_time(value.rem_euclid(DAY));
    match mode {
        DatePickerMode::Date => date(),
        DatePickerMode::Time => time(),
        DatePickerMode::DateAndTime => format!("{} {}", date(), time()),
    }
}

fn format_time(seconds: i64) -> String {
    format!("{:02}:{:02}:{:02}", seconds / 3600, seconds / 60 % 60, seconds % 60)
}

fn parse_time(time: &str) -> Option<i64> {
    let (hour, rest) = time.trim().split_once(':')?;
    let (minute, second) = rest.split_once(':').unwrap_or((rest, "0"));
    let (hour, minute, second) = (hour.parse::<u8>().ok()?, minute.parse::<u8>().ok()?, second.parse::<u8>().ok()?);
    (hour < 24 && minute < 60 && second < 60).then(|| i64::from(hour) * 3600 + i64::from(minute) * 60 + i64::from(second))
}

fn join(day: i64, second: i64) -> Option<i64> {
    i64::try_from(i128::from(day) * i128::from(DAY) + i128::from(second)).ok()
}

// Convert on a March-based proleptic Gregorian calendar. Each 400-year era has 146097 days.
fn format_date(days: i64) -> String {
    let (year, month, day) = date_parts(days);
    if year < 0 { format!("-{:04}-{month:02}-{day:02}", -year) } else { format!("{year:04}-{month:02}-{day:02}") }
}

fn date_parts(days: i64) -> (i128, i128, i128) {
    let days = i128::from(days) + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days.rem_euclid(146_097);
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let mut year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_from_march = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_from_march + 2) / 5 + 1;
    let month = (month_from_march + 2) % 12 + 1;
    year += i128::from(month <= 2);
    (year, month, day)
}

fn parse_date(date: &str) -> Option<i64> {
    let (year_month, day) = date.trim().rsplit_once('-')?;
    let (year, month) = year_month.rsplit_once('-')?;
    let (mut year, month, day) = (i128::from(year.parse::<i64>().ok()?), month.parse::<i128>().ok()?, day.parse::<i128>().ok()?);
    let maximum = month_length(year, month)?;
    if !(1..=maximum).contains(&day) {
        return None;
    }
    year -= i128::from(month <= 2);
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    let month_from_march = (month + 9) % 12;
    let day_of_year = (153 * month_from_march + 2) / 5 + day - 1;
    i64::try_from(era * 146_097 + year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year - 719_468).ok()
}

fn month_length(year: i128, month: i128) -> Option<i128> {
    Some(match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => 28 + i128::from(year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utc_date_and_time_round_trip_the_timestamp_range() {
        assert_eq!(caption(-1, DatePickerMode::DateAndTime), "1969-12-31 23:59:59");
        assert_eq!(parse_date("1970-01-01"), Some(0));
        assert_eq!(parse_date("2024-02-29"), Some(19_782));
        for timestamp in [i64::MIN, -1, 0, 1_709_164_800, i64::MAX] {
            let days = parse_date(&format_date(timestamp.div_euclid(DAY))).unwrap();
            let seconds = parse_time(&format_time(timestamp.rem_euclid(DAY))).unwrap();
            assert_eq!(join(days, seconds), Some(timestamp));
        }
        assert_eq!(parse_date("1900-02-29"), None);
        assert_eq!(parse_date("2024-04-31"), None);
        assert_eq!(parse_time("24:00"), None);
    }
}
