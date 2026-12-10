//! Web3 wallet: the whole Web3 flow in one app (#80, #81).
//!
//! Connect a wallet app through WalletConnect, see balances on the
//! Sepolia, Solana Devnet and Stellar Testnet accounts it shares, and send
//! Sepolia ETH after a `TxConfirmSheet`. Each syntax has its screens:
//!
//! - Builders: [`Home`] and [`Confirm`].
//! - `ui!`: [`Send`] and [`Network`].
//! - `rsx!`: [`Connect`] and [`Settings`].
//!
//! Tests run it on the mock backend with a `MockWallet` (see
//! `tests/web3_wallet.rs`).

use nilk::prelude::*;
use nilk_walletconnect::WalletConnect;
use nilk_web3::*;

/// The testnets the app works with.
pub fn testnets() -> Vec<ChainId> {
    vec![
        ChainId::ETHEREUM_SEPOLIA,
        ChainId::SOLANA_DEVNET,
        ChainId::STELLAR_TESTNET,
    ]
}

/// Installs the config, the WalletConnect connector and the balance
/// sources. Call it once, before the first render.
pub fn setup(project_id: &str) -> WalletConnect {
    let _ = Web3Config::new("Nilk wallet", "nilkwallet")
        .description("The Nilk Web3 example")
        .chains(testnets())
        .install();
    let connector = WalletConnect::new(project_id);
    Wallet::global().add_connector(connector.clone());
    nilk_evm::register();
    nilk_solana::register();
    nilk_stellar::register();
    connector
}

#[derive(Clone, PartialEq, Debug)]
pub enum Route {
    Home,
    Connect,
    Send,
    Confirm(Box<TxSummary>, TransactionPayload),
    Settings,
    Network,
}

/// What the screens share, through context.
#[derive(Clone, Copy)]
pub struct AppState {
    /// The chains a connect asks for (the settings screen picks them).
    pub chains: Signal<Vec<ChainId>>,
    /// The wallets the connect sheet offers; `None` looks them up.
    pub wallets: Signal<Option<Vec<WalletOption>>>,
}

fn state() -> AppState {
    use_context::<AppState>().expect("App provides the state")
}

/// The app. `connector` is the WalletConnect connector from [`setup`]
/// (`None` in tests), and `wallets` the wallets to offer (`None` looks
/// them up on the phone).
#[component]
pub fn App(connector: Option<WalletConnect>, wallets: Option<Vec<WalletOption>>) -> Widget {
    let chains = use_signal(testnets);
    let offered = use_signal(|| wallets.clone());
    provide_context(AppState {
        chains,
        wallets: offered,
    });
    if let Some(c) = connector {
        provide_context(c);
    }
    Navigator::new()
        .initial(Route::Home)
        .builder(|route: &Route| -> Widget {
            match route {
                Route::Home => Home::new().into(),
                Route::Connect => Connect::new().into(),
                Route::Send => Send::new().into(),
                Route::Confirm(summary, payload) => Confirm::new()
                    .summary((**summary).clone())
                    .payload(payload.clone())
                    .into(),
                Route::Settings => Settings::new().into(),
                Route::Network => Network::new().into(),
            }
        })
        .into()
}

fn heading(text: &str) -> Widget {
    Text::new(text.to_owned())
        .style(TextStyle::new().font_size(24).font_weight(FontWeight::BOLD))
        .into()
}

fn screen(children: Vec<Widget>) -> Widget {
    SafeArea::new()
        .child(
            Padding::new().padding(EdgeInsets::all(16)).child(
                SingleChildScrollView::new().child(
                    Column::new()
                        .cross_axis_alignment(CrossAxisAlignment::Stretch)
                        .spacing(12)
                        .children(children),
                ),
            ),
        )
        .into()
}

// ---------------------------------------------------------------------------
// Builders

