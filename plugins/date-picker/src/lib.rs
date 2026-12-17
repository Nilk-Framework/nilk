//! Native date and time pickers: the platform's dialogs on Android, and a
//! `UIDatePicker` in a sheet on iOS.
//!
//! ```ignore
//! use nilk::prelude::*;
//! use nilk_date_picker::{DatePickerOptions, TimePickerOptions};
//!
//! let today = nilk_date_picker::today().await?;
//! // None if the user cancels.
//! let day: Option<Date> = nilk_date_picker::pick_date(
//!     DatePickerOptions::new()
//!         .initial(today)
//!         .min(today)
//!         .max(today.add_days(90)),
//! )
//! .await?;
//! let at: Option<Time> = nilk_date_picker::pick_time(
//!     TimePickerOptions::new().initial(Time::new(9, 30)).minute_interval(15),
//! )
//! .await?;
//! ```
//!
//! [`Date`] and [`Time`] are plain calendar and clock values from
//! `nilk`; time zones are the app's to apply. The pickers follow the
//! device's locale: its language, its first day of the week, and its 12- or
//! 24-hour clock unless [`TimePickerOptions::hour24`] says otherwise.
//!
//! **Android**: `DatePickerDialog` and `TimePickerDialog` from the
//! platform, in the app's theme. Material's pickers need AndroidX and a
//! `FragmentActivity`, which Nilk doesn't use.
//! **iOS**: a `UIDatePicker` in a half-height sheet with Cancel and Done,
//! as a calendar for dates and wheels for times.

use nilk::plugin::{Call, Channel};
use nilk::{Date, Time};
use serde::Serialize;

const CHANNEL: Channel = Channel::new("nilk.date_picker");

/// What [`pick_date`] shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct DatePickerOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    initial: Option<Date>,
    #[serde(skip_serializing_if = "Option::is_none")]
    min: Option<Date>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max: Option<Date>,
}

impl DatePickerOptions {
    /// Opens on today, with no bounds.
    pub fn new() -> Self {
        Self::default()
    }

    /// The day the picker opens on. Without one, it opens on today (held
    /// within `min` and `max`).
    pub fn initial(mut self, date: Date) -> Self {
        self.initial = Some(date);
        self
    }

    /// The earliest day that can be picked.
    pub fn min(mut self, date: Date) -> Self {
        self.min = Some(date);
        self
    }

    /// The latest day that can be picked.
    pub fn max(mut self, date: Date) -> Self {
        self.max = Some(date);
        self
    }
}

/// What [`pick_time`] shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct TimePickerOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    initial: Option<Time>,
    #[serde(skip_serializing_if = "Option::is_none")]
    hour24: Option<bool>,
    minute_interval: u8,
}

impl Default for TimePickerOptions {
    fn default() -> Self {
        TimePickerOptions {
            initial: None,
            hour24: None,
            minute_interval: 1,
        }
    }
}

impl TimePickerOptions {
    /// Opens on the current time, on the device's clock, a minute at a time.
    pub fn new() -> Self {
        Self::default()
    }

    /// The time the picker opens on. Without one, it opens on the current
    /// time.
    pub fn initial(mut self, time: Time) -> Self {
        self.initial = Some(time);
        self
    }

    /// `true` for a 24-hour clock, `false` for a 12-hour one with AM and PM.
    /// Without it the picker follows the device's setting. On iOS this sets
    /// the picker's locale, which also decides how AM and PM are written.
    pub fn hour24(mut self, hour24: bool) -> Self {
        self.hour24 = Some(hour24);
        self
    }

    /// Minutes picked in steps of `minutes`, which must divide 60 (1, 2, 3,
    /// 4, 5, 6, 10, 12, 15, 20, 30); any other value means 1. iOS shows only
    /// those minutes; Android's dialog shows every minute and rounds the
    /// answer to the nearest step.
    pub fn minute_interval(mut self, minutes: u8) -> Self {
        self.minute_interval = if minutes > 0 && 60 % minutes == 0 {
            minutes
        } else {
            1
        };
        self
    }
}

/// Shows a date picker; answers the day picked, or `None` if cancelled.
///
/// A `min` after `max` is swapped with it, and an `initial` day outside
/// them is moved to the nearer one.
pub fn pick_date(mut options: DatePickerOptions) -> Call<Option<Date>> {
    if let (Some(min), Some(max)) = (options.min, options.max)
        && min > max
    {
        (options.min, options.max) = (Some(max), Some(min));
    }
    if let Some(initial) = options.initial {
        let low = options.min.unwrap_or(Date::MIN);
        let high = options.max.unwrap_or(Date::MAX);
        options.initial = Some(initial.clamp(low, high));
    }
    CHANNEL.call("pick_date", &options)
}

/// Shows a time picker; answers the time picked, or `None` if cancelled.
pub fn pick_time(options: TimePickerOptions) -> Call<Option<Time>> {
    CHANNEL.call("pick_time", &options)
}

/// Today's date on the device, in its time zone.
pub fn today() -> Call<Date> {
    CHANNEL.call("today", &())
}

/// The time on the device's clock now, in its time zone.
pub fn now() -> Call<Time> {
    CHANNEL.call("now", &())
}
