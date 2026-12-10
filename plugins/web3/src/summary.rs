//! What a transaction does, in plain terms, for the confirmation sheet
//! (#69–#73).
//!
//! Each chain crate decodes its transactions into a [`TxSummary`]
//! (`nilk_evm::summarize`, `nilk_solana::summarize`,
//! `nilk_stellar::summarize`) and can attach a [`Simulation`]. Then
//! [`TxSummary::check`] adds the [`Warning`]s that don't depend on the
//! chain: unlimited approvals, unknown contracts, a chain the session
//! doesn't have, a failed simulation.
//!
//! Warnings never block a transaction; the sheet shows them and the user
//! decides.

use serde::{Deserialize, Serialize};

use crate::caip::ChainId;

/// A decoded transaction.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TxSummary {
    /// The chain it runs on.
    pub chain: ChainId,
    /// The account that signs, if the transaction names it.
    pub from: Option<String>,
    /// What it does, in order.
    pub actions: Vec<TxAction>,
    /// The most it can cost in fees, when known before sending.
    pub fee: Option<Amount>,
    /// A memo or note attached to it.
    pub memo: Option<String>,
    /// The dry run's result, once [`TxSummary::simulated`] attached one.
    pub simulation: Option<Simulation>,
    /// What the user should know before signing, worst first.
    pub warnings: Vec<Warning>,
}

impl TxSummary {
    /// An empty summary on `chain`.
    pub fn new(chain: ChainId) -> TxSummary {
        TxSummary {
            chain,
            from: None,
            actions: Vec::new(),
            fee: None,
            memo: None,
            simulation: None,
            warnings: Vec::new(),
        }
    }

    /// Attaches a simulation's result.
    pub fn simulated(mut self, simulation: Simulation) -> TxSummary {
        self.simulation = Some(simulation);
        self
    }

    /// Adds a warning, unless one of the same kind and message is there.
    pub fn warn(&mut self, warning: Warning) {
        if !self.warnings.contains(&warning) {
            self.warnings.push(warning);
        }
        self.sort_warnings();
    }

    /// Adds the chain-independent warnings: see [`WarningKind`].
    pub fn check(mut self, checks: &Checks) -> TxSummary {
        for warning in checks.warnings(&self) {
            self.warn(warning);
        }
        self
    }

    /// The worst warning's severity, if any.
    pub fn severity(&self) -> Option<Severity> {
        self.warnings.iter().map(|w| w.severity).max()
    }

    /// Whether any warning is [`Severity::Danger`].
    pub fn is_dangerous(&self) -> bool {
        self.severity() == Some(Severity::Danger)
    }

    fn sort_warnings(&mut self) {
        self.warnings.sort_by_key(|w| std::cmp::Reverse(w.severity));
    }
}

/// One thing a transaction does.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[non_exhaustive]
pub enum TxAction {
    /// Sends the native coin or a token.
    Transfer {
        /// Who pays, when not the signer (ERC-20 `transferFrom`).
        from: Option<String>,
        to: String,
        amount: Amount,
    },
    /// Lets `spender` move up to `amount` of a token.
    Approve {
        /// The token contract, mint or asset.
        token: String,
        spender: String,
        /// `None`: no limit.
        amount: Option<Amount>,
    },
    /// Lets `operator` move every item of a collection (ERC-721/1155
    /// `setApprovalForAll`), or takes that back.
    ApproveAll {
        collection: String,
        operator: String,
        approved: bool,
    },
    /// Lets `spender` move one item of a collection (ERC-721 `approve`).
    ApproveItem {
        collection: String,
        spender: String,
        item: String,
    },
    /// Sends one asset and delivers another (a Stellar path payment, a
    /// swap).
    Exchange {
        to: String,
        /// The most it sends.
        send: Amount,
        /// The least it delivers.
        receive: Amount,
    },
    /// Changes what the account trusts (a Stellar trustline).
    Trust {
        asset: String,
        /// `None`: no limit. A zero limit removes the trustline.
        limit: Option<String>,
    },
    /// Changes who controls the account or how (Stellar set options).
    AccountChange {
        /// What changes, in plain words.
        description: String,
        /// Whether it can hand the account to someone else.
        dangerous: bool,
    },
    /// A call that wasn't decoded.
    Call {
        /// The contract or program.
        contract: String,
        /// The function: a name if known, else the selector or the
        /// instruction's first byte, in hex.
        function: Option<String>,
        /// The native coin it sends along.
        value: Option<Amount>,
    },
    /// Anything else, described.
    Other { description: String },
}

