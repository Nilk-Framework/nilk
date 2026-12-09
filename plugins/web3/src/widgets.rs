//! Ready-made widgets (#74) and their styles (#77): [`ConnectButton`],
//! [`AccountChip`] and [`NetworkSwitcher`].
//!
//! They read the wallet like the hooks do (the nearest
//! [`provide_wallet`](crate::provide_wallet), else
//! [`Wallet::global`](crate::Wallet::global)) and the colours from the
//! nearest [`provide_web3_theme`], else [`Web3Theme::light`].
//!
//! Builder:
//! ```ignore
//! Row::new().children(widgets![
//!     ConnectButton::new(),
//!     AccountChip::new().variant(Web3Variant::Compact),
//!     NetworkSwitcher::new().chains(vec![ChainId::ETHEREUM, ChainId::evm(137)]),
//! ])
//! ```
//!
//! `ui!` (Flutter's vocabulary):
//! ```ignore
//! ui! {
//!     Row(spacing: 8, children: [
//!         ConnectButton(variant: Web3Variant::Outlined),
//!         AccountChip(),
//!         NetworkSwitcher(chains: vec![ChainId::ETHEREUM, ChainId::evm(137)]),
//!     ])
//! }
//! ```
//!
//! `rsx!` (React Native's vocabulary):
//! ```ignore
//! rsx! {
//!     <View>
//!         <ConnectButton connector="walletconnect" />
//!         <AccountChip variant={Web3Variant::Compact} />
//!         <NetworkSwitcher chains={vec![ChainId::ETHEREUM, ChainId::evm(137)]} />
//!     </View>
//! }
//! ```

use nilk::prelude::*;
use nilk::{
    Border, BorderRadius, BoxDecoration, Color, Colors, EdgeInsets, FontWeight, TapEvent, TextStyle,
};

use crate::caip::ChainId;
use crate::config::Web3Config;
use crate::hooks::use_wallet;
use crate::wallet::{ConnectRequest, Status};

/// How a Web3 widget is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Web3Variant {
    /// The accent colour behind the text.
    #[default]
    Filled,
    /// An accent border and text, no fill.
    Outlined,
    /// Filled, smaller: for toolbars and lists.
    Compact,
}

/// The colours and sizes of the Web3 widgets.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Web3Theme {
    pub accent: Color,
    /// Text on the accent colour.
    pub on_accent: Color,
    /// Behind the account chip.
    pub surface: Color,
    pub text: Color,
    pub border: Color,
    /// Corner radius; large values make pills.
    pub radius: f32,
    pub font_size: f32,
}

impl Default for Web3Theme {
    fn default() -> Web3Theme {
        Web3Theme::light()
    }
}

impl Web3Theme {
    /// For light backgrounds: indigo on white.
    pub fn light() -> Web3Theme {
        Web3Theme {
            accent: Color::hex("#4F46E5"),
            on_accent: Colors::WHITE,
            surface: Color::hex("#F3F4F6"),
            text: Color::hex("#111827"),
            border: Color::hex("#E5E7EB"),
            radius: 999.0,
            font_size: 15.0,
        }
    }

    /// For dark backgrounds.
    pub fn dark() -> Web3Theme {
        Web3Theme {
            accent: Color::hex("#818CF8"),
            on_accent: Color::hex("#111827"),
            surface: Color::hex("#1F2937"),
            text: Color::hex("#F9FAFB"),
            border: Color::hex("#374151"),
            radius: 999.0,
            font_size: 15.0,
        }
    }

    pub fn accent(mut self, accent: Color) -> Web3Theme {
        self.accent = accent;
        self
    }

    pub fn radius(mut self, radius: f32) -> Web3Theme {
        self.radius = radius;
        self
    }

    pub fn font_size(mut self, size: f32) -> Web3Theme {
        self.font_size = size;
        self
    }

    /// How a button looks in `variant`.
    pub fn pill(&self, variant: Web3Variant) -> PillStyle {
        let filled = PillStyle {
            background: self.accent,
            foreground: self.on_accent,
            border: self.accent,
            padding: (16.0, 10.0),
            font_size: self.font_size,
        };
        match variant {
            Web3Variant::Filled => filled,
            Web3Variant::Outlined => PillStyle {
                background: Colors::TRANSPARENT,
                foreground: self.accent,
                ..filled
            },
            Web3Variant::Compact => filled.compact(),
        }
    }

