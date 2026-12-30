//! Terminal input: prompts, line reading and safe redaction of external input.
//!
//! Address validation belongs to the binding component's validation task; this
//! plugin returns only the raw text wrapped in the redacting candidate shape.
//! Raw input is never echoed in a prompt, an error or an output stream.

use std::fmt;
use std::io::{self, IsTerminal, Write};
use std::str::FromStr;

use uniclaviger_data::contracts::OutputMode;
use uniclaviger_data::contracts::{
    AddressCandidate, ConfirmationOutcome, ProcessResult, RebindConfirmation,
};
use uniclaviger_data::shapes::Network;
use uniclaviger_data::shapes::{SafeError, SafeErrorCode};
use uniclaviger_data::write::Preview;

use super::task::{
    AddressInputOutcome, ConfirmationInputOutcome, WriteConfirmationAnswer,
    WriteConfirmationInputOutcome, address_input_flow, advance_address, advance_confirmation,
    advance_write_confirmation, confirmation_input_flow, write_confirmation_input_flow,
};

const ADDRESS_PROMPT: &str =
    "Public Solana address (read-only query target; never enter a seed or secret key): ";
#[cfg(test)]
const NETWORK_PROMPT: &str = "Network (mainnet-beta, devnet, testnet): ";

const INPUT_READ_FAILED: &str = "terminal input could not be read";
const PROMPT_WRITE_FAILED: &str = "terminal prompt could not be written";
const OUTPUT_WRITE_FAILED: &str = "terminal output could not be written";
const NO_ADDRESS_PROVIDED: &str = "no public address was provided";

const ROOT_USAGE: &str = "usage: uniclaviger <bind|view|show|unbind|clear|query> [--json] [--network <mainnet-beta|devnet|testnet>] [--config <id>] [--rpc-url <mainnet-rpc-url>] [--portfolio-url <mainnet-portfolio-api-url>] [--metrics-url <mainnet-metrics-api-url>]\n       uniclaviger <deposit-collateral|withdraw-collateral|repay|borrow> [--market <account> --reserve <account>] [--obligation <account>] [--wallet <address>] [--json] [--network <mainnet-beta>] [--config <id>] [--rpc-url <mainnet-rpc-url>] [--signer-socket <path>] [--simulate-only] [--execute --confirm-digest <64 hex>]\n       uniclaviger deposit-collateral --liquidity-base-units <u64>\n       uniclaviger withdraw-collateral (--collateral-base-units <u64> | --all)\n       uniclaviger repay --liquidity-base-units <u64>\n       uniclaviger borrow --liquidity-base-units <u64>\n       uniclaviger --version";
const SIGNER_SOCKET_HELP: &str = "  --signer-socket <path>          execute-only Unix signer socket (overrides UNICLAVIGER_SIGNER_SOCKET)";

/// Which help document the terminal root recognition selected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RootHelpTopic {
    Root,
    Bridge,
    Position,
}

/// Recognized root/read/bind command after resolving all documented aliases.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RootCommand {
    Bind,
    View,
    Unbind,
    Query,
}

/// Recognized root command with all raw options that the Host runtime needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedRootCommand {
    command: RootCommand,
    json: bool,
    network: Network,
    config_id: String,
    rpc_url: Option<String>,
    portfolio_url: Option<String>,
    metrics_url: Option<String>,
}

impl ParsedRootCommand {
    pub fn command(&self) -> RootCommand {
        self.command
    }

    pub fn json(&self) -> bool {
        self.json
    }

    pub fn network(&self) -> Network {
        self.network
    }

    pub fn config_id(&self) -> &str {
        &self.config_id
    }

    pub fn rpc_url(&self) -> Option<&str> {
        self.rpc_url.as_deref()
    }

    pub fn portfolio_url(&self) -> Option<&str> {
        self.portfolio_url.as_deref()
    }

    pub fn metrics_url(&self) -> Option<&str> {
        self.metrics_url.as_deref()
    }
}

/// Fixed, input-free root syntax error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RootSyntaxError {
    message: &'static str,
}

impl RootSyntaxError {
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

impl fmt::Display for RootSyntaxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message)
    }
}

impl std::error::Error for RootSyntaxError {}

