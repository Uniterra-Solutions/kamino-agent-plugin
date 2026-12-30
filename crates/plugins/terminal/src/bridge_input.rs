//! Cross-chain bridge CLI grammar, mode, refusal matrix and endpoint selection.
//!
//! This module is the only bridge argv parser. Inputs are checked before any
//! I/O: chains are restricted to Ethereum Mainnet, Arbitrum One and Solana
//! mainnet-beta with only the four approved bidirectional native-USDC routes,
//! USDC amounts are canonical decimals in `1..=10,000,000` with at most six
//! fractional digits, addresses match the declared chain family, and only the
//! explicit `--execute --confirm-digest <64 hex>` pair selects execution of a
//! write step. No mode flag is identical to `--simulate-only`.
//!
//! Every endpoint is resolved independently from its own network-specific flag
//! and environment variable, then the network public default. The first
//! non-blank candidate must be a valid `http(s)` URL with a host and no
//! credentials or fragment; an invalid non-blank candidate is a syntax error
//! and never falls back to another layer, another network, the generic
//! `--rpc-url` alias, a config file endpoint key or Solana settings. Errors
//! never echo raw input, and the parsed command's debug output redacts every
//! endpoint.

use std::collections::BTreeSet;
use std::fmt;

use uniclaviger_data::bridge::{
    BridgeChain, BridgeCommand, BridgeDigest, BridgeMode, BridgeRoute, BridgeTransactionIdentity,
    BridgeTransferId, ChainAccountAddress, EvmAddress, EvmTransactionHash, MessageId, UsdcAmount,
    UsdcFee,
};
use uniclaviger_data::contracts::OutputMode;
use uniclaviger_data::shapes::WalletAddress;
use uniclaviger_data::write::{SignatureBytes, SignerSocketPath};

const DEFAULT_ETHEREUM_RPC_URL: &str = "https://ethereum-rpc.publicnode.com";
const DEFAULT_ARBITRUM_RPC_URL: &str = "https://arb1.arbitrum.io/rpc";
const DEFAULT_IRIS_URL: &str = "https://iris-api.circle.com";

const HELP_TEXT: &str = "\
usage: uniclaviger <routes|quote|prepare|approve|burn|status|resume|reattest|receive> [options]

commands:
  routes    [--source <chain> --destination <chain>] [--mode <standard|fast>]
  quote     --source <chain> --destination <chain> --amount <USDC> [--mode <standard|fast>]
  prepare   --source <chain> --destination <chain> --payer <address> --recipient <address> --amount <USDC> --fee-bound <USDC> [--mode <standard|fast>]
  approve   --source <ethereum-mainnet|arbitrum-one> --destination solana-mainnet-beta --payer <address> --token <address> --spender <address> --amount <USDC>
  burn      --source <chain> --destination <chain> --payer <address> --recipient <address> --amount <USDC> --fee-bound <USDC> [--mode <standard|fast>]
  status    (--transfer-id <id> | --source <chain> (--tx-hash <hash> | --tx-signature <signature>)) [--message-id <64 hex>]
  resume    (--transfer-id <id> | --source <chain> (--tx-hash <hash> | --tx-signature <signature>)) [--message-id <64 hex>]
  reattest  (--transfer-id <id> | --source <chain> (--tx-hash <hash> | --tx-signature <signature>)) [--message-id <64 hex>]
  receive   --transfer-id <id> --destination <chain> --payer <address> [--message-id <64 hex>]

chains:
  ethereum-mainnet, arbitrum-one, solana-mainnet-beta. Only the four bidirectional
  native-USDC routes between Ethereum Mainnet or Arbitrum One and Solana mainnet-beta
  are supported. devnet, testnet, same-chain and EVM-to-EVM routes are rejected.

options:
  --amount <USDC>            canonical decimal, at most 6 decimals, 0 < amount <= 10000000
  --fee-bound <USDC>         canonical decimal fee cap; must be less than --amount
  --mode <standard|fast>     omitted means standard
  --message-id <64 hex>      select one message candidate when more than one exists
  --json                     emit one bridge-output/v1 JSON document instead of text
  --ethereum-rpc-url <url>   Ethereum Mainnet RPC endpoint
  --arbitrum-rpc-url <url>   Arbitrum One RPC endpoint
  --iris-url <url>           public Iris attestation base endpoint
  --simulate-only            explicit simulate-only mode (same as the default)
  --execute --confirm-digest <64 hex>
                             execute one simulated step only after its exact digest
  --help, -h                 show this help

