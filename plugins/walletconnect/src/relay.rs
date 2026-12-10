//! The connection to the WalletConnect relay: a WebSocket speaking the
//! relay's JSON-RPC (`irn_subscribe`, `irn_publish`, `irn_subscription`).
//!
//! It runs on the client's own thread (see `client`), so a connection
//! that never ends doesn't count as app work (`TestApp::settle` waits for
//! app tasks). It reconnects with backoff, resubscribes to every topic
//! after reconnecting, and acknowledges each message it delivers.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use nilk_web3::wallet::BoxFuture;
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};

use crate::protocol::Publish;

/// The relay's production URL.
pub const RELAY_URL: &str = "wss://relay.walletconnect.org";

/// A message the relay delivered on a subscribed topic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Incoming {
    pub topic: String,
    /// The envelope, base64.
    pub message: String,
}

/// A text connection to the relay. [`WebSocket`] is the real one; tests
/// use an in-memory relay.
pub trait Transport: Send + Sync + 'static {
    /// Connects to `url` (with its query string). Returns a sender for
    /// outgoing frames and a receiver for incoming ones; the receiver ends
    /// when the connection closes.
    fn connect(&self, url: String) -> BoxFuture<'static, Result<Link, String>>;
}

/// One open connection.
pub struct Link {
    pub send: mpsc::UnboundedSender<String>,
    pub recv: mpsc::UnboundedReceiver<String>,
}

/// The WebSocket transport, with rustls and Mozilla's roots (the same TLS
/// setup as `nilk-http`).
pub struct WebSocket;

impl Transport for WebSocket {
    fn connect(&self, url: String) -> BoxFuture<'static, Result<Link, String>> {
        Box::pin(async move {
            use futures_util::{SinkExt as _, StreamExt as _};
            use tokio_tungstenite::tungstenite::Message;

            let roots = rustls::RootCertStore {
                roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
            };
            // ring, as in nilk-http: no cmake in mobile builds.
            #[allow(deprecated)]
            let provider = Arc::new(rustls::crypto::ring::default_provider());
            let tls = rustls::ClientConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .map_err(|e| e.to_string())?
                .with_root_certificates(roots)
                .with_no_client_auth();
            let (stream, _) = tokio_tungstenite::connect_async_tls_with_config(
                url.as_str(),
                None,
                false,
                Some(tokio_tungstenite::Connector::Rustls(Arc::new(tls))),
            )
            .await
            // The URL carries the auth token and project id: never show it.
            .map_err(|e| format!("relay connection failed: {e}"))?;
            let (mut write, mut read) = stream.split();

            let (send, mut outgoing) = mpsc::unbounded_channel::<String>();
            let (incoming, recv) = mpsc::unbounded_channel::<String>();
            tokio::spawn(async move {
                while let Some(text) = outgoing.recv().await {
                    if write.send(Message::text(text)).await.is_err() {
                        break;
                    }
                }
                let _ = write.close().await;
            });
            tokio::spawn(async move {
                while let Some(frame) = read.next().await {
                    match frame {
                        Ok(Message::Text(text)) => {
                            if incoming.send(text.to_string()).is_err() {
                                break;
                            }
                        }
                        Ok(Message::Close(_)) | Err(_) => break,
                        Ok(_) => {}
                    }
                }
            });
            Ok(Link { send, recv })
        })
    }
}

/// How to reach the relay.
#[derive(Clone)]
pub struct RelayConfig {
    /// `wss://relay.walletconnect.org`, or a test relay.
    pub url: String,
    pub project_id: String,
    /// Makes the auth token for each connection, from the time.
    pub token: Arc<dyn Fn(u64) -> String + Send + Sync>,
    /// `wc-2/rust-nilk-<version>/<os>`.
    pub user_agent: String,
    /// The app's package name (Android) or bundle id (iOS), for projects
    /// that restrict which apps may use them.
    pub app_id: Option<String>,
}

impl std::fmt::Debug for RelayConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RelayConfig")
            .field("url", &self.url)
            .field("user_agent", &self.user_agent)
            .finish_non_exhaustive()
    }
}

impl RelayConfig {
    fn connect_url(&self, now: u64) -> String {
        let mut url = format!(
            "{}/?auth={}&projectId={}&ua={}",
            self.url.trim_end_matches('/'),
            (self.token)(now),
            percent(&self.project_id),
            percent(&self.user_agent),
        );
        if let Some(id) = &self.app_id {
            let key = if cfg!(target_os = "ios") {
                "bundleId"
            } else {
                "packageName"
            };
            url.push_str(&format!("&{key}={}", percent(id)));
        }
        url
    }
}

/// Percent-encodes everything but unreserved characters.
pub fn percent(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

enum Command {
    Subscribe(String, oneshot::Sender<Result<(), String>>),
    Unsubscribe(String),
    Publish {
        topic: String,
        message: String,
        publish: Publish,
        reply: oneshot::Sender<Result<(), String>>,
    },
}

/// A handle to the relay connection. Cheap to clone; the connection
/// stops when the last handle is dropped.
#[derive(Clone)]
pub struct Relay {
    commands: mpsc::UnboundedSender<Command>,
}

impl std::fmt::Debug for Relay {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Relay")
    }
}

