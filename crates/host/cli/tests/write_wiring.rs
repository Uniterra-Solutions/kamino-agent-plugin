//! Host wiring tests for the sealed legacy write commands.
//!
//! Asserts the legacy write entry refuses before any signer, confirmation or
//! RPC task call and that read-only Host routes never initialize write tasks.
#![allow(dead_code)]

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use kamino_agent_component_positions_query::query_task::{
    QueryReply, QueryTaskInput, QueryTaskOutcome,
};
use kamino_agent_component_task_contract::contracts::*;
use kamino_agent_component_wallet_binding::binding_task::{
    BindingTask, BindingTaskInput, BindingTaskOutcome, BindingTaskReport,
};
use kamino_agent_data::contracts::*;
use kamino_agent_data::positions::{JSON_SCHEMA_VERSION, PAGE_VERSION};
use kamino_agent_data::shapes::*;
use kamino_agent_data::signer::{
    SIGNER_PROTOCOL_VERSION, SignatureScheme, SignedMessage, SignerIdentity, SignerProvider,
    SignerState,
};
use kamino_agent_data::write::*;
use kamino_agent_host::{
    FixedClock, Host, HostCommand, HostConfig, HostIo, HostRequest, HostRetryPolicy, HostSleeper,
    HostStatus, HostTasks, KLEND_PROGRAM_ID, WriteHostOutcome, WriteHostRequest,
};
use kamino_agent_plugin_klend::{
    DepositPlanRequest, ObligationDiscoveryRequest, ObligationTargetRequest, ReserveTargetRequest,
    WithdrawPlanRequest,
};
use kamino_agent_plugin_solana_tx::{AssembleRequest, CompileRequest};
use kamino_agent_plugin_terminal::WriteConfirmationAnswer;
use kamino_agent_plugin_tx_submit::{Blockhash, SendOutcome, SignatureStatus};
use std::time::Duration;

const WALLET: &str = "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a";
const MARKET: &str = "7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF";
const OBLIGATION: &str = "FWNcAvZnAqR8LAjv7YSjKtRq9MYieuNvxXMseLZRqFNh";
const RESERVE: &str = "D6q6wuQSrifJKZYpR1M8R4YawnLDtDsMmWM1NbBmgJ59";
const MINT: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";
const NOW: i64 = 1_700_000_000_000;
const SLOT: u64 = 483_058_428;

fn wallet() -> WalletAddress {
    WalletAddress::parse(WALLET).unwrap()
}

fn signer_key() -> SignerPublicKey {
    SignerPublicKey::from_bytes(wallet().bytes())
}

fn identity() -> SignerIdentity {
    SignerIdentity::new(
        SIGNER_PROTOCOL_VERSION,
        SignatureScheme::Ed25519,
        signer_key(),
        vec![Network::MainnetBeta],
        SignerProvider::OpenSsl,
        SignerState::Unlocked,
    )
    .unwrap()
}

fn reserve_snapshot() -> ReserveSnapshot {
    ReserveSnapshot::new(
        AccountId::new(RESERVE),
        AccountId::new(MARKET),
        MintId(MINT.to_string()),
        MintId(MINT.to_string()),
        6,
        6,
        5_000_000_000,
        4_000_000_000,
        5_000_000_000,
        0,
        Some(10_000_000_000),
        None,
        1,
        false,
        false,
        false,
        Slot(SLOT),
    )
}

