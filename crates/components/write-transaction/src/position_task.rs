//! Host-facing v2 position decision tasks and sessions.
//!
//! `PositionTask` consumes only frozen v2 shapes, discrete clock answers and
//! effect answers. It returns either the next task requirement or exactly one
//! terminal `PositionReport`; it never performs I/O, reads a clock or names a
//! plugin implementation. Simulate mode only drives the confirmation machine
//! and has no path to a signing, broadcast or status requirement. Execute mode
//! is refused unless an explicit execution authorization was supplied and then
//! runs the execute-only confirmation/execution machine chain.

use std::collections::BTreeMap;

use uniclaviger_data::position::*;
use uniclaviger_data::shapes::{AccountId, MintId, Revision, Slot, Timestamp};
use uniclaviger_data::write::{
    AccountMetaPlan, ConfirmationDigest, PolicyVersion, SignatureBytes, SignerPublicKey,
    SimulationOutcome, WriteErrorCode,
};

use crate::position_digest::{
    canonical_payload, digest_from_payload, extract_liquidity_mint, sha256_message,
};
use crate::position_execution::valid_execution_self_transition;
use crate::position_policy::{contract_violation, validate_plan};

pub use crate::position_execution::position_execution_flow;
pub use crate::position_policy::{
    BorrowInput, BorrowIntent, BorrowOutcome, BorrowSession, BorrowStart, DepositCollateralInput,
    DepositCollateralOutcome, DepositCollateralSession, DepositCollateralStart, DepositIntent,
    PositionExecutionAuthority, PositionPolicyDecision, PositionPolicyEvent, PositionPolicyOutcome,
    PositionPolicySession, RepayInput, RepayOutcome, RepaySession, RepayStart, RepaymentIntent,
    WithdrawCollateralInput, WithdrawCollateralOutcome, WithdrawCollateralSession,
    WithdrawCollateralStart, WithdrawIntent, borrow_flow, deposit_collateral_flow,
    position_policy_flow, repay_flow, withdraw_collateral_flow,
};

/// Maximum number of pre-signature rebuilds allowed after a blockhash/height
/// change. Each rebuild forces a fresh plan, compile, fee/rent check and
/// resimulation; exceeding the bound returns `NeedsPreview`.
pub const MAX_PRE_SIGN_REBUILDS: u32 = 2;

/// Maximum extra same-bytes resends after the initial broadcast.
pub const MAX_SAME_BYTES_RESENDS: u32 = 2;

uniclaviger_kernel::machine! {
    /// Preview, confirmation and original-record validation flow.
    /// This machine has no signer, submit or status event: a simulated
    /// request can only reach terminal `Simulated` or failure.
    pub position_confirmation_flow {
        initial: Draft;
        states {
            Draft, Permitted, PreviewReady, Stored, OriginalLoaded, OriginalValidated
        }
        terminal {
            Simulated, Confirmed, Refused, NeedsPreview, SimulationFailed
        }
        events {
            PolicyPermitted,
            PolicyRefused,
            SimulationAccepted,
            SimulationRejected,
            PreviewStored,
            PreviewStoreUnavailable,
            SimulateFinished,
            OriginalPresented,
            OriginalValid,
            OriginalInvalid,
            OriginalExpired,
            ClockRegressed,
            Confirmed,
            ConfirmMismatch,
            ExecutionDisabled,
            RestrictedSimulationAccepted
        }
        open {}
        transitions {
            Draft {
                PolicyPermitted => Permitted,
                PolicyRefused => Refused,
                SimulationAccepted => Draft,
                SimulationRejected => Draft,
                PreviewStored => Draft,
                PreviewStoreUnavailable => Draft,
                SimulateFinished => Draft,
                OriginalPresented => Draft,
                OriginalValid => Draft,
                OriginalInvalid => Draft,
                OriginalExpired => Draft,
                ClockRegressed => Draft,
                Confirmed => Draft,
                ConfirmMismatch => Draft,
                ExecutionDisabled => Refused,
                RestrictedSimulationAccepted => Draft,
            }
            Permitted {
                PolicyPermitted => Permitted,
                PolicyRefused => Refused,
                SimulationAccepted => PreviewReady,
                SimulationRejected => SimulationFailed,
                PreviewStored => Permitted,
                PreviewStoreUnavailable => Permitted,
                SimulateFinished => Permitted,
                OriginalPresented => OriginalLoaded,
                OriginalValid => Permitted,
                OriginalInvalid => Permitted,
                OriginalExpired => Permitted,
                ClockRegressed => Permitted,
                Confirmed => Permitted,
                ConfirmMismatch => Permitted,
                ExecutionDisabled => Permitted,
                RestrictedSimulationAccepted => Simulated,
            }
            PreviewReady {
                PolicyPermitted => PreviewReady,
                PolicyRefused => PreviewReady,
                SimulationAccepted => PreviewReady,
                SimulationRejected => PreviewReady,
                PreviewStored => Stored,
                PreviewStoreUnavailable => Simulated,
                SimulateFinished => PreviewReady,
                OriginalPresented => PreviewReady,
                OriginalValid => PreviewReady,
                OriginalInvalid => PreviewReady,
                OriginalExpired => PreviewReady,
                ClockRegressed => PreviewReady,
                Confirmed => PreviewReady,
                ConfirmMismatch => PreviewReady,
                ExecutionDisabled => PreviewReady,
                RestrictedSimulationAccepted => PreviewReady,
            }
            Stored {
                PolicyPermitted => Stored,
                PolicyRefused => Stored,
                SimulationAccepted => Stored,
                SimulationRejected => Stored,
                PreviewStored => Stored,
                PreviewStoreUnavailable => Stored,
                SimulateFinished => Simulated,
                OriginalPresented => Stored,
                OriginalValid => Stored,
                OriginalInvalid => Stored,
                OriginalExpired => Stored,
                ClockRegressed => Stored,
                Confirmed => Stored,
                ConfirmMismatch => Stored,
                ExecutionDisabled => Stored,
                RestrictedSimulationAccepted => Stored,
            }
            OriginalLoaded {
                PolicyPermitted => OriginalLoaded,
                PolicyRefused => OriginalLoaded,
                SimulationAccepted => OriginalLoaded,
                SimulationRejected => OriginalLoaded,
                PreviewStored => OriginalLoaded,
                PreviewStoreUnavailable => OriginalLoaded,
                SimulateFinished => OriginalLoaded,
                OriginalPresented => OriginalLoaded,
                OriginalValid => OriginalValidated,
                OriginalInvalid => NeedsPreview,
                OriginalExpired => NeedsPreview,
                ClockRegressed => NeedsPreview,
                Confirmed => OriginalLoaded,
                ConfirmMismatch => OriginalLoaded,
                ExecutionDisabled => OriginalLoaded,
                RestrictedSimulationAccepted => OriginalLoaded,
            }
            OriginalValidated {
                PolicyPermitted => OriginalValidated,
                PolicyRefused => Refused,
                SimulationAccepted => OriginalValidated,
                SimulationRejected => SimulationFailed,
                PreviewStored => OriginalValidated,
                PreviewStoreUnavailable => OriginalValidated,
                SimulateFinished => OriginalValidated,
                OriginalPresented => OriginalValidated,
                OriginalValid => OriginalValidated,
                OriginalInvalid => OriginalValidated,
                OriginalExpired => OriginalValidated,
                ClockRegressed => OriginalValidated,
                Confirmed => Confirmed,
                ConfirmMismatch => NeedsPreview,
                ExecutionDisabled => OriginalValidated,
                RestrictedSimulationAccepted => OriginalValidated,
            }
        }
    }
}

/// Canonical v2 preview result: exact payload bytes, SHA-256 digest and the
/// issued/expiry window. Mode, output format, RPC credentials, request id,
/// observed slots and blockhash are not part of this value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PositionPreview {
    canonical_payload: Vec<u8>,
    digest: ConfirmationDigest,
    nonce: String,
    issued_at: Timestamp,
    expires_at: Timestamp,
}

impl PositionPreview {
    /// Build the canonical payload and digest from a frozen plan, nonce and
    /// fixed 300000 ms window. The expiry must equal `issued_at + 300000`.
    pub fn build(
        plan: &PositionPlan,
        nonce: &str,
        issued_at: Timestamp,
        expires_at: Timestamp,
    ) -> Result<Self, PositionError> {
        if issued_at.as_millis() < 0 {
            return Err(contract_violation());
        }
        let expected_expiry = issued_at
            .as_millis()
            .checked_add(PREVIEW_TTL_MILLIS)
            .ok_or_else(contract_violation)?;
        if expires_at.as_millis() != expected_expiry {
            return Err(PositionError::Write {
                code: WriteErrorCode::ConfirmationExpired,
            });
        }
        let payload = canonical_payload(plan, nonce, issued_at, expires_at)?;
        if payload.is_empty() || payload.len() > MAX_PREVIEW_PAYLOAD_BYTES {
            return Err(contract_violation());
        }
        let digest = digest_from_payload(&payload);
        // Reuse the frozen record constructor to validate nonce, payload size
        // and the fixed TTL rule rather than duplicating shape rules here.
        PreviewRecord::new(
            digest,
            payload.clone(),
            nonce,
            issued_at,
            expires_at,
            Revision::INITIAL,
            PreviewState::Available,
        )
        .map_err(|_| contract_violation())?;
        Ok(Self {
            canonical_payload: payload,
            digest,
            nonce: nonce.to_string(),
            issued_at,
            expires_at,
        })
    }

    pub fn canonical_payload(&self) -> &[u8] {
        &self.canonical_payload
    }

    pub fn digest(&self) -> ConfirmationDigest {
        self.digest
    }

    pub fn nonce(&self) -> &str {
        &self.nonce
    }

    pub fn issued_at(&self) -> Timestamp {
        self.issued_at
    }

    pub fn expires_at(&self) -> Timestamp {
        self.expires_at
    }

    /// Build the persisted `PreviewRecord` for this preview.
    pub fn record(
        &self,
        revision: Revision,
        state: PreviewState,
    ) -> Result<PreviewRecord, PositionError> {
        PreviewRecord::new(
            self.digest,
            self.canonical_payload.clone(),
            self.nonce.clone(),
            self.issued_at,
            self.expires_at,
            revision,
            state,
        )
        .map_err(|_| contract_violation())
    }
}