mode and privacy:
  No mode flag is identical to --simulate-only. Every write command (approve, burn,
  receive) defaults to simulation; simulation reads the selected endpoints and
  simulates at most one step; it never signs or sends and never opens a signer. Queries
  are read-only. Execution requires rerunning the same command with both --execute
  and --confirm-digest <64 hex>. A single flag, mixed modes, --yes, TTY
  confirmation, stdin authorization and environment authorization are rejected.
  There is no flag that skips simulation.

public RPC disclosure:
  Public RPC endpoints see your public address and transaction intent before any
  simulation or submission. The selected endpoint is never silently swapped.

endpoint policy:
  Ethereum Mainnet: --ethereum-rpc-url, then UNICLAVIGER_ETHEREUM_RPC_URL, then
  https://ethereum-rpc.publicnode.com
  Arbitrum One: --arbitrum-rpc-url, then UNICLAVIGER_ARBITRUM_RPC_URL, then
  https://arb1.arbitrum.io/rpc
  Iris: --iris-url, then UNICLAVIGER_IRIS_URL, then https://iris-api.circle.com
  Each candidate is trimmed, blank candidates are skipped, and the first non-blank
  candidate must be a valid http(s) URL with a host. An invalid non-blank candidate
  fails immediately and is never replaced by a lower layer, another network or a
  config file. The generic --rpc-url alias and the Solana UNICLAVIGER_RPC_URL
  setting do not participate in Ethereum, Arbitrum One or Iris endpoint resolution.
";

/// Result of parsing one bridge CLI invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BridgeParseOutcome {
    Help,
    Parsed(ParsedBridgeCommand),
    Syntax(BridgeSyntaxError),
}

impl BridgeParseOutcome {
    /// Input-stage exit code: help and a parsed command complete the input
    /// stage with 0, while syntax errors are stderr-only and exit 2. Final
    /// business outcomes use [`crate::bridge_report_exit_code`].
    pub fn exit_code(&self) -> u8 {
        match self {
            BridgeParseOutcome::Help | BridgeParseOutcome::Parsed(_) => 0,
            BridgeParseOutcome::Syntax(_) => 2,
        }
    }
}

/// Fixed, input-free syntax error for the bridge CLI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeSyntaxError {
    message: &'static str,
}

impl BridgeSyntaxError {
    fn new(message: &'static str) -> Self {
        Self { message }
    }

    pub fn message(&self) -> &'static str {
        self.message
    }

    pub fn exit_code(&self) -> u8 {
        2
    }
}

impl fmt::Display for BridgeSyntaxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message)
    }
}

impl std::error::Error for BridgeSyntaxError {}

/// Whether a bridge invocation is simulate-only (the default) or executing one
/// write step after an explicit confirmation digest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeExecutionMode {
    Simulate,
    Execute(BridgeDigest),
}

/// Transfer lookup accepted by status, resume and reattest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BridgeTransferLookup {
    TransferId {
        transfer_id: BridgeTransferId,
    },
    SourceTransaction {
        source: BridgeChain,
        destination: Option<BridgeChain>,
        transaction: BridgeTransactionIdentity,
    },
}

/// Checked inputs for one bridge command. Every field is already validated
/// structurally; no network, signer, store or business decision occurs here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BridgeCommandInput {
    Routes {
        route: Option<BridgeRoute>,
        mode: Option<BridgeMode>,
    },
    Quote {
        route: BridgeRoute,
        amount: UsdcAmount,
        mode: BridgeMode,
    },
    Prepare {
        route: BridgeRoute,
        payer: ChainAccountAddress,
        recipient: ChainAccountAddress,
        amount: UsdcAmount,
        mode: BridgeMode,
        fee_bound: UsdcFee,
    },
    Approve {
        route: BridgeRoute,
        payer: ChainAccountAddress,
        token: EvmAddress,
        spender: EvmAddress,
        allowance: UsdcAmount,
    },
    Burn {
        route: BridgeRoute,
        payer: ChainAccountAddress,
        recipient: ChainAccountAddress,
        amount: UsdcAmount,
        mode: BridgeMode,
        fee_bound: UsdcFee,
    },
    Status {
        lookup: BridgeTransferLookup,
        message_id: Option<MessageId>,
    },
    Resume {
        lookup: BridgeTransferLookup,
        message_id: Option<MessageId>,
    },
    Reattest {
        lookup: BridgeTransferLookup,
        message_id: Option<MessageId>,
    },
    Receive {
        transfer_id: BridgeTransferId,
        destination: BridgeChain,
        payer: ChainAccountAddress,
        message_id: Option<MessageId>,
    },
}

