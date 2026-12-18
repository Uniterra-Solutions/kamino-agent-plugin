//! Table-driven Host wiring for the two KLend collateral write commands.
//!
//! The Host resolves the target wallet, reads the public signer identity,
//! discovers the obligation and reserve, plans/confirm/simulate/sign/submit via
//! injected task declarations, and schedules retries, status checks and
//! same-bytes resends outside every declared state table. No signing key,
//! secret input or key path is accepted or emitted here.

use std::time::Duration;

use kamino_agent_component_task_contract::contracts::*;
use kamino_agent_component_write_transaction::{
    ConfirmationTask, ExecutionEvent, ExecutionTask, write_execution_flow,
};
use kamino_agent_data::contracts::*;
use kamino_agent_data::shapes::*;
use kamino_agent_data::signer::SignerIdentity;
use kamino_agent_data::write::*;
use kamino_agent_plugin_klend::{
    CollateralPlanContext, DepositPlanRequest, ObligationDiscoveryRequest, ObligationTargetRequest,
    ReserveTargetRequest, WithdrawPlanRequest,
};
use kamino_agent_plugin_solana_tx::{AssembleRequest, CompileRequest};
use kamino_agent_plugin_terminal::WriteConfirmationAnswer;
use kamino_agent_plugin_tx_submit::{SendOutcome, SignatureStatus};

use super::{Host, HostLifecycle, HostStatus, KLEND_PROGRAM_ID};

/// Default maximum transaction fee bound accepted by a confirmation.
const WRITE_FEE_BOUND_LAMPORTS: u64 = 5_000;
/// Default maximum total rent bound for a new obligation plus user metadata.
const WRITE_RENT_BOUND_LAMPORTS: u64 = 10_000_000;
/// Policy version bound into the confirmation digest.
const WRITE_POLICY_VERSION: u16 = 1;
/// Deterministic nonce so the two-stage preview and confirm executions derive
/// the same confirmation digest from identical intent, bounds and signer.
const WRITE_CONFIRMATION_NONCE: &str = "kamino-cli-write-v1";
/// UserMetadata account size (USER_METADATA_SIZE + 8).
const USER_METADATA_BYTES: u32 = 1_032;
/// Obligation account size (OBLIGATION_SIZE + 8).
const OBLIGATION_BYTES: u32 = 3_344;
/// SPL associated token account size.
const ATA_BYTES: u32 = 165;

/// Complete write command request accepted by the Host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteHostRequest {
    pub request_id: RequestId,
    pub scope: Scope,
    pub operation: WriteOperation,
    pub mode: OutputMode,
    pub wallet: Option<WalletAddress>,
    pub market: AccountId,
    pub obligation: Option<AccountId>,
    pub reserve: AccountId,
    pub amount: AmountSpec,
    pub confirm_digest: Option<ConfirmationDigest>,
}

/// Observable Host result for one write invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteHostOutcome {
    pub status: HostStatus,
    pub preview: Option<Preview>,
    pub report: Option<WriteReport>,
    pub rendered: Option<RenderedOutput>,
    pub output_written: bool,
    pub contract_errors: Vec<SafeError>,
    pub task_order: Vec<TaskKind>,
    pub acquired_resources: Vec<String>,
    pub released_resources: Vec<String>,
}

struct WriteRun {
    lifecycle: HostLifecycle,
    task_order: Vec<TaskKind>,
    contract_errors: Vec<SafeError>,
    preview: Option<Preview>,
    report: Option<WriteReport>,
    rendered: Option<RenderedOutput>,
    output_written: bool,
}

impl WriteRun {
    fn new() -> Self {
        Self {
            lifecycle: HostLifecycle::new(),
            task_order: Vec::new(),
            contract_errors: Vec::new(),
            preview: None,
            report: None,
            rendered: None,
            output_written: false,
        }
    }

    fn record_task(&mut self, task: &TaskDescriptor) {
        self.task_order.push(task.kind);
    }
}

#[derive(Clone)]
struct ReportBase {
    operation: WriteOperation,
    wallet: WalletAddress,
    signer_public_key: Option<SignerPublicKey>,
    market: AccountId,
    obligation: Option<AccountId>,
    resolution: Option<ObligationResolution>,
    reserve: AccountId,
    liquidity_mint: MintId,
    liquidity_decimals: u8,
    collateral_decimals: u8,
    amount: AmountSpec,
    quote: Option<CollateralQuote>,
    rent: Vec<RentEstimate>,
    warnings: Vec<String>,
    preview_digest: Option<ConfirmationDigest>,
}

impl ReportBase {
    fn new(request: &WriteHostRequest, wallet: WalletAddress) -> Self {
        Self {
            operation: request.operation,
            wallet,
            signer_public_key: None,
            market: request.market.clone(),
            obligation: request.obligation.clone(),
            resolution: None,
            reserve: request.reserve.clone(),
            liquidity_mint: MintId(String::new()),
            liquidity_decimals: 0,
            collateral_decimals: 0,
            amount: request.amount,
            quote: None,
            rent: Vec::new(),
            warnings: Vec::new(),
            preview_digest: None,
        }
    }
}

