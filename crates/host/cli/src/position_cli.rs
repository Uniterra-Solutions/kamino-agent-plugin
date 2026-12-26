//! Formal argv -> Host entry for the four v2 position-management commands.
//!
//! The module owns only CLI wiring: T04 grammar/endpoint parsing, the
//! execute-only `--signer-socket` selector, construction of the frozen T12
//! `HostPositionSession` with one immutable endpoint and its isolated
//! read/transaction transports, one invocation identity, output mode and exit
//! code. It performs no business decision, never prompts for confirmation and
//! never opens a signer socket outside the reviewed execution port.
#![allow(dead_code)]

use std::process::ExitCode;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use kamino_agent_component_task_contract::contracts::{
    PositionPlannerTask as PlannerDescriptor, ReadPositionSnapshotTask as ReadDescriptor,
    TaskContract,
};
use kamino_agent_data::contracts::OutputMode;
use kamino_agent_data::oracle::OraclePlanEvidence;
use kamino_agent_data::position::{
    PlannedPosition, PositionError, PositionFailure, PositionPlan, PositionPlanUsage,
    PositionPlanningInput, PositionReadInput, PositionRequest, PositionSnapshot,
    PositionTaskResult,
};
use kamino_agent_data::shapes::{AccountId, RequestId, Slot, Timestamp};
use kamino_agent_data::write::SignerSocketPath;
use kamino_agent_host::{
    HostClock, HostIo, HostPositionSession, HostRetryPolicy, HostSleeper, HostStatus, HostTasks,
    PositionHostOutcome, PositionHostRequest, PositionNonceSource, PositionPlannerPort,
    RealTaskRunner, SystemClock, TerminalHostIo,
};
use kamino_agent_plugin_klend::{KlendAccountSource, PositionPlannerTask as KlendPlannerTask};
use kamino_agent_plugin_rpc::{
    PositionReadEndpoint, RpcHttpRequest, RpcHttpResponse, RpcTransport, RpcTransportError,
};
use kamino_agent_plugin_store::LocalStore;
use kamino_agent_plugin_terminal::{
    ParsedPositionCommand, PositionParseOutcome, StdioTerminal, parse_position_argv,
    position_help_text, position_report_exit_code,
};
use kamino_agent_plugin_tx_submit::{
    RpcHttpRequest as TxHttpRequest, RpcHttpResponse as TxHttpResponse,
    RpcTransportError as TxTransportError, SolanaRpcTransport,
};

const POSITION_COMMANDS: [&str; 4] = [
    "deposit-collateral",
    "withdraw-collateral",
    "repay",
    "borrow",
];

/// True when the root binary must dispatch to the v2 position entry.
///
/// Only an explicit position command selects this entry. Bare `--help`/`-h`/
/// `help` and read/bind commands (including their `--help`) stay on the root
/// parser so their documented commands and behavior remain unchanged.
pub(super) fn is_position_invocation(args: &[String]) -> bool {
    args.iter()
        .any(|arg| POSITION_COMMANDS.contains(&arg.as_str()))
}

/// Terminal result of one CLI entry invocation. Syntax/help exits are explicit
/// text; a parsed invocation returns the Host outcome whose single rendered
/// document was written through the injected `HostIo`.
pub(super) enum CliTerminal {
    Exit {
        code: u8,
        stdout: String,
        stderr: String,
    },
    Hosted(PositionHostOutcome),
}

/// All isolated dependencies for one argv -> Host invocation. Tests inject the
/// T05 scripted transports, clock, store, planner, nonce and I/O; production
/// supplies the real adapters in the same shape.
pub(super) struct HostDependencies<'a> {
    pub(super) tasks: &'a mut dyn HostTasks,
    pub(super) clock: &'a dyn HostClock,
    pub(super) io: &'a mut dyn HostIo,
    pub(super) read_transport: Box<dyn RpcTransport>,
    pub(super) tx_transport: Box<dyn SolanaRpcTransport>,
    pub(super) retry_policy: HostRetryPolicy,
    pub(super) sleeper: Box<dyn HostSleeper>,
    pub(super) store: LocalStore,
    pub(super) planner: &'a mut dyn PositionPlannerPort,
    pub(super) nonce: &'a mut dyn PositionNonceSource,
    pub(super) request_id: RequestId,
}

