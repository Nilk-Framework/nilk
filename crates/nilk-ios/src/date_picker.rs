//! `DatePicker` on iOS: a `UIDatePicker`.

use nilk_core::{Date, PropValue, Time, decode_date, decode_time};
use objc2::rc::Retained;
use objc2_foundation::{NSCalendar, NSCalendarUnit, NSDate, NSDateComponents, NSLocale, NSString};
use objc2_ui_kit::{UIDatePicker, UIDatePickerMode, UIDatePickerStyle};

/// Applies prop `name`. Returns `false` if the picker has no such prop.
///
/// A `UIDatePicker` holds one `NSDate`: `date` sets its day and `time` its
/// time of day, each keeping the other part as the picker shows it (what
/// the user picked, which Rust doesn't send back).
pub(crate) fn set_prop(picker: &UIDatePicker, name: &str, value: &PropValue) -> bool {
    let int = match value {
        PropValue::Int(i) => Some(*i),
        _ => None,
    };
    let calendar = NSCalendar::currentCalendar();
    match name {
        "mode" => picker.setDatePickerMode(match int {
            Some(1) => UIDatePickerMode::Time,
            Some(2) => UIDatePickerMode::DateAndTime,
            _ => UIDatePickerMode::Date,
        }),
        "display" => picker.setPreferredDatePickerStyle(match int {
            Some(1) => UIDatePickerStyle::Inline,
            Some(2) => UIDatePickerStyle::Wheels,
            _ => UIDatePickerStyle::Compact,
        }),
        "date" | "time" => {
            let parts = NSCalendarUnit::Year
                | NSCalendarUnit::Month
                | NSCalendarUnit::Day
                | NSCalendarUnit::Hour
                | NSCalendarUnit::Minute;
            let c = calendar.components_fromDate(parts, &picker.date());
            if name == "date" {
                let Some(d) = int.and_then(decode_date) else {
                    return true;
                };
                c.setYear(d.year() as isize);
                c.setMonth(d.month().into());
                c.setDay(d.day().into());
            } else {
                let Some(t) = int.and_then(decode_time) else {
                    return true;
                };
                c.setHour(t.hour().into());
                c.setMinute(t.minute().into());
            }
            if let Some(date) = calendar.dateFromComponents(&c) {
                picker.setDate_animated(&date, false);
            }
        }
        "min" => picker.setMinimumDate(
            int.and_then(decode_date)
                .and_then(|d| day(&calendar, d, false))
                .as_deref(),
        ),
        "max" => picker.setMaximumDate(
            int.and_then(decode_date)
                .and_then(|d| day(&calendar, d, true))
                .as_deref(),
        ),
        "minute_interval" => picker.setMinuteInterval(int.unwrap_or(1) as isize),
        // A picker's clock follows its locale.
        "hour24" => {
            let locale = match value {
                PropValue::Bool(true) => Some(NSLocale::localeWithLocaleIdentifier(
                    &NSString::from_str("en_GB"),
                )),
                PropValue::Bool(false) => Some(NSLocale::localeWithLocaleIdentifier(
                    &NSString::from_str("en_US"),
                )),
                _ => None,
            };
            picker.setLocale(locale.as_deref());
        }
        "enabled" => picker.setEnabled(!matches!(value, PropValue::Bool(false))),
        _ => return false,
    }
    true
}

/// The start (or the last minute) of day `d`, here.
fn day(calendar: &NSCalendar, d: Date, end: bool) -> Option<Retained<NSDate>> {
    let c = NSDateComponents::new();
    c.setYear(d.year() as isize);
    c.setMonth(d.month().into());
    c.setDay(d.day().into());
    if end {
        c.setHour(23);
        c.setMinute(59);
    }
    calendar.dateFromComponents(&c)
}

/// The day and the time `picker` shows, in the device's calendar.
pub(crate) fn read(picker: &UIDatePicker) -> (Option<Date>, Option<Time>) {
    let calendar = NSCalendar::currentCalendar();
    let parts = NSCalendarUnit::Year
        | NSCalendarUnit::Month
        | NSCalendarUnit::Day
        | NSCalendarUnit::Hour
        | NSCalendarUnit::Minute;
    let c = calendar.components_fromDate(parts, &picker.date());
    let date = i32::try_from(c.year())
        .ok()
        .and_then(|y| Date::try_new(y, c.month() as u8, c.day() as u8));
    let time = Time::try_new(c.hour() as u8, c.minute() as u8);
    let mode = picker.datePickerMode();
    (
        (mode != UIDatePickerMode::Time).then_some(date).flatten(),
        (mode != UIDatePickerMode::Date).then_some(time).flatten(),
    )
}