/// Terminal root recognition outcome.
///
/// Bridge tokens win over position tokens; each specialized entry keeps its
/// own help predicate and `help` only counts in leading position. Late syntax
/// errors are the ones the original root scanner reported after the store
/// location step (write-only options on read commands and unknown commands).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RootParseOutcome {
    Help(RootHelpTopic),
    Version,
    MissingCommand,
    Bridge,
    Position,
    Command(ParsedRootCommand),
    Syntax(RootSyntaxError),
    LateSyntax(RootSyntaxError),
}

/// Parse the complete process argv (without the program name) exactly once.
///
/// This is the single command-recognition entry for the CLI: bridge and
/// position dispatch, root aliases, help/version branches and error ordering
/// are all decided here and never rediscovered by the Host.
pub fn parse_root_argv(argv: &[String]) -> RootParseOutcome {
    if super::is_bridge_invocation(argv) {
        return if super::argv_requests_help(argv) {
            RootParseOutcome::Help(RootHelpTopic::Bridge)
        } else {
            RootParseOutcome::Bridge
        };
    }
    if super::is_position_invocation(argv) {
        return if super::argv_requests_help(argv) {
            RootParseOutcome::Help(RootHelpTopic::Position)
        } else {
            RootParseOutcome::Position
        };
    }

    let mut json = false;
    let mut network = Network::MainnetBeta;
    let mut config_id = "default".to_string();
    let mut rpc_url: Option<String> = None;
    let mut portfolio_url: Option<String> = None;
    let mut metrics_url: Option<String> = None;
    let mut command: Option<&str> = None;
    let mut show_version = false;
    let mut write_flags_used = false;
    let mut index = 0usize;
    while index < argv.len() {
        let arg = argv[index].as_str();
        match arg {
            "--json" => json = true,
            "--version" | "-V" | "version" => show_version = true,
            "--network" => {
                index += 1;
                let Some(value) = argv.get(index) else {
                    return RootParseOutcome::Syntax(RootSyntaxError::new("missing network name"));
                };
                network = match Network::from_str(value) {
                    Ok(network) => network,
                    Err(_) => {
                        return RootParseOutcome::Syntax(RootSyntaxError::new(
                            "unsupported network name",
                        ));
                    }
                };
            }
            "--config" => {
                index += 1;
                let Some(value) = argv.get(index) else {
                    return RootParseOutcome::Syntax(RootSyntaxError::new(
                        "missing configuration id",
                    ));
                };
                if value.is_empty() {
                    return RootParseOutcome::Syntax(RootSyntaxError::new(
                        "configuration id must not be empty",
                    ));
                }
                config_id = value.clone();
            }
            "--rpc-url" => {
                index += 1;
                let Some(value) = argv.get(index) else {
                    return RootParseOutcome::Syntax(RootSyntaxError::new(
                        "missing mainnet RPC endpoint",
                    ));
                };
                rpc_url = Some(value.clone());
            }
            "--portfolio-url" => {
                index += 1;
                let Some(value) = argv.get(index) else {
                    return RootParseOutcome::Syntax(RootSyntaxError::new(
                        "missing mainnet portfolio API endpoint",
                    ));
                };
                portfolio_url = Some(value.clone());
            }
            "--metrics-url" => {
                index += 1;
                let Some(value) = argv.get(index) else {
                    return RootParseOutcome::Syntax(RootSyntaxError::new(
                        "missing mainnet metrics API endpoint",
                    ));
                };
                metrics_url = Some(value.clone());
            }
            "--signer-socket" => {
                index += 1;
                if argv.get(index).is_none() {
                    return RootParseOutcome::Syntax(RootSyntaxError::new(
                        "missing signer socket path",
                    ));
                }
                write_flags_used = true;
            }
            "--market" => {
                index += 1;
                if argv.get(index).is_none() {
                    return RootParseOutcome::Syntax(RootSyntaxError::new(
                        "missing market account",
                    ));
                }
                write_flags_used = true;
            }
            "--obligation" => {
                index += 1;
                if argv.get(index).is_none() {
                    return RootParseOutcome::Syntax(RootSyntaxError::new(
                        "missing obligation account",
                    ));
                }
                write_flags_used = true;
            }
            "--reserve" => {
                index += 1;
                if argv.get(index).is_none() {
                    return RootParseOutcome::Syntax(RootSyntaxError::new(
                        "missing reserve account",
                    ));
                }
                write_flags_used = true;
            }
            "--liquidity-base-units" => {
                index += 1;
                if argv.get(index).is_none() {
                    return RootParseOutcome::Syntax(RootSyntaxError::new(
                        "missing liquidity base units",
                    ));
                }
                write_flags_used = true;
            }
            "--collateral-base-units" => {
                index += 1;
                if argv.get(index).is_none() {
                    return RootParseOutcome::Syntax(RootSyntaxError::new(
                        "missing collateral base units",
                    ));
                }
                write_flags_used = true;
            }
            "--all" => write_flags_used = true,
            "--wallet" => {
                index += 1;
                if argv.get(index).is_none() {
                    return RootParseOutcome::Syntax(RootSyntaxError::new(
                        "missing wallet address",
                    ));
                }
                write_flags_used = true;
            }
            "--confirm-digest" => {
                index += 1;
                if argv.get(index).is_none() {
                    return RootParseOutcome::Syntax(RootSyntaxError::new(
                        "missing confirmation digest",
                    ));
                }
                write_flags_used = true;
            }
            "--help" | "-h" | "help" => {
                return RootParseOutcome::Help(RootHelpTopic::Root);
            }
            _ if arg.starts_with('-') => {
                return RootParseOutcome::Syntax(RootSyntaxError::new("unsupported option"));
            }
            _ => {
                if command.is_some() {
                    return RootParseOutcome::Syntax(RootSyntaxError::new(
                        "unexpected extra argument",
                    ));
                }
                command = Some(arg);
            }
        }
        index += 1;
    }

    if show_version {
        return RootParseOutcome::Version;
    }
    let Some(command) = command else {
        return RootParseOutcome::MissingCommand;
    };
    if write_flags_used {
        return RootParseOutcome::LateSyntax(RootSyntaxError::new("unsupported option"));
    }
    let command = match command {
        "bind" => RootCommand::Bind,
        "view" | "show" => RootCommand::View,
        "unbind" | "clear" => RootCommand::Unbind,
        "query" | "positions" => RootCommand::Query,
        _ => return RootParseOutcome::LateSyntax(RootSyntaxError::new("unsupported command")),
    };
    RootParseOutcome::Command(ParsedRootCommand {
        command,
        json,
        network,
        config_id,
        rpc_url,
        portfolio_url,
        metrics_url,
    })
}

