//! Instructions, messages (legacy and v0) and unsigned transactions, in
//! Solana's wire format.

use nilk_web3::Web3Error;

use crate::pubkey::Pubkey;

/// An account an instruction uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AccountMeta {
    pub pubkey: Pubkey,
    pub is_signer: bool,
    pub is_writable: bool,
}

impl AccountMeta {
    pub fn writable(pubkey: Pubkey, is_signer: bool) -> AccountMeta {
        AccountMeta {
            pubkey,
            is_signer,
            is_writable: true,
        }
    }

    pub fn readonly(pubkey: Pubkey, is_signer: bool) -> AccountMeta {
        AccountMeta {
            pubkey,
            is_signer,
            is_writable: false,
        }
    }
}

/// A call to a program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instruction {
    pub program_id: Pubkey,
    pub accounts: Vec<AccountMeta>,
    pub data: Vec<u8>,
}

/// An address lookup table and the addresses it holds, for v0 messages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LookupTable {
    pub key: Pubkey,
    pub addresses: Vec<Pubkey>,
}

/// A 32-byte blockhash.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hash(pub [u8; 32]);

/// The accounts of a message, in the order Solana needs: writable
/// signers (the fee payer first), read-only signers, writable others,
/// read-only others.
fn order_accounts(payer: &Pubkey, instructions: &[Instruction]) -> Vec<AccountMeta> {
    let mut accounts: Vec<AccountMeta> = vec![AccountMeta::writable(*payer, true)];
    let mut add = |meta: AccountMeta| match accounts.iter_mut().find(|a| a.pubkey == meta.pubkey) {
        Some(a) => {
            a.is_signer |= meta.is_signer;
            a.is_writable |= meta.is_writable;
        }
        None => accounts.push(meta),
    };
    for ix in instructions {
        for meta in &ix.accounts {
            add(*meta);
        }
        add(AccountMeta::readonly(ix.program_id, false));
    }
    let payer = accounts.remove(0);
    let rank = |a: &AccountMeta| match (a.is_signer, a.is_writable) {
        (true, true) => 0,
        (true, false) => 1,
        (false, true) => 2,
        (false, false) => 3,
    };
    // A stable sort keeps first-appearance order within each group.
    accounts.sort_by_key(rank);
    accounts.insert(0, payer);
    accounts
}

/// Builds a legacy message, or a v0 one when `tables` is not empty (with
/// the accounts found in them loaded from the tables).
pub fn compile(
    payer: &Pubkey,
    instructions: &[Instruction],
    blockhash: Hash,
    tables: &[LookupTable],
) -> Result<Vec<u8>, Web3Error> {
    let accounts = order_accounts(payer, instructions);
    let programs: Vec<Pubkey> = instructions.iter().map(|ix| ix.program_id).collect();

    // v0: accounts that are neither signers nor invoked programs can come
    // from a table.
    let mut statics: Vec<AccountMeta> = Vec::new();
    let mut lookups: Vec<(Pubkey, Vec<u8>, Vec<u8>)> = tables
        .iter()
        .map(|t| (t.key, Vec::new(), Vec::new()))
        .collect();
    for meta in &accounts {
        let found = (!meta.is_signer && !programs.contains(&meta.pubkey))
            .then(|| {
                tables.iter().enumerate().find_map(|(t, table)| {
                    let i = table.addresses.iter().position(|a| *a == meta.pubkey)?;
                    Some((t, i))
                })
            })
            .flatten();
        match found {
            Some((t, i)) => {
                let i = u8::try_from(i)
                    .map_err(|_| Web3Error::InvalidRequest("lookup table index over 255".into()))?;
                if meta.is_writable {
                    lookups[t].1.push(i);
                } else {
                    lookups[t].2.push(i);
                }
            }
            None => statics.push(*meta),
        }
    }
    // Loaded writable accounts come table by table, then read-only ones.
    let mut writable_order = Vec::new();
    let mut readonly_order = Vec::new();
    for (t, (_, w, r)) in lookups.iter().enumerate() {
        writable_order.extend(w.iter().map(|&i| tables[t].addresses[i as usize]));
        readonly_order.extend(r.iter().map(|&i| tables[t].addresses[i as usize]));
    }
    let all_keys: Vec<Pubkey> = statics
        .iter()
        .map(|a| a.pubkey)
        .chain(writable_order)
        .chain(readonly_order)
        .collect();
    if all_keys.len() > 256 {
        return Err(Web3Error::InvalidRequest("more than 256 accounts".into()));
    }

    let mut out = Vec::new();
    if !tables.is_empty() {
        out.push(0x80); // version 0
    }
    let signers = statics.iter().filter(|a| a.is_signer).count();
    let readonly_signers = statics
        .iter()
        .filter(|a| a.is_signer && !a.is_writable)
        .count();
    let readonly_others = statics
        .iter()
        .filter(|a| !a.is_signer && !a.is_writable)
        .count();
    out.extend([signers as u8, readonly_signers as u8, readonly_others as u8]);
    compact_len(&mut out, statics.len());
    for meta in &statics {
        out.extend(meta.pubkey.0);
    }
    out.extend(blockhash.0);
    compact_len(&mut out, instructions.len());
    for ix in instructions {
        let index = |key: &Pubkey| {
            all_keys
                .iter()
                .position(|k| k == key)
                .map(|i| i as u8)
                .expect("every account is listed")
        };
        out.push(index(&ix.program_id));
        compact_len(&mut out, ix.accounts.len());
        for meta in &ix.accounts {
            out.push(index(&meta.pubkey));
        }
        compact_len(&mut out, ix.data.len());
        out.extend(&ix.data);
    }
    if !tables.is_empty() {
        let used: Vec<&(Pubkey, Vec<u8>, Vec<u8>)> = lookups
            .iter()
            .filter(|(_, w, r)| !w.is_empty() || !r.is_empty())
            .collect();
        compact_len(&mut out, used.len());
        for (key, writable, readonly) in used {
            out.extend(key.0);
            compact_len(&mut out, writable.len());
            out.extend(writable);
            compact_len(&mut out, readonly.len());
            out.extend(readonly);
        }
    }
    Ok(out)
}

