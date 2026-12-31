//! v2 position-management policy gate and limit checks.
//!
//! The policy machine authorizes simulate unconditionally and execute only
//! after an explicit, out-of-band issuance authorization answer. Missing
//! authorization is refused with `ExecutionDisabled`; no signer, submit or
//! status capability is ever named by this module. Pure limit helpers enforce
//! inclusive policy ceilings: an amount equal to a bound is accepted and one
//! unit above is refused.

use uniclaviger_data::oracle::{
    SCOPE_ORACLE_OWNER, SCOPE_PRICES_ACCOUNT_BYTES, SCOPE_PRICES_DISCRIMINATOR,
};
use uniclaviger_data::position::*;
use uniclaviger_data::shapes::{AccountId, Network};
use uniclaviger_data::write::{
    ConfirmationDigest, MAX_TRANSACTION_BYTES, PolicyVersion, WriteErrorCode,
};

uniclaviger_kernel::machine! {
    /// Request policy gate: mode -> explicit execution authorization -> limits.
    pub position_policy_flow {
        initial: Requested;
        states {
            Requested, SimulateRequested, ExecuteRequested, ExecuteAuthorized
        }
        terminal { Permitted, Refused }
        events {
            ModeSimulate, ModeExecute, ExplicitlyAuthorized, AuthorizationMissing,
            LimitsWithin, LimitsExceeded
        }
        open {}
        transitions {
            Requested {
                ModeSimulate => SimulateRequested,
                ModeExecute => ExecuteRequested,
                ExplicitlyAuthorized => Requested,
                AuthorizationMissing => Requested,
                LimitsWithin => Requested,
                LimitsExceeded => Requested,
            }
            SimulateRequested {
                ModeSimulate => SimulateRequested,
                ModeExecute => SimulateRequested,
                ExplicitlyAuthorized => SimulateRequested,
                AuthorizationMissing => SimulateRequested,
                LimitsWithin => Permitted,
                LimitsExceeded => Refused,
            }
            ExecuteRequested {
                ModeSimulate => ExecuteRequested,
                ModeExecute => ExecuteRequested,
                ExplicitlyAuthorized => ExecuteAuthorized,
                AuthorizationMissing => Refused,
                LimitsWithin => ExecuteRequested,
                LimitsExceeded => ExecuteRequested,
            }
            ExecuteAuthorized {
                ModeSimulate => ExecuteAuthorized,
                ModeExecute => ExecuteAuthorized,
                ExplicitlyAuthorized => ExecuteAuthorized,
                AuthorizationMissing => ExecuteAuthorized,
                LimitsWithin => Permitted,
                LimitsExceeded => Refused,
            }
        }
    }
}

/// Explicit execution authorization. `Disabled` is the default issuance
/// posture; only an explicit `ExplicitlyAuthorized` value permits execution.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PositionExecutionAuthority {
    Disabled,
    ExplicitlyAuthorized,
}

/// Events accepted by the policy session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PositionPolicyEvent {
    ModeSimulate,
    ModeExecute,
    ExplicitlyAuthorized,
    AuthorizationMissing,
    LimitsWithin,
    LimitsExceeded(PositionError),
}

/// Result of one policy event step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PositionPolicyOutcome {
    pub state: position_policy_flow::State,
    pub accepted: bool,
    pub error: Option<PositionError>,
}

/// Policy decision returned after a permitted request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PositionPolicyDecision {
    Simulate,
    Execute(ConfirmationDigest),
}

pub(crate) fn contract_violation() -> PositionError {
    PositionError::Write {
        code: WriteErrorCode::ContractViolation,
    }
}

fn policy_terminal(state: position_policy_flow::State) -> bool {
    matches!(
        state,
        position_policy_flow::State::Permitted | position_policy_flow::State::Refused
    )
}

/// Policy session over the declared policy flow. Every event result must be
/// checked; out-of-stage events and events after a terminal state record a
/// contract violation and never move the state.
#[derive(Debug, Clone)]
pub struct PositionPolicySession {
    state: position_policy_flow::State,
    last_error: Option<PositionError>,
    contract_errors: Vec<PositionError>,
}

impl Default for PositionPolicySession {
    fn default() -> Self {
        Self::new()
    }
}

impl PositionPolicySession {
    pub fn new() -> Self {
        Self {
            state: position_policy_flow::State::Requested,
            last_error: None,
            contract_errors: Vec::new(),
        }
    }

    pub fn state(&self) -> position_policy_flow::State {
        self.state
    }

    pub fn last_error(&self) -> Option<PositionError> {
        self.last_error
    }

    pub fn contract_errors(&self) -> &[PositionError] {
        &self.contract_errors
    }

    fn record_contract_error(&mut self) -> PositionPolicyOutcome {
        let error = contract_violation();
        self.contract_errors.push(error);
        self.last_error = Some(error);
        PositionPolicyOutcome {
            state: self.state,
            accepted: false,
            error: Some(error),
        }
    }

    /// Advance one declared policy event. Non-stage events keep the state and
    /// report a contract violation instead of being ignored.
    pub fn advance(&mut self, event: PositionPolicyEvent) -> PositionPolicyOutcome {
        if policy_terminal(self.state) {
            return self.record_contract_error();
        }
        let (machine_event, event_error) = match event {
            PositionPolicyEvent::ModeSimulate => (position_policy_flow::Event::ModeSimulate, None),
            PositionPolicyEvent::ModeExecute => (position_policy_flow::Event::ModeExecute, None),
            PositionPolicyEvent::ExplicitlyAuthorized => {
                (position_policy_flow::Event::ExplicitlyAuthorized, None)
            }
            PositionPolicyEvent::AuthorizationMissing => (
                position_policy_flow::Event::AuthorizationMissing,
                Some(PositionError::ExecutionDisabled),
            ),
            PositionPolicyEvent::LimitsWithin => (position_policy_flow::Event::LimitsWithin, None),
            PositionPolicyEvent::LimitsExceeded(error) => {
                (position_policy_flow::Event::LimitsExceeded, Some(error))
            }
        };
        let Some(next) = self.state.step(machine_event) else {
            return self.record_contract_error();
        };
        if next == self.state {
            // Every policy transition either changes stage or terminates; a
            // same-state result is an undeclared out-of-stage event.
            self.contract_errors.push(contract_violation());
            self.last_error = Some(contract_violation());
            return PositionPolicyOutcome {
                state: self.state,
                accepted: false,
                error: Some(contract_violation()),
            };
        }
        self.state = next;
        self.last_error = event_error;
        PositionPolicyOutcome {
            state: self.state,
            accepted: true,
            error: event_error,
        }
    }

    /// Decide policy for one frozen request. Simulate is always permitted;
    /// execute requires an explicit authorization answer and otherwise ends in
    /// the terminal `Refused` state with `ExecutionDisabled`.
    pub fn decide(
        &mut self,
        request: &PositionRequest,
        authority: PositionExecutionAuthority,
    ) -> Result<PositionPolicyDecision, PositionError> {
        if self.state != position_policy_flow::State::Requested {
            self.contract_errors.push(contract_violation());
            self.last_error = Some(contract_violation());
            return Err(contract_violation());
        }
        if request.scope().config_id.0.is_empty() || request.scope().network != Network::MainnetBeta
        {
            let error = PositionError::UnsupportedConfiguration;
            let outcome = self.advance(PositionPolicyEvent::ModeSimulate);
            if !outcome.accepted {
                return Err(outcome.error.unwrap_or_else(contract_violation));
            }
            let outcome = self.advance(PositionPolicyEvent::LimitsExceeded(error));
            if !outcome.accepted || outcome.state != position_policy_flow::State::Refused {
                return Err(outcome.error.unwrap_or_else(contract_violation));
            }
            return Err(error);
        }
        match request.mode() {
            PositionMode::Simulate => {
                let outcome = self.advance(PositionPolicyEvent::ModeSimulate);
                if !outcome.accepted
                    || outcome.state != position_policy_flow::State::SimulateRequested
                {
                    return Err(outcome.error.unwrap_or_else(contract_violation));
                }
                let outcome = self.advance(PositionPolicyEvent::LimitsWithin);
                if !outcome.accepted || outcome.state != position_policy_flow::State::Permitted {
                    return Err(outcome.error.unwrap_or_else(contract_violation));
                }
                Ok(PositionPolicyDecision::Simulate)
            }
            PositionMode::Execute(digest) => {
                let outcome = self.advance(PositionPolicyEvent::ModeExecute);
                if !outcome.accepted
                    || outcome.state != position_policy_flow::State::ExecuteRequested
                {
                    return Err(outcome.error.unwrap_or_else(contract_violation));
                }
                match authority {
                    PositionExecutionAuthority::Disabled => {
                        let outcome = self.advance(PositionPolicyEvent::AuthorizationMissing);
                        if !outcome.accepted
                            || outcome.state != position_policy_flow::State::Refused
                        {
                            return Err(outcome.error.unwrap_or_else(contract_violation));
                        }
                        Err(PositionError::ExecutionDisabled)
                    }
                    PositionExecutionAuthority::ExplicitlyAuthorized => {
                        let outcome = self.advance(PositionPolicyEvent::ExplicitlyAuthorized);
                        if !outcome.accepted
                            || outcome.state != position_policy_flow::State::ExecuteAuthorized
                        {
                            return Err(outcome.error.unwrap_or_else(contract_violation));
                        }
                        let outcome = self.advance(PositionPolicyEvent::LimitsWithin);
                        if !outcome.accepted
                            || outcome.state != position_policy_flow::State::Permitted
                        {
                            return Err(outcome.error.unwrap_or_else(contract_violation));
                        }
                        Ok(PositionPolicyDecision::Execute(digest))
                    }
                }
            }
        }
    }

    /// Validate measured fee and rent answers against the plan policy and the
    /// quoted network-fee ceiling. Equality is accepted; one unit above is
    /// refused.
    pub fn validate_measured_limits(
        plan: &PositionPlan,
        fee_lamports: u64,
        rent_lamports: u64,
    ) -> Result<(), PositionError> {
        validate_measured_limits(plan, fee_lamports, rent_lamports)
    }

