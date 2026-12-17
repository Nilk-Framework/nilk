//! `DatePicker`: the platform's date and time picker, inline in a layout.

use std::fmt;

use crate::backend::{EventKind, NodeKind, PropValue};
use crate::datetime::{Date, Time};
use crate::layout::LayoutKind;
use crate::layout_widgets::element_widget;
use crate::widget::{Event, IntoEventHandler, Measure, VElement, Widget, element, key_string};

/// What a [`DatePicker`] picks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DatePickerMode {
    /// A day.
    #[default]
    Date,
    /// A time of day.
    Time,
    /// A day and a time of day.
    DateAndTime,
}

/// How a [`DatePicker`] shows itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DatePickerDisplay {
    /// A small field showing the value; a tap opens the picker. iOS's
    /// compact style; on Android, a field that opens the platform's dialog.
    #[default]
    Compact,
    /// The whole picker in the layout: a calendar for dates and, for times,
    /// iOS's inline style or Android's clock face.
    Inline,
    /// Spinning wheels (Android's spinners).
    Wheels,
}

/// The platform's date and time picker, in the layout.
///
/// Controlled, like [`TextField`](crate::TextField): it shows `date` and
/// `time`, and what the user picks arrives in `on_date_changed` and
/// `on_time_changed`. Without a value it opens on today, or the current
/// time, and keeps what the user picks.
///
/// ```ignore
/// let day = use_signal(|| Date::new(2026, 12, 24));
/// ui! {
///     DatePicker(
///         date: day.get(),
///         min: Date::new(2026, 12, 1),
///         display: DatePickerDisplay::Inline,
///         on_date_changed: move |d| day.set(d),
///     )
/// }
/// ```
///
/// **Android**: the platform's `DatePicker` (calendar or spinners) and
/// `TimePicker` (clock face or spinners); `Compact` is a field that opens
/// `DatePickerDialog` / `TimePickerDialog`. **iOS**: `UIDatePicker`, in its
/// compact, inline and wheels styles.
pub struct DatePicker(VElement);

impl DatePicker {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        let mut e = element("DatePicker", Some(NodeKind::DatePicker), LayoutKind::Leaf);
        e.measure = Measure::Native;
        DatePicker(e)
    }

    /// What it picks: a day (the default), a time, or both.
    pub fn mode(mut self, mode: DatePickerMode) -> Self {
        self.0.set_prop("mode", PropValue::Int(mode as i64));
        self
    }

    /// How it shows itself: compact (the default), inline or wheels.
    pub fn display(mut self, display: DatePickerDisplay) -> Self {
        self.0.set_prop("display", PropValue::Int(display as i64));
        self
    }

    /// The day it shows.
    pub fn date(mut self, date: impl Into<Option<Date>>) -> Self {
        self.0
            .set_or_remove("date", date.into().map(|d| PropValue::Int(encode_date(d))));
        self
    }

    /// The time it shows.
    pub fn time(mut self, time: impl Into<Option<Time>>) -> Self {
        self.0
            .set_or_remove("time", time.into().map(|t| PropValue::Int(encode_time(t))));
        self
    }

    /// The earliest day that can be picked.
    pub fn min(mut self, date: impl Into<Option<Date>>) -> Self {
        self.0
            .set_or_remove("min", date.into().map(|d| PropValue::Int(encode_date(d))));
        self
    }

    /// The latest day that can be picked.
    pub fn max(mut self, date: impl Into<Option<Date>>) -> Self {
        self.0
            .set_or_remove("max", date.into().map(|d| PropValue::Int(encode_date(d))));
        self
    }

    /// `true` for a 24-hour clock, `false` for a 12-hour one; without it,
    /// the device's setting. On iOS this sets the picker's locale.
    pub fn hour24(mut self, hour24: bool) -> Self {
        self.0.set_prop("hour24", PropValue::Bool(hour24));
        self
    }

    /// Minutes in steps of `minutes`, which must divide 60; any other value
    /// means 1. iOS shows only those minutes; Android rounds what the user
    /// picks to the nearest step within the hour.
    pub fn minute_interval(mut self, minutes: u8) -> Self {
        let minutes = if minutes > 0 && 60 % minutes == 0 {
            minutes
        } else {
            1
        };
        self.0
            .set_prop("minute_interval", PropValue::Int(minutes.into()));
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.0.set_prop("enabled", PropValue::Bool(enabled));
        self
    }

    /// Called with the day when the user picks one.
    pub fn on_date_changed<M>(mut self, handler: impl IntoEventHandler<Date, M>) -> Self {
        self.0.on(
            EventKind::DateChange,
            handler.into_event_handler(),
            |e| match e {
                Event::DateChanged(d) => Some(*d),
                _ => None,
            },
        );
        self
    }

    /// Called with the time when the user picks one.
    pub fn on_time_changed<M>(mut self, handler: impl IntoEventHandler<Time, M>) -> Self {
        self.0.on(
            EventKind::TimeChange,
            handler.into_event_handler(),
            |e| match e {
                Event::TimeChanged(t) => Some(*t),
                _ => None,
            },
        );
        self
    }
}

element_widget!(DatePicker);

/// A date as the `date`, `min` and `max` props carry it: `yyyymmdd`.
#[doc(hidden)]
pub fn encode_date(d: Date) -> i64 {
    i64::from(d.year()) * 10_000 + i64::from(d.month()) * 100 + i64::from(d.day())
}

/// The inverse of [`encode_date`].
#[doc(hidden)]
pub fn decode_date(v: i64) -> Option<Date> {
    let year = i32::try_from(v / 10_000).ok()?;
    Date::try_new(year, (v / 100 % 100) as u8, (v % 100) as u8)
}

/// A time as the `time` prop carries it: minutes since midnight.
#[doc(hidden)]
pub fn encode_time(t: Time) -> i64 {
    i64::from(t.minutes_since_midnight())
}

/// The inverse of [`encode_time`].
#[doc(hidden)]
pub fn decode_time(v: i64) -> Option<Time> {
    let m = u16::try_from(v).ok()?;
    Time::try_new((m / 60).try_into().ok()?, (m % 60) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn props_round_trip() {
        for d in [Date::MIN, Date::new(2026, 12, 24), Date::MAX] {
            assert_eq!(decode_date(encode_date(d)), Some(d));
        }
        assert_eq!(encode_date(Date::new(2026, 12, 24)), 20_261_224);
        for t in [Time::MIDNIGHT, Time::new(9, 30), Time::new(23, 59)] {
            assert_eq!(decode_time(encode_time(t)), Some(t));
        }
        assert_eq!(decode_date(20_260_230), None);
        assert_eq!(decode_time(1440), None);
        assert_eq!(decode_time(-1), None);
    }
}
