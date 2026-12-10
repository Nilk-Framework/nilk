//! The WalletConnect v2 Sign protocol's JSON-RPC messages, as they travel
//! inside envelopes, and the relay tag and lifetime of each.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A JSON-RPC message between the app and a wallet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Message {
    Request(Request),
    Response(Response),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Request {
    pub id: u64,
    pub jsonrpc: String,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Response {
    pub id: u64,
    pub jsonrpc: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<RpcError>,
}

/// A JSON-RPC error. WalletConnect's codes: 5000 user rejected, 5100+
/// unsupported chains, methods, events, accounts or namespaces, 6000 user
/// disconnected, 8000 session settlement failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
}

impl Request {
    pub fn new(method: &str, params: Value) -> Request {
        Request {
            id: next_id(),
            jsonrpc: "2.0".into(),
            method: method.into(),
            params,
        }
    }
}

impl Response {
    pub fn ok(id: u64, result: Value) -> Response {
        Response {
            id,
            jsonrpc: "2.0".into(),
            result: Some(result),
            error: None,
        }
    }

    pub fn err(id: u64, code: i64, message: &str) -> Response {
        Response {
            id,
            jsonrpc: "2.0".into(),
            result: None,
            error: Some(RpcError {
                code,
                message: message.into(),
            }),
        }
    }
}

/// An id as WalletConnect makes them: milliseconds since the epoch times
/// 1000, plus three random digits, so ids from both sides don't collide.
pub fn next_id() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static LAST: AtomicU64 = AtomicU64::new(0);
    let millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let random = u16::from_le_bytes(crate::crypto::random::<2>()) as u64 % 1000;
    let candidate = millis * 1000 + random;
    // Strictly increasing, so two ids made in the same millisecond differ.
    let mut last = LAST.load(Ordering::Relaxed);
    loop {
        let id = candidate.max(last + 1);
        match LAST.compare_exchange_weak(last, id, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => return id,
            Err(now) => last = now,
        }
    }
}

/// How the relay should keep and route a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Publish {
    /// Seconds the relay keeps the message for an offline peer.
    pub ttl: u64,
    pub tag: u32,
    /// Whether the wallet should be woken with a notification.
    pub prompt: bool,
}

/// The relay settings for a request of `method`, and for its response.
pub fn publish_for(method: &str) -> (Publish, Publish) {
    let (ttl, tag, prompt) = match method {
        "wc_sessionPropose" => (300, 1100, true),
        "wc_sessionSettle" => (300, 1102, false),
        "wc_sessionUpdate" => (86_400, 1104, false),
        "wc_sessionExtend" => (86_400, 1106, false),
        "wc_sessionRequest" => (300, 1108, true),
        "wc_sessionEvent" => (300, 1110, true),
        "wc_sessionDelete" => (86_400, 1112, false),
        "wc_sessionPing" => (30, 1114, false),
        "wc_pairingDelete" => (86_400, 1000, false),
        "wc_pairingPing" => (30, 1002, false),
        _ => (300, 0, false),
    };
    let request = Publish { ttl, tag, prompt };
    let response = Publish {
        ttl,
        tag: if tag == 0 { 0 } else { tag + 1 },
        prompt: false,
    };
    (request, response)
}

// ---------------------------------------------------------------------------
// Parameters

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Relay {
    pub protocol: String,
}

impl Relay {
    pub fn irn() -> Relay {
        Relay {
            protocol: "irn".into(),
        }
    }
}

/// App or wallet metadata, as peers show each other.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PeerMetadata {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub icons: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub redirect: Option<Redirect>,
}

/// Where to send the user to reach the peer's app.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Redirect {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub universal: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Participant {
    #[serde(rename = "publicKey")]
    pub public_key: String,
    pub metadata: PeerMetadata,
}

/// The chains, methods and events asked for in one namespace.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ProposalNamespace {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub chains: Vec<String>,
    pub methods: Vec<String>,
    pub events: Vec<String>,
}

/// `wc_sessionPropose`'s parameters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProposeParams {
    pub relays: Vec<Relay>,
    #[serde(rename = "requiredNamespaces")]
    pub required_namespaces: BTreeMap<String, ProposalNamespace>,
    #[serde(rename = "optionalNamespaces", default)]
    pub optional_namespaces: BTreeMap<String, ProposalNamespace>,
    pub proposer: Participant,
    #[serde(
        rename = "expiryTimestamp",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub expiry_timestamp: Option<u64>,
}

