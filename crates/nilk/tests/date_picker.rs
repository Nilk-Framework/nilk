//! `DatePicker` on the mock backend: the three syntaxes, controlled values,
//! events and props.

use nilk::prelude::*;
use nilk::{NodeKind, PropValue, Size};
use nilk_test::{DATE_PICKER_COMPACT, DATE_PICKER_INLINE, DATE_PICKER_WHEELS, TestApp};

const START: Date = Date::new(2026, 12, 24);

#[component]
fn Builders() -> Widget {
    let day = use_signal(|| START);
    let at = use_signal(|| Time::new(9, 30));
    Column::new()
        .children(widgets![
            Text::new(format!("{} {}", day.get(), at.get())),
            DatePicker::new()
                .mode(DatePickerMode::DateAndTime)
                .display(DatePickerDisplay::Inline)
                .date(day.get())
                .time(at.get())
                .min(Date::new(2026, 12, 1))
                .max(Date::new(2027, 3, 31))
                .minute_interval(15)
                .hour24(true)
                .on_date_changed(move |d| day.set(d))
                .on_time_changed(move |t| at.set(t)),
        ])
        .into()
}

#[component]
fn Ui() -> Widget {
    let day = use_signal(|| START);
    let at = use_signal(|| Time::new(9, 30));
    ui! {
        Column(children: [
            Text(format!("{} {}", day.get(), at.get())),
            DatePicker(
                mode: DatePickerMode::DateAndTime,
                display: DatePickerDisplay::Inline,
                date: day.get(),
                time: at.get(),
                min: Date::new(2026, 12, 1),
                max: Date::new(2027, 3, 31),
                minute_interval: 15,
                hour24: true,
                on_date_changed: move |d| day.set(d),
                on_time_changed: move |t| at.set(t),
            ),
        ])
    }
}

#[component]
fn Rsx() -> Widget {
    let day = use_signal(|| START);
    let at = use_signal(|| Time::new(9, 30));
    rsx! {
        <Column>
            <Text>{format!("{} {}", day.get(), at.get())}</Text>
            <DatePicker
                mode={DatePickerMode::DateAndTime}
                display={DatePickerDisplay::Inline}
                date={day.get()}
                time={at.get()}
                min={Date::new(2026, 12, 1)}
                max={Date::new(2027, 3, 31)}
                minute_interval={15}
                hour24={true}
                on_date_changed={move |d| day.set(d)}
                on_time_changed={move |t| at.set(t)}
            />
        </Column>
    }
}

/// Mounts `root`, picks a day and a time, returns every op and the tree.
fn pick(root: Widget) -> (Vec<String>, String) {
    let mut app = TestApp::new(root);
    let mut log = app.log();
    let picker = app.date_picker(0);
    app.pick_date(picker, Date::new(2027, 1, 15));
    log.extend(app.log());
    app.pick_time(picker, Time::new(18, 45));
    log.extend(app.log());
    (log, app.tree())
}

#[test]
fn the_three_styles_emit_identical_ops() {
    let (builders, builders_tree) = pick(Builders::new().into());
    let (ui, ui_tree) = pick(Ui::new().into());
    let (rsx, rsx_tree) = pick(Rsx::new().into());
    assert_eq!(builders, ui);
    assert_eq!(ui, rsx);
    assert_eq!(builders_tree, ui_tree);
    assert_eq!(ui_tree, rsx_tree);
    assert!(rsx_tree.contains("Text \"2027-01-15 18:45\""), "{rsx_tree}");
    assert!(
        rsx_tree.contains("DatePicker 2027-01-15 18:45"),
        "{rsx_tree}"
    );
}

#[test]
fn sends_its_props() {
    let app = TestApp::new(Builders::new());
    let picker = app.date_picker(0);
    let int = |name| app.backend.prop(picker, name).cloned();
    assert_eq!(int("mode"), Some(PropValue::Int(2)));
    assert_eq!(int("display"), Some(PropValue::Int(1)));
    assert_eq!(int("date"), Some(PropValue::Int(20_261_224)));
    assert_eq!(int("time"), Some(PropValue::Int(9 * 60 + 30)));
    assert_eq!(int("min"), Some(PropValue::Int(20_261_201)));
    assert_eq!(int("max"), Some(PropValue::Int(20_270_331)));
    assert_eq!(int("minute_interval"), Some(PropValue::Int(15)));
    assert_eq!(int("hour24"), Some(PropValue::Bool(true)));
    assert_eq!(app.picker_date(picker), Some(START));
    assert_eq!(app.picker_time(picker), Some(Time::new(9, 30)));
}

#[component]
fn NoWeekends() -> Widget {
    let day = use_signal(|| START);
    ui! {
        DatePicker(
            date: day.get(),
            // Weekends are refused: the picker goes back to the last day.
            on_date_changed: move |d: Date| {
                if !matches!(d.weekday(), Weekday::Saturday | Weekday::Sunday) {
                    day.set(d);
                }
            },
        )
    }
}

#[test]
fn a_refused_pick_puts_the_picker_back() {
    let mut app = TestApp::new(NoWeekends::new());
    let picker = app.date_picker(0);
    app.pick_date(picker, Date::new(2026, 12, 28)); // a Monday
    assert_eq!(app.picker_date(picker), Some(Date::new(2026, 12, 28)));
    app.pick_date(picker, Date::new(2026, 12, 26)); // a Saturday
    assert_eq!(app.picker_date(picker), Some(Date::new(2026, 12, 28)));
}

#[test]
fn an_uncontrolled_picker_keeps_what_was_picked() {
    let seen = Signal::new(None::<Date>);
    let mut app = TestApp::new(DatePicker::new().on_date_changed(move |d| seen.set(Some(d))));
    let picker = app.date_picker(0);
    assert_eq!(app.picker_date(picker), None);
    app.pick_date(picker, START);
    assert_eq!(seen.get(), Some(START));
    assert_eq!(app.picker_date(picker), Some(START));
}

#[test]
fn removing_a_value_unsets_its_prop() {
    let day = Signal::new(Some(START));
    let mut app = TestApp::with(move || DatePicker::new().date(day.get()).into());
    let picker = app.date_picker(0);
    assert!(app.backend.prop(picker, "date").is_some());
    day.set(None);
    app.settle();
    assert!(app.backend.prop(picker, "date").is_none());
}

#[test]
fn a_minute_interval_that_does_not_divide_an_hour_means_one() {
    let app = TestApp::new(
        DatePicker::new()
            .mode(DatePickerMode::Time)
            .minute_interval(7),
    );
    let picker = app.date_picker(0);
    assert_eq!(
        app.backend.prop(picker, "minute_interval"),
        Some(&PropValue::Int(1))
    );
}

#[test]
fn takes_the_platform_size_for_its_display() {
    let size = |w: DatePicker| {
        let app = TestApp::new(Center::new().child(w));
        let f = app.frame(app.nth(NodeKind::DatePicker, 0));
        Size::new(f.width, f.height)
    };
    assert_eq!(size(DatePicker::new()), DATE_PICKER_COMPACT);
    assert_eq!(
        size(DatePicker::new().display(DatePickerDisplay::Inline)),
        DATE_PICKER_INLINE
    );
    assert_eq!(
        size(DatePicker::new().display(DatePickerDisplay::Wheels)),
        DATE_PICKER_WHEELS
    );
}
