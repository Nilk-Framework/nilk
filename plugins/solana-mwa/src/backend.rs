//! The [`MwaBackend`] trait and the messages between it and the
//! connector. [`NativeBackend`](crate::NativeBackend) is the real backend,
//! over the plugin channel; tests use their own.
//!
//! The messages are the channel's wire format: CBOR maps with these field
//! names, byte strings for keys, payloads and signatures.

use std::fmt;

use nilk::plugin::{Bytes, PluginError};
use nilk_web3::Secret;
use nilk_web3::wallet::BoxFuture;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// What talks Mobile Wallet Adapter to the wallet: [`crate::NativeBackend`]
/// on Android, or a fake in tests.
///
/// Each call except `available` is one association with the wallet app:
/// it opens the wallet, and the sign calls authorize again with the token
/// before signing. Errors carry the codes in [`code`](crate::code).
pub trait MwaBackend: Send + Sync + 'static {
    /// Whether a wallet on the device answers Mobile Wallet Adapter
    /// intents.
    fn available(&self) -> BoxFuture<'_, Result<bool, PluginError>>;

    /// Asks the wallet to authorize the app (again, with a token).
    fn authorize(&self, args: AuthorizeArgs) -> BoxFuture<'_, Result<Authorization, PluginError>>;

    /// Asks the wallet to revoke `args.auth_token`.
    fn deauthorize(&self, args: DeauthorizeArgs) -> BoxFuture<'_, Result<(), PluginError>>;

    /// Signs transactions and answers with the signed transactions.
    fn sign_transactions(&self, args: SignArgs) -> BoxFuture<'_, Result<Signed, PluginError>>;

    /// Signs and sends transactions and answers with their signatures.
    fn sign_and_send_transactions(
        &self,
        args: SignArgs,
    ) -> BoxFuture<'_, Result<Signed, PluginError>>;

    /// Signs messages and answers with one signature per message.
    fn sign_messages(&self, args: SignArgs) -> BoxFuture<'_, Result<Signed, PluginError>>;
}

/// The token a wallet hands out on authorize. It lets the app ask for
/// signatures without a new prompt, so it never shows in `Debug` output
/// or logs, and is wiped from memory when dropped.
#[derive(Clone, PartialEq, Eq)]
pub struct AuthToken(Secret<String>);

impl AuthToken {
    /// Wraps a token.
    pub fn new(token: impl Into<String>) -> AuthToken {
        AuthToken(Secret::new(token.into()))
    }

    /// The token itself, to send to the wallet.
    pub fn expose(&self) -> &str {
        self.0.expose_secret()
    }
}

impl fmt::Debug for AuthToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AuthToken(<redacted>)")
    }
}

impl Serialize for AuthToken {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.expose())
    }
}

impl<'de> Deserialize<'de> for AuthToken {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<AuthToken, D::Error> {
        String::deserialize(d).map(AuthToken::new)
    }
}

/// The app, as the wallet shows it. `uri` must be absolute (`https://`);
/// `icon` is relative to it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Identity {
    pub uri: Option<String>,
    pub icon: Option<String>,
    pub name: Option<String>,
}

/// `authorize`: who the app is and which cluster it wants.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthorizeArgs {
    pub identity: Identity,
    /// An MWA 2 chain: `solana:mainnet`, `solana:devnet` or
    /// `solana:testnet`.
    pub chain: String,
    /// A token from an earlier authorize, to reauthorize without a
    /// prompt.
    pub auth_token: Option<AuthToken>,
}

/// The wallet's answer to `authorize`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Authorization {
    pub auth_token: AuthToken,
    pub accounts: Vec<MwaAccount>,
    /// The wallet's `https://` base URI, if it has one.
    #[serde(default)]
    pub wallet_uri_base: Option<String>,
    /// The wallet's icon, if it gave one.
    #[serde(default)]
    pub wallet_icon: Option<String>,
}

/// An account the wallet authorized.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MwaAccount {
    /// The raw 32-byte Ed25519 public key (MWA sends it base64; the
    /// client library decodes it).
    pub public_key: Bytes,
    #[serde(default)]
    pub label: Option<String>,
    /// The chains the wallet says the account is for, when it says.
    #[serde(default)]
    pub chains: Option<Vec<String>>,
}

/// `deauthorize`: the token to revoke.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeauthorizeArgs {
    pub auth_token: AuthToken,
}

/// The sign calls: authorize again with `auth`, then sign `payloads`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignArgs {
    pub auth: AuthorizeArgs,
    /// Transactions or messages.
    pub payloads: Vec<Bytes>,
    /// For `sign_messages`: the public keys that sign.
    #[serde(default)]
    pub addresses: Vec<Bytes>,
}

/// The answer to a sign call: the authorization it ran under (with a
/// token that may be new) and one result per payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Signed {
    pub auth: Authorization,
    /// Signed transactions, transaction signatures or message signatures.
    pub payloads: Vec<Bytes>,
}
