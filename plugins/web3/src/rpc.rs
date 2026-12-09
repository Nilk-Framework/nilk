//! HTTP and JSON-RPC for the chain crates (`nilk-evm`, `nilk-solana`,
//! `nilk-stellar`).
//!
//! Requests go through a [`Transport`]: [`HttpTransport`] (feature `http`,
//! on by default) sends them with `nilk-http`; tests use
//! [`MockTransport`] (feature `mock`) with recorded answers.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::wallet::{BoxFuture, Web3Error};

/// An HTTP request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpRequest {
    /// `GET`, `POST`, ...
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<Vec<u8>>,
}

impl HttpRequest {
    pub fn get(url: impl Into<String>) -> HttpRequest {
        HttpRequest {
            method: "GET".into(),
            url: url.into(),
            headers: Vec::new(),
            body: None,
        }
    }

    pub fn post(url: impl Into<String>, content_type: &str, body: Vec<u8>) -> HttpRequest {
        HttpRequest {
            method: "POST".into(),
            url: url.into(),
            headers: vec![("Content-Type".into(), content_type.into())],
            body: Some(body),
        }
    }
}

/// An HTTP response, read whole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub body: Vec<u8>,
}

impl HttpResponse {
    /// The body parsed as JSON.
    pub fn json<T: DeserializeOwned>(&self) -> Result<T, Web3Error> {
        serde_json::from_slice(&self.body)
            .map_err(|e| Web3Error::Network(format!("unexpected response: {e}")))
    }
}

/// Sends HTTP requests.
pub trait Transport: Send + Sync + 'static {
    fn send(&self, request: HttpRequest) -> BoxFuture<'_, Result<HttpResponse, Web3Error>>;
}

/// The transport over `nilk-http`: rustls with the Mozilla roots, the
/// same on every platform.
#[cfg(feature = "http")]
#[derive(Debug, Clone, Copy, Default)]
pub struct HttpTransport;

#[cfg(feature = "http")]
impl Transport for HttpTransport {
    fn send(&self, request: HttpRequest) -> BoxFuture<'_, Result<HttpResponse, Web3Error>> {
        Box::pin(async move {
            let mut http = nilk_http::request(&request.method, &request.url)
                .timeout(std::time::Duration::from_secs(30));
            for (name, value) in &request.headers {
                http = http.header(name, value);
            }
            if let Some(body) = request.body {
                http = http.body(body);
            }
            let response = http.send().await.map_err(|e| match e.kind {
                nilk_http::ErrorKind::Timeout => Web3Error::Timeout,
                nilk_http::ErrorKind::InvalidUrl => Web3Error::InvalidRequest(e.message),
                _ => Web3Error::Network(e.message),
            })?;
            Ok(HttpResponse {
                status: response.status,
                body: response.body,
            })
        })
    }
}

/// The default transport: [`HttpTransport`] with the `http` feature.
pub fn default_transport() -> Arc<dyn Transport> {
    #[cfg(feature = "http")]
    {
        Arc::new(HttpTransport)
    }
    #[cfg(not(feature = "http"))]
    {
        struct None;
        impl Transport for None {
            fn send(&self, _: HttpRequest) -> BoxFuture<'_, Result<HttpResponse, Web3Error>> {
                Box::pin(async {
                    Err(Web3Error::Network(
                        "nilk-web3 was built without the http feature".into(),
                    ))
                })
            }
        }
        Arc::new(None)
    }
}

/// A JSON-RPC 2.0 client for one endpoint.
#[derive(Clone)]
pub struct JsonRpc {
    url: String,
    transport: Arc<dyn Transport>,
    next_id: Arc<AtomicU64>,
}

impl std::fmt::Debug for JsonRpc {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Endpoint URLs often hold an API key: only the host is shown.
        f.debug_struct("JsonRpc")
            .field("url", &nilk::debug::redact_url(&self.url))
            .finish_non_exhaustive()
    }
}

impl JsonRpc {
    /// A client for `url` over the default transport.
    pub fn new(url: impl Into<String>) -> JsonRpc {
        JsonRpc::with_transport(url, default_transport())
    }

    pub fn with_transport(url: impl Into<String>, transport: Arc<dyn Transport>) -> JsonRpc {
        JsonRpc {
            url: url.into(),
            transport,
            next_id: Arc::new(AtomicU64::new(1)),
        }
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    pub fn transport(&self) -> &Arc<dyn Transport> {
        &self.transport
    }

    /// Calls `method` with `params` and decodes its result. An error
    /// object from the node becomes [`Web3Error::Rpc`].
    pub async fn call<P: Serialize, R: DeserializeOwned>(
        &self,
        method: &str,
        params: P,
    ) -> Result<R, Web3Error> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let body = serde_json::to_vec(&serde_json::json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        }))
        .map_err(|e| Web3Error::InvalidRequest(e.to_string()))?;
        let response = self
            .transport
            .send(HttpRequest::post(
                self.url.clone(),
                "application/json",
                body,
            ))
            .await?;
        let reply: Value = response.json().map_err(|e| {
            if response.status >= 400 {
                Web3Error::Network(format!("{method}: HTTP {}", response.status))
            } else {
                e
            }
        })?;
        if let Some(error) = reply.get("error") {
            return Err(Web3Error::Rpc {
                code: error.get("code").and_then(Value::as_i64).unwrap_or(0),
                message: error
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown error")
                    .to_owned(),
            });
        }
        let result = reply.get("result").cloned().unwrap_or(Value::Null);
        serde_json::from_value(result)
            .map_err(|e| Web3Error::Network(format!("{method}: unexpected result: {e}")))
    }
}

