# nilk-toast

Toasts (snackbars) for [Nilk](https://nilk.dev) apps.

```rust
use nilk_toast::{Toast, use_toast};

// In a component:
let toast = use_toast();

// Show a simple message:
toast.show("Saved!");

// Show with a duration and an action. The action runs on the UI thread, so
// it can set signals:
let deleted = use_signal(|| false);
toast.show(
    Toast::new("Item deleted")
        .duration_secs(4)
        .action("Undo", move || deleted.set(false)),
);
```

One toast is visible at a time; the rest are queued. Swipe to dismiss.
A duration of `0` keeps the toast until it is swiped away or
`toast.dismiss()` is called.

On Android the toast is a snackbar-style bar drawn with platform views, with
no AndroidX or Material dependency; on iOS it is a UIKit overlay above the
safe area. Screen readers announce the message.