/// The start screen: connect, the account, its balances, and the actions.
#[component]
pub fn Home() -> Widget {
    let wallet = use_wallet();
    let nav = use_navigator::<Route>();
    let mut children = vec![heading("Wallet")];
    if wallet.is_connected() {
        children.push(AccountChip::new().into());
        for account in wallet.accounts() {
            children.push(BalanceRow::new().account(account).into());
        }
        children.push(
            Row::new()
                .spacing(8)
                .children(widgets![
                    Button::new()
                        .label("Send")
                        .on_pressed(move |_| nav.push(Route::Send)),
                    Button::new()
                        .label("Network")
                        .on_pressed(move |_| nav.push(Route::Network)),
                    Button::new()
                        .label("Settings")
                        .on_pressed(move |_| nav.push(Route::Settings)),
                ])
                .into(),
        );
    } else {
        children.push(Text::new("Not connected").into());
        children.push(
            Button::new()
                .label("Connect wallet")
                .on_pressed(move |_| nav.present(Route::Connect))
                .into(),
        );
    }
    if let Some(error) = wallet.error() {
        children.push(Text::new(error.to_string()).into());
    }
    screen(children)
}

/// One account's native balance.
#[component]
pub fn BalanceRow(account: AccountId) -> Widget {
    let balance = use_balance(Some(account.clone()), Asset::Native);
    let amount = match balance.state() {
        ResourceState::Ready(b) => b.format(4),
        ResourceState::Loading => "…".to_owned(),
        ResourceState::Failed(e) => e.to_string(),
    };
    Row::new()
        .main_axis_alignment(MainAxisAlignment::SpaceBetween)
        .children(widgets![
            Text::new(chain_name(account.chain())),
            Text::new(amount),
        ])
        .into()
}

/// The transaction, decoded, before it's sent.
#[component]
pub fn Confirm(summary: TxSummary, payload: TransactionPayload) -> Widget {
    let send = use_send_transaction();
    let nav = use_navigator::<Route>();
    if let Some(hash) = send.value() {
        return screen(vec![
            heading("Sent"),
            Text::new(format!("Transaction {}", address::shorten(&hash, 6))).into(),
            Button::new()
                .label("Done")
                .on_pressed(move |_| nav.pop_to_root())
                .into(),
        ]);
    }
    let mut children = vec![
        TxConfirmSheet::new()
            .summary(summary)
            .on_approve(move |_| send.send(payload.clone()))
            .on_reject(move |_| {
                nav.pop();
            })
            .into(),
    ];
    if send.pending() {
        children.push(Text::new("Waiting for the wallet…").into());
    }
    if let Some(error) = send.error() {
        children.push(Text::new(error.to_string()).into());
    }
    screen(children)
}

// ---------------------------------------------------------------------------
// ui!

/// The decoded summary for sending `amount` Sepolia ETH from `from` to
/// `to`, and the transaction itself. The wallet fills in the nonce and
/// fees.
pub fn prepare_send(
    from: &AccountId,
    to: &str,
    amount: &str,
    session_chains: Vec<ChainId>,
) -> Result<(TxSummary, TransactionPayload), Web3Error> {
    let chain = ChainId::ETHEREUM_SEPOLIA;
    let to: nilk_evm::Address = to
        .trim()
        .parse()
        .map_err(|_| Web3Error::InvalidRequest("not an address".into()))?;
    let value = nilk_evm::parse_units(amount, 18)?;
    let payload = TransactionPayload::Json(serde_json::json!({
        "from": from.address(),
        "to": to.to_checksum(None),
        "value": format!("{value:#x}"),
        "chainId": format!("0x{:x}", chain.evm_chain_id().unwrap_or(11155111)),
    }));
    let summary = nilk_evm::summarize(&chain, &payload)?.check(&Checks {
        session_chains,
        ..Checks::default()
    });
    Ok((summary, payload))
}