/// Next task requirement emitted by the decision session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PositionTaskRequirement {
    PlanPosition,
    LoadOriginalPreview {
        digest: ConfirmationDigest,
    },
    CompilePositionPlan,
    SimulatePositionTransaction,
    StorePreview {
        record: PreviewRecord,
    },
    CheckSignerIdentity,
    ClaimPreview {
        digest: ConfirmationDigest,
        expected_revision: Revision,
    },
    PrepareSignRequest,
    PersistFrozenSignature {
        signature: SignatureBytes,
    },
    BroadcastFrozenTransaction,
    CheckSignatureStatus {
        signature: SignatureBytes,
    },
    ResendFrozenTransaction,
}

/// One decision step: either the next task requirement or the unique terminal
/// report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PositionTaskStep {
    NextTask(PositionTaskRequirement),
    Terminal(PositionReport),
}

struct ReportParts {
    status: PositionStatus,
    submitted: Option<bool>,
    signature: Option<SignatureBytes>,
    error: Option<PositionError>,
    next_action: Option<String>,
    warnings: Vec<String>,
    digest: Option<ConfirmationDigest>,
    expires_at: Option<Timestamp>,
    mint_override: Option<MintId>,
}

/// Host-facing v2 position decision session.
#[derive(Debug, Clone)]
pub struct PositionTask {
    request: PositionRequest,
    policy: PositionPolicySession,
    policy_decision: Option<PositionPolicyDecision>,
    policy_error: Option<PositionError>,
    started: bool,
    terminated: bool,
    confirmation: position_confirmation_flow::State,
    execution: position_execution_flow::State,
    plan: Option<PositionPlan>,
    plan_usage: Option<PositionPlanUsage>,
    plan_accepted: bool,
    compiled: bool,
    receipt: Option<SimulationReceipt>,
    preview: Option<PositionPreview>,
    original_record: Option<PreviewRecord>,
    identity_checked: bool,
    signature: Option<SignatureBytes>,
    pre_sign_rebuilds: u32,
    resend_attempts: u32,
    clock: Option<Timestamp>,
    last_error: Option<PositionError>,
    last_failure: Option<PositionFailure>,
    contract_errors: Vec<PositionError>,
}

impl PositionTask {
    /// Admit one parsed request into the decision task. The wallet may still
    /// be unresolved (`None`): policy or wallet resolution failures are
    /// converged by `start` into one early-refusal terminal report without
    /// requesting any chain read. Policy evaluation happens here so the
    /// session state is observable, but a refusal is never returned as a bare
    /// error that would bypass the single terminal report.
    pub fn new(
        request: PositionRequest,
        authority: PositionExecutionAuthority,
    ) -> Result<Self, PositionError> {
        let mut policy = PositionPolicySession::new();
        let mut policy_decision = None;
        let mut policy_error = None;
        match policy.decide(&request, authority) {
            Ok(decision) => policy_decision = Some(decision),
            Err(error) => policy_error = Some(error),
        }
        Ok(Self {
            request,
            policy,
            policy_decision,
            policy_error,
            started: false,
            terminated: false,
            confirmation: position_confirmation_flow::State::Draft,
            execution: position_execution_flow::State::Execute,
            plan: None,
            plan_usage: None,
            plan_accepted: false,
            compiled: false,
            receipt: None,
            preview: None,
            original_record: None,
            identity_checked: false,
            signature: None,
            pre_sign_rebuilds: 0,
            resend_attempts: 0,
            clock: None,
            last_error: None,
            last_failure: None,
            contract_errors: Vec::new(),
        })
    }

    pub fn policy_state(&self) -> position_policy_flow::State {
        self.policy.state()
    }

    pub fn confirmation_state(&self) -> position_confirmation_flow::State {
        self.confirmation
    }

    pub fn execution_state(&self) -> position_execution_flow::State {
        self.execution
    }

    pub fn last_error(&self) -> Option<PositionError> {
        self.last_error
    }

    /// Typed failure (fixed code, stage and retry flag) of the last effect or
    /// terminal outcome. Never reconstructed from display text.
    pub fn last_failure(&self) -> Option<PositionFailure> {
        self.last_failure
    }

    fn set_last_failure(&mut self, failure: PositionFailure) {
        self.last_error = Some(failure.error());
        self.last_failure = Some(failure);
    }

    pub fn contract_errors(&self) -> &[PositionError] {
        &self.contract_errors
    }

    pub fn signature(&self) -> Option<SignatureBytes> {
        self.signature
    }

    /// Usage ceiling of the accepted plan for this round when a plan exists.
    pub fn plan_usage(&self) -> Option<PositionPlanUsage> {
        self.plan_usage
    }

    fn record_contract_error(&mut self) -> PositionError {
        let error = contract_violation();
        self.contract_errors.push(error);
        self.last_error = Some(error);
        error
    }

    fn ensure_active(&mut self) -> Result<(), PositionError> {
        if self.terminated {
            return Err(self.record_contract_error());
        }
        Ok(())
    }

    fn advance_confirmation(
        &mut self,
        event: position_confirmation_flow::Event,
        error: Option<PositionError>,
    ) -> Result<(), PositionError> {
        let Some(next) = self.confirmation.step(event) else {
            return Err(self.record_contract_error());
        };
        if next == self.confirmation {
            return Err(self.record_contract_error());
        }
        self.confirmation = next;
        if error.is_some() {
            self.last_error = error;
        }
        Ok(())
    }

    fn advance_execution(
        &mut self,
        event: position_execution_flow::Event,
        error: Option<PositionError>,
    ) -> Result<(), PositionError> {
        let Some(next) = self.execution.step(event) else {
            return Err(self.record_contract_error());
        };
        if next == self.execution && !valid_execution_self_transition(self.execution, event) {
            return Err(self.record_contract_error());
        }
        self.execution = next;
        if error.is_some() {
            self.last_error = error;
        }
        Ok(())
    }

    fn plan_accounts(plan: &PositionPlan) -> Result<Vec<AccountMetaPlan>, PositionError> {
        let mut order: Vec<AccountId> = Vec::new();
        let mut privileges: BTreeMap<AccountId, (bool, bool)> = BTreeMap::new();
        for instruction in plan.instructions() {
            for account in instruction.accounts() {
                let entry = privileges
                    .entry(account.address().clone())
                    .or_insert_with(|| {
                        order.push(account.address().clone());
                        (false, false)
                    });
                entry.0 |= account.is_signer();
                entry.1 |= account.is_writable();
            }
        }
        let mut accounts = Vec::with_capacity(order.len());
        for address in order {
            let (signer, writable) = privileges.get(&address).copied().unwrap_or((false, false));
            accounts.push(
                AccountMetaPlan::new(address, signer, writable)
                    .map_err(|_| contract_violation())?,
            );
        }
        Ok(accounts)
    }

    fn build_report(&self, parts: ReportParts) -> Result<PositionReport, PositionError> {
        let wallet = self
            .request
            .wallet()
            .cloned()
            .ok_or_else(contract_violation)?;
        let plan = self.plan.as_ref();
        let action = self.request.action();
        let market = self.request.market().clone();
        let reserve = self.request.reserve().clone();
        let obligation = plan
            .and_then(|plan| plan.obligation().cloned())
            .or_else(|| self.request.obligation().cloned());
        let mint = plan
            .map(|plan| plan.liquidity_mint().clone())
            .or(parts.mint_override)
            .ok_or_else(contract_violation)?;
        let accounts = match plan {
            Some(plan) => Self::plan_accounts(plan)?,
            None => Vec::new(),
        };
        let quote = plan.map(|plan| plan.quote().clone());
        let fees = plan.map(|plan| plan.quote().fees());
        let rent = plan.map(|plan| plan.rent().to_vec()).unwrap_or_default();
        let risk = plan.map(|plan| plan.risk().clone());
        let simulation = self.receipt.clone();
        let policy_version = plan
            .map(|plan| plan.policy().policy_version())
            .unwrap_or(PolicyVersion(POSITION_POLICY_VERSION));

        let mut missing_reasons = Vec::new();
        let mut push_reason = |field: &str, reason: &str| -> Result<(), PositionError> {
            missing_reasons
                .push(PositionFieldReason::new(field, reason).map_err(|_| contract_violation())?);
            Ok(())
        };
        if parts.signature.is_none() {
            push_reason("signature", "no signature in this outcome")?;
        }
        if parts.error.is_none() {
            push_reason("error", "no error in this outcome")?;
        }
        if quote.is_none() {
            push_reason("quote", "plan is not available yet")?;
        }
        if simulation.is_none() {
            push_reason("simulation", "no simulation receipt")?;
        }
        if parts.digest.is_none() {
            push_reason("confirmationDigest", "no stored preview digest")?;
        }
        if parts.expires_at.is_none() {
            push_reason("expiresAt", "no preview expiry")?;
        }
        if parts.next_action.is_none() {
            push_reason("nextAction", "no executable next action in this outcome")?;
        }

        PositionReport::new(
            policy_version,
            self.request.mode(),
            parts.status,
            parts.submitted,
            parts.signature,
            wallet.clone(),
            wallet,
            market,
            obligation,
            action,
            reserve,
            mint,
            accounts,
            quote,
            fees,
            rent,
            risk,
            simulation,
            parts.warnings,
            parts.digest,
            parts.expires_at,
            parts.error,
            parts.next_action,
            missing_reasons,
        )
        .map_err(|_| contract_violation())
    }

    fn finish(&mut self, parts: ReportParts) -> Result<PositionTaskStep, PositionError> {
        if self.terminated {
            return Err(self.record_contract_error());
        }
        if let Some(error) = parts.error {
            self.set_last_failure(PositionFailure::new(error));
        }
        let report = self.build_report(parts)?;
        self.terminated = true;
        Ok(PositionTaskStep::Terminal(report))
    }

