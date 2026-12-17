//! An HTTP client for Nilk apps.
//!
//! Requests run on the task pool: use them in `use_resource`, `spawn_then`
//! or any task. TLS is rustls with the Mozilla root certificates
//! (`webpki-roots`), the same on every platform.
//!
//! ```ignore
//! #[derive(Deserialize)]
//! struct Note { id: u32, title: String }
//!
//! let notes: Vec<Note> = nilk_http::get("https://example.com/notes")
//!     .header("Authorization", "Bearer …")
//!     .send()
//!     .await?
//!     .error_for_status()?
//!     .json()?;
//!
//! nilk_http::post("https://example.com/notes").json(&new_note).send().await?;
//! ```

/// Cached, shared and retried queries, in the style of TanStack Query: see
/// [`nilk_query`]. With the `query` feature.
#[cfg(feature = "query")]
pub use nilk_query as query;

use std::fmt;
use std::sync::OnceLock;
use std::time::Duration;

use serde::Serialize;
use serde::de::DeserializeOwned;

/// The default time a request may take, from connecting to the last byte.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);

fn client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        let roots = rustls::RootCertStore {
            roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
        };
        // ring rather than aws-lc-rs, which would need cmake in every
        // Android and iOS build. Its only lack, flagged by this
        // deprecation, is post-quantum key exchange.
        #[allow(deprecated)]
        let provider = std::sync::Arc::new(rustls::crypto::ring::default_provider());
        let mut tls = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .expect("rustls protocol versions")
            .with_root_certificates(roots)
            .with_no_client_auth();
        tls.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
        reqwest::Client::builder()
            .tls_backend_preconfigured(tls)
            .user_agent(concat!("nilk-http/", env!("CARGO_PKG_VERSION")))
            .build()
            .expect("the HTTP client")
    })
}

/// What went wrong with a request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    /// The URL could not be parsed.
    InvalidUrl,
    /// No connection, DNS failure, TLS failure, connection reset, ..
    Network,
    /// The request took longer than its timeout.
    Timeout,
    /// The server answered with a status of 400 or more
    /// ([`Response::error_for_status`]).
    Status,
    /// The body was not what was expected (JSON of the wrong shape, text
    /// that isn't UTF-8), or the request body could not be encoded.
    Body,
}

/// A failed request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    pub kind: ErrorKind,
    pub message: String,
    /// The status, for [`ErrorKind::Status`].
    pub status: Option<u16>,
}

impl Error {
    fn new(kind: ErrorKind, message: impl Into<String>) -> Error {
        Error {
            kind,
            message: message.into(),
            status: None,
        }
    }

    fn from_reqwest(e: reqwest::Error) -> Error {
        let kind = if e.is_timeout() {
            ErrorKind::Timeout
        } else if e.is_builder() {
            ErrorKind::InvalidUrl
        } else if e.is_decode() || e.is_body() {
            ErrorKind::Body
        } else {
            ErrorKind::Network
        };
        // The source chain says what actually failed (DNS, TLS, ..).
        let mut message = e.to_string();
        let mut source = std::error::Error::source(&e);
        while let Some(s) = source {
            message.push_str(": ");
            message.push_str(&s.to_string());
            source = s.source();
        }
        Error::new(kind, message)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}: {}", self.kind, self.message)
    }
}

impl std::error::Error for Error {}

/// An HTTP request being built. Send it with [`send`](Request::send).
#[derive(Clone, Debug)]
#[must_use = "a request does nothing until it is sent"]
pub struct Request {
    method: String,
    url: String,
    headers: Vec<(String, String)>,
    body: Result<Option<Vec<u8>>, Error>,
    timeout: Duration,
}

/// A request with `method` (`"GET"`, `"POST"`, ..) to `url`.
pub fn request(method: &str, url: &str) -> Request {
    Request {
        method: method.to_ascii_uppercase(),
        url: url.to_owned(),
        headers: Vec::new(),
        body: Ok(None),
        timeout: DEFAULT_TIMEOUT,
    }
}

/// A GET request to `url`.
pub fn get(url: &str) -> Request {
    request("GET", url)
}

