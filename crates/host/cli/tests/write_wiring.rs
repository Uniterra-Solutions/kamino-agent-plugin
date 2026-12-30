//! Host wiring tests for the read-only Host route.
#![allow(dead_code)]

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::Duration;

use uniclaviger_component_positions_query::query_task::{
    QueryReply, QueryTaskInput, QueryTaskOutcome,
};
use uniclaviger_component_task_contract::contracts::*;
use uniclaviger_component_wallet_binding::binding_task::{
    BindingTaskInput, BindingTaskOutcome, BindingTaskReport, UnbindBindingInput,
    UnbindBindingOutcome, ViewBindingInput, ViewBindingOutcome,
};
use uniclaviger_component_wallet_binding::{ValidateAddressInput, ValidateAddressOutcome};
use uniclaviger_data::contracts::*;
use uniclaviger_data::positions::{JSON_SCHEMA_VERSION, PAGE_VERSION};
use uniclaviger_data::shapes::*;
use uniclaviger_data::signer::{SignedMessage, SignerIdentity};
use uniclaviger_data::write::*;
use uniclaviger_host::{
    FixedClock, Host, HostCommand, HostConfig, HostIo, HostRequest, HostRetryPolicy, HostSleeper,
    HostStatus, HostTasks,
};
use uniclaviger_store::{
    CommitBindingOutcome, ReadBindingOutcome, StoreReadOutcome, StoreTaskOutcome,
};
use uniclaviger_terminal::WriteConfirmationAnswer;
use uniclaviger_tx_submit::{SendOutcome, SignatureStatus};

const WALLET: &str = "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a";
const NOW: i64 = 1_700_000_000_000;

fn wallet() -> WalletAddress {
    WalletAddress::parse(WALLET).unwrap()
}

struct ScriptedWriteTasks {
    calls: Vec<&'static str>,
    binding_outcomes: VecDeque<BindingTaskOutcome>,
    view_outcomes: VecDeque<ViewBindingOutcome>,
    output_results: VecDeque<ProcessResult<RenderedOutput>>,
    read_only_output_requested: Vec<OutputRequest>,
}

impl ScriptedWriteTasks {
    fn new() -> Self {
        Self {
            calls: Vec::new(),
            binding_outcomes: VecDeque::new(),
            view_outcomes: VecDeque::new(),
            output_results: VecDeque::new(),
            read_only_output_requested: Vec::new(),
        }
    }

    fn record(&mut self, name: &'static str) {
        self.calls.push(name);
    }

    fn write_call_count(&self) -> usize {
        self.calls.len()
    }
}

impl HostTasks for ScriptedWriteTasks {
    fn binding_task(&mut self, _input: BindingTaskInput) -> BindingTaskOutcome {
        self.binding_outcomes
            .pop_front()
            .unwrap_or(BindingTaskOutcome::BindingReadRequired)
    }

    fn view_binding(&mut self, _input: ViewBindingInput) -> ViewBindingOutcome {
        self.view_outcomes
            .pop_front()
            .expect("usage view route scripts ViewBindingOutcome values")
    }

    fn unbind_binding(&mut self, _input: UnbindBindingInput) -> UnbindBindingOutcome {
        unreachable!("write wiring harness never dispatches unbind tasks")
    }

    fn query_task(&mut self, _task: TaskDescriptor, _input: QueryTaskInput) -> QueryTaskOutcome {
        unreachable!("read-only view route must not enter query task")
    }

    fn query_task_intruder(&mut self, _task: TaskDescriptor, _reply: QueryReply) -> SafeError {
        SafeError::new(SafeErrorCode::ContractViolation, "unused")
    }

    fn validate_address(&mut self, _input: ValidateAddressInput) -> ValidateAddressOutcome {
        ValidateAddressOutcome::Succeeded(wallet())
    }

    fn read_binding(&mut self, _input: Scope) -> StoreReadOutcome {
        StoreReadOutcome::new(ReadBindingOutcome::Binding(Binding::bound(
            Revision(1),
            wallet(),
        )))
    }

