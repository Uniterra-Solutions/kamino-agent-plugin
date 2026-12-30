//! v2 position-management CLI grammar, mode and single-endpoint selection.
//!
//! This module is the only position-management argv parser. Read-only binding
//! and query commands never pass through these rules. Inputs are checked
//! before any I/O: amounts are canonical ASCII decimals in
//! `1..=18446744073709551614`, addresses are canonical Base58 public keys, the
//! confirmation digest is exactly 64 hex characters, and only the explicit
//! `--execute --confirm-digest <64 hex>` pair selects execution.
//!
//! The RPC endpoint is resolved once from `--rpc-url`, then `UNICLAVIGER_RPC_URL`,
//! then the public mainnet-beta default. Each candidate is trimmed; blank
//! candidates are skipped; the first non-blank candidate must parse as an
//! `http(s)` URL with a host, no credentials and no fragment. An invalid
//! non-blank candidate is a syntax error and never falls back to a lower
//! priority candidate. Errors never echo raw input, and the parsed command's
//! debug output redacts the endpoint.

use std::collections::BTreeSet;
use std::fmt;
use std::str::FromStr;

use uniclaviger_data::contracts::OutputMode;
use uniclaviger_data::position::{
    CollateralN, LiquidityCap, LiquidityN, NetLiquidityN, PositionAction, PositionMode,
    PositionRequest, WithdrawAmount,
};
use uniclaviger_data::shapes::{AccountId, Network, Scope, WalletAddress};
use uniclaviger_data::write::{ConfirmationDigest, SignerSocketPath};

const DEFAULT_RPC_URL: &str = "https://api.mainnet-beta.solana.com";
const DEFAULT_CONFIG_ID: &str = "default";

const HELP_TEXT: &str = "\
usage: uniclaviger <deposit-collateral|withdraw-collateral|repay|borrow> --market <account> --reserve <account> [options]

commands:
  deposit-collateral  --liquidity-base-units <1..=18446744073709551614>
  withdraw-collateral (--collateral-base-units <1..=18446744073709551614> | --all)
  repay               --liquidity-base-units <1..=18446744073709551614>
  borrow              --liquidity-base-units <1..=18446744073709551614>

options:
  --obligation <account>          explicit obligation account
  --wallet <address>              explicit public wallet address (overrides a local binding)
  --json                          emit one tx-output/v2 JSON document instead of text
  --network <mainnet-beta>        only mainnet-beta is supported
  --config <id>                   local configuration identity (default: default)
  --rpc-url <url>                 single mainnet RPC endpoint
  --simulate-only                 explicit simulate-only mode (same as the default)
  --execute --confirm-digest <64 hex>
                                  execute only after the exact simulated preview digest
  --help, -h                      show this help

mode and privacy:
  No mode flag is identical to --simulate-only. Simulate-only reads from the
  single public RPC endpoint, builds and simulates the transaction, prints the
  preview and exits without signing or sending. The RPC endpoint sees your
  public wallet address and transaction intent; simulate-only never signs or sends
  and never opens a signer. Execution requires rerunning the same command with both --execute
  and --confirm-digest <64 hex>; a single flag, mixed modes, --yes, TTY
  confirmation, stdin and environment authorization are rejected. There is no
  flag that skips simulation.

endpoint:
  --rpc-url, then UNICLAVIGER_RPC_URL, then https://api.mainnet-beta.solana.com.
  Each candidate is trimmed, blank candidates are skipped, and the first
  non-blank candidate must be a valid http(s) URL with a host. An invalid
  non-blank candidate fails immediately and is never replaced by another
  endpoint. The same endpoint is used for every read, simulation and submit.
";

/// Result of parsing one position-management CLI invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PositionParseOutcome {
    Help,
    Parsed(ParsedPositionCommand),
    Syntax(PositionSyntaxError),
}

impl PositionParseOutcome {
    /// Input-stage exit code: help and a parsed request complete the input
    /// stage with 0, while syntax errors are stderr-only and exit 2. Final
    /// business outcomes use [`crate::position_report_exit_code`].
    pub fn exit_code(&self) -> u8 {
        match self {
            PositionParseOutcome::Help | PositionParseOutcome::Parsed(_) => 0,
            PositionParseOutcome::Syntax(_) => 2,
        }
    }
}

/// Fixed, input-free syntax error for the position-management CLI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PositionSyntaxError {
    message: &'static str,
}

impl PositionSyntaxError {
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

impl fmt::Display for PositionSyntaxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message)
    }
}

impl std::error::Error for PositionSyntaxError {}

/// Checked position-management request with its single selected endpoint and
/// output mode. `Debug` never prints the endpoint, which may carry provider
/// credentials in its path or query.
#[derive(Clone, PartialEq, Eq)]
pub struct ParsedPositionCommand {
    request: PositionRequest,
    rpc_url: String,
    output_mode: OutputMode,
    signer_socket: Option<SignerSocketPath>,
}