    /// Inclusive policy limit check. Equality is accepted; one unit above is
    /// refused with the fixed fee/bounds error.
    pub fn check_limits(
        policy: PositionPolicy,
        fee_lamports: u64,
        rent_lamports: u64,
    ) -> Result<(), PositionError> {
        if policy.policy_version() != PolicyVersion(POSITION_POLICY_VERSION) {
            return Err(PositionError::UnsupportedConfiguration);
        }
        if fee_lamports > policy.fee_bound().max_lamports() {
            return Err(PositionError::FeeExceeded);
        }
        if rent_lamports > policy.rent_bound().max_lamports() {
            return Err(PositionError::Write {
                code: WriteErrorCode::BoundsExceeded,
            });
        }
        Ok(())
    }
}

/// Validate one frozen plan against its frozen request and its own policy.
/// Observation slots are ignored; action amount/unit, quote variant, fees and
/// rent totals must agree exactly.
pub(crate) fn validate_plan(
    request: &PositionRequest,
    plan: &PositionPlan,
) -> Result<(), PositionError> {
    if plan.scope() != request.scope()
        || plan.action() != request.action()
        || plan.market() != request.market()
        || plan.reserve() != request.reserve()
    {
        return Err(PositionError::Write {
            code: WriteErrorCode::ContractViolation,
        });
    }
    if let Some(required_obligation) = request.obligation() {
        if plan.obligation() != Some(required_obligation) {
            return Err(PositionError::Write {
                code: WriteErrorCode::ContractViolation,
            });
        }
    }
    if let Some(request_wallet) = request.wallet() {
        if plan.wallet() != request_wallet
            || plan.payer() != request_wallet
            || plan.signer() != request_wallet
        {
            return Err(PositionError::Write {
                code: WriteErrorCode::ContractViolation,
            });
        }
    }
    if !plan.quote().matches_action(plan.action()) {
        return Err(PositionError::Write {
            code: WriteErrorCode::ContractViolation,
        });
    }
    match (plan.action(), plan.quote()) {
        (PositionAction::Deposit(amount), PositionQuote::Deposit(quote)) => {
            if quote.requested_liquidity() != amount.get() {
                return Err(PositionError::Write {
                    code: WriteErrorCode::InvalidAmount,
                });
            }
        }
        (
            PositionAction::Withdraw(WithdrawAmount::Collateral(amount)),
            PositionQuote::Withdraw(quote),
        ) => {
            if quote.actual_collateral() != amount.get() {
                return Err(PositionError::Write {
                    code: WriteErrorCode::InvalidAmount,
                });
            }
        }
        (PositionAction::Withdraw(WithdrawAmount::All), PositionQuote::Withdraw(quote)) => {
            if quote.requested() != WithdrawAmount::All {
                return Err(PositionError::Write {
                    code: WriteErrorCode::InvalidAmount,
                });
            }
        }
        (PositionAction::Repay(cap), PositionQuote::Repay(quote)) => {
            if quote.requested_cap() != cap.get() {
                return Err(PositionError::Write {
                    code: WriteErrorCode::InvalidAmount,
                });
            }
        }
        (PositionAction::Borrow(net), PositionQuote::Borrow(quote)) => {
            if quote.requested_net_liquidity() != net.get() {
                return Err(PositionError::Write {
                    code: WriteErrorCode::InvalidAmount,
                });
            }
        }
        _ => {
            return Err(PositionError::Write {
                code: WriteErrorCode::ContractViolation,
            });
        }
    }
    let policy = plan.policy();
    if policy.policy_version() != PolicyVersion(POSITION_POLICY_VERSION)
        || policy.max_transaction_bytes() as usize != MAX_TRANSACTION_BYTES
        || policy.preview_ttl_millis() as i64 != PREVIEW_TTL_MILLIS
    {
        return Err(PositionError::UnsupportedConfiguration);
    }
    let fees = plan.quote().fees();
    if fees.rent_lamports() != plan.total_rent_lamports() {
        return Err(PositionError::Write {
            code: WriteErrorCode::ContractViolation,
        });
    }
    let fee_lamports = fees.network_fee_lamports().unwrap_or(0);
    PositionPolicySession::check_limits(policy, fee_lamports, plan.total_rent_lamports())?;
    Ok(())
}

/// Validate a measured fee and rent answer against the plan policy and quote
/// network-fee ceiling. Equality is accepted; one unit above is refused.
pub(crate) fn validate_measured_limits(
    plan: &PositionPlan,
    fee_lamports: u64,
    rent_lamports: u64,
) -> Result<(), PositionError> {
    PositionPolicySession::check_limits(plan.policy(), fee_lamports, rent_lamports)?;
    if let Some(quoted) = plan.quote().fees().network_fee_lamports() {
        if fee_lamports > quoted {
            return Err(PositionError::FeeExceeded);
        }
    }
    Ok(())
}

uniclaviger_kernel::machine! {
    /// DepositCollateral operation: validate the typed deposit intent, the
    /// create-new allowance, the collateral increment and the post-deposit
    /// risk admission from protocol facts supplied by KLend PlanDeposit.
    /// Every other cell is an explicit reject returning `None`.
    pub deposit_collateral_flow {
        initial: Requested;
        states { Requested, Judging }
        terminal {
            DepositIntent, InsufficientAmount, InvalidTarget, InvalidIntent, RiskRejected
        }
        events {
            Start, IntentAccepted, IntentRejected, TargetRejected, Insufficient,
            RiskAccepted, RiskRejected
        }
        open {}
        transitions {
            Requested {
                Start => Judging,
            }
            Judging {
                IntentAccepted => DepositIntent,
                IntentRejected => InvalidIntent,
                TargetRejected => InvalidTarget,
                Insufficient => InsufficientAmount,
                RiskAccepted => DepositIntent,
                RiskRejected => RiskRejected,
            }
        }
        reject {
            Requested {
                IntentAccepted, IntentRejected, TargetRejected, Insufficient,
                RiskAccepted, RiskRejected
            }
            Judging { Start }
        }
    }
}

/// Values the Host/component injects when starting one DepositCollateral
/// operation: the frozen typed deposit request plus protocol facts computed
/// by the KLend PlanDeposit operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DepositCollateralStart {
    pub request: PositionRequest,
    pub facts: DepositCollateralFacts,
}

/// One declared input event handed to the DepositCollateral task machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DepositCollateralInput {
    Start(DepositCollateralStart),
}

/// Typed intent answered by the DepositCollateral operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DepositIntent {
    requested_liquidity: u64,
    unit: PositionUnit,
    allow_create_new: bool,
    collateral_increment: u64,
    resulting_collateral: u64,
    source_balance_after: u64,
}

impl DepositIntent {
    pub fn requested_liquidity(&self) -> u64 {
        self.requested_liquidity
    }

    pub fn unit(&self) -> PositionUnit {
        self.unit
    }

    pub fn allow_create_new(&self) -> bool {
        self.allow_create_new
    }

    pub fn collateral_increment(&self) -> u64 {
        self.collateral_increment
    }

    pub fn resulting_collateral(&self) -> u64 {
        self.resulting_collateral
    }

    pub fn source_balance_after(&self) -> u64 {
        self.source_balance_after
    }
}

/// Declared terminal answer of the DepositCollateral operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DepositCollateralOutcome {
    DepositIntent(DepositIntent),
    InvalidIntent(PositionError),
    InvalidTarget(PositionError),
    InsufficientAmount,
    RiskRejected(PositionError),
    Failed(PositionError),
}

impl DepositCollateralOutcome {
    /// Typed failure attached to a non-admitted terminal answer.
    pub fn error(self) -> Option<PositionError> {
        match self {
            DepositCollateralOutcome::DepositIntent(_) => None,
            DepositCollateralOutcome::InvalidIntent(error)
            | DepositCollateralOutcome::InvalidTarget(error)
            | DepositCollateralOutcome::RiskRejected(error)
            | DepositCollateralOutcome::Failed(error) => Some(error),
            DepositCollateralOutcome::InsufficientAmount => Some(PositionError::from_write(
                WriteErrorCode::InsufficientAmount,
            )),
        }
    }
}

/// One post-deposit risk admission rejection. Codes match the existing
/// vendor risk-error lower_snake_case vocabulary so fixture vectors stay
/// comparable without depending on the KLend plugin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DepositRiskRejection {
    NetValueRemainingTooSmall,
    WorseLtvBlocked,
    DivisionByZero,
    Overflow,
}

/// Stateful DepositCollateral task machine. It owns only the typed intent,
/// create-new allowance, collateral increment and risk admission judgement;
/// protocol rounding, risk metrics, refresh and Farm instruction construction
/// stay in KLend PlanDeposit.
#[derive(Debug, Clone)]
pub struct DepositCollateralSession {
    state: deposit_collateral_flow::State,
}

impl DepositCollateralSession {
    pub fn new() -> Self {
        Self {
            state: deposit_collateral_flow::State::Requested,
        }
    }

    pub fn state(&self) -> deposit_collateral_flow::State {
        self.state
    }

    /// Advance the DepositCollateral operation with one declared input and
    /// return its typed terminal answer.
    pub fn advance(&mut self, input: DepositCollateralInput) -> DepositCollateralOutcome {
        let DepositCollateralInput::Start(start) = input;
        let Some(judging) = self.state.step(deposit_collateral_flow::Event::Start) else {
            return DepositCollateralOutcome::Failed(contract_violation());
        };
        self.state = judging;
        match judge_deposit_collateral(&start) {
            DepositJudgement::DepositIntent(intent) => {
                self.state = self
                    .state
                    .step(deposit_collateral_flow::Event::IntentAccepted)
                    .expect("deposit_collateral_flow declares intent acceptance");
                DepositCollateralOutcome::DepositIntent(intent)
            }
            DepositJudgement::InvalidIntent(error) => {
                self.state = self
                    .state
                    .step(deposit_collateral_flow::Event::IntentRejected)
                    .expect("deposit_collateral_flow declares intent rejection");
                DepositCollateralOutcome::InvalidIntent(error)
            }
            DepositJudgement::InvalidTarget(error) => {
                self.state = self
                    .state
                    .step(deposit_collateral_flow::Event::TargetRejected)
                    .expect("deposit_collateral_flow declares target rejection");
                DepositCollateralOutcome::InvalidTarget(error)
            }
            DepositJudgement::Insufficient => {
                self.state = self
                    .state
                    .step(deposit_collateral_flow::Event::Insufficient)
                    .expect("deposit_collateral_flow declares insufficient amount");
                DepositCollateralOutcome::InsufficientAmount
            }
            DepositJudgement::RiskRejected(error) => {
                self.state = self
                    .state
                    .step(deposit_collateral_flow::Event::RiskRejected)
                    .expect("deposit_collateral_flow declares risk rejection");
                DepositCollateralOutcome::RiskRejected(error)
            }
        }
    }
}