fn plan_for(intent: &WriteIntent) -> TransactionPlan {
    let (quote, amount_actual) = match (intent.operation(), intent.amount()) {
        (WriteOperation::DepositCollateral, AmountSpec::LiquidityBaseUnits(value)) => {
            let actual = value.saturating_sub(1).max(1);
            (
                CollateralQuote::deposit(value, actual, value / 3, 6, 6, 0, u64::MAX).unwrap(),
                actual,
            )
        }
        (WriteOperation::WithdrawCollateral, AmountSpec::CollateralBaseUnits(value)) => (
            CollateralQuote::withdraw(value, value * 2, 6, 6, 0, u64::MAX, None, None, false)
                .unwrap(),
            value * 2,
        ),
        (WriteOperation::WithdrawCollateral, AmountSpec::AllCollateral) => (
            CollateralQuote::withdraw(
                1_080_000_000,
                1_350_000_000,
                6,
                6,
                0,
                u64::MAX,
                None,
                None,
                true,
            )
            .unwrap(),
            1_350_000_000,
        ),
        _ => (
            CollateralQuote::deposit(1, 1, 1, 6, 6, 0, u64::MAX).unwrap(),
            1,
        ),
    };
    let _ = amount_actual;
    let instruction = InstructionPlan::new(
        match intent.operation() {
            WriteOperation::DepositCollateral => InstructionKind::DepositCollateralV2,
            WriteOperation::WithdrawCollateral => InstructionKind::WithdrawCollateralV2,
        },
        AccountId::new(KLEND_PROGRAM_ID),
        vec![AccountMetaPlan::new(AccountId::new(WALLET), true, true).unwrap()],
        vec![1, 2, 3],
    )
    .unwrap();
    TransactionPlan::new(
        vec![instruction],
        1_000_000,
        Vec::new(),
        quote,
        intent.obligation_resolution().clone(),
        intent.fee_bound(),
        Vec::new(),
        false,
    )
    .unwrap()
}

#[derive(Default)]
struct ScriptedCalls {
    names: Vec<&'static str>,
    discovery_requests: Vec<ObligationDiscoveryRequest>,
    obligation_requests: Vec<ObligationTargetRequest>,
    reserve_requests: Vec<ReserveTargetRequest>,
    deposit_requests: Vec<DepositPlanRequest>,
    withdraw_requests: Vec<WithdrawPlanRequest>,
    compile_requests: Vec<CompileRequest>,
    simulate_messages: Vec<UnsignedMessage>,
    sign_requests: Vec<(RequestId, Vec<u8>, String, SignerPublicKey)>,
    submit_signed: Vec<SignedTransaction>,
    resend_signed: Vec<SignedTransaction>,
    status_signatures: Vec<SignatureBytes>,
    preview_outputs: Vec<Preview>,
    report_outputs: Vec<WriteReport>,
}

struct ScriptedWriteTasks {
    calls: ScriptedCalls,
    identity: Option<SignerIdentity>,
    discovery_result: Option<Result<ObligationResolution, WriteErrorCode>>,
    reserve_result: Option<Result<ReserveSnapshot, WriteErrorCode>>,
    plan_result: Option<Result<TransactionPlan, WriteErrorCode>>,
    compile_result: Option<Result<(UnsignedMessage, MessageDigest), WriteErrorCode>>,
    simulate_result: Option<Result<SimulationOutcome, WriteErrorCode>>,
    sign_result: Option<Result<SignedMessage, WriteErrorCode>>,
    assemble_result: Option<Result<SignedTransaction, WriteErrorCode>>,
    submit_results: VecDeque<Result<SendOutcome, WriteErrorCode>>,
    resend_results: VecDeque<Result<SendOutcome, WriteErrorCode>>,
    status_results: VecDeque<Result<SignatureStatus, WriteErrorCode>>,
    block_height: Option<Result<u64, WriteErrorCode>>,
    // read-only path
    binding_outcomes: VecDeque<BindingTaskOutcome>,
    output_results: VecDeque<ProcessResult<RenderedOutput>>,
    read_only_output_requested: Vec<OutputRequest>,
    query_outcomes: VecDeque<QueryTaskOutcome>,
    query_starts: VecDeque<QueryTaskInput>,
}

impl ScriptedWriteTasks {
    fn new() -> Self {
        Self {
            calls: ScriptedCalls::default(),
            identity: Some(identity()),
            discovery_result: None,
            reserve_result: Some(Ok(reserve_snapshot())),
            plan_result: None,
            compile_result: None,
            simulate_result: Some(Ok(SimulationOutcome::passed(Some(1000)))),
            sign_result: None,
            assemble_result: None,
            submit_results: VecDeque::new(),
            resend_results: VecDeque::new(),
            status_results: VecDeque::new(),
            block_height: Some(Ok(900)),
            binding_outcomes: VecDeque::new(),
            output_results: VecDeque::new(),
            read_only_output_requested: Vec::new(),
            query_outcomes: VecDeque::new(),
            query_starts: VecDeque::new(),
        }
    }

