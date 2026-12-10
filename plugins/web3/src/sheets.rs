//! The connect and confirm sheets: [`WalletSheet`] (#75) and
//! [`TxConfirmSheet`] (#76).
//!
//! They're screen content: present them with the app's navigator
//! (`nav.present(Route::Connect)`), and close them from the callbacks.
//!
//! ```ignore
//! ui! {
//!     WalletSheet(
//!         wallets: options,
//!         on_select: move |w: WalletOption| connector.set_wallet_app(wallet(&w.id)),
//!         on_close: move |_| { nav.pop(); },
//!     )
//! }
//! ```
//!
//! ```ignore
//! rsx! {
//!     <TxConfirmSheet summary={summary}
//!         on_approve={move |_| { send.send(tx.clone()); nav.pop(); }}
//!         on_reject={move |_| { nav.pop(); }} />
//! }
//! ```

use nilk::prelude::*;
use nilk::{
    Border, BorderRadius, BoxDecoration, Color, EdgeInsets, FontWeight, TapEvent, TextStyle,
};

use crate::caip::ChainId;
use crate::hooks::use_wallet;
use crate::summary::{Severity, Simulation, TxAction, TxSummary};
use crate::wallet::{ConnectRequest, Status};
use crate::widgets::{Web3Theme, Web3Variant, chain_name};

/// One wallet a [`WalletSheet`] offers.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct WalletOption {
    /// The wallet's id (`"metamask"`), passed back to `on_select`.
    pub id: String,
    pub name: String,
    /// An icon URL.
    pub icon: Option<String>,
    /// Whether the app is on the phone: those are listed first.
    pub installed: bool,
    /// The connector that reaches it (default `"walletconnect"`).
    pub connector: String,
}

impl WalletOption {
    /// A wallet reached through `"walletconnect"`.
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> WalletOption {
        WalletOption {
            id: id.into(),
            name: name.into(),
            connector: "walletconnect".into(),
            ..WalletOption::default()
        }
    }

    pub fn icon(mut self, url: impl Into<String>) -> WalletOption {
        self.icon = Some(url.into());
        self
    }

    pub fn installed(mut self, installed: bool) -> WalletOption {
        self.installed = installed;
        self
    }

    pub fn connector(mut self, id: impl Into<String>) -> WalletOption {
        self.connector = id.into();
        self
    }
}

/// `wallets`, the installed ones first, each group in its given order.
pub fn installed_first(mut wallets: Vec<WalletOption>) -> Vec<WalletOption> {
    wallets.sort_by_key(|w| !w.installed);
    wallets
}

fn use_theme() -> Web3Theme {
    nilk::use_context::<Web3Theme>().unwrap_or_default()
}

fn text(theme: &Web3Theme, value: impl Into<String>, size: f32, weight: FontWeight) -> Widget {
    Text::new(value.into())
        .style(
            TextStyle::new()
                .color(theme.text)
                .font_size(size)
                .font_weight(weight),
        )
        .into()
}

fn coloured(value: impl Into<String>, color: Color, size: f32) -> Widget {
    Text::new(value.into())
        .style(
            TextStyle::new()
                .color(color)
                .font_size(size)
                .font_weight(FontWeight::W600),
        )
        .into()
}

/// A full-width button; `None` draws it disabled.
fn button(
    theme: &Web3Theme,
    label: &str,
    variant: Web3Variant,
    on_tap: Option<Box<dyn FnMut(TapEvent)>>,
) -> Widget {
    let style = theme.pill(variant);
    let enabled = on_tap.is_some();
    let body = Container::new()
        .padding(EdgeInsets::symmetric(
            style.padding.0,
            style.padding.1 + 4.0,
        ))
        .decoration(
            BoxDecoration::new()
                .color(if enabled {
                    style.background
                } else {
                    theme.surface
                })
                .border(Border::all(
                    if enabled { style.border } else { theme.border },
                    1,
                ))
                .border_radius(BorderRadius::circular(theme.radius)),
        )
        .child(
            Center::new().child(
                Text::new(label.to_owned()).style(
                    TextStyle::new()
                        .color(if enabled {
                            style.foreground
                        } else {
                            theme.border
                        })
                        .font_size(style.font_size)
                        .font_weight(FontWeight::W600),
                ),
            ),
        );
    match on_tap {
        Some(mut f) => GestureDetector::new()
            .on_tap(move |e: TapEvent| f(e))
            .child(body)
            .into(),
        None => body.into(),
    }
}