/// Checked bridge command with its selected network endpoints and output mode.
/// `Debug` never prints any endpoint, which may carry provider credentials.
#[derive(Clone, PartialEq, Eq)]
pub struct ParsedBridgeCommand {
    command: BridgeCommand,
    input: BridgeCommandInput,
    execution: BridgeExecutionMode,
    output_mode: OutputMode,
    ethereum_rpc_url: String,
    arbitrum_rpc_url: String,
    iris_url: String,
    signer_socket: Option<SignerSocketPath>,
}

impl ParsedBridgeCommand {
    pub fn command(&self) -> BridgeCommand {
        self.command
    }

    pub fn input(&self) -> &BridgeCommandInput {
        &self.input
    }

    pub fn execution(&self) -> BridgeExecutionMode {
        self.execution
    }

    pub fn output_mode(&self) -> OutputMode {
        self.output_mode
    }

    pub fn ethereum_rpc_url(&self) -> &str {
        &self.ethereum_rpc_url
    }

    pub fn arbitrum_rpc_url(&self) -> &str {
        &self.arbitrum_rpc_url
    }

    pub fn iris_url(&self) -> &str {
        &self.iris_url
    }

    pub fn signer_socket(&self) -> Option<&SignerSocketPath> {
        self.signer_socket.as_ref()
    }
}

impl fmt::Debug for ParsedBridgeCommand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ParsedBridgeCommand")
            .field("command", &self.command)
            .field("input", &self.input)
            .field("execution", &self.execution)
            .field("output_mode", &self.output_mode)
            .field("ethereum_rpc_url", &"<redacted>")
            .field("arbitrum_rpc_url", &"<redacted>")
            .field("iris_url", &"<redacted>")
            .finish()
    }
}

/// Help text for the bridge commands, mode rules, privacy disclosure and
/// exact endpoint policy.
pub fn bridge_help_text() -> &'static str {
    HELP_TEXT
}

fn mark(seen: &mut BTreeSet<&'static str>, flag: &'static str) -> Result<(), &'static str> {
    if !seen.insert(flag) {
        return Err("duplicate option");
    }
    Ok(())
}

fn take_value(argv: &[String], index: &mut usize) -> Result<String, &'static str> {
    *index += 1;
    argv.get(*index).cloned().ok_or("missing value for option")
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

fn extract_signer_socket(
    argv: &[String],
) -> Result<(Vec<String>, Option<SignerSocketPath>), &'static str> {
    let mut residual = Vec::with_capacity(argv.len());
    let mut flag_socket: Option<SignerSocketPath> = None;
    let mut index = 0usize;
    while index < argv.len() {
        let arg = &argv[index];
        if arg == "--signer-socket" {
            if flag_socket.is_some() {
                return Err("duplicate option");
            }
            let Some(value) = argv.get(index + 1) else {
                return Err("missing signer socket path");
            };
            match SignerSocketPath::parse(value) {
                Ok(socket) => flag_socket = Some(socket),
                Err(_) => return Err("invalid signer socket path"),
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
    Ok((residual, flag_socket))
}

fn parse_chain(
    text: Option<&str>,
    missing: &'static str,
    invalid: &'static str,
) -> Result<BridgeChain, &'static str> {
    let value = text.ok_or(missing)?;
    match value {
        "ethereum-mainnet" => Ok(BridgeChain::EthereumMainnet),
        "arbitrum-one" => Ok(BridgeChain::ArbitrumOne),
        "solana-mainnet-beta" => Ok(BridgeChain::SolanaMainnetBeta),
        _ => Err(invalid),
    }
}

fn parse_route(
    source: Option<&str>,
    destination: Option<&str>,
    missing_source: &'static str,
    missing_destination: &'static str,
) -> Result<BridgeRoute, &'static str> {
    let source = parse_chain(source, missing_source, "unsupported bridge chain")?;
    let destination = parse_chain(destination, missing_destination, "unsupported bridge chain")?;
    BridgeRoute::new(source, destination).map_err(|_| "unsupported bridge route")
}

fn parse_mode(text: Option<&str>) -> Result<BridgeMode, &'static str> {
    match text.unwrap_or("standard") {
        "standard" => Ok(BridgeMode::Standard),
        "fast" => Ok(BridgeMode::Fast),
        _ => Err("unsupported bridge mode"),
    }
}

