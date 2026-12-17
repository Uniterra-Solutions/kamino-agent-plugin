//! Terminal input: prompts, line reading and safe validation of external input.
//!
//! Every external address goes through the shared public-address constructor in
//! the components crate. Rejected input is never echoed in a prompt, an error or an
//! output stream; secret-like arrays, long keys, illegal characters and wrong
//! lengths all take the same fixed rejection reason.

use std::io::{self, Write};

use kamino_agent_component_wallet_binding::binding::parse_public_address;
use kamino_agent_data::contracts::{
    AddressCandidate, ConfirmationOutcome, ProcessResult, RebindConfirmation,
};
use kamino_agent_data::shapes::{Network, SafeError, SafeErrorCode, WalletAddress};

use super::task::{
    AddressInputOutcome, ConfirmationInputOutcome, address_input_flow, advance_address,
    advance_confirmation, confirmation_input_flow,
};

pub const ADDRESS_PROMPT: &str =
    "Public Solana address (read-only query target; never enter a seed or secret key): ";
pub const NETWORK_PROMPT: &str = "Network (mainnet-beta, devnet, testnet): ";

pub const INPUT_READ_FAILED: &str = "terminal input could not be read";
pub const PROMPT_WRITE_FAILED: &str = "terminal prompt could not be written";
pub const OUTPUT_WRITE_FAILED: &str = "terminal output could not be written";
pub const NO_ADDRESS_PROVIDED: &str = "no public address was provided";

/// Terminal streams split so interactive prompts never mix with command output.
///
/// Prompts are written to a separate channel (stderr in the standard adapter)
/// and `write_output` carries only the projected report document.
pub trait TerminalIo {
    fn write_prompt(&mut self, prompt: &str) -> Result<(), SafeError>;
    fn read_line(&mut self) -> Result<Option<String>, SafeError>;
    fn write_output(&mut self, content: &str) -> Result<(), SafeError>;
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
}

/// Remove only a trailing line ending supplied by the terminal; spaces are
/// preserved so accidental whitespace remains invalid input.
fn strip_line_ending(raw: &str) -> &str {
    raw.strip_suffix('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .unwrap_or(raw)
}

/// Validate one raw public-address input. The fixed rejection text never
/// repeats any part of the candidate.
pub fn parse_address_input(raw: &str) -> ProcessResult<WalletAddress> {
    parse_public_address(strip_line_ending(raw).to_string())
}

/// Read one raw address candidate through the address input task machine.
/// The candidate stays wrapped in its redacting shape; rejected input is
/// never echoed.
pub fn read_address_candidate(io: &mut impl TerminalIo) -> AddressInputOutcome<AddressCandidate> {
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

/// Prompt for and read one public address. EOF is a fixed refusal and read or
/// prompt failures are fixed errors; none of them carries raw input.
pub fn prompt_for_address(io: &mut impl TerminalIo) -> ProcessResult<WalletAddress> {
    let mut flow = advance_address(
        address_input_flow::State::Accepted,
        address_input_flow::Event::Begin,
    );
    if let Err(error) = io.write_prompt(ADDRESS_PROMPT) {
        flow = advance_address(flow, address_input_flow::Event::PromptFailed);
        return AddressInputOutcome::new(flow, ProcessResult::Failed(error)).result;
    }
    flow = advance_address(flow, address_input_flow::Event::PromptWritten);
    let outcome = match io.read_line() {
        Ok(Some(line)) => {
            flow = advance_address(flow, address_input_flow::Event::LineRead);
            let result = parse_address_input(&line);
            let event = match &result {
                ProcessResult::Completed(_) => address_input_flow::Event::InputAccepted,
                ProcessResult::Refused(_) => address_input_flow::Event::InputRejected,
                ProcessResult::Unavailable(_) => address_input_flow::Event::InputUnavailable,
                ProcessResult::Failed(_) => address_input_flow::Event::ReadFailed,
            };
            flow = advance_address(flow, event);
            result
        }
        Ok(None) => {
            flow = advance_address(flow, address_input_flow::Event::EndOfInput);
            ProcessResult::Refused(SafeError::new(
                SafeErrorCode::InvalidInput,
                NO_ADDRESS_PROVIDED,
            ))
        }
        Err(error) => {
            flow = advance_address(flow, address_input_flow::Event::ReadFailed);
            ProcessResult::Failed(error)
        }
    };
    AddressInputOutcome::new(flow, outcome).result
}

/// Validate a network name through the shared parser. Unsupported names are
/// refused with the fixed parser reason and never echoed.
pub fn parse_network_input(raw: &str) -> ProcessResult<Network> {
    match strip_line_ending(raw).trim().parse::<Network>() {
        Ok(network) => ProcessResult::Completed(network),
        Err(error) => ProcessResult::Refused(error),
    }
}

/// Prompt for and read a network name.
pub fn prompt_for_network(io: &mut impl TerminalIo) -> ProcessResult<Network> {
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
pub fn parse_confirmation_answer(raw: &str) -> ConfirmationOutcome {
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
pub fn prompt_for_rebind_confirmation(
    io: &mut impl TerminalIo,
    confirmation: &RebindConfirmation,
) -> ProcessResult<ConfirmationOutcome> {
    prompt_for_rebind_confirmation_outcome(io, confirmation).result
}