    fn early_refusal_reasons(&self) -> Result<Vec<PositionFieldReason>, PositionError> {
        let mut reasons = Vec::new();
        let mut push = |field: &str, reason: &str| -> Result<(), PositionError> {
            reasons
                .push(PositionFieldReason::new(field, reason).map_err(|_| contract_violation())?);
            Ok(())
        };
        if self.request.wallet().is_none() {
            push("wallet", "wallet was not resolved")?;
            push("expectedSigner", "expected signer was not resolved")?;
        }
        if self.request.obligation().is_none() {
            push("obligation", "no obligation selected before planning")?;
        }
        push("mint", "mint is not available before planning")?;
        for (field, reason) in [
            ("accounts", "no plan accounts before planning"),
            ("quote", "refused before planning"),
            ("fees", "refused before planning"),
            ("rent", "refused before planning"),
            ("risk", "refused before planning"),
            ("simulation", "refused before simulation"),
            ("signature", "refused before signing"),
            ("confirmationDigest", "refused before preview"),
            ("expiresAt", "refused before preview"),
        ] {
            push(field, reason)?;
        }
        Ok(reasons)
    }

    /// Seal one early refusal before any plan exists. The report keeps the
    /// parsed command identity, leaves wallet/mint/plan fields null and gives
    /// every null field a unique reason.
    fn finish_early(
        &mut self,
        error: PositionError,
        warnings: Vec<String>,
    ) -> Result<PositionTaskStep, PositionError> {
        if self.terminated || self.plan.is_some() {
            return Err(self.record_contract_error());
        }
        let reasons = self.early_refusal_reasons()?;
        let report = PositionReport::early_refusal(
            PolicyVersion(POSITION_POLICY_VERSION),
            self.request.action().command(),
            self.request.mode(),
            self.request.wallet().cloned(),
            self.request.wallet().cloned(),
            Some(self.request.market().clone()),
            self.request.obligation().cloned(),
            Some(self.request.action()),
            Some(self.request.reserve().clone()),
            None,
            warnings,
            error,
            Some(error.next_action().to_string()),
            reasons,
        )
        .map_err(|_| contract_violation())?;
        self.set_last_failure(PositionFailure::new(error));
        self.terminated = true;
        Ok(PositionTaskStep::Terminal(report))
    }

    fn finish_failure(
        &mut self,
        status: PositionStatus,
        error: PositionError,
        warnings: Vec<String>,
        mint_override: Option<MintId>,
    ) -> Result<PositionTaskStep, PositionError> {
        self.finish(ReportParts {
            status,
            submitted: Some(false),
            signature: None,
            error: Some(error),
            next_action: Some(error.next_action().to_string()),
            warnings,
            digest: None,
            expires_at: None,
            mint_override,
        })
    }

    /// Start the task and emit the first requirement. Policy and wallet
    /// refusals seal one early terminal report without requesting any chain
    /// read. Authorized execute requests load the original preview first;
    /// simulate requests and replanning ask for a plan.
    pub fn start(&mut self) -> Result<PositionTaskStep, PositionError> {
        self.ensure_active()?;
        if self.started {
            return Err(self.record_contract_error());
        }
        self.started = true;
        if let Some(error) = self.policy_error {
            self.advance_confirmation(
                position_confirmation_flow::Event::PolicyRefused,
                Some(error),
            )?;
            return self.finish_early(error, Vec::new());
        }
        if self.request.wallet().is_none() {
            let error = PositionError::UnsupportedConfiguration;
            self.advance_confirmation(
                position_confirmation_flow::Event::PolicyRefused,
                Some(error),
            )?;
            return self.finish_early(error, Vec::new());
        }
        self.advance_confirmation(position_confirmation_flow::Event::PolicyPermitted, None)?;
        match self.policy_decision {
            Some(PositionPolicyDecision::Simulate) => Ok(PositionTaskStep::NextTask(
                PositionTaskRequirement::PlanPosition,
            )),
            Some(PositionPolicyDecision::Execute(digest)) => {
                self.advance_execution(position_execution_flow::Event::StartOriginalLoad, None)?;
                Ok(PositionTaskStep::NextTask(
                    PositionTaskRequirement::LoadOriginalPreview { digest },
                ))
            }
            None => Err(self.record_contract_error()),
        }
    }

    /// Transitional compatibility entry for the old non-Scope bare-plan flow.
    /// It is equivalent to supplying an explicit `ExecuteAllowed` ceiling; T35
    /// removes the formal Host bare-plan call path. New callers must use
    /// [`PositionTask::plan_planned`] with the checked usage ceiling.
    pub fn plan_ready(&mut self, plan: PositionPlan) -> Result<PositionTaskStep, PositionError> {
        self.accept_plan(
            plan,
            PositionPlanUsage::ExecuteAllowed,
            None,
            None,
            None,
            None,
        )
    }

    /// Single checked plan entry: accept the frozen plan together with its
    /// per-round usage ceiling. Any Scope role carries `SimulationOnly` and can
    /// never reach an execution effect; execute replanning under that ceiling
    /// converges early to `ExecutionDisabled`.
    pub fn plan_planned(
        &mut self,
        planned: PlannedPosition,
    ) -> Result<PositionTaskStep, PositionError> {
        self.accept_plan(
            planned.plan().clone(),
            planned.usage(),
            planned.deposit_facts(),
            planned.withdraw_facts(),
            planned.repay_facts(),
            planned.borrow_facts(),
        )
    }

    /// Insert a terminal report for a SimulationOnly deposit. Other operations
    /// remain unchanged.
    pub fn plan_planned_result(
        &mut self,
        result: PositionTaskResult<PlannedPosition>,
    ) -> Result<PositionTaskStep, PositionError> {
        match result {
            PositionTaskResult::Completed(planned) => self.plan_planned(planned),
            PositionTaskResult::Failed(failure) => self.plan_failed(failure),
        }
    }

    fn plan_action_admission(
        &self,
        deposit_facts: Option<&uniclaviger_data::position::DepositCollateralFacts>,
        withdraw_facts: Option<&uniclaviger_data::position::WithdrawCollateralFacts>,
        repay_facts: Option<&uniclaviger_data::position::RepayFacts>,
        borrow_facts: Option<&uniclaviger_data::position::BorrowFacts>,
    ) -> Result<(), PositionError> {
        match self.request.action() {
            PositionAction::Deposit(_) => {
                let Some(facts) = deposit_facts else {
                    return Err(contract_violation());
                };
                let mut session = DepositCollateralSession::new();
                let outcome =
                    session.advance(DepositCollateralInput::Start(DepositCollateralStart {
                        request: self.request.clone(),
                        facts: *facts,
                    }));
                match outcome {
                    DepositCollateralOutcome::DepositIntent(_) => Ok(()),
                    other => Err(other.error().unwrap_or_else(contract_violation)),
                }
            }
            PositionAction::Withdraw(_) => {
                let Some(facts) = withdraw_facts else {
                    return Err(contract_violation());
                };
                let mut session = WithdrawCollateralSession::new();
                let outcome =
                    session.advance(WithdrawCollateralInput::Start(WithdrawCollateralStart {
                        request: self.request.clone(),
                        facts: *facts,
                    }));
                match outcome {
                    WithdrawCollateralOutcome::WithdrawalIntent(_) => Ok(()),
                    other => Err(other.error().unwrap_or_else(contract_violation)),
                }
            }
            PositionAction::Repay(_) => {
                let Some(facts) = repay_facts else {
                    return Err(contract_violation());
                };
                let mut session = RepaySession::new();
                let outcome = session.advance(RepayInput::Start(RepayStart {
                    request: self.request.clone(),
                    facts: *facts,
                }));
                match outcome {
                    RepayOutcome::RepaymentIntent(_) => Ok(()),
                    other => Err(other.error().unwrap_or_else(contract_violation)),
                }
            }
            PositionAction::Borrow(_) => {
                let Some(facts) = borrow_facts else {
                    return Err(contract_violation());
                };
                let mut session = BorrowSession::new();
                let outcome = session.advance(BorrowInput::Start(BorrowStart {
                    request: self.request.clone(),
                    facts: *facts,
                }));
                match outcome {
                    BorrowOutcome::BorrowIntent(_) => Ok(()),
                    other => Err(other.error().unwrap_or_else(contract_violation)),
                }
            }
        }
    }

    fn validate_plan_with_admission(
        &self,
        plan: &PositionPlan,
        deposit_facts: Option<&uniclaviger_data::position::DepositCollateralFacts>,
        withdraw_facts: Option<&uniclaviger_data::position::WithdrawCollateralFacts>,
        repay_facts: Option<&uniclaviger_data::position::RepayFacts>,
        borrow_facts: Option<&uniclaviger_data::position::BorrowFacts>,
    ) -> Result<(), PositionError> {
        self.plan_action_admission(deposit_facts, withdraw_facts, repay_facts, borrow_facts)?;
        validate_plan(&self.request, plan)
    }

