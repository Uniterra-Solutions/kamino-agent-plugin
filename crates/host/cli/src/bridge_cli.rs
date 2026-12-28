//! Formal argv -> Host entry for the cross-chain bridge commands.
//!
//! This module owns only CLI wiring: F04 grammar/endpoint parsing, production
//! transport/client assembly and one projected `bridge-output/v1` document.
//! It performs no business decision, never reads keys or passphrases, never
//! prompts for authorization, and only resolves the signer socket when an
//! explicit execute command is selected.

#[path = "signer_socket.rs"]
mod signer_socket;

use std::process::ExitCode;
use std::time::Duration;

use uniclaviger_cctp::{IrisHttpRequest, IrisHttpResponse, IrisHttpTransport, IrisTransportError};
use uniclaviger_data::contracts::OutputMode;
use uniclaviger_data::signer::{SignerConnectionConfig, SignerSocketPath};
use uniclaviger_data::write::MAX_SIGNER_FRAME_BYTES;
use uniclaviger_evm::{EvmHttpRequest, EvmHttpResponse, EvmRpcTransport, EvmTransportError};
use uniclaviger_host::host::bridge::{
    BridgeDependencies, BridgeEndpoints, BridgeHostOutcome, BridgeRunConfig, BridgeSignerPort,
    SignerClientPort,
};
use uniclaviger_host::{HostClock, HostSleeper, SystemClock};
use uniclaviger_rpc::{RpcHttpRequest, RpcHttpResponse, RpcTransport, RpcTransportError};
use uniclaviger_signer_client::SignerClient;
use uniclaviger_store::LocalStore;
use uniclaviger_terminal::{
    BridgeCommandInput, BridgeExecutionMode, ParsedBridgeCommand, bridge_help_text,
    parse_bridge_argv,
};
use uniclaviger_tx_submit::{
    Commitment, RpcHttpRequest as TxHttpRequest, RpcHttpResponse as TxHttpResponse,
    SolanaRpcTransport, TxSubmitConfig,
};

const BRIDGE_COMMANDS: [&str; 9] = [
    "routes", "quote", "prepare", "approve", "burn", "status", "resume", "reattest", "receive",
];

/// True when the root binary must dispatch to the bridge CLI entry. Only a
/// bridge command token selects this entry; bind/view/query and position
/// commands stay on their existing entry points.
pub(super) fn is_bridge_invocation(args: &[String]) -> bool {
    args.iter()
        .any(|arg| BRIDGE_COMMANDS.contains(&arg.as_str()))
}

pub(super) enum BridgeCliTerminal {
    Exit {
        code: u8,
        stdout: String,
        stderr: String,
    },
    Hosted(BridgeHostOutcome),
}

pub(super) struct HostDependencies<'a> {
    pub(super) clock: &'a dyn HostClock,
    pub(super) sleeper: &'a dyn HostSleeper,
    pub(super) store: LocalStore,
    pub(super) solana_transport: &'a dyn SolanaRpcTransport,
    pub(super) solana_read_transport: &'a dyn RpcTransport,
    pub(super) ethereum_transport: &'a dyn EvmRpcTransport,
    pub(super) arbitrum_transport: &'a dyn EvmRpcTransport,
    pub(super) iris_transport: &'a dyn IrisHttpTransport,
    pub(super) signer: &'a mut dyn BridgeSignerPort,
    pub(super) solana_rpc_url: Option<String>,
    pub(super) config: BridgeRunConfig,
}

