//! Calendar dates and times of day, without time zones.
//!
//! [`Date`] and [`Time`] are what the date and time pickers give and take.
//! They are plain values: a day on the calendar and a time on the clock, in
//! whatever zone the app means. Time zones are left to the app; turn on the
//! `chrono` or `time` feature to convert to and from those crates.

use std::fmt;

use serde::{Deserialize, Serialize};

/// A day on the proleptic Gregorian calendar, from year 1 to 9999.
///
/// ```
/// use nilk_core::{Date, Weekday};
///
/// let d = Date::new(2026, 12, 31);
/// assert_eq!(d.add_days(1), Date::new(2027, 1, 1));
/// assert_eq!(d.weekday(), Weekday::Thursday);
/// assert_eq!(d.to_string(), "2026-12-31");
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "RawDate")]
pub struct Date {
    year: i32,
    month: u8,
    day: u8,
}

/// A time on the clock, to the minute: 00:00 to 23:59.
///
/// ```
/// use nilk_core::Time;
///
/// let t = Time::new(9, 30);
/// assert_eq!(t.to_string(), "09:30");
/// assert!(Time::try_new(24, 0).is_none());
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "RawTime")]
pub struct Time {
    hour: u8,
    minute: u8,
}

/// A day of the week.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Weekday {
    Monday,
    Tuesday,
    Wednesday,
    Thursday,
    Friday,
    Saturday,
    Sunday,
}

/// The first and last years a [`Date`] can hold.
const MIN_YEAR: i32 = 1;
const MAX_YEAR: i32 = 9999;

const fn is_leap(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

/// The number of days in `month` (1-12) of `year`.
pub const fn days_in_month(year: i32, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap(year) => 29,
        2 => 28,
        _ => 0,
    }
}

impl Date {
    /// The first day a `Date` can hold: 1 January of year 1.
    pub const MIN: Date = Date {
        year: MIN_YEAR,
        month: 1,
        day: 1,
    };
    /// The last day a `Date` can hold: 31 December 9999.
    pub const MAX: Date = Date {
        year: MAX_YEAR,
        month: 12,
        day: 31,
    };

    /// The date `year`-`month`-`day`, with `month` and `day` counted from 1.
    ///
    /// # Panics
    ///
    /// If there is no such day, or the year is outside 1 to 9999. Use
    /// [`Date::try_new`] for dates that come from outside the program.
    pub const fn new(year: i32, month: u8, day: u8) -> Date {
        match Date::try_new(year, month, day) {
            Some(d) => d,
            None => panic!("no such date"),
        }
    }

    /// The date `year`-`month`-`day`, or `None` if there is no such day or
    /// the year is outside 1 to 9999.
    pub const fn try_new(year: i32, month: u8, day: u8) -> Option<Date> {
        if year < MIN_YEAR || year > MAX_YEAR || month < 1 || month > 12 {
            return None;
        }
        if day < 1 || day > days_in_month(year, month) {
            return None;
        }
        Some(Date { year, month, day })
    }

    pub const fn year(self) -> i32 {
        self.year
    }

    /// The month, from 1 (January) to 12.
    pub const fn month(self) -> u8 {
        self.month
    }

    /// The day of the month, from 1.
    pub const fn day(self) -> u8 {
        self.day
    }

    /// The date `days` days later (or earlier, if negative), held between
    /// [`Date::MIN`] and [`Date::MAX`].
    pub fn add_days(self, days: i64) -> Date {
        let n = self.days_since_epoch().saturating_add(days);
        Date::from_days_since_epoch(
            n.clamp(Date::MIN.days_since_epoch(), Date::MAX.days_since_epoch()),
        )
    }

    /// The number of days from `self` to `other`: positive if `other` is
    /// later.
    pub fn days_until(self, other: Date) -> i64 {
        other.days_since_epoch() - self.days_since_epoch()
    }

    pub fn weekday(self) -> Weekday {
        // 1970-01-01 was a Thursday.
        match (self.days_since_epoch() + 3).rem_euclid(7) {
            0 => Weekday::Monday,
            1 => Weekday::Tuesday,
            2 => Weekday::Wednesday,
            3 => Weekday::Thursday,
            4 => Weekday::Friday,
            5 => Weekday::Saturday,
            _ => Weekday::Sunday,
        }
    }

    /// Days since 1970-01-01 (Howard Hinnant's `days_from_civil`).
    fn days_since_epoch(self) -> i64 {
        let y = i64::from(self.year) - i64::from(self.month <= 2);
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let m = i64::from(self.month);
        let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(self.day) - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe - 719_468
    }