    fn record(&mut self, name: &'static str) {
        self.calls.names.push(name);
    }

    fn write_call_count(&self) -> usize {
        self.calls.names.len()
    }
}

impl HostTasks for ScriptedWriteTasks {
    fn signer_identity(
        &mut self,
        _socket: &SignerSocketPath,
    ) -> Result<SignerIdentity, WriteErrorCode> {
        self.record("signer_identity");
        self.identity
            .clone()
            .ok_or(WriteErrorCode::SignerUnavailable)
    }

    fn discover_klend_obligations(
        &mut self,
        task: TaskDescriptor,
        request: ObligationDiscoveryRequest,
    ) -> Result<ObligationResolution, WriteErrorCode> {
        assert_eq!(task.kind, TaskKind::DiscoverKlendObligations);
        self.record("discover_klend_obligations");
        self.calls.discovery_requests.push(request);
        self.discovery_result.take().unwrap_or_else(|| {
            Ok(ObligationResolution::use_existing(AccountId::new(OBLIGATION)).unwrap())
        })
    }

    fn read_reserve_target(
        &mut self,
        task: TaskDescriptor,
        request: ReserveTargetRequest,
    ) -> Result<ReserveSnapshot, WriteErrorCode> {
        assert_eq!(task.kind, TaskKind::ReadObligationTarget);
        self.record("read_reserve_target");
        self.calls.reserve_requests.push(request);
        self.reserve_result
            .take()
            .unwrap_or_else(|| Ok(reserve_snapshot()))
    }

    fn read_obligation_target(
        &mut self,
        task: TaskDescriptor,
        request: ObligationTargetRequest,
    ) -> Result<ObligationSnapshot, WriteErrorCode> {
        assert_eq!(task.kind, TaskKind::ReadObligationTarget);
        self.record("read_obligation_target");
        self.calls.obligation_requests.push(request);
        Ok(ObligationSnapshot::new(
            AccountId::new(OBLIGATION),
            AccountId::new(MARKET),
            wallet(),
            Slot(SLOT),
            vec![ObligationDepositSnapshot::new(
                AccountId::new(RESERVE),
                1_000_000,
            )],
            Vec::new(),
            None,
            false,
        ))
    }

    fn read_rent_exemption(
        &mut self,
        bytes: u32,
        slot: Slot,
    ) -> Result<RentEstimate, WriteErrorCode> {
        self.record("read_rent_exemption");
        RentEstimate::new(1_000_000, bytes, slot)
            .map_err(|_| WriteErrorCode::RentEstimateUnavailable)
    }

    fn read_wallet_balance(&mut self, _wallet: &WalletAddress) -> Option<u64> {
        self.record("read_wallet_balance");
        Some(10_000_000_000)
    }

    fn plan_klend_deposit(
        &mut self,
        task: TaskDescriptor,
        request: DepositPlanRequest,
    ) -> Result<TransactionPlan, WriteErrorCode> {
        assert_eq!(task.kind, TaskKind::PlanKlendDepositCollateral);
        self.record("plan_klend_deposit");
        let plan = plan_for(&request.intent);
        self.calls.deposit_requests.push(request);
        self.plan_result.take().unwrap_or(Ok(plan))
    }

    fn plan_klend_withdraw(
        &mut self,
        task: TaskDescriptor,
        request: WithdrawPlanRequest,
    ) -> Result<TransactionPlan, WriteErrorCode> {
        assert_eq!(task.kind, TaskKind::PlanKlendWithdrawCollateral);
        self.record("plan_klend_withdraw");
        let plan = plan_for(&request.intent);
        self.calls.withdraw_requests.push(request);
        self.plan_result.take().unwrap_or(Ok(plan))
    }

