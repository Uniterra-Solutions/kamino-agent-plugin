//! Bridge route list, protocol amount/fee bounds, quote policy, request
//! policy gates and preview time-window checks.
//!
//! ListRoutes owns the four approved bidirectional native-USDC routes, their
//! product direction policy and the unsupported-route refusal.
//! CheckProtocolAmount owns explicit amount bounds and amount/fee-bound pairs.
//! QuoteTransfer owns Standard/Fast mode policy, the standard zero protocol
//! fee, Fast allowance capacity refusal, quote fee-bound/cap/maximum-debit/
//! minimum-received derivation and explicit unknown-cost answers. The request
//! policy flow owns precheck/quote/approval gates. This module never reads a
//! clock, performs I/O, names a chain adapter or plugin, or keeps retry or
//! attestation waiting inside a state machine. Time is supplied by the Host as
//! discrete timestamps.
//!
//! The canonical digest encoder stays private to this crate:
//!
//! ```compile_fail
//! use uniclaviger_component_bridge_transfer::policy::validate_preview_time;
//! ```

use uniclaviger_data::bridge::*;
use uniclaviger_data::shapes::Timestamp;

uniclaviger_kernel::machine! {
    /// ListRoutes operation: Requested + Start runs the private approved-route
    /// judgement and answers Routes or UnsupportedRoute. Every other cell is
    /// an explicit reject returning None with no self-loop.
    pub list_routes_flow {
        initial: Requested;
        states { Requested, Classifying }
        terminal { Routes, UnsupportedRoute }
        events { Start, Routes, UnsupportedRoute }
        open {}
        transitions {
            Requested {
                Start => Classifying,
            }
            Classifying {
                Routes => Routes,
                UnsupportedRoute => UnsupportedRoute,
            }
        }
        reject {
            Requested { Routes, UnsupportedRoute }
            Classifying { Start }
        }
    }
}

/// Declared input for one ListRoutes call. `All` lists the approved routes;
/// `Route` asks whether the requested direction is one of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListRoutesInput {
    All,
    Route {
        source: BridgeChain,
        destination: BridgeChain,
    },
}

/// Typed answer of the single ListRoutes operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListRoutesOutcome {
    Routes([BridgeRoute; 4]),
    UnsupportedRoute,
}

impl ListRoutesOutcome {
    pub fn terminal_state(self) -> list_routes_flow::State {
        match self {
            Self::Routes(_) => list_routes_flow::State::Routes,
            Self::UnsupportedRoute => list_routes_flow::State::UnsupportedRoute,
        }
    }
}

/// The single public ListRoutes operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ListRoutesTask;

impl ListRoutesTask {
    pub fn new() -> Self {
        Self
    }

    pub fn list_routes(&self, input: ListRoutesInput) -> ListRoutesOutcome {
        let mut state = list_routes_flow::State::Requested;
        state = state
            .step(list_routes_flow::Event::Start)
            .expect("list_routes_flow accepts Start from Requested");
        let outcome = judge_list_routes(input);
        let event = match outcome {
            ListRoutesOutcome::Routes(_) => list_routes_flow::Event::Routes,
            ListRoutesOutcome::UnsupportedRoute => list_routes_flow::Event::UnsupportedRoute,
        };
        let terminal = state
            .step(event)
            .expect("list_routes_flow declares the judged terminal");
        debug_assert_eq!(terminal, outcome.terminal_state());
        outcome
    }
}

fn approved_routes() -> [BridgeRoute; 4] {
    [
        BridgeRoute::new(BridgeChain::EthereumMainnet, BridgeChain::SolanaMainnetBeta),
        BridgeRoute::new(BridgeChain::SolanaMainnetBeta, BridgeChain::EthereumMainnet),
        BridgeRoute::new(BridgeChain::ArbitrumOne, BridgeChain::SolanaMainnetBeta),
        BridgeRoute::new(BridgeChain::SolanaMainnetBeta, BridgeChain::ArbitrumOne),
    ]
}

fn route_approved(source: BridgeChain, destination: BridgeChain) -> bool {
    approved_routes()
        .iter()
        .any(|route| route.source() == source && route.destination() == destination)
}

fn judge_list_routes(input: ListRoutesInput) -> ListRoutesOutcome {
    match input {
        ListRoutesInput::All => ListRoutesOutcome::Routes(approved_routes()),
        ListRoutesInput::Route {
            source,
            destination,
        } => {
            if route_approved(source, destination) {
                ListRoutesOutcome::Routes(approved_routes())
            } else {
                ListRoutesOutcome::UnsupportedRoute
            }
        }
    }
}

uniclaviger_kernel::machine! {
    /// CheckProtocolAmount operation: Requested + Start runs the private
    /// amount/fee-bound judgement and answers Checked or Refused. Every other
    /// cell is an explicit reject returning None with no self-loop.
    pub check_protocol_amount_flow {
        initial: Requested;
        states { Requested, Checking }
        terminal { Checked, Refused }
        events { Start, Checked, Refused }
        open {}
        transitions {
            Requested {
                Start => Checking,
            }
            Checking {
                Checked => Checked,
                Refused => Refused,
            }
        }
        reject {
            Requested { Checked, Refused }
            Checking { Start }
        }
    }
}

/// Declared input for one CheckProtocolAmount call. `AmountText` parses a
/// canonical textual amount; `Amount` checks amount bounds; `Terms` checks an
/// explicit amount/fee bound pair and derives maximum debit and minimum
/// received. Quote fee-bound/cap policy is answered by QuoteTransfer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckProtocolAmountInput {
    AmountText { text: String },
    Amount { amount: UsdcAmount },
    Terms {
        amount: UsdcAmount,
        fee_bound: UsdcFee,
    },
}

/// Typed answer of the single CheckProtocolAmount operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckProtocolAmountOutcome {
    pub terminal: check_protocol_amount_flow::State,
    pub amount: Option<UsdcAmount>,
    pub base_units: Option<u64>,
    pub protocol_fee_base_units: Option<u64>,
    pub fee_bound: Option<UsdcFee>,
    pub fee_bound_base_units: Option<u64>,
    pub max_debit_base_units: Option<u64>,
    pub min_received_base_units: Option<u64>,
    pub net_received_base_units: Option<u64>,
    pub error_code: Option<BridgeErrorCode>,
    pub missing_reasons: Vec<BridgeFieldReason>,
}

impl CheckProtocolAmountOutcome {
    pub fn terminal_state(&self) -> check_protocol_amount_flow::State {
        if self.error_code.is_some() {
            check_protocol_amount_flow::State::Refused
        } else {
            check_protocol_amount_flow::State::Checked
        }
    }
}

/// The single public CheckProtocolAmount operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct CheckProtocolAmountTask;

impl CheckProtocolAmountTask {
    pub fn new() -> Self {
        Self
    }