impl TxAction {
    /// The contract or program it calls, for the unknown-contract check.
    pub fn contract(&self) -> Option<&str> {
        match self {
            TxAction::Approve { token, .. } => Some(token),
            TxAction::ApproveAll { collection, .. } | TxAction::ApproveItem { collection, .. } => {
                Some(collection)
            }
            TxAction::Call { contract, .. } => Some(contract),
            TxAction::Transfer { amount, .. } => amount.token.as_deref(),
            _ => None,
        }
    }
}

/// An amount of a coin or token.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Amount {
    /// In the smallest unit (wei, lamports, stroops), as decimal digits.
    pub raw: String,
    /// How many of `raw`'s digits are after the point.
    pub decimals: u8,
    /// `ETH`, `USDC`; empty when unknown.
    pub symbol: String,
    /// The token's contract, mint or issuer; `None` for the native coin.
    pub token: Option<String>,
}

impl Amount {
    /// The chain's own coin.
    pub fn native(raw: impl ToString, decimals: u8, symbol: impl Into<String>) -> Amount {
        Amount {
            raw: raw.to_string(),
            decimals,
            symbol: symbol.into(),
            token: None,
        }
    }

    /// A token, by its contract, mint or issuer.
    pub fn token(
        raw: impl ToString,
        decimals: u8,
        symbol: impl Into<String>,
        token: impl Into<String>,
    ) -> Amount {
        Amount {
            raw: raw.to_string(),
            decimals,
            symbol: symbol.into(),
            token: Some(token.into()),
        }
    }

    /// The amount in whole units, without trailing zeros: `1.5`.
    pub fn value(&self) -> String {
        format_units(&self.raw, self.decimals)
    }

    /// Whether it is zero.
    pub fn is_zero(&self) -> bool {
        self.raw.bytes().all(|b| b == b'0')
    }
}

impl std::fmt::Display for Amount {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.symbol.is_empty() {
            f.write_str(&self.value())
        } else {
            write!(f, "{} {}", self.value(), self.symbol)
        }
    }
}

/// `raw` (decimal digits) with the point `decimals` from the right,
/// trailing zeros dropped: `format_units("1500", 3) == "1.5"`.
pub fn format_units(raw: &str, decimals: u8) -> String {
    let digits = raw.trim_start_matches('0');
    let decimals = decimals as usize;
    let (whole, fraction) = if digits.len() > decimals {
        digits.split_at(digits.len() - decimals)
    } else {
        ("", digits)
    };
    let fraction = format!("{fraction:0>decimals$}");
    let fraction = fraction.trim_end_matches('0');
    let whole = if whole.is_empty() { "0" } else { whole };
    if fraction.is_empty() {
        whole.to_owned()
    } else {
        format!("{whole}.{fraction}")
    }
}

/// A dry run of the transaction against the chain's current state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Simulation {
    /// Whether it would succeed.
    pub success: bool,
    /// Why it would fail, from the node.
    pub error: Option<String>,
    /// Gas or compute units it would use.
    pub units: Option<u64>,
    /// The fee it would cost, when the node says.
    pub fee: Option<Amount>,
    /// How balances would change, where the node reports it.
    pub balance_changes: Vec<BalanceChange>,
    /// The node's logs, for debugging.
    pub logs: Vec<String>,
}

impl Simulation {
    /// A run that would succeed.
    pub fn success(units: Option<u64>) -> Simulation {
        Simulation {
            success: true,
            error: None,
            units,
            fee: None,
            balance_changes: Vec::new(),
            logs: Vec::new(),
        }
    }

    /// A run that would fail with `error`.
    pub fn failure(error: impl Into<String>) -> Simulation {
        Simulation {
            success: false,
            error: Some(error.into()),
            units: None,
            fee: None,
            balance_changes: Vec::new(),
            logs: Vec::new(),
        }
    }
}