impl Default for DepositCollateralSession {
    fn default() -> Self {
        Self::new()
    }
}

enum DepositJudgement {
    DepositIntent(DepositIntent),
    InvalidIntent(PositionError),
    InvalidTarget(PositionError),
    Insufficient,
    RiskRejected(PositionError),
}

fn judge_deposit_collateral(start: &DepositCollateralStart) -> DepositJudgement {
    let PositionAction::Deposit(amount) = start.request.action() else {
        return DepositJudgement::InvalidTarget(PositionError::from_write(
            WriteErrorCode::ContractViolation,
        ));
    };
    let requested = amount.get();
    if requested == 0 || requested > MAX_POSITION_AMOUNT {
        return DepositJudgement::InvalidIntent(PositionError::from_write(
            WriteErrorCode::InvalidAmount,
        ));
    }
    if start.facts.requested_liquidity() != requested {
        return DepositJudgement::InvalidTarget(PositionError::from_write(
            WriteErrorCode::InvalidAmount,
        ));
    }
    let allow_create_new = start.request.obligation().is_none();
    if start.facts.creates_new_obligation() && !allow_create_new {
        return DepositJudgement::InvalidTarget(PositionError::from_write(
            WriteErrorCode::ContractViolation,
        ));
    }
    if start.facts.source_balance_before() < requested {
        return DepositJudgement::Insufficient;
    }
    if start.facts.has_existing_obligation()
        && let Err(error) = check_post_deposit_invariants(
            start.facts.old_total_bf_debt_sf(),
            start.facts.old_deposited_value_sf(),
            start.facts.new_total_deposited_sf(),
            start.facts.new_collateral_market_value_sf(),
            start.facts.min_net_value_sf(),
        )
    {
        let code = match error {
            DepositRiskRejection::NetValueRemainingTooSmall => {
                WriteErrorCode::NetValueRemainingTooSmall
            }
            DepositRiskRejection::WorseLtvBlocked => WriteErrorCode::WorseLtvBlocked,
            DepositRiskRejection::DivisionByZero | DepositRiskRejection::Overflow => {
                WriteErrorCode::SimulationFailed
            }
        };
        return DepositJudgement::RiskRejected(PositionError::from_write(code));
    }
    let Some(collateral_increment) = start
        .facts
        .resulting_collateral()
        .checked_sub(start.facts.previous_collateral())
    else {
        return DepositJudgement::InvalidTarget(PositionError::from_write(
            WriteErrorCode::AmountOutOfBounds,
        ));
    };
    if collateral_increment != start.facts.minted_collateral() {
        return DepositJudgement::InvalidTarget(PositionError::from_write(
            WriteErrorCode::ContractViolation,
        ));
    }
    DepositJudgement::DepositIntent(DepositIntent {
        requested_liquidity: requested,
        unit: PositionUnit::LiquidityBaseUnits,
        allow_create_new,
        collateral_increment,
        resulting_collateral: start.facts.resulting_collateral(),
        source_balance_after: start.facts.source_balance_after(),
    })
}

/// Vendor `post_deposit_obligation_invariants`: `new_ltv > old_ltv` rejects
/// (equality passes) when the obligation previously had deposits. The
/// increment and min-net-value admission moves here from the KLend plugin;
/// protocol facts are supplied by PlanDeposit.
pub(crate) fn check_post_deposit_invariants(
    old_total_bf_debt_sf: u128,
    old_deposited_value_sf: u128,
    new_total_deposited_sf: u128,
    new_collateral_asset_mv_sf: u128,
    min_net_value_sf: u128,
) -> Result<(), DepositRiskRejection> {
    if new_collateral_asset_mv_sf > 0 && new_collateral_asset_mv_sf < min_net_value_sf {
        return Err(DepositRiskRejection::NetValueRemainingTooSmall);
    }
    if old_deposited_value_sf != 0 {
        let new_ltv_bits =
            fixed_ratio_bits(old_total_bf_debt_sf, new_total_deposited_sf).map_err(|error| {
                match error {
                    RatioError::DivisionByZero => DepositRiskRejection::DivisionByZero,
                    RatioError::Overflow => DepositRiskRejection::Overflow,
                }
            })?;
        let old_ltv_bits =
            fixed_ratio_bits(old_total_bf_debt_sf, old_deposited_value_sf).map_err(|error| {
                match error {
                    RatioError::DivisionByZero => DepositRiskRejection::DivisionByZero,
                    RatioError::Overflow => DepositRiskRejection::Overflow,
                }
            })?;
        if new_ltv_bits > old_ltv_bits {
            return Err(DepositRiskRejection::WorseLtvBlocked);
        }
    }
    Ok(())
}

enum RatioError {
    DivisionByZero,
    Overflow,
}

/// Vendor U68F60 ratio bits: `floor(numerator * 2^60 / denominator)` with a
/// full 256-bit intermediate so overflow semantics match the KLend fixed
/// arithmetic.
fn fixed_ratio_bits(numerator_sf: u128, denominator_sf: u128) -> Result<u128, RatioError> {
    if denominator_sf == 0 {
        return Err(RatioError::DivisionByZero);
    }
    let low = numerator_sf << 60;
    let high = numerator_sf >> 68;
    let mut remainder = 0u128;
    let mut quotient = 0u128;
    for position in (0..188).rev() {
        let bit = if position < 128 {
            (low >> position) & 1
        } else {
            (high >> (position - 128)) & 1
        };
        let carry = remainder >> 127;
        remainder = (remainder << 1) | bit;
        let take = carry == 1 || remainder >= denominator_sf;
        if take {
            remainder = remainder.wrapping_sub(denominator_sf);
        }
        if take {
            if position >= 128 {
                return Err(RatioError::Overflow);
            }
            quotient |= 1u128 << position;
        }
    }
    Ok(quotient)
}

uniclaviger_kernel::machine! {
    /// WithdrawCollateral operation: validate the typed withdrawal intent
    /// (explicit collateral or --all), the withdrawal liquidity floor, the
    /// max-LTV withdrawal limit and the post-withdraw risk admission from
    /// protocol facts supplied by KLend PlanWithdrawal. Every other cell is an
    /// explicit reject returning `None`.
    pub withdraw_collateral_flow {
        initial: Requested;
        states { Requested, Judging }
        terminal {
            WithdrawalIntent, InsufficientCollateral, LimitExceeded,
            InvalidIntent, InvalidTarget, RiskRejected
        }
        events {
            Start, IntentAccepted, IntentRejected, TargetRejected, Insufficient,
            LimitExceeded, RiskRejected
        }
        open {}
        transitions {
            Requested {
                Start => Judging,
            }
            Judging {
                IntentAccepted => WithdrawalIntent,
                IntentRejected => InvalidIntent,
                TargetRejected => InvalidTarget,
                Insufficient => InsufficientCollateral,
                LimitExceeded => LimitExceeded,
                RiskRejected => RiskRejected,
            }
        }
        reject {
            Requested {
                IntentAccepted, IntentRejected, TargetRejected, Insufficient,
                LimitExceeded, RiskRejected
            }
            Judging { Start }
        }
    }
}

/// Values injected when starting one WithdrawCollateral operation: the frozen
/// typed withdrawal request plus protocol facts computed by KLend
/// PlanWithdrawal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WithdrawCollateralStart {
    pub request: PositionRequest,
    pub facts: WithdrawCollateralFacts,
}

/// One declared input event handed to the WithdrawCollateral task machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WithdrawCollateralInput {
    Start(WithdrawCollateralStart),
}

/// Typed intent answered by the WithdrawCollateral operation: the explicit
/// collateral or `--all` request, the resolved actual collateral and the
/// floor-converted withdrawal liquidity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WithdrawIntent {
    requested: WithdrawAmount,
    actual_collateral: u64,
    expected_liquidity: u64,
}

impl WithdrawIntent {
    pub fn requested(&self) -> WithdrawAmount {
        self.requested
    }

    pub fn actual_collateral(&self) -> u64 {
        self.actual_collateral
    }

    pub fn expected_liquidity(&self) -> u64 {
        self.expected_liquidity
    }
}

/// Declared terminal answer of the WithdrawCollateral operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WithdrawCollateralOutcome {
    WithdrawalIntent(WithdrawIntent),
    InsufficientCollateral,
    LimitExceeded,
    InvalidIntent(PositionError),
    InvalidTarget(PositionError),
    RiskRejected(PositionError),
    Failed(PositionError),
}

impl WithdrawCollateralOutcome {
    /// Typed failure attached to a non-admitted terminal answer.
    pub fn error(self) -> Option<PositionError> {
        match self {
            WithdrawCollateralOutcome::WithdrawalIntent(_) => None,
            WithdrawCollateralOutcome::InsufficientCollateral => Some(PositionError::from_write(
                WriteErrorCode::InsufficientAmount,
            )),
            WithdrawCollateralOutcome::LimitExceeded => Some(PositionError::from_write(
                WriteErrorCode::WithdrawWouldViolateHealth,
            )),
            WithdrawCollateralOutcome::InvalidIntent(error)
            | WithdrawCollateralOutcome::InvalidTarget(error)
            | WithdrawCollateralOutcome::RiskRejected(error)
            | WithdrawCollateralOutcome::Failed(error) => Some(error),
        }
    }
}

/// One post-withdraw risk admission rejection. Codes match the existing
/// vendor risk-error lower_snake_case vocabulary so fixture vectors stay
/// comparable without depending on the KLend plugin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WithdrawRiskRejection {
    LiabilitiesBiggerThanAssets,
    WorseLtvThanUnhealthyLtv,
    DivisionByZero,
    Overflow,
}

