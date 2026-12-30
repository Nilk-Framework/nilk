# nilk-calendar

Add events to the user's calendar from [Nilk](https://nilk.dev) apps.

```rust
use nilk::prelude::*;
use nilk_calendar::{EditorResult, Event};

let day = Date::new(2027, 1, 15);
let event = Event::new("Dentist", (day, Time::new(9, 30)), (day, Time::new(10, 0)))
    .location("12 Allen Ave");
let result: EditorResult = nilk_calendar::open_editor(event).await?;
```

`open_editor` shows the system's own event editor, filled in; the user
saves or cancels. Android opens the calendar app and needs no permission.
iOS shows an `EKEventEditViewController`, which asks for calendar access on
iOS 15 and 16 only.

See the [guide](https://nilk.dev/docs/plugins/calendar).
