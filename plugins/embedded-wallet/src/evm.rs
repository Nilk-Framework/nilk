//! EVM signing: `personal_sign` (EIP-191), typed data (EIP-712) and
//! EIP-1559 transactions.

use std::str::FromStr;

use alloy_dyn_abi::TypedData;
use alloy_primitives::{Address, B256, Bytes, U256};
use alloy_rlp::{BufMut, Encodable, Header};
use k256::ecdsa::SigningKey;
use nilk_web3::Web3Error;
use serde_json::Value;
use tiny_keccak::{Hasher, Keccak};

use crate::encoding::{from_hex, hex};

/// Keccak-256 of `parts`, one after the other.
pub(crate) fn keccak256(parts: &[&[u8]]) -> [u8; 32] {
    let mut hasher = Keccak::v256();
    for part in parts {
        hasher.update(part);
    }
    let mut out = [0u8; 32];
    hasher.finalize(&mut out);
    out
}

/// The checksummed (EIP-55) address of `key`.
pub(crate) fn address(key: &SigningKey) -> String {
    let point = key.verifying_key().to_sec1_point(false);
    let hash = keccak256(&[&point.as_bytes()[1..]]);
    let lower = format!("0x{}", hex(&hash[12..]));
    nilk_web3::address::evm::to_checksum(&lower).unwrap_or(lower)
}

/// A recoverable signature: `r`, `s`, and whether `R`'s y is odd.
pub(crate) struct RecoverableSignature {
    pub(crate) r: [u8; 32],
    pub(crate) s: [u8; 32],
    pub(crate) y_odd: bool,
}

impl RecoverableSignature {
    /// `r ‖ s ‖ v`, with `v` 27 or 28, as `personal_sign` and
    /// `eth_signTypedData_v4` answer.
    pub(crate) fn to_rsv(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(65);
        out.extend(self.r);
        out.extend(self.s);
        out.push(27 + u8::from(self.y_odd));
        out
    }
}

/// Signs a 32-byte hash (low `s`, RFC 6979 nonce).
pub(crate) fn sign_hash(
    key: &SigningKey,
    hash: &[u8; 32],
) -> Result<RecoverableSignature, Web3Error> {
    let (signature, recovery) = key.sign_prehash_recoverable(hash);
    if recovery.is_x_reduced() {
        // About 2^-128 likely; Ethereum's `v` can't express it.
        return Err(Web3Error::Other("unrepresentable signature".into()));
    }
    let (r, s) = signature.split_bytes();
    Ok(RecoverableSignature {
        r: r.into(),
        s: s.into(),
        y_odd: recovery.is_y_odd(),
    })
}

/// The EIP-191 hash `personal_sign` signs.
pub(crate) fn personal_message_hash(message: &[u8]) -> [u8; 32] {
    let prefix = format!("\x19Ethereum Signed Message:\n{}", message.len());
    keccak256(&[prefix.as_bytes(), message])
}

/// `personal_sign`: 65 bytes, `r ‖ s ‖ v`.
pub(crate) fn personal_sign(key: &SigningKey, message: &[u8]) -> Result<Vec<u8>, Web3Error> {
    Ok(sign_hash(key, &personal_message_hash(message))?.to_rsv())
}

/// The EIP-712 signing hash of `data`: the typed-data object, or a string
/// of its JSON (as `eth_signTypedData_v4` takes).
pub(crate) fn typed_data_hash(data: &Value) -> Result<[u8; 32], Web3Error> {
    let typed: TypedData = match data {
        Value::String(text) => serde_json::from_str(text),
        other => serde_json::from_value(other.clone()),
    }
    .map_err(|e| Web3Error::InvalidRequest(format!("not EIP-712 typed data: {e}")))?;
    let hash = typed
        .eip712_signing_hash()
        .map_err(|e| Web3Error::InvalidRequest(format!("EIP-712: {e}")))?;
    Ok(hash.0)
}