/// Stateful WithdrawCollateral task machine. It owns only the typed withdrawal
/// intent, explicit-or-all resolution, liquidity floor, max-LTV limit and
/// post-withdraw risk admission; protocol rounding, limits, quote and
/// instruction construction stay in KLend PlanWithdrawal.
#[derive(Debug, Clone)]
pub struct WithdrawCollateralSession {
    state: withdraw_collateral_flow::State,
}

impl WithdrawCollateralSession {
    pub fn new() -> Self {
        Self {
            state: withdraw_collateral_flow::State::Requested,
        }
    }

    pub fn state(&self) -> withdraw_collateral_flow::State {
        self.state
    }

    /// Advance the WithdrawCollateral operation with one declared input and
    /// return its typed terminal answer.
    pub fn advance(&mut self, input: WithdrawCollateralInput) -> WithdrawCollateralOutcome {
        let WithdrawCollateralInput::Start(start) = input;
        let Some(judging) = self.state.step(withdraw_collateral_flow::Event::Start) else {
            return WithdrawCollateralOutcome::Failed(contract_violation());
        };
        self.state = judging;
        match judge_withdraw_collateral(&start) {
            WithdrawJudgement::WithdrawalIntent(intent) => {
                self.state = self
                    .state
                    .step(withdraw_collateral_flow::Event::IntentAccepted)
                    .expect("withdraw_collateral_flow declares intent acceptance");
                WithdrawCollateralOutcome::WithdrawalIntent(intent)
            }
            WithdrawJudgement::InvalidIntent(error) => {
                self.state = self
                    .state
                    .step(withdraw_collateral_flow::Event::IntentRejected)
                    .expect("withdraw_collateral_flow declares intent rejection");
                WithdrawCollateralOutcome::InvalidIntent(error)
            }
            WithdrawJudgement::InvalidTarget(error) => {
                self.state = self
                    .state
                    .step(withdraw_collateral_flow::Event::TargetRejected)
                    .expect("withdraw_collateral_flow declares target rejection");
                WithdrawCollateralOutcome::InvalidTarget(error)
            }
            WithdrawJudgement::Insufficient => {
                self.state = self
                    .state
                    .step(withdraw_collateral_flow::Event::Insufficient)
                    .expect("withdraw_collateral_flow declares insufficient collateral");
                WithdrawCollateralOutcome::InsufficientCollateral
            }
            WithdrawJudgement::LimitExceeded => {
                self.state = self
                    .state
                    .step(withdraw_collateral_flow::Event::LimitExceeded)
                    .expect("withdraw_collateral_flow declares limit exceeded");
                WithdrawCollateralOutcome::LimitExceeded
            }
            WithdrawJudgement::RiskRejected(error) => {
                self.state = self
                    .state
                    .step(withdraw_collateral_flow::Event::RiskRejected)
                    .expect("withdraw_collateral_flow declares risk rejection");
                WithdrawCollateralOutcome::RiskRejected(error)
            }
        }
    }
}

impl Default for WithdrawCollateralSession {
    fn default() -> Self {
        Self::new()
    }
}

enum WithdrawJudgement {
    WithdrawalIntent(WithdrawIntent),
    Insufficient,
    LimitExceeded,
    InvalidIntent(PositionError),
    InvalidTarget(PositionError),
    RiskRejected(PositionError),
}

const SCALE_SF: u128 = 1u128 << 60;

fn write_error_code(code: WriteErrorCode) -> PositionError {
    PositionError::from_write(code)
}

fn judge_withdraw_collateral(start: &WithdrawCollateralStart) -> WithdrawJudgement {
    let PositionAction::Withdraw(requested) = start.request.action() else {
        return WithdrawJudgement::InvalidTarget(write_error_code(
            WriteErrorCode::ContractViolation,
        ));
    };
    let facts = &start.facts;
    let deposited = facts.deposited_collateral();
    let actual = facts.actual_collateral();
    match requested {
        WithdrawAmount::Collateral(amount) => {
            let value = amount.get();
            if value > deposited {
                return WithdrawJudgement::Insufficient;
            }
            if actual != value {
                return WithdrawJudgement::InvalidTarget(write_error_code(
                    WriteErrorCode::ContractViolation,
                ));
            }
        }
        WithdrawAmount::All => {
            if deposited == 0 {
                return WithdrawJudgement::Insufficient;
            }
            if actual != deposited {
                return WithdrawJudgement::InvalidTarget(write_error_code(
                    WriteErrorCode::ContractViolation,
                ));
            }
        }
    }
    if actual == 0 || facts.expected_liquidity() == 0 {
        return WithdrawJudgement::Insufficient;
    }
    if facts.has_borrows() {
        if facts.deposited_value_sf() == 0 {
            return WithdrawJudgement::RiskRejected(write_error_code(
                WriteErrorCode::SimulationFailed,
            ));
        }
        let allowed = facts.allowed_borrow_value_sf();
        let debt = facts.borrow_factor_adjusted_debt_value_sf();
        let max_withdraw_value = if allowed <= debt {
            0
        } else if facts.max_ltv_pct() == 0 {
            facts.deposit_market_value_sf()
        } else {
            let Some(value) =
                mul_div_floor_checked(allowed - debt, 100, u128::from(facts.max_ltv_pct()))
            else {
                return WithdrawJudgement::RiskRejected(write_error_code(
                    WriteErrorCode::AmountOutOfBounds,
                ));
            };
            value
        };
        if max_withdraw_value == 0 {
            return WithdrawJudgement::LimitExceeded;
        }
        let withdraw_ratio_sf = if actual == deposited {
            SCALE_SF
        } else {
            let Some(numerator) = u128::from(actual)
                .checked_mul(SCALE_SF)
                .and_then(|value| value.checked_add(u128::from(deposited) - 1))
            else {
                return WithdrawJudgement::RiskRejected(write_error_code(
                    WriteErrorCode::AmountOutOfBounds,
                ));
            };
            numerator / u128::from(deposited)
        };
        let Some(withdraw_value_sf) =
            sf_mul_floor_checked(facts.deposit_market_value_sf(), withdraw_ratio_sf)
        else {
            return WithdrawJudgement::RiskRejected(write_error_code(
                WriteErrorCode::AmountOutOfBounds,
            ));
        };
        // MaxLtv branch: strict greater-than; equality passes.
        if withdraw_value_sf > max_withdraw_value {
            return WithdrawJudgement::LimitExceeded;
        }
    }
    if facts.deposit_market_value_sf() != 0
        && facts.new_collateral_market_value_sf() > 0
        && facts.new_collateral_market_value_sf() < facts.min_net_value_sf()
    {
        return WithdrawJudgement::RiskRejected(write_error_code(
            WriteErrorCode::NetValueRemainingTooSmall,
        ));
    }
    if let Err(error) = check_post_withdraw_invariants(
        facts.new_total_deposited_sf(),
        facts.new_unhealthy_borrow_value_sf(),
        facts.borrowed_assets_market_value_sf(),
        facts.borrow_factor_adjusted_debt_value_sf(),
    ) {
        let code = match error {
            WithdrawRiskRejection::LiabilitiesBiggerThanAssets => {
                WriteErrorCode::LiabilitiesBiggerThanAssets
            }
            WithdrawRiskRejection::WorseLtvThanUnhealthyLtv => {
                WriteErrorCode::WorseLtvThanUnhealthyLtv
            }
            WithdrawRiskRejection::DivisionByZero | WithdrawRiskRejection::Overflow => {
                WriteErrorCode::SimulationFailed
            }
        };
        return WithdrawJudgement::RiskRejected(write_error_code(code));
    }
    WithdrawJudgement::WithdrawalIntent(WithdrawIntent {
        requested,
        actual_collateral: actual,
        expected_liquidity: facts.expected_liquidity(),
    })
}

/// `floor(a * b / c)` without overflowing the intermediate for the bounded
/// withdrawal-ratio product.
fn mul_div_floor_checked(a: u128, b: u128, c: u128) -> Option<u128> {
    if c == 0 {
        return None;
    }
    let whole = (a / c).checked_mul(b)?;
    let remainder = ((a % c).checked_mul(b)?) / c;
    whole.checked_add(remainder)
}

/// U68F60 multiply-floor: `floor(a_sf * b_sf / 2^60)` for `b_sf <= 2^60`.
fn sf_mul_floor_checked(a_sf: u128, b_sf: u128) -> Option<u128> {
    if b_sf > SCALE_SF {
        return None;
    }
    let whole = (a_sf >> 60).checked_mul(b_sf)?;
    let fractional = (a_sf & (SCALE_SF - 1)).checked_mul(b_sf)? >> 60;
    whole.checked_add(fractional)
}

/// Vendor `post_withdraw_obligation_invariants`: `new_ltv >= unhealthy`
/// rejects when new LTV is nonzero, and liabilities `>=` assets rejects. The
/// admission moves here from the KLend plugin; protocol facts are supplied by
/// PlanWithdrawal.
pub(crate) fn check_post_withdraw_invariants(
    new_total_deposited_sf: u128,
    new_unhealthy_borrow_value_sf: u128,
    new_total_no_bf_debt_sf: u128,
    new_total_bf_debt_sf: u128,
) -> Result<(), WithdrawRiskRejection> {
    if new_total_deposited_sf == 0 && new_total_bf_debt_sf > 0 {
        return Err(WithdrawRiskRejection::LiabilitiesBiggerThanAssets);
    }
    if new_total_deposited_sf != 0 {
        if new_total_no_bf_debt_sf >= new_total_deposited_sf {
            return Err(WithdrawRiskRejection::LiabilitiesBiggerThanAssets);
        }
        let new_ltv =
            fixed_ratio_bits(new_total_bf_debt_sf, new_total_deposited_sf).map_err(|error| {
                match error {
                    RatioError::DivisionByZero => WithdrawRiskRejection::DivisionByZero,
                    RatioError::Overflow => WithdrawRiskRejection::Overflow,
                }
            })?;
        let new_unhealthy_ltv =
            fixed_ratio_bits(new_unhealthy_borrow_value_sf, new_total_deposited_sf).map_err(
                |error| match error {
                    RatioError::DivisionByZero => WithdrawRiskRejection::DivisionByZero,
                    RatioError::Overflow => WithdrawRiskRejection::Overflow,
                },
            )?;
        if new_ltv >= new_unhealthy_ltv && new_ltv != 0 {
            return Err(WithdrawRiskRejection::WorseLtvThanUnhealthyLtv);
        }
    }
    Ok(())
}