    fn confirm_rebind(&mut self, _input: RebindConfirmation) -> ProcessResult<ConfirmationOutcome> {
        ProcessResult::Failed(SafeError::new(SafeErrorCode::ContractViolation, "unused"))
    }

    fn store_binding(&mut self, _input: ConditionalWriteProposal) -> StoreTaskOutcome {
        StoreTaskOutcome::new(CommitBindingOutcome::NotSubmitted(SafeError::new(
            SafeErrorCode::ContractViolation,
            "unused",
        )))
    }

    fn collect_portfolio(
        &mut self,
        _task: TaskDescriptor,
        _input: PortfolioReadRequest,
    ) -> ExternalEvidence {
        unreachable!("read-only view route must not call external portfolio source")
    }

    fn collect_klend(
        &mut self,
        _task: TaskDescriptor,
        _input: KlendReadRequest,
    ) -> ExternalEvidence {
        unreachable!("read-only view route must not call KLend source")
    }

    fn collect_metrics(
        &mut self,
        _task: TaskDescriptor,
        _input: MetricsReadRequest,
    ) -> ExternalEvidence {
        unreachable!("read-only view route must not call metrics source")
    }

    fn project_output(
        &mut self,
        _task: TaskDescriptor,
        input: OutputRequest,
    ) -> ProcessResult<RenderedOutput> {
        self.read_only_output_requested.push(input);
        self.output_results.pop_front().unwrap_or_else(|| {
            ProcessResult::Completed(RenderedOutput {
                mode: OutputMode::Json,
                content: "scripted-read-output".to_string(),
            })
        })
    }

    fn signer_identity(
        &mut self,
        _socket: &SignerSocketPath,
    ) -> Result<SignerIdentity, WriteErrorCode> {
        self.record("signer_identity");
        Err(WriteErrorCode::UnsupportedOperation)
    }

    fn sign_message(
        &mut self,
        _task: TaskDescriptor,
        _request_id: RequestId,
        _message: &UnsignedMessage,
        _context: &str,
        _expected_signer: &SignerPublicKey,
    ) -> Result<SignedMessage, WriteErrorCode> {
        self.record("sign_message");
        Err(WriteErrorCode::UnsupportedOperation)
    }

    fn assemble_signed_transaction(
        &mut self,
        _request: uniclaviger_solana_tx::AssembleRequest,
    ) -> Result<SignedTransaction, WriteErrorCode> {
        self.record("assemble_signed_transaction");
        Err(WriteErrorCode::UnsupportedOperation)
    }

    fn submit_transaction(
        &mut self,
        _task: TaskDescriptor,
        _signed: &SignedTransaction,
    ) -> Result<SendOutcome, WriteErrorCode> {
        self.record("submit_transaction");
        Err(WriteErrorCode::UnsupportedOperation)
    }

    fn resend_transaction(
        &mut self,
        _signed: &SignedTransaction,
    ) -> Result<SendOutcome, WriteErrorCode> {
        self.record("resend_transaction");
        Err(WriteErrorCode::UnsupportedOperation)
    }

    fn signature_status(
        &mut self,
        _task: TaskDescriptor,
        _signature: &SignatureBytes,
    ) -> Result<SignatureStatus, WriteErrorCode> {
        self.record("signature_status");
        Err(WriteErrorCode::UnsupportedOperation)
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
        .with_signer_socket(SignerSocketPath::parse("/tmp/uniclaviger-test-sign.sock").unwrap())
        .with_write_attempts(3, 2)
        .with_write_confirmation_ttl(Duration::from_secs(300))
        .with_retry_policy(HostRetryPolicy::new(
            2,
            Duration::from_millis(10),
            Duration::from_millis(50),
        ))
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
    tasks.view_outcomes.extend([
        ViewBindingOutcome::ReadRequired,
        ViewBindingOutcome::Found(BindingTaskReport {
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
    assert!(tasks.calls.is_empty());
}
