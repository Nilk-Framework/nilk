//! The embedded wallet as a connector, over the in-memory key store and
//! storage (feature `fake`).

use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use k256::ecdsa::{RecoveryId, VerifyingKey as EvmKey};
use nilk_embedded_wallet::keystore::KEY_INVALIDATED;
use nilk_embedded_wallet::{EmbeddedWallet, MemoryKeyStore, MemoryStorage, UnlockPrompt};
use nilk_web3::rpc::{JsonRpc, MockTransport};
use nilk_web3::{
    ChainId, ConnectRequest, Connector, Secret, SignRequest, SignResponse, TransactionPayload,
    Web3Error,
};
use serde_json::json;
use tiny_keccak::{Hasher, Keccak};

const ABANDON: &str = "abandon abandon abandon abandon abandon abandon abandon abandon \
                       abandon abandon abandon about";

fn wallet() -> (EmbeddedWallet, MemoryKeyStore, MemoryStorage) {
    let keys = MemoryKeyStore::new();
    let storage = MemoryStorage::new();
    let wallet = EmbeddedWallet::with_stores(keys.clone(), storage.clone());
    (wallet, keys, storage)
}

fn keccak(parts: &[&[u8]]) -> [u8; 32] {
    let mut k = Keccak::v256();
    for p in parts {
        k.update(p);
    }
    let mut out = [0u8; 32];
    k.finalize(&mut out);
    out
}

fn recover_evm(hash: &[u8; 32], rsv: &[u8]) -> String {
    let signature = k256::ecdsa::Signature::from_slice(&rsv[..64]).unwrap();
    let recovery = RecoveryId::from_byte(rsv[64] - 27).unwrap();
    let key = EvmKey::recover_from_prehash(hash, &signature, recovery).unwrap();
    let point = key.to_sec1_point(false);
    let address = keccak(&[&point.as_bytes()[1..]]);
    address[12..].iter().map(|b| format!("{b:02x}")).collect()
}

fn all_chains() -> ConnectRequest {
    ConnectRequest::new([
        ChainId::ETHEREUM_SEPOLIA,
        ChainId::SOLANA_DEVNET,
        ChainId::STELLAR_TESTNET,
    ])
}

#[tokio::test]
async fn import_connect_and_sign() {
    let (wallet, keys, storage) = wallet();
    assert!(!wallet.exists().await.unwrap());
    let addresses = wallet
        .import(Secret::new(ABANDON.to_owned()))
        .await
        .unwrap();
    assert_eq!(addresses.evm, "0x9858EfFD232B4033E47d90003D41EC34EcaEda94");
    assert_eq!(
        addresses.solana,
        "HAgk14JpMQLgt6rVgv7cBQFJWFto5Dqxi472uT3DKpqk"
    );
    assert!(addresses.stellar.starts_with('G'));
    // The stored record holds no plaintext.
    let raw = String::from_utf8(storage.raw("nilk.embedded_wallet.v1").unwrap()).unwrap();
    assert!(!raw.contains("abandon"));

    // Connecting reads the stored addresses: no unlock.
    let session = wallet.connect(all_chains()).await.unwrap();
    assert_eq!(session.accounts.len(), 3);
    assert_eq!(session.connector, "embedded");
    assert_eq!(keys.unlocks(), 0);

    // personal_sign: one unlock per signature.
    let evm = session.accounts[0].clone();
    let response = wallet
        .request(session.clone(), SignRequest::message(evm.clone(), "hello"))
        .await
        .unwrap();
    let SignResponse::Signature(signature) = response else {
        panic!("{response:?}")
    };
    let hash = keccak(&[b"\x19Ethereum Signed Message:\n5", b"hello"]);
    assert_eq!(
        recover_evm(&hash, &signature),
        "9858effd232b4033e47d90003d41ec34ecaeda94"
    );
    assert_eq!(keys.unlocks(), 1);

    // Solana message.
    let sol = session.accounts[1].clone();
    let response = wallet
        .request(session.clone(), SignRequest::message(sol.clone(), "gm"))
        .await
        .unwrap();
    let SignResponse::Signature(signature) = response else {
        panic!("{response:?}")
    };
    let public: [u8; 32] = nilk_web3::address::solana::decode(sol.address()).unwrap();
    VerifyingKey::from_bytes(&public)
        .unwrap()
        .verify(b"gm", &Signature::from_slice(&signature).unwrap())
        .unwrap();
    assert_eq!(keys.unlocks(), 2);

    // EIP-712 typed data.
    let typed = json!({
        "types": {
            "EIP712Domain": [{"name": "name", "type": "string"}, {"name": "chainId", "type": "uint256"}],
            "Greeting": [{"name": "text", "type": "string"}]
        },
        "primaryType": "Greeting",
        "domain": {"name": "Test", "chainId": 11155111},
        "message": {"text": "hi"}
    });
    let response = wallet
        .request(
            session.clone(),
            SignRequest::TypedData {
                account: evm.clone(),
                data: typed,
            },
        )
        .await
        .unwrap();
    assert!(matches!(response, SignResponse::Signature(ref s) if s.len() == 65));
}

