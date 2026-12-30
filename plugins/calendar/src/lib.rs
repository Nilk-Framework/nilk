//! Add events to the user's calendar, in the system's own editor.
//!
//! ```ignore
//! use nilk::prelude::*;
//! use nilk_calendar::Event;
//!
//! let day = Date::new(2027, 1, 15);
//! let event = Event::new("Dentist", (day, Time::new(9, 30)), (day, Time::new(10, 0)))
//!     .location("12 Allen Ave");
//! nilk_calendar::open_editor(event).await?;
//! ```
//!
//! **Android**: the calendar app, through `Intent.ACTION_INSERT`. It needs
//! no permission.
//! **iOS**: an `EKEventEditViewController`. iOS 17 and later need no
//! permission. iOS 15 and 16 ask for calendar access first, with the text
//! of `NSCalendarsUsageDescription`: the plugin sets a general one, and
//! `[ios] info` in `Nilk.toml` replaces it.

use nilk::plugin::{Call, Channel};
use nilk::{Date, Time};
use serde::{Deserialize, Serialize};

const CHANNEL: Channel = Channel::new("nilk.calendar");

/// The error code of [`open_editor`] on an Android device without a
/// calendar app.
pub const NO_CALENDAR_APP: &str = "no_calendar_app";

/// The error code of [`open_editor`] when the user doesn't let the app use
/// the calendar (iOS 15 and 16).
pub const PERMISSION_DENIED: &str = "permission_denied";

/// The error code of [`open_editor`] when the device doesn't know the
/// event's [`time_zone`](Event::time_zone).
pub const UNKNOWN_TIME_ZONE: &str = "unknown_time_zone";

/// A calendar event.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Event {
    title: String,
    start: Moment,
    end: Moment,
    all_day: bool,
    location: Option<String>,
    notes: Option<String>,
    time_zone: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
struct Moment {
    date: Date,
    time: Time,
}

impl Event {
    /// An event from `start` to `end`, in the device's time zone unless
    /// [`time_zone`](Self::time_zone) names another. An `end` before
    /// `start` is moved to `start`.
    pub fn new(title: impl Into<String>, start: (Date, Time), end: (Date, Time)) -> Self {
        let [start, end] = [start, end].map(|(date, time)| Moment { date, time });
        Event {
            title: title.into(),
            start,
            end: end.max(start),
            all_day: false,
            location: None,
            notes: None,
            time_zone: None,
        }
    }

    /// An event that takes whole days, from `first` to `last`, both
    /// included. The days are the same in every time zone.
    pub fn all_day(title: impl Into<String>, first: Date, last: Date) -> Self {
        Event {
            all_day: true,
            ..Event::new(title, (first, Time::MIDNIGHT), (last, Time::MIDNIGHT))
        }
    }

    /// Where it takes place.
    pub fn location(mut self, location: impl Into<String>) -> Self {
        self.location = Some(location.into());
        self
    }

    /// Notes shown with the event.
    pub fn notes(mut self, notes: impl Into<String>) -> Self {
        self.notes = Some(notes.into());
        self
    }

    /// The time zone of the start and end, as an IANA name like
    /// `"Africa/Lagos"`. Ignored for all-day events.
    pub fn time_zone(mut self, name: impl Into<String>) -> Self {
        self.time_zone = Some(name.into());
        self
    }
}

/// How the user left the editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EditorResult {
    /// The event was saved.
    Saved,
    /// The user cancelled (iOS).
    Cancelled,
    /// The user is back, and the calendar app didn't say whether the event
    /// was saved. This is the usual answer on Android.
    Unknown,
}

/// Opens the system's event editor filled in with `event`, for the user to
/// change, save or cancel. Answers when they leave it. One editor shows at
/// a time: a second call fails with the code `busy`.
pub fn open_editor(event: Event) -> Call<EditorResult> {
    CHANNEL.call("open_editor", &event)
}