fn parse_amount(text: Option<&str>, missing: &'static str) -> Result<UsdcAmount, &'static str> {
    let value = text.ok_or(missing)?;
    UsdcAmount::parse_decimal(value).map_err(|_| "invalid USDC amount")
}

fn parse_fee_bound(text: Option<&str>, amount: UsdcAmount) -> Result<UsdcFee, &'static str> {
    let value = text.ok_or("missing --fee-bound")?;
    let fee_bound = UsdcFee::parse_decimal(value).map_err(|_| "invalid fee bound")?;
    if fee_bound.base_units() >= amount.base_units() {
        return Err("fee bound must be less than the transfer amount");
    }
    Ok(fee_bound)
}

fn parse_address_for(
    chain: BridgeChain,
    text: Option<&str>,
    missing: &'static str,
    invalid: &'static str,
) -> Result<ChainAccountAddress, &'static str> {
    let value = text.ok_or(missing)?;
    match chain {
        BridgeChain::EthereumMainnet | BridgeChain::ArbitrumOne => {
            let address = EvmAddress::parse(value).map_err(|_| invalid)?;
            ChainAccountAddress::evm(chain, address).map_err(|_| invalid)
        }
        BridgeChain::SolanaMainnetBeta => {
            let address = WalletAddress::parse(value).map_err(|_| invalid)?;
            Ok(ChainAccountAddress::solana(address))
        }
    }
}

fn parse_message_id(text: Option<&str>) -> Result<Option<MessageId>, &'static str> {
    match text {
        Some(value) => Ok(Some(
            MessageId::parse_hex(value).map_err(|_| "invalid message id")?,
        )),
        None => Ok(None),
    }
}

fn parse_lookup(
    transfer_id: Option<&str>,
    source: Option<&str>,
    destination: Option<&str>,
    tx_hash: Option<&str>,
    tx_signature: Option<&str>,
    message_id: Option<&str>,
) -> Result<(BridgeTransferLookup, Option<MessageId>), &'static str> {
    let parsed_message_id = parse_message_id(message_id)?;
    if let Some(transfer_id) = transfer_id {
        if source.is_some() || destination.is_some() || tx_hash.is_some() || tx_signature.is_some()
        {
            return Err("transfer-id cannot be combined with source transaction selection");
        }
        let transfer_id =
            BridgeTransferId::parse(transfer_id).map_err(|_| "invalid transfer id")?;
        return Ok((
            BridgeTransferLookup::TransferId { transfer_id },
            parsed_message_id,
        ));
    }
    let source = parse_chain(
        source,
        "missing --source or --transfer-id",
        "unsupported bridge chain",
    )?;
    let destination = match destination {
        Some(value) => {
            let destination = parse_chain(Some(value), "", "unsupported bridge chain")?;
            BridgeRoute::new(source, destination).map_err(|_| "unsupported bridge route")?;
            Some(destination)
        }
        None => None,
    };
    let transaction = match source {
        BridgeChain::EthereumMainnet | BridgeChain::ArbitrumOne => {
            if tx_signature.is_some() {
                return Err("transaction identification does not match the source chain");
            }
            let value = tx_hash.ok_or("missing source transaction identification")?;
            let hash = EvmTransactionHash::parse(value).map_err(|_| "invalid transaction hash")?;
            BridgeTransactionIdentity::evm(source, hash)
                .map_err(|_| "invalid transaction identification")?
        }
        BridgeChain::SolanaMainnetBeta => {
            if tx_hash.is_some() {
                return Err("transaction identification does not match the source chain");
            }
            let value = tx_signature.ok_or("missing source transaction identification")?;
            let signature =
                SignatureBytes::parse_base58(value).map_err(|_| "invalid transaction signature")?;
            BridgeTransactionIdentity::solana(signature)
        }
    };
    Ok((
        BridgeTransferLookup::SourceTransaction {
            source,
            destination,
            transaction,
        },
        parsed_message_id,
    ))
}

fn parse_transfer_fields(
    source: Option<&str>,
    destination: Option<&str>,
    payer: Option<&str>,
    recipient: Option<&str>,
    amount: Option<&str>,
    mode: Option<&str>,
    fee_bound: Option<&str>,
) -> Result<
    (
        BridgeRoute,
        ChainAccountAddress,
        ChainAccountAddress,
        UsdcAmount,
        BridgeMode,
        UsdcFee,
    ),
    &'static str,
