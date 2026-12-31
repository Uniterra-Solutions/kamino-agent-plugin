//! Bridge route list, request policy gates, fee bounds and preview time-window
//! checks.
//!
//! ListRoutes owns the four approved bidirectional native-USDC routes, their
//! product direction policy and the unsupported-route refusal. The request
//! policy flow owns precheck/quote/approval gates and inclusive fee-bound
//! checks. This module never reads a clock, performs I/O, names a chain
//! adapter or plugin, or keeps retry or attestation waiting inside a state
//! machine. Time is supplied by the Host as discrete timestamps.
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
        if self.amount.base_units() == 0 || self.amount.base_units() > MAX_BRIDGE_USDC_BASE_UNITS {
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
/// minimum received amount stays positive. Equality with the amount is refused.
pub(crate) fn validate_fee_bound(amount: UsdcAmount, fee_bound: UsdcFee) -> Result<(), BridgeError> {
    if fee_bound.base_units() >= amount.base_units() {
        return Err(bridge_error(
            BridgeErrorCode::InvalidFeeBound,
            BridgeStage::Precheck,
            false,
            "provide a fee bound lower than the transfer amount so the minimum received amount is positive",
        ));
    }
    if amount.base_units() - fee_bound.base_units() == 0 {
        return Err(bridge_error(
            BridgeErrorCode::NetAmountNotPositive,
            BridgeStage::Precheck,
            false,
            "increase the transfer amount or lower the fee bound so the net amount is positive",
        ));
    }
    Ok(())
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
