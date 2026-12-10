//! Wallet apps that speak WalletConnect, and which are on the phone (#50).
//!
//! The list is bundled, so it works offline. Each wallet has the links
//! that open it with a pairing URI. Detection uses
//! [`nilk_url_launcher::can_open`]: a wallet counts as installed when its
//! URL scheme opens. Apps only see the apps they declare, so every scheme
//! here is also in `nilk-web3`'s manifest (`<queries>` on Android,
//! `LSApplicationQueriesSchemes` on iOS).
//!
//! The schemes and universal links are the ones the wallets publish for
//! WalletConnect deep links. They change: check each on a device (#49)
//! and when adding a wallet.

use nilk_web3::Namespace;

/// A wallet app.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct WalletInfo {
    /// A stable id, such as `"metamask"`.
    pub id: String,
    pub name: String,
    /// An image URL, if the app has one to show. Bundled entries have
    /// none: widgets show the name's initial.
    pub icon: Option<String>,
    /// The chain families it supports over WalletConnect.
    pub namespaces: Vec<String>,
    /// Its URL scheme, with `://`, such as `metamask://`.
    pub native: Option<String>,
    /// Its universal link base, such as `https://metamask.app.link`.
    pub universal: Option<String>,
    /// Its Android package name.
    pub android_package: Option<String>,
    /// Whether it's on this phone. `false` until checked with
    /// [`installed_wallets`].
    pub installed: bool,
}

impl WalletInfo {
    /// Whether it supports `namespace` (`eip155`, `solana`, `stellar`).
    pub fn supports(&self, namespace: &str) -> bool {
        self.namespaces.iter().any(|n| n == namespace)
    }

    /// The link that opens this wallet with `uri` (a `wc:` pairing URI):
    /// its scheme when it's installed, its universal link otherwise (which
    /// opens the app or its download page).
    pub fn connect_link(&self, uri: &str) -> Option<String> {
        let encoded = crate::relay::percent(uri);
        let native = self.native.as_ref().map(|n| format!("{n}wc?uri={encoded}"));
        let universal = self
            .universal
            .as_ref()
            .map(|u| format!("{}/wc?uri={encoded}", u.trim_end_matches('/')));
        if self.installed {
            native.or(universal)
        } else {
            universal.or(native)
        }
    }

    /// The link that brings this wallet to the front, for approving a
    /// request.
    pub fn open_link(&self) -> Option<String> {
        if self.installed {
            self.native.clone().or_else(|| self.universal.clone())
        } else {
            self.universal.clone().or_else(|| self.native.clone())
        }
    }
}

struct Entry {
    id: &'static str,
    name: &'static str,
    namespaces: &'static [&'static str],
    native: &'static str,
    universal: Option<&'static str>,
    android_package: &'static str,
}

const EVM: &str = Namespace::EIP155;
const SOL: &str = Namespace::SOLANA;
const XLM: &str = Namespace::STELLAR;

const ENTRIES: &[Entry] = &[
    Entry {
        id: "metamask",
        name: "MetaMask",
        namespaces: &[EVM],
        native: "metamask://",
        universal: Some("https://metamask.app.link"),
        android_package: "io.metamask",
    },
    Entry {
        id: "trust",
        name: "Trust Wallet",
        namespaces: &[EVM, SOL],
        native: "trust://",
        universal: Some("https://link.trustwallet.com"),
        android_package: "com.wallet.crypto.trustapp",
    },
    Entry {
        id: "rainbow",
        name: "Rainbow",
        namespaces: &[EVM],
        native: "rainbow://",
        universal: Some("https://rnbwapp.com"),
        android_package: "me.rainbow",
    },
    Entry {
        id: "coinbase",
        name: "Coinbase Wallet",
        namespaces: &[EVM, SOL],
        native: "cbwallet://",
        universal: Some("https://go.cb-w.com"),
        android_package: "org.toshi",
    },
    Entry {
        id: "phantom",
        name: "Phantom",
        namespaces: &[SOL, EVM],
        native: "phantom://",
        universal: Some("https://phantom.app/ul"),
        android_package: "app.phantom",
    },
    Entry {
        id: "solflare",
        name: "Solflare",
        namespaces: &[SOL],
        native: "solflare://",
        universal: Some("https://solflare.com/ul"),
        android_package: "com.solflare.mobile",
    },
    Entry {
        id: "lobstr",
        name: "LOBSTR",
        namespaces: &[XLM],
        native: "lobstr://",
        universal: None,
        android_package: "com.lobstr.client",
    },
];

