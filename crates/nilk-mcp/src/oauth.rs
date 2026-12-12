//! OAuth 2.1 + PKCE helpers for MCP server sign-in (#113).
//!
//! Call order:
//! 1. [`discover`] — fetch the authorization server's metadata from the MCP
//!    server's `/.well-known/oauth-authorization-server` endpoint.
//! 2. [`PkceParams::new`] — generate a one-time code verifier, challenge and
//!    state value.
//! 3. [`auth_url`] — build the URL to open in the system browser.
//! 4. Open the browser (via the `oauth` feature's `oauth_browser` module or
//!    any other means), wait for the redirect to come back with `?code=…`.
//! 5. [`exchange_code`] — swap the code for an access token.
//! 6. Store the token with [`crate::token_store`] and pass it to
//!    [`crate::McpClient::connect_with_token`].
//! 7. When the token expires, call [`refresh`].
//!
//! No keys, tokens or secrets are written to logs or included in `Debug`
//! output anywhere in this module.

use serde::Deserialize;

use crate::error::McpError;
use crate::transport::build_http_client;

// ---------------------------------------------------------------------------
// Server-metadata discovery (RFC 8414)
// ---------------------------------------------------------------------------

/// OAuth 2.0 authorization server metadata (RFC 8414 §2).
///
/// Only the fields nilk-mcp uses are captured; unknown fields are ignored.
#[derive(Debug, Clone, Deserialize)]
pub struct AuthServerMeta {
    /// URL of the OAuth 2.0 authorization endpoint.
    pub authorization_endpoint: String,
    /// URL of the OAuth 2.0 token endpoint.
    pub token_endpoint: String,
}

/// Discover the OAuth authorization server for `mcp_url`.
///
/// Fetches `{origin}/.well-known/oauth-authorization-server` as described in
/// the MCP 2025-03-26 spec and RFC 8414.
pub async fn discover(mcp_url: &str) -> Result<AuthServerMeta, McpError> {
    let origin = origin_of(mcp_url)?;
    let meta_url = format!("{origin}/.well-known/oauth-authorization-server");
    let resp = build_http_client()
        .get(&meta_url)
        .send()
        .await
        .map_err(|e| McpError::Transport(e.to_string()))?;
    if !resp.status().is_success() {
        return Err(McpError::Transport(format!(
            "metadata fetch failed: {}",
            resp.status()
        )));
    }
    resp.json::<AuthServerMeta>()
        .await
        .map_err(|e| McpError::Parse(format!("invalid server metadata: {e}")))
}

/// Extract the scheme+host+port origin from a URL.
fn origin_of(url: &str) -> Result<String, McpError> {
    // Find the end of "scheme://"
    let after_scheme = url
        .find("://")
        .ok_or_else(|| McpError::Transport(format!("invalid URL: {url}")))?
        + 3;
    // Everything up to the first '/' after the authority is the origin.
    let path_start = url[after_scheme..]
        .find('/')
        .map(|i| after_scheme + i)
        .unwrap_or(url.len());
    Ok(url[..path_start].to_string())
}

// ---------------------------------------------------------------------------
// PKCE (RFC 7636 §4, S256 method)
// ---------------------------------------------------------------------------

/// One-time PKCE parameters for a single authorization request.
///
/// Generate once per sign-in attempt with [`PkceParams::new`]; never reuse.
#[derive(Clone)]
pub struct PkceParams {
    /// The code verifier sent to the token endpoint.
    ///
    /// Not logged — only used in the `exchange_code` call.
    pub(crate) verifier: String,
    /// The S256 code challenge sent to the authorization endpoint.
    pub challenge: String,
    /// Random opaque value echoed back in the redirect; validate it.
    pub state: String,
}

impl std::fmt::Debug for PkceParams {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PkceParams")
            .field("challenge", &self.challenge)
            .field("state", &"[redacted]")
            .finish_non_exhaustive()
    }
}