#[tokio::test]
async fn sends_an_evm_transaction_through_the_rpc() {
    let (wallet, _, _) = wallet();
    wallet
        .import(Secret::new(ABANDON.to_owned()))
        .await
        .unwrap();
    let mock = MockTransport::new();
    mock.on_rpc("eth_sendRawTransaction", json!("0xabc"));
    wallet.set_rpc(
        ChainId::ETHEREUM_SEPOLIA,
        JsonRpc::with_transport("http://node", mock.clone().into_arc()),
    );
    let session = wallet.connect(all_chains()).await.unwrap();
    let request = SignRequest::Transaction {
        account: session.accounts[0].clone(),
        transaction: TransactionPayload::Json(json!({
            "from": "0x9858EfFD232B4033E47d90003D41EC34EcaEda94",
            "to": "0x9858EfFD232B4033E47d90003D41EC34EcaEda94",
            "value": "0x1",
            "nonce": "0x0",
            "gas": "0x5208",
            "maxFeePerGas": "0x3b9aca00",
            "maxPriorityFeePerGas": "0x1",
            "chainId": "0xaa36a7",
            "type": "0x2"
        })),
        send: true,
    };
    let response = wallet.request(session.clone(), request).await.unwrap();
    assert_eq!(response, SignResponse::TransactionHash("0xabc".into()));
    assert_eq!(mock.rpc_calls(), ["eth_sendRawTransaction"]);
    let sent = &mock.rpc_requests()[0]["params"][0];
    assert!(sent.as_str().unwrap().starts_with("0x02"));
}

#[tokio::test]
async fn signs_a_stellar_envelope_for_its_network() {
    let (wallet, _, _) = wallet();
    wallet
        .import(Secret::new(ABANDON.to_owned()))
        .await
        .unwrap();
    let session = wallet.connect(all_chains()).await.unwrap();
    let stellar = session.accounts[2].clone();
    let mut envelope = 2u32.to_be_bytes().to_vec();
    envelope.extend([0u8; 4]);
    envelope.extend(
        nilk_web3::address::stellar::decode(stellar.address())
            .unwrap()
            .key(),
    );
    envelope.extend([0u8; 4 * 7]);
    envelope.extend(0u32.to_be_bytes());
    let response = wallet
        .request(
            session.clone(),
            SignRequest::Transaction {
                account: stellar,
                transaction: TransactionPayload::Bytes(envelope.clone()),
                send: false,
            },
        )
        .await
        .unwrap();
    let SignResponse::SignedTransaction(signed) = response else {
        panic!("{response:?}")
    };
    assert_eq!(signed.len(), envelope.len() + 72);
}

#[tokio::test]
async fn rejection_invalidation_lock_and_delete() {
    let (wallet, keys, _) = wallet();
    wallet
        .import(Secret::new(ABANDON.to_owned()))
        .await
        .unwrap();
    let session = wallet.connect(all_chains()).await.unwrap();
    let evm = session.accounts[0].clone();

    keys.set_reject(true);
    let err = wallet
        .request(session.clone(), SignRequest::message(evm.clone(), "x"))
        .await
        .unwrap_err();
    assert_eq!(err, Web3Error::UserRejected);
    keys.set_reject(false);

    // Export needs its own unlock, with the export prompt.
    wallet.set_export_prompt(UnlockPrompt::new("Show phrase"));
    let phrase = wallet.export_mnemonic().await.unwrap();
    assert_eq!(
        phrase.expose_secret(),
        &ABANDON.split_whitespace().collect::<Vec<_>>().join(" ")
    );
    assert_eq!(keys.prompts().last().unwrap().title, "Show phrase");

    // Disconnect locks; the wallet stays.
    wallet.disconnect(session.clone()).await.unwrap();
    let err = wallet
        .request(session.clone(), SignRequest::message(evm.clone(), "x"))
        .await
        .unwrap_err();
    assert_eq!(err, Web3Error::NotConnected);
    assert!(wallet.exists().await.unwrap());

    // A biometric change invalidates the key: restore from the phrase.
    let session = wallet.connect(all_chains()).await.unwrap();
    keys.invalidate();
    let err = wallet
        .request(session.clone(), SignRequest::message(evm, "x"))
        .await
        .unwrap_err();
    assert_eq!(err.code(), KEY_INVALIDATED);

    // Import refuses to overwrite; delete removes everything.
    assert!(
        wallet
            .import(Secret::new(ABANDON.to_owned()))
            .await
            .is_err()
    );
    wallet.delete().await.unwrap();
    assert!(!wallet.exists().await.unwrap());
    assert!(!keys.has_key());
    let restored = wallet
        .import(Secret::new(ABANDON.to_owned()))
        .await
        .unwrap();
    assert_eq!(restored.evm, "0x9858EfFD232B4033E47d90003D41EC34EcaEda94");
}

#[tokio::test]
async fn connect_creates_a_wallet_and_refuses_unknown_chains() {
    let (wallet, keys, _) = wallet();
    let err = wallet
        .connect(ConnectRequest::new(["cosmos:cosmoshub-4"
            .parse::<ChainId>()
            .unwrap()]))
        .await
        .unwrap_err();
    assert!(matches!(err, Web3Error::UnsupportedChain(_)));
    assert!(!wallet.exists().await.unwrap());

    let session = wallet.connect(all_chains()).await.unwrap();
    assert!(wallet.exists().await.unwrap());
    assert!(keys.has_key());
    let phrase = wallet.export_mnemonic().await.unwrap();
    assert_eq!(phrase.expose_secret().split(' ').count(), 24);

    // Another account index derives other addresses, after one unlock.
    let before = keys.unlocks();
    wallet.set_account_index(1);
    let other = wallet.connect(all_chains()).await.unwrap();
    assert_ne!(other.accounts, session.accounts);
    assert_eq!(keys.unlocks(), before + 1);
}