/// ShowHelp: the single source of every help document. Root help ends with the
/// historical newline; position and bridge help append the shared execute-only
/// signer-socket option line.
pub fn show_help(topic: RootHelpTopic) -> String {
    match topic {
        RootHelpTopic::Root => format!("{ROOT_USAGE}\n"),
        RootHelpTopic::Bridge => {
            let mut text = crate::bridge_input::bridge_help_text()
                .trim_end()
                .to_string();
            text.push('\n');
            text.push_str(SIGNER_SOCKET_HELP);
            text.push('\n');
            text
        }
        RootHelpTopic::Position => {
            let mut text = crate::position_input::position_help_text()
                .trim_end()
                .to_string();
            text.push('\n');
            text.push_str(SIGNER_SOCKET_HELP);
            text.push('\n');
            text
        }
    }
}

/// ShowVersion: the single source of the CLI version line.
pub fn show_version() -> String {
    format!("uniclaviger {}\n", env!("CARGO_PKG_VERSION"))
}

/// Terminal streams split so interactive prompts never mix with command output.
///
/// Prompts are written to a separate channel (stderr in the standard adapter)
/// and `write_output` carries only the projected report document.
pub trait TerminalIo {
    fn write_prompt(&mut self, prompt: &str) -> Result<(), SafeError>;
    fn read_line(&mut self) -> Result<Option<String>, SafeError>;
    fn write_output(&mut self, content: &str) -> Result<(), SafeError>;
    /// Whether explicit interactive prompt confirmation is available. Test
    /// doubles default to non-interactive and therefore require the staged
    /// `--confirm-digest` input.
    fn is_interactive(&self) -> bool {
        false
    }
}

/// Standard terminal adapter: prompts on stderr, report output on stdout.
#[derive(Debug, Default, Clone, Copy)]
pub struct StdioTerminal;