    pub fn check(&self, input: CheckProtocolAmountInput) -> CheckProtocolAmountOutcome {
        let mut state = check_protocol_amount_flow::State::Requested;
        state = state
            .step(check_protocol_amount_flow::Event::Start)
            .expect("check_protocol_amount_flow accepts Start from Requested");
        let outcome = judge_check_protocol_amount(input);
        let event = match outcome.terminal_state() {
            check_protocol_amount_flow::State::Checked => check_protocol_amount_flow::Event::Checked,
            check_protocol_amount_flow::State::Refused => check_protocol_amount_flow::Event::Refused,
            other => panic!("unexpected CheckProtocolAmount terminal {other:?}"),
        };
        let terminal = state
            .step(event)
            .expect("check_protocol_amount_flow declares the judged terminal");
        debug_assert_eq!(terminal, outcome.terminal_state());
        outcome
    }
}

fn amount_missing_reason(field: &str, reason: &str) -> BridgeFieldReason {
    BridgeFieldReason::new(field, reason).expect("static bridge amount reason is valid")
}

fn amount_outcome(
    amount: Option<UsdcAmount>,
    error_code: Option<BridgeErrorCode>,
    missing_reasons: Vec<BridgeFieldReason>,
) -> CheckProtocolAmountOutcome {
    CheckProtocolAmountOutcome {
        terminal: if error_code.is_some() {
            check_protocol_amount_flow::State::Refused
        } else {
            check_protocol_amount_flow::State::Checked
        },
        amount,
        base_units: amount.map(UsdcAmount::base_units),
        protocol_fee_base_units: None,
        fee_bound: None,
        fee_bound_base_units: None,
        max_debit_base_units: None,
        min_received_base_units: None,
        net_received_base_units: None,
        error_code,
        missing_reasons,
    }
}

fn judge_amount_bounds(amount: UsdcAmount) -> Option<BridgeErrorCode> {
    if amount.base_units() == 0 || amount.base_units() > MAX_BRIDGE_USDC_BASE_UNITS {
        Some(BridgeErrorCode::AmountOutOfBounds)
    } else {
        None
    }
}

fn parse_amount_text(text: &str) -> Result<(UsdcAmount, u64), (BridgeErrorCode, &'static str)> {
    let invalid = |reason| (BridgeErrorCode::InvalidAmount, reason);
    if text.is_empty() {
        return Err(invalid("amount must be canonical positive decimal"));
    }
    if text.starts_with('-') {
        return Err(invalid("amount must be canonical positive decimal"));
    }
    if text.starts_with('+') || text.chars().any(char::is_whitespace) {
        return Err(invalid("amount must be canonical positive decimal"));
    }
    let mut parts = text.split('.');
    let integer = parts.next().unwrap_or("");
    let fraction = parts.next();
    if parts.next().is_some()
        || integer.is_empty()
        || !integer.bytes().all(|byte| byte.is_ascii_digit())
        || (integer.len() > 1 && integer.starts_with('0'))
    {
        return Err(invalid("amount must be canonical positive decimal"));
    }
    let fraction_text = match fraction {
        None => "",
        Some(value) => {
            if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err(invalid("amount must be canonical positive decimal"));
            }
            if value.len() > usize::from(MAX_USDC_DECIMALS) {
                return Err((
                    BridgeErrorCode::InvalidAmount,
                    "more than 6 decimal places",
                ));
            }
            value
        }
    };
    let above_limit = || {
        (
            BridgeErrorCode::AmountOutOfBounds,
            "exceeds 10,000,000 USDC per-transfer limit",
        )
    };
    let whole: u128 = integer.parse().map_err(|_| above_limit())?;
    let mut fraction_units: u128 = 0;
    for byte in fraction_text.bytes() {
        fraction_units = fraction_units * 10 + u128::from(byte - b'0');
    }
    for _ in fraction_text.len()..usize::from(MAX_USDC_DECIMALS) {
        fraction_units *= 10;
    }
    let units = whole
        .checked_mul(1_000_000)
        .and_then(|value| value.checked_add(fraction_units))
        .ok_or_else(above_limit)?;
    if units == 0 {
        return Err((
            BridgeErrorCode::InvalidAmount,
            "amount must be greater than zero",
        ));
    }
    if units > u128::from(MAX_BRIDGE_USDC_BASE_UNITS) {
        return Err(above_limit());
    }
    let base_units = u64::try_from(units).map_err(|_| above_limit())?;
    let amount = UsdcAmount::new(base_units).map_err(|_| above_limit())?;
    Ok((amount, base_units))
}

fn judge_check_protocol_amount(input: CheckProtocolAmountInput) -> CheckProtocolAmountOutcome {
    match input {
        CheckProtocolAmountInput::AmountText { text } => match parse_amount_text(&text) {
            Ok((amount, base_units)) => CheckProtocolAmountOutcome {
                amount: Some(amount),
                base_units: Some(base_units),
                ..amount_outcome(Some(amount), None, Vec::new())
            },
            Err((code, reason)) => amount_outcome(
                None,
                Some(code),
                vec![amount_missing_reason("amount", reason)],
            ),
        },
        CheckProtocolAmountInput::Amount { amount } => {
            if let Some(code) = judge_amount_bounds(amount) {
                return amount_outcome(
                    None,
                    Some(code),
                    vec![amount_missing_reason(
                        "amount",
                        "provide a native USDC amount between 0.000001 and 10000000",
                    )],
                );
            }
            amount_outcome(Some(amount), None, Vec::new())
        }
        CheckProtocolAmountInput::Terms { amount, fee_bound } => {
            if let Some(code) = judge_amount_bounds(amount) {
                return amount_outcome(
                    None,
                    Some(code),
                    vec![amount_missing_reason(
                        "amount",
                        "provide a native USDC amount between 0.000001 and 10000000",
                    )],
                );
            }
            if fee_bound.base_units() >= amount.base_units() {
                return CheckProtocolAmountOutcome {
                    fee_bound: Some(fee_bound),
                    fee_bound_base_units: Some(fee_bound.base_units()),
                    ..amount_outcome(
                        Some(amount),
                        Some(BridgeErrorCode::InvalidFeeBound),
                        vec![amount_missing_reason(
                            "feeBound",
                            "fee bound must be less than the transfer amount",
                        )],
                    )
                };
            }
            let max_debit_units = amount
                .base_units()
                .checked_add(fee_bound.base_units())
                .expect("bounded amount and fee bound fit u64");
            let min_received_units = amount.base_units() - fee_bound.base_units();
            let mut outcome = amount_outcome(Some(amount), None, Vec::new());
            outcome.fee_bound = Some(fee_bound);
            outcome.fee_bound_base_units = Some(fee_bound.base_units());
            outcome.max_debit_base_units = Some(max_debit_units);
            outcome.min_received_base_units = Some(min_received_units);
            outcome
        }
    }
}

