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

/// Whether an app on the device handles `url`, without opening it.
///
/// Apps can only see the apps they declare: on Android 11+ through the
/// manifest's `<queries>` (`[package.metadata.nilk.plugin.android] queries`),
/// on iOS through `LSApplicationQueriesSchemes` (the `info` table). Others
/// answer `false`.
pub fn can_open(url: &str) -> Call<bool> {
    CHANNEL.call("can_open", url)
}