impl TerminalIo for StdioTerminal {
    fn write_prompt(&mut self, prompt: &str) -> Result<(), SafeError> {
        let mut stderr = io::stderr().lock();
        stderr
            .write_all(prompt.as_bytes())
            .map_err(|_| SafeError::new(SafeErrorCode::OutputFailed, PROMPT_WRITE_FAILED))?;
        stderr
            .flush()
            .map_err(|_| SafeError::new(SafeErrorCode::OutputFailed, PROMPT_WRITE_FAILED))
    }

    fn read_line(&mut self) -> Result<Option<String>, SafeError> {
        let mut line = String::new();
        match io::stdin().read_line(&mut line) {
            Ok(0) => Ok(None),
            Ok(_) => Ok(Some(line)),
            Err(_) => Err(SafeError::new(
                SafeErrorCode::InvalidInput,
                INPUT_READ_FAILED,
            )),
        }
    }

    fn write_output(&mut self, content: &str) -> Result<(), SafeError> {
        let mut stdout = io::stdout().lock();
        stdout
            .write_all(content.as_bytes())
            .map_err(|_| SafeError::new(SafeErrorCode::OutputFailed, OUTPUT_WRITE_FAILED))?;
        if !content.ends_with('\n') {
            stdout
                .write_all(b"\n")
                .map_err(|_| SafeError::new(SafeErrorCode::OutputFailed, OUTPUT_WRITE_FAILED))?;
        }
        stdout
            .flush()
            .map_err(|_| SafeError::new(SafeErrorCode::OutputFailed, OUTPUT_WRITE_FAILED))
    }

    fn is_interactive(&self) -> bool {
        io::stdin().is_terminal() && io::stderr().is_terminal()
    }
}

/// Remove only a trailing line ending supplied by the terminal; spaces are
/// preserved so accidental whitespace remains invalid input.
fn strip_line_ending(raw: &str) -> &str {
    raw.strip_suffix('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .unwrap_or(raw)
}

/// Read one raw address candidate through the address input task machine.
/// The candidate stays wrapped in its redacting shape; rejected input is
/// never echoed.
fn read_address_candidate(
    io: &mut (impl TerminalIo + ?Sized),
) -> AddressInputOutcome<AddressCandidate> {
    let mut flow = advance_address(
        address_input_flow::State::Accepted,
        address_input_flow::Event::Begin,
    );
    if let Err(error) = io.write_prompt(ADDRESS_PROMPT) {
        flow = advance_address(flow, address_input_flow::Event::PromptFailed);
        return AddressInputOutcome::new(flow, ProcessResult::Failed(error));
    }
    flow = advance_address(flow, address_input_flow::Event::PromptWritten);
    match io.read_line() {
        Ok(Some(line)) => {
            let raw = strip_line_ending(&line);
            flow = advance_address(flow, address_input_flow::Event::CandidateRead);
            AddressInputOutcome::new(
                flow,
                ProcessResult::Completed(AddressCandidate::from_input(raw.to_string())),
            )
        }
        Ok(None) => {
            flow = advance_address(flow, address_input_flow::Event::EndOfInput);
            AddressInputOutcome::new(
                flow,
                ProcessResult::Refused(SafeError::new(
                    SafeErrorCode::InvalidInput,
                    NO_ADDRESS_PROVIDED,
                )),
            )
        }
        Err(error) => {
            flow = advance_address(flow, address_input_flow::Event::ReadFailed);
            AddressInputOutcome::new(flow, ProcessResult::Failed(error))
        }
    }
}

/// Address input task wrapper over terminal streams. The task returns the
/// redacted raw candidate; the binding component validates it.
pub struct AddressInputTask<'a> {
    io: &'a mut dyn TerminalIo,
}

impl<'a> AddressInputTask<'a> {
    pub fn new(io: &'a mut dyn TerminalIo) -> Self {
        Self { io }
    }

    pub fn run(&mut self) -> AddressInputOutcome<AddressCandidate> {
        read_address_candidate(self.io)
    }
}

/// Validate a network name through the shared parser. Unsupported names are
/// refused with the fixed parser reason and never echoed.
#[cfg(test)]
fn parse_network_input(raw: &str) -> ProcessResult<Network> {
    match strip_line_ending(raw).trim().parse::<Network>() {
        Ok(network) => ProcessResult::Completed(network),
        Err(error) => ProcessResult::Refused(error),
    }
}

