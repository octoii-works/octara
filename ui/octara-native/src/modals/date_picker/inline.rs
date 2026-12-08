use octara::prelude::*;
use octara_headless::locale::KitLocale;

use super::{DAY, caption, date_parts, format_date, format_time, join, month_length, parse_date, parse_time, with_value};
use crate::painted::{
    actions::{Emphasis, activate, button},
    field::editor,
};

#[derive(Clone, Copy)]
pub(super) struct DateInput {
    pub value: Binding<i64>,
    pub disabled: ReadSignal<bool>,
    pub spec: DatePickerSpec,
}

impl DateInput {
    fn choose(self, write: &mut WriteCx<'_>, timestamp: Option<i64>) {
        if let Some(timestamp) = timestamp.filter(|&timestamp| self.spec.accepts(timestamp)) {
            write.set(self.value, timestamp);
        }
    }

    fn current(self, read: &mut ReadCx<'_>) -> i64 {
        with_value(self.spec, read.get(self.value)).value
    }
}

pub(super) fn build(build: &mut BuildCx<'_>, style: DatePickerStyle, input: DateInput, id: &str) -> El {
    match style {
        DatePickerStyle::Graphical if input.spec.mode != DatePickerMode::Time => {
            let time = (input.spec.mode == DatePickerMode::DateAndTime).then(|| wheel(build, input, DatePickerMode::Time, id));
            vstack().spacing(4.0).child(calendar(build, input, id)).child(time)
        }
        DatePickerStyle::Graphical | DatePickerStyle::Wheel => {
            let dates = (input.spec.mode != DatePickerMode::Time).then(|| wheel(build, input, DatePickerMode::Date, id));
            let times = (input.spec.mode != DatePickerMode::Date).then(|| wheel(build, input, DatePickerMode::Time, id));
            hstack().spacing(8.0).child(dates).child(times)
        }
        DatePickerStyle::Textual => textual(build, input, id),
        DatePickerStyle::Compact | DatePickerStyle::Modal => unreachable!("popup styles use the modal picker"),
    }
}

fn textual(build: &mut BuildCx<'_>, input: DateInput, id: &str) -> El {
    let current = build.read(|read| input.current(read));
    let date = build.signal(format_date(current.div_euclid(DAY)));
    let time = build.signal(format_time(current.rem_euclid(DAY)));
    let mode = input.spec.mode;
    build.watch(
        move |read| input.current(read),
        move |write, &timestamp, _| {
            write.set_if_changed(date, format_date(timestamp.div_euclid(DAY)));
            write.set_if_changed(time, format_time(timestamp.rem_euclid(DAY)));
        },
    );
    let edited = move |read: &mut ReadCx<'_>| {
        let timestamp = input.current(read);
        let day = if mode == DatePickerMode::Time { timestamp.div_euclid(DAY) } else { read.with(date, |date| parse_date(date))? };
        let second = if mode == DatePickerMode::Date { timestamp.rem_euclid(DAY) } else { read.with(time, |time| parse_time(time))? };
        join(day, second).filter(|&timestamp| input.spec.accepts(timestamp))
    };
    let apply = move |write: &mut WriteCx<'_>| {
        let timestamp = write.read(edited);
        input.choose(write, timestamp);
    };
    let locale = KitLocale::get(build);
    let date = (mode != DatePickerMode::Time).then(|| {
        editor(date.into())
            .min_width(0.0)
            .width(128.0)
            .label(locale.date)
            .placeholder("YYYY-MM-DD")
            .test_id(format!("{id}-date"))
            .submit_on_enter()
            .on_submit(apply)
    });
    let time = (mode != DatePickerMode::Date).then(|| {
        editor(time.into())
            .min_width(0.0)
            .width(92.0)
            .label(locale.time)
            .placeholder("HH:MM:SS")
            .test_id(format!("{id}-time"))
            .submit_on_enter()
            .on_submit(apply)
    });
    hstack().align(Align::Center).spacing(4.0).child(date).child(time).child(
        activate(button(locale.apply, Emphasis::Ghost).test_id(format!("{id}-apply")), apply)
            .disabled(move |read: &mut ReadCx<'_>| edited(read).is_none()),
    )
}