enum ParsedCli {
    Help,
    Syntax(&'static str),
    Ready {
        parsed: ParsedBridgeCommand,
        endpoints: BridgeEndpoints,
        solana_rpc_url: String,
        signer_socket: Option<SignerSocketPath>,
    },
}

fn help_output() -> String {
    let mut text = bridge_help_text().trim_end().to_string();
    text.push('\n');
    text.push_str(signer_socket::SIGNER_SOCKET_HELP);
    text.push('\n');
    text
}

fn option_takes_value(arg: &str) -> bool {
    matches!(
        arg,
        "--source"
            | "--destination"
            | "--mode"
            | "--amount"
            | "--fee-bound"
            | "--payer"
            | "--recipient"
            | "--token"
            | "--spender"
            | "--transfer-id"
            | "--message-id"
            | "--tx-hash"
            | "--tx-signature"
            | "--confirm-digest"
            | "--ethereum-rpc-url"
            | "--arbitrum-rpc-url"
            | "--iris-url"
    )
}

fn parse_invocation(
    argv: &[String],
    env_eth: Option<&str>,
    env_arb: Option<&str>,
    env_iris: Option<&str>,
    env_solana: Option<&str>,
    env_signer_socket: Option<&str>,
) -> ParsedCli {
    if argv.first().is_some_and(|arg| arg == "help")
        || argv.iter().any(|arg| arg == "--help" || arg == "-h")
    {
        return ParsedCli::Help;
    }
    let (residual, flag_socket) =
        match signer_socket::extract_signer_socket(argv, option_takes_value) {
            Ok(value) => value,
            Err(message) => return ParsedCli::Syntax(message),
        };
    let outcome = parse_bridge_argv(&residual, env_eth, env_arb, env_iris);
    let parsed = match outcome {
        uniclaviger_terminal::BridgeParseOutcome::Help => return ParsedCli::Help,
        uniclaviger_terminal::BridgeParseOutcome::Syntax(error) => {
            return ParsedCli::Syntax(error.message());
        }
        uniclaviger_terminal::BridgeParseOutcome::Parsed(parsed) => parsed,
    };
    let solana_rpc_url = env_solana
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(uniclaviger_host::DEFAULT_MAINNET_RPC_URL)
        .to_string();
    let endpoints = match BridgeEndpoints::from_parsed(
        parsed.ethereum_rpc_url(),
        parsed.arbitrum_rpc_url(),
        parsed.iris_url(),
        Some(&solana_rpc_url),
    ) {
        Ok(endpoints) => endpoints,
        Err(_) => return ParsedCli::Syntax("invalid bridge endpoint"),
    };
    let execute = matches!(
        parsed.execution(),
        uniclaviger_terminal::BridgeExecutionMode::Execute(_)
    );
    let signer_socket =
        match signer_socket::resolve_signer_socket(flag_socket, env_signer_socket, execute) {
            Ok(socket) => socket,
            Err(message) => return ParsedCli::Syntax(message),
        };
    ParsedCli::Ready {
        parsed,
        endpoints,
        solana_rpc_url,
        signer_socket,
    }
}

/// Shared test/support helper exposing only the parsed execute-only signer
/// socket resolution contract for parity tests.
pub(super) fn resolved_signer_socket(
    argv: &[String],
    env_signer_socket: Option<&str>,
) -> Result<Option<SignerSocketPath>, &'static str> {
    let (residual, flag_socket) = signer_socket::extract_signer_socket(argv, option_takes_value)?;
    let parsed = match parse_bridge_argv(&residual, None, None, None) {
        uniclaviger_terminal::BridgeParseOutcome::Parsed(parsed) => parsed,
        uniclaviger_terminal::BridgeParseOutcome::Help
        | uniclaviger_terminal::BridgeParseOutcome::Syntax(_) => {
            return Err("invalid bridge command");
        }
    };
    let execute = matches!(
        parsed.execution(),
        uniclaviger_terminal::BridgeExecutionMode::Execute(_)
    );
    signer_socket::resolve_signer_socket(flag_socket, env_signer_socket, execute)
}

fn run_ready(
    parsed: ParsedBridgeCommand,
    endpoints: BridgeEndpoints,
    solana_rpc_url: String,
    deps: HostDependencies<'_>,
) -> BridgeCliTerminal {
    let mode = parsed.output_mode();
    let mut bridge_deps = BridgeDependencies {
        clock: deps.clock,
        sleeper: deps.sleeper,
        endpoints,
        solana_transport: deps.solana_transport,
        solana_read_transport: deps.solana_read_transport,
        ethereum_transport: deps.ethereum_transport,
        arbitrum_transport: deps.arbitrum_transport,
        iris_transport: deps.iris_transport,
        store: deps.store,
        signer: deps.signer,
        config: deps.config,
        solana_rpc_url,
    };
    let report = uniclaviger_host::host::bridge::run_bridge_command(&parsed, &mut bridge_deps);
    match uniclaviger_host::host::bridge::project_bridge_outcome(report, mode) {
        Ok(outcome) => BridgeCliTerminal::Hosted(outcome),
        Err(_) => BridgeCliTerminal::Exit {
            code: 1,
            stdout: String::new(),
            stderr: "bridge output withheld".to_string(),
        },
    }
}

/// Shared argv -> Host entry used by offline tests with injected transports.
pub(super) fn run_with_env(
    argv: &[String],
    env_eth: Option<&str>,
    env_arb: Option<&str>,
    env_iris: Option<&str>,
    deps: HostDependencies<'_>,
) -> BridgeCliTerminal {
    run_with_env_signer(argv, env_eth, env_arb, env_iris, None, deps)
}

