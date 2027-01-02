//! nilk-calendar against a mock native side.

use nilk::prelude::*;
use nilk_calendar::{EditorResult, Event};
use nilk_test::{MockPlatform, TestApp};
use serde::Deserialize;

/// What the native side gets.
#[derive(Deserialize, Debug, PartialEq)]
struct Sent {
    title: String,
    start: Moment,
    end: Moment,
    all_day: bool,
    location: Option<String>,
    notes: Option<String>,
    time_zone: Option<String>,
}

#[derive(Deserialize, Debug, PartialEq)]
struct Moment {
    date: Date,
    time: Time,
}

fn at((date, time): (Date, Time)) -> Moment {
    Moment { date, time }
}

/// Opens the editor on `event` with a native side that answers `answer`.
fn open(event: Event, answer: &'static str) -> (Sent, EditorResult) {
    let native = MockPlatform::install();
    native.on("nilk.calendar", "open_editor", move |_: Sent| Ok(answer));
    let result = Signal::new(None);
    let mut app = TestApp::with(move || {
        let event = event.clone();
        use_hook(|| {
            spawn_then(nilk_calendar::open_editor(event), move |r| {
                result.set(Some(r))
            })
        });
        ui! { Text("x") }
    });
    app.settle();
    let sent = native
        .args::<Sent>("nilk.calendar", "open_editor")
        .remove(0);
    (sent, result.get().expect("answered").unwrap())
}

#[test]
fn sends_the_whole_event() {
    let start = (Date::new(2026, 12, 31), Time::new(23, 30));
    let end = (Date::new(2027, 1, 1), Time::new(0, 15));
    let (sent, result) = open(
        Event::new("Fireworks", start, end)
            .location("Lagos")
            .notes("Bring a coat")
            .time_zone("Africa/Lagos"),
        "saved",
    );
    assert_eq!(
        sent,
        Sent {
            title: "Fireworks".into(),
            start: at(start),
            end: at(end),
            all_day: false,
            location: Some("Lagos".into()),
            notes: Some("Bring a coat".into()),
            time_zone: Some("Africa/Lagos".into()),
        }
    );
    assert_eq!(result, EditorResult::Saved);
}

#[test]
fn an_all_day_event_sends_its_first_and_last_day() {
    let (first, last) = (Date::new(2027, 3, 1), Date::new(2027, 3, 3));
    let (sent, result) = open(Event::all_day("Trip", first, last), "cancelled");
    assert!(sent.all_day);
    assert_eq!((sent.start.date, sent.end.date), (first, last));
    assert_eq!(result, EditorResult::Cancelled);
}

#[test]
fn an_end_before_the_start_is_moved_to_it() {
    let start = (Date::new(2027, 1, 15), Time::new(23, 0));
    let end = (Date::new(2027, 1, 15), Time::new(0, 30));
    let (sent, result) = open(Event::new("Late", start, end), "unknown");
    assert_eq!(sent.end, at(start));
    assert_eq!(result, EditorResult::Unknown);
}
