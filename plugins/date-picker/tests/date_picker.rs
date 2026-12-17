//! nilk-date-picker against a mock native side.

use nilk::plugin::PluginError;
use nilk::prelude::*;
use nilk_date_picker::{DatePickerOptions, TimePickerOptions};
use nilk_test::{MockPlatform, TestApp};
use serde::Deserialize;

/// Runs `future` in a task of a test app and returns its output.
fn run<T: Send + 'static>(future: impl std::future::Future<Output = T> + Send + 'static) -> T {
    let out = std::rc::Rc::new(std::cell::RefCell::new(None));
    let o = out.clone();
    let future = std::cell::Cell::new(Some(future));
    let mut app = TestApp::with(move || {
        let o = o.clone();
        if let Some(f) = future.take() {
            use_hook(move || spawn_then(f, move |v| *o.borrow_mut() = Some(v)));
        }
        ui! { Text("x") }
    });
    app.settle();
    drop(app);
    out.borrow_mut().take().expect("the task finished")
}

/// What the native side gets for a date picker.
#[derive(Deserialize, Debug, PartialEq)]
struct SentDate {
    initial: Option<Date>,
    min: Option<Date>,
    max: Option<Date>,
}

/// What the native side gets for a time picker.
#[derive(Deserialize, Debug, PartialEq)]
struct SentTime {
    initial: Option<Time>,
    hour24: Option<bool>,
    minute_interval: u8,
}

#[test]
fn pick_date_sends_the_options_and_answers_the_day() {
    let native = MockPlatform::install();
    native.on("nilk.date_picker", "pick_date", |_: SentDate| {
        Ok(Some(Date::new(2027, 1, 15)))
    });
    let today = Date::new(2026, 12, 16);
    let picked = run(nilk_date_picker::pick_date(
        DatePickerOptions::new()
            .initial(today)
            .min(today)
            .max(today.add_days(90)),
    ))
    .unwrap();
    assert_eq!(picked, Some(Date::new(2027, 1, 15)));
    assert_eq!(
        native.args::<SentDate>("nilk.date_picker", "pick_date"),
        [SentDate {
            initial: Some(today),
            min: Some(today),
            max: Some(Date::new(2027, 3, 16)),
        }]
    );
}

#[test]
fn a_cancelled_picker_answers_none() {
    let native = MockPlatform::install();
    native.on("nilk.date_picker", "pick_date", |_: SentDate| {
        Ok(None::<Date>)
    });
    native.on("nilk.date_picker", "pick_time", |_: SentTime| {
        Ok(None::<Time>)
    });
    assert_eq!(
        run(nilk_date_picker::pick_date(DatePickerOptions::new())).unwrap(),
        None
    );
    assert_eq!(
        run(nilk_date_picker::pick_time(TimePickerOptions::new())).unwrap(),
        None
    );
    // No options means none are sent.
    assert_eq!(
        native.args::<SentDate>("nilk.date_picker", "pick_date"),
        [SentDate {
            initial: None,
            min: None,
            max: None
        }]
    );
}

#[test]
fn bounds_are_put_in_order_and_initial_held_within_them() {
    let native = MockPlatform::install();
    native.on("nilk.date_picker", "pick_date", |_: SentDate| {
        Ok(None::<Date>)
    });
    let (a, b) = (Date::new(2026, 1, 1), Date::new(2026, 6, 30));
    run(nilk_date_picker::pick_date(
        DatePickerOptions::new()
            .min(b)
            .max(a)
            .initial(Date::new(2027, 1, 1)),
    ))
    .unwrap();
    run(nilk_date_picker::pick_date(
        DatePickerOptions::new()
            .min(a)
            .initial(Date::new(2025, 5, 5)),
    ))
    .unwrap();
    assert_eq!(
        native.args::<SentDate>("nilk.date_picker", "pick_date"),
        [
            SentDate {
                initial: Some(b),
                min: Some(a),
                max: Some(b)
            },
            SentDate {
                initial: Some(a),
                min: Some(a),
                max: None
            },
        ]
    );
}

#[test]
fn pick_time_sends_the_options_and_answers_the_time() {
    let native = MockPlatform::install();
    native.on("nilk.date_picker", "pick_time", |_: SentTime| {
        Ok(Some(Time::new(14, 45)))
    });
    let picked = run(nilk_date_picker::pick_time(
        TimePickerOptions::new()
            .initial(Time::new(9, 30))
            .hour24(true)
            .minute_interval(15),
    ))
    .unwrap();
    assert_eq!(picked, Some(Time::new(14, 45)));
    assert_eq!(
        native.args::<SentTime>("nilk.date_picker", "pick_time"),
        [SentTime {
            initial: Some(Time::new(9, 30)),
            hour24: Some(true),
            minute_interval: 15,
        }]
    );
}

#[test]
fn a_minute_interval_that_does_not_divide_an_hour_means_one() {
    let native = MockPlatform::install();
    native.on("nilk.date_picker", "pick_time", |_: SentTime| {
        Ok(None::<Time>)
    });
    run(nilk_date_picker::pick_time(
        TimePickerOptions::new().minute_interval(7),
    ))
    .unwrap();
    run(nilk_date_picker::pick_time(
        TimePickerOptions::new().minute_interval(0),
    ))
    .unwrap();
    let sent = native.args::<SentTime>("nilk.date_picker", "pick_time");
    assert!(sent.iter().all(|t| t.minute_interval == 1), "{sent:?}");
}

#[test]
fn today_and_now_come_from_the_device() {
    let native = MockPlatform::install();
    native.on("nilk.date_picker", "today", |()| {
        Ok(Date::new(2026, 12, 16))
    });
    native.on("nilk.date_picker", "now", |()| Ok(Time::new(20, 5)));
    assert_eq!(
        run(nilk_date_picker::today()).unwrap(),
        Date::new(2026, 12, 16)
    );
    assert_eq!(run(nilk_date_picker::now()).unwrap(), Time::new(20, 5));
}

#[test]
fn an_impossible_day_from_native_is_a_decode_error() {
    let native = MockPlatform::install();
    #[derive(serde::Serialize)]
    struct Raw {
        year: i32,
        month: u8,
        day: u8,
    }
    native.on("nilk.date_picker", "today", |()| {
        Ok(Raw {
            year: 2026,
            month: 2,
            day: 30,
        })
    });
    let err: PluginError = run(nilk_date_picker::today()).unwrap_err();
    assert!(err.is(PluginError::DECODE), "{err}");
}