/// All isolated dependencies for one production-shaped position CLI
/// invocation. The single selected endpoint and execute-only signer socket
/// are chosen by the shared argv parser before the reviewed production runner
/// is constructed.
pub(super) struct ProductionHostDependencies<'a> {
    pub(super) clock: &'a dyn HostClock,
    pub(super) io: &'a mut dyn HostIo,
    pub(super) read_transport: Box<dyn RpcTransport>,
    pub(super) tx_transport: Box<dyn SolanaRpcTransport>,
    pub(super) execution_write_transport: Box<dyn SolanaRpcTransport>,
    pub(super) retry_policy: HostRetryPolicy,
    pub(super) sleeper: Box<dyn HostSleeper>,
    pub(super) store: LocalStore,
}

enum ParsedCli {
    Help,
    Syntax(&'static str),
    Ready {
        parsed: ParsedPositionCommand,
        endpoint: PositionReadEndpoint,
        signer_socket: Option<SignerSocketPath>,
    },
}

const SIGNER_SOCKET_HELP: &str = "  --signer-socket <path>          execute-only Unix signer socket (overrides KAMINO_SIGNER_SOCKET)";

fn position_help_output() -> String {
    let mut text = position_help_text().trim_end().to_string();
    text.push('\n');
    text.push_str(SIGNER_SOCKET_HELP);
    text.push('\n');
    text
}

fn option_takes_value(arg: &str) -> bool {
    matches!(
        arg,
        "--market"
            | "--reserve"
            | "--obligation"
            | "--wallet"
            | "--liquidity-base-units"
            | "--collateral-base-units"
            | "--confirm-digest"
            | "--rpc-url"
            | "--config"
            | "--network"
    )
}

fn parse_invocation(
    argv: &[String],
    env_rpc_url: Option<&str>,
    env_signer_socket: Option<&str>,
) -> ParsedCli {
    if argv.first().is_some_and(|arg| arg == "help")
        || argv.iter().any(|arg| arg == "--help" || arg == "-h")
    {
        return ParsedCli::Help;
    }

    let mut residual = Vec::with_capacity(argv.len());
    let mut flag_socket: Option<SignerSocketPath> = None;
    let mut index = 0usize;
    while index < argv.len() {
        let arg = &argv[index];
        if arg == "--signer-socket" {
            if flag_socket.is_some() {
                return ParsedCli::Syntax("duplicate option");
            }
            let Some(value) = argv.get(index + 1) else {
                return ParsedCli::Syntax("missing signer socket path");
            };
            match SignerSocketPath::parse(value) {
                Ok(socket) => flag_socket = Some(socket),
                Err(_) => return ParsedCli::Syntax("invalid signer socket path"),
            }
            index += 2;
            continue;
        }
        residual.push(arg.clone());
        index += 1;
        if option_takes_value(arg) && index < argv.len() {
            residual.push(argv[index].clone());
            index += 1;
        }
    }

    let parsed = match parse_position_argv(&residual, env_rpc_url) {
        PositionParseOutcome::Help => return ParsedCli::Help,
        PositionParseOutcome::Syntax(error) => return ParsedCli::Syntax(error.message()),
        PositionParseOutcome::Parsed(parsed) => parsed,
    };
    let endpoint = match PositionReadEndpoint::parse(parsed.rpc_url()) {
        Ok(endpoint) => endpoint,
        Err(_) => return ParsedCli::Syntax("invalid mainnet RPC endpoint"),
    };
    let signer_socket = if parsed.request().mode().is_execute() {
        match flag_socket {
            Some(socket) => Some(socket),
            None => match env_signer_socket
                .map(str::trim)
                .filter(|value| !value.is_empty())
            {
                Some(text) => match SignerSocketPath::parse(text) {
                    Ok(socket) => Some(socket),
                    Err(_) => return ParsedCli::Syntax("invalid signer socket path"),
                },
                None => None,
            },
        }
    } else {
        // Simulate/default never resolves or opens a signer socket, even when
        // the flag or KAMINO_SIGNER_SOCKET is set.
        None
    };
    ParsedCli::Ready {
        parsed,
        endpoint,
        signer_socket,
    }
}

fn run_ready(
    parsed: ParsedPositionCommand,
    endpoint: PositionReadEndpoint,
    deps: HostDependencies<'_>,
) -> CliTerminal {
    let request = parsed.request().clone();
    let output_mode = parsed.output_mode();
    let mut session = HostPositionSession::new(
        deps.tasks,
        deps.clock,
        deps.io,
        endpoint,
        deps.read_transport,
        deps.tx_transport,
        deps.retry_policy,
        deps.sleeper,
        deps.store,
        deps.planner,
        deps.nonce,
    );
    let outcome = session.run(PositionHostRequest {
        request,
        request_id: deps.request_id,
        output_mode,
    });
    CliTerminal::Hosted(outcome)
}

/// Shared argv -> Host entry used by the offline CLI tests with an injected
/// task runner. The signer socket environment candidate is absent.
pub(super) fn run_with(
    argv: &[String],
    env_rpc_url: Option<&str>,
    deps: HostDependencies<'_>,
) -> CliTerminal {
    run_with_env(argv, env_rpc_url, None, deps)
}

/// Shared argv -> Host entry with an explicit signer-socket environment
/// candidate, used by offline grammar and isolation tests.
pub(super) fn run_with_env(
    argv: &[String],
    env_rpc_url: Option<&str>,
    env_signer_socket: Option<&str>,
    deps: HostDependencies<'_>,
) -> CliTerminal {
    match parse_invocation(argv, env_rpc_url, env_signer_socket) {
        ParsedCli::Help => CliTerminal::Exit {
            code: 0,
            stdout: position_help_output(),
            stderr: String::new(),
        },
        ParsedCli::Syntax(message) => CliTerminal::Exit {
            code: 2,
            stdout: String::new(),
            stderr: message.to_string(),
        },
        ParsedCli::Ready {
            parsed, endpoint, ..
        } => run_ready(parsed, endpoint, deps),
    }
}

/// Production-shaped argv -> Host entry. The same reviewed production
/// `RealTaskRunner` constructor enables D1 B execution with the one selected
/// endpoint, the same store, a write transport bound to that endpoint and the
/// execute-only signer socket (never set for simulate/default).
pub(super) fn run_production_with(
    argv: &[String],
    env_rpc_url: Option<&str>,
    env_signer_socket: Option<&str>,
    deps: ProductionHostDependencies<'_>,
) -> CliTerminal {
    match parse_invocation(argv, env_rpc_url, env_signer_socket) {
        ParsedCli::Help => CliTerminal::Exit {
            code: 0,
            stdout: position_help_output(),
            stderr: String::new(),
        },
        ParsedCli::Syntax(message) => CliTerminal::Exit {
            code: 2,
            stdout: String::new(),
            stderr: message.to_string(),
        },
        ParsedCli::Ready {
            parsed,
            endpoint,
            signer_socket,
        } => {
            let ProductionHostDependencies {
                clock,
                io,
                read_transport,
                tx_transport,
                execution_write_transport,
                retry_policy,
                sleeper,
                store,
            } = deps;
            let mut tasks = RealTaskRunner::production_d1_b(
                store.clone(),
                endpoint.clone(),
                execution_write_transport,
                signer_socket,
            );
            let mut planner = KlendPlannerAdapter;
            let mut nonce = ProductionNonce::new();
            let request_id = RequestId(format!("req-{}", clock.now().as_millis()));
            run_ready(
                parsed,
                endpoint,
                HostDependencies {
                    tasks: &mut tasks,
                    clock,
                    io,
                    read_transport,
                    tx_transport,
                    retry_policy,
                    sleeper,
                    store,
                    planner: &mut planner,
                    nonce: &mut nonce,
                    request_id,
                },
            )
        }
    }
}

pub(super) fn hosted_exit_code(outcome: &PositionHostOutcome) -> u8 {
    match outcome.status {
        HostStatus::Reported => outcome
            .report
            .as_ref()
            .map(position_report_exit_code)
            .unwrap_or(1),
        _ => 1,
    }
}

/// Host planner port backed by the single public K `PositionPlannerTask`
/// handle. The K plugin owns the T23 observed reader/planner registry and the
/// T24 simulation evidence build/validate; this adapter only forwards typed
/// answers across the crate boundary.
pub(super) struct KlendPlannerAdapter;

impl PositionPlannerPort for KlendPlannerAdapter {
    fn plan_position(
        &mut self,
        task: kamino_agent_component_task_contract::contracts::TaskDescriptor,
        input: (PositionRequest, PositionSnapshot),
    ) -> PositionTaskResult<PositionPlan> {
        let expected = PlannerDescriptor::descriptor();
        if task != expected {
            return PositionTaskResult::Failed(PositionFailure::new(PositionError::Write {
                code: kamino_agent_data::write::WriteErrorCode::ContractViolation,
            }));
        }
        // Transitional type-compatible adapter: the K plugin still exposes its
        // legacy planner entry until T33/T35 wire the oracle description and
        // decoding steps. The checked input requires explicit oracle evidence,
        // and the resulting bare plan is wrapped conservatively as
        // SimulationOnly so it can never become an implicitly authorized plan.
        let planning = match PositionPlanningInput::new(
            input.0,
            input.1,
            OraclePlanEvidence::NoExternalDecode,
        ) {
            Ok(planning) => planning,
            Err(_) => {
                return PositionTaskResult::Failed(PositionFailure::new(PositionError::Write {
                    code: kamino_agent_data::write::WriteErrorCode::ContractViolation,
                }));
            }
        };
        match KlendPlannerTask.plan_position(planning.request(), planning.snapshot()) {
            PositionTaskResult::Completed(plan) => {
                let planned = PlannedPosition::new(plan, PositionPlanUsage::SimulationOnly);
                PositionTaskResult::Completed(planned.plan().clone())
            }
            PositionTaskResult::Failed(failure) => PositionTaskResult::Failed(failure),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn read_observed(
        &mut self,
        task: kamino_agent_component_task_contract::contracts::TaskDescriptor,
        source: &mut dyn KlendAccountSource,
        request: PositionRequest,
        genesis_hash: AccountId,
        block_time: Option<Timestamp>,
        observed_at: Timestamp,
        caller_floor: Option<Slot>,
    ) -> PositionTaskResult<PositionSnapshot> {
        let expected = ReadDescriptor::descriptor();
        if task != expected {
            return PositionTaskResult::Failed(PositionFailure::new(PositionError::Write {
                code: kamino_agent_data::write::WriteErrorCode::ContractViolation,
            }));
        }
        let read_input = match PositionReadInput::new(request, caller_floor) {
            Ok(input) => input,
            Err(_) => {
                return PositionTaskResult::Failed(PositionFailure::new(PositionError::Write {
                    code: kamino_agent_data::write::WriteErrorCode::ContractViolation,
                }));
            }
        };
        KlendPlannerTask.read_observed(
            source,
            read_input.request(),
            genesis_hash,
            block_time,
            observed_at,
            read_input.caller_floor(),
        )
    }

    fn simulation_post_accounts(
        &mut self,
        task: kamino_agent_component_task_contract::contracts::TaskDescriptor,
        plan: &PositionPlan,
        snapshot: &PositionSnapshot,
        selection_review_slot: Option<Slot>,
        blockhash_context_slot: Slot,
    ) -> PositionTaskResult<(
        Slot,
        Vec<kamino_agent_data::position::PositionAccountSnapshot>,
    )> {
        let expected = kamino_agent_component_task_contract::contracts::SimulatePositionTransactionTask::descriptor().kind;
        if task.kind != expected {
            return PositionTaskResult::Failed(PositionFailure::new(PositionError::Write {
                code: kamino_agent_data::write::WriteErrorCode::ContractViolation,
            }));
        }
        let evidence = match KlendPlannerTask.build_simulation_evidence(
            plan,
            snapshot,
            selection_review_slot,
            blockhash_context_slot,
        ) {
            PositionTaskResult::Completed(evidence) => evidence,
            PositionTaskResult::Failed(failure) => return PositionTaskResult::Failed(failure),
        };
        match evidence.required_post_accounts() {
            PositionTaskResult::Completed(accounts) => {
                PositionTaskResult::Completed((evidence.minimum_slot(), accounts))
            }
            PositionTaskResult::Failed(failure) => PositionTaskResult::Failed(failure),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn validate_simulation(
        &mut self,
        task: kamino_agent_component_task_contract::contracts::TaskDescriptor,
        plan: &PositionPlan,
        snapshot: &PositionSnapshot,
        selection_review_slot: Option<Slot>,
        blockhash_context_slot: Slot,
        receipt: &kamino_agent_data::position::SimulationReceipt,
    ) -> PositionTaskResult<kamino_agent_data::position::SimulationReceipt> {
        let expected = kamino_agent_component_task_contract::contracts::SimulatePositionTransactionTask::descriptor().kind;
        if task.kind != expected {
            return PositionTaskResult::Failed(PositionFailure::new(PositionError::Write {
                code: kamino_agent_data::write::WriteErrorCode::ContractViolation,
            }));
        }
        let evidence = match KlendPlannerTask.build_simulation_evidence(
            plan,
            snapshot,
            selection_review_slot,
            blockhash_context_slot,
        ) {
            PositionTaskResult::Completed(evidence) => evidence,
            PositionTaskResult::Failed(failure) => return PositionTaskResult::Failed(failure),
        };
        KlendPlannerTask.validate_simulation_evidence(&evidence, receipt)
    }
}

/// Process-local monotonic nonce source bound to the Host clock value. The
/// nonce is public preview metadata, never secret material.
struct ProductionNonce {
    counter: u64,
}

impl ProductionNonce {
    fn new() -> Self {
        Self { counter: 0 }
    }
}

impl PositionNonceSource for ProductionNonce {
    fn next_nonce(&mut self, now: kamino_agent_data::shapes::Timestamp) -> String {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        self.counter = self.counter.wrapping_add(1);
        let value = ((now.as_millis() as u128).wrapping_shl(32))
            ^ u128::from(sequence)
            ^ u128::from(std::process::id());
        format!("{value:032x}")
    }
}

struct ProductionSleeper;

impl HostSleeper for ProductionSleeper {
    fn sleep(&self, duration: Duration) {
        std::thread::sleep(duration);
    }
}

struct UreqReadTransport {
    agent: ureq::Agent,
}

impl UreqReadTransport {
    fn new(timeout: Duration) -> Self {
        Self {
            agent: ureq::AgentBuilder::new()
                .redirects(0)
                .timeout_connect(timeout)
                .timeout_read(timeout)
                .timeout_write(timeout)
                .timeout(timeout)
                .build(),
        }
    }
}

impl RpcTransport for UreqReadTransport {
    fn post(&self, request: &RpcHttpRequest) -> Result<RpcHttpResponse, RpcTransportError> {
        match self
            .agent
            .post(&request.url)
            .set("Content-Type", "application/json")
            .send_string(&request.body)
        {
            Ok(response) => Ok(RpcHttpResponse {
                status: response.status(),
                body: response.into_string().unwrap_or_default(),
            }),
            Err(ureq::Error::Status(status, response)) => Ok(RpcHttpResponse {
                status,
                body: response.into_string().unwrap_or_default(),
            }),
            Err(_) => Err(RpcTransportError::ConnectionFailed),
        }
    }
}

struct UreqTxTransport {
    agent: ureq::Agent,
}

impl UreqTxTransport {
    fn new(timeout: Duration) -> Self {
        Self {
            agent: ureq::AgentBuilder::new()
                .redirects(0)
                .timeout_connect(timeout)
                .timeout_read(timeout)
                .timeout_write(timeout)
                .timeout(timeout)
                .build(),
        }
    }
}

impl SolanaRpcTransport for UreqTxTransport {
    fn post(&self, request: &TxHttpRequest) -> Result<TxHttpResponse, TxTransportError> {
        match self
            .agent
            .post(&request.url)
            .set("Content-Type", "application/json")
            .send_string(&request.body)
        {
            Ok(response) => Ok(TxHttpResponse {
                status: response.status(),
                body: response.into_string().unwrap_or_default(),
            }),
            Err(ureq::Error::Status(status, response)) => Ok(TxHttpResponse {
                status,
                body: response.into_string().unwrap_or_default(),
            }),
            Err(_) => Err(TxTransportError::ConnectionFailed),
        }
    }
}

/// Binary entry: collect argv/env, construct the production adapters and run
/// the shared argv -> Host entry exactly once.
pub(super) fn run_from_env() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let env_rpc = std::env::var("KAMINO_RPC_URL").ok();
    let env_signer_socket = std::env::var("KAMINO_SIGNER_SOCKET").ok();
    let parsed = match parse_invocation(&argv, env_rpc.as_deref(), env_signer_socket.as_deref()) {
        ParsedCli::Help => {
            print!("{}", position_help_output());
            return ExitCode::SUCCESS;
        }
        ParsedCli::Syntax(message) => {
            eprintln!("{message}");
            return ExitCode::from(2);
        }
        ParsedCli::Ready {
            parsed,
            endpoint,
            signer_socket,
        } => (parsed, endpoint, signer_socket),
    };
    let (parsed, endpoint, signer_socket) = parsed;
    let clock = SystemClock;
    let store = match LocalStore::at_default_location() {
        Ok(store) => store,
        Err(_) => {
            eprintln!("local setting location is unavailable");
            return ExitCode::from(2);
        }
    };
    let mut io = TerminalHostIo::new(StdioTerminal);
    let timeout = Duration::from_secs(10);
    let mut tasks = RealTaskRunner::production_d1_b(
        store.clone(),
        endpoint.clone(),
        Box::new(UreqTxTransport::new(timeout)),
        signer_socket,
    );
    let mut planner = KlendPlannerAdapter;
    let mut nonce = ProductionNonce::new();
    let request_id = RequestId(format!("req-{}", clock.now().as_millis()));
    let terminal = run_ready(
        parsed,
        endpoint,
        HostDependencies {
            tasks: &mut tasks,
            clock: &clock,
            io: &mut io,
            read_transport: Box::new(UreqReadTransport::new(timeout)),
            tx_transport: Box::new(UreqTxTransport::new(timeout)),
            retry_policy: HostRetryPolicy::standard(),
            sleeper: Box::new(ProductionSleeper),
            store,
            planner: &mut planner,
            nonce: &mut nonce,
            request_id,
        },
    );
    match terminal {
        CliTerminal::Exit {
            code,
            stdout,
            stderr,
        } => {
            if !stdout.is_empty() {
                print!("{stdout}");
            }
            if !stderr.is_empty() {
                eprintln!("{stderr}");
            }
            ExitCode::from(code)
        }
        CliTerminal::Hosted(outcome) => ExitCode::from(hosted_exit_code(&outcome)),
    }
}

// Keep the frozen error/output aliases intentionally referenced without
// widening any public surface.
#[allow(dead_code)]
fn _outcome_alias(_: Option<PositionHostOutcome>, _: Option<OutputMode>) {}

#[allow(dead_code)]
fn _error_anchor(_: Option<PositionError>) {}
