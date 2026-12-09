//! Payments and trustlines (#61): built from Horizon, signed by the
//! wallet, submitted to Horizon.

use std::time::{SystemTime, UNIX_EPOCH};

use nilk::UserAction;
use nilk_web3::{AccountId, SignRequest, SignResponse, TransactionPayload, Wallet, Web3Error};

use crate::horizon::{HorizonClient, Submitted};
use crate::xdr::{Operation, StellarAsset, Transaction};

/// How long a built transaction stays valid: five minutes, so one the
/// user never approves can't be submitted later.
const VALID_FOR_SECS: u64 = 300;

/// A transaction of `operations` from `from`, as a request for the wallet
/// to sign (not send: [`sign_and_submit`] submits it, to read Horizon's
/// result codes).
///
/// Checks that `from` is on the client's network and that Horizon is on
/// it too, then reads the sequence number and the base fee.
pub async fn prepare(
    client: HorizonClient,
    from: AccountId,
    operations: Vec<Operation>,
    memo: Option<String>,
) -> Result<SignRequest, Web3Error> {
    if from.chain() != client.chain() {
        return Err(Web3Error::UnsupportedChain(from.chain().clone()));
    }
    client.check_network().await?;
    let account = client.account(from.address()).await?.ok_or_else(|| {
        Web3Error::InvalidRequest(format!(
            "{} has no account on {} yet",
            from.address(),
            from.chain()
        ))
    })?;
    let fee = client
        .base_fee()
        .await?
        .saturating_mul(operations.len() as u32);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let tx = Transaction {
        source: from.address().to_owned(),
        fee,
        sequence: account.sequence + 1,
        time_bounds: Some((0, now + VALID_FOR_SECS)),
        memo,
        operations,
    };
    Ok(SignRequest::Transaction {
        account: from,
        transaction: TransactionPayload::Bytes(tx.to_envelope_xdr()?),
        send: false,
    })
}

/// Sends `amount` stroops of `asset` from `from` to `to` (`G…` or `M…`).
pub async fn prepare_payment(
    client: HorizonClient,
    from: AccountId,
    to: String,
    asset: StellarAsset,
    amount: i64,
) -> Result<SignRequest, Web3Error> {
    if amount <= 0 {
        return Err(Web3Error::InvalidRequest(
            "the amount must be positive".into(),
        ));
    }
    let op = Operation::Payment {
        destination: to,
        asset,
        amount,
    };
    prepare(client, from, vec![op], None).await
}

/// Lets `from` hold `asset` up to `limit` stroops (`i64::MAX` for no
/// limit); a limit of 0 removes the trustline.
pub async fn prepare_change_trust(
    client: HorizonClient,
    from: AccountId,
    asset: StellarAsset,
    limit: i64,
) -> Result<SignRequest, Web3Error> {
    prepare(
        client,
        from,
        vec![Operation::ChangeTrust { asset, limit }],
        None,
    )
    .await
}

/// Creates account `to` with `starting_balance` stroops of lumens.
pub async fn prepare_create_account(
    client: HorizonClient,
    from: AccountId,
    to: String,
    starting_balance: i64,
) -> Result<SignRequest, Web3Error> {
    let op = Operation::CreateAccount {
        destination: to,
        starting_balance,
    };
    prepare(client, from, vec![op], None).await
}

/// Signs the transaction `prepare` makes with the wallet (checking
/// `action` first), then submits it to `client`'s Horizon, which is
/// checked against the network again.
pub fn sign_and_submit(
    wallet: &Wallet,
    action: UserAction,
    client: HorizonClient,
    prepare: impl Future<Output = Result<SignRequest, Web3Error>> + Send + 'static,
) -> impl Future<Output = Result<Submitted, Web3Error>> + Send + 'static {
    let signing = wallet.sign_after(action, prepare);
    async move {
        match signing.await? {
            SignResponse::SignedTransaction(envelope) => client.submit(&envelope).await,
            other => Err(Web3Error::Other(format!(
                "the wallet answered with {} instead of a signed transaction",
                match other {
                    SignResponse::Signature(_) => "a signature",
                    SignResponse::TransactionHash(_) => "a transaction hash",
                    _ => "something else",
                }
            ))),
        }
    }
}