/// A sheet's frame: rounded, the theme's surface, padded, and clear of
/// the status bar and notch.
fn frame(theme: &Web3Theme, children: Vec<Widget>) -> Widget {
    Container::new()
        .padding(EdgeInsets::all(20.0))
        .decoration(
            BoxDecoration::new()
                .color(theme.surface)
                .border_radius(BorderRadius::circular(16.0)),
        )
        .child(SafeArea::new().child(
            SingleChildScrollView::new().child(Column::new().spacing(12).children(children)),
        ))
        .into()
}

/// Lists wallets to connect with, installed ones first. A tap calls
/// `on_select` (to point the connector at that wallet), then connects
/// through the wallet's connector; the sheet shows the progress and any
/// error, and calls `on_close` once connected or when cancelled.
#[component]
pub fn WalletSheet(
    /// The wallets to offer, e.g. from `nilk_walletconnect::installed_wallets`.
    #[props(default)]
    wallets: Vec<WalletOption>,
    /// The chains to ask for (default: the `Web3Config`'s).
    #[props(default)]
    chains: Vec<ChainId>,
    /// Whether the list is still loading.
    #[props(default)]
    loading: bool,
    /// Called with the wallet tapped, before connecting.
    on_select: EventHandler<WalletOption>,
    /// Called when connected, or when the user taps Cancel.
    on_close: EventHandler<()>,
    /// The heading (default "Connect a wallet").
    title: Option<String>,
) -> Widget {
    let wallet = use_wallet();
    let theme = use_theme();
    let status = wallet.status();
    let picked = use_signal(|| None::<String>);

    // Close once the connect this sheet started went through.
    let closed = use_signal(|| false);
    {
        let on_close = on_close.clone();
        use_effect(move || {
            if wallet.status() == Status::Connected && picked.peek().is_some() && !closed.peek() {
                closed.set(true);
                on_close.call(());
            }
        });
    }

    let mut children = vec![text(
        &theme,
        title.unwrap_or_else(|| "Connect a wallet".into()),
        theme.font_size + 5.0,
        FontWeight::W700,
    )];
    if loading {
        children.push(text(
            &theme,
            "Looking for wallets…",
            theme.font_size,
            FontWeight::W400,
        ));
    } else if wallets.is_empty() {
        children.push(text(
            &theme,
            "No wallet found. Install a wallet app, or scan the QR code from another phone.",
            theme.font_size,
            FontWeight::W400,
        ));
    }
    let connecting = status == Status::Connecting;
    for option in installed_first(wallets) {
        let busy = connecting && picked.peek().as_deref() == Some(option.id.as_str());
        let mut row = vec![];
        if let Some(icon) = &option.icon {
            row.push(Image::network(icon.clone()).width(32).height(32).into());
        }
        row.push(
            Expanded::new()
                .child(text(
                    &theme,
                    &option.name,
                    theme.font_size,
                    FontWeight::W600,
                ))
                .into(),
        );
        row.push(text(
            &theme,
            if busy {
                "Connecting…"
            } else if option.installed {
                "Installed"
            } else {
                ""
            },
            theme.font_size - 3.0,
            FontWeight::W400,
        ));
        let tile = Container::new()
            .padding(EdgeInsets::symmetric(12.0, 10.0))
            .decoration(
                BoxDecoration::new()
                    .border(Border::all(theme.border, 1))
                    .border_radius(BorderRadius::circular(12.0)),
            )
            .child(Row::new().spacing(12).children(row));
        if connecting {
            children.push(tile.into());
            continue;
        }
        let select = on_select.clone();
        let chains = chains.clone();
        children.push(
            GestureDetector::new()
                .on_tap(move |_: TapEvent| {
                    picked.set(Some(option.id.clone()));
                    closed.set(false);
                    select.call(option.clone());
                    let chains = if chains.is_empty() {
                        crate::config::Web3Config::get()
                            .map(|c| c.chains.clone())
                            .unwrap_or_else(|| vec![ChainId::ETHEREUM])
                    } else {
                        chains.clone()
                    };
                    wallet.connect(&option.connector, ConnectRequest::new(chains));
                })
                .child(tile)
                .into(),
        );
    }
    if let (Some(error), Some(_)) = (wallet.error(), picked.peek()) {
        children.push(coloured(
            error.to_string(),
            severity_color(Severity::Danger),
            theme.font_size - 1.0,
        ));
    }
    let cancel = Box::new(move |_: TapEvent| on_close.call(())) as Box<dyn FnMut(TapEvent)>;
    children.push(button(
        &theme,
        "Cancel",
        Web3Variant::Outlined,
        Some(cancel),
    ));
    frame(&theme, children)
}

