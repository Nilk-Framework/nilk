//! The samples of site/src/docs/web3.mdx, compiled (#82, #83). Keep them
//! in step with the page.

#![allow(dead_code, unused_variables)]

use nilk::prelude::*;
use nilk_walletconnect::{WalletConnect, wallet};
use nilk_web3::*;

#[derive(Clone, PartialEq, Debug)]
enum Route {
    Home,
}

fn setup() -> Result<(), ConfigError> {
    Web3Config::new("My app", "myapp")
        .chains([ChainId::ETHEREUM, ChainId::SOLANA])
        .install()?;
    Wallet::global().add_connector(WalletConnect::new("project-id"));
    Ok(())
}

mod builders {
    use super::*;

    #[component]
    fn Account() -> Widget {
        let wallet = use_wallet();
        match wallet.account() {
            Some(account) => Text::new(account.address().to_owned()).into(),
            None => Button::new()
                .label("Connect")
                .on_pressed(move |_| {
                    wallet.connect("walletconnect", ConnectRequest::new([ChainId::ETHEREUM]));
                })
                .into(),
        }
    }

    #[component]
    fn Connect(options: Vec<WalletOption>, connector: WalletConnect) -> Widget {
        let nav = use_navigator::<Route>();
        WalletSheet::new()
            .wallets(options)
            .on_select(move |w: WalletOption| connector.set_wallet_app(wallet(&w.id)))
            .on_close(move |_| {
                nav.pop();
            })
            .into()
    }

    #[component]
    fn NativeBalance() -> Widget {
        let wallet = use_wallet();
        let balance = use_balance(wallet.account(), Asset::Native);
        let label = match balance.state() {
            ResourceState::Ready(b) => b.format(4),
            ResourceState::Loading => "…".to_owned(),
            ResourceState::Failed(e) => e.to_string(),
        };
        Text::new(label).into()
    }

    #[component]
    fn SignIn() -> Widget {
        let sign = use_sign_message();
        Column::new()
            .children(widgets![
                Button::new()
                    .label("Sign in")
                    .on_pressed(move |_| sign.sign("Sign in to My app")),
                sign.error().map(|e| Text::new(e.to_string())),
            ])
            .into()
    }

    #[component]
    fn Confirm(summary: TxSummary, payload: TransactionPayload) -> Widget {
        let send = use_send_transaction();
        let nav = use_navigator::<Route>();
        TxConfirmSheet::new()
            .summary(summary)
            .on_approve(move |_| {
                send.send(payload.clone());
                nav.pop();
            })
            .on_reject(move |_| {
                nav.pop();
            })
            .into()
    }
}

mod flutter {
    use super::*;

    #[component]
    fn Account() -> Widget {
        let wallet = use_wallet();
        match wallet.account() {
            Some(account) => ui! { Text(account.address().to_owned()) },
            None => ui! {
                Button(label: "Connect", on_pressed: move |_| {
                    wallet.connect("walletconnect", ConnectRequest::new([ChainId::ETHEREUM]));
                })
            },
        }
    }

    #[component]
    fn Connect(options: Vec<WalletOption>, connector: WalletConnect) -> Widget {
        let nav = use_navigator::<Route>();
        ui! {
            WalletSheet(
                wallets: options,
                on_select: move |w: WalletOption| connector.set_wallet_app(wallet(&w.id)),
                on_close: move |_| { nav.pop(); },
            )
        }
    }

    #[component]
    fn NativeBalance() -> Widget {
        let wallet = use_wallet();
        let balance = use_balance(wallet.account(), Asset::Native);
        let label = match balance.state() {
            ResourceState::Ready(b) => b.format(4),
            ResourceState::Loading => "…".to_owned(),
            ResourceState::Failed(e) => e.to_string(),
        };
        ui! { Text(label) }
    }

    #[component]
    fn SignIn() -> Widget {
        let sign = use_sign_message();
        ui! {
            Column(children: [
                Button(label: "Sign in", on_pressed: move |_| sign.sign("Sign in to My app")),
                if let Some(e) = sign.error() { Text(e.to_string()) },
            ])
        }
    }

    #[component]
    fn Confirm(summary: TxSummary, payload: TransactionPayload) -> Widget {
        let send = use_send_transaction();
        let nav = use_navigator::<Route>();
        ui! {
            TxConfirmSheet(
                summary: summary,
                on_approve: move |_| { send.send(payload.clone()); nav.pop(); },
                on_reject: move |_| { nav.pop(); },
            )
        }
    }
}

mod rn {
    use super::*;

    #[component]
    fn Account() -> Widget {
        let wallet = use_wallet();
        match wallet.account() {
            Some(account) => rsx! { <Text>{account.address().to_owned()}</Text> },
            None => rsx! {
                <Button label="Connect" on_press={move |_| {
                    wallet.connect("walletconnect", ConnectRequest::new([ChainId::ETHEREUM]));
                }} />
            },
        }
    }

    #[component]
    fn Connect(options: Vec<WalletOption>, connector: WalletConnect) -> Widget {
        let nav = use_navigator::<Route>();
        rsx! {
            <WalletSheet wallets={options}
                on_select={move |w: WalletOption| connector.set_wallet_app(wallet(&w.id))}
                on_close={move |_| { nav.pop(); }} />
        }
    }

    #[component]
    fn NativeBalance() -> Widget {
        let wallet = use_wallet();
        let balance = use_balance(wallet.account(), Asset::Native);
        let label = match balance.state() {
            ResourceState::Ready(b) => b.format(4),
            ResourceState::Loading => "…".to_owned(),
            ResourceState::Failed(e) => e.to_string(),
        };
        rsx! { <Text>{label}</Text> }
    }

    #[component]
    fn SignIn() -> Widget {
        let sign = use_sign_message();
        rsx! {
            <View>
                <Button label="Sign in" on_press={move |_| sign.sign("Sign in to My app")} />
                {sign.error().map(|e| rsx! { <Text>{e.to_string()}</Text> })}
            </View>
        }
    }

    #[component]
    fn Confirm(summary: TxSummary, payload: TransactionPayload) -> Widget {
        let send = use_send_transaction();
        let nav = use_navigator::<Route>();
        rsx! {
            <TxConfirmSheet summary={summary}
                on_approve={move |_| { send.send(payload.clone()); nav.pop(); }}
                on_reject={move |_| { nav.pop(); }} />
        }
    }
}

#[test]
fn the_samples_compile() {}