uniclaviger_kernel::machine! {
    /// Repay operation: validate the fixed maximum debit cap, the no-debt
    /// condition, the repayment result, the source liquidity balance and the
    /// post-repay risk admission from protocol facts supplied by KLend
    /// PlanRepayment. Every other cell is an explicit reject returning `None`.
    pub repay_flow {
        initial: Requested;
        states { Requested, Judging }
        terminal {
            RepaymentIntent, NoDebt, DebitExceeded, ExceedsDebt, InsufficientAmount,
            InvalidIntent, InvalidTarget, RiskRejected
        }
        events {
            Start, IntentAccepted, IntentRejected, TargetRejected, NoDebt, DebitExceeded,
            ExceedsDebt, Insufficient, RiskRejected
        }
        open {}
        transitions {
            Requested {
                Start => Judging,
            }
            Judging {
                IntentAccepted => RepaymentIntent,
                IntentRejected => InvalidIntent,
                TargetRejected => InvalidTarget,
                NoDebt => NoDebt,
                DebitExceeded => DebitExceeded,
                ExceedsDebt => ExceedsDebt,
                Insufficient => InsufficientAmount,
                RiskRejected => RiskRejected,
            }
        }
        reject {
            Requested {
                IntentAccepted, IntentRejected, TargetRejected, NoDebt, DebitExceeded,
                ExceedsDebt, Insufficient, RiskRejected
            }
            Judging { Start }
        }
    }
}

/// Values injected when starting one Repay operation: the frozen typed repay
/// request plus protocol facts computed by KLend PlanRepayment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepayStart {
    pub request: PositionRequest,
    pub facts: RepayFacts,
}

/// One declared input event handed to the Repay task machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RepayInput {
    Start(RepayStart),
}

/// Typed repayment result answered by the Repay operation: the fixed maximum
/// debit cap, settled/base/penalty debit and remaining debt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RepaymentIntent {
    requested_cap: u64,
    debt_before_sf: u128,
    settled_debt_sf: u128,
    base_repay: u64,
    penalty: u64,
    actual_debit: u64,
    remaining_debt_sf: u128,
    closes_borrow: bool,
    wallet_liquidity_before: u64,
    wallet_liquidity_after: u64,
}

impl RepaymentIntent {
    pub fn requested_cap(&self) -> u64 {
        self.requested_cap
    }

    pub fn debt_before_sf(&self) -> u128 {
        self.debt_before_sf
    }

    pub fn settled_debt_sf(&self) -> u128 {
        self.settled_debt_sf
    }

    pub fn base_repay(&self) -> u64 {
        self.base_repay
    }

    pub fn penalty(&self) -> u64 {
        self.penalty
    }

    pub fn actual_debit(&self) -> u64 {
        self.actual_debit
    }

    pub fn remaining_debt_sf(&self) -> u128 {
        self.remaining_debt_sf
    }

    pub fn closes_borrow(&self) -> bool {
        self.closes_borrow
    }

    pub fn wallet_liquidity_before(&self) -> u64 {
        self.wallet_liquidity_before
    }

    pub fn wallet_liquidity_after(&self) -> u64 {
        self.wallet_liquidity_after
    }
}

/// Declared terminal answer of the Repay operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepayOutcome {
    RepaymentIntent(RepaymentIntent),
    NoDebt,
    DebitExceeded,
    ExceedsDebt,
    InsufficientAmount,
    InvalidIntent(PositionError),
    InvalidTarget(PositionError),
    RiskRejected(PositionError),
    Failed(PositionError),
}

impl RepayOutcome {
    /// Typed failure attached to a non-admitted terminal answer.
    pub fn error(self) -> Option<PositionError> {
        match self {
            RepayOutcome::RepaymentIntent(_) => None,
            RepayOutcome::NoDebt => Some(PositionError::NoDebt),
            RepayOutcome::DebitExceeded => Some(PositionError::RepayCapExceeded),
            RepayOutcome::ExceedsDebt => Some(PositionError::RepayExceedsDebt),
            RepayOutcome::InsufficientAmount => Some(PositionError::from_write(
                WriteErrorCode::InsufficientAmount,
            )),
            RepayOutcome::InvalidIntent(error)
            | RepayOutcome::InvalidTarget(error)
            | RepayOutcome::RiskRejected(error)
            | RepayOutcome::Failed(error) => Some(error),
        }
    }
}

/// One post-repay risk admission rejection. Codes match the existing vendor
/// risk-error lower_snake_case vocabulary so fixture vectors stay comparable
/// without depending on the KLend plugin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RepayRiskRejection {
    NetValueRemainingTooSmall,
    WorseLtvBlocked,
    DivisionByZero,
    Overflow,
}

/// Stateful Repay task machine. It owns only the fixed cap, no-debt,
/// debit-exceeded, repayment result, source balance and post-repay risk
/// admission; protocol rounding, penalty, risk metrics, refresh and
/// instruction construction stay in KLend PlanRepayment.
#[derive(Debug, Clone)]
pub struct RepaySession {
    state: repay_flow::State,
}

impl RepaySession {
    pub fn new() -> Self {
        Self {
            state: repay_flow::State::Requested,
        }
    }

    pub fn state(&self) -> repay_flow::State {
        self.state
    }

    /// Advance the Repay operation with one declared input and return its
    /// typed terminal answer.
    pub fn advance(&mut self, input: RepayInput) -> RepayOutcome {
        let RepayInput::Start(start) = input;
        let Some(judging) = self.state.step(repay_flow::Event::Start) else {
            return RepayOutcome::Failed(contract_violation());
        };
        self.state = judging;
        match judge_repay(&start) {
            RepayJudgement::RepaymentIntent(intent) => {
                self.state = self
                    .state
                    .step(repay_flow::Event::IntentAccepted)
                    .expect("repay_flow declares intent acceptance");
                RepayOutcome::RepaymentIntent(intent)
            }
            RepayJudgement::NoDebt => {
                self.state = self
                    .state
                    .step(repay_flow::Event::NoDebt)
                    .expect("repay_flow declares no debt");
                RepayOutcome::NoDebt
            }
            RepayJudgement::DebitExceeded => {
                self.state = self
                    .state
                    .step(repay_flow::Event::DebitExceeded)
                    .expect("repay_flow declares debit exceeded");
                RepayOutcome::DebitExceeded
            }
            RepayJudgement::ExceedsDebt => {
                self.state = self
                    .state
                    .step(repay_flow::Event::ExceedsDebt)
                    .expect("repay_flow declares exceeds debt");
                RepayOutcome::ExceedsDebt
            }
            RepayJudgement::Insufficient => {
                self.state = self
                    .state
                    .step(repay_flow::Event::Insufficient)
                    .expect("repay_flow declares insufficient amount");
                RepayOutcome::InsufficientAmount
            }
            RepayJudgement::InvalidIntent(error) => {
                self.state = self
                    .state
                    .step(repay_flow::Event::IntentRejected)
                    .expect("repay_flow declares intent rejection");
                RepayOutcome::InvalidIntent(error)
            }
            RepayJudgement::InvalidTarget(error) => {
                self.state = self
                    .state
                    .step(repay_flow::Event::TargetRejected)
                    .expect("repay_flow declares target rejection");
                RepayOutcome::InvalidTarget(error)
            }
            RepayJudgement::RiskRejected(error) => {
                self.state = self
                    .state
                    .step(repay_flow::Event::RiskRejected)
                    .expect("repay_flow declares risk rejection");
                RepayOutcome::RiskRejected(error)
            }
        }
    }
}

impl Default for RepaySession {
    fn default() -> Self {
        Self::new()
    }
}

enum RepayJudgement {
    RepaymentIntent(RepaymentIntent),
    NoDebt,
    DebitExceeded,
    ExceedsDebt,
    Insufficient,
    InvalidIntent(PositionError),
    InvalidTarget(PositionError),
    RiskRejected(PositionError),
}

fn ceil_sf_to_u64(sf: u128) -> Option<u64> {
    let floor = sf >> 60;
    let value = if sf & (SCALE_SF - 1) == 0 {
        floor
    } else {
        floor.checked_add(1)?
    };
    u64::try_from(value).ok()
}

