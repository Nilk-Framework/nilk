//! Transfers (#57): built from the chain, then signed and sent by the
//! wallet.

use nilk_web3::{AccountId, SignRequest, TransactionPayload, Web3Error};

use crate::client::SolanaClient;
use crate::instructions::{create_associated_token_account, transfer, transfer_checked};
use crate::message::{Instruction, compile, unsigned_transaction};
use crate::pubkey::{Pubkey, associated_token_address};
use crate::pubkey_of;

/// A transaction of `instructions` paid by `from`, as a request for the
/// wallet to sign and send. With `lookup_tables` it is a v0 transaction
/// that loads accounts from them; without, a legacy one.
///
/// Give it to `UseSign::send_with` or `Wallet::sign_after` in a press
/// handler.
pub async fn prepare_transaction(
    client: SolanaClient,
    from: AccountId,
    instructions: Vec<Instruction>,
    lookup_tables: Vec<Pubkey>,
) -> Result<SignRequest, Web3Error> {
    if from.chain() != client.chain() {
        return Err(Web3Error::UnsupportedChain(from.chain().clone()));
    }
    let payer = pubkey_of(&from)?;
    client.check_chain().await?;
    let mut tables = Vec::with_capacity(lookup_tables.len());
    for key in &lookup_tables {
        tables.push(client.lookup_table(key).await?);
    }
    let recent = client.latest_blockhash().await?;
    let message = compile(&payer, &instructions, recent.blockhash, &tables)?;
    Ok(SignRequest::Transaction {
        account: from,
        transaction: TransactionPayload::Bytes(unsigned_transaction(&message)),
        send: true,
    })
}

/// Sends `lamports` from `from` to `to`.
pub async fn prepare_sol_transfer(
    client: SolanaClient,
    from: AccountId,
    to: Pubkey,
    lamports: u64,
) -> Result<SignRequest, Web3Error> {
    let payer = pubkey_of(&from)?;
    prepare_transaction(
        client,
        from,
        vec![transfer(&payer, &to, lamports)],
        Vec::new(),
    )
    .await
}

/// Sends `amount` base units of token `mint` from `from` to `to` (a
/// wallet address: the tokens go to its associated token account, created
/// if missing, paid by `from`). Works with Token and Token-2022 mints.
pub async fn prepare_spl_transfer(
    client: SolanaClient,
    from: AccountId,
    mint: Pubkey,
    to: Pubkey,
    amount: u64,
) -> Result<SignRequest, Web3Error> {
    let owner = pubkey_of(&from)?;
    let (token_program, decimals) = client.mint(&mint).await?;
    let source = associated_token_address(&owner, &mint, &token_program);
    let destination = associated_token_address(&to, &mint, &token_program);
    let mut instructions = Vec::new();
    if client.account(&destination).await?.is_none() {
        instructions.push(create_associated_token_account(
            &owner,
            &destination,
            &to,
            &mint,
            &token_program,
        ));
    }
    instructions.push(transfer_checked(
        &token_program,
        &source,
        &mint,
        &destination,
        &owner,
        amount,
        decimals,
    ));
    prepare_transaction(client, from, instructions, Vec::new()).await
}
