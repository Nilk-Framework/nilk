//! App-wide Web3 settings (#44): what wallets show about the app, the
//! scheme they return to, and the chains and wallets the app uses.
//!
//! ```
//! use nilk_web3::{ChainId, Web3Config};
//!
//! let config = Web3Config::new("Example", "example")
//!     .description("An example app")
//!     .url("https://example.com")
//!     .icon("https://example.com/icon.png")
//!     .chains([ChainId::ETHEREUM, ChainId::SOLANA])
//!     .wallets(["metamask", "phantom"]);
//! config.validate(&["example".to_owned()]).unwrap();
//! assert_eq!(config.redirect_url(), "example://");
//! ```
//!
//! The redirect scheme must also be one of the app's `url_schemes` in
//! `Nilk.toml`, so the phone sends wallets' answers back to the app:
//! `cargo nilk build` checks that against `[web3] redirect_scheme`.

use std::fmt;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::caip::ChainId;

/// App-wide Web3 settings. Set once at start with [`Web3Config::install`];
/// connectors read it with [`Web3Config::get`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Web3Config {
    /// The app's name, as wallets show it when asked to connect.
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// The app's website.
    #[serde(default)]
    pub url: Option<String>,
    /// An icon URL wallets show next to the name.
    #[serde(default)]
    pub icon: Option<String>,
    /// The URL scheme wallets return to, such as `example` for
    /// `example://`. Must be one of the app's `url_schemes`.
    pub redirect_scheme: String,
    /// The chains the app uses, first the default.
    #[serde(default)]
    pub chains: Vec<ChainId>,
    /// Wallet ids to offer and detect (see [`KNOWN_WALLETS`]); empty means
    /// all of them.
    #[serde(default)]
    pub wallets: Vec<String>,
}

/// What's wrong with a [`Web3Config`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ConfigError {
    /// No app name.
    MissingName,
    /// The redirect scheme isn't a valid URL scheme.
    InvalidScheme(String),
    /// The redirect scheme isn't one of the app's `url_schemes`.
    SchemeNotRegistered {
        scheme: String,
        registered: Vec<String>,
    },
    /// A wallet id not in [`KNOWN_WALLETS`].
    UnknownWallet(String),
    /// [`Web3Config::install`] was called twice.
    AlreadyInstalled,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConfigError::MissingName => f.write_str("web3: the app name is empty"),
            ConfigError::InvalidScheme(s) => write!(
                f,
                "web3: redirect scheme {s:?} is not a valid URL scheme (a letter, then letters, digits, '+', '-' or '.')"
            ),
            ConfigError::SchemeNotRegistered { scheme, registered } => write!(
                f,
                "web3: redirect scheme {scheme:?} is not one of the app's url_schemes ({}); add it to [app] url_schemes in Nilk.toml",
                if registered.is_empty() {
                    "none set".to_owned()
                } else {
                    registered.join(", ")
                }
            ),
            ConfigError::UnknownWallet(w) => write!(
                f,
                "web3: unknown wallet {w:?}; known wallets are {}",
                KNOWN_WALLETS
                    .iter()
                    .map(|w| w.id)
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            ConfigError::AlreadyInstalled => f.write_str("web3: the config is already installed"),
        }
    }
}

impl std::error::Error for ConfigError {}

impl Web3Config {
    /// A config for app `name` that wallets send back to `redirect_scheme`.
    pub fn new(name: impl Into<String>, redirect_scheme: impl Into<String>) -> Web3Config {
        Web3Config {
            name: name.into(),
            description: String::new(),
            url: None,
            icon: None,
            redirect_scheme: redirect_scheme.into(),
            chains: Vec::new(),
            wallets: Vec::new(),
        }
    }

    pub fn description(mut self, description: impl Into<String>) -> Web3Config {
        self.description = description.into();
        self
    }

    pub fn url(mut self, url: impl Into<String>) -> Web3Config {
        self.url = Some(url.into());
        self
    }

    pub fn icon(mut self, icon: impl Into<String>) -> Web3Config {
        self.icon = Some(icon.into());
        self
    }

    pub fn chains(mut self, chains: impl IntoIterator<Item = ChainId>) -> Web3Config {
        self.chains = chains.into_iter().collect();
        self
    }

    pub fn wallets<S: Into<String>>(mut self, wallets: impl IntoIterator<Item = S>) -> Web3Config {
        self.wallets = wallets.into_iter().map(Into::into).collect();
        self
    }

    /// `redirect_scheme://`, the URL wallets open to return.
    pub fn redirect_url(&self) -> String {
        format!("{}://", self.redirect_scheme)
    }