pub(super) fn run_with_env_signer(
    argv: &[String],
    env_eth: Option<&str>,
    env_arb: Option<&str>,
    env_iris: Option<&str>,
    env_signer_socket: Option<&str>,
    deps: HostDependencies<'_>,
) -> BridgeCliTerminal {
    let env_solana = deps.solana_rpc_url.clone();
    match parse_invocation(
        argv,
        env_eth,
        env_arb,
        env_iris,
        env_solana.as_deref(),
        env_signer_socket,
    ) {
        ParsedCli::Help => BridgeCliTerminal::Exit {
            code: 0,
            stdout: help_output(),
            stderr: String::new(),
        },
        ParsedCli::Syntax(message) => BridgeCliTerminal::Exit {
            code: 2,
            stdout: String::new(),
            stderr: message.to_string(),
        },
        ParsedCli::Ready {
            parsed,
            endpoints,
            solana_rpc_url,
            ..
        } => run_ready(parsed, endpoints, solana_rpc_url, deps),
    }
}

pub(super) fn run_with(argv: &[String], deps: HostDependencies<'_>) -> BridgeCliTerminal {
    run_with_env(argv, None, None, None, deps)
}

pub(super) fn hosted_exit_code(outcome: &BridgeHostOutcome) -> u8 {
    outcome.exit_code
}

struct ProductionSleeper;

impl HostSleeper for ProductionSleeper {
    fn sleep(&self, duration: Duration) {
        std::thread::sleep(duration);
    }
}

struct UreqTransport {
    agent: ureq::Agent,
}

impl UreqTransport {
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
    fn post(&self, url: &str, body: &str) -> Result<(u16, String), ()> {
        match self
            .agent
            .post(url)
            .set("Content-Type", "application/json")
            .send_string(body)
        {
            Ok(response) => Ok((
                response.status(),
                response.into_string().unwrap_or_default(),
            )),
            Err(ureq::Error::Status(status, response)) => {
                Ok((status, response.into_string().unwrap_or_default()))
            }
            Err(_) => Err(()),
        }
    }
}

impl EvmRpcTransport for UreqTransport {
    fn post(&self, request: &EvmHttpRequest) -> Result<EvmHttpResponse, EvmTransportError> {
        self.post(&request.url, &request.body)
            .map(|(status, body)| EvmHttpResponse { status, body })
            .map_err(|_| EvmTransportError::ConnectionFailed)
    }
}

impl RpcTransport for UreqTransport {
    fn post(&self, request: &RpcHttpRequest) -> Result<RpcHttpResponse, RpcTransportError> {
        self.post(&request.url, &request.body)
            .map(|(status, body)| RpcHttpResponse { status, body })
            .map_err(|_| RpcTransportError::ConnectionFailed)
    }
}

impl SolanaRpcTransport for UreqTransport {
    fn post(
        &self,
        request: &TxHttpRequest,
    ) -> Result<TxHttpResponse, uniclaviger_tx_submit::RpcTransportError> {
        self.post(&request.url, &request.body)
            .map(|(status, body)| TxHttpResponse { status, body })
            .map_err(|_| uniclaviger_tx_submit::RpcTransportError::ConnectionFailed)
    }
}

impl IrisHttpTransport for UreqTransport {
    fn get(&self, request: &IrisHttpRequest) -> Result<IrisHttpResponse, IrisTransportError> {
        let mut pending = self.agent.get(&request.url);
        for (name, value) in &request.headers {
            pending = pending.set(name, value);
        }
        match pending.call() {
            Ok(response) => {
                let status = response.status();
                let content_type = response.header("Content-Type").map(str::to_string);
                let body = response.into_string().unwrap_or_default();
                let mut result = IrisHttpResponse::new(status, body);
                if let Some(content_type) = content_type {
                    result = result.with_content_type(content_type);
                }
                Ok(result)
            }
            Err(ureq::Error::Status(status, response)) => {
                let content_type = response.header("Content-Type").map(str::to_string);
                let body = response.into_string().unwrap_or_default();
                let mut result = IrisHttpResponse::new(status, body);
                if let Some(content_type) = content_type {
                    result = result.with_content_type(content_type);
                }
                Ok(result)
            }
            Err(_) => Err(IrisTransportError::ConnectionFailed),
        }
    }
}

fn signer_port_from_socket(
    execution: BridgeExecutionMode,
    signer_socket: Option<SignerSocketPath>,
) -> Result<SignerClientPort, &'static str> {
    match execution {
        BridgeExecutionMode::Simulate => Ok(SignerClientPort::unavailable()),
        BridgeExecutionMode::Execute(_) => {
            let Some(socket) = signer_socket else {
                return Ok(SignerClientPort::unavailable());
            };
            let config = SignerConnectionConfig::new(
                socket,
                u32::try_from(MAX_SIGNER_FRAME_BYTES).unwrap_or(u32::MAX),
            )
            .map_err(|_| "invalid signer connection configuration")?;
            Ok(SignerClientPort::from_client(SignerClient::new(config)))
        }
    }
}

