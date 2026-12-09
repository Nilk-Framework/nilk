//! The instructions transfers need: system transfer, associated token
//! account creation, and SPL `transfer_checked`.

use crate::message::{AccountMeta, Instruction};
use crate::pubkey::{Pubkey, programs};

/// Sends `lamports` from `from` to `to` (the system program's `Transfer`).
pub fn transfer(from: &Pubkey, to: &Pubkey, lamports: u64) -> Instruction {
    let mut data = 2u32.to_le_bytes().to_vec();
    data.extend(lamports.to_le_bytes());
    Instruction {
        program_id: programs::system(),
        accounts: vec![
            AccountMeta::writable(*from, true),
            AccountMeta::writable(*to, false),
        ],
        data,
    }
}

/// Creates `owner`'s associated token account for `mint`, paid by
/// `payer`; does nothing if it exists (`CreateIdempotent`).
pub fn create_associated_token_account(
    payer: &Pubkey,
    account: &Pubkey,
    owner: &Pubkey,
    mint: &Pubkey,
    token_program: &Pubkey,
) -> Instruction {
    Instruction {
        program_id: programs::associated_token(),
        accounts: vec![
            AccountMeta::writable(*payer, true),
            AccountMeta::writable(*account, false),
            AccountMeta::readonly(*owner, false),
            AccountMeta::readonly(*mint, false),
            AccountMeta::readonly(programs::system(), false),
            AccountMeta::readonly(*token_program, false),
        ],
        data: vec![1],
    }
}

/// Moves `amount` base units of `mint` between token accounts
/// (`TransferChecked`: the program checks the mint and decimals).
pub fn transfer_checked(
    token_program: &Pubkey,
    source: &Pubkey,
    mint: &Pubkey,
    destination: &Pubkey,
    owner: &Pubkey,
    amount: u64,
    decimals: u8,
) -> Instruction {
    let mut data = vec![12];
    data.extend(amount.to_le_bytes());
    data.push(decimals);
    Instruction {
        program_id: *token_program,
        accounts: vec![
            AccountMeta::writable(*source, false),
            AccountMeta::readonly(*mint, false),
            AccountMeta::writable(*destination, false),
            AccountMeta::readonly(*owner, true),
        ],
        data,
    }
}