impl ParsedPositionCommand {
    pub fn request(&self) -> &PositionRequest {
        &self.request
    }

    pub fn rpc_url(&self) -> &str {
        &self.rpc_url
    }

    pub fn output_mode(&self) -> OutputMode {
        self.output_mode
    }

    pub fn signer_socket(&self) -> Option<&SignerSocketPath> {
        self.signer_socket.as_ref()
    }
}

impl fmt::Debug for ParsedPositionCommand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ParsedPositionCommand")
            .field("request", &self.request)
            .field("rpc_url", &"<redacted>")
            .field("output_mode", &self.output_mode)
            .finish()
    }
}

/// Help text for the four position-management commands.
pub fn position_help_text() -> &'static str {
    HELP_TEXT
}

use super::PositionCommandToken as Command;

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

fn parse_account(
    text: Option<String>,
    missing: &'static str,
    invalid: &'static str,
) -> Result<AccountId, &'static str> {
    let text = text.ok_or(missing)?;
    let parsed = WalletAddress::parse(&text).map_err(|_| invalid)?;
    Ok(AccountId::new(parsed.as_str()))
}

fn parse_wallet(text: Option<String>) -> Result<Option<WalletAddress>, &'static str> {
    match text {
        None => Ok(None),
        Some(value) => WalletAddress::parse(&value)
            .map(Some)
            .map_err(|_| "invalid wallet address"),
    }
}

fn resolve_rpc_url(flag: Option<&str>, env: Option<&str>) -> Result<String, &'static str> {
    for candidate in [flag, env] {
        let Some(raw) = candidate else {
            continue;
        };
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        if !valid_rpc_url(trimmed) {
            return Err("invalid mainnet RPC URL");
        }
        return Ok(trimmed.to_string());
    }
    Ok(DEFAULT_RPC_URL.to_string())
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