/// Prompt for and read a network name.
#[cfg(test)]
fn prompt_for_network(io: &mut impl TerminalIo) -> ProcessResult<Network> {
    if let Err(error) = io.write_prompt(NETWORK_PROMPT) {
        return ProcessResult::Failed(error);
    }
    match io.read_line() {
        Ok(Some(line)) => parse_network_input(&line),
        Ok(None) => ProcessResult::Refused(SafeError::new(
            SafeErrorCode::InvalidInput,
            "no network was provided",
        )),
        Err(error) => ProcessResult::Failed(error),
    }
}

/// Map one raw confirmation answer to an explicit outcome. Only an explicit
/// affirmative is a confirmation; every other answer, including silence, keeps
/// the current binding. The raw answer is never included in any result.
fn parse_confirmation_answer(raw: &str) -> ConfirmationOutcome {
    let answer = strip_line_ending(raw).trim();
    if answer.eq_ignore_ascii_case("yes") || answer.eq_ignore_ascii_case("y") {
        ConfirmationOutcome::Confirmed
    } else if answer.eq_ignore_ascii_case("no") || answer.eq_ignore_ascii_case("n") {
        ConfirmationOutcome::Cancelled
    } else {
        ConfirmationOutcome::Unconfirmed
    }
}

/// Rebind confirmation input task wrapper over terminal streams.
pub struct ConfirmationInputTask<'a> {
    io: &'a mut dyn TerminalIo,
}

impl<'a> ConfirmationInputTask<'a> {
    pub fn new(io: &'a mut dyn TerminalIo) -> Self {
        Self { io }
    }

    pub fn run(&mut self, confirmation: &RebindConfirmation) -> ConfirmationInputOutcome {
        prompt_for_rebind_confirmation_outcome(self.io, confirmation)
    }
}

fn prompt_for_rebind_confirmation_outcome(
    io: &mut (impl TerminalIo + ?Sized),
    confirmation: &RebindConfirmation,
) -> ConfirmationInputOutcome {
    let mut flow = advance_confirmation(
        confirmation_input_flow::State::Accepted,
        confirmation_input_flow::Event::Begin,
    );
    let prompt = format!(
        "Change the bound public address for configuration {} on {}?\n\
         Current: {}\n\
         Proposed: {}\n\
         This changes only the local read-only query target; it does not prove ownership or grant signing authority.\n\
         Type yes to confirm or no to cancel: ",
        confirmation.scope.config_id.0,
        confirmation.scope.network,
        confirmation.current,
        confirmation.proposed
    );
    if let Err(error) = io.write_prompt(&prompt) {
        flow = advance_confirmation(flow, confirmation_input_flow::Event::PromptFailed);
        return ConfirmationInputOutcome::new(flow, ProcessResult::Failed(error));
    }
    flow = advance_confirmation(flow, confirmation_input_flow::Event::PromptWritten);
    match io.read_line() {
        Ok(Some(line)) => {
            flow = advance_confirmation(flow, confirmation_input_flow::Event::LineRead);
            let answer = parse_confirmation_answer(&line);
            let event = match answer {
                ConfirmationOutcome::Confirmed => confirmation_input_flow::Event::AnsweredConfirmed,
                ConfirmationOutcome::Cancelled => confirmation_input_flow::Event::AnsweredCancelled,
                ConfirmationOutcome::Unconfirmed => {
                    confirmation_input_flow::Event::AnsweredUnconfirmed
                }
            };
            flow = advance_confirmation(flow, event);
            ConfirmationInputOutcome::new(flow, ProcessResult::Completed(answer))
        }
        Ok(None) => {
            flow = advance_confirmation(flow, confirmation_input_flow::Event::EndOfInput);
            ConfirmationInputOutcome::new(
                flow,
                ProcessResult::Completed(ConfirmationOutcome::Unconfirmed),
            )
        }
        Err(error) => {
            flow = advance_confirmation(flow, confirmation_input_flow::Event::ReadFailed);
            ConfirmationInputOutcome::new(flow, ProcessResult::Failed(error))
        }
    }
}

/// Prompt with the verified old and new full addresses and the scope, then
/// read an explicit confirmation answer. Only validated addresses are placed
/// in the prompt.
#[cfg(test)]
fn prompt_for_rebind_confirmation(
    io: &mut impl TerminalIo,
    confirmation: &RebindConfirmation,
) -> ProcessResult<ConfirmationOutcome> {
    prompt_for_rebind_confirmation_outcome(io, confirmation).result
}