> {
    let route = parse_route(
        source,
        destination,
        "missing --source",
        "missing --destination",
    )?;
    let payer = parse_address_for(
        route.source(),
        payer,
        "missing --payer",
        "invalid payer address",
    )?;
    let recipient = parse_address_for(
        route.destination(),
        recipient,
        "missing --recipient",
        "invalid recipient address",
    )?;
    let amount = parse_amount(amount, "missing --amount")?;
    let parsed_mode = parse_mode(mode)?;
    let fee_bound = parse_fee_bound(fee_bound, amount)?;
    Ok((route, payer, recipient, amount, parsed_mode, fee_bound))
}

fn resolve_endpoint(
    flag: Option<&str>,
    env: Option<&str>,
    default: &'static str,
    error: &'static str,
) -> Result<String, &'static str> {
    for candidate in [flag, env] {
        let Some(raw) = candidate else {
            continue;
        };
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        if !valid_endpoint_url(trimmed) {
            return Err(error);
        }
        return Ok(trimmed.to_string());
    }
    Ok(default.to_string())
}

fn valid_port(port: &str) -> bool {
    !port.is_empty()
        && port.bytes().all(|byte| byte.is_ascii_digit())
        && port.parse::<u16>().map(|value| value > 0).unwrap_or(false)
}

fn valid_host(host: &str) -> bool {
    if host.is_empty() || host.len() > 253 {
        return false;
    }
    if host
        .bytes()
        .any(|byte| !(byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'.'))
    {
        return false;
    }
    if host.bytes().all(|byte| byte == b'.' || byte == b'-') {
        return false;
    }
    true
}

fn valid_endpoint_url(raw: &str) -> bool {
    if raw.is_empty()
        || raw.chars().any(|ch| ch.is_whitespace() || ch.is_control())
        || raw.contains('#')
        || raw.contains('\\')
    {
        return false;
    }
    let Some((scheme, rest)) = raw.split_once("://") else {
        return false;
    };
    if !(scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")) {
        return false;
    }
    if rest.is_empty() || rest.contains("://") {
        return false;
    }
    let authority_end = rest.find(['/', '?']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if authority.is_empty() || authority.contains('@') {
        return false;
    }
    if let Some(bracketed) = authority.strip_prefix('[') {
        let Some((host, after)) = bracketed.split_once(']') else {
            return false;
        };
        if host.is_empty()
            || !host
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit() || byte == b':' || byte == b'.')
            || !host.bytes().any(|byte| byte.is_ascii_hexdigit())
        {
            return false;
        }
        if !after.is_empty() {
            let Some(port) = after.strip_prefix(':') else {
                return false;
            };
            if !valid_port(port) {
                return false;
            }
        }
    } else {
        let mut parts = authority.split(':');
        let host = parts.next().unwrap_or("");
        let port = parts.next();
        if parts.next().is_some() || !valid_host(host) {
            return false;
        }
        if let Some(port) = port {
            if !valid_port(port) {
                return false;
            }
        }
    }
    let tail = &rest[authority_end..];
    if tail.bytes().any(|byte| {
        byte < 0x21
            || byte > 0x7e
            || matches!(byte, b'<' | b'>' | b'"' | b'`' | b'{' | b'}' | b'|' | b'^')
    }) {
        return false;
    }
    true
}

fn option_allowed(command: BridgeCommand, flag: &str) -> bool {
    if matches!(
        flag,
        "--json" | "--simulate-only" | "--ethereum-rpc-url" | "--arbitrum-rpc-url" | "--iris-url"
    ) {
        return true;
    }
    match command {
        BridgeCommand::Routes => matches!(flag, "--source" | "--destination" | "--mode"),
        BridgeCommand::Quote => {
            matches!(flag, "--source" | "--destination" | "--amount" | "--mode")
        }
        BridgeCommand::Prepare => matches!(
            flag,
            "--source"
                | "--destination"
                | "--payer"
                | "--recipient"
                | "--amount"
                | "--mode"
                | "--fee-bound"
        ),
        BridgeCommand::Approve => matches!(
            flag,
            "--source"
                | "--destination"
                | "--payer"
                | "--amount"
                | "--token"
                | "--spender"
                | "--execute"
                | "--confirm-digest"
        ),
        BridgeCommand::Burn => matches!(
            flag,
            "--source"
                | "--destination"
                | "--payer"
                | "--recipient"
                | "--amount"
                | "--mode"
                | "--fee-bound"
                | "--execute"
                | "--confirm-digest"
        ),
        BridgeCommand::Status | BridgeCommand::Resume | BridgeCommand::Reattest => matches!(
            flag,
            "--transfer-id"
                | "--source"
                | "--destination"
                | "--tx-hash"
                | "--tx-signature"
                | "--message-id"
        ),
        BridgeCommand::Receive => matches!(
            flag,
            "--transfer-id"
                | "--destination"
                | "--payer"
                | "--message-id"
                | "--execute"
                | "--confirm-digest"
        ),
    }
}