    fn accept_plan(
        &mut self,
        plan: PositionPlan,
        usage: PositionPlanUsage,
        deposit_facts: Option<&uniclaviger_data::position::DepositCollateralFacts>,
        withdraw_facts: Option<&uniclaviger_data::position::WithdrawCollateralFacts>,
        repay_facts: Option<&uniclaviger_data::position::RepayFacts>,
        borrow_facts: Option<&uniclaviger_data::position::BorrowFacts>,
    ) -> Result<PositionTaskStep, PositionError> {
        self.ensure_active()?;
        if !self.started || self.plan_accepted || self.plan.is_some() {
            return Err(self.record_contract_error());
        }
        match self.policy_decision {
            Some(PositionPolicyDecision::Simulate) => {
                if self.confirmation != position_confirmation_flow::State::Permitted {
                    return Err(self.record_contract_error());
                }
                if let Err(error) = self.validate_plan_with_admission(
                    &plan,
                    deposit_facts,
                    withdraw_facts,
                    repay_facts,
                    borrow_facts,
                ) {
                    self.plan = Some(plan);
                    self.plan_usage = Some(usage);
                    self.advance_confirmation(
                        position_confirmation_flow::Event::PolicyRefused,
                        Some(error),
                    )?;
                    return self.finish_failure(PositionStatus::Refused, error, Vec::new(), None);
                }
                self.plan = Some(plan);
                self.plan_usage = Some(usage);
                self.plan_accepted = true;
                Ok(PositionTaskStep::NextTask(
                    PositionTaskRequirement::CompilePositionPlan,
                ))
            }
            Some(PositionPolicyDecision::Execute(_)) => {
                if self.execution != position_execution_flow::State::Replan
                    || self.confirmation != position_confirmation_flow::State::OriginalValidated
                {
                    return Err(self.record_contract_error());
                }
                if let Err(error) = self.validate_plan_with_admission(
                    &plan,
                    deposit_facts,
                    withdraw_facts,
                    repay_facts,
                    borrow_facts,
                ) {
                    self.plan = Some(plan);
                    self.plan_usage = Some(usage);
                    self.advance_execution(
                        position_execution_flow::Event::PlanRejected,
                        Some(error),
                    )?;
                    self.advance_confirmation(
                        position_confirmation_flow::Event::PolicyRefused,
                        Some(error),
                    )?;
                    return self.finish_failure(PositionStatus::Refused, error, Vec::new(), None);
                }
                if usage == PositionPlanUsage::SimulationOnly {
                    let error = PositionError::ExecutionDisabled;
                    self.plan = Some(plan);
                    self.plan_usage = Some(usage);
                    self.advance_execution(
                        position_execution_flow::Event::PlanRejected,
                        Some(error),
                    )?;
                    self.advance_confirmation(
                        position_confirmation_flow::Event::PolicyRefused,
                        Some(error),
                    )?;
                    return self.finish_failure(PositionStatus::Refused, error, Vec::new(), None);
                }
                self.plan = Some(plan);
                self.plan_usage = Some(usage);
                self.plan_accepted = true;
                self.advance_execution(position_execution_flow::Event::Replanned, None)?;
                Ok(PositionTaskStep::NextTask(
                    PositionTaskRequirement::CompilePositionPlan,
                ))
            }
            None => Err(self.record_contract_error()),
        }
    }

    /// Apply the typed compatibility planner result directly. `Failed` carries
    /// a fixed code and stage and converges into one early refusal without any
    /// plan.
    pub fn plan_result(
        &mut self,
        result: PositionTaskResult<PositionPlan>,
    ) -> Result<PositionTaskStep, PositionError> {
        match result {
            PositionTaskResult::Completed(plan) => self.plan_ready(plan),
            PositionTaskResult::Failed(failure) => self.plan_failed(failure),
        }
    }

    fn is_plan_phase(&self) -> bool {
        match self.policy_decision {
            Some(PositionPolicyDecision::Simulate) => {
                self.confirmation == position_confirmation_flow::State::Permitted
            }
            Some(PositionPolicyDecision::Execute(_)) => {
                self.execution == position_execution_flow::State::Replan
                    && self.confirmation == position_confirmation_flow::State::OriginalValidated
            }
            None => false,
        }
    }

    fn refuse_before_plan(
        &mut self,
        failure: PositionFailure,
    ) -> Result<PositionTaskStep, PositionError> {
        self.ensure_active()?;
        if !self.started
            || !self.is_plan_phase()
            || self.plan.is_some()
            || self.plan_accepted
            || self.compiled
        {
            return Err(self.record_contract_error());
        }
        let error = failure.error();
        self.set_last_failure(failure);
        if self.request.mode().is_execute() {
            self.advance_execution(position_execution_flow::Event::PlanRejected, Some(error))?;
            self.advance_confirmation(
                position_confirmation_flow::Event::PolicyRefused,
                Some(error),
            )?;
        } else {
            self.advance_confirmation(
                position_confirmation_flow::Event::PolicyRefused,
                Some(error),
            )?;
        }
        self.finish_early(error, Vec::new())
    }

    /// Typed snapshot/read failure before a plan exists: seal one early
    /// refusal and emit no chain read or later effect.
    pub fn read_failed(
        &mut self,
        failure: PositionFailure,
    ) -> Result<PositionTaskStep, PositionError> {
        self.refuse_before_plan(failure)
    }

    /// Typed planner failure before a plan exists: seal one early refusal.
    pub fn plan_failed(
        &mut self,
        failure: PositionFailure,
    ) -> Result<PositionTaskStep, PositionError> {
        self.refuse_before_plan(failure)
    }

    fn refuse_after_plan(
        &mut self,
        failure: PositionFailure,
        require_compiled: bool,
    ) -> Result<PositionTaskStep, PositionError> {
        self.ensure_active()?;
        if !self.started
            || !self.plan_accepted
            || self.receipt.is_some()
            || (require_compiled && !self.compiled)
            || (!require_compiled && self.compiled)
        {
            return Err(self.record_contract_error());
        }
        let error = failure.error();
        self.set_last_failure(failure);
        match self.policy_decision {
            Some(PositionPolicyDecision::Simulate)
                if self.confirmation == position_confirmation_flow::State::Permitted =>
            {
                self.advance_confirmation(
                    position_confirmation_flow::Event::PolicyRefused,
                    Some(error),
                )?;
            }
            Some(PositionPolicyDecision::Execute(_))
                if self.execution == position_execution_flow::State::Resimulate
                    && self.confirmation
                        == position_confirmation_flow::State::OriginalValidated =>
            {
                self.advance_execution(position_execution_flow::Event::PlanRejected, Some(error))?;
                self.advance_confirmation(
                    position_confirmation_flow::Event::PolicyRefused,
                    Some(error),
                )?;
            }
            _ => return Err(self.record_contract_error()),
        }
        self.finish_failure(PositionStatus::Refused, error, Vec::new(), None)
    }

    /// Typed compile failure before simulation: plan identity is kept and the
    /// terminal status is `refused`.
    pub fn compile_failed(
        &mut self,
        failure: PositionFailure,
    ) -> Result<PositionTaskStep, PositionError> {
        self.refuse_after_plan(failure, false)
    }

    /// Typed replacement for `compiled`: accept the compiled execution answer
    /// or converge a typed failure to one refused terminal.
    pub fn compiled_result(
        &mut self,
        result: PositionTaskResult<PositionExecution>,
    ) -> Result<PositionTaskStep, PositionError> {
        match result {
            PositionTaskResult::Completed(_) => self.compiled(),
            PositionTaskResult::Failed(failure) => self.compile_failed(failure),
        }
    }

    /// Typed pre-simulation failure (fee quote or rent quote). Plan already
    /// exists so the terminal report keeps its identity but maps to `refused`.
    pub fn pre_simulation_failed(
        &mut self,
        failure: PositionFailure,
    ) -> Result<PositionTaskStep, PositionError> {
        self.refuse_after_plan(failure, true)
    }

    /// Acknowledge that the plan compiled successfully; the next requirement
    /// is the exact-message simulation task.
    pub fn compiled(&mut self) -> Result<PositionTaskStep, PositionError> {
        self.ensure_active()?;
        if !self.plan_accepted || self.compiled || self.receipt.is_some() {
            return Err(self.record_contract_error());
        }
        self.compiled = true;
        Ok(PositionTaskStep::NextTask(
            PositionTaskRequirement::SimulatePositionTransaction,
        ))
    }

    fn validate_receipt(
        &self,
        plan: &PositionPlan,
        receipt: &SimulationReceipt,
    ) -> Result<(), PositionError> {
        if receipt.message().len() > plan.policy().max_transaction_bytes() as usize {
            return Err(PositionError::Write {
                code: WriteErrorCode::TransactionTooLarge,
            });
        }
        if sha256_message(receipt.message().bytes()) != receipt.message_digest().bytes() {
            return Err(PositionError::Write {
                code: WriteErrorCode::SimulationFailed,
            });
        }
        match receipt.outcome() {
            SimulationOutcome::Passed { .. } => Ok(()),
            SimulationOutcome::Failed { error, .. } => Err(PositionError::Write { code: *error }),
        }
    }

    /// Feed the simulation receipt for a simulate request along with the
    /// Host-issued nonce and issue timestamp. Builds the canonical preview and
    /// asks the Host to persist it before producing the final simulated report.
    pub fn simulation_ready(
        &mut self,
        receipt: SimulationReceipt,
        nonce: &str,
        issued_at: Timestamp,
    ) -> Result<PositionTaskStep, PositionError> {
        self.ensure_active()?;
        if self.request.mode().is_execute()
            || self.confirmation != position_confirmation_flow::State::Permitted
            || !self.plan_accepted
            || !self.compiled
            || self.receipt.is_some()
        {
            return Err(self.record_contract_error());
        }
        let Some(plan) = self.plan.clone() else {
            return Err(self.record_contract_error());
        };
        if let Err(error) = self.validate_receipt(&plan, &receipt) {
            self.receipt = Some(receipt);
            self.advance_confirmation(
                position_confirmation_flow::Event::SimulationRejected,
                Some(error),
            )?;
            return self.finish_failure(PositionStatus::SimulationFailed, error, Vec::new(), None);
        }
        if self.plan_usage == Some(PositionPlanUsage::SimulationOnly) {
            self.receipt = Some(receipt);
            self.clock = Some(issued_at);
            self.advance_confirmation(
                position_confirmation_flow::Event::RestrictedSimulationAccepted,
                None,
            )?;
            let warnings = self.restricted_plan_warnings();
            return self.finish(ReportParts {
                status: PositionStatus::Simulated,
                submitted: Some(false),
                signature: None,
                error: None,
                next_action: None,
                warnings,
                digest: None,
                expires_at: None,
                mint_override: None,
            });
        }
        let expires_at = issued_at
            .as_millis()
            .checked_add(PREVIEW_TTL_MILLIS)
            .map(Timestamp::from_millis)
            .ok_or_else(contract_violation)?;
        let preview = match PositionPreview::build(&plan, nonce, issued_at, expires_at) {
            Ok(preview) => preview,
            Err(error) => {
                self.receipt = Some(receipt);
                self.advance_confirmation(
                    position_confirmation_flow::Event::SimulationRejected,
                    Some(error),
                )?;
                return self.finish_failure(
                    PositionStatus::SimulationFailed,
                    error,
                    Vec::new(),
                    None,
                );
            }
        };
        let record = match preview.record(Revision::INITIAL, PreviewState::Available) {
            Ok(record) => record,
            Err(error) => {
                self.receipt = Some(receipt);
                self.advance_confirmation(
                    position_confirmation_flow::Event::SimulationRejected,
                    Some(error),
                )?;
                return self.finish_failure(
                    PositionStatus::SimulationFailed,
                    error,
                    Vec::new(),
                    None,
                );
            }
        };
        self.receipt = Some(receipt);
        self.preview = Some(preview);
        self.advance_confirmation(position_confirmation_flow::Event::SimulationAccepted, None)?;
        Ok(PositionTaskStep::NextTask(
            PositionTaskRequirement::StorePreview { record },
        ))
    }