/// One account's balance change in a [`Simulation`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BalanceChange {
    pub account: String,
    /// How much it changes by.
    pub amount: Amount,
    /// Whether it goes up (`true`) or down.
    pub increase: bool,
}

/// How much a [`Warning`] matters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    /// Worth knowing.
    Info,
    /// Check before signing.
    Caution,
    /// Likely a mistake or a scam.
    Danger,
}

/// What kind of risk a [`Warning`] is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum WarningKind {
    /// An approval with no limit.
    UnlimitedApproval,
    /// An approval for every item of a collection.
    ApproveAll,
    /// A contract or program the app doesn't list as known.
    UnknownContract,
    /// The transaction's chain isn't one of the session's.
    ChainMismatch,
    /// The simulation says it would fail.
    SimulationFailed,
    /// It wasn't simulated (the node couldn't, or the app didn't ask).
    NotSimulated,
    /// It changes who controls the account (Stellar signers, thresholds,
    /// master weight).
    AccountTakeover,
    /// It removes a trustline or does something else that can't be
    /// undone easily.
    Irreversible,
}

/// Something the user should know before signing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Warning {
    pub kind: WarningKind,
    pub severity: Severity,
    /// One sentence for the user.
    pub message: String,
}

impl Warning {
    pub fn new(kind: WarningKind, severity: Severity, message: impl Into<String>) -> Warning {
        Warning {
            kind,
            severity,
            message: message.into(),
        }
    }
}

/// What [`TxSummary::check`] checks against.
#[derive(Debug, Clone, Default)]
pub struct Checks {
    /// The session's chains. Empty skips the chain check.
    pub session_chains: Vec<ChainId>,
    /// Contracts and programs the app trusts, compared without case.
    /// `None` skips the unknown-contract check.
    pub known_contracts: Option<Vec<String>>,
    /// Whether a missing simulation is worth a warning.
    pub expect_simulation: bool,
}

