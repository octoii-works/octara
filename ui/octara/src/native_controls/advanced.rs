use super::ControlProps;
use octara_macros::NativeProps;

/// A joined group of single-selection actions.
#[derive(Clone, Debug, PartialEq, NativeProps)]
pub struct ControlGroupProps {
    pub labels: Vec<String>,
    pub selected: Option<usize>,
}

impl ControlProps for ControlGroupProps {
    const KIND: &'static str = "octara.native.control_group";
}

/// A bounded, read-only measurement shown by a native gauge.
#[derive(Clone, Debug, PartialEq, NativeProps)]
pub struct GaugeProps {
    pub fraction: f32,
}

impl ControlProps for GaugeProps {
    const KIND: &'static str = "octara.native.gauge";
}

/// A single-column picker with an optional selected row.
#[derive(Clone, Debug, PartialEq, NativeProps)]
pub struct PickerViewProps {
    pub labels: Vec<String>,
    pub selected: Option<usize>,
}

impl ControlProps for PickerViewProps {
    const KIND: &'static str = "octara.native.picker_view";
}

/// A Gregorian civil date, independent of timezone or the time of day.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CalendarDay {
    year: i32,
    month: u8,
    day: u8,
}

impl std::fmt::Display for CalendarDay {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

impl CalendarDay {
    pub const fn new(year: i32, month: u8, day: u8) -> Option<Self> {
        if year < 1 || year > 9999 || month < 1 || month > 12 || day < 1 || day > Self::length(year, month) {
            None
        } else {
            Some(Self { year, month, day })
        }
    }

    pub const fn year(self) -> i32 {
        self.year
    }
    pub const fn month(self) -> u8 {
        self.month
    }
    pub const fn day(self) -> u8 {
        self.day
    }

    pub const fn with_day(self, day: u8) -> Option<Self> {
        Self::new(self.year, self.month, day)
    }

    pub const fn days_in_month(self) -> u8 {
        Self::length(self.year, self.month)
    }

    pub const fn start_of_month(self) -> Self {
        Self { day: 1, ..self }
    }

    pub fn offset_month(self, offset: i32) -> Option<Self> {
        let month = (self.year * 12 + i32::from(self.month) - 1).checked_add(offset)?;
        Self::new(month.div_euclid(12), (month.rem_euclid(12) + 1) as u8, 1)
    }

    /// Day of the week with Monday at index zero.
    pub const fn weekday(self) -> usize {
        let previous_year = self.year - 1;
        let days = previous_year * 365 + previous_year / 4 - previous_year / 100 + previous_year / 400;
        let mut month = 1;
        let mut elapsed = days + self.day as i32 - 1;
        while month < self.month {
            elapsed += Self::length(self.year, month) as i32;
            month += 1;
        }
        (elapsed % 7) as usize
    }

    const fn length(year: i32, month: u8) -> u8 {
        match month {
            2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
            2 => 28,
            4 | 6 | 9 | 11 => 30,
            _ => 31,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CalendarSelectionMode {
    #[default]
    Single,
    Multiple,
    /// The first selection is an anchor. The second completes an inclusive range.
    Range,
}

impl CalendarSelectionMode {
    pub fn contains(self, selected: &[CalendarDay], day: CalendarDay) -> bool {
        match (self, selected) {
            (Self::Range, [start, end, ..]) => (*start.min(end)..=*start.max(end)).contains(&day),
            (Self::Single, selected) => selected.first() == Some(&day),
            (_, selected) => selected.contains(&day),
        }
    }

    pub fn edit(self, selected: &[CalendarDay], day: CalendarDay, on: bool) -> Vec<CalendarDay> {
        match self {
            Self::Range => match selected {
                [start] if *start != day => vec![(*start).min(day), (*start).max(day)],
                _ => vec![day],
            },
            Self::Single => {
                if on {
                    vec![day]
                } else {
                    Vec::new()
                }
            }
            Self::Multiple => {
                let mut next: Vec<_> = selected.iter().copied().filter(|current| *current != day).collect();
                next.extend(on.then_some(day));
                next.sort_unstable();
                next.dedup();
                next
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, NativeProps)]
pub struct CalendarViewProps {
    pub month: CalendarDay,
    pub selected: Vec<CalendarDay>,
    pub mode: CalendarSelectionMode,
}

impl ControlProps for CalendarViewProps {
    const KIND: &'static str = "octara.native.calendar_view";
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalendarEvent {
    Select { day: CalendarDay, on: bool },
    Month(CalendarDay),
}

#[derive(Clone, Debug, PartialEq, NativeProps)]
pub struct NativeTooltipProps {
    pub text: String,
}

impl ControlProps for NativeTooltipProps {
    const KIND: &'static str = "octara.native.tooltip";
}

#[derive(Clone, Debug, PartialEq, NativeProps)]
pub struct TabAccessoryProps {
    pub title: String,
    pub actionable: bool,
}

impl ControlProps for TabAccessoryProps {
    const KIND: &'static str = "octara.native.tab_accessory";
}

#[derive(Clone, Debug, PartialEq, NativeProps)]
pub struct TitlebarAccessoryProps {
    pub title: String,
    pub actionable: bool,
}

impl ControlProps for TitlebarAccessoryProps {
    const KIND: &'static str = "octara.native.titlebar_accessory";
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gregorian_months_and_range_selection_are_stable() {
        assert!(CalendarDay::new(2100, 2, 29).is_none());
        let leap = CalendarDay::new(2024, 2, 29).unwrap();
        assert_eq!(leap.weekday(), 3);
        let next = leap.offset_month(1).unwrap();
        assert_eq!(next.day(), 1);
        let mode = CalendarSelectionMode::Range;
        let earlier = leap.with_day(27).unwrap();
        assert_eq!(mode.edit(&[leap], earlier, true), [earlier, leap]);
        assert!(mode.contains(&[leap, earlier], leap.with_day(28).unwrap()));
    }
}