/// The wallet's answer to `wc_sessionPropose`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProposeResult {
    pub relay: Relay,
    #[serde(rename = "responderPublicKey")]
    pub responder_public_key: String,
}

/// A namespace as the wallet settled it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SessionNamespace {
    /// CAIP-10 ids.
    pub accounts: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chains: Option<Vec<String>>,
    #[serde(default)]
    pub methods: Vec<String>,
    #[serde(default)]
    pub events: Vec<String>,
}

/// `wc_sessionSettle`'s parameters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SettleParams {
    pub relay: Relay,
    pub namespaces: BTreeMap<String, SessionNamespace>,
    pub controller: Participant,
    /// Seconds since the epoch.
    pub expiry: u64,
    #[serde(
        rename = "sessionProperties",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub session_properties: Option<Value>,
}

/// `wc_sessionUpdate`'s parameters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UpdateParams {
    pub namespaces: BTreeMap<String, SessionNamespace>,
}

/// `wc_sessionExtend`'s parameters.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtendParams {
    pub expiry: u64,
}

/// `wc_sessionRequest`'s parameters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionRequestParams {
    pub request: InnerRequest,
    #[serde(rename = "chainId")]
    pub chain_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InnerRequest {
    pub method: String,
    pub params: Value,
    #[serde(
        rename = "expiryTimestamp",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub expiry_timestamp: Option<u64>,
}

/// `wc_sessionEvent`'s parameters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EventParams {
    pub event: InnerEvent,
    #[serde(rename = "chainId")]
    pub chain_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InnerEvent {
    pub name: String,
    #[serde(default)]
    pub data: Value,
}

/// `wc_sessionDelete`'s and `wc_pairingDelete`'s parameters.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeleteParams {
    pub code: i64,
    pub message: String,
}

impl DeleteParams {
    pub fn user_disconnected() -> DeleteParams {
        DeleteParams {
            code: 6000,
            message: "User disconnected.".into(),
        }
    }
}

/// The URI a wallet scans or opens to pair: `wc:{topic}@2?…`.
pub fn pairing_uri(topic: &str, sym_key_hex: &str, expiry: u64) -> String {
    format!("wc:{topic}@2?relay-protocol=irn&symKey={sym_key_hex}&expiryTimestamp={expiry}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_increase() {
        let a = next_id();
        let b = next_id();
        assert!(b > a);
        assert!(a > 1_600_000_000_000_000);
    }

    #[test]
    fn response_tags_follow_requests() {
        let (req, res) = publish_for("wc_sessionRequest");
        assert_eq!((req.tag, req.ttl, req.prompt), (1108, 300, true));
        assert_eq!((res.tag, res.prompt), (1109, false));
    }

    #[test]
    fn tells_requests_from_responses() {
        let req: Message = serde_json::from_str(
            r#"{"id":1,"jsonrpc":"2.0","method":"wc_sessionPing","params":{}}"#,
        )
        .unwrap();
        assert!(matches!(req, Message::Request(r) if r.method == "wc_sessionPing"));
        let res: Message =
            serde_json::from_str(r#"{"id":1,"jsonrpc":"2.0","result":true}"#).unwrap();
        assert!(matches!(res, Message::Response(r) if r.result == Some(Value::Bool(true))));
        let err: Message = serde_json::from_str(
            r#"{"id":1,"jsonrpc":"2.0","error":{"code":5000,"message":"User rejected."}}"#,
        )
        .unwrap();
        assert!(matches!(err, Message::Response(r) if r.error.as_ref().unwrap().code == 5000));
    }

    #[test]
    fn settle_params_read_a_wallets_message() {
        let params: SettleParams = serde_json::from_value(serde_json::json!({
            "relay": { "protocol": "irn" },
            "namespaces": {
                "eip155": {
                    "accounts": ["eip155:1:0xab16a96D359eC26a11e2C2b3d8f8B8942d5Bfcdb"],
                    "methods": ["personal_sign"],
                    "events": ["accountsChanged"]
                }
            },
            "controller": {
                "publicKey": "a3ad5e26070ddb2809200c6f56e739333512015bceeadbb8ea1731c4c7ddb207",
                "metadata": {
                    "name": "Wallet",
                    "description": "",
                    "url": "https://wallet.example",
                    "icons": [],
                    "redirect": { "native": "wallet://" }
                }
            },
            "expiry": 1_700_604_800u64
        }))
        .unwrap();
        assert_eq!(params.namespaces["eip155"].accounts.len(), 1);
        assert_eq!(
            params
                .controller
                .metadata
                .redirect
                .unwrap()
                .native
                .as_deref(),
            Some("wallet://")
        );
    }
}
