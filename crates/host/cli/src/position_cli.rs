//! Formal argv -> Host entry for the four v2 position-management commands.
//!
//! The module owns only CLI wiring: T04 grammar/endpoint parsing, construction
//! of the frozen T12 `HostPositionSession` with one immutable endpoint and its
//! isolated read/transaction transports, one invocation identity, output mode
//! and exit code. It performs no business decision, never opens a signer
//! socket, and never prompts for confirmation.
#![allow(dead_code)]

use std::process::ExitCode;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use kamino_agent_component_task_contract::contracts::{
    PositionPlannerTask as PlannerDescriptor, TaskContract,
};
use kamino_agent_data::contracts::{OutputMode, ProcessResult};
use kamino_agent_data::position::{PositionError, PositionPlan, PositionRequest, PositionSnapshot};
use kamino_agent_data::shapes::{RequestId, SafeError, SafeErrorCode};
use kamino_agent_host::{
    HostClock, HostIo, HostPositionSession, HostRetryPolicy, HostSleeper, HostStatus, HostTasks,
    PositionHostOutcome, PositionHostRequest, PositionNonceSource, PositionPlannerPort,
    RealTaskRunner, SystemClock, TerminalHostIo,
};
use kamino_agent_plugin_klend::PositionPlannerTask as KlendPlannerTask;
use kamino_agent_plugin_rpc::{
    PositionReadEndpoint, RpcHttpRequest, RpcHttpResponse, RpcTransport, RpcTransportError,
};
use kamino_agent_plugin_store::LocalStore;
use kamino_agent_plugin_terminal::{
    PositionParseOutcome, StdioTerminal, parse_position_argv, position_help_text,
    position_report_exit_code,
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

/// Shared argv -> Host entry used by the binary and the offline CLI tests.
pub(super) fn run_with(
    argv: &[String],
    env_rpc_url: Option<&str>,
    deps: HostDependencies<'_>,
) -> CliTerminal {
    match parse_position_argv(argv, env_rpc_url) {
        PositionParseOutcome::Help => CliTerminal::Exit {
            code: 0,
            stdout: position_help_text().to_string(),
            stderr: String::new(),
        },
        PositionParseOutcome::Syntax(error) => CliTerminal::Exit {
            code: error.exit_code(),
            stdout: String::new(),
            stderr: error.message().to_string(),
        },
        PositionParseOutcome::Parsed(parsed) => {
            let endpoint = match PositionReadEndpoint::parse(parsed.rpc_url()) {
                Ok(endpoint) => endpoint,
                Err(_) => {
                    return CliTerminal::Exit {
                        code: 2,
                        stdout: String::new(),
                        stderr: "invalid mainnet RPC endpoint".to_string(),
                    };
                }
            };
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

/// Host planner port backed by the single K `PositionPlannerTask`. The K
/// planner owns all registry and protocol decisions; this adapter only maps
/// its typed result onto the frozen `ProcessResult` boundary.
struct KlendPlannerAdapter;

impl PositionPlannerPort for KlendPlannerAdapter {
    fn plan_position(
        &mut self,
        task: kamino_agent_component_task_contract::contracts::TaskDescriptor,
        input: (PositionRequest, PositionSnapshot),
    ) -> ProcessResult<PositionPlan> {
        let expected = PlannerDescriptor::descriptor().kind;
        if task.kind != expected {
            return ProcessResult::Refused(SafeError::new(
                SafeErrorCode::ContractViolation,
                "unexpected planner task descriptor",
            ));
        }
        match KlendPlannerTask.plan(&input.0, &input.1) {
            Ok(plan) => ProcessResult::Completed(plan),
            Err(error) => ProcessResult::Refused(SafeError::new(
                SafeErrorCode::InvalidInput,
                error.code(),
            )),
        }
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
    let clock = SystemClock;
    let store = match LocalStore::at_default_location() {
        Ok(store) => store,
        Err(_) => {
            eprintln!("local setting location is unavailable");
            return ExitCode::from(2);
        }
    };
    let mut tasks = RealTaskRunner::offline(store.clone());
    let mut io = TerminalHostIo::new(StdioTerminal);
    let mut planner = KlendPlannerAdapter;
    let mut nonce = ProductionNonce::new();
    let timeout = Duration::from_secs(10);
    let request_id = RequestId(format!("req-{}", clock.now().as_millis()));
    let terminal = run_with(
        &argv,
        env_rpc.as_deref(),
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