pub(super) fn run_from_env() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let env_eth = std::env::var("UNICLAVIGER_ETHEREUM_RPC_URL").ok();
    let env_arb = std::env::var("UNICLAVIGER_ARBITRUM_RPC_URL").ok();
    let env_iris = std::env::var("UNICLAVIGER_IRIS_URL").ok();
    let env_solana = std::env::var("UNICLAVIGER_RPC_URL").ok();
    let env_socket = std::env::var("UNICLAVIGER_SIGNER_SOCKET").ok();
    let parsed = match parse_invocation(
        &argv,
        env_eth.as_deref(),
        env_arb.as_deref(),
        env_iris.as_deref(),
        env_solana.as_deref(),
        env_socket.as_deref(),
    ) {
        ParsedCli::Help => {
            print!("{}", help_output());
            return ExitCode::SUCCESS;
        }
        ParsedCli::Syntax(message) => {
            eprintln!("{message}");
            return ExitCode::from(2);
        }
        ParsedCli::Ready {
            parsed,
            endpoints,
            solana_rpc_url,
            signer_socket,
        } => (parsed, endpoints, solana_rpc_url, signer_socket),
    };
    let (parsed, _endpoints, solana_rpc_url, signer_socket) = parsed;
    let mut signer = match signer_port_from_socket(parsed.execution(), signer_socket) {
        Ok(port) => port,
        Err(message) => {
            eprintln!("{message}");
            return ExitCode::from(2);
        }
    };
    let store = match LocalStore::at_default_location() {
        Ok(store) => store,
        Err(_) => {
            eprintln!("local setting location is unavailable");
            return ExitCode::from(2);
        }
    };
    let clock = SystemClock;
    let sleeper = ProductionSleeper;
    let timeout = Duration::from_secs(10);
    let ethereum = UreqTransport::new(timeout);
    let arbitrum = UreqTransport::new(timeout);
    let solana = UreqTransport::new(timeout);
    let iris = UreqTransport::new(timeout);
    let deps = HostDependencies {
        clock: &clock,
        sleeper: &sleeper,
        store,
        solana_transport: &solana,
        solana_read_transport: &solana,
        ethereum_transport: &ethereum,
        arbitrum_transport: &arbitrum,
        iris_transport: &iris,
        signer: &mut signer,
        solana_rpc_url: Some(solana_rpc_url),
        config: BridgeRunConfig::default(),
    };
    match run_with_env_signer(
        &argv,
        env_eth.as_deref(),
        env_arb.as_deref(),
        env_iris.as_deref(),
        env_socket.as_deref(),
        deps,
    ) {
        BridgeCliTerminal::Exit {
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
        BridgeCliTerminal::Hosted(outcome) => {
            print!("{}", outcome.rendered.content);
            ExitCode::from(hosted_exit_code(&outcome))
        }
    }
}

#[allow(dead_code)]
fn _unused(
    _: Option<BridgeCommandInput>,
    _: Option<OutputMode>,
    _: Option<TxSubmitConfig>,
    _: Option<Commitment>,
) {
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    #[test]
    fn production_iris_transport_applies_request_headers_and_preserves_status_body() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind local test listener");
        let address = listener.local_addr().expect("listener address");
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut bytes = Vec::new();
            let mut buffer = [0u8; 512];
            loop {
                let read = stream.read(&mut buffer).expect("read request");
                if read == 0 {
                    break;
                }
                bytes.extend_from_slice(&buffer[..read]);
                if bytes.windows(4).any(|window| window == b"\r\n\r\n") {
                    break;
                }
            }
            let request = String::from_utf8_lossy(&bytes).to_ascii_lowercase();
            assert!(request.contains("user-agent: uniclaviger/"));
            assert!(request.contains("accept: application/json"));
            stream
                .write_all(
                    b"HTTP/1.1 403 Forbidden\r\nContent-Type: text/plain; charset=UTF-8\r\nContent-Length: 17\r\nConnection: close\r\n\r\nerror code: 1010\n",
                )
                .expect("write response");
        });
        let transport = UreqTransport::new(Duration::from_secs(5));
        let request =
            IrisHttpRequest::get(format!("http://{address}/v2/messages/5?transactionHash=x"));
        let response = transport.get(&request).expect("transport response");
        server.join().expect("server thread");
        assert_eq!(response.status, 403);
        assert_eq!(response.body, "error code: 1010\n");
        assert_eq!(
            response.content_type.as_deref(),
            Some("text/plain; charset=UTF-8")
        );
    }
}
