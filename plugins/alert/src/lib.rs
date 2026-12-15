//! Native alert dialogs and action sheets.
//!
//! ```ignore
//! use nilk_alert::{Alert, AlertStyle};
//!
//! spawn(async move {
//!     let choice = Alert::new("Log out?")
//!         .message("You'll need your PIN to sign back in.")
//!         .action("Cancel", AlertStyle::Cancel)
//!         .action("Log out", AlertStyle::Destructive)
//!         .show()
//!         .await;
//!     if choice == Some(1) { log_out(); }
//! });
//!
//! // Action sheet (bottom sheet on Android, .actionSheet on iOS):
//! let pick = Alert::new("Choose")
//!     .action("Camera", AlertStyle::Default)
//!     .action("Library", AlertStyle::Default)
//!     .action("Cancel", AlertStyle::Cancel)
//!     .sheet()
//!     .await;
//!
//! // With a text field (prompt):
//! let result = Alert::new("Rename card")
//!     .text_field("New name")
//!     .action("Cancel", AlertStyle::Cancel)
//!     .action("Rename", AlertStyle::Default)
//!     .show_with_text()
//!     .await;
//! if let Some(r) = result {
//!     if r.index == 1 { rename(r.text.unwrap_or_default()); }
//! }
//! ```
//!
//! Tapping outside the dialog or pressing Back (Android) resolves to `None`.
//! An action sheet with no [`AlertStyle::Cancel`] action gets a Cancel
//! button on iOS, which also resolves to `None`. On iOS an alert with a text
//! field always shows as an alert, never a sheet.
//!
//! **Android**: the platform `AlertDialog`, in the app's Material theme. An
//! alert whose actions fit its three buttons (at most one Cancel and two
//! others) uses them; any other alert, and every sheet, lists its actions.
//! A sheet sits at the bottom of the screen.
//! **iOS**: `UIAlertController` with `.alert` / `.actionSheet`.

use nilk::plugin::{Channel, PluginError};
use serde::{Deserialize, Serialize};

const CHANNEL: Channel = Channel::new("nilk.alert");

// ---------------------------------------------------------------------------
// Public types
// ---------------------------------------------------------------------------

/// The visual style of an action button.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlertStyle {
    /// Normal action.
    Default,
    /// Highlighted as the safe/cancel choice (iOS: left-aligned, Android: neutral).
    Cancel,
    /// Highlighted in red — irreversible actions.
    Destructive,
}

#[derive(Clone, Debug, Serialize)]
struct Action {
    label: String,
    style: AlertStyle,
}

/// A request to show an alert or action sheet.
#[derive(Clone, Debug, Serialize)]
pub struct Alert {
    title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    message: Option<String>,
    actions: Vec<Action>,
    #[serde(skip_serializing_if = "Option::is_none")]
    text_field_placeholder: Option<String>,
    /// `"alert"` or `"sheet"`.
    style: &'static str,
}

impl Alert {
    pub fn new(title: impl Into<String>) -> Self {
        Alert {
            title: title.into(),
            message: None,
            actions: Vec::new(),
            text_field_placeholder: None,
            style: "alert",
        }
    }

    /// Secondary explanatory text shown below the title.
    pub fn message(mut self, message: impl Into<String>) -> Self {
        self.message = Some(message.into());
        self
    }

    /// Add an action button with `label` and `style`.
    /// Actions are numbered 0, 1, 2 … in order of `action()` calls.
    pub fn action(mut self, label: impl Into<String>, style: AlertStyle) -> Self {
        self.actions.push(Action {
            label: label.into(),
            style,
        });
        self
    }

    /// Add a text input field with `placeholder`.
    /// The result carries the entered text in [`AlertResult::text`].
    pub fn text_field(mut self, placeholder: impl Into<String>) -> Self {
        self.text_field_placeholder = Some(placeholder.into());
        self
    }

    /// Show the alert and wait for the user's choice.
    ///
    /// Returns `Some(index)` of the tapped action, or `None` if dismissed.
    /// If [`text_field`] was added, use [`show_with_text`] instead.
    pub async fn show(self) -> Option<usize> {
        self.send().await.map(|r| r.index)
    }

    /// Show as a bottom/action sheet and wait for the user's choice.
    ///
    /// Returns `Some(index)` or `None`.
    pub async fn sheet(mut self) -> Option<usize> {
        self.style = "sheet";
        self.send().await.map(|r| r.index)
    }

    /// Show the alert and return the full result, including any text entered.
    pub async fn show_with_text(self) -> Option<AlertResult> {
        self.send().await
    }

    async fn send(self) -> Option<AlertResult> {
        match CHANNEL
            .call::<Alert, Option<AlertResult>>("show", &self)
            .await
        {
            Ok(result) => result,
            Err(e) if e.code == PluginError::NO_PLATFORM => None,
            Err(_) => None,
        }
    }
}

/// The result of showing an alert with a text field.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct AlertResult {
    /// Index of the tapped action (0-based, in order of [`Alert::action`] calls).
    pub index: usize,
    /// Text entered in the text field, if one was added.
    pub text: Option<String>,
}
