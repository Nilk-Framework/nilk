//! nilk-evm against anvil (#78). Ignored unless run by
//! `scripts/web3-local-chains.sh test`, which sets `NILK_EVM_RPC`.

use nilk_evm::{Address, EvmClient, U256, simulate, summarize};
use nilk_web3::{ChainId, TransactionPayload, TxAction};
use serde_json::json;

/// anvil's first funded account.
const FUNDED: &str = "0xf39Fd6e51aad88F6F4ce6aB8827279cffFb92266";
/// An address with nothing on it.
const EMPTY: &str = "0x000000000000000000000000000000000000dEaD";

fn client() -> EvmClient {
    let url =
        std::env::var("NILK_EVM_RPC").expect("NILK_EVM_RPC (see scripts/web3-local-chains.sh)");
    EvmClient::new(ChainId::evm(31337), url).unwrap()
}

fn transfer(from: &str, to: &str, wei: U256) -> TransactionPayload {
    TransactionPayload::Json(json!({
        "from": from,
        "to": to,
        "value": format!("{wei:#x}"),
    }))
}

#[tokio::test]
#[ignore = "needs anvil: scripts/web3-local-chains.sh test"]
async fn reads_the_chain_and_a_balance() {
    let client = client();
    assert_eq!(client.chain_id().await.unwrap(), 31337);
    let funded: Address = FUNDED.parse().unwrap();
    assert!(client.balance(funded).await.unwrap() > U256::ZERO);
}

#[tokio::test]
#[ignore = "needs anvil: scripts/web3-local-chains.sh test"]
async fn a_good_transfer_simulates() {
    let payload = transfer(FUNDED, EMPTY, U256::from(10u64).pow(U256::from(18u64)));
    let summary = summarize(&ChainId::evm(31337), &payload).unwrap();
    assert!(matches!(summary.actions[0], TxAction::Transfer { .. }));
    let simulation = simulate(&client(), &payload).await.unwrap();
    assert!(simulation.success, "{simulation:?}");
    assert_eq!(simulation.units, Some(21_000));
}

#[tokio::test]
#[ignore = "needs anvil: scripts/web3-local-chains.sh test"]
async fn a_failing_transfer_is_flagged() {
    // The empty account can't pay 1 ETH.
    let payload = transfer(EMPTY, FUNDED, U256::from(10u64).pow(U256::from(18u64)));
    let simulation = simulate(&client(), &payload).await.unwrap();
    assert!(!simulation.success, "{simulation:?}");
    assert!(simulation.error.is_some());
}
