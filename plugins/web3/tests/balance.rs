//! use_balance against a balance source registered for a namespace (#39).

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use nilk::prelude::*;
use nilk_test::TestApp;
use nilk_web3::wallet::BoxFuture;
use nilk_web3::{
    AccountId, Asset, Balance, BalanceSource, Web3Error, register_balance_source, use_balance,
};

/// Answers 1.5 of the native asset, counting reads.
struct Fixed(Arc<AtomicU32>);

impl BalanceSource for Fixed {
    fn balance(&self, _: AccountId, asset: Asset) -> BoxFuture<'_, Result<Balance, Web3Error>> {
        let reads = self.0.clone();
        Box::pin(async move {
            reads.fetch_add(1, Ordering::SeqCst);
            match asset {
                Asset::Native => Ok(Balance {
                    amount: "1500000000000000000".into(),
                    decimals: 18,
                    symbol: "ETH".into(),
                }),
                Asset::Token(t) => Err(Web3Error::InvalidRequest(format!("unknown token {t}"))),
            }
        })
    }
}

#[test]
fn reads_refreshes_and_fails_without_an_account() {
    let reads = Arc::new(AtomicU32::new(0));
    register_balance_source("eip155", Fixed(reads.clone()));
    let account: AccountId = "eip155:1:0x5aAeb6053F3E94C9b9A09f33669435E7Ef1BeAed"
        .parse()
        .unwrap();
    let who = Signal::new(Some(account));
    let mut app = TestApp::with(move || {
        let balance = use_balance(who.get(), Asset::Native);
        let text = match (balance.data(), balance.error()) {
            (_, Some(e)) => format!("error {}", e.code()),
            (Some(b), None) => format!("balance {b}"),
            _ => "loading".into(),
        };
        Column::new()
            .children(widgets![
                Text::new(text),
                Button::new()
                    .label("refresh")
                    .on_pressed(move |_| balance.refetch()),
            ])
            .into()
    });
    app.settle();
    assert!(app.tree().contains("balance 1.5 ETH"), "{}", app.tree());
    assert_eq!(reads.load(Ordering::SeqCst), 1);

    app.press_button("refresh");
    app.settle();
    assert_eq!(reads.load(Ordering::SeqCst), 2);

    app.update(|| who.set(None));
    app.settle();
    assert!(app.tree().contains("error not_connected"), "{}", app.tree());
}

#[test]
fn a_chain_without_a_source_is_unsupported() {
    let account: AccountId = "cosmos:cosmoshub-4:cosmos1t2uflqwqe0fsj0shcfkrvpukewcw40yjj6hdc0"
        .parse()
        .unwrap();
    let mut app = TestApp::with(move || {
        let balance = use_balance(Some(account.clone()), Asset::Native);
        let text = balance
            .error()
            .map_or("no error".into(), |e| format!("error {}", e.code()));
        Text::new(text).into()
    });
    app.settle();
    assert!(
        app.tree().contains("error unsupported_chain"),
        "{}",
        app.tree()
    );
}