    /// The inverse of [`days_since_epoch`](Self::days_since_epoch), for days
    /// within [`Date::MIN`] and [`Date::MAX`].
    fn from_days_since_epoch(n: i64) -> Date {
        let z = n + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = (doy - (153 * mp + 2) / 5 + 1) as u8;
        let month = (if mp < 10 { mp + 3 } else { mp - 9 }) as u8;
        let year = (yoe + era * 400 + i64::from(month <= 2)) as i32;
        Date { year, month, day }
    }
}

impl Time {
    /// Midnight, 00:00.
    pub const MIDNIGHT: Time = Time { hour: 0, minute: 0 };

    /// The time `hour`:`minute`, on a 24-hour clock.
    ///
    /// # Panics
    ///
    /// If `hour` is over 23 or `minute` over 59. Use [`Time::try_new`] for
    /// times that come from outside the program.
    pub const fn new(hour: u8, minute: u8) -> Time {
        match Time::try_new(hour, minute) {
            Some(t) => t,
            None => panic!("no such time"),
        }
    }

    /// The time `hour`:`minute`, or `None` if `hour` is over 23 or
    /// `minute` over 59.
    pub const fn try_new(hour: u8, minute: u8) -> Option<Time> {
        if hour > 23 || minute > 59 {
            return None;
        }
        Some(Time { hour, minute })
    }

    /// The hour, from 0 to 23.
    pub const fn hour(self) -> u8 {
        self.hour
    }

    /// The minute, from 0 to 59.
    pub const fn minute(self) -> u8 {
        self.minute
    }

    /// Minutes since midnight, from 0 to 1439.
    pub const fn minutes_since_midnight(self) -> u16 {
        self.hour as u16 * 60 + self.minute as u16
    }
}

/// `2026-12-31`.
impl fmt::Display for Date {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

/// `09:30`.
impl fmt::Display for Time {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:02}:{:02}", self.hour, self.minute)
    }
}

/// How dates and times cross to the native side: as maps, checked on the
/// way in.
#[derive(Deserialize)]
struct RawDate {
    year: i32,
    month: u8,
    day: u8,
}

#[derive(Deserialize)]
struct RawTime {
    hour: u8,
    minute: u8,
}

impl TryFrom<RawDate> for Date {
    type Error = String;
    fn try_from(r: RawDate) -> Result<Date, String> {
        Date::try_new(r.year, r.month, r.day)
            .ok_or_else(|| format!("no such date: {}-{}-{}", r.year, r.month, r.day))
    }
}

impl TryFrom<RawTime> for Time {
    type Error = String;
    fn try_from(r: RawTime) -> Result<Time, String> {
        Time::try_new(r.hour, r.minute)
            .ok_or_else(|| format!("no such time: {}:{}", r.hour, r.minute))
    }
}

/// The error when a date from another crate is outside years 1 to 9999.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DateOutOfRange;

impl fmt::Display for DateOutOfRange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("date is outside years 1 to 9999")
    }
}

impl std::error::Error for DateOutOfRange {}

#[cfg(feature = "chrono")]
mod chrono_impls {
    use super::{Date, DateOutOfRange, Time};
    use chrono::{Datelike, NaiveDate, NaiveTime, Timelike};

    impl From<Date> for NaiveDate {
        fn from(d: Date) -> NaiveDate {
            NaiveDate::from_ymd_opt(d.year, d.month.into(), d.day.into())
                .expect("in chrono's range")
        }
    }

    impl TryFrom<NaiveDate> for Date {
        type Error = DateOutOfRange;
        fn try_from(d: NaiveDate) -> Result<Date, DateOutOfRange> {
            Date::try_new(d.year(), d.month() as u8, d.day() as u8).ok_or(DateOutOfRange)
        }
    }

    impl From<Time> for NaiveTime {
        fn from(t: Time) -> NaiveTime {
            NaiveTime::from_hms_opt(t.hour.into(), t.minute.into(), 0).expect("a valid time")
        }
    }

    /// Drops the seconds.
    impl From<NaiveTime> for Time {
        fn from(t: NaiveTime) -> Time {
            Time::new(t.hour() as u8, t.minute() as u8)
        }
    }
}

#[cfg(feature = "time")]
mod time_impls {
    use super::{Date, DateOutOfRange, Time};

    impl From<Date> for time::Date {
        fn from(d: Date) -> time::Date {
            let month = time::Month::try_from(d.month).expect("a valid month");
            time::Date::from_calendar_date(d.year, month, d.day).expect("in time's range")
        }
    }