    fn latest_blockhash(&mut self) -> Result<Blockhash, WriteErrorCode> {
        self.record("latest_blockhash");
        Ok(Blockhash {
            blockhash: "11111111111111111111111111111111".to_string(),
            last_valid_block_height: 1000,
            context_slot: Slot(SLOT),
        })
    }

    fn compile_transaction(
        &mut self,
        task: TaskDescriptor,
        request: CompileRequest,
    ) -> Result<(UnsignedMessage, MessageDigest), WriteErrorCode> {
        assert_eq!(task.kind, TaskKind::CompileTransaction);
        self.record("compile_transaction");
        self.calls.compile_requests.push(request);
        self.compile_result.take().unwrap_or_else(|| {
            Ok((
                UnsignedMessage::new(vec![1, 2, 3, 4]).unwrap(),
                MessageDigest::from_bytes([5u8; 32]),
            ))
        })
    }

    fn simulate_transaction(
        &mut self,
        task: TaskDescriptor,
        message: &UnsignedMessage,
    ) -> Result<SimulationOutcome, WriteErrorCode> {
        assert_eq!(task.kind, TaskKind::SimulateTransaction);
        self.record("simulate_transaction");
        self.calls.simulate_messages.push(message.clone());
        self.simulate_result
            .take()
            .unwrap_or_else(|| Ok(SimulationOutcome::passed(Some(1000))))
    }

    fn fee_for_message(&mut self, _message: &UnsignedMessage) -> Option<u64> {
        self.record("fee_for_message");
        Some(5_000)
    }

    fn sign_message(
        &mut self,
        task: TaskDescriptor,
        request_id: RequestId,
        message: &UnsignedMessage,
        context: &str,
        expected_signer: &SignerPublicKey,
    ) -> Result<SignedMessage, WriteErrorCode> {
        assert_eq!(task.kind, TaskKind::SignMessage);
        self.record("sign_message");
        self.calls.sign_requests.push((
            request_id.clone(),
            message.bytes().to_vec(),
            context.to_string(),
            expected_signer.clone(),
        ));
        self.sign_result.take().unwrap_or_else(|| {
            Ok(SignedMessage::new(
                request_id,
                SignatureBytes::from_bytes([7u8; 64]),
                signer_key(),
            )
            .unwrap())
        })
    }

    fn assemble_signed_transaction(
        &mut self,
        request: AssembleRequest,
    ) -> Result<SignedTransaction, WriteErrorCode> {
        self.record("assemble_signed_transaction");
        self.assemble_result.take().unwrap_or_else(|| {
            Ok(SignedTransaction::new(
                vec![1u8; 100],
                request.signature,
                MessageDigest::from_bytes([5u8; 32]),
            )
            .unwrap())
        })
    }

    fn submit_transaction(
        &mut self,
        task: TaskDescriptor,
        signed: &SignedTransaction,
    ) -> Result<SendOutcome, WriteErrorCode> {
        assert_eq!(task.kind, TaskKind::SubmitTransaction);
        self.record("submit_transaction");
        self.calls.submit_signed.push(signed.clone());
        self.submit_results.pop_front().unwrap_or_else(|| {
            Ok(SendOutcome::Accepted {
                signature: signed.signature(),
            })
        })
    }

    fn resend_transaction(
        &mut self,
        signed: &SignedTransaction,
    ) -> Result<SendOutcome, WriteErrorCode> {
        self.record("resend_transaction");
        self.calls.resend_signed.push(signed.clone());
        self.resend_results.pop_front().unwrap_or_else(|| {
            Ok(SendOutcome::Accepted {
                signature: signed.signature(),
            })
        })
    }

    fn signature_status(
        &mut self,
        task: TaskDescriptor,
        signature: &SignatureBytes,
    ) -> Result<SignatureStatus, WriteErrorCode> {
        assert_eq!(task.kind, TaskKind::CheckSignatureStatus);
        self.record("signature_status");
        self.calls.status_signatures.push(*signature);
        self.status_results
            .pop_front()
            .unwrap_or(Ok(SignatureStatus::Confirmed {
                slot: Slot(555),
                confirmations: Some(1),
            }))
    }