    /// The wallets to offer: [`wallets`](Self::wallets), or all known ones.
    pub fn known_wallets(&self) -> Vec<&'static KnownWallet> {
        KNOWN_WALLETS
            .iter()
            .filter(|w| self.wallets.is_empty() || self.wallets.iter().any(|id| id == w.id))
            .collect()
    }

    /// Checks the config against the app's `url_schemes` (from
    /// `Nilk.toml`).
    pub fn validate(&self, url_schemes: &[String]) -> Result<(), ConfigError> {
        if self.name.trim().is_empty() {
            return Err(ConfigError::MissingName);
        }
        if !is_valid_scheme(&self.redirect_scheme) {
            return Err(ConfigError::InvalidScheme(self.redirect_scheme.clone()));
        }
        if !url_schemes
            .iter()
            .any(|s| s.eq_ignore_ascii_case(&self.redirect_scheme))
        {
            return Err(ConfigError::SchemeNotRegistered {
                scheme: self.redirect_scheme.clone(),
                registered: url_schemes.to_vec(),
            });
        }
        if let Some(unknown) = self
            .wallets
            .iter()
            .find(|id| !KNOWN_WALLETS.iter().any(|w| w.id == id.as_str()))
        {
            return Err(ConfigError::UnknownWallet(unknown.clone()));
        }
        Ok(())
    }

    /// Makes this the app's config. Call it once, at start, before
    /// connecting. It can't check `url_schemes` at run time (the CLI does
    /// at build time), so only the rest is checked here.
    pub fn install(self) -> Result<(), ConfigError> {
        if self.name.trim().is_empty() {
            return Err(ConfigError::MissingName);
        }
        if !is_valid_scheme(&self.redirect_scheme) {
            return Err(ConfigError::InvalidScheme(self.redirect_scheme));
        }
        CONFIG.set(self).map_err(|_| ConfigError::AlreadyInstalled)
    }

    /// The installed config, if any.
    pub fn get() -> Option<&'static Web3Config> {
        CONFIG.get()
    }
}

static CONFIG: OnceLock<Web3Config> = OnceLock::new();

/// RFC 3986: a letter, then letters, digits, `+`, `-` or `.`.
pub fn is_valid_scheme(scheme: &str) -> bool {
    let mut chars = scheme.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

/// A wallet app the plugin knows how to detect and open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KnownWallet {
    pub id: &'static str,
    pub name: &'static str,
    /// The URL scheme the wallet registers. Listed in the app's
    /// `LSApplicationQueriesSchemes` and Android `<queries>` so the app
    /// may check whether it is installed.
    pub scheme: &'static str,
    /// Its Android package, for `<queries>`.
    pub android_package: &'static str,
}

/// The wallets the plugin knows. Their schemes and packages are in the
/// plugin's manifest metadata (see `Cargo.toml`); keep the two in step.
pub const KNOWN_WALLETS: &[KnownWallet] = &[
    KnownWallet {
        id: "metamask",
        name: "MetaMask",
        scheme: "metamask",
        android_package: "io.metamask",
    },
    KnownWallet {
        id: "trust",
        name: "Trust Wallet",
        scheme: "trust",
        android_package: "com.wallet.crypto.trustapp",
    },
    KnownWallet {
        id: "rainbow",
        name: "Rainbow",
        scheme: "rainbow",
        android_package: "me.rainbow",
    },
    KnownWallet {
        id: "coinbase",
        name: "Coinbase Wallet",
        scheme: "cbwallet",
        android_package: "org.toshi",
    },
    KnownWallet {
        id: "phantom",
        name: "Phantom",
        scheme: "phantom",
        android_package: "app.phantom",
    },
    KnownWallet {
        id: "solflare",
        name: "Solflare",
        scheme: "solflare",
        android_package: "com.solflare.mobile",
    },
    KnownWallet {
        id: "lobstr",
        name: "LOBSTR",
        scheme: "lobstr",
        android_package: "com.lobstr.client",
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    fn schemes(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn accepts_a_registered_scheme() {
        let config = Web3Config::new("Example", "example");
        assert_eq!(config.validate(&schemes(&["other", "Example"])), Ok(()));
    }

    #[test]
    fn rejects_an_unregistered_scheme() {
        let config = Web3Config::new("Example", "example");
        let err = config.validate(&schemes(&["other"])).unwrap_err();
        assert!(matches!(err, ConfigError::SchemeNotRegistered { .. }));
        assert!(err.to_string().contains("url_schemes"));
    }

    #[test]
    fn rejects_bad_names_schemes_and_wallets() {
        let ok = schemes(&["example"]);
        assert_eq!(
            Web3Config::new(" ", "example").validate(&ok),
            Err(ConfigError::MissingName)
        );
        assert_eq!(
            Web3Config::new("Example", "1example").validate(&ok),
            Err(ConfigError::InvalidScheme("1example".into()))
        );
        assert_eq!(
            Web3Config::new("Example", "example")
                .wallets(["nope"])
                .validate(&ok),
            Err(ConfigError::UnknownWallet("nope".into()))
        );
    }

    #[test]
    fn lists_the_chosen_wallets() {
        let all = Web3Config::new("Example", "example");
        assert_eq!(all.known_wallets().len(), KNOWN_WALLETS.len());
        let some = all.wallets(["phantom"]);
        assert_eq!(some.known_wallets()[0].name, "Phantom");
        assert_eq!(some.known_wallets().len(), 1);
    }
}

#[cfg(test)]
mod manifest_tests {
    use super::KNOWN_WALLETS;

    /// The plugin metadata in Cargo.toml lists every known wallet.
    #[test]
    fn cargo_toml_lists_every_known_wallet() {
        let manifest = include_str!("../Cargo.toml");
        for wallet in KNOWN_WALLETS {
            assert!(
                manifest.contains(&format!("\"{}\"", wallet.scheme)),
                "{} scheme missing from LSApplicationQueriesSchemes",
                wallet.id
            );
            assert!(
                manifest.contains(&format!("android:name=\"{}\"", wallet.android_package)),
                "{} package missing from queries",
                wallet.id
            );
        }
    }
}
