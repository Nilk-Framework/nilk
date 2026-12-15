# nilk-toast

Toasts (snackbars) for [Nilk](https://nilk.dev) apps.

```rust
use nilk_toast::{Toast, use_toast};

// In a component:
let toast = use_toast();

// Show a simple message:
toast.show("Saved!");

// Show with a duration and an action:
toast.show(
    Toast::new("Item deleted")
        .duration_secs(4)
        .action("Undo", "undo"),
);
```

One toast is visible at a time; the rest are queued. Swipe to dismiss.
Renders a Material-style snackbar on Android and a custom overlay on iOS.