/// A [`Transport`] with recorded answers, for tests (feature `mock`).
///
/// ```
/// use nilk_web3::rpc::{JsonRpc, MockTransport};
///
/// let mock = MockTransport::new();
/// mock.on_rpc("eth_blockNumber", serde_json::json!("0x10"));
/// let rpc = JsonRpc::with_transport("http://node", mock.clone().into_arc());
/// # let rt = tokio::runtime::Builder::new_current_thread().build().unwrap();
/// let block: String = rt.block_on(rpc.call("eth_blockNumber", ())).unwrap();
/// assert_eq!(block, "0x10");
/// assert_eq!(mock.rpc_calls(), ["eth_blockNumber"]);
/// ```
#[cfg(feature = "mock")]
#[derive(Clone, Default)]
pub struct MockTransport {
    inner: Arc<std::sync::Mutex<MockState>>,
}

/// A JSON-RPC result, or an error's code and message.
#[cfg(feature = "mock")]
type RpcAnswer = Result<Value, (i64, String)>;

#[cfg(feature = "mock")]
#[derive(Default)]
struct MockState {
    /// Answers by method, given in turn.
    rpc: std::collections::HashMap<String, std::collections::VecDeque<RpcAnswer>>,
    http: Vec<(String, String, HttpResponse)>,
    requests: Vec<HttpRequest>,
}

#[cfg(feature = "mock")]
impl MockTransport {
    pub fn new() -> MockTransport {
        MockTransport::default()
    }

    pub fn into_arc(self) -> Arc<dyn Transport> {
        Arc::new(self)
    }

    fn state(&self) -> std::sync::MutexGuard<'_, MockState> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Answers JSON-RPC `method` with `result`. Several answers for one
    /// method are given in turn; the last one repeats.
    pub fn on_rpc(&self, method: &str, result: Value) -> &MockTransport {
        self.state()
            .rpc
            .entry(method.to_owned())
            .or_default()
            .push_back(Ok(result));
        self
    }

    /// Answers JSON-RPC `method` with an error object.
    pub fn on_rpc_error(&self, method: &str, code: i64, message: &str) -> &MockTransport {
        self.state()
            .rpc
            .entry(method.to_owned())
            .or_default()
            .push_back(Err((code, message.to_owned())));
        self
    }

    /// Answers HTTP requests with `method` whose URL ends with `suffix`
    /// (the latest rule wins).
    pub fn on_http(&self, method: &str, suffix: &str, status: u16, body: Value) -> &MockTransport {
        self.state().http.push((
            method.to_owned(),
            suffix.to_owned(),
            HttpResponse {
                status,
                body: body.to_string().into_bytes(),
            },
        ));
        self
    }

    /// Every request sent, oldest first.
    pub fn requests(&self) -> Vec<HttpRequest> {
        self.state().requests.clone()
    }

    /// The JSON-RPC methods called, in order.
    pub fn rpc_calls(&self) -> Vec<String> {
        self.rpc_requests()
            .into_iter()
            .filter_map(|r| r.get("method").and_then(Value::as_str).map(str::to_owned))
            .collect()
    }

    /// The JSON-RPC request bodies, in order.
    pub fn rpc_requests(&self) -> Vec<Value> {
        self.state()
            .requests
            .iter()
            .filter_map(|r| serde_json::from_slice::<Value>(r.body.as_deref()?).ok())
            .filter(|v| v.get("jsonrpc").is_some())
            .collect()
    }
}

#[cfg(feature = "mock")]
impl Transport for MockTransport {
    fn send(&self, request: HttpRequest) -> BoxFuture<'_, Result<HttpResponse, Web3Error>> {
        let mut state = self.state();
        state.requests.push(request.clone());
        let rpc: Option<Value> = request
            .body
            .as_deref()
            .and_then(|b| serde_json::from_slice::<Value>(b).ok())
            .filter(|v| v.get("jsonrpc").is_some());
        let answer = match rpc {
            Some(call) => {
                let method = call["method"].as_str().unwrap_or_default().to_owned();
                let answers = state.rpc.get_mut(&method);
                let next = answers.and_then(|a| {
                    if a.len() > 1 {
                        a.pop_front()
                    } else {
                        a.front().cloned()
                    }
                });
                let body = match next {
                    Some(Ok(result)) => {
                        serde_json::json!({"jsonrpc": "2.0", "id": call["id"], "result": result})
                    }
                    Some(Err((code, message))) => {
                        serde_json::json!({"jsonrpc": "2.0", "id": call["id"], "error": {"code": code, "message": message}})
                    }
                    None => {
                        serde_json::json!({"jsonrpc": "2.0", "id": call["id"], "error": {"code": -32601, "message": format!("MockTransport has no answer for {method}")}})
                    }
                };
                Ok(HttpResponse {
                    status: 200,
                    body: body.to_string().into_bytes(),
                })
            }
            None => state
                .http
                .iter()
                .rev()
                .find(|(m, suffix, _)| {
                    m.eq_ignore_ascii_case(&request.method)
                        && request.url.ends_with(suffix.as_str())
                })
                .map(|(_, _, response)| response.clone())
                .ok_or_else(|| {
                    Web3Error::Network(format!(
                        "MockTransport has no answer for {} {}",
                        request.method, request.url
                    ))
                }),
        };
        drop(state);
        Box::pin(async move { answer })
    }
}
