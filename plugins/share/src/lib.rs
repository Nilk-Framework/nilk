//! Share text and links through the system share sheet.
//!
//! ```ignore
//! nilk_share::text("Try Nilk: https://nilk.dev", Some("Nilk")).await?;
//! ```

use nilk::plugin::{Call, Channel};
use serde::Serialize;

const CHANNEL: Channel = Channel::new("nilk.share");

#[derive(Serialize)]
struct Text<'a> {
    text: &'a str,
    subject: Option<&'a str>,
}

/// Opens the share sheet with `text`; `subject` is the title where the
/// target app has one (an email's subject). Resolves once the sheet is
/// shown: the platforms don't say reliably what the user picked.
pub fn text(text: &str, subject: Option<&str>) -> Call<()> {
    CHANNEL.call("text", &Text { text, subject })
}