/// A POST request to `url`.
pub fn post(url: &str) -> Request {
    request("POST", url)
}

/// A PUT request to `url`.
pub fn put(url: &str) -> Request {
    request("PUT", url)
}

/// A PATCH request to `url`.
pub fn patch(url: &str) -> Request {
    request("PATCH", url)
}

/// A DELETE request to `url`.
pub fn delete(url: &str) -> Request {
    request("DELETE", url)
}

impl Request {
    /// Adds a header (several with the same name are all sent).
    pub fn header(mut self, name: &str, value: &str) -> Request {
        self.headers.push((name.to_owned(), value.to_owned()));
        self
    }

    /// Sends `value` as a JSON body, with `Content-Type: application/json`.
    pub fn json<T: Serialize + ?Sized>(self, value: &T) -> Request {
        let body = serde_json::to_vec(value);
        let mut req = self.header("Content-Type", "application/json");
        req.body = body
            .map(Some)
            .map_err(|e| Error::new(ErrorKind::Body, format!("encoding the JSON body: {e}")));
        req
    }

    /// Sends `bytes` as the body (set `Content-Type` yourself).
    pub fn body(mut self, bytes: impl Into<Vec<u8>>) -> Request {
        self.body = Ok(Some(bytes.into()));
        self
    }

    /// Fails the request with [`ErrorKind::Timeout`] if it takes longer
    /// than `timeout` ([`DEFAULT_TIMEOUT`] otherwise).
    pub fn timeout(mut self, timeout: Duration) -> Request {
        self.timeout = timeout;
        self
    }

    /// Sends the request, and reads the whole response.
    pub async fn send(self) -> Result<Response, Error> {
        let method = reqwest::Method::from_bytes(self.method.as_bytes()).map_err(|_| {
            Error::new(ErrorKind::InvalidUrl, format!("bad method {}", self.method))
        })?;
        let url = reqwest::Url::parse(&self.url)
            .map_err(|e| Error::new(ErrorKind::InvalidUrl, format!("{}: {e}", self.url)))?;
        let mut req = client().request(method, url).timeout(self.timeout);
        for (name, value) in &self.headers {
            req = req.header(name.as_str(), value.as_str());
        }
        if let Some(body) = self.body? {
            req = req.body(body);
        }
        let resp = req.send().await.map_err(Error::from_reqwest)?;
        let status = resp.status().as_u16();
        let headers = resp
            .headers()
            .iter()
            .map(|(k, v)| {
                (
                    k.as_str().to_owned(),
                    String::from_utf8_lossy(v.as_bytes()).into_owned(),
                )
            })
            .collect();
        let body = resp.bytes().await.map_err(Error::from_reqwest)?.to_vec();
        Ok(Response {
            status,
            headers,
            body,
        })
    }
}

/// A response, read whole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    /// Names are lowercase.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Response {
    /// Whether the status is 2xx.
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// The first header named `name` (any case).
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    /// The body as text. Fails with [`ErrorKind::Body`] unless it's UTF-8.
    pub fn text(&self) -> Result<String, Error> {
        String::from_utf8(self.body.clone())
            .map_err(|e| Error::new(ErrorKind::Body, format!("the body is not UTF-8: {e}")))
    }

    /// The body parsed as JSON.
    pub fn json<T: DeserializeOwned>(&self) -> Result<T, Error> {
        serde_json::from_slice(&self.body).map_err(|e| {
            Error::new(
                ErrorKind::Body,
                format!("the body is not the expected JSON: {e}"),
            )
        })
    }

    /// The response, or an [`ErrorKind::Status`] error if its status is
    /// 400 or more (the message holds the start of the body).
    pub fn error_for_status(self) -> Result<Response, Error> {
        if self.status < 400 {
            return Ok(self);
        }
        let snippet: String = String::from_utf8_lossy(&self.body)
            .chars()
            .take(200)
            .collect();
        Err(Error {
            kind: ErrorKind::Status,
            message: format!("HTTP {}: {snippet}", self.status),
            status: Some(self.status),
        })
    }
}