/// Parse a typed write confirmation answer. Only the full confirmation digest
/// confirms; blank, wrong digest and explicit cancel never confirm.
fn parse_write_confirmation_answer(raw: &str, digest: &str) -> WriteConfirmationAnswer {
    let answer = strip_line_ending(raw).trim();
    if answer.is_empty() {
        return WriteConfirmationAnswer::RequiresDigest;
    }
    if answer.eq_ignore_ascii_case("no")
        || answer.eq_ignore_ascii_case("n")
        || answer.eq_ignore_ascii_case("cancel")
    {
        return WriteConfirmationAnswer::Declined;
    }
    if answer.eq_ignore_ascii_case(digest) {
        WriteConfirmationAnswer::Confirmed
    } else {
        WriteConfirmationAnswer::DigestMismatch
    }
}

/// Write-preview confirmation input task. On an interactive TTY in text mode
/// it prompts for the full confirmation digest; every other mode returns
/// `RequiresDigest` so the Host uses the explicit two-stage digest flow.
pub struct WriteConfirmationInputTask<'a> {
    io: &'a mut dyn TerminalIo,
}

impl<'a> WriteConfirmationInputTask<'a> {
    pub fn new(io: &'a mut dyn TerminalIo) -> Self {
        Self { io }
    }

    pub fn run(&mut self, preview: &Preview, mode: OutputMode) -> WriteConfirmationInputOutcome {
        let digest = preview.confirmation_digest().to_hex();
        let mut flow = advance_write_confirmation(
            write_confirmation_input_flow::State::Accepted,
            write_confirmation_input_flow::Event::Begin,
        );
        if mode != OutputMode::Text || !self.io.is_interactive() {
            flow = advance_write_confirmation(
                flow,
                write_confirmation_input_flow::Event::NonInteractive,
            );
            return WriteConfirmationInputOutcome::new_write(
                flow,
                ProcessResult::Completed(WriteConfirmationAnswer::RequiresDigest),
            );
        }
        let prompt = format!(
            "Confirm this write by typing the full confirmation digest, or type no to cancel.\nConfirmation digest: {digest}\n> "
        );
        if let Err(error) = self.io.write_prompt(&prompt) {
            flow = advance_write_confirmation(
                flow,
                write_confirmation_input_flow::Event::PromptFailed,
            );
            return WriteConfirmationInputOutcome::new_write(flow, ProcessResult::Failed(error));
        }
        flow =
            advance_write_confirmation(flow, write_confirmation_input_flow::Event::PromptWritten);
        match self.io.read_line() {
            Ok(Some(line)) => {
                flow = advance_write_confirmation(
                    flow,
                    write_confirmation_input_flow::Event::LineRead,
                );
                let answer = parse_write_confirmation_answer(&line, &digest);
                let event = match answer {
                    WriteConfirmationAnswer::Confirmed => {
                        write_confirmation_input_flow::Event::AnsweredConfirmed
                    }
                    WriteConfirmationAnswer::Declined => {
                        write_confirmation_input_flow::Event::AnsweredDeclined
                    }
                    WriteConfirmationAnswer::RequiresDigest => {
                        write_confirmation_input_flow::Event::EndOfInput
                    }
                    WriteConfirmationAnswer::DigestMismatch => {
                        write_confirmation_input_flow::Event::AnsweredMismatch
                    }
                };
                flow = advance_write_confirmation(flow, event);
                WriteConfirmationInputOutcome::new_write(flow, ProcessResult::Completed(answer))
            }
            Ok(None) => {
                flow = advance_write_confirmation(
                    flow,
                    write_confirmation_input_flow::Event::EndOfInput,
                );
                WriteConfirmationInputOutcome::new_write(
                    flow,
                    ProcessResult::Completed(WriteConfirmationAnswer::RequiresDigest),
                )
            }
            Err(error) => {
                flow = advance_write_confirmation(
                    flow,
                    write_confirmation_input_flow::Event::ReadFailed,
                );
                WriteConfirmationInputOutcome::new_write(flow, ProcessResult::Failed(error))
            }
        }
    }
}

#[cfg(test)]
mod tests;