impl PkceParams {
    /// Generate fresh PKCE parameters using the platform's CSPRNG.
    pub fn new() -> Self {
        use ring::digest::{SHA256, digest};
        use ring::rand::{SecureRandom, SystemRandom};

        let rng = SystemRandom::new();

        // 32-byte verifier → 43 base64url chars (within 43–128 limit).
        let mut v_bytes = [0u8; 32];
        rng.fill(&mut v_bytes).expect("CSPRNG unavailable");
        let verifier = base64url(&v_bytes);

        // S256 challenge = BASE64URL(SHA256(verifier)).
        let hash = digest(&SHA256, verifier.as_bytes());
        let challenge = base64url(hash.as_ref());

        // 16-byte state.
        let mut s_bytes = [0u8; 16];
        rng.fill(&mut s_bytes).expect("CSPRNG unavailable");
        let state = base64url(&s_bytes);

        PkceParams {
            verifier,
            challenge,
            state,
        }
    }
}

impl Default for PkceParams {
    fn default() -> Self {
        Self::new()
    }
}

/// URL-safe base64 without padding (RFC 4648 §5, no `=`).
fn base64url(input: &[u8]) -> String {
    const ALPHA: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity((input.len() * 4).div_ceil(3));
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as usize;
        let b1 = if chunk.len() > 1 {
            chunk[1] as usize
        } else {
            0
        };
        let b2 = if chunk.len() > 2 {
            chunk[2] as usize
        } else {
            0
        };
        out.push(ALPHA[b0 >> 2] as char);
        out.push(ALPHA[((b0 & 3) << 4) | (b1 >> 4)] as char);
        if chunk.len() > 1 {
            out.push(ALPHA[((b1 & 15) << 2) | (b2 >> 6)] as char);
        }
        if chunk.len() > 2 {
            out.push(ALPHA[b2 & 63] as char);
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Authorization URL
// ---------------------------------------------------------------------------

/// Build the authorization URL to open in the system browser.
///
/// `scopes` is passed as a space-separated `scope` parameter; pass `&[]` to
/// omit it and rely on the server's defaults.
pub fn auth_url(
    meta: &AuthServerMeta,
    client_id: &str,
    redirect_uri: &str,
    pkce: &PkceParams,
    scopes: &[&str],
) -> String {
    let mut url = format!(
        "{}?response_type=code&client_id={}&redirect_uri={}&code_challenge={}&code_challenge_method=S256&state={}",
        meta.authorization_endpoint,
        url_encode(client_id),
        url_encode(redirect_uri),
        url_encode(&pkce.challenge),
        url_encode(&pkce.state),
    );
    if !scopes.is_empty() {
        url.push_str("&scope=");
        url.push_str(&url_encode(&scopes.join(" ")));
    }
    url
}

/// Minimal percent-encoding for query parameter values.
fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => {
                use std::fmt::Write;
                write!(out, "%{b:02X}").unwrap();
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Token response
// ---------------------------------------------------------------------------

/// Tokens returned by the authorization or refresh endpoint.
#[derive(Debug, Deserialize)]
pub struct TokenResponse {
    /// The bearer token to pass to [`crate::McpClient::connect_with_token`].
    pub access_token: String,
    /// Present when the server issues one; pass back to [`refresh`].
    pub refresh_token: Option<String>,
    /// Lifetime in seconds; `None` means the server did not say.
    pub expires_in: Option<u64>,
}

// ---------------------------------------------------------------------------
// Token exchange (authorization code → tokens)
// ---------------------------------------------------------------------------

/// Exchange an authorization code for tokens.
///
/// `code` is the value of the `?code=` query parameter from the redirect.
/// `redirect_uri` must exactly match what was passed to [`auth_url`].
pub async fn exchange_code(
    meta: &AuthServerMeta,
    client_id: &str,
    code: &str,
    pkce: &PkceParams,
    redirect_uri: &str,
) -> Result<TokenResponse, McpError> {
    token_request(
        &meta.token_endpoint,
        &[
            ("grant_type", "authorization_code"),
            ("client_id", client_id),
            ("code", code),
            ("code_verifier", &pkce.verifier),
            ("redirect_uri", redirect_uri),
        ],
    )
    .await
}

// ---------------------------------------------------------------------------
// Token refresh
// ---------------------------------------------------------------------------

/// Exchange a refresh token for a new access token.
pub async fn refresh(
    meta: &AuthServerMeta,
    client_id: &str,
    refresh_token: &str,
) -> Result<TokenResponse, McpError> {
    token_request(
        &meta.token_endpoint,
        &[
            ("grant_type", "refresh_token"),
            ("client_id", client_id),
            ("refresh_token", refresh_token),
        ],
    )
    .await
}

// ---------------------------------------------------------------------------
// Shared token endpoint helper
// ---------------------------------------------------------------------------

async fn token_request(endpoint: &str, params: &[(&str, &str)]) -> Result<TokenResponse, McpError> {
    let body = params
        .iter()
        .map(|(k, v)| format!("{}={}", url_encode(k), url_encode(v)))
        .collect::<Vec<_>>()
        .join("&");

    let resp = build_http_client()
        .post(endpoint)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(body)
        .send()
        .await
        .map_err(|e| McpError::Transport(e.to_string()))?;

    if !resp.status().is_success() {
        return Err(McpError::Transport(format!(
            "token request failed: {}",
            resp.status()
        )));
    }

    resp.json::<TokenResponse>()
        .await
        .map_err(|e| McpError::Parse(format!("invalid token response: {e}")))
}

// ---------------------------------------------------------------------------
// Helpers for parsing the redirect URI
// ---------------------------------------------------------------------------

/// Extract the `code` query parameter from a redirect URI.
///
/// Returns `None` if the URI doesn't contain `?code=`.
pub fn code_from_redirect(redirect_uri: &str) -> Option<String> {
    let query = redirect_uri.split('?').nth(1)?;
    for pair in query.split('&') {
        let mut parts = pair.splitn(2, '=');
        if parts.next() == Some("code") {
            return parts.next().map(|v| v.replace('+', " ")).map(|v| {
                // minimal percent-decode
                percent_decode(&v)
            });
        }
    }
    None
}

fn percent_decode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut bytes = s.bytes();
    while let Some(b) = bytes.next() {
        if b == b'%' {
            let h = bytes.next().unwrap_or(b'0');
            let l = bytes.next().unwrap_or(b'0');
            let hex = [h, l];
            if let Ok(decoded) = u8::from_str_radix(std::str::from_utf8(&hex).unwrap_or("0"), 16) {
                out.push(decoded as char);
            }
        } else {
            out.push(b as char);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_params_lengths() {
        let p = PkceParams::new();
        // verifier: 32 bytes → ceil(32*4/3) = 43 base64url chars (no padding)
        assert_eq!(p.verifier.len(), 43);
        // S256 hash: 32 bytes → 43 base64url chars
        assert_eq!(p.challenge.len(), 43);
    }

    #[test]
    fn pkce_params_are_unique() {
        let a = PkceParams::new();
        let b = PkceParams::new();
        assert_ne!(a.verifier, b.verifier);
        assert_ne!(a.state, b.state);
    }

    #[test]
    fn code_from_redirect_extracts_code() {
        let url = "nilk-mcp://oauth?code=abc123&state=xyz";
        assert_eq!(code_from_redirect(url).as_deref(), Some("abc123"));
    }

    #[test]
    fn code_from_redirect_returns_none_without_code() {
        assert!(code_from_redirect("nilk-mcp://oauth?error=access_denied").is_none());
    }

    #[test]
    fn origin_of_strips_path() {
        assert_eq!(
            origin_of("https://mcp.example.com/mcp").unwrap(),
            "https://mcp.example.com"
        );
        assert_eq!(
            origin_of("https://api.example.com:8080/v1/mcp").unwrap(),
            "https://api.example.com:8080"
        );
    }

    #[test]
    fn auth_url_contains_required_params() {
        let meta = AuthServerMeta {
            authorization_endpoint: "https://auth.example.com/authorize".into(),
            token_endpoint: "https://auth.example.com/token".into(),
        };
        let pkce = PkceParams::new();
        let url = auth_url(&meta, "my-client", "nilk-mcp://oauth", &pkce, &["mcp"]);
        assert!(url.contains("response_type=code"));
        assert!(url.contains("code_challenge_method=S256"));
        assert!(url.contains("scope=mcp"));
    }
}