    fn block_height(&mut self) -> Result<u64, WriteErrorCode> {
        self.record("block_height");
        self.block_height.unwrap_or(Ok(900))
    }

    fn project_write_preview(
        &mut self,
        task: TaskDescriptor,
        preview: Preview,
        mode: OutputMode,
    ) -> ProcessResult<RenderedOutput> {
        assert_eq!(task.kind, TaskKind::ProjectWriteOutput);
        self.record("project_write_preview");
        self.calls.preview_outputs.push(preview);
        ProcessResult::Completed(RenderedOutput {
            mode,
            content: "scripted-preview".to_string(),
        })
    }

    fn project_write_report(
        &mut self,
        task: TaskDescriptor,
        report: WriteReport,
        mode: OutputMode,
    ) -> ProcessResult<RenderedOutput> {
        assert_eq!(task.kind, TaskKind::ProjectWriteOutput);
        self.record("project_write_report");
        self.calls.report_outputs.push(report);
        ProcessResult::Completed(RenderedOutput {
            mode,
            content: "scripted-report".to_string(),
        })
    }

    // ---- read-only paths (only used to prove no write task initialization) ----
    fn binding_task(
        &mut self,
        task: TaskDescriptor,
        _input: BindingTaskInput,
    ) -> BindingTaskOutcome {
        assert_eq!(task, BindingTask::descriptor());
        self.binding_outcomes.pop_front().unwrap()
    }

    fn query_task(&mut self, _task: TaskDescriptor, input: QueryTaskInput) -> QueryTaskOutcome {
        self.query_starts.push_back(input);
        self.query_outcomes.pop_front().unwrap()
    }

    fn query_task_intruder(&mut self, _task: TaskDescriptor, _reply: QueryReply) -> SafeError {
        SafeError::new(SafeErrorCode::ContractViolation, "not used")
    }

    fn validate_address(
        &mut self,
        _task: TaskDescriptor,
        _input: AddressCandidate,
    ) -> ProcessResult<WalletAddress> {
        ProcessResult::Completed(wallet())
    }

    fn read_binding(&mut self, _task: TaskDescriptor, _input: Scope) -> ProcessResult<Binding> {
        ProcessResult::Completed(Binding::bound(Revision(1), wallet()))
    }

    fn confirm_rebind(
        &mut self,
        _task: TaskDescriptor,
        _input: RebindConfirmation,
    ) -> ProcessResult<ConfirmationOutcome> {
        ProcessResult::Completed(ConfirmationOutcome::Confirmed)
    }

    fn store_binding(
        &mut self,
        _task: TaskDescriptor,
        _input: ConditionalWriteProposal,
    ) -> StoreWriteResult {
        StoreWriteResult::Applied(Revision(1))
    }

    fn collect_portfolio(
        &mut self,
        _task: TaskDescriptor,
        _input: PortfolioReadRequest,
    ) -> ExternalEvidence {
        unreachable!("read-only view does not collect portfolio")
    }

    fn collect_klend(
        &mut self,
        _task: TaskDescriptor,
        _input: KlendReadRequest,
    ) -> ExternalEvidence {
        unreachable!("read-only view does not collect klend")
    }

    fn collect_metrics(
        &mut self,
        _task: TaskDescriptor,
        _input: MetricsReadRequest,
    ) -> ExternalEvidence {
        unreachable!("read-only view does not collect metrics")
    }

    fn project_output(
        &mut self,
        _task: TaskDescriptor,
        input: OutputRequest,
    ) -> ProcessResult<RenderedOutput> {
        self.read_only_output_requested.push(input.clone());
        self.output_results.pop_front().unwrap_or_else(|| {
            ProcessResult::Completed(RenderedOutput {
                mode: input.mode,
                content: "scripted-read-output".to_string(),
            })
        })
    }
}

struct ScriptedIo {
    outputs: Vec<RenderedOutput>,
    confirm_answer: Option<WriteConfirmationAnswer>,
    confirm_calls: usize,
}

