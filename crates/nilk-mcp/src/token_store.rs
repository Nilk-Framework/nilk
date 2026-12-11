//! Persist MCP OAuth tokens in the platform's secure store (#112).
//!
//! Tokens are stored under a key derived from the server URL so each server
//! gets its own slot. Keys are not secret; only the token value is encrypted.
//!
//! ```ignore
//! // Save a token after a successful OAuth flow.
//! token_store::save("https://mcp.example.com/mcp", &token).await?;
//!
//! // Load it on next launch.
//! let token: Option<String> = token_store::load("https://mcp.example.com/mcp").await?;
//!
//! // Remove it on sign-out.
//! token_store::remove("https://mcp.example.com/mcp").await?;
//! ```

use nilk::plugin::PluginError;

/// Returns the secure-storage key for a given MCP server URL.
///
/// Format: `nilk.mcp.token.<url>` — human-readable so a developer can inspect
/// stored keys, but never logged or included in tool output.
fn storage_key(server_url: &str) -> String {
    format!("nilk.mcp.token.{server_url}")
}

/// Store `token` for `server_url` in the platform's secure store.
///
/// Replaces any existing token for that server. The token value is encrypted
/// at rest and never written to logs or tool output.
pub async fn save(server_url: &str, token: &str) -> Result<(), PluginError> {
    let key = storage_key(server_url);
    nilk_secure_storage::set(&key, token).await
}

/// Return the stored token for `server_url`, or `None` if none has been saved.
pub async fn load(server_url: &str) -> Result<Option<String>, PluginError> {
    let key = storage_key(server_url);
    nilk_secure_storage::get::<String>(&key).await
}

/// Delete the stored token for `server_url`.
///
/// Does nothing if no token is stored. Use this on sign-out.
pub async fn remove(server_url: &str) -> Result<(), PluginError> {
    let key = storage_key(server_url);
    nilk_secure_storage::remove(&key).await
}