    impl TryFrom<time::Date> for Date {
        type Error = DateOutOfRange;
        fn try_from(d: time::Date) -> Result<Date, DateOutOfRange> {
            Date::try_new(d.year(), d.month() as u8, d.day()).ok_or(DateOutOfRange)
        }
    }

    impl From<Time> for time::Time {
        fn from(t: Time) -> time::Time {
            time::Time::from_hms(t.hour, t.minute, 0).expect("a valid time")
        }
    }

    /// Drops the seconds.
    impl From<time::Time> for Time {
        fn from(t: time::Time) -> Time {
            Time::new(t.hour(), t.minute())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_round_trip_across_the_whole_range() {
        let mut d = Date::MIN;
        let mut n = d.days_since_epoch();
        while d < Date::MAX {
            let next = d.add_days(1);
            assert_eq!(next.days_since_epoch(), n + 1, "after {d}");
            assert_eq!(Date::from_days_since_epoch(n + 1), next);
            assert!(next > d);
            d = next;
            n += 1;
        }
        assert_eq!(d, Date::MAX);
    }

    #[test]
    fn epoch_and_known_days() {
        assert_eq!(Date::new(1970, 1, 1).days_since_epoch(), 0);
        assert_eq!(Date::new(2000, 3, 1).days_since_epoch(), 11_017);
        assert_eq!(Date::new(2024, 2, 28).add_days(1), Date::new(2024, 2, 29));
        assert_eq!(Date::new(2023, 2, 28).add_days(1), Date::new(2023, 3, 1));
        assert_eq!(Date::new(2026, 1, 1).add_days(-1), Date::new(2025, 12, 31));
        assert_eq!(Date::new(2026, 12, 16).weekday(), Weekday::Wednesday);
        assert_eq!(Date::new(1, 1, 1).weekday(), Weekday::Monday);
        assert_eq!(Date::new(2026, 1, 1).days_until(Date::new(2027, 1, 1)), 365);
    }

    #[test]
    fn add_days_holds_at_the_ends() {
        assert_eq!(Date::MAX.add_days(1), Date::MAX);
        assert_eq!(Date::MIN.add_days(-1), Date::MIN);
        assert_eq!(Date::MIN.add_days(i64::MAX), Date::MAX);
        assert_eq!(Date::MAX.add_days(i64::MIN), Date::MIN);
    }

    #[test]
    fn invalid_values_are_refused() {
        assert!(Date::try_new(2023, 2, 29).is_none());
        assert!(Date::try_new(2024, 2, 29).is_some());
        assert!(Date::try_new(1900, 2, 29).is_none());
        assert!(Date::try_new(2000, 2, 29).is_some());
        assert!(Date::try_new(2026, 13, 1).is_none());
        assert!(Date::try_new(2026, 4, 31).is_none());
        assert!(Date::try_new(0, 1, 1).is_none());
        assert!(Date::try_new(10_000, 1, 1).is_none());
        assert!(Time::try_new(23, 59).is_some());
        assert!(Time::try_new(23, 60).is_none());
    }

    #[test]
    fn crosses_as_checked_maps() {
        let d = Date::new(2026, 12, 16);
        let bytes = crate::plugin::encode(&d).unwrap();
        assert_eq!(crate::plugin::decode::<Date>(&bytes).unwrap(), d);
        #[derive(Serialize)]
        struct Bad {
            year: i32,
            month: u8,
            day: u8,
        }
        let bad = crate::plugin::encode(&Bad {
            year: 2026,
            month: 2,
            day: 30,
        })
        .unwrap();
        assert!(crate::plugin::decode::<Date>(&bad).is_err());
        let t = Time::new(9, 30);
        let bytes = crate::plugin::encode(&t).unwrap();
        assert_eq!(crate::plugin::decode::<Time>(&bytes).unwrap(), t);
    }

    #[cfg(feature = "chrono")]
    #[test]
    fn converts_with_chrono() {
        let d = Date::new(2026, 12, 16);
        let n: chrono::NaiveDate = d.into();
        assert_eq!(Date::try_from(n).unwrap(), d);
        let t: chrono::NaiveTime = Time::new(9, 30).into();
        assert_eq!(Time::from(t), Time::new(9, 30));
    }

    #[cfg(feature = "time")]
    #[test]
    fn converts_with_time() {
        let d = Date::new(2026, 12, 16);
        let n: time::Date = d.into();
        assert_eq!(Date::try_from(n).unwrap(), d);
        let t: time::Time = Time::new(9, 30).into();
        assert_eq!(Time::from(t), Time::new(9, 30));
    }
}
