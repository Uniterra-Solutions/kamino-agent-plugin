//! Formal argv -> Host entry for the four v2 position-management commands.
//!
//! The module owns only CLI wiring: T04 grammar/endpoint parsing, consuming
//! the terminal-resolved execute-only `--signer-socket` selector, construction
//! of the frozen T12 `HostPositionSession` with one immutable endpoint and its
//! isolated read/transaction transports, one invocation identity, output mode
//! and exit code. It performs no business decision, never prompts for
//! confirmation and never opens a signer socket outside the reviewed execution
//! port.
#![allow(dead_code)]

use std::process::ExitCode;
use std::time::Duration;

use uniclaviger_component_task_contract::contracts::{
    DecodeScopePricesTask as DecodeDescriptor, DescribePricesTask as DescribeDescriptor,
    PositionPlannerTask as PlannerDescriptor, ReadPositionSnapshotTask as ReadDescriptor,
    TaskContract,
};
use uniclaviger_component_write_transaction::{
    AssessPlanFacts, AssessPlanInput, AssessPlanOutcome, AssessPlanSession, AssessPlanStart,
};
use uniclaviger_data::oracle::{OracleDecodeAnswer, OracleDecodeInput, PriceDemand};
use uniclaviger_data::position::{
    ObservedBatch, PlannedPosition, PositionError, PositionFailure, PositionPlan,
    PositionPlanUsage, PositionPlanningInput, PositionReadInput, PositionRequest, PositionSnapshot,
    PositionTaskResult,
};
use uniclaviger_data::shapes::{AccountId, RequestId, Slot, Timestamp};
use uniclaviger_host::{
    HostClock, HostIo, HostPositionSession, HostRetryPolicy, HostSleeper, HostStatus, HostTasks,
    PositionHostOutcome, PositionHostRequest, PositionNonceSource, PositionPlannerPort,
    RealTaskRunner, RuntimeNow, TerminalHostIo,
};
use uniclaviger_klend::{
    DescribePricesTask, KlendAccountSource, PositionPlannerTask as KlendPlannerTask,
    ReadSnapshotStep, ReadSnapshotTask,
};
use uniclaviger_rpc::{
    PositionReadEndpoint, RpcHttpRequest, RpcHttpResponse, RpcTransport, RpcTransportError,
};
use uniclaviger_scope::DecodeScopePricesTask as ScopeDecodePricesTask;
use uniclaviger_store::LocalStore;
use uniclaviger_terminal::{
    ParsedPositionCommand, PositionParseOutcome, RootHelpTopic, StdioTerminal, parse_position_argv,
    position_report_exit_code, show_help,
};
use uniclaviger_tx_submit::{
    RpcHttpRequest as TxHttpRequest, RpcHttpResponse as TxHttpResponse,
    RpcTransportError as TxTransportError, SolanaRpcTransport,
};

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
    },
}