impl Relay {
    /// A relay handle, and the future that runs the connection: run it
    /// on the client's thread. Messages on subscribed topics go to
    /// `incoming`. The future ends when every handle is dropped.
    pub fn new(
        config: RelayConfig,
        transport: Arc<dyn Transport>,
        incoming: mpsc::UnboundedSender<Incoming>,
    ) -> (Relay, impl Future<Output = ()> + Send + 'static) {
        let (commands, receiver) = mpsc::unbounded_channel();
        (
            Relay { commands },
            run(config, transport, receiver, incoming),
        )
    }

    /// Subscribes to `topic`. Resolves once the relay confirmed, or
    /// right away while disconnected (the subscription is made when the
    /// connection is back).
    pub fn subscribe(
        &self,
        topic: &str,
    ) -> impl Future<Output = Result<(), String>> + Send + 'static {
        let (reply, answer) = oneshot::channel();
        let sent = self.commands.send(Command::Subscribe(topic.into(), reply));
        async move {
            sent.map_err(|_| "relay stopped".to_owned())?;
            answer.await.map_err(|_| "relay stopped".to_owned())?
        }
    }

    pub fn unsubscribe(&self, topic: &str) {
        let _ = self.commands.send(Command::Unsubscribe(topic.into()));
    }

    /// Publishes `message` (an envelope) on `topic`. Resolves once the
    /// relay accepted it.
    pub fn publish(
        &self,
        topic: &str,
        message: String,
        publish: Publish,
    ) -> impl Future<Output = Result<(), String>> + Send + 'static {
        let (reply, answer) = oneshot::channel();
        let sent = self.commands.send(Command::Publish {
            topic: topic.into(),
            message,
            publish,
            reply,
        });
        async move {
            sent.map_err(|_| "relay stopped".to_owned())?;
            answer.await.map_err(|_| "relay stopped".to_owned())?
        }
    }
}

/// A call waiting for the relay's answer.
enum Waiting {
    Subscribe(String, Option<oneshot::Sender<Result<(), String>>>),
    Publish(oneshot::Sender<Result<(), String>>),
    Other,
}

struct Connection {
    send: mpsc::UnboundedSender<String>,
    recv: mpsc::UnboundedReceiver<String>,
}

async fn run(
    config: RelayConfig,
    transport: Arc<dyn Transport>,
    mut commands: mpsc::UnboundedReceiver<Command>,
    incoming: mpsc::UnboundedSender<Incoming>,
) {
    let mut topics: HashSet<String> = HashSet::new();
    // Subscription ids by topic, for unsubscribing.
    let mut subscriptions: HashMap<String, String> = HashMap::new();
    let mut waiting: HashMap<u64, Waiting> = HashMap::new();
    // Publishes made while disconnected, sent once connected.
    let mut queued: Vec<(u64, Value, Waiting)> = Vec::new();
    let mut connection: Option<Connection> = None;
    let mut backoff = Duration::from_secs(1);
    let mut next_attempt = tokio::time::Instant::now();

    loop {
        if connection.is_none() && tokio::time::Instant::now() >= next_attempt {
            let now = unix_now();
            match transport.connect(config.connect_url(now)).await {
                Ok(link) => {
                    backoff = Duration::from_secs(1);
                    let conn = Connection {
                        send: link.send,
                        recv: link.recv,
                    };
                    subscriptions.clear();
                    if !topics.is_empty() {
                        let id = crate::protocol::next_id();
                        let list: Vec<&String> = topics.iter().collect();
                        let _ = conn.send.send(
                            json!({
                                "id": id, "jsonrpc": "2.0", "method": "irn_batchSubscribe",
                                "params": { "topics": list },
                            })
                            .to_string(),
                        );
                        waiting.insert(id, Waiting::Other);
                    }
                    for (id, frame, wait) in queued.drain(..) {
                        let _ = conn.send.send(frame.to_string());
                        waiting.insert(id, wait);
                    }
                    connection = Some(conn);
                }
                Err(e) => {
                    log::warn!("nilk-walletconnect: {e}");
                    next_attempt = tokio::time::Instant::now() + backoff;
                    backoff = (backoff * 2).min(Duration::from_secs(30));
                }
            }
        }

        let retry_in = next_attempt.saturating_duration_since(tokio::time::Instant::now());
        tokio::select! {
            command = commands.recv() => {
                let Some(command) = command else { return };
                handle_command(command, &mut topics, &mut subscriptions, &mut waiting, &mut queued, connection.as_ref());
            }
            frame = async {
                match connection.as_mut() {
                    Some(conn) => conn.recv.recv().await,
                    None => std::future::pending().await,
                }
            } => {
                match frame {
                    Some(text) => {
                        if let Some(conn) = connection.as_ref() {
                            handle_frame(&text, conn, &mut subscriptions, &mut waiting, &incoming);
                        }
                    }
                    None => {
                        // Closed: fail what was waiting, then reconnect.
                        connection = None;
                        for (_, wait) in waiting.drain() {
                            match wait {
                                Waiting::Publish(reply) => { let _ = reply.send(Err("relay connection lost".into())); }
                                Waiting::Subscribe(_, Some(reply)) => { let _ = reply.send(Ok(())); }
                                _ => {}
                            }
                        }
                        next_attempt = tokio::time::Instant::now() + backoff;
                    }
                }
            }
            _ = tokio::time::sleep(retry_in), if connection.is_none() => {}
        }
    }
}