fn next_action_for(code: WriteErrorCode) -> &'static str {
    match code {
        WriteErrorCode::SignerUnavailable
        | WriteErrorCode::SignerLocked
        | WriteErrorCode::SignerProviderUnsupported
        | WriteErrorCode::HardwareSignerUnavailable
        | WriteErrorCode::SignerDenied
        | WriteErrorCode::SignerIdentityMismatch => {
            "Start the local Signer Host in the ready state with the confirmed wallet key, then run a new preview and confirmation."
        }
        WriteErrorCode::ConfirmationRequired
        | WriteErrorCode::ConfirmationDigestMismatch
        | WriteErrorCode::ConfirmationExpired
        | WriteErrorCode::BoundsExceeded => {
            "Run the preview again and confirm the exact new confirmation digest; no signature was requested."
        }
        WriteErrorCode::SubmitUnknown | WriteErrorCode::NotConfirmed => {
            "Check getSignatureStatuses for the reported signature before starting a new confirmed attempt; do not re-sign automatically."
        }
        WriteErrorCode::ExpiredBeforeBroadcast | WriteErrorCode::BlockhashExpired => {
            "The transaction expired before broadcast; start a new preview and confirmation for a fresh blockhash."
        }
        WriteErrorCode::ObligationClosed => {
            "Refresh positions and start a new preview for any further operation."
        }
        _ => {
            "Resolve the reported condition and start a new preview; no transaction was signed or sent for this attempt."
        }
    }
}

fn issue_for(code: WriteErrorCode) -> WriteIssue {
    WriteIssue::new(code, code.as_str(), next_action_for(code))
}

#[allow(clippy::too_many_arguments)]
fn build_report(
    base: &ReportBase,
    status: WriteStatus,
    signature: Option<SignatureBytes>,
    slot: Option<Slot>,
    confirmed_at: Option<Timestamp>,
    error: Option<WriteErrorCode>,
    created: bool,
    fee_lamports: Option<u64>,
    wallet_sol_balance: Option<u64>,
) -> WriteReport {
    let _ = wallet_sol_balance;
    let total_rent = base.rent.iter().map(RentEstimate::lamports).sum::<u64>();
    let address_for_existing = base
        .obligation
        .clone()
        .or_else(|| match &base.resolution {
            Some(ObligationResolution::UseExisting { address }) => Some(address.clone()),
            Some(ObligationResolution::CreateNew { pda, .. }) => Some(pda.clone()),
            None => None,
        })
        .unwrap_or_else(|| base.market.clone());
    let (obligation_action, created_obligation, created_user_metadata) =
        match (created, base.resolution.as_ref()) {
            (
                true,
                Some(ObligationResolution::CreateNew {
                    pda,
                    tag,
                    id,
                    create_user_metadata,
                }),
            ) => (
                WriteObligationAction::created(
                    pda.clone(),
                    *tag,
                    *id,
                    *create_user_metadata,
                    total_rent,
                )
                .unwrap_or_else(|_| {
                    WriteObligationAction::existing(address_for_existing.clone()).expect("address")
                }),
                Some(pda.clone()),
                *create_user_metadata,
            ),
            _ => (
                WriteObligationAction::existing(address_for_existing.clone())
                    .expect("obligation action address"),
                None,
                false,
            ),
        };
    let mut issues = Vec::new();
    if let Some(code) = error {
        issues.push(issue_for(code));
    } else if status == WriteStatus::Confirmed
        && matches!(
            base.quote,
            Some(CollateralQuote::Withdraw {
                closes_obligation: true,
                ..
            })
        )
    {
        issues.push(WriteIssue::new(
            WriteErrorCode::ObligationClosed,
            "obligation closed by the confirmed withdrawal; rent was returned to the owner",
            next_action_for(WriteErrorCode::ObligationClosed),
        ));
    }
    let next_action = match error {
        Some(code) => Some(next_action_for(code).to_string()),
        None if status == WriteStatus::Confirmed => Some("none".to_string()),
        None if status == WriteStatus::Preview => Some(
            "Confirm the exact confirmation digest with --confirm-digest <digest> or interactively; no signature was requested."
                .to_string(),
        ),
        None => None,
    };
    WriteReport::new(
        WriteCommand::for_operation(base.operation),
        base.operation,
        Network::MainnetBeta,
        base.wallet.clone(),
        base.signer_public_key.clone(),
        base.market.clone(),
        base.obligation.clone(),
        base.reserve.clone(),
        base.liquidity_mint.clone(),
        base.liquidity_decimals,
        base.collateral_decimals,
        base.amount,
        base.quote.clone(),
        obligation_action,
        created_obligation,
        created_user_metadata,
        base.rent.clone(),
        total_rent,
        fee_lamports,
        base.preview_digest,
        1,
        status,
        signature,
        slot,
        confirmed_at,
        None,
        base.warnings.clone(),
        issues,
        next_action,
        error,
    )
}

fn code_from_safe_error(error: SafeError) -> WriteErrorCode {
    match error.code {
        SafeErrorCode::UnsupportedSource => WriteErrorCode::UnsupportedNetwork,
        _ => WriteErrorCode::ContractViolation,
    }
}