/// The colour of a warning of `severity`.
pub fn severity_color(severity: Severity) -> Color {
    match severity {
        Severity::Info => Color::hex("#2563EB"),
        Severity::Caution => Color::hex("#D97706"),
        Severity::Danger => Color::hex("#DC2626"),
    }
}

/// One line for `action`.
pub fn describe_action(action: &TxAction) -> String {
    let short = |s: &str| crate::address::shorten(s, 4);
    match action {
        TxAction::Transfer {
            from: Some(from),
            to,
            amount,
        } => format!("Move {amount} from {} to {}", short(from), short(to)),
        TxAction::Transfer { to, amount, .. } => format!("Send {amount} to {}", short(to)),
        TxAction::Approve {
            token,
            spender,
            amount: Some(amount),
        } if amount.is_zero() => format!("Revoke {}'s access to {}", short(spender), short(token)),
        TxAction::Approve {
            token,
            spender,
            amount: Some(amount),
        } => format!(
            "Let {} spend up to {amount} of {}",
            short(spender),
            short(token)
        ),
        TxAction::Approve { token, spender, .. } => {
            format!("Let {} spend all of {}", short(spender), short(token))
        }
        TxAction::ApproveAll {
            collection,
            operator,
            approved: true,
        } => format!(
            "Let {} move every item in {}",
            short(operator),
            short(collection)
        ),
        TxAction::ApproveAll {
            collection,
            operator,
            ..
        } => format!(
            "Revoke {}'s access to {}",
            short(operator),
            short(collection)
        ),
        TxAction::ApproveItem {
            collection,
            spender,
            item,
        } => format!(
            "Let {} move item {item} of {}",
            short(spender),
            short(collection)
        ),
        TxAction::Exchange { to, send, receive } => {
            format!("Send up to {send} so {} gets at least {receive}", short(to))
        }
        TxAction::Trust {
            asset,
            limit: Some(limit),
        } if limit.trim_start_matches(['0', '.']).is_empty() => format!("Remove trust in {asset}"),
        TxAction::Trust { asset, .. } => format!("Trust {asset}"),
        TxAction::AccountChange { description, .. } => description.clone(),
        TxAction::Call {
            contract,
            function,
            value,
        } => {
            let mut line = format!("Call {}", short(contract));
            if let Some(f) = function {
                line.push_str(&format!(" ({f})"));
            }
            if let Some(v) = value.as_ref().filter(|v| !v.is_zero()) {
                line.push_str(&format!(" with {v}"));
            }
            line
        }
        TxAction::Other { description } => description.clone(),
    }
}

/// One line for a simulation's result.
pub fn describe_simulation(simulation: Option<&Simulation>) -> (String, Severity) {
    match simulation {
        None => ("Not checked before signing".into(), Severity::Caution),
        Some(s) if s.success => ("Checked: it should go through".into(), Severity::Info),
        Some(s) => (
            match &s.error {
                Some(e) => format!("Would fail: {e}"),
                None => "Would fail".into(),
            },
            Severity::Danger,
        ),
    }
}

