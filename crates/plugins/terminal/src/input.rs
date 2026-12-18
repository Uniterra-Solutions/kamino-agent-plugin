//! Terminal input: prompts, line reading and safe redaction of external input.
//!
//! Address validation belongs to the binding component's validation task; this
//! plugin returns only the raw text wrapped in the redacting candidate shape.
//! Raw input is never echoed in a prompt, an error or an output stream.

use std::io::{self, IsTerminal, Write};

use kamino_agent_data::contracts::OutputMode;
use kamino_agent_data::contracts::{
    AddressCandidate, ConfirmationOutcome, ProcessResult, RebindConfirmation,
};
#[cfg(test)]
use kamino_agent_data::shapes::Network;
use kamino_agent_data::shapes::{SafeError, SafeErrorCode};
use kamino_agent_data::write::Preview;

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