/// `eth_signTypedData_v4`: 65 bytes, `r ‖ s ‖ v`.
pub(crate) fn sign_typed_data(key: &SigningKey, data: &Value) -> Result<Vec<u8>, Web3Error> {
    Ok(sign_hash(key, &typed_data_hash(data)?)?.to_rsv())
}

// ---------------------------------------------------------------------------
// EIP-1559

/// An EIP-1559 (type 2) transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Eip1559 {
    pub(crate) chain_id: u64,
    pub(crate) nonce: u64,
    pub(crate) max_priority_fee_per_gas: U256,
    pub(crate) max_fee_per_gas: U256,
    pub(crate) gas: u64,
    /// `None` creates a contract.
    pub(crate) to: Option<Address>,
    pub(crate) value: U256,
    pub(crate) data: Bytes,
    pub(crate) access_list: Vec<AccessItem>,
}

/// One entry of an EIP-2930 access list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AccessItem {
    pub(crate) address: Address,
    pub(crate) storage_keys: Vec<B256>,
}

impl Encodable for AccessItem {
    fn encode(&self, out: &mut dyn BufMut) {
        let payload_length = self.address.length() + self.storage_keys.length();
        Header {
            list: true,
            payload_length,
        }
        .encode(out);
        self.address.encode(out);
        self.storage_keys.encode(out);
    }

    fn length(&self) -> usize {
        let payload_length = self.address.length() + self.storage_keys.length();
        payload_length + alloy_rlp::length_of_length(payload_length)
    }
}

/// `to`: the address, or the empty string for a contract creation.
struct To(Option<Address>);

impl Encodable for To {
    fn encode(&self, out: &mut dyn BufMut) {
        match &self.0 {
            Some(address) => address.encode(out),
            None => out.put_u8(alloy_rlp::EMPTY_STRING_CODE),
        }
    }

    fn length(&self) -> usize {
        self.0.as_ref().map_or(1, Encodable::length)
    }
}

fn rlp_list(fields: &[&dyn Encodable]) -> Vec<u8> {
    let payload_length = fields.iter().map(|f| f.length()).sum();
    let mut out = Vec::with_capacity(payload_length + 4);
    Header {
        list: true,
        payload_length,
    }
    .encode(&mut out);
    for field in fields {
        field.encode(&mut out);
    }
    out
}

impl Eip1559 {
    /// Reads the `eth_sendTransaction` object: `nonce`, `gas` (or
    /// `gasLimit`), `maxFeePerGas` and `maxPriorityFeePerGas` are
    /// required; `chainId`, if present, must be `chain_id`; `type`, if
    /// present, must be 2.
    pub(crate) fn from_json(json: &Value, chain_id: u64) -> Result<Eip1559, Web3Error> {
        let object = json
            .as_object()
            .ok_or_else(|| bad("the transaction must be a JSON object"))?;
        let field = |name: &str| object.get(name).filter(|v| !v.is_null());
        if let Some(kind) = field("type")
            && quantity(kind, "type")? != U256::from(2)
        {
            return Err(bad("only EIP-1559 (type 2) transactions are signed"));
        }
        if field("maxFeePerGas").is_none() && field("gasPrice").is_some() {
            return Err(bad(
                "legacy (gasPrice) transactions are not signed; set maxFeePerGas",
            ));
        }
        if let Some(id) = field("chainId")
            && quantity(id, "chainId")? != U256::from(chain_id)
        {
            return Err(bad("the transaction's chainId is not the account's chain"));
        }
        let required = |name: &str| field(name).ok_or_else(|| bad(&format!("{name} is missing")));
        let gas = field("gas")
            .or_else(|| field("gasLimit"))
            .ok_or_else(|| bad("gas is missing"))?;
        let to = match field("to") {
            Some(v) => Some(
                Address::from_str(v.as_str().ok_or_else(|| bad("to must be a string"))?)
                    .map_err(|_| bad("to is not an address"))?,
            ),
            None => None,
        };
        let data = match field("data").or_else(|| field("input")) {
            Some(v) => Bytes::from(
                from_hex(v.as_str().ok_or_else(|| bad("data must be a hex string"))?)
                    .ok_or_else(|| bad("data is not hex"))?,
            ),
            None => Bytes::new(),
        };
        let access_list = match field("accessList") {
            Some(list) => access_list(list)?,
            None => Vec::new(),
        };
        Ok(Eip1559 {
            chain_id,
            nonce: small(quantity(required("nonce")?, "nonce")?, "nonce")?,
            max_priority_fee_per_gas: quantity(
                required("maxPriorityFeePerGas")?,
                "maxPriorityFeePerGas",
            )?,
            max_fee_per_gas: quantity(required("maxFeePerGas")?, "maxFeePerGas")?,
            gas: small(quantity(gas, "gas")?, "gas")?,
            to,
            value: match field("value") {
                Some(v) => quantity(v, "value")?,
                None => U256::ZERO,
            },
            data,
            access_list,
        })
    }