fn wheel(build: &BuildCx<'_>, input: DateInput, mode: DatePickerMode, id: &str) -> El {
    let locale = KitLocale::get(build);
    let (previous, next, part) = match mode {
        DatePickerMode::Date => (locale.previous_day, locale.next_day, "day"),
        _ => ("Previous minute", "Next minute", "minute"),
    };
    let step = |direction: i64, name, id: String| {
        let timestamp = move |read: &mut ReadCx<'_>| {
            let current = input.current(read);
            let next = match mode {
                DatePickerMode::Date => current.checked_add(direction * DAY),
                _ => join(current.div_euclid(DAY), (current.rem_euclid(DAY) + direction * 60).rem_euclid(DAY)),
            };
            next.filter(|&next| input.spec.accepts(next))
        };
        let title = move |read: &mut ReadCx<'_>| timestamp(read).map(|next| caption(next, mode)).unwrap_or_else(|| "—".into());
        activate(button(title, Emphasis::Ghost).label(name).test_id(id), move |write| {
            let next = write.read(timestamp);
            input.choose(write, next);
        })
        .disabled(move |read: &mut ReadCx<'_>| read.get(input.disabled) || timestamp(read).is_none())
    };
    vstack()
        .min_width(118.0)
        .align(Align::Stretch)
        .child(step(-1, previous, format!("{id}-previous-{part}")))
        .child(
            text(move |read: &mut ReadCx<'_>| caption(input.current(read), mode))
                .text_align(TextAlign::Center)
                .monospaced_digits(true)
                .padding(5.0)
                .background(ColorToken::Fill)
                .corner_radius(RadiusToken::Small),
        )
        .child(step(1, next, format!("{id}-next-{part}")))
}

fn calendar(build: &mut BuildCx<'_>, input: DateInput, id: &str) -> El {
    let first = build.read(|read| first_day(input.current(read).div_euclid(DAY)));
    let month = build.signal(first);
    build.watch(
        move |read| input.current(read).div_euclid(DAY),
        move |write, &day, _| {
            write.set_if_changed(month, first_day(day));
        },
    );
    let step = |next, glyph, name| {
        let destination = move |read: &mut ReadCx<'_>| {
            let first = read.get(month);
            let other = if next { first + days_in_month(first) } else { first_day(first - 1) };
            let last = other + days_in_month(other) - 1;
            let first_allowed = input.spec.minimum.unwrap_or(i64::MIN).div_euclid(DAY);
            let last_allowed = input.spec.maximum.unwrap_or(i64::MAX).div_euclid(DAY);
            (other <= last_allowed && last >= first_allowed).then_some(other)
        };
        activate(button(glyph, Emphasis::Ghost).label(name), move |write| {
            if let Some(other) = write.read(destination) {
                write.set(month, other);
            }
        })
        .disabled(move |read: &mut ReadCx<'_>| read.get(input.disabled) || destination(read).is_none())
    };
    let id = id.to_owned();
    vstack()
        .width(286.0)
        .max_width(fraction(1.0))
        .spacing(2.0)
        .child(
            hstack()
                .align(Align::Center)
                .distribute(Distribute::Between)
                .child(step(false, "‹", "Previous month"))
                .child(
                    text(move |read: &mut ReadCx<'_>| {
                        let (year, month, _) = date_parts(read.get(month));
                        format!("{year:04}-{month:02}")
                    })
                    .monospaced_digits(true),
                )
                .child(step(true, "›", "Next month")),
        )
        .child(hstack().children(["M", "T", "W", "T", "F", "S", "S"].map(|day| {
            text(day).grow(1.0).width(0.0).text_align(TextAlign::Center).font(Font::Caption).foreground(ColorToken::LabelSecondary)
        })))
        .child(keyed(
            move |read| read.get(month),
            move |_, &first| {
                let start = (first + 3).rem_euclid(7);
                let length = days_in_month(first);
                vstack().children((0..6).map(|week| {
                    hstack().children((0..7).map(|weekday| {
                        let offset = week * 7 + weekday - start;
                        if !(0..length).contains(&offset) {
                            return hstack().grow(1.0).width(0.0);
                        }
                        let day = first + offset;
                        let timestamp = move |read: &mut ReadCx<'_>| join(day, input.current(read).rem_euclid(DAY));
                        activate(
                            button((offset + 1).to_string(), Emphasis::Ghost).label(format_date(day)).test_id(format!("{id}-day-{day}")),
                            move |write| {
                                let next = write.read(timestamp);
                                input.choose(write, next);
                            },
                        )
                        .grow(1.0)
                        .width(0.0)
                        .min_width(0.0)
                        .padding(0.0)
                        .for_input_mode(InputMode::Touch, |style| style.min_width(0.0).padding(0.0))
                        .style_with(move |read, style| {
                            if input.current(read).div_euclid(DAY) == day {
                                style.background(ColorToken::Accent).foreground(ColorToken::OnAccent)
                            } else {
                                style
                            }
                        })
                        .disabled(move |read: &mut ReadCx<'_>| {
                            read.get(input.disabled) || timestamp(read).is_none_or(|next| !input.spec.accepts(next))
                        })
                    }))
                }))
            },
        ))
}

fn first_day(day: i64) -> i64 {
    let (_, _, offset) = date_parts(day);
    day - (offset - 1) as i64
}

fn days_in_month(day: i64) -> i64 {
    let (year, month, _) = date_parts(day);
    month_length(year, month).expect("valid calendar month") as i64
}