impl Checks {
    /// The warnings for `summary`.
    pub fn warnings(&self, summary: &TxSummary) -> Vec<Warning> {
        let mut out = Vec::new();
        if !self.session_chains.is_empty() && !self.session_chains.contains(&summary.chain) {
            out.push(Warning::new(
                WarningKind::ChainMismatch,
                Severity::Danger,
                format!(
                    "This transaction is for {}, which isn't a chain of the connected wallet.",
                    summary.chain
                ),
            ));
        }
        match &summary.simulation {
            Some(s) if !s.success => out.push(Warning::new(
                WarningKind::SimulationFailed,
                Severity::Danger,
                match &s.error {
                    Some(e) => format!("This transaction would fail: {e}"),
                    None => "This transaction would fail.".to_owned(),
                },
            )),
            None if self.expect_simulation => out.push(Warning::new(
                WarningKind::NotSimulated,
                Severity::Caution,
                "This transaction couldn't be checked before signing.",
            )),
            _ => {}
        }
        for action in &summary.actions {
            match action {
                TxAction::Approve {
                    token,
                    spender,
                    amount: None,
                } => out.push(Warning::new(
                    WarningKind::UnlimitedApproval,
                    Severity::Danger,
                    format!("{spender} could spend all of your {token}, now and later."),
                )),
                TxAction::ApproveAll {
                    collection,
                    operator,
                    approved: true,
                } => out.push(Warning::new(
                    WarningKind::ApproveAll,
                    Severity::Danger,
                    format!("{operator} could move every item you hold in {collection}."),
                )),
                TxAction::AccountChange {
                    description,
                    dangerous: true,
                } => out.push(Warning::new(
                    WarningKind::AccountTakeover,
                    Severity::Danger,
                    format!("{description}: this can hand control of the account to someone else."),
                )),
                _ => {}
            }
            if let (Some(known), Some(contract)) = (&self.known_contracts, action.contract())
                && !known.iter().any(|k| k.eq_ignore_ascii_case(contract))
            {
                out.push(Warning::new(
                    WarningKind::UnknownContract,
                    Severity::Caution,
                    format!("{contract} isn't a contract this app knows."),
                ));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eth() -> ChainId {
        ChainId::ETHEREUM
    }

    #[test]
    fn formats_units() {
        assert_eq!(format_units("1500000000000000000", 18), "1.5");
        assert_eq!(format_units("1", 18), "0.000000000000000001");
        assert_eq!(format_units("0", 6), "0");
        assert_eq!(format_units("", 6), "0");
        assert_eq!(format_units("1000000", 6), "1");
        assert_eq!(format_units("123", 0), "123");
        assert_eq!(Amount::native(10_000_000u64, 7, "XLM").to_string(), "1 XLM");
    }

    #[test]
    fn warns_about_an_unlimited_approval() {
        let mut s = TxSummary::new(eth());
        s.actions.push(TxAction::Approve {
            token: "0xtoken".into(),
            spender: "0xspender".into(),
            amount: None,
        });
        let s = s.check(&Checks::default());
        assert_eq!(s.warnings[0].kind, WarningKind::UnlimitedApproval);
        assert!(s.is_dangerous());
    }

    #[test]
    fn warns_about_approve_all() {
        let mut s = TxSummary::new(eth());
        s.actions.push(TxAction::ApproveAll {
            collection: "0xnft".into(),
            operator: "0xop".into(),
            approved: true,
        });
        let s = s.check(&Checks::default());
        assert_eq!(s.warnings[0].kind, WarningKind::ApproveAll);
        // Revoking is fine.
        let mut s = TxSummary::new(eth());
        s.actions.push(TxAction::ApproveAll {
            collection: "0xnft".into(),
            operator: "0xop".into(),
            approved: false,
        });
        assert!(s.check(&Checks::default()).warnings.is_empty());
    }

    #[test]
    fn warns_about_a_chain_mismatch() {
        let s = TxSummary::new(eth()).check(&Checks {
            session_chains: vec![ChainId::ETHEREUM_SEPOLIA],
            ..Checks::default()
        });
        assert_eq!(s.warnings[0].kind, WarningKind::ChainMismatch);
    }

    #[test]
    fn warns_about_a_failed_simulation_and_a_missing_one() {
        let s = TxSummary::new(eth())
            .simulated(Simulation::failure("execution reverted"))
            .check(&Checks::default());
        assert_eq!(s.warnings[0].kind, WarningKind::SimulationFailed);
        assert!(s.warnings[0].message.contains("execution reverted"));

        let s = TxSummary::new(eth()).check(&Checks {
            expect_simulation: true,
            ..Checks::default()
        });
        assert_eq!(s.warnings[0].kind, WarningKind::NotSimulated);
        assert_eq!(s.severity(), Some(Severity::Caution));
    }

    #[test]
    fn warns_about_unknown_contracts() {
        let mut s = TxSummary::new(eth());
        s.actions.push(TxAction::Call {
            contract: "0xAbC".into(),
            function: Some("0x12345678".into()),
            value: None,
        });
        let known = |list: &[&str]| Checks {
            known_contracts: Some(list.iter().map(|s| s.to_string()).collect()),
            ..Checks::default()
        };
        assert!(s.clone().check(&known(&["0xabc"])).warnings.is_empty());
        let w = s.check(&known(&["0xdef"])).warnings;
        assert_eq!(w[0].kind, WarningKind::UnknownContract);
    }

    #[test]
    fn warns_about_account_takeover() {
        let mut s = TxSummary::new(ChainId::STELLAR);
        s.actions.push(TxAction::AccountChange {
            description: "Adds a signer".into(),
            dangerous: true,
        });
        let s = s.check(&Checks::default());
        assert_eq!(s.warnings[0].kind, WarningKind::AccountTakeover);
    }

    #[test]
    fn sorts_warnings_worst_first_without_duplicates() {
        let mut s = TxSummary::new(eth());
        let info = Warning::new(WarningKind::Irreversible, Severity::Info, "a");
        let danger = Warning::new(WarningKind::ChainMismatch, Severity::Danger, "b");
        s.warn(info.clone());
        s.warn(danger.clone());
        s.warn(info.clone());
        assert_eq!(s.warnings, vec![danger, info]);
    }
}
