//! Open a URL in the browser or the app that handles it: `https:`,
//! `mailto:`, `tel:`, `geo:` and app links.
//!
//! ```ignore
//! let opened = nilk_url_launcher::launch("https://nilk.dev").await?;
//! ```

use nilk::plugin::{Call, Channel};

const CHANNEL: Channel = Channel::new("nilk.url_launcher");

/// Opens `url`. `Ok(false)` if no app on the device handles it.
pub fn launch(url: &str) -> Call<bool> {
    CHANNEL.call("launch", url)
}