fn judge_repay(start: &RepayStart) -> RepayJudgement {
    let PositionAction::Repay(cap) = start.request.action() else {
        return RepayJudgement::InvalidTarget(write_error_code(WriteErrorCode::ContractViolation));
    };
    let requested_cap = cap.get();
    if requested_cap == 0 || requested_cap > MAX_POSITION_AMOUNT {
        return RepayJudgement::InvalidIntent(write_error_code(WriteErrorCode::InvalidAmount));
    }
    let facts = &start.facts;
    if facts.requested_cap() != requested_cap {
        return RepayJudgement::InvalidTarget(write_error_code(WriteErrorCode::ContractViolation));
    }
    let debt_before_sf = facts.debt_before_sf();
    if debt_before_sf == 0 {
        return RepayJudgement::NoDebt;
    }
    let Some(repayable) = ceil_sf_to_u64(debt_before_sf) else {
        return RepayJudgement::InvalidIntent(write_error_code(WriteErrorCode::AmountOutOfBounds));
    };
    if requested_cap > repayable {
        return RepayJudgement::ExceedsDebt;
    }
    let Some(cap_sf) = u128::from(requested_cap).checked_mul(SCALE_SF) else {
        return RepayJudgement::InvalidIntent(write_error_code(WriteErrorCode::AmountOutOfBounds));
    };
    let settled_debt_sf = cap_sf.min(debt_before_sf);
    let Some(base_repay) = ceil_sf_to_u64(settled_debt_sf) else {
        return RepayJudgement::InvalidIntent(write_error_code(WriteErrorCode::AmountOutOfBounds));
    };
    if base_repay == 0 {
        return RepayJudgement::InvalidIntent(write_error_code(WriteErrorCode::InvalidAmount));
    }
    let Some(remaining_debt_sf) = debt_before_sf.checked_sub(settled_debt_sf) else {
        return RepayJudgement::InvalidTarget(write_error_code(WriteErrorCode::ContractViolation));
    };
    let closes_borrow = remaining_debt_sf == 0;
    let Some(actual_debit) = base_repay.checked_add(facts.penalty()) else {
        return RepayJudgement::InvalidIntent(write_error_code(WriteErrorCode::AmountOutOfBounds));
    };
    if actual_debit > requested_cap {
        return RepayJudgement::DebitExceeded;
    }
    let wallet_liquidity_before = facts.source_balance_before();
    if wallet_liquidity_before < actual_debit {
        return RepayJudgement::Insufficient;
    }
    let Some(new_total_bf_debt_sf) = facts
        .previous_total_bf_debt_sf()
        .checked_sub(facts.settled_asset_bf_debt_sf())
    else {
        return RepayJudgement::RiskRejected(write_error_code(WriteErrorCode::WorseLtvBlocked));
    };
    if facts.borrowed_assets_market_value_sf() < facts.settled_asset_market_value_sf() {
        return RepayJudgement::RiskRejected(write_error_code(WriteErrorCode::WorseLtvBlocked));
    }
    if let Err(error) = check_post_repay_invariants(
        facts.previous_total_bf_debt_sf(),
        new_total_bf_debt_sf,
        facts.total_deposited_sf(),
        remaining_debt_sf,
        facts.new_liquidity_asset_mv_sf(),
        facts.min_net_value_sf(),
    ) {
        let code = match error {
            RepayRiskRejection::NetValueRemainingTooSmall => {
                WriteErrorCode::NetValueRemainingTooSmall
            }
            RepayRiskRejection::WorseLtvBlocked => WriteErrorCode::WorseLtvBlocked,
            RepayRiskRejection::DivisionByZero | RepayRiskRejection::Overflow => {
                WriteErrorCode::ContractViolation
            }
        };
        return RepayJudgement::RiskRejected(write_error_code(code));
    }
    RepayJudgement::RepaymentIntent(RepaymentIntent {
        requested_cap,
        debt_before_sf,
        settled_debt_sf,
        base_repay,
        penalty: facts.penalty(),
        actual_debit,
        remaining_debt_sf,
        closes_borrow,
        wallet_liquidity_before,
        wallet_liquidity_after: wallet_liquidity_before - actual_debit,
    })
}

/// Vendor `post_repay_obligation_invariants`: `new_ltv > previous_ltv`
/// rejects (equality passes). The admission moves here from the KLend plugin;
/// protocol facts are supplied by PlanRepayment.
pub(crate) fn check_post_repay_invariants(
    previous_total_bf_debt_sf: u128,
    new_total_bf_debt_sf: u128,
    total_deposited_sf: u128,
    remaining_borrow_borrowed_amount_sf: u128,
    new_liquidity_asset_mv_sf: u128,
    min_net_value_sf: u128,
) -> Result<(), RepayRiskRejection> {
    if remaining_borrow_borrowed_amount_sf > 0
        && (new_liquidity_asset_mv_sf == 0 || new_liquidity_asset_mv_sf < min_net_value_sf)
    {
        return Err(RepayRiskRejection::NetValueRemainingTooSmall);
    }
    if total_deposited_sf > 0 {
        let new_ltv = fixed_ratio_bits(new_total_bf_debt_sf, total_deposited_sf).map_err(
            |error| match error {
                RatioError::DivisionByZero => RepayRiskRejection::DivisionByZero,
                RatioError::Overflow => RepayRiskRejection::Overflow,
            },
        )?;
        let old_ltv =
            fixed_ratio_bits(previous_total_bf_debt_sf, total_deposited_sf).map_err(|error| {
                match error {
                    RatioError::DivisionByZero => RepayRiskRejection::DivisionByZero,
                    RatioError::Overflow => RepayRiskRejection::Overflow,
                }
            })?;
        if new_ltv > old_ltv {
            return Err(RepayRiskRejection::WorseLtvBlocked);
        }
    }
    Ok(())
}

uniclaviger_kernel::machine! {
    /// Borrow operation: validate the net receipt intent, the existing
    /// collateralized position, a new borrow target, the allowed borrow
    /// value and the post-borrow risk admission from protocol facts supplied
    /// by KLend PlanBorrow. Every other cell is an explicit reject returning
    /// `None`.
    pub borrow_flow {
        initial: Requested;
        states { Requested, Judging }
        terminal {
            BorrowIntent, MissingPosition, RiskExceeded, InvalidIntent, InvalidTarget
        }
        events {
            Start, IntentAccepted, IntentRejected, TargetRejected, MissingPosition,
            RiskExceeded
        }
        open {}
        transitions {
            Requested {
                Start => Judging,
            }
            Judging {
                IntentAccepted => BorrowIntent,
                IntentRejected => InvalidIntent,
                TargetRejected => InvalidTarget,
                MissingPosition => MissingPosition,
                RiskExceeded => RiskExceeded,
            }
        }
        reject {
            Requested {
                IntentAccepted, IntentRejected, TargetRejected, MissingPosition,
                RiskExceeded
            }
            Judging { Start }
        }
    }
}

/// Values injected when starting one Borrow operation: the frozen typed borrow
/// request plus protocol facts computed by KLend PlanBorrow.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BorrowStart {
    pub request: PositionRequest,
    pub facts: BorrowFacts,
}

/// One declared input event handed to the Borrow task machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BorrowInput {
    Start(BorrowStart),
}

/// Typed borrow result answered by the Borrow operation: existing collateral,
/// a new borrow target and the exact net receipt with its fee split.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BorrowIntent {
    requested_net_liquidity: u64,
    gross_liquidity: u64,
    origination_fee_liquidity: u64,
    protocol_fee_liquidity: u64,
    referral_fee_liquidity: u64,
    existing_collateral: bool,
    new_borrow_target: bool,
}

impl BorrowIntent {
    pub fn requested_net_liquidity(&self) -> u64 {
        self.requested_net_liquidity
    }

    pub fn gross_liquidity(&self) -> u64 {
        self.gross_liquidity
    }

    pub fn origination_fee_liquidity(&self) -> u64 {
        self.origination_fee_liquidity
    }

    pub fn protocol_fee_liquidity(&self) -> u64 {
        self.protocol_fee_liquidity
    }

    pub fn referral_fee_liquidity(&self) -> u64 {
        self.referral_fee_liquidity
    }

    pub fn existing_collateral(&self) -> bool {
        self.existing_collateral
    }

    pub fn new_borrow_target(&self) -> bool {
        self.new_borrow_target
    }
}

/// Declared terminal answer of the Borrow operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BorrowOutcome {
    BorrowIntent(BorrowIntent),
    MissingPosition,
    RiskExceeded(PositionError),
    InvalidIntent(PositionError),
    InvalidTarget(PositionError),
    Failed(PositionError),
}

impl BorrowOutcome {
    /// Typed failure attached to a non-admitted terminal answer.
    pub fn error(self) -> Option<PositionError> {
        match self {
            BorrowOutcome::BorrowIntent(_) => None,
            BorrowOutcome::MissingPosition => Some(PositionError::from_write(
                WriteErrorCode::ObligationCollateralEmpty,
            )),
            BorrowOutcome::RiskExceeded(error)
            | BorrowOutcome::InvalidIntent(error)
            | BorrowOutcome::InvalidTarget(error)
            | BorrowOutcome::Failed(error) => Some(error),
        }
    }
}

/// One post-borrow risk admission rejection. Codes match the existing vendor
/// risk-error lower_snake_case vocabulary so fixture vectors stay comparable
/// without depending on the KLend plugin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BorrowRiskRejection {
    NetValueRemainingTooSmall,
    ObligationDepositsZero,
    WorseLtvThanUnhealthyLtv,
    LiabilitiesBiggerThanAssets,
    DivisionByZero,
    Overflow,
}

/// Stateful Borrow task machine. It owns only the net receipt intent, existing
/// collateral and new borrow target admission, allowed borrow value and
/// post-borrow risk admission; protocol rounding, fees, reserve limits,
/// refresh and instruction construction stay in KLend PlanBorrow.
#[derive(Debug, Clone)]
pub struct BorrowSession {
    state: borrow_flow::State,
}

impl BorrowSession {
    pub fn new() -> Self {
        Self {
            state: borrow_flow::State::Requested,
        }
    }

    pub fn state(&self) -> borrow_flow::State {
        self.state
    }

    /// Advance the Borrow operation with one declared input and return its
    /// typed terminal answer.
    pub fn advance(&mut self, input: BorrowInput) -> BorrowOutcome {
        let BorrowInput::Start(start) = input;
        let Some(judging) = self.state.step(borrow_flow::Event::Start) else {
            return BorrowOutcome::Failed(contract_violation());
        };
        self.state = judging;
        match judge_borrow(&start) {
            BorrowJudgement::BorrowIntent(intent) => {
                self.state = self
                    .state
                    .step(borrow_flow::Event::IntentAccepted)
                    .expect("borrow_flow declares intent acceptance");
                BorrowOutcome::BorrowIntent(intent)
            }
            BorrowJudgement::InvalidIntent(error) => {
                self.state = self
                    .state
                    .step(borrow_flow::Event::IntentRejected)
                    .expect("borrow_flow declares intent rejection");
                BorrowOutcome::InvalidIntent(error)
            }
            BorrowJudgement::InvalidTarget(error) => {
                self.state = self
                    .state
                    .step(borrow_flow::Event::TargetRejected)
                    .expect("borrow_flow declares target rejection");
                BorrowOutcome::InvalidTarget(error)
            }
            BorrowJudgement::MissingPosition => {
                self.state = self
                    .state
                    .step(borrow_flow::Event::MissingPosition)
                    .expect("borrow_flow declares missing position");
                BorrowOutcome::MissingPosition
            }
            BorrowJudgement::RiskExceeded(error) => {
                self.state = self
                    .state
                    .step(borrow_flow::Event::RiskExceeded)
                    .expect("borrow_flow declares risk rejection");
                BorrowOutcome::RiskExceeded(error)
            }
        }
    }
}

