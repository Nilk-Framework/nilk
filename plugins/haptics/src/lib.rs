//! Haptic feedback: taps, selection ticks, and success, warning and error
//! buzzes. Call these from event handlers; they return at once.
//!
//! On Android they use the system's haptic feedback (which the user can
//! turn off in the settings); on iOS the feedback generators.

use nilk::plugin::{Call, Channel};
use serde::Serialize;

const CHANNEL: Channel = Channel::new("nilk.haptics");

/// How strong an [`impact`] feels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Impact {
    Light,
    Medium,
    Heavy,
}

/// The outcome a [`notification`] tells the user about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Notification {
    Success,
    Warning,
    Error,
}

/// Starts `call` in a task; failures are logged (haptics are optional).
fn fire(call: Call<()>) {
    nilk::spawn(async move {
        if let Err(e) = call.await {
            nilk::log::debug!("haptics: {e}");
        }
    });
}

/// A tap, as when something collides or snaps into place.
pub fn impact(style: Impact) {
    fire(CHANNEL.call("impact", &style));
}

/// A light tick, as when a picker moves to the next value.
pub fn selection() {
    fire(CHANNEL.call("selection", &()));
}

/// A pattern telling that something succeeded, needs attention, or failed.
pub fn notification(kind: Notification) {
    fire(CHANNEL.call("notification", &kind));
}