    /// Apply the typed K-verified simulation task answer for a simulate
    /// request. The completed receipt is reused as-is; a typed failure maps
    /// directly to `simulation_failed` without text parsing.
    pub fn simulation_result(
        &mut self,
        result: PositionTaskResult<SimulationReceipt>,
        nonce: &str,
        issued_at: Timestamp,
    ) -> Result<PositionTaskStep, PositionError> {
        match result {
            PositionTaskResult::Completed(receipt) => {
                self.simulation_ready(receipt, nonce, issued_at)
            }
            PositionTaskResult::Failed(failure) => self.simulation_failed(failure),
        }
    }

    /// Typed simulation task failure after a plan was compiled: unique
    /// `simulation_failed` terminal with no preview or signing effects.
    pub fn simulation_failed(
        &mut self,
        failure: PositionFailure,
    ) -> Result<PositionTaskStep, PositionError> {
        self.ensure_active()?;
        if self.receipt.is_some() {
            return Err(self.record_contract_error());
        }
        let error = failure.error();
        self.set_last_failure(failure);
        match self.policy_decision {
            Some(PositionPolicyDecision::Simulate)
                if self.confirmation == position_confirmation_flow::State::Permitted
                    && self.plan_accepted
                    && self.compiled =>
            {
                self.advance_confirmation(
                    position_confirmation_flow::Event::SimulationRejected,
                    Some(error),
                )?;
            }
            Some(PositionPolicyDecision::Execute(_))
                if self.execution == position_execution_flow::State::Resimulate
                    && self.confirmation
                        == position_confirmation_flow::State::OriginalValidated
                    && self.plan_accepted
                    && self.compiled =>
            {
                self.advance_execution(
                    position_execution_flow::Event::SimulationRejected,
                    Some(error),
                )?;
                self.advance_confirmation(
                    position_confirmation_flow::Event::SimulationRejected,
                    Some(error),
                )?;
            }
            _ => return Err(self.record_contract_error()),
        }
        self.finish_failure(PositionStatus::SimulationFailed, error, Vec::new(), None)
    }

    /// Preview persistence succeeded: report the simulated outcome with its
    /// digest and expiry.
    pub fn preview_stored(&mut self, now: Timestamp) -> Result<PositionTaskStep, PositionError> {
        self.ensure_active()?;
        if self.confirmation != position_confirmation_flow::State::PreviewReady
            || self.plan_usage == Some(PositionPlanUsage::SimulationOnly)
        {
            return Err(self.record_contract_error());
        }
        let Some(preview) = self.preview.clone() else {
            return Err(self.record_contract_error());
        };
        self.clock = Some(now);
        self.advance_confirmation(position_confirmation_flow::Event::PreviewStored, None)?;
        self.advance_confirmation(position_confirmation_flow::Event::SimulateFinished, None)?;
        let warnings = self.plan_warnings();
        self.finish(ReportParts {
            status: PositionStatus::Simulated,
            submitted: Some(false),
            signature: None,
            error: None,
            next_action: Some("Confirm with the digest to execute the simulated plan.".to_string()),
            warnings,
            digest: Some(preview.digest()),
            expires_at: Some(preview.expires_at()),
            mint_override: None,
        })
    }

    /// Preview persistence failed: still return the simulated outcome with a
    /// `PreviewUnavailable` warning and no usable digest.
    pub fn preview_unavailable(
        &mut self,
        now: Timestamp,
    ) -> Result<PositionTaskStep, PositionError> {
        self.ensure_active()?;
        if self.confirmation != position_confirmation_flow::State::PreviewReady
            || self.plan_usage == Some(PositionPlanUsage::SimulationOnly)
        {
            return Err(self.record_contract_error());
        }
        self.clock = Some(now);
        let failure = PositionFailure::new(PositionError::PreviewUnavailable);
        self.set_last_failure(failure);
        self.advance_confirmation(
            position_confirmation_flow::Event::PreviewStoreUnavailable,
            Some(failure.error()),
        )?;
        let mut warnings = self.plan_warnings();
        warnings.push("PreviewUnavailable".to_string());
        self.finish(ReportParts {
            status: PositionStatus::Simulated,
            submitted: Some(false),
            signature: None,
            error: None,
            next_action: Some(
                "Repair local preview storage and rerun the simulation before executing."
                    .to_string(),
            ),
            warnings,
            digest: None,
            expires_at: None,
            mint_override: None,
        })
    }

    fn plan_warnings(&self) -> Vec<String> {
        let mut warnings = vec!["PreviewExpiresIn300Seconds".to_string()];
        if let Some(plan) = &self.plan {
            if matches!(
                plan.obligation_resolution(),
                uniclaviger_data::write::ObligationResolution::CreateNew { .. }
            ) {
                warnings.push("ObligationWillBeCreated".to_string());
            }
            if matches!(
                plan.quote(),
                PositionQuote::Withdraw(quote) if quote.closes_obligation()
            ) {
                warnings.push("ObligationWillClose".to_string());
            }
        }
        warnings
    }

    fn restricted_plan_warnings(&self) -> Vec<String> {
        let mut warnings = vec!["SimulationOnly".to_string()];
        if let Some(plan) = &self.plan {
            if matches!(
                plan.obligation_resolution(),
                uniclaviger_data::write::ObligationResolution::CreateNew { .. }
            ) {
                warnings.push("ObligationWillBeCreated".to_string());
            }
            if matches!(
                plan.quote(),
                PositionQuote::Withdraw(quote) if quote.closes_obligation()
            ) {
                warnings.push("ObligationWillClose".to_string());
            }
        }
        warnings
    }

    fn original_record_error(
        &self,
        record: &PreviewRecord,
        now: Timestamp,
    ) -> Option<(PositionError, position_confirmation_flow::Event)> {
        if !matches!(record.state(), PreviewState::Available) {
            return Some((
                PositionError::PreviewConsumed,
                position_confirmation_flow::Event::OriginalInvalid,
            ));
        }
        let expected_digest = self.request.mode().confirmation_digest();
        if expected_digest != Some(record.digest()) {
            return Some((
                PositionError::Write {
                    code: WriteErrorCode::ConfirmationDigestMismatch,
                },
                position_confirmation_flow::Event::OriginalInvalid,
            ));
        }
        if sha256_message(record.canonical_payload()) != record.digest().bytes() {
            return Some((
                PositionError::Write {
                    code: WriteErrorCode::ConfirmationDigestMismatch,
                },
                position_confirmation_flow::Event::OriginalInvalid,
            ));
        }
        if record.issued_at().as_millis() < 0 {
            return Some((
                PositionError::PreviewUnavailable,
                position_confirmation_flow::Event::OriginalInvalid,
            ));
        }
        let expected_expiry = record
            .issued_at()
            .as_millis()
            .checked_add(PREVIEW_TTL_MILLIS);
        if expected_expiry != Some(record.expires_at().as_millis()) {
            return Some((
                PositionError::Write {
                    code: WriteErrorCode::ConfirmationExpired,
                },
                position_confirmation_flow::Event::OriginalExpired,
            ));
        }
        if now.as_millis() < record.issued_at().as_millis() {
            return Some((
                PositionError::Write {
                    code: WriteErrorCode::ConfirmationExpired,
                },
                position_confirmation_flow::Event::ClockRegressed,
            ));
        }
        if now.as_millis() >= record.expires_at().as_millis() {
            return Some((
                PositionError::Write {
                    code: WriteErrorCode::ConfirmationExpired,
                },
                position_confirmation_flow::Event::OriginalExpired,
            ));
        }
        if extract_liquidity_mint(record.canonical_payload()).is_none() {
            return Some((
                PositionError::PreviewUnavailable,
                position_confirmation_flow::Event::OriginalInvalid,
            ));
        }
        None
    }

    /// Load the original preview record for an execute request and validate
    /// its state, digest, payload bytes and inclusive/exclusive TTL window.
    pub fn load_original(
        &mut self,
        record: PreviewRecord,
        now: Timestamp,
    ) -> Result<PositionTaskStep, PositionError> {
        self.ensure_active()?;
        if !self.request.mode().is_execute()
            || self.execution != position_execution_flow::State::LoadOriginal
            || self.confirmation != position_confirmation_flow::State::Permitted
        {
            return Err(self.record_contract_error());
        }
        self.clock = Some(now);
        self.advance_confirmation(position_confirmation_flow::Event::OriginalPresented, None)?;
        self.advance_execution(position_execution_flow::Event::OriginalLoaded, None)?;
        let mint = extract_liquidity_mint(record.canonical_payload());
        if let Some((error, confirmation_event)) = self.original_record_error(&record, now) {
            self.advance_execution(
                position_execution_flow::Event::OriginalRejected,
                Some(error),
            )?;
            self.advance_confirmation(confirmation_event, Some(error))?;
            return match mint {
                Some(mint) => {
                    self.finish_failure(PositionStatus::NeedsPreview, error, Vec::new(), Some(mint))
                }
                // A damaged preview without an extractable mint cannot carry a
                // fabricated plan identity; seal the unique early refusal with
                // null wallet/mint reasons and no PlanPosition request.
                None => self.finish_early(error, Vec::new()),
            };
        }
        self.original_record = Some(record.clone());
        self.advance_execution(position_execution_flow::Event::OriginalValid, None)?;
        self.advance_confirmation(position_confirmation_flow::Event::OriginalValid, None)?;
        Ok(PositionTaskStep::NextTask(
            PositionTaskRequirement::PlanPosition,
        ))
    }

