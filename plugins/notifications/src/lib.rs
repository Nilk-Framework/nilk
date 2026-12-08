//! Local notifications: shown now or at a time, and their taps.
//!
//! ```ignore
//! use std::time::Duration;
//! use nilk_notifications::Notification;
//!
//! nilk_permissions::request(nilk_permissions::Permission::Notifications).await?;
//! let reminder = Notification::new(1, "Water the plants", "It's been a week").payload("plants");
//! nilk_notifications::schedule_in(&reminder, Duration::from_secs(3600)).await?;
//!
//! // In a component: open the note a tap is about.
//! use_hook(|| nilk_notifications::on_tap(move |tap| open(tap.payload)));
//! ```
//!
//! The app must be allowed to notify first (`nilk_permissions::request(
//! Permission::Notifications)`); without it, [`show`] and the schedule
//! functions fail with [`NOT_ALLOWED`].
//!
//! On Android, scheduled notifications can come a few minutes late: the
//! system batches alarms to save battery (exact alarms need a permission
//! the user grants in the settings). They are set again after a restart.
//! Some Android skins (Xiaomi's MIUI, for one) don't start an app that
//! isn't running for its alarm unless the user allows it to autostart.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use nilk::TaskHandle;
use nilk::plugin::{Call, Channel, EventStream};
use serde::{Deserialize, Serialize};

const CHANNEL: Channel = Channel::new("nilk.notifications");

/// The error code when the user hasn't allowed notifications.
pub const NOT_ALLOWED: &str = "not_allowed";

/// A notification. Showing or scheduling one with the id of another
/// replaces it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Notification {
    id: u32,
    title: String,
    body: String,
    payload: Option<String>,
}

impl Notification {
    pub fn new(id: u32, title: impl Into<String>, body: impl Into<String>) -> Self {
        Notification {
            id,
            title: title.into(),
            body: body.into(),
            payload: None,
        }
    }

    /// Text the app gets back when the notification is tapped ([`Tap`]),
    /// like the id of what it is about.
    pub fn payload(mut self, payload: impl Into<String>) -> Self {
        self.payload = Some(payload.into());
        self
    }

    pub fn id(&self) -> u32 {
        self.id
    }
}

/// A tap on one of the app's notifications.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Tap {
    pub id: u32,
    pub payload: Option<String>,
}

#[derive(Serialize)]
struct Schedule<'a> {
    notification: &'a Notification,
    /// Milliseconds since the Unix epoch.
    at: u64,
}

/// Shows `notification` now.
pub fn show(notification: &Notification) -> Call<()> {
    CHANNEL.call("show", notification)
}

/// Shows `notification` at `at` (now, if that has passed).
pub fn schedule_at(notification: &Notification, at: SystemTime) -> Call<()> {
    let at = at
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .try_into()
        .unwrap_or(u64::MAX);
    CHANNEL.call("schedule", &Schedule { notification, at })
}

/// Shows `notification` once `after` has passed.
pub fn schedule_in(notification: &Notification, after: Duration) -> Call<()> {
    schedule_at(notification, SystemTime::now() + after)
}

/// Removes notification `id`: scheduled, or shown.
pub fn cancel(id: u32) -> Call<()> {
    CHANNEL.call("cancel", &id)
}

/// Removes all the app's notifications, scheduled and shown.
pub fn cancel_all() -> Call<()> {
    CHANNEL.call("cancel_all", &())
}

/// The ids of the scheduled notifications not shown yet.
pub fn pending() -> Call<Vec<u32>> {
    CHANNEL.call("pending", &())
}

/// Calls `f` on the UI thread with each tap on one of the app's
/// notifications, until the task is cancelled (or the component that
/// started it unmounts). The tap that launched the app comes too, once
/// something listens.
pub fn on_tap(f: impl FnMut(Tap) + 'static) -> TaskHandle {
    CHANNEL.listen("tap", f)
}

/// The taps, as a stream: see [`on_tap`].
pub fn taps() -> EventStream<Tap> {
    CHANNEL.events("tap")
}