uniclaviger_kernel::machine! {
    /// QuoteTransfer operation: Requested + Terms runs the private quote
    /// terms judgement (Standard/Fast mode, standard fee, bounds, Fast
    /// allowance capacity and unknown protocol/allowance answers). Accepted
    /// terms request the Costs permit; supplied cost facts answer all-known
    /// Quote or explicit unknown costs. Every other cell is an explicit reject
    /// returning None with no self-loop.
    pub quote_transfer_flow {
        initial: Requested;
        states { Requested, ResolvingTerms, ResolvingCosts, Finalizing }
        terminal {
            Quote, WithUnknownCosts, InvalidAmount, FeeExceeded, CapacityInsufficient
        }
        events {
            Begin, TermsAccepted, TermsRefused, TermsUnknown,
            CostsResolved, CostsUnknown, Finalize, ReachQuote,
            ReachWithUnknownCosts, ReachInvalidAmount, ReachFeeExceeded,
            ReachCapacityInsufficient
        }
        open {}
        transitions {
            Requested {
                Begin => ResolvingTerms,
            }
            ResolvingTerms {
                TermsAccepted => ResolvingCosts,
                TermsRefused => Finalizing,
                TermsUnknown => Finalizing,
            }
            ResolvingCosts {
                CostsResolved => Finalizing,
                CostsUnknown => Finalizing,
            }
            Finalizing {
                Finalize => Finalizing,
                ReachQuote => Quote,
                ReachWithUnknownCosts => WithUnknownCosts,
                ReachInvalidAmount => InvalidAmount,
                ReachFeeExceeded => FeeExceeded,
                ReachCapacityInsufficient => CapacityInsufficient,
            }
        }
        reject {
            Requested { TermsAccepted, TermsRefused, TermsUnknown, CostsResolved, CostsUnknown, Finalize, ReachQuote, ReachWithUnknownCosts, ReachInvalidAmount, ReachFeeExceeded, ReachCapacityInsufficient }
            ResolvingTerms { Begin, CostsResolved, CostsUnknown, Finalize, ReachQuote, ReachWithUnknownCosts, ReachInvalidAmount, ReachFeeExceeded, ReachCapacityInsufficient }
            ResolvingCosts { Begin, TermsAccepted, TermsRefused, TermsUnknown, Finalize, ReachQuote, ReachWithUnknownCosts, ReachInvalidAmount, ReachFeeExceeded, ReachCapacityInsufficient }
            Finalizing { Begin, TermsAccepted, TermsRefused, TermsUnknown, CostsResolved, CostsUnknown }
        }
    }
}

/// Named quote refusal/failure classification owned by QuoteTransfer. The Host
/// maps each named failure to its CLI error code and retry posture without
/// re-judging quote policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum QuoteTransferFailure {
    InvalidFee,
    AmountOutOfBounds,
    NetAmountNotPositive,
    InvalidFeeBound,
    MaxDebitExceeded,
    ProtocolFeeUnknown,
    FastAllowanceUnknown,
    CapacityInsufficient,
}

impl QuoteTransferFailure {
    pub fn error_code(self) -> BridgeErrorCode {
        match self {
            Self::InvalidFee | Self::InvalidFeeBound => BridgeErrorCode::InvalidFeeBound,
            Self::AmountOutOfBounds => BridgeErrorCode::AmountOutOfBounds,
            Self::NetAmountNotPositive => BridgeErrorCode::NetAmountNotPositive,
            Self::MaxDebitExceeded => BridgeErrorCode::InvalidInput,
            Self::ProtocolFeeUnknown => BridgeErrorCode::FeeUnknown,
            Self::FastAllowanceUnknown => BridgeErrorCode::QuoteUnavailable,
            Self::CapacityInsufficient => BridgeErrorCode::FeeExceeded,
        }
    }
}

/// Declared Terms input for one QuoteTransfer call. `protocol_fee` is the
/// protocol fee cost fact calculated by the CCTP adapter; `protocol_fee_invalid`
/// records invalid protocol fee arithmetic. `fast_allowance_base_units` is the
/// neutral observed Fast allowance fact. Mode policy, the standard zero fee,
/// bounds and unknown-cost answers are judged privately by QuoteTransfer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuoteTransferInput {
    pub route: BridgeRoute,
    pub amount: UsdcAmount,
    pub mode: BridgeMode,
    pub fee_cap: Option<UsdcFee>,
    pub protocol_fee: Fact<UsdcFee>,
    pub protocol_fee_invalid: bool,
    pub fast_allowance_base_units: Fact<u64>,
    pub quoted_at: Timestamp,
}

/// Declared Costs input supplied after the Terms permit succeeds: Host-
/// observed native chain fee, approval cost and Solana rent facts. Unknown
/// facts carry explicit reasons and are never filled with zero.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuoteTransferCosts {
    pub source_native_fee: Fact<NativeFee>,
    pub destination_native_fee: Fact<NativeFee>,
    pub approve_cost: Fact<NativeFee>,
    pub solana_rent: Fact<SolanaRentEstimate>,
}

/// Opaque accepted-terms token returned by the Terms permit and consumed by
/// the Costs permit of the same QuoteTransfer flow.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuoteTransferCostsRequest {
    route: BridgeRoute,
    amount: UsdcAmount,
    mode: BridgeMode,
    quoted_at: Timestamp,
    protocol_fee: Fact<UsdcFee>,
    protocol_fee_base_units: Option<u64>,
    fee_bound: Option<UsdcFee>,
    fee_bound_base_units: Option<u64>,
    max_debit_base_units: Option<u64>,
    min_received_base_units: Option<u64>,
    net_received_base_units: Option<u64>,
}

/// Intermediate result of the Terms permit: either the Costs permit request or
/// an early terminal outcome (refused or explicit unknown protocol/allowance).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuoteTransferStep {
    NeedsCosts(QuoteTransferCostsRequest),
    Complete(QuoteTransferOutcome),
}

/// Complete QuoteTransfer answer with checked quote facts, explicit unknown
/// cost facts, named failure and missing reasons. Missing values are never
/// filled with zero.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuoteTransferOutcome {
    pub terminal: quote_transfer_flow::State,
    pub route: BridgeRoute,
    pub amount: UsdcAmount,
    pub mode: BridgeMode,
    pub quoted_at: Timestamp,
    pub protocol_fee: Fact<UsdcFee>,
    pub protocol_fee_base_units: Option<u64>,
    pub fee_bound: Option<UsdcFee>,
    pub fee_bound_base_units: Option<u64>,
    pub max_debit_base_units: Option<u64>,
    pub min_received_base_units: Option<u64>,
    pub net_received_base_units: Option<u64>,
    pub costs: Option<QuoteTransferCosts>,
    pub failure: Option<QuoteTransferFailure>,
    pub missing_reasons: Vec<BridgeFieldReason>,
    pub alternatives: Vec<String>,
    pub re_quote_allowed: bool,
}

impl QuoteTransferOutcome {
    pub fn error_code(&self) -> Option<BridgeErrorCode> {
        self.failure.map(QuoteTransferFailure::error_code)
    }
}

/// The single public QuoteTransfer operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct QuoteTransferTask;

impl QuoteTransferTask {
    pub fn new() -> Self {
        Self
    }

    /// Terms permit: start the closed flow and judge protocol terms, bounds and
    /// Fast allowance capacity. Returns the Costs permit request when terms
    /// pass, otherwise an early terminal outcome.
    pub fn terms(&self, input: QuoteTransferInput) -> QuoteTransferStep {
        let mut state = quote_transfer_flow::State::Requested;
        state = state
            .step(quote_transfer_flow::Event::Begin)
            .expect("quote_transfer_flow accepts Begin from Requested");
        match judge_quote_terms(input) {
            Ok(request) => {
                let next = state
                    .step(quote_transfer_flow::Event::TermsAccepted)
                    .expect("quote_transfer_flow declares accepted terms");
                debug_assert_eq!(next, quote_transfer_flow::State::ResolvingCosts);
                QuoteTransferStep::NeedsCosts(request)
            }
            Err(outcome) => {
                let terms_event = if outcome.terminal == quote_transfer_flow::State::WithUnknownCosts
                {
                    quote_transfer_flow::Event::TermsUnknown
                } else {
                    quote_transfer_flow::Event::TermsRefused
                };
                let terminal = drive_quote_terminal(state, terms_event, outcome.terminal);
                debug_assert_eq!(terminal, outcome.terminal);
                QuoteTransferStep::Complete(outcome)
            }
        }
    }