/// Sends Sepolia ETH: an address and an amount, then the confirm screen.
#[component]
pub fn Send() -> Widget {
    let wallet = use_wallet();
    let nav = use_navigator::<Route>();
    let to = use_signal(String::new);
    let amount = use_signal(String::new);
    let problem = use_signal(|| None::<String>);
    let review = move |_| {
        let from = wallet
            .accounts()
            .into_iter()
            .find(|a| a.chain() == &ChainId::ETHEREUM_SEPOLIA);
        let Some(from) = from else {
            problem.set(Some("The wallet shared no Sepolia account.".into()));
            return;
        };
        let chains = wallet.session().map(|s| s.chains).unwrap_or_default();
        match prepare_send(&from, &to.peek(), &amount.peek(), chains) {
            Ok((summary, payload)) => {
                problem.set(None);
                nav.push(Route::Confirm(Box::new(summary), payload));
            }
            Err(e) => problem.set(Some(e.to_string())),
        }
    };
    let ready = !to().trim().is_empty() && !amount().trim().is_empty();
    ui! {
        SafeArea(child: Padding(padding: EdgeInsets::all(16), child: Column(
            cross_axis_alignment: CrossAxisAlignment::Stretch,
            spacing: 12,
            children: [
                Text("Send Sepolia ETH", style: TextStyle::new().font_size(24).font_weight(FontWeight::BOLD)),
                TextField(
                    value: to(),
                    on_changed: move |s| to.set(s),
                    decoration: InputDecoration::new().hint_text("To (0x…)"),
                ),
                TextField(
                    value: amount(),
                    on_changed: move |s| amount.set(s),
                    decoration: InputDecoration::new().hint_text("Amount in ETH"),
                ),
                if let Some(p) = problem() { Text(p) },
                Button(label: "Review", enabled: ready, on_pressed: review),
                Button(label: "Back", on_pressed: move |_| { nav.pop(); }),
            ],
        )))
    }
}

/// The session's networks, to switch between (#81).
#[component]
pub fn Network() -> Widget {
    let wallet = use_wallet();
    let nav = use_navigator::<Route>();
    let chains = wallet.session().map(|s| s.chains).unwrap_or_default();
    ui! {
        SafeArea(child: Padding(padding: EdgeInsets::all(16), child: Column(
            cross_axis_alignment: CrossAxisAlignment::Stretch,
            spacing: 12,
            children: [
                Text("Network", style: TextStyle::new().font_size(24).font_weight(FontWeight::BOLD)),
                NetworkSwitcher(chains: chains),
                Button(label: "Back", on_pressed: move |_| { nav.pop(); }),
            ],
        )))
    }
}

// ---------------------------------------------------------------------------
// rsx!

/// Picks a wallet app and connects.
#[component]
pub fn Connect() -> Widget {
    let nav = use_navigator::<Route>();
    let app = state();
    let connector = use_context::<WalletConnect>();
    let found = use_future(|| nilk_walletconnect::wallet_options(""));
    let given = app.wallets.get();
    let loading = given.is_none() && found.pending();
    let wallets = given.or_else(|| found.value()).unwrap_or_default();
    let chains = app.chains.get();
    rsx! {
        <WalletSheet
            wallets={wallets}
            chains={chains}
            loading={loading}
            on_select={move |w: WalletOption| {
                if let Some(c) = &connector {
                    c.set_wallet_app(nilk_walletconnect::wallet(&w.id));
                }
            }}
            on_close={move |_| { nav.pop(); }}
        />
    }
}

/// The chains a connect asks for, and disconnecting (#81).
#[component]
pub fn Settings() -> Widget {
    let wallet = use_wallet();
    let nav = use_navigator::<Route>();
    let app = state();
    let chosen = app.chains.get();
    let toggles: Vec<Widget> = testnets()
        .into_iter()
        .map(|chain| {
            let on = chosen.contains(&chain);
            let label = format!("{} {}", if on { "☑" } else { "☐" }, chain_name(&chain));
            let chains = app.chains;
            rsx! {
                <Button label={label} on_press={move |_| chains.update(|list| {
                    if let Some(i) = list.iter().position(|c| *c == chain) {
                        list.remove(i);
                    } else {
                        list.push(chain.clone());
                    }
                })} />
            }
        })
        .collect();
    rsx! {
        <View>
            <Text>"Settings"</Text>
            <Text>"Chains to ask for when connecting"</Text>
            {toggles}
            {wallet.is_connected().then(|| rsx! {
                <Button label="Disconnect" on_press={move |_| {
                    wallet.disconnect();
                    nav.pop_to_root();
                }} />
            })}
            <Button label="Back" on_press={move |_| { nav.pop(); }} />
        </View>
    }
}

/// The app on a phone: [`setup`] once, with the WalletConnect project id
/// from the `WALLETCONNECT_PROJECT_ID` environment variable at build time.
#[component]
pub fn Main() -> Widget {
    let connector = use_hook(|| setup(option_env!("WALLETCONNECT_PROJECT_ID").unwrap_or_default()));
    App::new().connector(connector).into()
}

#[cfg(target_os = "android")]
nilk_android::export_app!(Main);

#[cfg(target_os = "ios")]
nilk_ios::export_app!(Main);