impl ScriptedIo {
    fn new() -> Self {
        Self {
            outputs: Vec::new(),
            confirm_answer: None,
            confirm_calls: 0,
        }
    }
}

impl HostIo for ScriptedIo {
    fn read_address(&mut self) -> ProcessResult<AddressCandidate> {
        ProcessResult::Completed(AddressCandidate::from_input(WALLET.to_string()))
    }

    fn write_output(&mut self, rendered: &RenderedOutput) -> ProcessResult<()> {
        self.outputs.push(rendered.clone());
        ProcessResult::Completed(())
    }

    fn confirm_write(
        &mut self,
        _preview: &Preview,
        _mode: OutputMode,
    ) -> ProcessResult<WriteConfirmationAnswer> {
        self.confirm_calls += 1;
        ProcessResult::Completed(
            self.confirm_answer
                .unwrap_or(WriteConfirmationAnswer::RequiresDigest),
        )
    }
}

#[derive(Default)]
struct RecordingSleeper {
    sleeps: Rc<RefCell<Vec<Duration>>>,
}

impl HostSleeper for RecordingSleeper {
    fn sleep(&self, duration: Duration) {
        self.sleeps.borrow_mut().push(duration);
    }
}

fn config() -> HostConfig {
    HostConfig::standard()
        .with_signer_socket(SignerSocketPath::parse("/tmp/kamino-test-sign.sock").unwrap())
        .with_write_attempts(3, 2)
        .with_write_confirmation_ttl(Duration::from_secs(300))
        .with_retry_policy(HostRetryPolicy::new(
            2,
            Duration::from_millis(10),
            Duration::from_millis(50),
        ))
}

fn request(mode: OutputMode) -> WriteHostRequest {
    WriteHostRequest {
        request_id: RequestId("req-wiring-write".to_string()),
        scope: Scope::new("default", Network::MainnetBeta),
        operation: WriteOperation::DepositCollateral,
        mode,
        wallet: Some(wallet()),
        market: AccountId::new(MARKET),
        obligation: None,
        reserve: AccountId::new(RESERVE),
        amount: AmountSpec::LiquidityBaseUnits(1_000_001),
        confirm_digest: None,
    }
}

fn run(
    tasks: &mut ScriptedWriteTasks,
    io: &mut ScriptedIo,
    config: HostConfig,
    request: WriteHostRequest,
) -> WriteHostOutcome {
    let clock = FixedClock::new(Timestamp::from_millis(NOW));
    let sleeper = RecordingSleeper::default();
    let mut host = Host::new_with_sleeper(tasks, &clock, io, config, &sleeper);
    host.run_write(request)
}

#[test]
fn legacy_write_host_refuses_json_and_tty_before_signer_confirmation_or_rpc() {
    for (mode, digest, answer, wallet_present) in [
        (OutputMode::Json, None, None, true),
        (
            OutputMode::Text,
            None,
            Some(WriteConfirmationAnswer::Confirmed),
            true,
        ),
        (
            OutputMode::Json,
            Some(ConfirmationDigest::from_bytes([0x11u8; 32])),
            None,
            true,
        ),
        (OutputMode::Json, None, None, false),
    ] {
        let mut tasks = ScriptedWriteTasks::new();
        let mut io = ScriptedIo::new();
        io.confirm_answer = answer;
        let mut req = request(mode);
        req.confirm_digest = digest;
        if !wallet_present {
            req.wallet = None;
        }
        let outcome = run(&mut tasks, &mut io, config(), req);
        assert_eq!(outcome.status, HostStatus::Reported);
        assert!(outcome.preview.is_none(), "legacy path never previews");
        assert!(outcome.output_written);
        assert_eq!(io.outputs.len(), 1, "one refused report is emitted");
        assert_eq!(io.confirm_calls, 0, "no confirmation prompt is shown");
        let report = outcome.report.expect("refused report");
        assert_eq!(report.status(), WriteStatus::Refused);
        assert_eq!(
            report.error_code(),
            Some(WriteErrorCode::UnsupportedOperation)
        );
        assert!(report.signature().is_none());
        assert!(report.slot().is_none());
        assert_eq!(
            tasks.calls.names,
            vec!["project_write_report"],
            "only local report projection is allowed"
        );
        assert_eq!(
            outcome.task_order,
            vec![TaskKind::ProjectWriteOutput],
            "no signer, confirmation, compile, simulate or RPC task is entered"
        );
        assert!(tasks.calls.compile_requests.is_empty());
        assert!(tasks.calls.sign_requests.is_empty());
        assert!(tasks.calls.submit_signed.is_empty());
        assert!(tasks.calls.resend_signed.is_empty());
        assert!(tasks.calls.discovery_requests.is_empty());
        assert!(tasks.calls.obligation_requests.is_empty());
        assert!(tasks.calls.reserve_requests.is_empty());
        assert!(tasks.calls.deposit_requests.is_empty());
        assert!(tasks.calls.withdraw_requests.is_empty());
    }
}