    /// How a network in a [`NetworkSwitcher`] looks: the current one
    /// filled, the others outlined, smaller in `Compact`.
    pub fn network(&self, variant: Web3Variant, current: bool) -> PillStyle {
        let style = self.pill(if current {
            Web3Variant::Filled
        } else {
            Web3Variant::Outlined
        });
        if variant == Web3Variant::Compact {
            style.compact()
        } else {
            style
        }
    }

    /// How the account chip looks in `variant`.
    pub fn chip(&self, variant: Web3Variant) -> PillStyle {
        let base = PillStyle {
            background: self.surface,
            foreground: self.text,
            border: self.border,
            padding: (12.0, 8.0),
            font_size: self.font_size - 1.0,
        };
        match variant {
            Web3Variant::Filled => base,
            Web3Variant::Outlined => PillStyle {
                background: Colors::TRANSPARENT,
                ..base
            },
            Web3Variant::Compact => PillStyle {
                padding: (8.0, 4.0),
                font_size: self.font_size - 3.0,
                ..base
            },
        }
    }
}

/// The colours and sizes of one pill.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PillStyle {
    pub background: Color,
    pub foreground: Color,
    pub border: Color,
    /// Horizontal and vertical padding.
    pub padding: (f32, f32),
    pub font_size: f32,
}

impl PillStyle {
    fn compact(self) -> PillStyle {
        PillStyle {
            padding: (10.0, 6.0),
            font_size: self.font_size - 2.0,
            ..self
        }
    }
}

/// Gives `theme` to the Web3 widgets in this component and below.
pub fn provide_web3_theme(theme: Web3Theme) {
    nilk::provide_context(theme);
}

fn use_theme() -> Web3Theme {
    nilk::use_context::<Web3Theme>().unwrap_or_default()
}

/// A name to show for `chain`.
pub fn chain_name(chain: &ChainId) -> String {
    match (chain.namespace(), chain.reference()) {
        ("eip155", "1") => "Ethereum".into(),
        ("eip155", "11155111") => "Sepolia".into(),
        ("eip155", "137") => "Polygon".into(),
        ("eip155", "10") => "Optimism".into(),
        ("eip155", "8453") => "Base".into(),
        ("eip155", "42161") => "Arbitrum".into(),
        ("solana", "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdp") => "Solana".into(),
        ("solana", "EtWTRABZaYq6iMfeYKouRu166VU2xqa1") => "Solana Devnet".into(),
        ("stellar", "pubnet") => "Stellar".into(),
        ("stellar", "testnet") => "Stellar Testnet".into(),
        ("eip155", id) => format!("Chain {id}"),
        _ => chain.to_string(),
    }
}

type OnTap = Option<Box<dyn FnMut(TapEvent)>>;