/// An unsigned transaction: a slot of zeros for each signature, then
/// `message`. Wallets fill in the signatures.
pub fn unsigned_transaction(message: &[u8]) -> Vec<u8> {
    // The header's first byte is the number of signatures (after the
    // version byte of a v0 message).
    let signers = if message[0] & 0x80 != 0 {
        message[1]
    } else {
        message[0]
    };
    let mut out = Vec::with_capacity(1 + 64 * signers as usize + message.len());
    compact_len(&mut out, signers as usize);
    out.resize(out.len() + 64 * signers as usize, 0);
    out.extend(message);
    out
}

/// Solana's "compact-u16" length: 7 bits a byte, low bits first.
pub fn compact_len(out: &mut Vec<u8>, mut n: usize) {
    loop {
        let byte = (n & 0x7f) as u8;
        n >>= 7;
        if n == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instructions::transfer;

    fn key(n: u8) -> Pubkey {
        Pubkey([n; 32])
    }

    #[test]
    fn compact_lengths() {
        for (n, bytes) in [
            (0, vec![0]),
            (127, vec![0x7f]),
            (128, vec![0x80, 0x01]),
            (16383, vec![0xff, 0x7f]),
            (16384, vec![0x80, 0x80, 0x01]),
        ] {
            let mut out = Vec::new();
            compact_len(&mut out, n);
            assert_eq!(out, bytes, "{n}");
        }
    }

    #[test]
    fn a_legacy_transfer_message() {
        let (from, to) = (key(1), key(2));
        let message = compile(&from, &[transfer(&from, &to, 5)], Hash([9; 32]), &[]).unwrap();
        // Header: 1 signer, 0 read-only signers, 1 read-only other (the
        // system program).
        assert_eq!(&message[..3], [1, 0, 1]);
        assert_eq!(message[3], 3); // three keys
        assert_eq!(&message[4..36], [1; 32]); // the payer first
        assert_eq!(&message[36..68], [2; 32]);
        assert_eq!(&message[68..100], [0; 32]); // the system program
        assert_eq!(&message[100..132], [9; 32]); // the blockhash
        // One instruction: program 2, accounts [0, 1], 12 bytes of data.
        assert_eq!(&message[132..138], [1, 2, 2, 0, 1, 12]);
        assert_eq!(&message[138..142], [2, 0, 0, 0]); // Transfer
        assert_eq!(&message[142..150], 5u64.to_le_bytes());
        assert_eq!(message.len(), 150);

        let tx = unsigned_transaction(&message);
        assert_eq!(tx[0], 1);
        assert_eq!(&tx[1..65], [0; 64]);
        assert_eq!(&tx[65..], &message[..]);
    }

    #[test]
    fn a_v0_message_loads_accounts_from_a_table() {
        let (from, to) = (key(1), key(2));
        let table = LookupTable {
            key: key(7),
            addresses: vec![key(5), to],
        };
        let message = compile(&from, &[transfer(&from, &to, 5)], Hash([9; 32]), &[table]).unwrap();
        assert_eq!(message[0], 0x80);
        // Static keys: the payer and the system program.
        assert_eq!(&message[1..4], [1, 0, 1]);
        assert_eq!(message[4], 2);
        // The instruction: program 1, accounts [0, 2] (2: the first
        // loaded writable account).
        let ix = 4 + 1 + 64 + 32;
        assert_eq!(message[ix], 1);
        assert_eq!(&message[ix + 1..ix + 5], [1, 2, 0, 2]);
        // One lookup: table 7, writable index 1, no read-only ones.
        let lookups = ix + 1 + 4 + 1 + 12;
        assert_eq!(message[lookups], 1);
        assert_eq!(&message[lookups + 1..lookups + 33], [7; 32]);
        assert_eq!(&message[lookups + 33..], [1, 1, 0]);
    }
}