#[test]
fn legacy_write_host_refuses_both_operations_before_any_task_or_signature() {
    for (operation, amount) in [
        (
            WriteOperation::DepositCollateral,
            AmountSpec::LiquidityBaseUnits(1_000_001),
        ),
        (
            WriteOperation::WithdrawCollateral,
            AmountSpec::AllCollateral,
        ),
    ] {
        let mut tasks = ScriptedWriteTasks::new();
        let mut io = ScriptedIo::new();
        io.confirm_answer = Some(WriteConfirmationAnswer::Confirmed);
        let mut req = request(OutputMode::Text);
        req.operation = operation;
        req.amount = amount;
        let outcome = run(&mut tasks, &mut io, config(), req);
        let report = outcome.report.expect("refused report");
        assert_eq!(report.status(), WriteStatus::Refused);
        assert_eq!(
            report.error_code(),
            Some(WriteErrorCode::UnsupportedOperation)
        );
        assert_eq!(report.operation(), operation);
        assert_eq!(io.confirm_calls, 0);
        assert!(outcome.preview.is_none());
        assert_eq!(tasks.calls.names, vec!["project_write_report"]);
        assert_eq!(tasks.calls.sign_requests.len(), 0);
        assert_eq!(tasks.write_call_count(), 1);
    }
}

#[test]
fn read_only_host_route_never_initializes_write_tasks() {
    let mut tasks = ScriptedWriteTasks::new();
    let mut io = ScriptedIo::new();
    let report = Report {
        schema_version: FormatVersion::new(JSON_SCHEMA_VERSION),
        command: CommandKind::ViewBinding,
        binding: Binding::bound(Revision(1), wallet()),
        scope: Some(Scope::new("default", Network::MainnetBeta)),
        target: None,
        observed_at: Timestamp::from_millis(NOW),
        slot_range: None,
        scope_version: PageVersion::new(PAGE_VERSION),
        status: Completeness::Complete,
        coverage: Coverage {
            sections: Vec::new(),
            accounts: Vec::new(),
            conflicts: Vec::new(),
            slot_range: None,
        },
        groups: Vec::new(),
        positions: Vec::new(),
        issues: Vec::new(),
    };
    tasks.binding_outcomes.extend([
        BindingTaskOutcome::BindingReadRequired,
        BindingTaskOutcome::ReportReady(BindingTaskReport {
            report,
            contract_errors: Vec::new(),
            store_write: None,
        }),
    ]);
    let clock = FixedClock::new(Timestamp::from_millis(NOW));
    let mut host = Host::new(&mut tasks, &clock, &mut io, config());
    let outcome = host.run(HostRequest {
        request_id: RequestId("req-read".to_string()),
        scope: Scope::new("default", Network::MainnetBeta),
        command: HostCommand::View,
        mode: OutputMode::Json,
    });
    assert_eq!(outcome.status, HostStatus::Reported);
    assert_eq!(
        tasks.write_call_count(),
        0,
        "no write task port was invoked"
    );
    assert!(tasks.calls.names.is_empty());
}
