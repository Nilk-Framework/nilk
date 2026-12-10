//! nilk-stellar against the `stellar/quickstart` container's standalone
//! network (#78). Ignored unless run by `scripts/web3-local-chains.sh
//! test`, which sets `NILK_HORIZON_URL`.

use nilk_stellar::{HorizonClient, StellarAsset, prepare_payment, simulate, summarize};
use nilk_web3::address::stellar::{StellarAccount, encode};
use nilk_web3::rpc::{HttpRequest, default_transport};
use nilk_web3::{AccountId, ChainId, SignRequest, TransactionPayload, TxAction};

fn url() -> String {
    std::env::var("NILK_HORIZON_URL").expect("NILK_HORIZON_URL (see scripts/web3-local-chains.sh)")
}

fn chain() -> ChainId {
    ChainId::new("stellar", "local").unwrap()
}

/// A `G…` address from `seed` (any 32 bytes are a valid key to fund).
fn address(seed: u8) -> String {
    encode(&StellarAccount::Account([seed; 32]))
}

async fn fund(account: &str) {
    let response = default_transport()
        .send(HttpRequest::get(format!(
            "{}/friendbot?addr={account}",
            url()
        )))
        .await
        .unwrap();
    assert!(response.status < 300, "friendbot: {}", response.status);
}

async fn payment(from: &str, to: &str, stroops: i64) -> TransactionPayload {
    let client = HorizonClient::new(chain(), url()).unwrap();
    let account = AccountId::new(chain(), from).unwrap();
    match prepare_payment(
        client,
        account,
        to.to_owned(),
        StellarAsset::Native,
        stroops,
    )
    .await
    .unwrap()
    {
        SignRequest::Transaction { transaction, .. } => transaction,
        other => panic!("not a transaction: {other:?}"),
    }
}

#[tokio::test]
#[ignore = "needs the Stellar quickstart: scripts/web3-local-chains.sh test"]
async fn a_payment_between_funded_accounts_checks_out() {
    let (from, to) = (address(1), address(2));
    fund(&from).await;
    fund(&to).await;
    let payload = payment(&from, &to, 10_000_000).await;
    let summary = summarize(&chain(), &payload).unwrap();
    assert!(matches!(summary.actions[0], TxAction::Transfer { .. }));
    let client = HorizonClient::new(chain(), url()).unwrap();
    client.check_network().await.unwrap();
    let simulation = simulate(&client, &payload).await.unwrap();
    assert!(simulation.success, "{simulation:?}");
}

#[tokio::test]
#[ignore = "needs the Stellar quickstart: scripts/web3-local-chains.sh test"]
async fn a_payment_to_a_missing_account_is_flagged() {
    let from = address(3);
    fund(&from).await;
    let payload = payment(&from, &address(4), 10_000_000).await;
    let client = HorizonClient::new(chain(), url()).unwrap();
    let simulation = simulate(&client, &payload).await.unwrap();
    assert!(!simulation.success, "{simulation:?}");
}