    /// Costs permit: finish the same flow with Host-observed native cost facts
    /// and answer Quote when all costs are known or WithUnknownCosts when any
    /// cost fact is explicitly unknown.
    pub fn costs(
        &self,
        request: QuoteTransferCostsRequest,
        costs: QuoteTransferCosts,
    ) -> QuoteTransferOutcome {
        let outcome = judge_quote_costs(request, costs);
        let event = if outcome.terminal == quote_transfer_flow::State::Quote {
            quote_transfer_flow::Event::CostsResolved
        } else {
            quote_transfer_flow::Event::CostsUnknown
        };
        let terminal = drive_quote_terminal(
            quote_transfer_flow::State::ResolvingCosts,
            event,
            outcome.terminal,
        );
        debug_assert_eq!(terminal, outcome.terminal);
        outcome
    }
}

fn drive_quote_terminal(
    state: quote_transfer_flow::State,
    stage_event: quote_transfer_flow::Event,
    terminal: quote_transfer_flow::State,
) -> quote_transfer_flow::State {
    let mut state = state
        .step(stage_event)
        .expect("quote_transfer_flow declares the judged stage event");
    state = state
        .step(quote_transfer_flow::Event::Finalize)
        .expect("quote_transfer_flow declares Finalize from Finalizing");
    let reach = match terminal {
        quote_transfer_flow::State::Quote => quote_transfer_flow::Event::ReachQuote,
        quote_transfer_flow::State::WithUnknownCosts => {
            quote_transfer_flow::Event::ReachWithUnknownCosts
        }
        quote_transfer_flow::State::InvalidAmount => quote_transfer_flow::Event::ReachInvalidAmount,
        quote_transfer_flow::State::FeeExceeded => quote_transfer_flow::Event::ReachFeeExceeded,
        quote_transfer_flow::State::CapacityInsufficient => {
            quote_transfer_flow::Event::ReachCapacityInsufficient
        }
        other => panic!("unexpected QuoteTransfer terminal {other:?}"),
    };
    state
        .step(reach)
        .expect("quote_transfer_flow declares the judged terminal")
}

fn quote_missing_reason(field: &str, reason: &str) -> BridgeFieldReason {
    BridgeFieldReason::new(field, reason).expect("static bridge quote reason is valid")
}

#[derive(Debug, Clone, Default)]
struct QuoteBounds {
    protocol_fee_base_units: Option<u64>,
    fee_bound: Option<UsdcFee>,
    fee_bound_base_units: Option<u64>,
    max_debit_base_units: Option<u64>,
    min_received_base_units: Option<u64>,
    net_received_base_units: Option<u64>,
    failure: Option<QuoteTransferFailure>,
    missing_reasons: Vec<BridgeFieldReason>,
}

fn quote_terminal_for(failure: QuoteTransferFailure) -> quote_transfer_flow::State {
    match failure {
        QuoteTransferFailure::InvalidFee
        | QuoteTransferFailure::AmountOutOfBounds => quote_transfer_flow::State::InvalidAmount,
        QuoteTransferFailure::NetAmountNotPositive
        | QuoteTransferFailure::InvalidFeeBound
        | QuoteTransferFailure::MaxDebitExceeded => quote_transfer_flow::State::FeeExceeded,
        QuoteTransferFailure::ProtocolFeeUnknown
        | QuoteTransferFailure::FastAllowanceUnknown => {
            quote_transfer_flow::State::WithUnknownCosts
        }
        QuoteTransferFailure::CapacityInsufficient => {
            quote_transfer_flow::State::CapacityInsufficient
        }
    }
}

fn quote_failure_outcome(
    input: &QuoteTransferInput,
    protocol_fee: Fact<UsdcFee>,
    bounds: QuoteBounds,
) -> QuoteTransferOutcome {
    let failure = bounds
        .failure
        .expect("quote failure outcome requires a named failure");
    QuoteTransferOutcome {
        terminal: quote_terminal_for(failure),
        route: input.route,
        amount: input.amount,
        mode: input.mode,
        quoted_at: input.quoted_at,
        protocol_fee,
        protocol_fee_base_units: bounds.protocol_fee_base_units,
        fee_bound: bounds.fee_bound,
        fee_bound_base_units: bounds.fee_bound_base_units,
        max_debit_base_units: bounds.max_debit_base_units,
        min_received_base_units: bounds.min_received_base_units,
        net_received_base_units: bounds.net_received_base_units,
        costs: None,
        failure: Some(failure),
        missing_reasons: bounds.missing_reasons,
        alternatives: Vec::new(),
        re_quote_allowed: false,
    }
}

fn judge_quote_bounds(
    amount: UsdcAmount,
    protocol_fee: &Fact<UsdcFee>,
    fee_cap: Option<UsdcFee>,
) -> QuoteBounds {
    let mut bounds = QuoteBounds::default();
    if amount.base_units() == 0 || amount.base_units() > MAX_BRIDGE_USDC_BASE_UNITS {
        bounds.failure = Some(QuoteTransferFailure::AmountOutOfBounds);
        bounds.missing_reasons = vec![quote_missing_reason(
            "amount",
            "provide a native USDC amount between 0.000001 and 10000000",
        )];
        return bounds;
    }
    let fee = match protocol_fee {
        Fact::Known(fee) => *fee,
        Fact::Unknown(_) => {
            bounds.failure = Some(QuoteTransferFailure::ProtocolFeeUnknown);
            bounds.missing_reasons = vec![
                quote_missing_reason(
                    "protocolFeeBaseUnits",
                    "protocol fee unknown; Iris fee endpoint unavailable",
                ),
                quote_missing_reason(
                    "minReceivedBaseUnits",
                    "cannot compute minimum received without protocol fee",
                ),
            ];
            return bounds;
        }
    };
    let fee_units = fee.base_units();
    let amount_units = amount.base_units();
    let net_received_units = amount_units.saturating_sub(fee_units);
    if fee_units >= amount_units {
        let bound = fee_cap.unwrap_or(fee);
        bounds.protocol_fee_base_units = Some(fee_units);
        bounds.fee_bound = Some(bound);
        bounds.fee_bound_base_units = Some(bound.base_units());
        bounds.max_debit_base_units = Some(amount_units + bound.base_units());
        bounds.min_received_base_units = Some(0);
        bounds.net_received_base_units = Some(0);
        bounds.failure = Some(QuoteTransferFailure::NetAmountNotPositive);
        bounds.missing_reasons = vec![quote_missing_reason(
            "netReceivedBaseUnits",
            "net received must be greater than zero",
        )];
        return bounds;
    }
    if let Some(cap) = fee_cap {
        if cap.base_units() < fee_units {
            bounds.protocol_fee_base_units = Some(fee_units);
            bounds.fee_bound = Some(cap);
            bounds.fee_bound_base_units = Some(cap.base_units());
            bounds.max_debit_base_units = Some(amount_units + cap.base_units());
            bounds.min_received_base_units = Some(net_received_units);
            bounds.net_received_base_units = Some(net_received_units);
            bounds.failure = Some(QuoteTransferFailure::InvalidFeeBound);
            bounds.missing_reasons = vec![quote_missing_reason(
                "maxFeeBaseUnits",
                "fee bound is below quoted protocol fee",
            )];
            return bounds;
        }
    }
    let fee_bound = fee_cap.unwrap_or(fee);
    if fee_bound.base_units() >= amount_units {
        bounds.protocol_fee_base_units = Some(fee_units);
        bounds.fee_bound = Some(fee_bound);
        bounds.fee_bound_base_units = Some(fee_bound.base_units());
        bounds.failure = Some(QuoteTransferFailure::InvalidFeeBound);
        bounds.missing_reasons = vec![quote_missing_reason(
            "feeBound",
            "fee bound must be less than the transfer amount",
        )];
        return bounds;
    }
    let max_debit_units = amount_units
        .checked_add(fee_bound.base_units())
        .expect("bounded amount and fee bound fit u64");
    let min_received_units = amount_units - fee_bound.base_units();
    bounds.protocol_fee_base_units = Some(fee_units);
    bounds.fee_bound = Some(fee_bound);
    bounds.fee_bound_base_units = Some(fee_bound.base_units());
    bounds.max_debit_base_units = Some(max_debit_units);
    bounds.min_received_base_units = Some(min_received_units);
    bounds.net_received_base_units = Some(net_received_units);
    if max_debit_units > MAX_BRIDGE_USDC_BASE_UNITS {
        bounds.failure = Some(QuoteTransferFailure::MaxDebitExceeded);
        bounds.missing_reasons = vec![quote_missing_reason(
            "maxDebit",
            "maximum debit exceeds the native USDC limit",
        )];
    }
    bounds
}

