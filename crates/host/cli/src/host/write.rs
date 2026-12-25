//! Sealed legacy Host wiring for the two KLend collateral write commands.
//!
//! The legacy `WriteHostRequest` entry point now refuses before reading a
//! signer identity, prompting for confirmation, reading the clock, or
//! dispatching any RPC/task work. The request/outcome shapes stay frozen for
//! later position-management tasks; no legacy sign/submit path is reachable.

use kamino_agent_component_task_contract::contracts::*;
use kamino_agent_data::contracts::*;
use kamino_agent_data::shapes::*;
use kamino_agent_data::write::*;

use super::{Host, HostLifecycle, HostStatus};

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
        WriteErrorCode::UnsupportedOperation => {
            "Legacy write execution is sealed; no signer, confirmation or RPC call was attempted."
        }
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
impl Host<'_> {
    /// Run one legacy write command. Every request is refused before any
    /// signer, confirmation prompt or RPC call; no signature or submission can
    /// be produced through this path.
    pub fn run_write(&mut self, request: WriteHostRequest) -> WriteHostOutcome {
        let mut run = WriteRun::new();
        run.lifecycle.acquire("write-task");
        let base = ReportBase::new(&request, WalletAddress::from_bytes([0u8; 32]));
        let report = build_report(
            &base,
            WriteStatus::Refused,
            None,
            None,
            None,
            Some(WriteErrorCode::UnsupportedOperation),
            false,
            None,
            None,
        );
        run.report = Some(report.clone());
        let status = if self.emit_report(&report, request.mode, &mut run) {
            HostStatus::Reported
        } else {
            HostStatus::OutputFailed
        };
        run.lifecycle.shutdown();
        WriteHostOutcome {
            status,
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
}