/// A pill, tappable with `on_tap`.
fn pill(theme: &Web3Theme, style: PillStyle, label: String, on_tap: OnTap) -> Widget {
    let body = Container::new()
        .padding(EdgeInsets::symmetric(style.padding.0, style.padding.1))
        .decoration(
            BoxDecoration::new()
                .color(style.background)
                .border(Border::all(style.border, 1))
                .border_radius(BorderRadius::circular(theme.radius)),
        )
        .child(
            Text::new(label).style(
                TextStyle::new()
                    .color(style.foreground)
                    .font_size(style.font_size)
                    .font_weight(FontWeight::W600),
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

/// The chains to offer: `chains`, else the installed [`Web3Config`]'s,
/// else Ethereum.
fn chains_or_default(chains: Vec<ChainId>) -> Vec<ChainId> {
    if !chains.is_empty() {
        return chains;
    }
    Web3Config::get()
        .map(|c| c.chains.clone())
        .filter(|c| !c.is_empty())
        .unwrap_or_else(|| vec![ChainId::ETHEREUM])
}

/// Connects or disconnects. Its label follows the wallet: "Connect
/// wallet", "Connecting…", then the account's short address (a tap then
/// disconnects).
#[component]
pub fn ConnectButton(
    /// The connector to use (default `"walletconnect"`).
    #[props(default = "walletconnect".to_owned())]
    connector: String,
    /// The chains to ask for (default: the [`Web3Config`]'s).
    #[props(default)]
    chains: Vec<ChainId>,
    #[props(default)] variant: Web3Variant,
    /// The label while disconnected (default "Connect wallet").
    label: Option<String>,
) -> Widget {
    let wallet = use_wallet();
    let theme = use_theme();
    let (text, tap): (String, OnTap) = match wallet.status() {
        Status::Disconnected => (
            label.unwrap_or_else(|| "Connect wallet".into()),
            Some(Box::new(move |_| {
                let chains = chains_or_default(chains.clone());
                wallet.connect(&connector, ConnectRequest::new(chains));
            })),
        ),
        Status::Connecting => ("Connecting…".into(), None),
        Status::Connected => (
            wallet.account().map_or_else(
                || "Connected".into(),
                |a| crate::address::shorten(a.address(), 4),
            ),
            Some(Box::new(move |_| {
                wallet.disconnect();
            })),
        ),
    };
    pill(&theme, theme.pill(variant), text, tap)
}

/// The connected account: its short address and network. Nothing while
/// disconnected.
#[component]
pub fn AccountChip(#[props(default)] variant: Web3Variant) -> Widget {
    let wallet = use_wallet();
    let theme = use_theme();
    match wallet.account() {
        Some(account) => {
            let text = format!(
                "{} · {}",
                crate::address::shorten(account.address(), 4),
                chain_name(account.chain())
            );
            pill(&theme, theme.chip(variant), text, None)
        }
        None => Widget::Empty,
    }
}

/// The networks to switch between, the current one filled. A tap asks the
/// wallet to switch. Nothing while disconnected.
#[component]
pub fn NetworkSwitcher(
    /// The networks to offer (default: the [`Web3Config`]'s).
    #[props(default)]
    chains: Vec<ChainId>,
    #[props(default)] variant: Web3Variant,
) -> Widget {
    let wallet = use_wallet();
    let theme = use_theme();
    let Some(current) = wallet.chain() else {
        return Widget::Empty;
    };
    let pills: Vec<Widget> = chains_or_default(chains)
        .into_iter()
        .map(|chain| {
            let selected = chain == current;
            let tap: OnTap = (!selected).then(|| {
                let chain = chain.clone();
                Box::new(move |_: TapEvent| {
                    wallet.switch_chain(chain.clone());
                }) as Box<dyn FnMut(TapEvent)>
            });
            pill(
                &theme,
                theme.network(variant, selected),
                chain_name(&chain),
                tap,
            )
        })
        .collect();
    Wrap::new().spacing(8).children(pills).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variants_differ() {
        let theme = Web3Theme::light();
        let filled = theme.pill(Web3Variant::Filled);
        let outlined = theme.pill(Web3Variant::Outlined);
        let compact = theme.pill(Web3Variant::Compact);
        assert_eq!(filled.background, theme.accent);
        assert_eq!(outlined.background, Colors::TRANSPARENT);
        assert_eq!(outlined.foreground, theme.accent);
        assert!(compact.padding.0 < filled.padding.0);
        assert!(compact.font_size < filled.font_size);
        // The current network is filled whatever the variant; others not.
        assert_eq!(
            theme.network(Web3Variant::Outlined, true).background,
            theme.accent
        );
        assert_eq!(
            theme.network(Web3Variant::Filled, false).background,
            Colors::TRANSPARENT
        );
        assert!(theme.network(Web3Variant::Compact, true).font_size < filled.font_size);
    }

    #[test]
    fn dark_differs_from_light() {
        assert_ne!(Web3Theme::dark().accent, Web3Theme::light().accent);
        assert_ne!(
            Web3Theme::dark().chip(Web3Variant::Filled).background,
            Web3Theme::light().chip(Web3Variant::Filled).background
        );
    }

    #[test]
    fn names_chains() {
        assert_eq!(chain_name(&ChainId::ETHEREUM), "Ethereum");
        assert_eq!(chain_name(&ChainId::STELLAR_TESTNET), "Stellar Testnet");
        assert_eq!(chain_name(&ChainId::evm(999)), "Chain 999");
    }
}