fn judge_quote_terms(
    input: QuoteTransferInput,
) -> Result<QuoteTransferCostsRequest, QuoteTransferOutcome> {
    if input.mode == BridgeMode::Fast && input.protocol_fee_invalid {
        let bounds = QuoteBounds {
            failure: Some(QuoteTransferFailure::InvalidFee),
            ..QuoteBounds::default()
        };
        return Err(quote_failure_outcome(
            &input,
            input.protocol_fee.clone(),
            bounds,
        ));
    }
    let protocol_fee = if input.mode == BridgeMode::Standard {
        Fact::Known(UsdcFee::ZERO)
    } else {
        input.protocol_fee.clone()
    };
    if input.mode == BridgeMode::Fast {
        if let Fact::Unknown(_) = protocol_fee {
            let bounds = QuoteBounds {
                failure: Some(QuoteTransferFailure::ProtocolFeeUnknown),
                missing_reasons: vec![
                    quote_missing_reason(
                        "protocolFeeBaseUnits",
                        "protocol fee unknown; Iris fee endpoint unavailable",
                    ),
                    quote_missing_reason(
                        "minReceivedBaseUnits",
                        "cannot compute minimum received without protocol fee",
                    ),
                ],
                ..QuoteBounds::default()
            };
            return Err(quote_failure_outcome(
                &input,
                protocol_fee,
                bounds,
            ));
        }
    }
    let bounds = judge_quote_bounds(input.amount, &protocol_fee, input.fee_cap);
    if bounds.failure.is_some() {
        return Err(quote_failure_outcome(&input, protocol_fee, bounds));
    }
    if input.mode == BridgeMode::Fast {
        match &input.fast_allowance_base_units {
            Fact::Known(allowance) if *allowance < input.amount.base_units() => {
                let mut outcome = quote_failure_outcome(
                    &input,
                    protocol_fee,
                    QuoteBounds {
                        failure: Some(QuoteTransferFailure::CapacityInsufficient),
                        missing_reasons: vec![quote_missing_reason(
                            "fastAllowance",
                            "Fast Transfer allowance is below requested amount",
                        )],
                        ..bounds.clone()
                    },
                );
                // Overwrite the helper's empty alternatives with the fixed
                // replenishment/standard choices.
                outcome.alternatives =
                    vec!["wait_for_replenishment".to_string(), "use_standard".to_string()];
                outcome.re_quote_allowed = true;
                return Err(outcome);
            }
            Fact::Known(_) => {}
            Fact::Unknown(_) => {
                let bounds = QuoteBounds {
                    failure: Some(QuoteTransferFailure::FastAllowanceUnknown),
                    missing_reasons: vec![quote_missing_reason(
                        "fastAllowance",
                        "Fast Transfer allowance is unknown",
                    )],
                    ..bounds.clone()
                };
                let mut outcome = quote_failure_outcome(&input, protocol_fee, bounds);
                outcome.re_quote_allowed = true;
                return Err(outcome);
            }
        }
    }
    Ok(QuoteTransferCostsRequest {
        route: input.route,
        amount: input.amount,
        mode: input.mode,
        quoted_at: input.quoted_at,
        protocol_fee,
        protocol_fee_base_units: bounds.protocol_fee_base_units,
        fee_bound: bounds.fee_bound,
        fee_bound_base_units: bounds.fee_bound_base_units,
        max_debit_base_units: bounds.max_debit_base_units,
        min_received_base_units: bounds.min_received_base_units,
        net_received_base_units: bounds.net_received_base_units,
    })
}

fn judge_quote_costs(
    request: QuoteTransferCostsRequest,
    costs: QuoteTransferCosts,
) -> QuoteTransferOutcome {
    let unknown = costs.source_native_fee.unknown_reason().is_some()
        || costs.destination_native_fee.unknown_reason().is_some()
        || costs.approve_cost.unknown_reason().is_some()
        || costs.solana_rent.unknown_reason().is_some();
    let terminal = if unknown {
        quote_transfer_flow::State::WithUnknownCosts
    } else {
        quote_transfer_flow::State::Quote
    };
    QuoteTransferOutcome {
        terminal,
        route: request.route,
        amount: request.amount,
        mode: request.mode,
        quoted_at: request.quoted_at,
        protocol_fee: request.protocol_fee,
        protocol_fee_base_units: request.protocol_fee_base_units,
        fee_bound: request.fee_bound,
        fee_bound_base_units: request.fee_bound_base_units,
        max_debit_base_units: request.max_debit_base_units,
        min_received_base_units: request.min_received_base_units,
        net_received_base_units: request.net_received_base_units,
        costs: Some(costs),
        failure: None,
        missing_reasons: Vec::new(),
        alternatives: Vec::new(),
        re_quote_allowed: false,
    }
}