    /// Apply the typed original-preview load answer. A failed load (missing,
    /// damaged or unreadable record) converges to one early terminal without
    /// any plan, mint or chain read.
    pub fn load_original_result(
        &mut self,
        result: PositionTaskResult<PreviewRecord>,
        now: Timestamp,
    ) -> Result<PositionTaskStep, PositionError> {
        match result {
            PositionTaskResult::Completed(record) => self.load_original(record, now),
            PositionTaskResult::Failed(failure) => self.load_original_failed(now, failure),
        }
    }

    pub fn load_original_failed(
        &mut self,
        now: Timestamp,
        failure: PositionFailure,
    ) -> Result<PositionTaskStep, PositionError> {
        self.ensure_active()?;
        if !self.request.mode().is_execute()
            || self.execution != position_execution_flow::State::LoadOriginal
            || self.confirmation != position_confirmation_flow::State::Permitted
        {
            return Err(self.record_contract_error());
        }
        self.clock = Some(now);
        let error = failure.error();
        self.set_last_failure(failure);
        self.advance_confirmation(position_confirmation_flow::Event::OriginalPresented, None)?;
        self.advance_execution(position_execution_flow::Event::OriginalLoaded, None)?;
        self.advance_execution(
            position_execution_flow::Event::OriginalRejected,
            Some(error),
        )?;
        self.advance_confirmation(
            position_confirmation_flow::Event::OriginalInvalid,
            Some(error),
        )?;
        self.finish_early(error, Vec::new())
    }

    /// Feed the replanned plan's fresh simulation receipt. The canonical
    /// payload must equal the original bytes byte-for-byte, keep the original
    /// nonce and TTL (never reset), stay within all limits and still be inside
    /// the original window.
    pub fn resimulation_ready(
        &mut self,
        receipt: SimulationReceipt,
        now: Timestamp,
    ) -> Result<PositionTaskStep, PositionError> {
        self.ensure_active()?;
        if !self.request.mode().is_execute()
            || self.execution != position_execution_flow::State::Resimulate
            || self.confirmation != position_confirmation_flow::State::OriginalValidated
            || !self.plan_accepted
            || !self.compiled
            || self.receipt.is_some()
            || self.plan_usage != Some(PositionPlanUsage::ExecuteAllowed)
        {
            return Err(self.record_contract_error());
        }
        let Some(plan) = self.plan.clone() else {
            return Err(self.record_contract_error());
        };
        let Some(record) = self.original_record.clone() else {
            return Err(self.record_contract_error());
        };
        self.clock = Some(now);
        self.receipt = Some(receipt.clone());

        if let Err(error) = validate_plan(&self.request, &plan) {
            self.advance_execution(position_execution_flow::Event::PlanRejected, Some(error))?;
            self.advance_confirmation(
                position_confirmation_flow::Event::PolicyRefused,
                Some(error),
            )?;
            return self.finish_failure(PositionStatus::Refused, error, Vec::new(), None);
        }
        if let Err(error) = self.validate_receipt(&plan, &receipt) {
            self.advance_execution(
                position_execution_flow::Event::SimulationRejected,
                Some(error),
            )?;
            self.advance_confirmation(
                position_confirmation_flow::Event::SimulationRejected,
                Some(error),
            )?;
            return self.finish_failure(PositionStatus::SimulationFailed, error, Vec::new(), None);
        }
        let expected_expiry = record
            .issued_at()
            .as_millis()
            .checked_add(PREVIEW_TTL_MILLIS);
        if expected_expiry != Some(record.expires_at().as_millis())
            || now.as_millis() < record.issued_at().as_millis()
            || now.as_millis() >= record.expires_at().as_millis()
        {
            let error = PositionError::Write {
                code: WriteErrorCode::ConfirmationExpired,
            };
            self.last_error = Some(error);
            self.advance_execution(position_execution_flow::Event::LimitsRejected, Some(error))?;
            self.advance_confirmation(
                position_confirmation_flow::Event::ConfirmMismatch,
                Some(error),
            )?;
            return self.finish(ReportParts {
                status: PositionStatus::NeedsPreview,
                submitted: Some(false),
                signature: None,
                error: Some(error),
                next_action: Some(error.next_action().to_string()),
                warnings: Vec::new(),
                digest: None,
                expires_at: None,
                mint_override: None,
            });
        }
        let rebuilt = match canonical_payload(
            &plan,
            record.nonce(),
            record.issued_at(),
            record.expires_at(),
        ) {
            Ok(payload) => payload,
            Err(error) => {
                self.last_error = Some(error);
                self.advance_execution(
                    position_execution_flow::Event::LimitsRejected,
                    Some(error),
                )?;
                self.advance_confirmation(
                    position_confirmation_flow::Event::ConfirmMismatch,
                    Some(error),
                )?;
                return self.finish(ReportParts {
                    status: PositionStatus::NeedsPreview,
                    submitted: Some(false),
                    signature: None,
                    error: Some(error),
                    next_action: Some(error.next_action().to_string()),
                    warnings: Vec::new(),
                    digest: None,
                    expires_at: None,
                    mint_override: None,
                });
            }
        };
        if rebuilt != record.canonical_payload() || digest_from_payload(&rebuilt) != record.digest()
        {
            let error = PositionError::Write {
                code: WriteErrorCode::ConfirmationDigestMismatch,
            };
            self.last_error = Some(error);
            self.advance_execution(position_execution_flow::Event::LimitsRejected, Some(error))?;
            self.advance_confirmation(
                position_confirmation_flow::Event::ConfirmMismatch,
                Some(error),
            )?;
            return self.finish(ReportParts {
                status: PositionStatus::NeedsPreview,
                submitted: Some(false),
                signature: None,
                error: Some(error),
                next_action: Some(error.next_action().to_string()),
                warnings: Vec::new(),
                digest: None,
                expires_at: None,
                mint_override: None,
            });
        }
        self.advance_execution(position_execution_flow::Event::Resimulated, None)?;
        Ok(PositionTaskStep::NextTask(
            PositionTaskRequirement::CheckSignerIdentity,
        ))
    }

    /// Apply the typed K-verified resimulation answer for an execute request.
    pub fn resimulation_result(
        &mut self,
        result: PositionTaskResult<SimulationReceipt>,
        now: Timestamp,
    ) -> Result<PositionTaskStep, PositionError> {
        match result {
            PositionTaskResult::Completed(receipt) => self.resimulation_ready(receipt, now),
            PositionTaskResult::Failed(failure) => {
                self.ensure_active()?;
                if self.execution != position_execution_flow::State::Resimulate
                    || self.confirmation != position_confirmation_flow::State::OriginalValidated
                    || !self.plan_accepted
                    || !self.compiled
                    || self.receipt.is_some()
                    || self.plan_usage != Some(PositionPlanUsage::ExecuteAllowed)
                {
                    return Err(self.record_contract_error());
                }
                let error = failure.error();
                self.set_last_failure(failure);
                self.advance_execution(
                    position_execution_flow::Event::SimulationRejected,
                    Some(error),
                )?;
                self.advance_confirmation(
                    position_confirmation_flow::Event::SimulationRejected,
                    Some(error),
                )?;
                self.finish_failure(PositionStatus::SimulationFailed, error, Vec::new(), None)
            }
        }
    }

    fn clock_window_error(&self, now: Timestamp) -> Option<PositionError> {
        let record = self.original_record.as_ref()?;
        if now.as_millis() < record.issued_at().as_millis()
            || now.as_millis() >= record.expires_at().as_millis()
        {
            Some(PositionError::Write {
                code: WriteErrorCode::ConfirmationExpired,
            })
        } else {
            None
        }
    }

    /// Check the signer identity answer against the frozen expected signer
    /// (wallet) before requesting a preview claim.
    pub fn signer_identity(
        &mut self,
        now: Timestamp,
        signer_public_key: SignerPublicKey,
    ) -> Result<PositionTaskStep, PositionError> {
        self.ensure_active()?;
        if self.execution != position_execution_flow::State::ReadyToSign {
            return Err(self.record_contract_error());
        }
        let Some(plan) = self.plan.clone() else {
            return Err(self.record_contract_error());
        };
        self.clock = Some(now);
        if let Some(error) = self.clock_window_error(now) {
            self.last_error = Some(error);
            self.advance_execution(position_execution_flow::Event::ClaimRejected, Some(error))?;
            return self.finish(ReportParts {
                status: PositionStatus::NeedsPreview,
                submitted: Some(false),
                signature: None,
                error: Some(error),
                next_action: Some(error.next_action().to_string()),
                warnings: Vec::new(),
                digest: None,
                expires_at: None,
                mint_override: None,
            });
        }
        let expected = SignerPublicKey::from_bytes(plan.signer().bytes());
        if signer_public_key != expected {
            let error = PositionError::Write {
                code: WriteErrorCode::SignerIdentityMismatch,
            };
            self.last_error = Some(error);
            self.advance_execution(position_execution_flow::Event::SignerRejected, Some(error))?;
            return self.finish(ReportParts {
                status: PositionStatus::Rejected,
                submitted: Some(false),
                signature: None,
                error: Some(error),
                next_action: Some(error.next_action().to_string()),
                warnings: Vec::new(),
                digest: None,
                expires_at: None,
                mint_override: None,
            });
        }
        self.identity_checked = true;
        let Some(record) = self.original_record.as_ref() else {
            return Err(self.record_contract_error());
        };
        Ok(PositionTaskStep::NextTask(
            PositionTaskRequirement::ClaimPreview {
                digest: record.digest(),
                expected_revision: record.revision(),
            },
        ))
    }

    /// Apply the typed signer identity answer. A failed identity lookup or a
    /// denied signer is a refusal to sign: terminal `rejected` with no
    /// signature and no broadcast.
    pub fn signer_identity_result(
        &mut self,
        now: Timestamp,
        result: PositionTaskResult<SignerPublicKey>,
    ) -> Result<PositionTaskStep, PositionError> {
        match result {
            PositionTaskResult::Completed(key) => self.signer_identity(now, key),
            PositionTaskResult::Failed(failure) => {
                self.ensure_active()?;
                if self.execution != position_execution_flow::State::ReadyToSign {
                    return Err(self.record_contract_error());
                }
                self.clock = Some(now);
                if let Some(error) = self.clock_window_error(now) {
                    self.set_last_failure(PositionFailure::new(error));
                    self.advance_execution(
                        position_execution_flow::Event::ClaimRejected,
                        Some(error),
                    )?;
                    return self.finish_failure(
                        PositionStatus::NeedsPreview,
                        error,
                        Vec::new(),
                        None,
                    );
                }
                let error = failure.error();
                self.set_last_failure(failure);
                self.advance_execution(
                    position_execution_flow::Event::SignerRejected,
                    Some(error),
                )?;
                self.finish_failure(PositionStatus::Rejected, error, Vec::new(), None)
            }
        }
    }

