//! [`SolanaWallet`]: one connector id for Solana on every platform (#59).
//! Mobile Wallet Adapter on Android; WalletConnect's `solana` namespace
//! elsewhere, since iOS has no MWA.

use nilk_walletconnect::WalletConnect;
use nilk_web3::wallet::BoxFuture;
use nilk_web3::{
    ChainId, ConnectRequest, Connector, Namespace, Session, SignRequest, SignResponse,
    WalletEvents, Web3Error,
};

use crate::connector::SolanaMwa;

/// The id of the [`SolanaWallet`] connector.
pub const SOLANA_CONNECTOR_ID: &str = "solana";

/// The way a [`SolanaWallet`] reaches wallets.
#[derive(Clone)]
pub enum SolanaRoute {
    /// Mobile Wallet Adapter (Android).
    Mwa(SolanaMwa),
    /// WalletConnect (iOS, and anywhere else).
    WalletConnect(WalletConnect),
}

/// A [`Connector`] with id `"solana"` that picks the path for the
/// platform: [`SolanaMwa`] on Android, [`WalletConnect`] (Phantom,
/// Solflare, ... through its `solana` namespace) on iOS. Apps connect
/// with `wallet.connect("solana", ...)` on both.
///
/// Sessions it returns name `"solana"` as their connector.
#[derive(Clone)]
pub struct SolanaWallet {
    route: SolanaRoute,
}

impl SolanaWallet {
    /// The connector for this platform. `project_id` is the WalletConnect
    /// (Reown) project id, used where there is no MWA.
    pub fn new(project_id: impl Into<String>) -> SolanaWallet {
        if cfg!(target_os = "android") {
            SolanaWallet::with_route(SolanaRoute::Mwa(SolanaMwa::new()))
        } else {
            SolanaWallet::with_route(SolanaRoute::WalletConnect(WalletConnect::new(project_id)))
        }
    }

    /// The connector over a given route (in tests, or to force one).
    pub fn with_route(route: SolanaRoute) -> SolanaWallet {
        SolanaWallet { route }
    }

    /// The route it takes.
    pub fn route(&self) -> &SolanaRoute {
        &self.route
    }

    /// The WalletConnect connector, when that is the route: to pick the
    /// wallet app it opens ([`WalletConnect::set_wallet_app`]) or show
    /// its pairing URI.
    pub fn walletconnect(&self) -> Option<&WalletConnect> {
        match &self.route {
            SolanaRoute::WalletConnect(wc) => Some(wc),
            SolanaRoute::Mwa(_) => None,
        }
    }

    /// The MWA connector, when that is the route.
    pub fn mwa(&self) -> Option<&SolanaMwa> {
        match &self.route {
            SolanaRoute::Mwa(mwa) => Some(mwa),
            SolanaRoute::WalletConnect(_) => None,
        }
    }

    fn inner(&self) -> &dyn Connector {
        match &self.route {
            SolanaRoute::Mwa(mwa) => mwa,
            SolanaRoute::WalletConnect(wc) => wc,
        }
    }
}

/// Only `solana` chains: the WalletConnect route would ask for others
/// too.
fn solana_only(request: &ConnectRequest) -> Result<ConnectRequest, Web3Error> {
    if let Some(other) = request
        .chains
        .iter()
        .find(|c| c.namespace() != Namespace::SOLANA)
    {
        return Err(Web3Error::UnsupportedChain(other.clone()));
    }
    let mut request = request.clone();
    request
        .optional_chains
        .retain(|c| c.namespace() == Namespace::SOLANA);
    Ok(request)
}

impl Connector for SolanaWallet {
    fn id(&self) -> &str {
        SOLANA_CONNECTOR_ID
    }

    fn name(&self) -> &str {
        "Solana wallet"
    }

    fn namespaces(&self) -> Vec<Namespace> {
        vec![Namespace::new(Namespace::SOLANA).expect("valid namespace")]
    }

    fn connect(&self, request: ConnectRequest) -> BoxFuture<'_, Result<Session, Web3Error>> {
        Box::pin(async move {
            let request = solana_only(&request)?;
            let mut session = self.inner().connect(request).await?;
            session.connector = SOLANA_CONNECTOR_ID.to_owned();
            Ok(session)
        })
    }

    fn disconnect(&self, session: Session) -> BoxFuture<'_, Result<(), Web3Error>> {
        self.inner().disconnect(session)
    }

    fn request(
        &self,
        session: Session,
        request: SignRequest,
    ) -> BoxFuture<'_, Result<SignResponse, Web3Error>> {
        self.inner().request(session, request)
    }

    fn switch_chain(
        &self,
        session: Session,
        chain: ChainId,
    ) -> BoxFuture<'_, Result<Session, Web3Error>> {
        Box::pin(async move {
            let mut session = self.inner().switch_chain(session, chain).await?;
            session.connector = SOLANA_CONNECTOR_ID.to_owned();
            Ok(session)
        })
    }

    fn events(&self) -> WalletEvents {
        self.inner().events()
    }

    fn app_resumed(&self) {
        self.inner().app_resumed();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_only_solana_chains() {
        let request = ConnectRequest::new([ChainId::SOLANA])
            .optional([ChainId::ETHEREUM, ChainId::SOLANA_DEVNET]);
        let request = solana_only(&request).unwrap();
        assert_eq!(request.optional_chains, [ChainId::SOLANA_DEVNET]);
        assert_eq!(
            solana_only(&ConnectRequest::new([ChainId::ETHEREUM])).unwrap_err(),
            Web3Error::UnsupportedChain(ChainId::ETHEREUM)
        );
    }

    #[test]
    fn walletconnect_off_android() {
        let wallet = SolanaWallet::new("project");
        assert_eq!(wallet.id(), "solana");
        if cfg!(target_os = "android") {
            assert!(wallet.mwa().is_some());
        } else {
            assert!(wallet.walletconnect().is_some());
        }
    }
}