impl Default for BorrowSession {
    fn default() -> Self {
        Self::new()
    }
}

enum BorrowJudgement {
    BorrowIntent(BorrowIntent),
    InvalidIntent(PositionError),
    InvalidTarget(PositionError),
    MissingPosition,
    RiskExceeded(PositionError),
}

/// U68F60 multiply-floor without the withdrawal-ratio bound: `floor(a*b/2^60)`
/// for any fraction `b`, including borrow factors above one.
fn sf_mul_floor_general(a_sf: u128, b_sf: u128) -> Option<u128> {
    let whole = (a_sf >> 60).checked_mul(b_sf)?;
    let fractional = (a_sf & (SCALE_SF - 1)).checked_mul(b_sf)? >> 60;
    whole.checked_add(fractional)
}

/// U68F60 round-to-nearest (midpoint up) to integer u64.
fn round_sf_to_u64(bits: u128) -> Option<u64> {
    let rounded = bits.checked_add(SCALE_SF / 2)?;
    u64::try_from(rounded / SCALE_SF).ok()
}

struct BorrowReceipt {
    gross: u64,
    total_fee: u64,
    protocol_fee: u64,
    referral_fee: u64,
}

fn borrow_receipt(net: u64, facts: &BorrowFacts) -> Result<BorrowReceipt, BorrowJudgement> {
    let amount_sf = u128::from(net).checked_shl(60).ok_or_else(|| {
        BorrowJudgement::InvalidIntent(write_error_code(WriteErrorCode::AmountOutOfBounds))
    })?;
    let rate_sf = u128::from(facts.origination_fee_sf());
    if rate_sf == 0 || net == 0 {
        return Ok(BorrowReceipt {
            gross: net,
            total_fee: 0,
            protocol_fee: 0,
            referral_fee: 0,
        });
    }
    let fee_product = u128::from(net).checked_mul(rate_sf).ok_or_else(|| {
        BorrowJudgement::InvalidIntent(write_error_code(WriteErrorCode::AmountOutOfBounds))
    })?;
    let fee_bits = fee_product.max(SCALE_SF);
    if fee_bits >= amount_sf {
        return Err(BorrowJudgement::InvalidIntent(
            PositionError::BorrowTooSmall,
        ));
    }
    let total_fee = round_sf_to_u64(fee_bits).ok_or_else(|| {
        BorrowJudgement::InvalidIntent(write_error_code(WriteErrorCode::AmountOutOfBounds))
    })?;
    let referral_fee = if facts.has_referrer() && facts.referral_fee_bps() > 0 {
        if facts.referral_fee_bps() == 10_000 {
            total_fee
        } else {
            let bps_sf = u128::from(facts.referral_fee_bps())
                .checked_mul(SCALE_SF)
                .ok_or_else(|| {
                    BorrowJudgement::InvalidIntent(write_error_code(
                        WriteErrorCode::AmountOutOfBounds,
                    ))
                })?
                / 10_000;
            let referral_bits = sf_mul_floor_general(fee_bits, bps_sf).ok_or_else(|| {
                BorrowJudgement::InvalidIntent(write_error_code(WriteErrorCode::AmountOutOfBounds))
            })?;
            u64::try_from(referral_bits >> 60).map_err(|_| {
                BorrowJudgement::InvalidIntent(write_error_code(WriteErrorCode::AmountOutOfBounds))
            })?
        }
    } else {
        0
    };
    if referral_fee > total_fee {
        return Err(BorrowJudgement::InvalidTarget(write_error_code(
            WriteErrorCode::ContractViolation,
        )));
    }
    let protocol_fee = total_fee - referral_fee;
    let gross = net.checked_add(total_fee).ok_or_else(|| {
        BorrowJudgement::InvalidIntent(write_error_code(WriteErrorCode::AmountOutOfBounds))
    })?;
    if gross > MAX_POSITION_AMOUNT {
        return Err(BorrowJudgement::InvalidIntent(write_error_code(
            WriteErrorCode::AmountOutOfBounds,
        )));
    }
    Ok(BorrowReceipt {
        gross,
        total_fee,
        protocol_fee,
        referral_fee,
    })
}

fn judge_borrow(start: &BorrowStart) -> BorrowJudgement {
    let PositionAction::Borrow(net_request) = start.request.action() else {
        return BorrowJudgement::InvalidTarget(write_error_code(WriteErrorCode::ContractViolation));
    };
    let requested_net = net_request.get();
    if requested_net == 0 || requested_net > MAX_POSITION_AMOUNT {
        return BorrowJudgement::InvalidIntent(write_error_code(WriteErrorCode::InvalidAmount));
    }
    let facts = &start.facts;
    if facts.requested_net_liquidity() != requested_net {
        return BorrowJudgement::InvalidTarget(write_error_code(WriteErrorCode::ContractViolation));
    }
    if !facts.has_existing_collateral() {
        return BorrowJudgement::MissingPosition;
    }
    if facts.new_borrow_target() && !facts.borrow_slot_available() {
        return BorrowJudgement::RiskExceeded(PositionError::BorrowLimitExceeded);
    }
    let receipt = match borrow_receipt(requested_net, facts) {
        Ok(receipt) => receipt,
        Err(judgement) => return judgement,
    };
    let remaining_borrow_value = facts
        .allowed_borrow_value_sf()
        .saturating_sub(facts.borrow_factor_adjusted_debt_value_sf());
    if remaining_borrow_value == 0 {
        return BorrowJudgement::RiskExceeded(PositionError::BorrowLimitExceeded);
    }
    let Some(adjusted_increase) =
        sf_mul_floor_general(facts.asset_market_value_sf(), facts.borrow_factor_sf())
    else {
        return BorrowJudgement::RiskExceeded(write_error_code(WriteErrorCode::ContractViolation));
    };
    if remaining_borrow_value < adjusted_increase {
        return BorrowJudgement::RiskExceeded(PositionError::BorrowLimitExceeded);
    }
    if let Err(error) = check_post_borrow_invariants(
        facts.new_total_bf_debt_sf(),
        facts.new_total_no_bf_debt_sf(),
        facts.deposited_value_sf(),
        facts.unhealthy_borrow_value_sf(),
        facts.new_liquidity_asset_mv_sf(),
        facts.min_net_value_sf(),
    ) {
        let code = match error {
            BorrowRiskRejection::NetValueRemainingTooSmall => {
                WriteErrorCode::NetValueRemainingTooSmall
            }
            BorrowRiskRejection::ObligationDepositsZero => {
                WriteErrorCode::ObligationCollateralEmpty
            }
            BorrowRiskRejection::WorseLtvThanUnhealthyLtv => {
                WriteErrorCode::WorseLtvThanUnhealthyLtv
            }
            BorrowRiskRejection::LiabilitiesBiggerThanAssets => {
                WriteErrorCode::LiabilitiesBiggerThanAssets
            }
            BorrowRiskRejection::DivisionByZero | BorrowRiskRejection::Overflow => {
                WriteErrorCode::ContractViolation
            }
        };
        return BorrowJudgement::RiskExceeded(write_error_code(code));
    }
    if receipt.gross < facts.min_liquidity() || receipt.gross > facts.max_liquidity() {
        return BorrowJudgement::InvalidIntent(write_error_code(WriteErrorCode::BoundsExceeded));
    }
    BorrowJudgement::BorrowIntent(BorrowIntent {
        requested_net_liquidity: requested_net,
        gross_liquidity: receipt.gross,
        origination_fee_liquidity: receipt.total_fee,
        protocol_fee_liquidity: receipt.protocol_fee,
        referral_fee_liquidity: receipt.referral_fee,
        existing_collateral: facts.has_existing_collateral(),
        new_borrow_target: facts.new_borrow_target(),
    })
}

/// Vendor `post_borrow_obligation_invariants` health comparisons using raw
/// fixed-point values: `new_ltv > unhealthy` rejects (equality passes),
/// `no_bf_debt >= deposited` rejects (equality fails). The admission moves
/// here from the KLend plugin; protocol facts are supplied by PlanBorrow.
pub(crate) fn check_post_borrow_invariants(
    new_total_bf_debt_sf: u128,
    new_total_no_bf_debt_sf: u128,
    deposited_value_sf: u128,
    unhealthy_borrow_value_sf: u128,
    new_liquidity_asset_mv_sf: u128,
    min_net_value_sf: u128,
) -> Result<(), BorrowRiskRejection> {
    if new_liquidity_asset_mv_sf == 0 || new_liquidity_asset_mv_sf < min_net_value_sf {
        return Err(BorrowRiskRejection::NetValueRemainingTooSmall);
    }
    if deposited_value_sf == 0 {
        return Err(BorrowRiskRejection::ObligationDepositsZero);
    }
    let new_ltv =
        fixed_ratio_bits(new_total_bf_debt_sf, deposited_value_sf).map_err(
            |error| match error {
                RatioError::DivisionByZero => BorrowRiskRejection::DivisionByZero,
                RatioError::Overflow => BorrowRiskRejection::Overflow,
            },
        )?;
    let unhealthy_ltv = fixed_ratio_bits(unhealthy_borrow_value_sf, deposited_value_sf).map_err(
        |error| match error {
            RatioError::DivisionByZero => BorrowRiskRejection::DivisionByZero,
            RatioError::Overflow => BorrowRiskRejection::Overflow,
        },
    )?;
    if new_ltv > unhealthy_ltv {
        return Err(BorrowRiskRejection::WorseLtvThanUnhealthyLtv);
    }
    if new_total_no_bf_debt_sf >= deposited_value_sf {
        return Err(BorrowRiskRejection::LiabilitiesBiggerThanAssets);
    }
    Ok(())
}

