# nilk-notifications

Local notifications for [Nilk](https://nilk.dev) apps: shown now or at a
time, cancelled, and their taps.

```rust
use std::time::Duration;
use nilk_notifications::Notification;

let reminder = Notification::new(1, "Water the plants", "It's been a week").payload("plants");
nilk_notifications::schedule_in(&reminder, Duration::from_secs(3600)).await?;

// In a component:
use_hook(|| nilk_notifications::on_tap(move |tap| open(tap.payload)));
```

Ask for the permission first, with nilk-permissions
(`Permission::Notifications`). On Android, scheduled notifications can
come a few minutes late, and are set again after a restart. Some Android
skins (Xiaomi's MIUI, for one) don't start an app that isn't running for
its alarm unless the user allows it to autostart.
