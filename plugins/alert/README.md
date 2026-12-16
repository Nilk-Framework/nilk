# nilk-alert

Native alert dialogs and action sheets for [Nilk](https://nilk.dev) apps.

```rust
use nilk_alert::{Alert, AlertStyle};

// Simple alert
let tapped = Alert::new("Delete item?")
    .message("This cannot be undone.")
    .action("Cancel", AlertStyle::Cancel)
    .action("Delete", AlertStyle::Destructive)
    .show()
    .await;

// Action sheet (bottom sheet on Android, sheet on iOS)
let choice = Alert::new("Share via")
    .action("Copy link", AlertStyle::Default)
    .action("Messages", AlertStyle::Default)
    .action("Cancel", AlertStyle::Cancel)
    .sheet()
    .await;

// Prompt with a text field
let result = Alert::new("Rename")
    .text_field("New name")
    .action("OK", AlertStyle::Default)
    .action("Cancel", AlertStyle::Cancel)
    .show_with_text()
    .await;
```

Returns `Some(index)` for the index of the tapped action (in the order
passed to `.action()`), or `None` when the user dismisses it without one
(Back, or a tap outside).

Renders the platform `AlertDialog` on Android, with no AndroidX or Material
dependency, and `UIAlertController` on iOS (an action sheet on iPad is a
popover). On Android an alert with more actions than the dialog's three
buttons lists them, and a sheet sits at the bottom of the screen.