/// Facts consumed by the AssessPlan admission policy. Every value is observed
/// evidence or protocol configuration supplied by the KLend adapter; the
/// policy judgement itself lives only in this owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssessPlanFacts {
    pub source_evidence_present: bool,
    pub scope_decode_present: bool,
    pub source_usage: PositionPlanUsage,
    pub selection_existing: bool,
    pub position_reserve_count: usize,
    pub scope_role_count: usize,
    pub scope_role_reserve: Option<AccountId>,
    pub scope_role_feed: Option<AccountId>,
    pub scope_role_spot_index: Option<u16>,
    pub scope_role_twap_index: Option<u16>,
    pub position_reserve_address: Option<AccountId>,
    pub reserve_lending_market: Option<AccountId>,
    pub reserve_scope_prices: Option<AccountId>,
    pub reserve_scope_price_chain: Option<[u16; 4]>,
    pub reserve_max_twap_divergence_bps: Option<u64>,
    pub reserve_has_pyth_oracle: bool,
    pub reserve_has_switchboard_price_oracle: bool,
    pub reserve_has_switchboard_twap_oracle: bool,
    pub reserve_has_farm_collateral: bool,
    pub reserve_has_farm_debt: bool,
    pub farm_target_farm_state: bool,
    pub farm_target_user_state: bool,
    pub farm_non_target_state_count: usize,
    pub stale_refresh_active: bool,
    pub farm_active: bool,
    pub feed_account_address: Option<AccountId>,
    pub feed_account_owner: Option<AccountId>,
    pub feed_account_executable: Option<bool>,
    pub feed_account_data_len: Option<usize>,
    pub feed_account_discriminator: Option<[u8; 8]>,
}

uniclaviger_kernel::machine! {
    /// AssessPlan operation: answer the exact Scope execution admission and
    /// per-round usage ceiling from the supplied evidence facts. Every other
    /// cell is an explicit reject returning `None`.
    pub assess_plan_flow {
        initial: Requested;
        states { Requested, Judging }
        terminal { ExecutionEligible, SimulationOnly, InputRejected }
        events { Start, Eligible, Narrowed, Rejected }
        open {}
        transitions {
            Requested {
                Start => Judging,
            }
            Judging {
                Eligible => ExecutionEligible,
                Narrowed => SimulationOnly,
                Rejected => InputRejected,
            }
        }
        reject {
            Requested { Eligible, Narrowed, Rejected }
            Judging { Start }
        }
    }
}

/// Values injected when starting one AssessPlan operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssessPlanStart {
    pub request: PositionRequest,
    pub facts: AssessPlanFacts,
}

/// One declared input event handed to the AssessPlan task machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AssessPlanInput {
    Start(AssessPlanStart),
}

/// Declared terminal answer of the AssessPlan operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssessPlanOutcome {
    ExecutionEligible,
    SimulationOnly,
    InputRejected(PositionError),
    Failed(PositionError),
}

impl AssessPlanOutcome {
    /// Fixed error attached to an input rejection or contract failure.
    pub fn error(self) -> Option<PositionError> {
        match self {
            AssessPlanOutcome::ExecutionEligible | AssessPlanOutcome::SimulationOnly => None,
            AssessPlanOutcome::InputRejected(error) | AssessPlanOutcome::Failed(error) => {
                Some(error)
            }
        }
    }

    /// Usage ceiling of an admitted answer.
    pub fn usage(self) -> Option<PositionPlanUsage> {
        match self {
            AssessPlanOutcome::ExecutionEligible => Some(PositionPlanUsage::ExecuteAllowed),
            AssessPlanOutcome::SimulationOnly => Some(PositionPlanUsage::SimulationOnly),
            AssessPlanOutcome::InputRejected(_) | AssessPlanOutcome::Failed(_) => None,
        }
    }
}

/// The single reviewed KLend market and USDC reserve whose existing-position
/// Scope plans may carry `ExecuteAllowed`. Literal exact values only; do not
/// widen this table without new reviewed public evidence and tests.
pub(crate) const VERIFIED_EXECUTION_MARKET: &str = "Btu8835QDYgdTnMJJBSidbfQhrZzryZbMhCpty6h6Xdk";
pub(crate) const VERIFIED_EXECUTION_RESERVE: &str = "5rvXFUUZp1JsJ3bhJUYwWC2bEzo6WEnmAXZ9vnku9dDR";
pub(crate) const VERIFIED_EXECUTION_SCOPE_FEED: &str =
    "3t4JZcueEzTbVP6kLxXrL3VpWx45jDer4eqysweBchNH";
pub(crate) const VERIFIED_EXECUTION_SPOT_INDEX: u16 = 13;
const VERIFIED_EXECUTION_SPOT_CHAIN: [u16; 4] =
    [VERIFIED_EXECUTION_SPOT_INDEX, u16::MAX, u16::MAX, u16::MAX];

/// Stateful AssessPlan task machine. It owns the exact Scope execution
/// allowlist and usage-ceiling admission; protocol layout and plan
/// construction stay in KLend and Host only relays typed facts.
#[derive(Debug, Clone)]
pub struct AssessPlanSession {
    state: assess_plan_flow::State,
}

impl AssessPlanSession {
    pub fn new() -> Self {
        Self {
            state: assess_plan_flow::State::Requested,
        }
    }

    pub fn state(&self) -> assess_plan_flow::State {
        self.state
    }

    /// Advance the AssessPlan operation with one declared input and return
    /// its typed terminal answer.
    pub fn advance(&mut self, input: AssessPlanInput) -> AssessPlanOutcome {
        let AssessPlanInput::Start(start) = input;
        let Some(judging) = self.state.step(assess_plan_flow::Event::Start) else {
            return AssessPlanOutcome::Failed(contract_violation());
        };
        self.state = judging;
        match judge_assess_plan(&start) {
            AssessPlanJudgement::ExecutionEligible => {
                self.state = self
                    .state
                    .step(assess_plan_flow::Event::Eligible)
                    .expect("assess_plan_flow declares execution eligible");
                AssessPlanOutcome::ExecutionEligible
            }
            AssessPlanJudgement::SimulationOnly => {
                self.state = self
                    .state
                    .step(assess_plan_flow::Event::Narrowed)
                    .expect("assess_plan_flow declares simulation only");
                AssessPlanOutcome::SimulationOnly
            }
            AssessPlanJudgement::InputRejected(error) => {
                self.state = self
                    .state
                    .step(assess_plan_flow::Event::Rejected)
                    .expect("assess_plan_flow declares input rejected");
                AssessPlanOutcome::InputRejected(error)
            }
        }
    }
}

impl Default for AssessPlanSession {
    fn default() -> Self {
        Self::new()
    }
}

enum AssessPlanJudgement {
    ExecutionEligible,
    SimulationOnly,
    InputRejected(PositionError),
}

fn judge_assess_plan(start: &AssessPlanStart) -> AssessPlanJudgement {
    let request = &start.request;
    let facts = &start.facts;
    if !facts.source_evidence_present
        || request.scope().config_id.0.is_empty()
        || request.scope().network != Network::MainnetBeta
    {
        return AssessPlanJudgement::InputRejected(PositionError::UnsupportedConfiguration);
    }
    let has_scope = facts.scope_role_count > 0;
    if facts.scope_decode_present && !has_scope {
        return AssessPlanJudgement::InputRejected(PositionError::PriceInvalid);
    }
    let verified = verified_scope_execution_allowed(request, facts);
    let extension_active = facts.stale_refresh_active || facts.farm_active;
    let extension_required = facts.selection_existing && extension_active && !verified;
    if !facts.scope_decode_present {
        if has_scope || extension_required {
            return AssessPlanJudgement::InputRejected(PositionError::UnsupportedConfiguration);
        }
        if facts.source_usage == PositionPlanUsage::SimulationOnly {
            return AssessPlanJudgement::SimulationOnly;
        }
        return AssessPlanJudgement::ExecutionEligible;
    }
    if extension_required && !has_scope {
        return AssessPlanJudgement::InputRejected(PositionError::UnsupportedConfiguration);
    }
    if verified {
        AssessPlanJudgement::ExecutionEligible
    } else {
        AssessPlanJudgement::SimulationOnly
    }
}

fn verified_scope_execution_allowed(request: &PositionRequest, facts: &AssessPlanFacts) -> bool {
    if !facts.selection_existing || facts.position_reserve_count != 1 || facts.scope_role_count != 1
    {
        return false;
    }
    if request.market().as_str() != VERIFIED_EXECUTION_MARKET
        || request.reserve().as_str() != VERIFIED_EXECUTION_RESERVE
    {
        return false;
    }
    let Some(role_reserve) = &facts.scope_role_reserve else {
        return false;
    };
    let Some(role_feed) = &facts.scope_role_feed else {
        return false;
    };
    if role_reserve.as_str() != VERIFIED_EXECUTION_RESERVE
        || role_feed.as_str() != VERIFIED_EXECUTION_SCOPE_FEED
        || facts.scope_role_spot_index != Some(VERIFIED_EXECUTION_SPOT_INDEX)
        || facts.scope_role_twap_index.is_some()
    {
        return false;
    }
    if facts
        .position_reserve_address
        .as_ref()
        .map(AccountId::as_str)
        != Some(VERIFIED_EXECUTION_RESERVE)
    {
        return false;
    }
    if facts.reserve_lending_market.as_ref().map(AccountId::as_str)
        != Some(VERIFIED_EXECUTION_MARKET)
        || facts.reserve_scope_prices.as_ref().map(AccountId::as_str)
            != Some(VERIFIED_EXECUTION_SCOPE_FEED)
        || facts.reserve_scope_price_chain != Some(VERIFIED_EXECUTION_SPOT_CHAIN)
        || facts.reserve_max_twap_divergence_bps != Some(0)
        || facts.reserve_has_pyth_oracle
        || facts.reserve_has_switchboard_price_oracle
        || facts.reserve_has_switchboard_twap_oracle
    {
        return false;
    }
    if facts.reserve_has_farm_collateral
        || facts.reserve_has_farm_debt
        || facts.farm_target_farm_state
        || facts.farm_target_user_state
        || facts.farm_non_target_state_count != 0
    {
        return false;
    }
    let feed_address = AccountId::new(VERIFIED_EXECUTION_SCOPE_FEED);
    facts.feed_account_address.as_ref() == Some(&feed_address)
        && facts.feed_account_owner.as_ref().map(AccountId::as_str) == Some(SCOPE_ORACLE_OWNER)
        && facts.feed_account_executable == Some(false)
        && facts.feed_account_data_len == Some(SCOPE_PRICES_ACCOUNT_BYTES)
        && facts.feed_account_discriminator == Some(SCOPE_PRICES_DISCRIMINATOR)
}