    /// A new blockhash/height arrived before signing. The only allowed edge
    /// returns to `Replan`, forcing a fresh compile, fee/rent check and
    /// resimulation; repeated rebuilds are bounded.
    pub fn blockhash_changed_before_sign(&mut self) -> Result<PositionTaskStep, PositionError> {
        self.ensure_active()?;
        if self.execution != position_execution_flow::State::ReadyToSign {
            return Err(self.record_contract_error());
        }
        if self.pre_sign_rebuilds >= MAX_PRE_SIGN_REBUILDS {
            let error = PositionError::Write {
                code: WriteErrorCode::BoundsExceeded,
            };
            self.last_error = Some(error);
            self.advance_execution(position_execution_flow::Event::ClaimRejected, Some(error))?;
            return self.finish(ReportParts {
                status: PositionStatus::NeedsPreview,
                submitted: Some(false),
                signature: None,
                error: Some(error),
                next_action: Some(error.next_action().to_string()),
                warnings: Vec::new(),
                digest: None,
                expires_at: None,
                mint_override: None,
            });
        }
        self.pre_sign_rebuilds += 1;
        self.identity_checked = false;
        self.plan = None;
        self.plan_accepted = false;
        self.compiled = false;
        self.receipt = None;
        self.advance_execution(
            position_execution_flow::Event::BlockhashChangedBeforeSign,
            None,
        )?;
        Ok(PositionTaskStep::NextTask(
            PositionTaskRequirement::PlanPosition,
        ))
    }

    /// Record the preview CAS claim answer. A lost claim or a clock at/after
    /// the original expiry never reaches signing.
    pub fn claim(
        &mut self,
        now: Timestamp,
        accepted: bool,
    ) -> Result<PositionTaskStep, PositionError> {
        self.ensure_active()?;
        if self.execution != position_execution_flow::State::ReadyToSign || !self.identity_checked {
            return Err(self.record_contract_error());
        }
        self.clock = Some(now);
        if let Some(error) = self.clock_window_error(now) {
            self.last_error = Some(error);
            self.advance_execution(position_execution_flow::Event::ClaimRejected, Some(error))?;
            return self.finish(ReportParts {
                status: PositionStatus::NeedsPreview,
                submitted: Some(false),
                signature: None,
                error: Some(error),
                next_action: Some(error.next_action().to_string()),
                warnings: Vec::new(),
                digest: None,
                expires_at: None,
                mint_override: None,
            });
        }
        if !accepted {
            let error = PositionError::PreviewConsumed;
            self.last_error = Some(error);
            self.advance_execution(position_execution_flow::Event::ClaimRejected, Some(error))?;
            return self.finish(ReportParts {
                status: PositionStatus::NeedsPreview,
                submitted: Some(false),
                signature: None,
                error: Some(error),
                next_action: Some(error.next_action().to_string()),
                warnings: Vec::new(),
                digest: None,
                expires_at: None,
                mint_override: None,
            });
        }
        self.advance_execution(position_execution_flow::Event::ClaimAcquired, None)?;
        self.advance_confirmation(position_confirmation_flow::Event::Confirmed, None)?;
        Ok(PositionTaskStep::NextTask(
            PositionTaskRequirement::PrepareSignRequest,
        ))
    }

    /// Typed preview claim failure: unique `needs_preview` terminal with no
    /// signature, broadcast or re-plan.
    pub fn claim_failed(
        &mut self,
        now: Timestamp,
        failure: PositionFailure,
    ) -> Result<PositionTaskStep, PositionError> {
        self.ensure_active()?;
        if self.execution != position_execution_flow::State::ReadyToSign || !self.identity_checked {
            return Err(self.record_contract_error());
        }
        self.clock = Some(now);
        let error = self
            .clock_window_error(now)
            .unwrap_or_else(|| failure.error());
        let failure = PositionFailure::new(error);
        self.set_last_failure(failure);
        self.advance_execution(position_execution_flow::Event::ClaimRejected, Some(error))?;
        self.finish_failure(PositionStatus::NeedsPreview, error, Vec::new(), None)
    }

    /// Accept one locally verified signature answer for the exact message.
    /// Only the expected wallet signer and a verified signature are accepted.
    pub fn signature_verified(
        &mut self,
        signature: SignatureBytes,
        signer_public_key: SignerPublicKey,
        locally_verified: bool,
    ) -> Result<PositionTaskStep, PositionError> {
        self.ensure_active()?;
        if self.execution != position_execution_flow::State::Claimed || self.signature.is_some() {
            return Err(self.record_contract_error());
        }
        let Some(plan) = self.plan.clone() else {
            return Err(self.record_contract_error());
        };
        let expected = SignerPublicKey::from_bytes(plan.signer().bytes());
        if !locally_verified {
            let error = PositionError::InvalidSignature;
            self.last_error = Some(error);
            self.advance_execution(position_execution_flow::Event::SignerRejected, Some(error))?;
            return self.finish(ReportParts {
                status: PositionStatus::Rejected,
                submitted: Some(false),
                signature: None,
                error: Some(error),
                next_action: Some(error.next_action().to_string()),
                warnings: Vec::new(),
                digest: None,
                expires_at: None,
                mint_override: None,
            });
        }
        if signer_public_key != expected {
            let error = PositionError::Write {
                code: WriteErrorCode::SignerIdentityMismatch,
            };
            self.last_error = Some(error);
            self.advance_execution(position_execution_flow::Event::SignerRejected, Some(error))?;
            return self.finish(ReportParts {
                status: PositionStatus::Rejected,
                submitted: Some(false),
                signature: None,
                error: Some(error),
                next_action: Some(error.next_action().to_string()),
                warnings: Vec::new(),
                digest: None,
                expires_at: None,
                mint_override: None,
            });
        }
        self.signature = Some(signature);
        self.advance_execution(position_execution_flow::Event::SignedVerified, None)?;
        Ok(PositionTaskStep::NextTask(
            PositionTaskRequirement::PersistFrozenSignature { signature },
        ))
    }

    /// Typed signing failure (signer unavailable/locked/denied or local
    /// verification refused) after a preview claim: terminal `rejected` with
    /// zero broadcast and no retained signature.
    pub fn signing_failed(
        &mut self,
        failure: PositionFailure,
    ) -> Result<PositionTaskStep, PositionError> {
        self.ensure_active()?;
        if self.execution != position_execution_flow::State::Claimed || self.signature.is_some() {
            return Err(self.record_contract_error());
        }
        let error = failure.error();
        self.set_last_failure(failure);
        self.advance_execution(position_execution_flow::Event::SignerRejected, Some(error))?;
        self.finish_failure(PositionStatus::Rejected, error, Vec::new(), None)
    }

    /// Signature persistence failed after signing. There is no re-sign edge:
    /// zero broadcast happens and the signed result is kept for inspection as
    /// `Unknown`.
    pub fn freeze_failed(&mut self, now: Timestamp) -> Result<PositionTaskStep, PositionError> {
        self.ensure_active()?;
        if self.execution != position_execution_flow::State::SignedVerified {
            return Err(self.record_contract_error());
        }
        self.clock = Some(now);
        let error = PositionError::PreviewUnavailable;
        self.last_error = Some(error);
        self.advance_execution(position_execution_flow::Event::FreezeRejected, Some(error))?;
        let Some(record) = self.original_record.as_ref() else {
            return Err(self.record_contract_error());
        };
        let digest = record.digest();
        let expires_at = record.expires_at();
        self.finish(ReportParts {
            status: PositionStatus::Unknown,
            submitted: None,
            signature: self.signature,
            error: Some(error),
            next_action: Some(error.next_action().to_string()),
            warnings: Vec::new(),
            digest: Some(digest),
            expires_at: Some(expires_at),
            mint_override: None,
        })
    }

    /// Persist the frozen signature, recheck expiry/height, and request the
    /// single broadcast of the frozen bytes.
    pub fn frozen(
        &mut self,
        now: Timestamp,
        block_height: u64,
        last_valid_block_height: u64,
    ) -> Result<PositionTaskStep, PositionError> {
        self.ensure_active()?;
        if self.execution != position_execution_flow::State::SignedVerified {
            return Err(self.record_contract_error());
        }
        self.clock = Some(now);
        let window_error = self.clock_window_error(now);
        let height_error = if block_height > last_valid_block_height {
            Some(PositionError::Write {
                code: WriteErrorCode::BlockhashExpired,
            })
        } else {
            None
        };
        if let Some(error) = window_error.or(height_error) {
            self.last_error = Some(error);
            self.advance_execution(
                position_execution_flow::Event::ExpiredBeforeBroadcast,
                Some(error),
            )?;
            let Some(record) = self.original_record.as_ref() else {
                return Err(self.record_contract_error());
            };
            let digest = record.digest();
            let expires_at = record.expires_at();
            return self.finish(ReportParts {
                status: PositionStatus::Unknown,
                submitted: None,
                signature: self.signature,
                error: Some(error),
                next_action: Some(error.next_action().to_string()),
                warnings: Vec::new(),
                digest: Some(digest),
                expires_at: Some(expires_at),
                mint_override: None,
            });
        }
        self.advance_execution(position_execution_flow::Event::Frozen, None)?;
        Ok(PositionTaskStep::NextTask(
            PositionTaskRequirement::BroadcastFrozenTransaction,
        ))
    }