impl Host<'_> {
    /// Run one write command through the Host wiring. Read-only scheduling,
    /// binding store and report paths are untouched.
    pub fn run_write(&mut self, request: WriteHostRequest) -> WriteHostOutcome {
        let started_at = self.clock.now();
        let mut run = WriteRun::new();
        run.lifecycle.acquire("write-task");
        let outcome = self.run_write_inner(request, started_at, &mut run);
        run.lifecycle.shutdown();
        WriteHostOutcome {
            status: outcome,
            preview: run.preview,
            report: run.report,
            rendered: run.rendered,
            output_written: run.output_written,
            contract_errors: run.contract_errors,
            task_order: run.task_order,
            acquired_resources: run.lifecycle.acquired().to_vec(),
            released_resources: run.lifecycle.released().to_vec(),
        }
    }

    fn run_write_inner(
        &mut self,
        request: WriteHostRequest,
        started_at: Timestamp,
        run: &mut WriteRun,
    ) -> HostStatus {
        let mut base = ReportBase::new(&request, WalletAddress::from_bytes([0u8; 32]));
        // Non-mainnet and unsupported operations fail before any signer read.
        if request.scope.network != Network::MainnetBeta {
            return self.finish_refused(&request, &base, WriteErrorCode::UnsupportedNetwork, run);
        }
        let wallet = match request.wallet.clone() {
            Some(wallet) => wallet,
            None => {
                let task = ReadBindingTask::descriptor();
                run.record_task(&task);
                match self.tasks.read_binding(task, request.scope.clone()) {
                    ProcessResult::Completed(binding) => match crate::binding_wallet(&binding) {
                        Some(wallet) => wallet.clone(),
                        None => {
                            return self.finish_refused(
                                &request,
                                &base,
                                WriteErrorCode::ContractViolation,
                                run,
                            );
                        }
                    },
                    _ => {
                        return self.finish_refused(
                            &request,
                            &base,
                            WriteErrorCode::ContractViolation,
                            run,
                        );
                    }
                }
            }
        };
        base.wallet = wallet.clone();

        // Public signer identity only: no key path, secret input or management
        // channel is ever read by the Host.
        let Some(socket) = self.config.signer_socket.clone() else {
            return self.finish_refused(&request, &base, WriteErrorCode::SignerUnavailable, run);
        };
        let identity = match self.tasks.signer_identity(&socket) {
            Ok(identity) => identity,
            Err(code) => return self.finish_refused(&request, &base, code, run),
        };
        if let Err(code) = validate_signer_identity(&identity, &wallet) {
            return self.finish_refused(&request, &base, code, run);
        }
        base.signer_public_key = Some(identity.signer_public_key().clone());

        // Obligation discovery (never guesses, never creates silently).
        let task = DiscoverKlendObligationsTask::descriptor();
        run.record_task(&task);
        let resolution = match self.tasks.discover_klend_obligations(
            task,
            ObligationDiscoveryRequest {
                program_id: AccountId::new(KLEND_PROGRAM_ID),
                wallet: wallet.clone(),
                market: request.market.clone(),
                operation: request.operation,
                requested_obligation: request.obligation.clone(),
            },
        ) {
            Ok(resolution) => resolution,
            Err(code) => return self.finish_refused(&request, &base, code, run),
        };
        let resolution_address = match &resolution {
            ObligationResolution::UseExisting { address } => address.clone(),
            ObligationResolution::CreateNew { pda, .. } => pda.clone(),
        };
        base.obligation = Some(resolution_address.clone());
        base.resolution = Some(resolution.clone());

        // Existing obligation read task (read-only target verification).
        if matches!(resolution, ObligationResolution::UseExisting { .. }) {
            let task = ReadObligationTargetTask::descriptor();
            run.record_task(&task);
            if let Err(code) = self.tasks.read_obligation_target(
                task,
                ObligationTargetRequest {
                    program_id: AccountId::new(KLEND_PROGRAM_ID),
                    wallet: wallet.clone(),
                    market: request.market.clone(),
                    obligation: resolution_address.clone(),
                },
            ) {
                return self.finish_refused(&request, &base, code, run);
            }
        }

        // Reserve snapshot supplies the exact liquidity mint and decimals.
        let reserve_task = ReadObligationTargetTask::descriptor();
        run.record_task(&reserve_task);
        let reserve = match self.tasks.read_reserve_target(
            reserve_task,
            ReserveTargetRequest {
                program_id: AccountId::new(KLEND_PROGRAM_ID),
                market: request.market.clone(),
                reserve: request.reserve.clone(),
            },
        ) {
            Ok(reserve) => reserve,
            Err(code) => return self.finish_refused(&request, &base, code, run),
        };
        base.liquidity_mint = reserve.liquidity_mint().clone();
        base.liquidity_decimals = reserve.liquidity_decimals();
        base.collateral_decimals = reserve.collateral_decimals();
        let reserve_slot = reserve.slot();
        let wallet_sol_balance = self.tasks.read_wallet_balance(&wallet);

        // Rent estimates for create-new obligations and withdraw ATA creation.
        let mut user_metadata_rent = None;
        let mut obligation_rent = None;
        let mut ata_rent = None;
        match &resolution {
            ObligationResolution::CreateNew {
                create_user_metadata: true,
                ..
            } => match self
                .tasks
                .read_rent_exemption(USER_METADATA_BYTES, reserve_slot)
            {
                Ok(estimate) => {
                    base.rent.push(estimate);
                    user_metadata_rent = Some(estimate);
                }
                Err(code) => return self.finish_refused(&request, &base, code, run),
            },
            ObligationResolution::CreateNew {
                create_user_metadata: false,
                ..
            }
            | ObligationResolution::UseExisting { .. } => {}
        }
        if matches!(resolution, ObligationResolution::CreateNew { .. }) {
            match self
                .tasks
                .read_rent_exemption(OBLIGATION_BYTES, reserve_slot)
            {
                Ok(estimate) => {
                    base.rent.push(estimate);
                    obligation_rent = Some(estimate);
                }
                Err(code) => return self.finish_refused(&request, &base, code, run),
            }
        }
        if request.operation == WriteOperation::WithdrawCollateral {
            match self.tasks.read_rent_exemption(ATA_BYTES, reserve_slot) {
                Ok(estimate) => ata_rent = Some(estimate),
                Err(code) => return self.finish_refused(&request, &base, code, run),
            }
        }

        let fee_bound = FeeBound::new(WRITE_FEE_BOUND_LAMPORTS).expect("non-zero fee bound");
        let rent_bound = RentBound::new(WRITE_RENT_BOUND_LAMPORTS).expect("non-zero rent bound");
        let provisional_bounds = QuoteBounds::new(0, u64::MAX).expect("ordered bounds");
        let provisional_intent = match WriteIntent::new(
            request.operation,
            Network::MainnetBeta,
            wallet.clone(),
            request.market.clone(),
            resolution_address.clone(),
            resolution.clone(),
            request.reserve.clone(),
            base.liquidity_mint.clone(),
            request.amount,
            fee_bound,
            rent_bound,
            provisional_bounds,
            PolicyVersion(WRITE_POLICY_VERSION),
            WRITE_CONFIRMATION_NONCE.to_string(),
        ) {
            Ok(intent) => intent,
            Err(error) => {
                return self.finish_refused(&request, &base, code_from_safe_error(error), run);
            }
        };
        let context = CollateralPlanContext {
            program_id: AccountId::new(KLEND_PROGRAM_ID),
            wallet_sol_balance,
            user_metadata_rent,
            obligation_rent,
            ata_rent,
            lookup_table_addresses: Vec::new(),
            lookup_table_accounts: Vec::new(),
            current_timestamp: Some(u64::try_from(started_at.as_millis() / 1_000).unwrap_or(0)),
        };
        let plan_task = match request.operation {
            WriteOperation::DepositCollateral => PlanKlendDepositCollateralTask::descriptor(),
            WriteOperation::WithdrawCollateral => PlanKlendWithdrawCollateralTask::descriptor(),
        };
        run.record_task(&plan_task);
        let plan = match request.operation {
            WriteOperation::DepositCollateral => self.tasks.plan_klend_deposit(
                plan_task,
                DepositPlanRequest {
                    intent: provisional_intent,
                    context,
                },
            ),
            WriteOperation::WithdrawCollateral => self.tasks.plan_klend_withdraw(
                plan_task,
                WithdrawPlanRequest {
                    intent: provisional_intent,
                    context,
                },
            ),
        };
        let plan = match plan {
            Ok(plan) => plan,
            Err(code) => return self.finish_refused(&request, &base, code, run),
        };
        // Bind the exact snapshot quote bounds into the immutable intent and
        // rebuild the plan data with the same quote values; no chain read is
        // repeated and any changed quote invalidates the digest.
        let quote = match finalize_quote(plan.quote()) {
            Ok(quote) => quote,
            Err(code) => return self.finish_refused(&request, &base, code, run),
        };
        let exact_bounds = quote_bounds_of(&quote);
        let final_intent = match WriteIntent::new(
            request.operation,
            Network::MainnetBeta,
            wallet.clone(),
            request.market.clone(),
            resolution_address.clone(),
            resolution.clone(),
            request.reserve.clone(),
            base.liquidity_mint.clone(),
            request.amount,
            fee_bound,
            rent_bound,
            exact_bounds,
            PolicyVersion(WRITE_POLICY_VERSION),
            WRITE_CONFIRMATION_NONCE.to_string(),
        ) {
            Ok(intent) => intent,
            Err(error) => {
                return self.finish_refused(&request, &base, code_from_safe_error(error), run);
            }
        };
        let final_plan = match TransactionPlan::new(
            plan.instructions().to_vec(),
            plan.compute_unit_limit(),
            plan.lookup_table_addresses().to_vec(),
            quote.clone(),
            plan.obligation_resolution().clone(),
            plan.fee_bound(),
            plan.rent_estimates().to_vec(),
            plan.requires_ata_creation(),
        ) {
            Ok(plan) => plan,
            Err(error) => {
                return self.finish_refused(&request, &base, code_from_safe_error(error), run);
            }
        };
        base.quote = Some(quote.clone());
        base.rent = final_plan.rent_estimates().to_vec();

        let signer_public_key = identity.signer_public_key().clone();
        let mut confirmation = ConfirmationTask::new(final_intent.clone());
        let preview = match confirmation.preview(
            quote.clone(),
            final_plan.rent_estimates().to_vec(),
            wallet_sol_balance,
            signer_public_key.clone(),
        ) {
            Ok(preview) => preview,
            Err(code) => return self.finish_refused(&request, &base, code, run),
        };
        base.warnings = preview.warnings().to_vec();
        base.preview_digest = Some(*preview.confirmation_digest());
        run.preview = Some(preview.clone());

        // Confirmation stage. Non-interactive/JSON flows only preview unless a
        // matching digest was explicitly supplied; TTY text mode may prompt.
        let mut preview_written = false;
        let confirmation_answer: Option<WriteConfirmationAnswer> =
            if let Some(digest) = request.confirm_digest {
                if let Err(code) = confirmation.confirm(&digest) {
                    return self.finish_report_failure(
                        &request,
                        &base,
                        WriteStatus::FailedBeforeSignature,
                        code,
                        None,
                        wallet_sol_balance,
                        run,
                    );
                }
                Some(WriteConfirmationAnswer::Confirmed)
            } else if request.mode == OutputMode::Text {
                if !self.emit_preview(&preview, request.mode, run) {
                    return HostStatus::OutputFailed;
                }
                preview_written = true;
                match self.io.confirm_write(&preview, request.mode) {
                    ProcessResult::Completed(answer) => Some(answer),
                    ProcessResult::Refused(error) | ProcessResult::Failed(error) => {
                        run.contract_errors.push(error);
                        return HostStatus::OutputFailed;
                    }
                    ProcessResult::Unavailable(error) => {
                        run.contract_errors.push(error);
                        return HostStatus::OutputFailed;
                    }
                }
            } else {
                None
            };

        match confirmation_answer {
            None => {
                // First stage preview only (two-stage non-interactive flow).
                if !preview_written && !self.emit_preview(&preview, request.mode, run) {
                    return HostStatus::OutputFailed;
                }
                let report = build_report(
                    &base,
                    WriteStatus::Preview,
                    None,
                    None,
                    None,
                    None,
                    false,
                    None,
                    wallet_sol_balance,
                );
                run.report = Some(report);
                return HostStatus::Reported;
            }
            Some(WriteConfirmationAnswer::RequiresDigest) => {
                if !preview_written && !self.emit_preview(&preview, request.mode, run) {
                    return HostStatus::OutputFailed;
                }
                let report = build_report(
                    &base,
                    WriteStatus::Preview,
                    None,
                    None,
                    None,
                    None,
                    false,
                    None,
                    wallet_sol_balance,
                );
                run.report = Some(report);
                return HostStatus::Reported;
            }
            Some(WriteConfirmationAnswer::Declined) => {
                let _ = confirmation.decline();
                return self.finish_report_failure(
                    &request,
                    &base,
                    WriteStatus::Cancelled,
                    WriteErrorCode::ConfirmationRequired,
                    None,
                    wallet_sol_balance,
                    run,
                );
            }
            Some(WriteConfirmationAnswer::DigestMismatch) => {
                let _ = confirmation.advance(
                    kamino_agent_component_write_transaction::ConfirmationEvent::DigestMismatch,
                );
                return self.finish_report_failure(
                    &request,
                    &base,
                    WriteStatus::FailedBeforeSignature,
                    WriteErrorCode::ConfirmationDigestMismatch,
                    None,
                    wallet_sol_balance,
                    run,
                );
            }
            Some(WriteConfirmationAnswer::Confirmed) => {
                if request.confirm_digest.is_none() {
                    // Interactive typed digest confirmation already validated
                    // against the preview; advance with the bound digest.
                    if let Err(code) = confirmation.confirm(preview.confirmation_digest()) {
                        return self.finish_report_failure(
                            &request,
                            &base,
                            WriteStatus::FailedBeforeSignature,
                            code,
                            None,
                            wallet_sol_balance,
                            run,
                        );
                    }
                }
            }
        }

        // Confirmation expiry is checked with the injected clock only; no
        // hidden wall clock and no persistence across invocations.
        let confirmed_at = self.clock.now();
        let ttl_ms =
            i64::try_from(self.config.write_confirmation_ttl.as_millis()).unwrap_or(i64::MAX);
        if confirmed_at
            .as_millis()
            .saturating_sub(started_at.as_millis())
            > ttl_ms
        {
            let _ = confirmation.expire();
            return self.finish_report_failure(
                &request,
                &base,
                WriteStatus::NeedsPreview,
                WriteErrorCode::ConfirmationExpired,
                None,
                wallet_sol_balance,
                run,
            );
        }

        self.run_execution(
            &request,
            &base,
            &final_plan,
            &preview,
            signer_public_key,
            wallet_sol_balance,
            self.config.write_confirmation_ttl,
            run,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn run_execution(
        &mut self,
        request: &WriteHostRequest,
        base: &ReportBase,
        plan: &TransactionPlan,
        _preview: &Preview,
        signer_public_key: SignerPublicKey,
        wallet_sol_balance: Option<u64>,
        confirmation_ttl: Duration,
        run: &mut WriteRun,
    ) -> HostStatus {
        let _ = confirmation_ttl;
        let mut execution = ExecutionTask::new(signer_public_key.clone());
        let _ = execution.state();
        let fee_payer = AccountId::new(base.wallet.as_str());
        let max_blockhash_attempts = self.config.retry_policy.max_attempts().max(1);
        let mut blockhash_attempts = 0usize;
        let compiled = loop {
            blockhash_attempts += 1;
            let blockhash = match self.tasks.latest_blockhash() {
                Ok(blockhash) => blockhash,
                Err(code) => {
                    let _ = execution.advance(ExecutionEvent::CompileFailed(code));
                    return self.finish_report_failure(
                        request,
                        base,
                        WriteStatus::FailedBeforeSignature,
                        code,
                        None,
                        wallet_sol_balance,
                        run,
                    );
                }
            };
            let compile_task = CompileTransactionTask::descriptor();
            run.record_task(&compile_task);
            let compiled_result = self.tasks.compile_transaction(
                compile_task,
                CompileRequest {
                    plan: plan.clone(),
                    fee_payer: fee_payer.clone(),
                    recent_blockhash: blockhash.blockhash.clone(),
                    lookup_tables: Vec::new(),
                },
            );
            let (message, digest) = match compiled_result {
                Ok(compiled) => compiled,
                Err(code) => {
                    let _ = execution.advance(ExecutionEvent::CompileFailed(code));
                    return self.finish_report_failure(
                        request,
                        base,
                        WriteStatus::FailedBeforeSignature,
                        code,
                        None,
                        wallet_sol_balance,
                        run,
                    );
                }
            };
            let _ = execution.advance(ExecutionEvent::PlanCompiled);
            let simulate_task = SimulateTransactionTask::descriptor();
            run.record_task(&simulate_task);
            let simulation = self.tasks.simulate_transaction(simulate_task, &message);
            match simulation {
                Ok(SimulationOutcome::Passed { .. }) => {
                    let _ = execution.advance(ExecutionEvent::SimulationPassed);
                    break (message, digest, blockhash);
                }
                Ok(SimulationOutcome::Failed { error, .. }) => {
                    if error == WriteErrorCode::BlockhashExpired
                        && blockhash_attempts < max_blockhash_attempts
                    {
                        continue;
                    }
                    if error == WriteErrorCode::BoundsExceeded {
                        let _ = execution.advance(ExecutionEvent::SimulationChangedOutsideBounds);
                    } else {
                        let _ = execution.advance(ExecutionEvent::SimulationRejected(error));
                    }
                    return self.finish_report_failure(
                        request,
                        base,
                        if error == WriteErrorCode::BoundsExceeded {
                            WriteStatus::NeedsPreview
                        } else {
                            WriteStatus::SimulationFailed
                        },
                        error,
                        None,
                        wallet_sol_balance,
                        run,
                    );
                }
                Err(code) => {
                    let _ = execution.advance(ExecutionEvent::SimulationRejected(code));
                    return self.finish_report_failure(
                        request,
                        base,
                        WriteStatus::SimulationFailed,
                        code,
                        None,
                        wallet_sol_balance,
                        run,
                    );
                }
            }
        };
        let (message, digest, blockhash) = compiled;
        let _ = digest;
        let fee_lamports = self.tasks.fee_for_message(&message);

        // Sign exactly once with the confirmed wallet key.
        let sign_task = SignMessageTask::descriptor();
        run.record_task(&sign_task);
        let expected_signer = SignerPublicKey::from_bytes(base.wallet.bytes());
        let context = format!(
            "{}:{}:{}",
            request.operation.as_str(),
            base.preview_digest
                .map(|digest| digest.to_hex())
                .unwrap_or_default(),
            "kamino-write-v1"
        );
        let signed_message = match self.tasks.sign_message(
            sign_task,
            RequestId(format!("{}-sign", request.request_id.0)),
            &message,
            &context,
            &expected_signer,
        ) {
            Ok(signed) => signed,
            Err(code) => {
                if code == WriteErrorCode::SignerIdentityMismatch {
                    let _ = execution.advance(ExecutionEvent::IdentityMismatch);
                } else if matches!(
                    code,
                    WriteErrorCode::SignerUnavailable
                        | WriteErrorCode::SignerProviderUnsupported
                        | WriteErrorCode::HardwareSignerUnavailable
                ) {
                    let _ = execution.advance(ExecutionEvent::SignerUnavailable(code));
                } else {
                    let _ = execution.advance(ExecutionEvent::SignerRejected(code));
                }
                return self.finish_report_failure(
                    request,
                    base,
                    WriteStatus::FailedBeforeSignature,
                    code,
                    None,
                    wallet_sol_balance,
                    run,
                );
            }
        };
        if signed_message.signer_public_key() != &expected_signer
            || signed_message.signer_public_key() != &signer_public_key
        {
            let _ = execution.advance(ExecutionEvent::IdentityMismatch);
            return self.finish_report_failure(
                request,
                base,
                WriteStatus::FailedBeforeSignature,
                WriteErrorCode::SignerIdentityMismatch,
                None,
                wallet_sol_balance,
                run,
            );
        }
        let signature = signed_message.signature();
        let assemble = self.tasks.assemble_signed_transaction(AssembleRequest {
            unsigned_message: message.clone(),
            signature,
            signer_public_key: signed_message.signer_public_key().clone(),
            expected_fee_payer: fee_payer.clone(),
        });
        let signed_transaction = match assemble {
            Ok(signed) => signed,
            Err(code) => {
                let _ = execution.advance(ExecutionEvent::SignerRejected(code));
                return self.finish_report_failure(
                    request,
                    base,
                    WriteStatus::FailedBeforeSignature,
                    code,
                    Some(signature),
                    wallet_sol_balance,
                    run,
                );
            }
        };
        let _ = execution.advance(ExecutionEvent::SignatureReceived {
            signature,
            signer_public_key: signed_message.signer_public_key().clone(),
        });

        // Signed bytes are frozen. Check blockhash expiry before broadcast; an
        // expired signed transaction is never sent or re-signed.
        match self.tasks.block_height() {
            Ok(height) if height > blockhash.last_valid_block_height => {
                let _ = execution.advance(ExecutionEvent::ExpiredBeforeBroadcast);
                return self.finish_report_failure(
                    request,
                    base,
                    WriteStatus::NotConfirmed,
                    WriteErrorCode::ExpiredBeforeBroadcast,
                    Some(signature),
                    wallet_sol_balance,
                    run,
                );
            }
            Ok(_) => {}
            Err(_) => {
                let _ = execution.advance(ExecutionEvent::ExpiredBeforeBroadcast);
                return self.finish_report_failure(
                    request,
                    base,
                    WriteStatus::NotConfirmed,
                    WriteErrorCode::BlockhashExpired,
                    Some(signature),
                    wallet_sol_balance,
                    run,
                );
            }
        }

        let submit_task = SubmitTransactionTask::descriptor();
        run.record_task(&submit_task);
        match self
            .tasks
            .submit_transaction(submit_task, &signed_transaction)
        {
            Ok(SendOutcome::Accepted {
                signature: submitted,
            }) => {
                let _ = execution.advance(ExecutionEvent::SubmitAccepted(submitted));
            }
            Ok(SendOutcome::DuplicateAccepted {
                signature: submitted,
            }) => {
                let _ = execution.advance(ExecutionEvent::SubmitAccepted(submitted));
                let _ = execution.advance(ExecutionEvent::DuplicateAccepted);
            }
            Ok(SendOutcome::Rejected { code }) => {
                let _ = execution.advance(ExecutionEvent::SubmitRejected(code));
                return self.finish_report_failure(
                    request,
                    base,
                    WriteStatus::FailedBeforeBroadcast,
                    code,
                    Some(signature),
                    wallet_sol_balance,
                    run,
                );
            }
            Err(WriteErrorCode::SubmitUnknown) => {
                let _ = execution.advance(ExecutionEvent::SubmitAmbiguous);
            }
            Err(code) => {
                let _ = execution.advance(ExecutionEvent::SubmitRejected(code));
                return self.finish_report_failure(
                    request,
                    base,
                    WriteStatus::FailedBeforeBroadcast,
                    code,
                    Some(signature),
                    wallet_sol_balance,
                    run,
                );
            }
        }

        // Bounded status loop and same-bytes resend schedule, both driven by
        // injected clock/sleeper and outside every state table.
        let max_status_attempts = self.config.write_status_attempts.max(1);
        let mut resend_attempts_left = self.config.write_resend_attempts;
        let mut status_attempts = 0usize;
        let mut last_slot: Option<Slot> = None;
        loop {
            if matches!(
                execution.state(),
                write_execution_flow::State::Confirmed
                    | write_execution_flow::State::Failed
                    | write_execution_flow::State::NotConfirmed
                    | write_execution_flow::State::FailedBeforeBroadcast
                    | write_execution_flow::State::FailedBeforeSignature
            ) {
                break;
            }
            status_attempts += 1;
            if status_attempts > 1 {
                self.sleep_bounded(self.backoff_for_attempt(status_attempts - 2));
            }
            let status_task = CheckSignatureStatusTask::descriptor();
            run.record_task(&status_task);
            let status = self.tasks.signature_status(status_task, &signature);
            match status {
                Ok(SignatureStatus::Confirmed { slot, .. })
                | Ok(SignatureStatus::Finalized { slot, .. }) => {
                    last_slot = Some(slot);
                    let _ = execution.advance(ExecutionEvent::StatusConfirmed { slot });
                    break;
                }
                Ok(SignatureStatus::Processed { slot, .. }) => {
                    last_slot = Some(slot);
                }
                Ok(SignatureStatus::Failed { slot, error }) => {
                    last_slot = Some(slot);
                    let _ = execution.advance(ExecutionEvent::StatusFailed(error));
                    break;
                }
                Ok(SignatureStatus::NotFound) | Ok(SignatureStatus::Unknown { .. }) | Err(_) => {
                    let block_expired = matches!(
                        self.tasks.block_height(),
                        Ok(height) if height > blockhash.last_valid_block_height
                    );
                    if block_expired {
                        if execution.state() == write_execution_flow::State::Submitted {
                            let _ = execution.advance(ExecutionEvent::StatusAbsent);
                        }
                        let _ = execution.advance(ExecutionEvent::ExpiredWithoutStatus);
                        break;
                    }
                    if execution.state() == write_execution_flow::State::Submitted {
                        let _ = execution.advance(ExecutionEvent::StatusAbsent);
                    }
                    if resend_attempts_left > 0
                        && execution.state() == write_execution_flow::State::SubmittedUnknown
                    {
                        resend_attempts_left -= 1;
                        self.sleep_bounded(self.backoff_for_attempt(0));
                        run.record_task(&submit_task);
                        match self.tasks.resend_transaction(&signed_transaction) {
                            Ok(SendOutcome::Accepted { .. })
                            | Ok(SendOutcome::DuplicateAccepted { .. }) => {
                                let _ = execution.advance(ExecutionEvent::ResendSameBytes);
                            }
                            Ok(SendOutcome::Rejected {
                                code: WriteErrorCode::BlockhashExpired,
                            }) => {
                                let _ = execution.advance(ExecutionEvent::ExpiredWithoutStatus);
                                break;
                            }
                            Ok(SendOutcome::Rejected { code }) => {
                                let _ = execution.advance(ExecutionEvent::StatusFailed(code));
                                break;
                            }
                            Err(code) if code != WriteErrorCode::SubmitUnknown => {
                                let _ = execution.advance(ExecutionEvent::StatusFailed(code));
                                break;
                            }
                            Err(_) => {}
                        }
                    }
                }
            }
            if status_attempts >= max_status_attempts {
                if execution.state() == write_execution_flow::State::Submitted {
                    let _ = execution.advance(ExecutionEvent::StatusAbsent);
                }
                break;
            }
        }

        let signature_for_report = Some(signature);
        match execution.state() {
            write_execution_flow::State::Confirmed => {
                let now = self.clock.now();
                let created = matches!(
                    base.resolution,
                    Some(ObligationResolution::CreateNew { .. })
                );
                let report = build_report(
                    base,
                    WriteStatus::Confirmed,
                    signature_for_report,
                    execution.slot().or(last_slot),
                    Some(now),
                    None,
                    created,
                    fee_lamports,
                    wallet_sol_balance,
                );
                run.report = Some(report.clone());
                if !self.emit_report(&report, request.mode, run) {
                    return HostStatus::OutputFailed;
                }
                HostStatus::Reported
            }
            write_execution_flow::State::Failed => {
                let code = execution
                    .last_error()
                    .unwrap_or(WriteErrorCode::SimulationFailed);
                self.finish_report_failure(
                    request,
                    base,
                    WriteStatus::Failed,
                    code,
                    signature_for_report,
                    wallet_sol_balance,
                    run,
                )
            }
            write_execution_flow::State::NotConfirmed => {
                let code = execution
                    .last_error()
                    .unwrap_or(WriteErrorCode::NotConfirmed);
                self.finish_report_failure(
                    request,
                    base,
                    WriteStatus::NotConfirmed,
                    code,
                    signature_for_report,
                    wallet_sol_balance,
                    run,
                )
            }
            write_execution_flow::State::FailedBeforeBroadcast => {
                let code = execution
                    .last_error()
                    .unwrap_or(WriteErrorCode::SubmitRejected);
                self.finish_report_failure(
                    request,
                    base,
                    WriteStatus::FailedBeforeBroadcast,
                    code,
                    signature_for_report,
                    wallet_sol_balance,
                    run,
                )
            }
            write_execution_flow::State::FailedBeforeSignature => {
                let code = execution
                    .last_error()
                    .unwrap_or(WriteErrorCode::ContractViolation);
                self.finish_report_failure(
                    request,
                    base,
                    WriteStatus::FailedBeforeSignature,
                    code,
                    signature_for_report,
                    wallet_sol_balance,
                    run,
                )
            }
            write_execution_flow::State::Submitted
            | write_execution_flow::State::SubmittedUnknown
            | write_execution_flow::State::Signed
            | write_execution_flow::State::AwaitingSignature
            | write_execution_flow::State::Simulating
            | write_execution_flow::State::Ready
            | write_execution_flow::State::NeedsPreview => self.finish_report_failure(
                request,
                base,
                WriteStatus::SubmittedUnknown,
                WriteErrorCode::SubmitUnknown,
                signature_for_report,
                wallet_sol_balance,
                run,
            ),
        }
    }

    fn backoff_for_attempt(&self, retry_index: usize) -> Duration {
        let initial = self.config.retry_policy.initial_backoff();
        let max = self.config.retry_policy.max_backoff();
        let shift = u32::try_from(retry_index.min(31)).unwrap_or(31);
        let multiplier = 1u32.checked_shl(shift).unwrap_or(u32::MAX);
        initial.checked_mul(multiplier).unwrap_or(max).min(max)
    }

    fn sleep_bounded(&self, duration: Duration) {
        if duration.is_zero() {
            return;
        }
        if let Some(sleeper) = self.sleeper {
            sleeper.sleep(duration);
        } else {
            std::thread::sleep(duration);
        }
    }

    fn emit_preview(&mut self, preview: &Preview, mode: OutputMode, run: &mut WriteRun) -> bool {
        let task = ProjectWriteOutputTask::descriptor();
        run.record_task(&task);
        let result = self
            .tasks
            .project_write_preview(task, preview.clone(), mode);
        self.emit_rendered(result, run)
    }

    fn emit_report(&mut self, report: &WriteReport, mode: OutputMode, run: &mut WriteRun) -> bool {
        let task = ProjectWriteOutputTask::descriptor();
        run.record_task(&task);
        let result = self.tasks.project_write_report(task, report.clone(), mode);
        self.emit_rendered(result, run)
    }

    fn emit_rendered(&mut self, result: ProcessResult<RenderedOutput>, run: &mut WriteRun) -> bool {
        let rendered = match result {
            ProcessResult::Completed(rendered) => rendered,
            ProcessResult::Refused(error)
            | ProcessResult::Unavailable(error)
            | ProcessResult::Failed(error) => {
                run.contract_errors.push(error);
                return false;
            }
        };
        run.rendered = Some(rendered.clone());
        run.lifecycle.acquire("output-task");
        let write_result = self.io.write_output(&rendered);
        run.lifecycle.release_one();
        match write_result {
            ProcessResult::Completed(()) => {
                run.output_written = true;
                true
            }
            ProcessResult::Refused(error)
            | ProcessResult::Unavailable(error)
            | ProcessResult::Failed(error) => {
                run.contract_errors.push(error);
                false
            }
        }
    }

    fn finish_refused(
        &mut self,
        request: &WriteHostRequest,
        base: &ReportBase,
        code: WriteErrorCode,
        run: &mut WriteRun,
    ) -> HostStatus {
        self.finish_report_failure(request, base, WriteStatus::Refused, code, None, None, run)
    }

    #[allow(clippy::too_many_arguments)]
    fn finish_report_failure(
        &mut self,
        request: &WriteHostRequest,
        base: &ReportBase,
        status: WriteStatus,
        code: WriteErrorCode,
        signature: Option<SignatureBytes>,
        wallet_sol_balance: Option<u64>,
        run: &mut WriteRun,
    ) -> HostStatus {
        let report = build_report(
            base,
            status,
            signature,
            None,
            None,
            Some(code),
            false,
            None,
            wallet_sol_balance,
        );
        run.report = Some(report.clone());
        if !self.emit_report(&report, request.mode, run) {
            return HostStatus::OutputFailed;
        }
        HostStatus::Reported
    }
}

fn validate_signer_identity(
    identity: &SignerIdentity,
    wallet: &WalletAddress,
) -> Result<(), WriteErrorCode> {
    use kamino_agent_data::signer::SignerProvider;
    if identity.provider() != SignerProvider::OpenSsl {
        return Err(WriteErrorCode::SignerProviderUnsupported);
    }
    if identity.signer_public_key().as_str() != wallet.as_str() {
        return Err(WriteErrorCode::SignerIdentityMismatch);
    }
    Ok(())
}

fn finalize_quote(quote: &CollateralQuote) -> Result<CollateralQuote, WriteErrorCode> {
    match quote {
        CollateralQuote::Deposit {
            requested_liquidity,
            actual_liquidity,
            minted_collateral,
            liquidity_decimals,
            collateral_decimals,
            ..
        } => CollateralQuote::deposit(
            *requested_liquidity,
            *actual_liquidity,
            *minted_collateral,
            *liquidity_decimals,
            *collateral_decimals,
            *actual_liquidity,
            *actual_liquidity,
        )
        .map_err(|_| WriteErrorCode::ContractViolation),
        CollateralQuote::Withdraw {
            collateral,
            expected_liquidity,
            liquidity_decimals,
            collateral_decimals,
            projected_ltv,
            projected_health,
            closes_obligation,
            ..
        } => CollateralQuote::withdraw(
            *collateral,
            *expected_liquidity,
            *liquidity_decimals,
            *collateral_decimals,
            *expected_liquidity,
            *expected_liquidity,
            projected_ltv.clone(),
            projected_health.clone(),
            *closes_obligation,
        )
        .map_err(|_| WriteErrorCode::ContractViolation),
    }
}

fn quote_bounds_of(quote: &CollateralQuote) -> QuoteBounds {
    match quote {
        CollateralQuote::Deposit { bounds, .. } | CollateralQuote::Withdraw { bounds, .. } => {
            *bounds
        }
    }
}