    fn fields_rlp(&self, signature: Option<&RecoverableSignature>) -> Vec<u8> {
        let to = To(self.to);
        let mut fields: Vec<&dyn Encodable> = vec![
            &self.chain_id,
            &self.nonce,
            &self.max_priority_fee_per_gas,
            &self.max_fee_per_gas,
            &self.gas,
            &to,
            &self.value,
            &self.data,
            &self.access_list,
        ];
        let parts;
        if let Some(sig) = signature {
            parts = (
                sig.y_odd,
                U256::from_be_bytes(sig.r),
                U256::from_be_bytes(sig.s),
            );
            fields.extend([&parts.0 as &dyn Encodable, &parts.1, &parts.2]);
        }
        let mut out = vec![2u8];
        out.extend(rlp_list(&fields));
        out
    }

    /// `0x02 ‖ rlp([chainId, nonce, …, accessList])`.
    pub(crate) fn unsigned_rlp(&self) -> Vec<u8> {
        self.fields_rlp(None)
    }

    /// The hash signers sign.
    pub(crate) fn signing_hash(&self) -> [u8; 32] {
        keccak256(&[&self.unsigned_rlp()])
    }

    /// The signed transaction, ready for `eth_sendRawTransaction`.
    pub(crate) fn sign(&self, key: &SigningKey) -> Result<Vec<u8>, Web3Error> {
        let signature = sign_hash(key, &self.signing_hash())?;
        Ok(self.fields_rlp(Some(&signature)))
    }
}

fn bad(message: &str) -> Web3Error {
    Web3Error::InvalidRequest(message.into())
}

/// A JSON-RPC quantity: a `0x` hex string, a decimal string or a number.
fn quantity(value: &Value, name: &str) -> Result<U256, Web3Error> {
    match value {
        Value::String(text) => U256::from_str(text).ok(),
        Value::Number(n) => n.as_u64().map(U256::from),
        _ => None,
    }
    .ok_or_else(|| bad(&format!("{name} is not a quantity")))
}

fn small(value: U256, name: &str) -> Result<u64, Web3Error> {
    u64::try_from(value).map_err(|_| bad(&format!("{name} is too large")))
}