uniclaviger_kernel::machine! {
    /// Request policy gate: request mode -> explicit execution authorization ->
    /// route/amount precheck -> quote -> approval decision -> permit/refuse.
    pub bridge_policy_flow {
        initial: Requested;
        states {
            Requested, SimulateRequested, ExecuteRequested, ExecuteAuthorized,
            Prechecked, Quoted, ApproveNeeded, ApproveSkipped
        }
        terminal { Permitted, Refused }
        events {
            ModeSimulate,
            ModeExecute,
            ExplicitlyAuthorized,
            AuthorizationMissing,
            PrecheckPassed,
            PrecheckFailed,
            QuoteReady,
            QuoteFailed,
            ApproveRequired,
            ApproveNotRequired,
            Permit
        }
        open {}
        transitions {
            Requested {
                ModeSimulate => SimulateRequested,
                ModeExecute => ExecuteRequested,
                ExplicitlyAuthorized => Requested,
                AuthorizationMissing => Requested,
                PrecheckPassed => Requested,
                PrecheckFailed => Requested,
                QuoteReady => Requested,
                QuoteFailed => Requested,
                ApproveRequired => Requested,
                ApproveNotRequired => Requested,
                Permit => Requested,
            }
            SimulateRequested {
                ModeSimulate => SimulateRequested,
                ModeExecute => SimulateRequested,
                ExplicitlyAuthorized => SimulateRequested,
                AuthorizationMissing => SimulateRequested,
                PrecheckPassed => Prechecked,
                PrecheckFailed => Refused,
                QuoteReady => SimulateRequested,
                QuoteFailed => SimulateRequested,
                ApproveRequired => SimulateRequested,
                ApproveNotRequired => SimulateRequested,
                Permit => SimulateRequested,
            }
            ExecuteRequested {
                ModeSimulate => ExecuteRequested,
                ModeExecute => ExecuteRequested,
                ExplicitlyAuthorized => ExecuteAuthorized,
                AuthorizationMissing => Refused,
                PrecheckPassed => ExecuteRequested,
                PrecheckFailed => ExecuteRequested,
                QuoteReady => ExecuteRequested,
                QuoteFailed => ExecuteRequested,
                ApproveRequired => ExecuteRequested,
                ApproveNotRequired => ExecuteRequested,
                Permit => ExecuteRequested,
            }
            ExecuteAuthorized {
                ModeSimulate => ExecuteAuthorized,
                ModeExecute => ExecuteAuthorized,
                ExplicitlyAuthorized => ExecuteAuthorized,
                AuthorizationMissing => ExecuteAuthorized,
                PrecheckPassed => Prechecked,
                PrecheckFailed => Refused,
                QuoteReady => ExecuteAuthorized,
                QuoteFailed => ExecuteAuthorized,
                ApproveRequired => ExecuteAuthorized,
                ApproveNotRequired => ExecuteAuthorized,
                Permit => ExecuteAuthorized,
            }
            Prechecked {
                ModeSimulate => Prechecked,
                ModeExecute => Prechecked,
                ExplicitlyAuthorized => Prechecked,
                AuthorizationMissing => Prechecked,
                PrecheckPassed => Prechecked,
                PrecheckFailed => Prechecked,
                QuoteReady => Quoted,
                QuoteFailed => Refused,
                ApproveRequired => Prechecked,
                ApproveNotRequired => Prechecked,
                Permit => Prechecked,
            }
            Quoted {
                ModeSimulate => Quoted,
                ModeExecute => Quoted,
                ExplicitlyAuthorized => Quoted,
                AuthorizationMissing => Quoted,
                PrecheckPassed => Quoted,
                PrecheckFailed => Quoted,
                QuoteReady => Quoted,
                QuoteFailed => Refused,
                ApproveRequired => ApproveNeeded,
                ApproveNotRequired => ApproveSkipped,
                Permit => Quoted,
            }
            ApproveNeeded {
                ModeSimulate => ApproveNeeded,
                ModeExecute => ApproveNeeded,
                ExplicitlyAuthorized => ApproveNeeded,
                AuthorizationMissing => ApproveNeeded,
                PrecheckPassed => ApproveNeeded,
                PrecheckFailed => ApproveNeeded,
                QuoteReady => ApproveNeeded,
                QuoteFailed => ApproveNeeded,
                ApproveRequired => ApproveNeeded,
                ApproveNotRequired => ApproveNeeded,
                Permit => Permitted,
            }
            ApproveSkipped {
                ModeSimulate => ApproveSkipped,
                ModeExecute => ApproveSkipped,
                ExplicitlyAuthorized => ApproveSkipped,
                AuthorizationMissing => ApproveSkipped,
                PrecheckPassed => ApproveSkipped,
                PrecheckFailed => ApproveSkipped,
                QuoteReady => ApproveSkipped,
                QuoteFailed => ApproveSkipped,
                ApproveRequired => ApproveSkipped,
                ApproveNotRequired => ApproveSkipped,
                Permit => Permitted,
            }
        }
    }
}

/// Static bridge error constructor. All call sites use fixed action text.
pub(crate) fn bridge_error(
    code: BridgeErrorCode,
    stage: BridgeStage,
    retryable: bool,
    next_action: &'static str,
) -> BridgeError {
    match BridgeError::new(code, stage, retryable, next_action) {
        Ok(error) => error,
        Err(_) => BridgeError::new(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Resolve,
            false,
            "reject the invalid bridge state",
        )
        .expect("static fallback bridge error is valid"),
    }
}

/// Fixed contract-violation error for an undeclared machine/session step.
pub(crate) fn contract_violation() -> BridgeError {
    bridge_error(
        BridgeErrorCode::InvalidInput,
        BridgeStage::Resolve,
        false,
        "reject invalid bridge transition and re-read the durable transfer record",
    )
}

/// Whether a bridge request is simulate-only (the default) or executes one
/// write step after an explicit confirmation digest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeRequestMode {
    Simulate,
    Execute(BridgeDigest),
}

/// Explicit execution authorization. Disabled is the default posture; only an
/// explicit authorization answer allows an execute request to proceed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeExecutionAuthority {
    Disabled,
    ExplicitlyAuthorized,
}

/// Whether the source chain requires an approval step before burn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeApprovalDecision {
    Required,
    Skipped,
}

/// Checked request inputs used by the precheck and quote gates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgePrecheckRequest {
    route: BridgeRoute,
    amount: UsdcAmount,
    mode: BridgeMode,
    payer: ChainAccountAddress,
    recipient: BridgeRecipient,
    fee_bound: UsdcFee,
}

impl BridgePrecheckRequest {
    pub fn new(
        route: BridgeRoute,
        amount: UsdcAmount,
        mode: BridgeMode,
        payer: ChainAccountAddress,
        recipient: BridgeRecipient,
        fee_bound: UsdcFee,
    ) -> Result<Self, BridgeError> {
        let request = Self {
            route,
            amount,
            mode,
            payer,
            recipient,
            fee_bound,
        };
        request.validate()?;
        Ok(request)
    }

    /// Route/amount precheck: amount bounds, fee bound below amount, positive
    /// net and payer/recipient chain agreement with the route.
    pub fn validate(&self) -> Result<(), BridgeError> {
        let task = CheckProtocolAmountTask::new();
        let amount_check = task.check(CheckProtocolAmountInput::Amount {
            amount: self.amount,
        });
        if amount_check.error_code == Some(BridgeErrorCode::AmountOutOfBounds) {
            return Err(bridge_error(
                BridgeErrorCode::AmountOutOfBounds,
                BridgeStage::Precheck,
                false,
                "provide a native USDC amount between 0.000001 and 10000000",
            ));
        }
        if self.payer.chain() != self.route.source() {
            return Err(bridge_error(
                BridgeErrorCode::WrongChain,
                BridgeStage::Precheck,
                false,
                "use a payer account on the route source chain",
            ));
        }
        if self.recipient.chain() != self.route.destination() {
            return Err(bridge_error(
                BridgeErrorCode::WrongChain,
                BridgeStage::Precheck,
                false,
                "use a recipient account on the route destination chain",
            ));
        }
        validate_fee_bound(self.amount, self.fee_bound)?;
        Ok(())
    }

