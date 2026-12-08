//! Copy and paste text.
//!
//! ```ignore
//! nilk_clipboard::set_text("Copied!").await?;
//! let pasted = nilk_clipboard::get_text().await?;
//! ```

use nilk::plugin::{Call, Channel};

const CHANNEL: Channel = Channel::new("nilk.clipboard");

/// The text on the clipboard, or `None` if it holds none. Android 10+
/// only lets the app read it while in the foreground; iOS may ask the
/// user first.
pub fn get_text() -> Call<Option<String>> {
    CHANNEL.call("get_text", &())
}

/// Puts `text` on the clipboard.
pub fn set_text(text: &str) -> Call<()> {
    CHANNEL.call("set_text", text)
}