fn access_list(value: &Value) -> Result<Vec<AccessItem>, Web3Error> {
    let items = value
        .as_array()
        .ok_or_else(|| bad("accessList must be an array"))?;
    items
        .iter()
        .map(|item| {
            let address = item
                .get("address")
                .and_then(Value::as_str)
                .and_then(|a| Address::from_str(a).ok())
                .ok_or_else(|| bad("an accessList entry has no address"))?;
            let storage_keys = item
                .get("storageKeys")
                .and_then(Value::as_array)
                .map(|keys| {
                    keys.iter()
                        .map(|k| {
                            k.as_str()
                                .and_then(|k| B256::from_str(k).ok())
                                .ok_or_else(|| bad("a storage key is not 32 bytes of hex"))
                        })
                        .collect::<Result<Vec<_>, _>>()
                })
                .transpose()?
                .unwrap_or_default();
            Ok(AccessItem {
                address,
                storage_keys,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloy_rlp::Decodable;
    use k256::ecdsa::{RecoveryId, Signature, VerifyingKey};
    use serde_json::json;

    fn key(hex_key: &str) -> SigningKey {
        let bytes: [u8; 32] = from_hex(hex_key).unwrap().try_into().unwrap();
        SigningKey::from_bytes(&bytes.into()).unwrap()
    }

    fn recover(hash: &[u8; 32], rsv: &[u8]) -> String {
        let signature = Signature::from_slice(&rsv[..64]).unwrap();
        let recovery = RecoveryId::from_byte(rsv[64] - 27).unwrap();
        let public = VerifyingKey::recover_from_prehash(hash, &signature, recovery).unwrap();
        let point = public.to_sec1_point(false);
        let lower = format!("0x{}", hex(&keccak256(&[&point.as_bytes()[1..]])[12..]));
        nilk_web3::address::evm::to_checksum(&lower).unwrap()
    }

    #[test]
    fn eip191_personal_sign_vector() {
        // web3.js `eth.accounts.sign("Some data", key)` documentation.
        let key = key("4c0883a69102937d6231471b5dbb6204fe5129617082792ae468d01a3f362318");
        assert_eq!(address(&key), "0x2c7536E3605D9C16a7a3D7b1898e529396a65c23");
        let hash = personal_message_hash(b"Some data");
        assert_eq!(
            hex(&hash),
            "1da44b586eb0729ff70a73c326926f6ed5a25f5b056e7f47fbc6e58d86871655"
        );
        let signature = personal_sign(&key, b"Some data").unwrap();
        assert_eq!(
            hex(&signature),
            "b91467e570a6466aa9e9876cbcd013baba02900b8979d43fe208a4a4f339f5fd\
             6007e74cd82e037b800186422fc2da167c747ef045e5d18a5f5d4300f8e1a029\
             1c"
        );
        assert_eq!(recover(&hash, &signature), address(&key));
    }

    fn mail() -> Value {
        // The example in EIP-712 itself.
        json!({
            "types": {
                "EIP712Domain": [
                    {"name": "name", "type": "string"},
                    {"name": "version", "type": "string"},
                    {"name": "chainId", "type": "uint256"},
                    {"name": "verifyingContract", "type": "address"}
                ],
                "Person": [
                    {"name": "name", "type": "string"},
                    {"name": "wallet", "type": "address"}
                ],
                "Mail": [
                    {"name": "from", "type": "Person"},
                    {"name": "to", "type": "Person"},
                    {"name": "contents", "type": "string"}
                ]
            },
            "primaryType": "Mail",
            "domain": {
                "name": "Ether Mail",
                "version": "1",
                "chainId": 1,
                "verifyingContract": "0xCcCCccccCCCCcCCCCCCcCcCccCcCCCcCcccccccC"
            },
            "message": {
                "from": {"name": "Cow", "wallet": "0xCD2a3d9F938E13CD947Ec05AbC7FE734Df8DD826"},
                "to": {"name": "Bob", "wallet": "0xbBbBBBBbbBBBbbbBbbBbbbbBBbBbbbbBbBbbBBbB"},
                "contents": "Hello, Bob!"
            }
        })
    }

    #[test]
    fn eip712_mail_vector() {
        // The signer in EIP-712's example is keccak256("cow").
        let key = SigningKey::from_bytes(&keccak256(&[b"cow"]).into()).unwrap();
        assert_eq!(address(&key), "0xCD2a3d9F938E13CD947Ec05AbC7FE734Df8DD826");
        let hash = typed_data_hash(&mail()).unwrap();
        assert_eq!(
            hex(&hash),
            "be609aee343fb3c4b28e1df9e632fca64fcfaede20f02e86244efddf30957bd2"
        );
        // A JSON string works the same.
        assert_eq!(
            typed_data_hash(&Value::String(mail().to_string())).unwrap(),
            hash
        );
        let signature = sign_typed_data(&key, &mail()).unwrap();
        assert_eq!(recover(&hash, &signature), address(&key));
        // EIP-712's signature: v = 28, r and s below (RFC 6979, low s).
        assert_eq!(
            hex(&signature),
            "4355c47d63924e8a72e509b65029052eb6c299d53a04e167c5775fd466751c9d\
             07299936d304c153f6443dfa05f40ff007d72911b6f72307f996231605b91562\
             1c"
        );
    }

    #[test]
    fn eip1559_unsigned_rlp_by_hand() {
        let tx = Eip1559::from_json(
            &json!({
                "to": "0x0000000000000000000000000000000000000001",
                "nonce": "0x0",
                "maxPriorityFeePerGas": "0x1",
                "maxFeePerGas": "0x2",
                "gas": "0x5208",
                "chainId": "0x1",
                "type": "0x2",
            }),
            1,
        )
        .unwrap();
        // 0x02, then a 31-byte list: chainId 1, nonce 0 (0x80), tip 1,
        // max fee 2, gas 0x5208, to (0x94 + 20 bytes), value 0, empty data,
        // empty access list (0xc0).
        assert_eq!(
            hex(&tx.unsigned_rlp()),
            "02df0180010282520894000000000000000000000000000000000000000180\
             80c0"
        );
    }

    #[test]
    fn eip1559_signed_transaction_recovers_the_signer() {
        let key = key("4c0883a69102937d6231471b5dbb6204fe5129617082792ae468d01a3f362318");
        let tx = Eip1559::from_json(
            &json!({
                "from": address(&key),
                "to": "0x2c7536E3605D9C16a7a3D7b1898e529396a65c23",
                "value": "0xde0b6b3a7640000",
                "data": "0x",
                "nonce": "0x7",
                "gas": "0x5208",
                "maxFeePerGas": "0x77359400",
                "maxPriorityFeePerGas": "0x3b9aca00",
                "accessList": [{
                    "address": "0x0000000000000000000000000000000000000001",
                    "storageKeys": ["0x0000000000000000000000000000000000000000000000000000000000000001"]
                }]
            }),
            11155111,
        )
        .unwrap();
        let raw = tx.sign(&key).unwrap();
        assert_eq!(raw[0], 2);
        // The signed list is the unsigned one plus y parity, r and s.
        let unsigned = tx.unsigned_rlp();
        let mut body = &raw[1..];
        let header = Header::decode(&mut body).unwrap();
        assert!(header.list);
        let mut unsigned_body = &unsigned[1..];
        let unsigned_header = Header::decode(&mut unsigned_body).unwrap();
        assert_eq!(&body[..unsigned_header.payload_length], unsigned_body);
        let mut rest = &body[unsigned_header.payload_length..];
        let y_odd = bool::decode(&mut rest).unwrap();
        let r = U256::decode(&mut rest).unwrap();
        let s = U256::decode(&mut rest).unwrap();
        assert!(rest.is_empty());
        let mut rsv = Vec::new();
        rsv.extend(r.to_be_bytes::<32>());
        rsv.extend(s.to_be_bytes::<32>());
        rsv.push(27 + u8::from(y_odd));
        assert_eq!(recover(&tx.signing_hash(), &rsv), address(&key));
    }

    #[test]
    fn wrong_chain_and_legacy_are_refused() {
        let base = json!({"nonce": "0x0", "gas": "0x5208", "maxFeePerGas": "0x2", "maxPriorityFeePerGas": "0x1"});
        let mut wrong = base.clone();
        wrong["chainId"] = json!("0x89");
        assert!(Eip1559::from_json(&wrong, 1).is_err());
        let legacy = json!({"nonce": "0x0", "gas": "0x5208", "gasPrice": "0x2"});
        assert!(Eip1559::from_json(&legacy, 1).is_err());
        assert!(Eip1559::from_json(&base, 1).is_ok());
    }
}