/// Parse positional bridge arguments (without the program name) and the three
/// network-specific endpoint environment candidates.
///
/// There is intentionally no Solana `UNICLAVIGER_RPC_URL` candidate and no
/// generic `--rpc-url` alias in this grammar.
pub fn parse_bridge_argv(
    argv: &[String],
    ethereum_env: Option<&str>,
    arbitrum_env: Option<&str>,
    iris_env: Option<&str>,
) -> BridgeParseOutcome {
    match parse_inner(argv, ethereum_env, arbitrum_env, iris_env) {
        Ok(Outcome::Help) => BridgeParseOutcome::Help,
        Ok(Outcome::Parsed(parsed)) => BridgeParseOutcome::Parsed(parsed),
        Err(message) => BridgeParseOutcome::Syntax(BridgeSyntaxError::new(message)),
    }
}

enum Outcome {
    Help,
    Parsed(ParsedBridgeCommand),
}

#[allow(clippy::too_many_lines)]
fn parse_inner(
    argv: &[String],
    ethereum_env: Option<&str>,
    arbitrum_env: Option<&str>,
    iris_env: Option<&str>,
) -> Result<Outcome, &'static str> {
    let (residual, signer_socket) = extract_signer_socket(argv)?;
    let argv = residual.as_slice();
    if super::argv_requests_help(argv) {
        return Ok(Outcome::Help);
    }
    if argv.is_empty() {
        return Err("missing command");
    }

    let mut seen = BTreeSet::new();
    let mut command_text: Option<&str> = None;
    let mut source: Option<String> = None;
    let mut destination: Option<String> = None;
    let mut mode: Option<String> = None;
    let mut amount: Option<String> = None;
    let mut fee_bound: Option<String> = None;
    let mut payer: Option<String> = None;
    let mut recipient: Option<String> = None;
    let mut token: Option<String> = None;
    let mut spender: Option<String> = None;
    let mut transfer_id: Option<String> = None;
    let mut message_id: Option<String> = None;
    let mut tx_hash: Option<String> = None;
    let mut tx_signature: Option<String> = None;
    let mut confirm_digest: Option<String> = None;
    let mut ethereum_flag: Option<String> = None;
    let mut arbitrum_flag: Option<String> = None;
    let mut iris_flag: Option<String> = None;
    let mut json = false;
    let mut simulate_only = false;
    let mut execute = false;

    let mut index = 0;
    while index < argv.len() {
        let arg = argv[index].as_str();
        match arg {
            "--json" => {
                mark(&mut seen, "--json")?;
                json = true;
            }
            "--simulate-only" => {
                mark(&mut seen, "--simulate-only")?;
                simulate_only = true;
            }
            "--execute" => {
                mark(&mut seen, "--execute")?;
                execute = true;
            }
            "--yes" | "-y" | "--confirm" | "--approve" => {
                return Err("unsupported confirmation option");
            }
            "--stdin"
            | "--from-stdin"
            | "--stdin-confirm"
            | "--confirm-from-stdin"
            | "--env-confirm"
            | "--confirm-from-env"
            | "--from-env" => {
                return Err("unsupported authorization source");
            }
            "--source" => {
                mark(&mut seen, "--source")?;
                source = Some(take_value(argv, &mut index)?);
            }
            "--destination" => {
                mark(&mut seen, "--destination")?;
                destination = Some(take_value(argv, &mut index)?);
            }
            "--mode" => {
                mark(&mut seen, "--mode")?;
                mode = Some(take_value(argv, &mut index)?);
            }
            "--amount" => {
                mark(&mut seen, "--amount")?;
                amount = Some(take_value(argv, &mut index)?);
            }
            "--fee-bound" => {
                mark(&mut seen, "--fee-bound")?;
                fee_bound = Some(take_value(argv, &mut index)?);
            }
            "--payer" => {
                mark(&mut seen, "--payer")?;
                payer = Some(take_value(argv, &mut index)?);
            }
            "--recipient" => {
                mark(&mut seen, "--recipient")?;
                recipient = Some(take_value(argv, &mut index)?);
            }
            "--token" => {
                mark(&mut seen, "--token")?;
                token = Some(take_value(argv, &mut index)?);
            }
            "--spender" => {
                mark(&mut seen, "--spender")?;
                spender = Some(take_value(argv, &mut index)?);
            }
            "--transfer-id" => {
                mark(&mut seen, "--transfer-id")?;
                transfer_id = Some(take_value(argv, &mut index)?);
            }
            "--message-id" => {
                mark(&mut seen, "--message-id")?;
                message_id = Some(take_value(argv, &mut index)?);
            }
            "--tx-hash" => {
                mark(&mut seen, "--tx-hash")?;
                tx_hash = Some(take_value(argv, &mut index)?);
            }
            "--tx-signature" => {
                mark(&mut seen, "--tx-signature")?;
                tx_signature = Some(take_value(argv, &mut index)?);
            }
            "--confirm-digest" => {
                mark(&mut seen, "--confirm-digest")?;
                confirm_digest = Some(take_value(argv, &mut index)?);
            }
            "--ethereum-rpc-url" => {
                mark(&mut seen, "--ethereum-rpc-url")?;
                ethereum_flag = Some(take_value(argv, &mut index)?);
            }
            "--arbitrum-rpc-url" => {
                mark(&mut seen, "--arbitrum-rpc-url")?;
                arbitrum_flag = Some(take_value(argv, &mut index)?);
            }
            "--iris-url" => {
                mark(&mut seen, "--iris-url")?;
                iris_flag = Some(take_value(argv, &mut index)?);
            }
            // Explicitly rejected endpoint aliases and unsupported options.
            "--rpc-url" | "--config" | "--network" | "--solana-rpc-url" => {
                return Err("unsupported option");
            }
            "--version" | "-V" | "version" => return Err("unsupported option"),
            _ if arg.starts_with('-') => return Err("unsupported option"),
            _ => {
                if command_text.is_some() {
                    return Err("unexpected extra argument");
                }
                if super::bridge_command_from_token(arg).is_none() {
                    return Err("unsupported command");
                }
                command_text = Some(arg);
            }
        }
        index += 1;
    }

    let command_text = command_text.ok_or("missing command")?;
    let command = super::bridge_command_from_token(command_text).ok_or("unsupported command")?;

    for flag in &seen {
        if !option_allowed(command, flag) {
            return Err("unsupported option for this command");
        }
    }

    let digest = match confirm_digest.as_deref() {
        Some(text) => {
            Some(BridgeDigest::parse_hex(text).map_err(|_| "invalid confirmation digest")?)
        }
        None => None,
    };
    let execution = match (simulate_only, execute, digest) {
        (true, true, _) => return Err("cannot mix --simulate-only with --execute"),
        (true, false, Some(_)) => {
            return Err("cannot mix --simulate-only with --confirm-digest");
        }
        (false, true, None) => return Err("--execute requires --confirm-digest"),
        (false, false, Some(_)) => return Err("--confirm-digest requires --execute"),
        (false, true, Some(digest)) => BridgeExecutionMode::Execute(digest),
        (false, false, None) | (true, false, None) => BridgeExecutionMode::Simulate,
    };

    let input = match command {
        BridgeCommand::Routes => {
            let route = match (source.as_deref(), destination.as_deref()) {
                (None, None) => None,
                (source, destination) => Some(parse_route(
                    source,
                    destination,
                    "routes requires both --source and --destination or neither",
                    "routes requires both --source and --destination or neither",
                )?),
            };
            let parsed_mode = match mode.as_deref() {
                Some(_) => Some(parse_mode(mode.as_deref())?),
                None => None,
            };
            BridgeCommandInput::Routes {
                route,
                mode: parsed_mode,
            }
        }
        BridgeCommand::Quote => {
            let route = parse_route(
                source.as_deref(),
                destination.as_deref(),
                "missing --source",
                "missing --destination",
            )?;
            let amount = parse_amount(amount.as_deref(), "missing --amount")?;
            let parsed_mode = parse_mode(mode.as_deref())?;
            BridgeCommandInput::Quote {
                route,
                amount,
                mode: parsed_mode,
            }
        }
        BridgeCommand::Prepare => {
            let (route, payer, recipient, amount, parsed_mode, fee_bound) = parse_transfer_fields(
                source.as_deref(),
                destination.as_deref(),
                payer.as_deref(),
                recipient.as_deref(),
                amount.as_deref(),
                mode.as_deref(),
                fee_bound.as_deref(),
            )?;
            BridgeCommandInput::Prepare {
                route,
                payer,
                recipient,
                amount,
                mode: parsed_mode,
                fee_bound,
            }
        }
        BridgeCommand::Approve => {
            let route = parse_route(
                source.as_deref(),
                destination.as_deref(),
                "missing --source",
                "missing --destination",
            )?;
            if route.source() == BridgeChain::SolanaMainnetBeta {
                return Err("approve requires an EVM source chain");
            }
            let payer = parse_address_for(
                route.source(),
                payer.as_deref(),
                "missing --payer",
                "invalid payer address",
            )?;
            let token_text = token.as_deref().ok_or("missing --token")?;
            let token = EvmAddress::parse(token_text).map_err(|_| "invalid token address")?;
            let spender_text = spender.as_deref().ok_or("missing --spender")?;
            let spender = EvmAddress::parse(spender_text).map_err(|_| "invalid spender address")?;
            let allowance = parse_amount(amount.as_deref(), "missing --amount")?;
            BridgeCommandInput::Approve {
                route,
                payer,
                token,
                spender,
                allowance,
            }
        }
        BridgeCommand::Burn => {
            let (route, payer, recipient, amount, parsed_mode, fee_bound) = parse_transfer_fields(
                source.as_deref(),
                destination.as_deref(),
                payer.as_deref(),
                recipient.as_deref(),
                amount.as_deref(),
                mode.as_deref(),
                fee_bound.as_deref(),
            )?;
            BridgeCommandInput::Burn {
                route,
                payer,
                recipient,
                amount,
                mode: parsed_mode,
                fee_bound,
            }
        }
        BridgeCommand::Status => {
            let (lookup, message_id) = parse_lookup(
                transfer_id.as_deref(),
                source.as_deref(),
                destination.as_deref(),
                tx_hash.as_deref(),
                tx_signature.as_deref(),
                message_id.as_deref(),
            )?;
            BridgeCommandInput::Status { lookup, message_id }
        }
        BridgeCommand::Resume => {
            let (lookup, message_id) = parse_lookup(
                transfer_id.as_deref(),
                source.as_deref(),
                destination.as_deref(),
                tx_hash.as_deref(),
                tx_signature.as_deref(),
                message_id.as_deref(),
            )?;
            BridgeCommandInput::Resume { lookup, message_id }
        }
        BridgeCommand::Reattest => {
            let (lookup, message_id) = parse_lookup(
                transfer_id.as_deref(),
                source.as_deref(),
                destination.as_deref(),
                tx_hash.as_deref(),
                tx_signature.as_deref(),
                message_id.as_deref(),
            )?;
            BridgeCommandInput::Reattest { lookup, message_id }
        }
        BridgeCommand::Receive => {
            let transfer_id_text = transfer_id.as_deref().ok_or("missing --transfer-id")?;
            let transfer_id =
                BridgeTransferId::parse(transfer_id_text).map_err(|_| "invalid transfer id")?;
            let destination = parse_chain(
                destination.as_deref(),
                "missing --destination",
                "unsupported bridge chain",
            )?;
            let payer = parse_address_for(
                destination,
                payer.as_deref(),
                "missing --payer",
                "invalid payer address",
            )?;
            let message_id = parse_message_id(message_id.as_deref())?;
            BridgeCommandInput::Receive {
                transfer_id,
                destination,
                payer,
                message_id,
            }
        }
    };

    let ethereum_rpc_url = resolve_endpoint(
        ethereum_flag.as_deref(),
        ethereum_env,
        DEFAULT_ETHEREUM_RPC_URL,
        "invalid Ethereum RPC URL",
    )?;
    let arbitrum_rpc_url = resolve_endpoint(
        arbitrum_flag.as_deref(),
        arbitrum_env,
        DEFAULT_ARBITRUM_RPC_URL,
        "invalid Arbitrum RPC URL",
    )?;
    let iris_url = resolve_endpoint(
        iris_flag.as_deref(),
        iris_env,
        DEFAULT_IRIS_URL,
        "invalid Iris URL",
    )?;

    Ok(Outcome::Parsed(ParsedBridgeCommand {
        command,
        input,
        execution,
        output_mode: if json {
            OutputMode::Json
        } else {
            OutputMode::Text
        },
        ethereum_rpc_url,
        arbitrum_rpc_url,
        iris_url,
        signer_socket,
    }))
}