fn handle_command(
    command: Command,
    topics: &mut HashSet<String>,
    subscriptions: &mut HashMap<String, String>,
    waiting: &mut HashMap<u64, Waiting>,
    queued: &mut Vec<(u64, Value, Waiting)>,
    connection: Option<&Connection>,
) {
    let id = crate::protocol::next_id();
    match command {
        Command::Subscribe(topic, reply) => {
            topics.insert(topic.clone());
            let frame = json!({
                "id": id, "jsonrpc": "2.0", "method": "irn_subscribe",
                "params": { "topic": topic },
            });
            match connection {
                Some(conn) => {
                    let _ = conn.send.send(frame.to_string());
                    waiting.insert(id, Waiting::Subscribe(topic, Some(reply)));
                }
                // Made on reconnect, with the others.
                None => {
                    let _ = reply.send(Ok(()));
                }
            }
        }
        Command::Unsubscribe(topic) => {
            topics.remove(&topic);
            if let (Some(conn), Some(sub)) = (connection, subscriptions.remove(&topic)) {
                let _ = conn.send.send(
                    json!({
                        "id": id, "jsonrpc": "2.0", "method": "irn_unsubscribe",
                        "params": { "topic": topic, "id": sub },
                    })
                    .to_string(),
                );
                waiting.insert(id, Waiting::Other);
            }
        }
        Command::Publish {
            topic,
            message,
            publish,
            reply,
        } => {
            let frame = json!({
                "id": id, "jsonrpc": "2.0", "method": "irn_publish",
                "params": {
                    "topic": topic, "message": message,
                    "ttl": publish.ttl, "tag": publish.tag, "prompt": publish.prompt,
                },
            });
            match connection {
                Some(conn) => {
                    let _ = conn.send.send(frame.to_string());
                    waiting.insert(id, Waiting::Publish(reply));
                }
                None => queued.push((id, frame, Waiting::Publish(reply))),
            }
        }
    }
}

fn handle_frame(
    text: &str,
    conn: &Connection,
    subscriptions: &mut HashMap<String, String>,
    waiting: &mut HashMap<u64, Waiting>,
    incoming: &mpsc::UnboundedSender<Incoming>,
) {
    let Ok(frame) = serde_json::from_str::<Value>(text) else {
        return;
    };
    let id = frame.get("id").and_then(Value::as_u64);
    if frame.get("method").and_then(Value::as_str) == Some("irn_subscription") {
        let data = &frame["params"]["data"];
        if let (Some(topic), Some(message)) = (data["topic"].as_str(), data["message"].as_str()) {
            let _ = incoming.send(Incoming {
                topic: topic.into(),
                message: message.into(),
            });
        }
        if let Some(id) = id {
            let _ = conn
                .send
                .send(json!({ "id": id, "jsonrpc": "2.0", "result": true }).to_string());
        }
        return;
    }
    let Some(id) = id else { return };
    let Some(wait) = waiting.remove(&id) else {
        return;
    };
    let error = frame
        .get("error")
        .map(|e| e["message"].as_str().unwrap_or("relay error").to_owned());
    match wait {
        Waiting::Subscribe(topic, reply) => {
            if let Some(sub) = frame.get("result").and_then(Value::as_str) {
                subscriptions.insert(topic, sub.to_owned());
            }
            if let Some(reply) = reply {
                let _ = reply.send(error.map_or(Ok(()), Err));
            }
        }
        Waiting::Publish(reply) => {
            let _ = reply.send(error.map_or(Ok(()), Err));
        }
        Waiting::Other => {}
    }
}

/// Seconds since the Unix epoch.
pub fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_encodes_the_user_agent() {
        assert_eq!(
            percent("wc-2/rust-nilk-0.0.12/android"),
            "wc-2%2Frust-nilk-0.0.12%2Fandroid"
        );
    }

    #[test]
    fn connect_url_carries_the_token_and_project() {
        let config = RelayConfig {
            url: RELAY_URL.into(),
            project_id: "abc".into(),
            token: Arc::new(|now| format!("t{now}")),
            user_agent: "wc-2/x".into(),
            app_id: None,
        };
        assert_eq!(
            config.connect_url(5),
            "wss://relay.walletconnect.org/?auth=t5&projectId=abc&ua=wc-2%2Fx"
        );
        assert!(!format!("{config:?}").contains("abc"));
    }
}