/// Shows what a transaction does, its fee, the simulation's result and
/// the warnings, then Reject and Approve. Approve is never the default:
/// it takes a tap, and when a warning is [`Severity::Danger`] the user
/// must first tick "I understand the risks".
#[component]
pub fn TxConfirmSheet(
    summary: TxSummary,
    on_approve: EventHandler<()>,
    on_reject: EventHandler<()>,
    /// The heading (default "Confirm transaction").
    title: Option<String>,
) -> Widget {
    let theme = use_theme();
    let acknowledged = use_signal(|| false);
    let small = theme.font_size - 2.0;

    let mut children = vec![
        text(
            &theme,
            title.unwrap_or_else(|| "Confirm transaction".into()),
            theme.font_size + 5.0,
            FontWeight::W700,
        ),
        text(&theme, chain_name(&summary.chain), small, FontWeight::W400),
    ];
    if summary.actions.is_empty() {
        children.push(text(
            &theme,
            "This transaction does nothing that could be read.",
            theme.font_size,
            FontWeight::W400,
        ));
    }
    for action in &summary.actions {
        children.push(text(
            &theme,
            describe_action(action),
            theme.font_size,
            FontWeight::W600,
        ));
    }
    if let Some(memo) = &summary.memo {
        children.push(text(
            &theme,
            format!("Memo: {memo}"),
            small,
            FontWeight::W400,
        ));
    }
    if let Some(fee) = summary
        .simulation
        .as_ref()
        .and_then(|s| s.fee.as_ref())
        .or(summary.fee.as_ref())
    {
        children.push(text(
            &theme,
            format!("Network fee: up to {fee}"),
            small,
            FontWeight::W400,
        ));
    }
    let (line, severity) = describe_simulation(summary.simulation.as_ref());
    children.push(coloured(line, severity_color(severity), small));
    for warning in &summary.warnings {
        children.push(
            Container::new()
                .padding(EdgeInsets::all(10.0))
                .decoration(
                    BoxDecoration::new()
                        .border(Border::all(severity_color(warning.severity), 1))
                        .border_radius(BorderRadius::circular(10.0)),
                )
                .child(coloured(
                    warning.message.clone(),
                    severity_color(warning.severity),
                    small,
                ))
                .into(),
        );
    }

    let dangerous = summary.is_dangerous();
    if dangerous {
        let ticked = acknowledged();
        children.push(
            GestureDetector::new()
                .on_tap(move |_: TapEvent| acknowledged.set(!acknowledged.peek()))
                .child(text(
                    &theme,
                    if ticked {
                        "☑ I understand the risks"
                    } else {
                        "☐ I understand the risks"
                    },
                    theme.font_size,
                    FontWeight::W600,
                ))
                .into(),
        );
    }
    let can_approve = !dangerous || acknowledged();
    let approve = can_approve
        .then(|| Box::new(move |_: TapEvent| on_approve.call(())) as Box<dyn FnMut(TapEvent)>);
    let reject = Box::new(move |_: TapEvent| on_reject.call(())) as Box<dyn FnMut(TapEvent)>;
    children.push(
        Row::new()
            .spacing(12)
            .children(vec![
                Widget::from(Expanded::new().child(button(
                    &theme,
                    "Reject",
                    Web3Variant::Outlined,
                    Some(reject),
                ))),
                Widget::from(Expanded::new().child(button(
                    &theme,
                    "Approve",
                    Web3Variant::Filled,
                    approve,
                ))),
            ])
            .into(),
    );
    frame(&theme, children)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::summary::Amount;

    #[test]
    fn lists_installed_wallets_first() {
        let list = installed_first(vec![
            WalletOption::new("a", "A"),
            WalletOption::new("b", "B").installed(true),
            WalletOption::new("c", "C"),
            WalletOption::new("d", "D").installed(true),
        ]);
        let ids: Vec<_> = list.iter().map(|w| w.id.as_str()).collect();
        assert_eq!(ids, ["b", "d", "a", "c"]);
    }

    #[test]
    fn describes_actions() {
        let eth = Amount::native(1_500_000_000_000_000_000u128, 18, "ETH");
        let to = "0x1111111111111111111111111111111111111111".to_owned();
        assert_eq!(
            describe_action(&TxAction::Transfer {
                from: None,
                to: to.clone(),
                amount: eth.clone(),
            }),
            "Send 1.5 ETH to 0x1111…1111"
        );
        assert!(
            describe_action(&TxAction::Approve {
                token: "0xtoken".into(),
                spender: to.clone(),
                amount: None,
            })
            .contains("spend all")
        );
        assert!(
            describe_action(&TxAction::Approve {
                token: "0xtoken".into(),
                spender: to.clone(),
                amount: Some(Amount::native(0, 6, "USDC")),
            })
            .starts_with("Revoke")
        );
        assert_eq!(
            describe_action(&TxAction::Trust {
                asset: "USDC".into(),
                limit: Some("0".into()),
            }),
            "Remove trust in USDC"
        );
        assert!(
            describe_action(&TxAction::Call {
                contract: to,
                function: Some("0xa9059cbb".into()),
                value: Some(eth),
            })
            .ends_with("(0xa9059cbb) with 1.5 ETH")
        );
    }

    #[test]
    fn describes_simulations() {
        assert_eq!(describe_simulation(None).1, Severity::Caution);
        assert_eq!(
            describe_simulation(Some(&Simulation::success(Some(21_000)))).1,
            Severity::Info
        );
        let (line, severity) = describe_simulation(Some(&Simulation::failure("reverted")));
        assert_eq!(severity, Severity::Danger);
        assert!(line.contains("reverted"));
    }
}