/// Every bundled wallet, none marked installed.
pub fn wallets() -> Vec<WalletInfo> {
    ENTRIES
        .iter()
        .map(|e| WalletInfo {
            id: e.id.into(),
            name: e.name.into(),
            icon: None,
            namespaces: e.namespaces.iter().map(|n| (*n).into()).collect(),
            native: Some(e.native.into()),
            universal: e.universal.map(Into::into),
            android_package: Some(e.android_package.into()),
            installed: false,
        })
        .collect()
}

/// The wallet with `id`, if bundled.
pub fn wallet(id: &str) -> Option<WalletInfo> {
    wallets().into_iter().find(|w| w.id == id)
}

/// Every bundled wallet, with `installed` checked on this phone, the
/// installed ones first. Where the check fails (no plugin, as in tests),
/// wallets count as not installed.
pub async fn installed_wallets() -> Vec<WalletInfo> {
    let mut list = wallets();
    for wallet in &mut list {
        if let Some(native) = &wallet.native {
            wallet.installed = nilk_url_launcher::can_open(native).await.unwrap_or(false);
        }
    }
    sort_installed_first(&mut list);
    list
}

impl From<WalletInfo> for nilk_web3::WalletOption {
    /// The entry a [`nilk_web3::WalletSheet`] shows, reached through
    /// `"walletconnect"`.
    fn from(w: WalletInfo) -> nilk_web3::WalletOption {
        let mut option = nilk_web3::WalletOption::new(w.id, w.name).installed(w.installed);
        option.icon = w.icon;
        option
    }
}

/// [`installed_wallets`] that support `namespace` (all, if empty), as
/// [`nilk_web3::WalletSheet`] entries.
pub async fn wallet_options(namespace: &str) -> Vec<nilk_web3::WalletOption> {
    installed_wallets()
        .await
        .into_iter()
        .filter(|w| namespace.is_empty() || w.supports(namespace))
        .map(Into::into)
        .collect()
}

/// Installed wallets first; otherwise the bundled order.
pub fn sort_installed_first(list: &mut [WalletInfo]) {
    list.sort_by_key(|w| !w.installed);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_wallet_has_a_scheme_and_package() {
        let list = wallets();
        assert!(list.len() >= 5);
        for w in &list {
            assert!(w.native.as_ref().unwrap().ends_with("://"), "{}", w.id);
            assert!(w.android_package.is_some(), "{}", w.id);
            assert!(!w.namespaces.is_empty(), "{}", w.id);
        }
    }

    #[test]
    fn links_carry_the_encoded_uri() {
        let mut w = wallet("metamask").unwrap();
        let uri = "wc:abc@2?relay-protocol=irn&symKey=01";
        assert_eq!(
            w.connect_link(uri).unwrap(),
            "https://metamask.app.link/wc?uri=wc%3Aabc%402%3Frelay-protocol%3Dirn%26symKey%3D01"
        );
        w.installed = true;
        assert!(
            w.connect_link(uri)
                .unwrap()
                .starts_with("metamask://wc?uri=wc%3A")
        );
    }

    #[test]
    fn installed_come_first() {
        let mut list = wallets();
        list[3].installed = true;
        let id = list[3].id.clone();
        sort_installed_first(&mut list);
        assert_eq!(list[0].id, id);
        assert_eq!(list[1].id, "metamask");
    }

    #[test]
    fn filters_by_namespace() {
        let solana: Vec<String> = wallets()
            .into_iter()
            .filter(|w| w.supports(Namespace::SOLANA))
            .map(|w| w.id)
            .collect();
        assert!(solana.contains(&"phantom".to_owned()));
        assert!(!solana.contains(&"metamask".to_owned()));
    }
}