fn valid_rpc_url(raw: &str) -> bool {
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

/// Parse positional arguments (without the program name) and the
/// `UNICLAVIGER_RPC_URL` environment candidate.
///
/// Only `deposit-collateral`, `withdraw-collateral`, `repay` and `borrow` pass
/// through these write-grammar rules; read-only commands are routed elsewhere
/// and are reported here as an unsupported command without constructing a
/// request.
pub fn parse_position_argv(argv: &[String], env_rpc_url: Option<&str>) -> PositionParseOutcome {
    match parse_inner(argv, env_rpc_url) {
        Ok(Outcome::Help) => PositionParseOutcome::Help,
        Ok(Outcome::Parsed(parsed)) => PositionParseOutcome::Parsed(parsed),
        Err(message) => PositionParseOutcome::Syntax(PositionSyntaxError::new(message)),
    }
}

enum Outcome {
    Help,
    Parsed(ParsedPositionCommand),
}

fn parse_inner(argv: &[String], env_rpc_url: Option<&str>) -> Result<Outcome, &'static str> {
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
    let mut market: Option<String> = None;
    let mut reserve: Option<String> = None;
    let mut obligation: Option<String> = None;
    let mut wallet: Option<String> = None;
    let mut liquidity: Option<String> = None;
    let mut collateral: Option<String> = None;
    let mut confirm_digest: Option<String> = None;
    let mut rpc_flag: Option<String> = None;
    let mut config_id: Option<String> = None;
    let mut all_collateral = false;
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
            "--yes" | "-y" => return Err("unsupported confirmation option"),
            "--all" => {
                mark(&mut seen, "--all")?;
                all_collateral = true;
            }
            "--market" => {
                mark(&mut seen, "--market")?;
                market = Some(take_value(argv, &mut index)?);
            }
            "--reserve" => {
                mark(&mut seen, "--reserve")?;
                reserve = Some(take_value(argv, &mut index)?);
            }
            "--obligation" => {
                mark(&mut seen, "--obligation")?;
                obligation = Some(take_value(argv, &mut index)?);
            }
            "--wallet" => {
                mark(&mut seen, "--wallet")?;
                wallet = Some(take_value(argv, &mut index)?);
            }
            "--liquidity-base-units" => {
                mark(&mut seen, "--liquidity-base-units")?;
                liquidity = Some(take_value(argv, &mut index)?);
            }
            "--collateral-base-units" => {
                mark(&mut seen, "--collateral-base-units")?;
                collateral = Some(take_value(argv, &mut index)?);
            }
            "--confirm-digest" => {
                mark(&mut seen, "--confirm-digest")?;
                confirm_digest = Some(take_value(argv, &mut index)?);
            }
            "--rpc-url" => {
                mark(&mut seen, "--rpc-url")?;
                rpc_flag = Some(take_value(argv, &mut index)?);
            }
            "--config" => {
                mark(&mut seen, "--config")?;
                let value = take_value(argv, &mut index)?;
                if value.is_empty() {
                    return Err("configuration id must not be empty");
                }
                config_id = Some(value);
            }
            "--network" => {
                mark(&mut seen, "--network")?;
                let value = take_value(argv, &mut index)?;
                let network = Network::from_str(&value).map_err(|_| "unsupported network name")?;
                if network != Network::MainnetBeta {
                    return Err("only mainnet-beta is supported");
                }
            }
            "--version" | "-V" | "version" => return Err("unsupported option"),
            _ if arg.starts_with('-') => return Err("unsupported option"),
            _ => {
                if command_text.is_some() {
                    return Err("unexpected extra argument");
                }
                if super::position_command_from_token(arg).is_none() {
                    // Read-only commands are routed elsewhere and never take
                    // the write-only option rules.
                    return Err("unsupported command");
                }
                command_text = Some(arg);
            }
        }
        index += 1;
    }

    let command = super::position_command_from_token(command_text.ok_or("missing command")?)
        .ok_or("unsupported command")?;

    let action = match command {
        Command::DepositCollateral => {
            if collateral.is_some() || all_collateral {
                return Err("deposit-collateral accepts only --liquidity-base-units");
            }
            let text = liquidity
                .as_deref()
                .ok_or("deposit-collateral requires --liquidity-base-units")?;
            let amount =
                LiquidityN::parse_decimal(text).map_err(|_| "invalid liquidity base units")?;
            PositionAction::Deposit(amount)
        }
        Command::WithdrawCollateral => {
            if liquidity.is_some() {
                return Err("withdraw-collateral accepts only --collateral-base-units or --all");
            }
            match (collateral.as_deref(), all_collateral) {
                (Some(_), true) => return Err("use either --collateral-base-units or --all"),
                (Some(text), false) => {
                    let amount = CollateralN::parse_decimal(text)
                        .map_err(|_| "invalid collateral base units")?;
                    PositionAction::Withdraw(WithdrawAmount::Collateral(amount))
                }
                (None, true) => PositionAction::withdraw_all(),
                (None, false) => {
                    return Err("withdraw-collateral requires --collateral-base-units or --all");
                }
            }
        }
        Command::Repay => {
            if collateral.is_some() || all_collateral {
                return Err("repay accepts only --liquidity-base-units");
            }
            let text = liquidity
                .as_deref()
                .ok_or("repay requires --liquidity-base-units")?;
            let cap =
                LiquidityCap::parse_decimal(text).map_err(|_| "invalid liquidity base units")?;
            PositionAction::Repay(cap)
        }
        Command::Borrow => {
            if collateral.is_some() || all_collateral {
                return Err("borrow accepts only --liquidity-base-units");
            }
            let text = liquidity
                .as_deref()
                .ok_or("borrow requires --liquidity-base-units")?;
            let amount =
                NetLiquidityN::parse_decimal(text).map_err(|_| "invalid liquidity base units")?;
            PositionAction::Borrow(amount)
        }
    };

    let digest = match confirm_digest.as_deref() {
        Some(text) => {
            Some(ConfirmationDigest::parse_hex(text).map_err(|_| "invalid confirmation digest")?)
        }
        None => None,
    };
    let mode = match (simulate_only, execute, digest) {
        (true, true, _) => return Err("cannot mix --simulate-only with --execute"),
        (true, false, Some(_)) => return Err("cannot mix --simulate-only with --confirm-digest"),
        (false, true, None) => return Err("--execute requires --confirm-digest"),
        (false, false, Some(_)) => return Err("--confirm-digest requires --execute"),
        (false, true, Some(digest)) => PositionMode::Execute(digest),
        (false, false, None) | (true, false, None) => PositionMode::Simulate,
    };

    let market = parse_account(market, "missing --market", "invalid market account")?;
    let reserve = parse_account(reserve, "missing --reserve", "invalid reserve account")?;
    let obligation = match obligation {
        Some(text) => {
            let parsed = WalletAddress::parse(&text).map_err(|_| "invalid obligation account")?;
            Some(AccountId::new(parsed.as_str()))
        }
        None => None,
    };
    let wallet = parse_wallet(wallet)?;
    let scope = Scope::new(
        config_id.unwrap_or_else(|| DEFAULT_CONFIG_ID.to_string()),
        Network::MainnetBeta,
    );
    let request = PositionRequest::new(scope, wallet, market, obligation, reserve, action, mode)
        .map_err(|_| "invalid position request")?;
    let rpc_url = resolve_rpc_url(rpc_flag.as_deref(), env_rpc_url)?;
    Ok(Outcome::Parsed(ParsedPositionCommand {
        request,
        rpc_url,
        output_mode: if json {
            OutputMode::Json
        } else {
            OutputMode::Text
        },
        signer_socket,
    }))
}