    /// Broadcast accepted with a signature answer; the returned signature must
    /// equal the frozen local signature.
    pub fn broadcast_accepted(
        &mut self,
        returned_signature: SignatureBytes,
        now: Timestamp,
    ) -> Result<PositionTaskStep, PositionError> {
        self.ensure_active()?;
        if self.execution != position_execution_flow::State::Frozen {
            return Err(self.record_contract_error());
        }
        self.clock = Some(now);
        let Some(signature) = self.signature else {
            return Err(self.record_contract_error());
        };
        if returned_signature != signature {
            let error = PositionError::Write {
                code: WriteErrorCode::SubmitUnknown,
            };
            self.last_error = Some(error);
            self.advance_execution(
                position_execution_flow::Event::BroadcastSignatureMismatch,
                Some(error),
            )?;
            let Some(record) = self.original_record.as_ref() else {
                return Err(self.record_contract_error());
            };
            let digest = record.digest();
            let expires_at = record.expires_at();
            return self.finish(ReportParts {
                status: PositionStatus::Unknown,
                submitted: None,
                signature: Some(signature),
                error: Some(error),
                next_action: Some(error.next_action().to_string()),
                warnings: Vec::new(),
                digest: Some(digest),
                expires_at: Some(expires_at),
                mint_override: None,
            });
        }
        self.advance_execution(position_execution_flow::Event::BroadcastAccepted, None)?;
        Ok(PositionTaskStep::NextTask(
            PositionTaskRequirement::CheckSignatureStatus { signature },
        ))
    }

    /// Broadcast definitely rejected before any ambiguous broadcast; no
    /// signature is reported and no resend/re-sign occurs.
    pub fn broadcast_rejected(
        &mut self,
        error: PositionError,
        now: Timestamp,
    ) -> Result<PositionTaskStep, PositionError> {
        self.ensure_active()?;
        if self.execution != position_execution_flow::State::Frozen {
            return Err(self.record_contract_error());
        }
        self.clock = Some(now);
        self.last_error = Some(error);
        self.advance_execution(
            position_execution_flow::Event::BroadcastRejected,
            Some(error),
        )?;
        self.finish(ReportParts {
            status: PositionStatus::Rejected,
            submitted: Some(false),
            signature: None,
            error: Some(error),
            next_action: Some(error.next_action().to_string()),
            warnings: Vec::new(),
            digest: None,
            expires_at: None,
            mint_override: None,
        })
    }

    /// Broadcast outcome ambiguous; check status and only ever resend the same
    /// frozen bytes while still valid.
    pub fn broadcast_ambiguous(
        &mut self,
        now: Timestamp,
    ) -> Result<PositionTaskStep, PositionError> {
        self.ensure_active()?;
        if self.execution != position_execution_flow::State::Frozen {
            return Err(self.record_contract_error());
        }
        self.clock = Some(now);
        let Some(signature) = self.signature else {
            return Err(self.record_contract_error());
        };
        self.advance_execution(position_execution_flow::Event::BroadcastAmbiguous, None)?;
        Ok(PositionTaskStep::NextTask(
            PositionTaskRequirement::CheckSignatureStatus { signature },
        ))
    }

    /// Resend the same frozen bytes (at most two extra times while still
    /// inside the original window). No new signature or transaction is built.
    pub fn resend_same_bytes(&mut self, now: Timestamp) -> Result<PositionTaskStep, PositionError> {
        self.ensure_active()?;
        if self.execution != position_execution_flow::State::Submitted {
            return Err(self.record_contract_error());
        }
        self.clock = Some(now);
        if self.clock_window_error(now).is_some() || self.resend_attempts >= MAX_SAME_BYTES_RESENDS
        {
            let error = PositionError::Write {
                code: WriteErrorCode::SubmitUnknown,
            };
            self.last_error = Some(error);
            self.advance_execution(
                position_execution_flow::Event::ExpiredAfterBroadcast,
                Some(error),
            )?;
            let Some(record) = self.original_record.as_ref() else {
                return Err(self.record_contract_error());
            };
            let digest = record.digest();
            let expires_at = record.expires_at();
            return self.finish(ReportParts {
                status: PositionStatus::Unknown,
                submitted: None,
                signature: self.signature,
                error: Some(error),
                next_action: Some(error.next_action().to_string()),
                warnings: Vec::new(),
                digest: Some(digest),
                expires_at: Some(expires_at),
                mint_override: None,
            });
        }
        self.resend_attempts += 1;
        self.advance_execution(position_execution_flow::Event::ResendSameBytes, None)?;
        Ok(PositionTaskStep::NextTask(
            PositionTaskRequirement::ResendFrozenTransaction,
        ))
    }

    /// Signature status answer: still absent. After expiry this becomes
    /// `Unknown`, never `Failed`.
    pub fn status_absent(&mut self, now: Timestamp) -> Result<PositionTaskStep, PositionError> {
        self.ensure_active()?;
        if self.execution != position_execution_flow::State::Submitted {
            return Err(self.record_contract_error());
        }
        self.clock = Some(now);
        if self.clock_window_error(now).is_some() {
            let error = PositionError::Write {
                code: WriteErrorCode::SubmitUnknown,
            };
            self.last_error = Some(error);
            self.advance_execution(
                position_execution_flow::Event::ExpiredAfterBroadcast,
                Some(error),
            )?;
            let Some(record) = self.original_record.as_ref() else {
                return Err(self.record_contract_error());
            };
            let digest = record.digest();
            let expires_at = record.expires_at();
            return self.finish(ReportParts {
                status: PositionStatus::Unknown,
                submitted: None,
                signature: self.signature,
                error: Some(error),
                next_action: Some(error.next_action().to_string()),
                warnings: Vec::new(),
                digest: Some(digest),
                expires_at: Some(expires_at),
                mint_override: None,
            });
        }
        let Some(signature) = self.signature else {
            return Err(self.record_contract_error());
        };
        self.advance_execution(position_execution_flow::Event::StatusAbsent, None)?;
        Ok(PositionTaskStep::NextTask(
            PositionTaskRequirement::CheckSignatureStatus { signature },
        ))
    }

    /// `processed` is only queried, never confirmed and never used to resend.
    pub fn status_processed(&mut self, now: Timestamp) -> Result<PositionTaskStep, PositionError> {
        self.ensure_active()?;
        if self.execution != position_execution_flow::State::Submitted {
            return Err(self.record_contract_error());
        }
        self.clock = Some(now);
        if self.clock_window_error(now).is_some() {
            let error = PositionError::Write {
                code: WriteErrorCode::SubmitUnknown,
            };
            self.last_error = Some(error);
            self.advance_execution(
                position_execution_flow::Event::ExpiredAfterBroadcast,
                Some(error),
            )?;
            let Some(record) = self.original_record.as_ref() else {
                return Err(self.record_contract_error());
            };
            let digest = record.digest();
            let expires_at = record.expires_at();
            return self.finish(ReportParts {
                status: PositionStatus::Unknown,
                submitted: None,
                signature: self.signature,
                error: Some(error),
                next_action: Some(error.next_action().to_string()),
                warnings: Vec::new(),
                digest: Some(digest),
                expires_at: Some(expires_at),
                mint_override: None,
            });
        }
        let Some(signature) = self.signature else {
            return Err(self.record_contract_error());
        };
        self.advance_execution(position_execution_flow::Event::StatusProcessed, None)?;
        Ok(PositionTaskStep::NextTask(
            PositionTaskRequirement::CheckSignatureStatus { signature },
        ))
    }

    fn execution_digest_and_expiry(
        &self,
    ) -> Result<(ConfirmationDigest, Timestamp), PositionError> {
        let record = self
            .original_record
            .as_ref()
            .ok_or_else(contract_violation)?;
        Ok((record.digest(), record.expires_at()))
    }

    /// Confirmed/finalized with `err=null` is the only successful execution
    /// terminal.
    pub fn status_confirmed(
        &mut self,
        _slot: Slot,
        now: Timestamp,
    ) -> Result<PositionTaskStep, PositionError> {
        self.ensure_active()?;
        if self.execution != position_execution_flow::State::Submitted {
            return Err(self.record_contract_error());
        }
        self.clock = Some(now);
        self.advance_execution(position_execution_flow::Event::StatusConfirmed, None)?;
        let (digest, expires_at) = self.execution_digest_and_expiry()?;
        self.finish(ReportParts {
            status: PositionStatus::Confirmed,
            submitted: Some(true),
            signature: self.signature,
            error: None,
            next_action: Some("Transaction confirmed on chain.".to_string()),
            warnings: self.plan_warnings(),
            digest: Some(digest),
            expires_at: Some(expires_at),
            mint_override: None,
        })
    }

    /// A definite on-chain error after accepted broadcast is `Failed`.
    pub fn status_failed(
        &mut self,
        error: PositionError,
        now: Timestamp,
    ) -> Result<PositionTaskStep, PositionError> {
        self.ensure_active()?;
        if self.execution != position_execution_flow::State::Submitted {
            return Err(self.record_contract_error());
        }
        self.clock = Some(now);
        self.last_error = Some(error);
        self.advance_execution(position_execution_flow::Event::StatusFailed, Some(error))?;
        let (digest, expires_at) = self.execution_digest_and_expiry()?;
        self.finish(ReportParts {
            status: PositionStatus::Failed,
            submitted: Some(true),
            signature: self.signature,
            error: Some(error),
            next_action: Some(error.next_action().to_string()),
            warnings: Vec::new(),
            digest: Some(digest),
            expires_at: Some(expires_at),
            mint_override: None,
        })
    }

    /// Contradictory/absent/exhausted status remains `Unknown` with the local
    /// signature retained for lookup; it is never downgraded to not-sent.
    pub fn status_unresolved(
        &mut self,
        error: PositionError,
        now: Timestamp,
    ) -> Result<PositionTaskStep, PositionError> {
        self.ensure_active()?;
        if self.execution != position_execution_flow::State::Submitted {
            return Err(self.record_contract_error());
        }
        self.clock = Some(now);
        self.last_error = Some(error);
        self.advance_execution(
            position_execution_flow::Event::StatusUnresolved,
            Some(error),
        )?;
        let (digest, expires_at) = self.execution_digest_and_expiry()?;
        self.finish(ReportParts {
            status: PositionStatus::Unknown,
            submitted: None,
            signature: self.signature,
            error: Some(error),
            next_action: Some(error.next_action().to_string()),
            warnings: Vec::new(),
            digest: Some(digest),
            expires_at: Some(expires_at),
            mint_override: None,
        })
    }
}