fn parse_invocation(
    argv: &[String],
    env_rpc_url: Option<&str>,
    env_signer_socket: Option<&str>,
) -> ParsedCli {
    let parsed = match parse_position_argv(argv, env_rpc_url, env_signer_socket) {
        PositionParseOutcome::Help => return ParsedCli::Help,
        PositionParseOutcome::Syntax(error) => return ParsedCli::Syntax(error.message()),
        PositionParseOutcome::Parsed(parsed) => parsed,
    };
    let endpoint = match uniclaviger_host::resolve_position_rpc_endpoint(parsed.rpc_url()) {
        Ok(endpoint) => endpoint,
        Err(message) => return ParsedCli::Syntax(message),
    };
    ParsedCli::Ready { parsed, endpoint }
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
            stdout: show_help(RootHelpTopic::Position),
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
            stdout: show_help(RootHelpTopic::Position),
            stderr: String::new(),
        },
        ParsedCli::Syntax(message) => CliTerminal::Exit {
            code: 2,
            stdout: String::new(),
            stderr: message.to_string(),
        },
        ParsedCli::Ready { parsed, endpoint } => {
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
                parsed.signer_socket().cloned(),
            );
            let mut planner = KlendPlannerAdapter;
            let mut nonce = RuntimeNow::system();
            let request_id = RuntimeNow::new(clock).request_id();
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
    fn plan_position_input(
        &mut self,
        task: uniclaviger_component_task_contract::contracts::TaskDescriptor,
        input: PositionPlanningInput,
    ) -> PositionTaskResult<PlannedPosition> {
        if task != PlannerDescriptor::descriptor() {
            return PositionTaskResult::Failed(PositionFailure::new(PositionError::Write {
                code: uniclaviger_data::write::WriteErrorCode::ContractViolation,
            }));
        }
        let evidence = match KlendPlannerTask.describe_plan_admission(&input) {
            PositionTaskResult::Completed(evidence) => evidence,
            PositionTaskResult::Failed(failure) => return PositionTaskResult::Failed(failure),
        };
        let facts = AssessPlanFacts {
            source_evidence_present: evidence.source_evidence_present,
            scope_decode_present: evidence.scope_decode_present,
            source_usage: evidence.source_usage,
            selection_existing: evidence.selection_existing,
            position_reserve_count: evidence.position_reserve_count,
            scope_role_count: evidence.scope_role_count,
            scope_role_reserve: evidence.scope_role_reserve,
            scope_role_feed: evidence.scope_role_feed,
            scope_role_spot_index: evidence.scope_role_spot_index,
            scope_role_twap_index: evidence.scope_role_twap_index,
            position_reserve_address: evidence.position_reserve_address,
            reserve_lending_market: evidence.reserve_lending_market,
            reserve_scope_prices: evidence.reserve_scope_prices,
            reserve_scope_price_chain: evidence.reserve_scope_price_chain,
            reserve_max_twap_divergence_bps: evidence.reserve_max_twap_divergence_bps,
            reserve_has_pyth_oracle: evidence.reserve_has_pyth_oracle,
            reserve_has_switchboard_price_oracle: evidence.reserve_has_switchboard_price_oracle,
            reserve_has_switchboard_twap_oracle: evidence.reserve_has_switchboard_twap_oracle,
            reserve_has_farm_collateral: evidence.reserve_has_farm_collateral,
            reserve_has_farm_debt: evidence.reserve_has_farm_debt,
            farm_target_farm_state: evidence.farm_target_farm_state,
            farm_target_user_state: evidence.farm_target_user_state,
            farm_non_target_state_count: evidence.farm_non_target_state_count,
            stale_refresh_active: evidence.stale_refresh_active,
            farm_active: evidence.farm_active,
            feed_account_address: evidence.feed_account_address,
            feed_account_owner: evidence.feed_account_owner,
            feed_account_executable: evidence.feed_account_executable,
            feed_account_data_len: evidence.feed_account_data_len,
            feed_account_discriminator: evidence.feed_account_discriminator,
        };
        let mut session = AssessPlanSession::new();
        let assessment = session.advance(AssessPlanInput::Start(AssessPlanStart {
            request: input.request().clone(),
            facts,
        }));
        let usage = match assessment {
            AssessPlanOutcome::ExecutionEligible => PositionPlanUsage::ExecuteAllowed,
            AssessPlanOutcome::SimulationOnly => PositionPlanUsage::SimulationOnly,
            other => {
                return PositionTaskResult::Failed(PositionFailure::new(other.error().unwrap_or(
                    PositionError::Write {
                        code: uniclaviger_data::write::WriteErrorCode::ContractViolation,
                    },
                )));
            }
        };
        match KlendPlannerTask.plan_position_input(input) {
            PositionTaskResult::Completed(planned) => {
                let plan = planned.plan().clone();
                let planned = if let Some(facts) = planned.deposit_facts() {
                    PlannedPosition::with_deposit_facts(plan, usage, *facts)
                } else if let Some(facts) = planned.withdraw_facts() {
                    PlannedPosition::with_withdraw_facts(plan, usage, *facts)
                } else if let Some(facts) = planned.repay_facts() {
                    PlannedPosition::with_repay_facts(plan, usage, *facts)
                } else if let Some(facts) = planned.borrow_facts() {
                    PlannedPosition::with_borrow_facts(plan, usage, *facts)
                } else {
                    return PositionTaskResult::Failed(PositionFailure::new(
                        PositionError::Write {
                            code: uniclaviger_data::write::WriteErrorCode::ContractViolation,
                        },
                    ));
                };
                PositionTaskResult::Completed(planned)
            }
            PositionTaskResult::Failed(failure) => PositionTaskResult::Failed(failure),
        }
    }

    fn read_position_snapshot(
        &mut self,
        task: uniclaviger_component_task_contract::contracts::TaskDescriptor,
        source: &mut dyn KlendAccountSource,
        batch: &mut dyn FnMut(
            uniclaviger_data::position::PositionBatchInput,
        ) -> PositionTaskResult<ObservedBatch>,
        input: PositionReadInput,
        genesis_hash: AccountId,
        observed_at: Timestamp,
    ) -> PositionTaskResult<PositionSnapshot> {
        if task != ReadDescriptor::descriptor() {
            return PositionTaskResult::Failed(PositionFailure::new(PositionError::Write {
                code: uniclaviger_data::write::WriteErrorCode::ContractViolation,
            }));
        }
        let mut read = ReadSnapshotTask::new();
        let mut step = read.start(source, input, genesis_hash, observed_at);
        loop {
            match step {
                ReadSnapshotStep::Batch(batch_input) => {
                    let answer = batch(batch_input);
                    step = read.accept_batch(source, answer);
                }
                ReadSnapshotStep::Done(result) => return result,
            }
        }
    }

    fn describe_prices(
        &mut self,
        task: uniclaviger_component_task_contract::contracts::TaskDescriptor,
        request: &PositionRequest,
        snapshot: &PositionSnapshot,
    ) -> PositionTaskResult<PriceDemand> {
        if task != DescribeDescriptor::descriptor() {
            return PositionTaskResult::Failed(PositionFailure::new(PositionError::Write {
                code: uniclaviger_data::write::WriteErrorCode::ContractViolation,
            }));
        }
        DescribePricesTask.describe_prices(request, snapshot)
    }

    fn decode_scope_prices(
        &mut self,
        task: uniclaviger_component_task_contract::contracts::TaskDescriptor,
        input: OracleDecodeInput,
    ) -> PositionTaskResult<OracleDecodeAnswer> {
        if task != DecodeDescriptor::descriptor() {
            return PositionTaskResult::Failed(PositionFailure::new(PositionError::Write {
                code: uniclaviger_data::write::WriteErrorCode::ContractViolation,
            }));
        }
        PositionTaskResult::Completed(ScopeDecodePricesTask.run(&input))
    }

    fn simulation_post_accounts(
        &mut self,
        task: uniclaviger_component_task_contract::contracts::TaskDescriptor,
        plan: &PositionPlan,
        snapshot: &PositionSnapshot,
        selection_review_slot: Option<Slot>,
        blockhash_context_slot: Slot,
    ) -> PositionTaskResult<(
        Slot,
        Vec<uniclaviger_data::position::PositionAccountSnapshot>,
    )> {
        if task != uniclaviger_component_task_contract::contracts::SimulatePositionTransactionTask::descriptor() {
            return PositionTaskResult::Failed(PositionFailure::new(PositionError::Write {
                code: uniclaviger_data::write::WriteErrorCode::ContractViolation,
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

    fn validate_simulation(
        &mut self,
        task: uniclaviger_component_task_contract::contracts::TaskDescriptor,
        plan: &PositionPlan,
        snapshot: &PositionSnapshot,
        selection_review_slot: Option<Slot>,
        blockhash_context_slot: Slot,
        receipt: &uniclaviger_data::position::SimulationReceipt,
    ) -> PositionTaskResult<uniclaviger_data::position::SimulationReceipt> {
        if task != uniclaviger_component_task_contract::contracts::SimulatePositionTransactionTask::descriptor() {
            return PositionTaskResult::Failed(PositionFailure::new(PositionError::Write {
                code: uniclaviger_data::write::WriteErrorCode::ContractViolation,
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
pub(super) fn run_from_env(argv: &[String]) -> ExitCode {
    let env_rpc = std::env::var("UNICLAVIGER_RPC_URL").ok();
    let env_signer_socket = std::env::var("UNICLAVIGER_SIGNER_SOCKET").ok();
    let parsed = match parse_invocation(argv, env_rpc.as_deref(), env_signer_socket.as_deref()) {
        ParsedCli::Help => {
            print!("{}", show_help(RootHelpTopic::Position));
            return ExitCode::SUCCESS;
        }
        ParsedCli::Syntax(message) => {
            eprintln!("{message}");
            return ExitCode::from(2);
        }
        ParsedCli::Ready { parsed, endpoint } => (parsed, endpoint),
    };
    let (parsed, endpoint) = parsed;
    let signer_socket = parsed.signer_socket().cloned();
    let clock = RuntimeNow::system();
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
    let mut nonce = RuntimeNow::system();
    let request_id = clock.request_id();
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
