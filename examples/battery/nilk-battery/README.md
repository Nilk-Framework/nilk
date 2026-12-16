# nilk-battery

The battery level and whether the device is charging, for
[Nilk](https://nilk.dev) apps. An example of a plugin made with
`cargo nilk plugin new`: [`../app`](../app) uses it.

```rust
use nilk_battery::use_battery;

let text = match use_battery() {
    Some(b) if b.charging => format!("{:.0}% charging", b.level * 100.0),
    Some(b) => format!("{:.0}%", b.level * 100.0),
    None => "…".to_string(),
};
```

- `src/lib.rs`: `level()`, `is_charging()`, `on_change()` and the
  `use_battery()` hook, over the `nilk_battery` channel.
- `android/NilkBatteryPlugin.kt`: `ACTION_BATTERY_CHANGED`.
- `ios/NilkBatteryPlugin.swift`: `UIDevice`'s battery level and state,
  and their notifications. Not run yet: it needs a Mac.
- `tests/`: tests against a mock of the native side (`cargo test`).

Reading the battery needs no permission on Android or iOS.
