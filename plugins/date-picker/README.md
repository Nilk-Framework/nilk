# nilk-date-picker

Native date and time pickers for [Nilk](https://nilk.dev) apps.

```rust
use nilk::prelude::*;
use nilk_date_picker::{DatePickerOptions, TimePickerOptions};

let today = nilk_date_picker::today().await?;
// None if the user cancels.
let day: Option<Date> = nilk_date_picker::pick_date(
    DatePickerOptions::new().min(today).max(today.add_days(90)),
)
.await?;
let at: Option<Time> = nilk_date_picker::pick_time(
    TimePickerOptions::new().initial(Time::new(9, 30)).minute_interval(15),
)
.await?;
```

Android shows the platform's `DatePickerDialog` and `TimePickerDialog`,
with no AndroidX or Material dependency. iOS shows a `UIDatePicker` in a
half-height sheet. Both follow the device's locale and time zone.

See the [guide](https://nilk.dev/docs/plugins/date-picker).
