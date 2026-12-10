//! nilk-solana against solana-test-validator (#78). Ignored unless run by
//! `scripts/web3-local-chains.sh test`, which sets `NILK_SOLANA_RPC`.

use std::time::Duration;

use nilk_solana::{Pubkey, SolanaClient, prepare_sol_transfer, simulate, summarize};
use nilk_web3::rpc::JsonRpc;
use nilk_web3::{AccountId, ChainId, SignRequest, TransactionPayload, TxAction};

fn url() -> String {
    std::env::var("NILK_SOLANA_RPC").expect("NILK_SOLANA_RPC (see scripts/web3-local-chains.sh)")
}

/// The validator's chain: `solana:` and its genesis hash's first 32
/// characters, as CAIP-2 has it.
async fn chain() -> ChainId {
    let genesis: String = JsonRpc::new(url())
        .call("getGenesisHash", ())
        .await
        .unwrap();
    ChainId::new("solana", &genesis[..32]).unwrap()
}

/// A fresh address (any 32 bytes make a valid address to send to).
fn address(seed: u8) -> Pubkey {
    let mut bytes = [seed; 32];
    bytes[0] = 7;
    Pubkey(bytes)
}

async fn funded(client: &SolanaClient, key: Pubkey) {
    let signature: String = JsonRpc::new(url())
        .call("requestAirdrop", (key.to_string(), 2_000_000_000u64))
        .await
        .unwrap();
    client
        .confirm(&signature, Duration::from_secs(30))
        .await
        .unwrap();
}

async fn transfer(client: &SolanaClient, from: Pubkey, lamports: u64) -> TransactionPayload {
    let account = AccountId::new(client.chain().clone(), &from.to_string()).unwrap();
    match prepare_sol_transfer(client.clone(), account, address(9), lamports)
        .await
        .unwrap()
    {
        SignRequest::Transaction { transaction, .. } => transaction,
        other => panic!("not a transaction: {other:?}"),
    }
}

#[tokio::test]
#[ignore = "needs solana-test-validator: scripts/web3-local-chains.sh test"]
async fn a_funded_transfer_simulates() {
    let client = SolanaClient::new(chain().await, url()).unwrap();
    let payer = address(1);
    funded(&client, payer).await;
    assert!(client.balance(&payer).await.unwrap() >= 2_000_000_000);
    let payload = transfer(&client, payer, 1_000_000).await;
    let summary = summarize(client.chain(), &payload).unwrap();
    assert!(matches!(summary.actions[0], TxAction::Transfer { .. }));
    let simulation = simulate(&client, &payload).await.unwrap();
    assert!(simulation.success, "{simulation:?}");
}

#[tokio::test]
#[ignore = "needs solana-test-validator: scripts/web3-local-chains.sh test"]
async fn an_unfunded_transfer_is_flagged() {
    let client = SolanaClient::new(chain().await, url()).unwrap();
    let payload = transfer(&client, address(2), 1_000_000).await;
    let simulation = simulate(&client, &payload).await.unwrap();
    assert!(!simulation.success, "{simulation:?}");
}
