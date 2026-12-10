//! Streamable HTTP transport for MCP (#109).
//!
//! Each request is a POST to the MCP endpoint. The server either replies
//! with a single `application/json` response or opens a `text/event-stream`
//! SSE stream. Each SSE `data:` line is a JSON-RPC message.
//!
//! The `Mcp-Session-Id` header is echoed back on every request so the
//! server can resume a dropped connection.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use reqwest::header::{HeaderMap, HeaderValue, CONTENT_TYPE};
use serde_json::Value;

use crate::error::McpError;
use crate::protocol::{Request, Response};

fn build_client() -> reqwest::Client {
    use std::sync::OnceLock;
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            let roots = rustls::RootCertStore {
                roots: webpki_roots::TLS_SERVER_ROOTS.into(),
            };
            let provider =
                std::sync::Arc::new(rustls::crypto::ring::default_provider());
            let tls = rustls::ClientConfig::builder_with_provider(provider)
                .with_protocol_versions(rustls::DEFAULT_VERSIONS)
                .expect("rustls protocol versions")
                .with_root_certificates(roots)
                .with_no_client_auth();
            reqwest::Client::builder()
                .use_preconfigured_tls(tls)
                .timeout(TIMEOUT)
                .build()
                .expect("reqwest client")
        })
        .clone()
}

const TIMEOUT: Duration = Duration::from_secs(30);

/// A single connection to a Streamable HTTP MCP server.
pub(crate) struct Transport {
    client: reqwest::Client,
    url: String,
    session_id: Mutex<Option<String>>,
    next_id: AtomicU64,
    extra_headers: HeaderMap,
}

impl Transport {
    pub fn new(url: impl Into<String>) -> Self {
        Transport {
            client: build_client(),
            url: url.into(),
            session_id: Mutex::new(None),
            next_id: AtomicU64::new(1),
            extra_headers: HeaderMap::new(),
        }
    }

    pub fn with_bearer_token(mut self, token: &str) -> Self {
        let value = HeaderValue::from_str(&format!("Bearer {token}"))
            .expect("valid token header");
        self.extra_headers
            .insert(reqwest::header::AUTHORIZATION, value);
        self
    }

    pub fn next_id(&self) -> u64 {
        self.next_id.fetch_add(1, Ordering::Relaxed)
    }

    /// The underlying HTTP client (for notifications).
    pub(crate) fn client(&self) -> &reqwest::Client {
        &self.client
    }

    /// The server URL.
    pub(crate) fn url(&self) -> &str {
        &self.url
    }

    /// Send a JSON-RPC notification (no id, no response expected).
    pub(crate) async fn notify(&self, method: &str, params: serde_json::Value) {
        use reqwest::header::CONTENT_TYPE;
        let body = serde_json::json!({
            "jsonrpc": "2.0",
            "method": method,
            "params": params
        });
        let Ok(json) = serde_json::to_string(&body) else {
            return;
        };
        let session = self
            .session_id
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let mut req = self
            .client
            .post(&self.url)
            .header(CONTENT_TYPE, "application/json")
            .body(json);
        if let Some(id) = &session {
            req = req.header("Mcp-Session-Id", id.as_str());
        }
        for (k, v) in &self.extra_headers {
            req = req.header(k, v);
        }
        let _ = req.send().await;
    }

    /// Send a request and collect the response(s).  For single-response
    /// replies this returns one element; for SSE streams it collects all
    /// events until the stream closes.
    pub async fn send(&self, req: &Request) -> Result<Vec<Response>, McpError> {
        let body = serde_json::to_string(req)?;
        let session = self
            .session_id
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();

        let mut builder = self
            .client
            .post(&self.url)
            .header(CONTENT_TYPE, "application/json")
            .header("Accept", "application/json, text/event-stream")
            .body(body);

        if let Some(id) = &session {
            builder = builder.header("Mcp-Session-Id", id.as_str());
        }
        for (k, v) in &self.extra_headers {
            builder = builder.header(k, v);
        }

        let resp = builder.send().await?;

        // Capture session id from the server's reply.
        if let Some(id) = resp
            .headers()
            .get("Mcp-Session-Id")
            .and_then(|v| v.to_str().ok())
        {
            *self
                .session_id
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = Some(id.to_string());
        }

        if !resp.status().is_success() {
            return Err(McpError::Transport(format!(
                "HTTP {}",
                resp.status()
            )));
        }

        let ct = resp
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();

        if ct.contains("text/event-stream") {
            self.collect_sse(resp).await
        } else {
            let text = resp.text().await?;
            let r: Response = serde_json::from_str(&text)?;
            Ok(vec![r])
        }
    }

    async fn collect_sse(
        &self,
        resp: reqwest::Response,
    ) -> Result<Vec<Response>, McpError> {
        use reqwest::header::HeaderValue;

        let bytes = resp.bytes().await?;
        let text =
            std::str::from_utf8(&bytes).map_err(|e| McpError::Parse(e.to_string()))?;

        let mut results = Vec::new();
        for line in text.lines() {
            let data = line.strip_prefix("data:").map(str::trim).unwrap_or("");
            if data.is_empty() {
                continue;
            }
            // Skip keep-alive pings.
            if data == ":" {
                continue;
            }
            let r: Response = serde_json::from_str(data)?;
            results.push(r);
        }
        Ok(results)
    }
}

/// Resolve the first response with `id == req_id` or return a protocol
/// error.
pub(crate) fn pick_response(
    responses: Vec<Response>,
    req_id: u64,
) -> Result<Value, McpError> {
    let target = serde_json::json!(req_id);
    for r in responses {
        if r.id.as_ref() == Some(&target) {
            if let Some(e) = r.error {
                return Err(McpError::Protocol {
                    code: e.code,
                    message: e.message,
                    data: e.data,
                });
            }
            return r
                .result
                .ok_or_else(|| McpError::Parse("missing result".into()));
        }
    }
    Err(McpError::Parse(format!("no response for id {req_id}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::PROTOCOL_VERSION;

    /// Smoke-test the SSE line parser on a synthesized response body.
    #[test]
    fn parses_sse_data_lines() {
        let body = concat!(
            ": ping\n",
            "\n",
            "data: {\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{\"ok\":true}}\n",
            "\n",
        );

        let mut results = Vec::new();
        for line in body.lines() {
            if let Some(data) = line.strip_prefix("data:").map(str::trim) {
                if data.is_empty() || data == ":" {
                    continue;
                }
                if let Ok(r) = serde_json::from_str::<Response>(data) {
                    results.push(r);
                }
            }
        }

        assert_eq!(results.len(), 1);
        assert_eq!(results[0].id, Some(serde_json::json!(1)));
        assert_eq!(results[0].result, Some(serde_json::json!({"ok": true})));
    }

    #[test]
    fn protocol_version_constant() {
        assert_eq!(PROTOCOL_VERSION, "2025-03-26");
    }
}
