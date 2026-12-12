//! Platform bridge for the OAuth system-browser session (#113).
//!
//! Calls the `nilk.mcp_auth` plugin (Android: Custom Tabs; iOS:
//! `ASWebAuthenticationSession`) and waits for the redirect URL.
//!
//! ```ignore
//! let redirect = oauth_browser::open_for_code(
//!     &auth_url,
//!     "nilk-mcp",          // the redirect scheme your app registered
//! ).await?;
//! let code = oauth::code_from_redirect(&redirect)
//!     .ok_or(McpError::Protocol("no code in redirect".into()))?;
//! ```

use nilk::plugin::{Channel, PluginError};
use serde::Serialize;

const CHANNEL: Channel = Channel::new("nilk.mcp_auth");

#[derive(Serialize)]
struct OpenArgs<'a> {
    url: &'a str,
    redirect_scheme: &'a str,
}

/// Open the system browser at `auth_url` and wait for the redirect back to
/// `redirect_scheme://…`.
///
/// Returns the full redirect URL (e.g. `nilk-mcp://oauth?code=…`).
/// The access token is **not** in the redirect URL; call
/// [`crate::oauth::exchange_code`] to exchange the code.
pub async fn open_for_code(auth_url: &str, redirect_scheme: &str) -> Result<String, PluginError> {
    CHANNEL
        .call::<_, String>(
            "open_for_code",
            &OpenArgs {
                url: auth_url,
                redirect_scheme,
            },
        )
        .await
}