    pub fn route(&self) -> BridgeRoute {
        self.route
    }

    pub fn amount(&self) -> UsdcAmount {
        self.amount
    }

    pub fn mode(&self) -> BridgeMode {
        self.mode
    }

    pub fn payer(&self) -> &ChainAccountAddress {
        &self.payer
    }

    pub fn recipient(&self) -> &BridgeRecipient {
        &self.recipient
    }

    pub fn fee_bound(&self) -> UsdcFee {
        self.fee_bound
    }
}

/// Validate that the fee bound is strictly below the transfer amount so the
/// minimum received amount stays positive through the CheckProtocolAmount
/// operation. Equality with the amount is refused.
pub(crate) fn validate_fee_bound(amount: UsdcAmount, fee_bound: UsdcFee) -> Result<(), BridgeError> {
    let outcome = CheckProtocolAmountTask::new().check(CheckProtocolAmountInput::Terms {
        amount,
        fee_bound,
    });
    match outcome.error_code {
        None => Ok(()),
        Some(BridgeErrorCode::AmountOutOfBounds) => Err(bridge_error(
            BridgeErrorCode::AmountOutOfBounds,
            BridgeStage::Precheck,
            false,
            "provide a native USDC amount between 0.000001 and 10000000",
        )),
        Some(BridgeErrorCode::InvalidFeeBound) => Err(bridge_error(
            BridgeErrorCode::InvalidFeeBound,
            BridgeStage::Precheck,
            false,
            "provide a fee bound lower than the transfer amount so the minimum received amount is positive",
        )),
        Some(BridgeErrorCode::NetAmountNotPositive) => Err(bridge_error(
            BridgeErrorCode::NetAmountNotPositive,
            BridgeStage::Precheck,
            false,
            "increase the transfer amount or lower the fee bound so the net amount is positive",
        )),
        Some(_) => Err(contract_violation()),
    }
}

/// Validate that a quote answers the exact prechecked request. The quoted fee
/// bound may be lower than the caller ceiling but never above it. Equality with
/// the ceiling is accepted and one base unit above is refused.
pub(crate) fn validate_quote(
    request: &BridgePrecheckRequest,
    quote: &BridgeQuote,
) -> Result<(), BridgeError> {
    if quote.route() != request.route()
        || quote.amount() != request.amount()
        || quote.mode() != request.mode()
    {
        return Err(bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Quote,
            false,
            "re-quote the exact route, amount and mode before confirmation",
        ));
    }
    if quote.fee_bound().base_units() > request.fee_bound().base_units() {
        return Err(bridge_error(
            BridgeErrorCode::FeeExceeded,
            BridgeStage::Quote,
            false,
            "re-quote with a fee bound at or below the requested fee ceiling",
        ));
    }
    validate_fee_bound(quote.amount(), quote.fee_bound())?;
    if let Fact::Known(fee) = quote.protocol_fee() {
        if fee.base_units() > quote.fee_bound().base_units() {
            return Err(bridge_error(
                BridgeErrorCode::FeeExceeded,
                BridgeStage::Quote,
                false,
                "re-quote because the estimated protocol fee exceeds the fee bound",
            ));
        }
    }
    Ok(())
}

/// Inclusive measured-fee check against a confirmed fee bound. Equality is
/// accepted; one base unit over the bound is refused.
pub(crate) fn check_measured_fee(fee_bound: UsdcFee, measured: UsdcFee) -> Result<(), BridgeError> {
    if measured.base_units() > fee_bound.base_units() {
        return Err(bridge_error(
            BridgeErrorCode::FeeExceeded,
            BridgeStage::Execute,
            false,
            "re-quote and reconfirm because the measured fee exceeds the confirmed fee bound",
        ));
    }
    Ok(())
}

/// Validate the fixed 300000 ms preview TTL and inclusive-before-expiry window
/// against a Host-supplied clock. Clock regression and `now >= expires_at` are
/// refused. The exact TTL is accepted; one millisecond short or long is refused.
pub(crate) fn validate_preview_time(
    issued_at: Timestamp,
    expires_at: Timestamp,
    now: Timestamp,
    last_observed: Option<Timestamp>,
) -> Result<(), BridgeError> {
    if issued_at.as_millis() < 0 {
        return Err(bridge_error(
            BridgeErrorCode::PreviewUnavailable,
            BridgeStage::Preview,
            false,
            "re-simulate with a positive issue timestamp",
        ));
    }
    let expected = issued_at
        .as_millis()
        .checked_add(BRIDGE_PREVIEW_TTL_MILLIS)
        .ok_or_else(|| {
            bridge_error(
                BridgeErrorCode::ConfirmationExpired,
                BridgeStage::Confirm,
                false,
                "re-simulate because the preview expiry overflows",
            )
        })?;
    if expires_at.as_millis() != expected {
        return Err(bridge_error(
            BridgeErrorCode::ConfirmationExpired,
            BridgeStage::Confirm,
            false,
            "re-simulate because preview validity must be exactly 300000 ms",
        ));
    }
    if let Some(last) = last_observed {
        if now.as_millis() < last.as_millis() {
            return Err(bridge_error(
                BridgeErrorCode::ConfirmationExpired,
                BridgeStage::Confirm,
                false,
                "clock moved backwards; reject the confirmation and re-simulate",
            ));
        }
    }
    if now.as_millis() < issued_at.as_millis() {
        return Err(bridge_error(
            BridgeErrorCode::ConfirmationExpired,
            BridgeStage::Confirm,
            false,
            "clock is earlier than the preview issue time; re-simulate",
        ));
    }
    if now.as_millis() >= expires_at.as_millis() {
        return Err(bridge_error(
            BridgeErrorCode::ConfirmationExpired,
            BridgeStage::Confirm,
            false,
            "the 300000 ms preview window expired; re-simulate and reconfirm",
        ));
    }
    Ok(())
}

/// Events accepted by the policy session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BridgePolicyEvent {
    ModeSimulate,
    ModeExecute,
    ExplicitlyAuthorized,
    AuthorizationMissing,
    PrecheckPassed,
    PrecheckFailed(BridgeError),
    QuoteReady,
    QuoteFailed(BridgeError),
    ApproveRequired,
    ApproveNotRequired,
    Permit,
}

/// Result of one policy event step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgePolicyOutcome {
    pub state: bridge_policy_flow::State,
    pub accepted: bool,
    pub error: Option<BridgeError>,
}

/// Decision returned after a permitted request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BridgePolicyDecision {
    pub mode: BridgeRequestMode,
    pub approval: BridgeApprovalDecision,
}

fn policy_terminal(state: bridge_policy_flow::State) -> bool {
    matches!(
        state,
        bridge_policy_flow::State::Permitted | bridge_policy_flow::State::Refused
    )
}

/// Policy session over the declared policy flow. Every event result must be
/// checked; out-of-stage events and events after a terminal state record a
/// contract violation and never move the state.
#[derive(Debug, Clone)]
pub struct BridgePolicySession {
    state: bridge_policy_flow::State,
    last_error: Option<BridgeError>,
    contract_errors: Vec<BridgeError>,
}

impl Default for BridgePolicySession {
    fn default() -> Self {
        Self::new()
    }
}

impl BridgePolicySession {
    pub fn new() -> Self {
        Self {
            state: bridge_policy_flow::State::Requested,
            last_error: None,
            contract_errors: Vec::new(),
        }
    }

    pub fn state(&self) -> bridge_policy_flow::State {
        self.state
    }

    pub fn last_error(&self) -> Option<&BridgeError> {
        self.last_error.as_ref()
    }

    pub fn contract_errors(&self) -> &[BridgeError] {
        &self.contract_errors
    }

    fn record_contract_error(&mut self) -> BridgePolicyOutcome {
        let error = contract_violation();
        self.contract_errors.push(error.clone());
        self.last_error = Some(error.clone());
        BridgePolicyOutcome {
            state: self.state,
            accepted: false,
            error: Some(error),
        }
    }

    /// Advance one declared policy event. Non-stage events keep the state and
    /// report a contract violation instead of being ignored.
    pub fn advance(&mut self, event: BridgePolicyEvent) -> BridgePolicyOutcome {
        if policy_terminal(self.state) {
            return self.record_contract_error();
        }
        let (machine_event, event_error) = match event {
            BridgePolicyEvent::ModeSimulate => (bridge_policy_flow::Event::ModeSimulate, None),
            BridgePolicyEvent::ModeExecute => (bridge_policy_flow::Event::ModeExecute, None),
            BridgePolicyEvent::ExplicitlyAuthorized => {
                (bridge_policy_flow::Event::ExplicitlyAuthorized, None)
            }
            BridgePolicyEvent::AuthorizationMissing => (
                bridge_policy_flow::Event::AuthorizationMissing,
                Some(bridge_error(
                    BridgeErrorCode::ExecutionDisabled,
                    BridgeStage::Confirm,
                    false,
                    "supply explicit execution authorization for this step",
                )),
            ),
            BridgePolicyEvent::PrecheckPassed => (bridge_policy_flow::Event::PrecheckPassed, None),
            BridgePolicyEvent::PrecheckFailed(error) => {
                (bridge_policy_flow::Event::PrecheckFailed, Some(error))
            }
            BridgePolicyEvent::QuoteReady => (bridge_policy_flow::Event::QuoteReady, None),
            BridgePolicyEvent::QuoteFailed(error) => {
                (bridge_policy_flow::Event::QuoteFailed, Some(error))
            }
            BridgePolicyEvent::ApproveRequired => {
                (bridge_policy_flow::Event::ApproveRequired, None)
            }
            BridgePolicyEvent::ApproveNotRequired => {
                (bridge_policy_flow::Event::ApproveNotRequired, None)
            }
            BridgePolicyEvent::Permit => (bridge_policy_flow::Event::Permit, None),
        };
        let Some(next) = self.state.step(machine_event) else {
            return self.record_contract_error();
        };
        if next == self.state {
            return self.record_contract_error();
        }
        self.state = next;
        self.last_error = event_error;
        BridgePolicyOutcome {
            state: self.state,
            accepted: true,
            error: self.last_error.clone(),
        }
    }

    fn require_state(&mut self, expected: bridge_policy_flow::State) -> Result<(), BridgeError> {
        if self.state != expected {
            self.contract_errors.push(contract_violation());
            self.last_error = Some(contract_violation());
            return Err(contract_violation());
        }
        Ok(())
    }

    /// Decide policy for one checked request and quote. Simulate is permitted
    /// without authorization; execute requires explicit authorization and is
    /// otherwise refused with `ExecutionDisabled`. Precheck and quote failures
    /// terminate in `Refused` without producing a usable decision.
    #[allow(clippy::too_many_arguments)]
    pub fn decide(
        &mut self,
        request: &BridgePrecheckRequest,
        quote: &BridgeQuote,
        mode: BridgeRequestMode,
        authority: BridgeExecutionAuthority,
        approval: BridgeApprovalDecision,
    ) -> Result<BridgePolicyDecision, BridgeError> {
        self.require_state(bridge_policy_flow::State::Requested)?;
        match mode {
            BridgeRequestMode::Simulate => {
                let outcome = self.advance(BridgePolicyEvent::ModeSimulate);
                if !outcome.accepted {
                    return Err(outcome.error.unwrap_or_else(contract_violation));
                }
            }
            BridgeRequestMode::Execute(_) => {
                let outcome = self.advance(BridgePolicyEvent::ModeExecute);
                if !outcome.accepted {
                    return Err(outcome.error.unwrap_or_else(contract_violation));
                }
                match authority {
                    BridgeExecutionAuthority::Disabled => {
                        let outcome = self.advance(BridgePolicyEvent::AuthorizationMissing);
                        if !outcome.accepted || outcome.state != bridge_policy_flow::State::Refused
                        {
                            return Err(outcome.error.unwrap_or_else(contract_violation));
                        }
                        return Err(bridge_error(
                            BridgeErrorCode::ExecutionDisabled,
                            BridgeStage::Confirm,
                            false,
                            "supply explicit execution authorization for this step",
                        ));
                    }
                    BridgeExecutionAuthority::ExplicitlyAuthorized => {
                        let outcome = self.advance(BridgePolicyEvent::ExplicitlyAuthorized);
                        if !outcome.accepted {
                            return Err(outcome.error.unwrap_or_else(contract_violation));
                        }
                    }
                }
            }
        }
        if let Err(error) = request.validate() {
            let outcome = self.advance(BridgePolicyEvent::PrecheckFailed(error.clone()));
            if !outcome.accepted || outcome.state != bridge_policy_flow::State::Refused {
                return Err(outcome.error.unwrap_or_else(contract_violation));
            }
            return Err(error);
        }
        let outcome = self.advance(BridgePolicyEvent::PrecheckPassed);
        if !outcome.accepted {
            return Err(outcome.error.unwrap_or_else(contract_violation));
        }
        if let Err(error) = validate_quote(request, quote) {
            let outcome = self.advance(BridgePolicyEvent::QuoteFailed(error.clone()));
            if !outcome.accepted || outcome.state != bridge_policy_flow::State::Refused {
                return Err(outcome.error.unwrap_or_else(contract_violation));
            }
            return Err(error);
        }
        let outcome = self.advance(BridgePolicyEvent::QuoteReady);
        if !outcome.accepted {
            return Err(outcome.error.unwrap_or_else(contract_violation));
        }
        let outcome = self.advance(match approval {
            BridgeApprovalDecision::Required => BridgePolicyEvent::ApproveRequired,
            BridgeApprovalDecision::Skipped => BridgePolicyEvent::ApproveNotRequired,
        });
        if !outcome.accepted {
            return Err(outcome.error.unwrap_or_else(contract_violation));
        }
        let outcome = self.advance(BridgePolicyEvent::Permit);
        if !outcome.accepted || outcome.state != bridge_policy_flow::State::Permitted {
            return Err(outcome.error.unwrap_or_else(contract_violation));
        }
        Ok(BridgePolicyDecision { mode, approval })
    }
}
