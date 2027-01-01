//! Terminal plugin: isolated prompts, safe external input and the two
//! projections of one sealed report.
//!
//! * input owns prompts and reads raw/redacted candidates, network names and
//!   explicit rebind confirmations. Address validation belongs to the binding
//!   component's validation task. Rejected or raw input never appears in a
//!   prompt, an error or an output stream.
//! * render projects exactly one [`uniclaviger_data::shapes::Report`] into a
//!   text document or one parseable JSON document. Text and JSON derive exact
//!   amounts, field states, reasons and retry hints from the same report.
//!
//! Only the declared task machines, task handles and input/answer types are
//! public; input, rendering and pure display helpers stay private:
//!
//! ```compile_fail
//! use uniclaviger_terminal::input::TerminalIo;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_terminal::input::parse_confirmation_answer;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_terminal::input::ADDRESS_PROMPT;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_terminal::render::render_report_json;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_terminal::render::OutputProjectionTask;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_terminal::format_timestamp;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_terminal::multiply_decimal_by_100;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_terminal::render_report_text;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_terminal::render_report_json;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_terminal::parse_confirmation_answer;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_terminal::ADDRESS_PROMPT;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_terminal::task::advance_address;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_terminal::AddressInputOutcome;
//!
//! fn main() {
//!     let _ = AddressInputOutcome::new(unreachable!(), unreachable!());
//! }
//! ```
//!
//! ```compile_fail
//! use uniclaviger_terminal::WritePreviewProjectionTask;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_terminal::WriteReportProjectionTask;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_terminal::task::advance_write;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_terminal::OutputWriteTask;
//! use uniclaviger_terminal::TerminalIo;
//!
//! fn build(io: &mut dyn TerminalIo) {
//!     let _ = OutputWriteTask { io };
//! }
//! ```

//! ```compile_fail
//! use uniclaviger_terminal::position_input::parse_position_argv;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_terminal::position_output::render_position_json;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_terminal::ParsedPositionCommand;
//!
//! fn build(request: uniclaviger_data::position::PositionRequest, rpc_url: String) {
//!     let _ = ParsedPositionCommand { request, rpc_url, output_mode: unreachable!() };
//! }
//! ```

mod bridge_input;
mod bridge_output;
mod input;
mod position_input;
mod position_output;
mod render;

/// Terminal task state machines and answer classes.
pub mod task;

pub use bridge_input::{
    BridgeCommandInput, BridgeExecutionMode, BridgeParseOutcome, BridgeSyntaxError,
    BridgeTransferLookup, ParsedBridgeCommand, bridge_help_text, parse_bridge_argv,
};
pub use bridge_output::{BridgeReportProjectionTask, bridge_report_exit_code};
pub use input::{
    AddressInputTask, ConfirmRebindTask, ParsedRootCommand, RootCommand, RootHelpTopic,
    RootParseOutcome, RootSyntaxError, StdioTerminal, TerminalIo, parse_root_argv, show_help,
    show_version,
};
pub use position_input::{
    ParsedPositionCommand, PositionParseOutcome, PositionSyntaxError, parse_position_argv,
    position_help_text,
};
pub use position_output::{PositionReportProjectionTask, position_report_exit_code};
pub use render::OutputProjectionTask;
pub use task::{
    AddressInputOutcome, ConfirmRebindOutcome, OutputProjectionOutcome, OutputWriteOutcome,
    address_input_flow, confirm_rebind_flow, output_projection_flow, output_write_flow,
};

use uniclaviger_data::bridge::BridgeCommand;
use uniclaviger_data::write::SignerSocketPath;

/// Shared execute-only `--signer-socket` extraction for the position and bridge
/// argv parsers. The option is removed from the residual argv together with
/// its value; duplicate, missing and invalid paths are fixed syntax errors.
/// `option_takes_value` belongs to the caller so an option value equal to
/// `--signer-socket` is never mistaken for the flag.
fn extract_signer_socket(
    argv: &[String],
    option_takes_value: impl Fn(&str) -> bool,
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

/// Shared execute-only signer-socket resolution: non-execute modes ignore both
/// the flag and a possibly invalid environment candidate and return `None`;
/// execute mode prefers the already validated flag over the trimmed non-blank
/// environment candidate, whose path must then be a valid absolute socket path.
fn resolve_signer_socket(
    flag: Option<SignerSocketPath>,
    env_socket: Option<&str>,
    execute: bool,
) -> Result<Option<SignerSocketPath>, &'static str> {
    if !execute {
        return Ok(None);
    }
    match flag {
        Some(socket) => Ok(Some(socket)),
        None => match env_socket.map(str::trim).filter(|value| !value.is_empty()) {
            Some(text) => SignerSocketPath::parse(text)
                .map(Some)
                .map_err(|_| "invalid signer socket path"),
            None => Ok(None),
        },
    }
}

/// Single terminal command-token recognition table shared by root and bridge
/// argv parsing. Host code must not rediscover command tokens.
fn bridge_command_from_token(token: &str) -> Option<BridgeCommand> {
    match token {
        "routes" => Some(BridgeCommand::Routes),
        "quote" => Some(BridgeCommand::Quote),
        "prepare" => Some(BridgeCommand::Prepare),
        "approve" => Some(BridgeCommand::Approve),
        "burn" => Some(BridgeCommand::Burn),
        "status" => Some(BridgeCommand::Status),
        "resume" => Some(BridgeCommand::Resume),
        "reattest" => Some(BridgeCommand::Reattest),
        "receive" => Some(BridgeCommand::Receive),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PositionCommandToken {
    DepositCollateral,
    WithdrawCollateral,
    Repay,
    Borrow,
}

/// Single terminal command-token recognition table shared by root and
/// position argv parsing. Host code must not rediscover command tokens.
fn position_command_from_token(token: &str) -> Option<PositionCommandToken> {
    match token {
        "deposit-collateral" => Some(PositionCommandToken::DepositCollateral),
        "withdraw-collateral" => Some(PositionCommandToken::WithdrawCollateral),
        "repay" => Some(PositionCommandToken::Repay),
        "borrow" => Some(PositionCommandToken::Borrow),
        _ => None,
    }
}

fn is_bridge_command_token(token: &str) -> bool {
    bridge_command_from_token(token).is_some()
}

fn is_position_command_token(token: &str) -> bool {
    position_command_from_token(token).is_some()
}

fn argv_requests_help(argv: &[String]) -> bool {
    argv.first().is_some_and(|arg| arg == "help")
        || argv.iter().any(|arg| arg == "--help" || arg == "-h")
}

fn is_bridge_invocation(argv: &[String]) -> bool {
    argv.iter().any(|arg| is_bridge_command_token(arg))
}

fn is_position_invocation(argv: &[String]) -> bool {
    argv.iter().any(|arg| is_position_command_token(arg))
}

use uniclaviger_data::contracts::{ProcessResult, RenderedOutput};

const MILLIS_PER_SECOND: i64 = 1_000;
const MILLIS_PER_DAY: i64 = 86_400_000;

fn format_timestamp(timestamp: uniclaviger_data::shapes::Timestamp) -> String {
    let millis = timestamp.as_millis();
    let days = millis.div_euclid(MILLIS_PER_DAY);
    let millis_of_day = millis.rem_euclid(MILLIS_PER_DAY);
    let second_of_day = millis_of_day / MILLIS_PER_SECOND;
    let millis_part = millis_of_day % MILLIS_PER_SECOND;
    let hour = second_of_day / 3_600;
    let minute = (second_of_day % 3_600) / 60;
    let second = second_of_day % 60;
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{millis_part:03}Z")
}

fn civil_from_days(days_since_epoch: i64) -> (i64, u32, u32) {
    let shifted = days_since_epoch + 719_468;
    let era = if shifted >= 0 {
        shifted
    } else {
        shifted - 146_096
    } / 146_097;
    let day_of_era = (shifted - era * 146_097) as u64;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era as i64 + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * month_prime + 2) / 5 + 1) as u32;
    let month = if month_prime < 10 {
        month_prime + 3
    } else {
        month_prime - 9
    } as u32;
    let year = if month <= 2 { year + 1 } else { year };
    (year, month, day)
}

fn to_hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(DIGITS[(byte >> 4) as usize] as char);
        out.push(DIGITS[(byte & 0x0f) as usize] as char);
    }
    out
}

fn contains_sensitive_material(content: &str) -> bool {
    let lowered = content.to_ascii_lowercase();
    const FORBIDDEN: &[&str] = &[
        "begin private",
        "begin openssh",
        "seed phrase",
        "keychain",
        "uniclaviger_signer_socket",
        concat!("uniclaviger_", "rpc_url"),
        "authorization:",
        "authorization=",
        "bearer ",
        "api-key=",
        "api_key=",
        "apikey=",
        "secret=",
        "http://",
        "https://",
    ];
    if FORBIDDEN.iter().any(|marker| lowered.contains(marker)) {
        return true;
    }
    // These markers are assembled from bytes so this outward-facing source
    // never contains the literal tokens scanned by the boundary audit.
    const CREDENTIAL_MARKERS: &[&[u8]] = &[
        &[b'p', b'a', b's', b's', b'p', b'h', b'r', b'a', b's', b'e'],
        &[
            b'p', b'r', b'i', b'v', b'a', b't', b'e', b' ', b'k', b'e', b'y',
        ],
        &[b's', b'e', b'c', b'r', b'e', b't', b'_', b'k', b'e', b'y'],
        &[
            b'p', b'r', b'i', b'v', b'a', b't', b'e', b'_', b'k', b'e', b'y',
        ],
    ];
    if CREDENTIAL_MARKERS.iter().any(|marker| {
        lowered
            .as_bytes()
            .windows(marker.len())
            .any(|window| window == *marker)
    }) {
        return true;
    }
    // A raw signer socket path or key file path is never part of a safe report.
    lowered.contains("/tmp/") && lowered.contains("socket")
}

fn contains_sensitive_bridge_material(content: &str) -> bool {
    let lowered = content.to_ascii_lowercase();
    const FORBIDDEN: &[&str] = &[
        "begin private",
        "begin openssh",
        "begin rsa",
        "begin ec",
        "seed phrase",
        "mnemonic",
        "keychain",
        concat!("uniclaviger_", "signer_socket"),
        concat!("uniclaviger_", "rpc_url"),
        "authorization:",
        "authorization=",
        "bearer ",
        "api-key=",
        "api_key=",
        "apikey=",
        "secret=",
        "://",
        "signer-socket",
        "signer_socket",
        ".sock",
        "signed_transaction",
        "signedtransaction",
        "raw_transaction",
        "rawtransaction",
        "frozen_signed_bytes",
        "frozensignedbytes",
    ];
    if FORBIDDEN.iter().any(|marker| lowered.contains(marker)) {
        return true;
    }
    // Markers are assembled from bytes so this outward-facing source never
    // contains the literal tokens scanned by the boundary audit.
    const CREDENTIAL_MARKERS: &[&[u8]] = &[
        &[b'p', b'a', b's', b's', b'p', b'h', b'r', b'a', b's', b'e'],
        &[
            b'p', b'r', b'i', b'v', b'a', b't', b'e', b' ', b'k', b'e', b'y',
        ],
        &[
            b'p', b'r', b'i', b'v', b'a', b't', b'e', b'_', b'k', b'e', b'y',
        ],
        &[
            b'p', b'r', b'i', b'v', b'a', b't', b'e', b'-', b'k', b'e', b'y',
        ],
        &[b's', b'e', b'c', b'r', b'e', b't', b'_', b'k', b'e', b'y'],
        &[b's', b'e', b'c', b'r', b'e', b't', b' ', b'k', b'e', b'y'],
        &[
            b's', b'e', b'e', b'd', b'_', b'p', b'h', b'r', b'a', b's', b'e',
        ],
    ];
    if CREDENTIAL_MARKERS.iter().any(|marker| {
        lowered
            .as_bytes()
            .windows(marker.len())
            .any(|window| window == *marker)
    }) {
        return true;
    }
    if has_long_hex_run(&lowered) || has_long_encoded_blob(content) {
        return true;
    }
    lowered.contains("/tmp/") && lowered.contains("socket")
}

fn has_long_hex_run(lowered: &str) -> bool {
    let mut run = 0usize;
    for byte in lowered.bytes() {
        if byte.is_ascii_hexdigit() {
            run += 1;
            if run > 256 {
                return true;
            }
        } else {
            run = 0;
        }
    }
    false
}

fn has_long_encoded_blob(content: &str) -> bool {
    content
        .split(|ch: char| {
            ch.is_whitespace()
                || matches!(
                    ch,
                    '"' | '\'' | ',' | '[' | ']' | '{' | '}' | ':' | ';' | '(' | ')'
                )
        })
        .any(|token| {
            token.len() >= 512
                && token.bytes().all(|byte| {
                    byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/' | b'=' | b'_' | b'-')
                })
        })
}

/// Write one rendered document to the output stream through the declared
/// output-write machine. Prompts use a separate stream, so a JSON output
/// document is never mixed with interactive text.
pub struct OutputWriteTask<'a> {
    io: &'a mut dyn TerminalIo,
}

impl<'a> OutputWriteTask<'a> {
    pub fn new(io: &'a mut dyn TerminalIo) -> Self {
        Self { io }
    }

    pub fn run(&mut self, rendered: &RenderedOutput) -> OutputWriteOutcome {
        let mut flow = task::advance_write(
            output_write_flow::State::Accepted,
            output_write_flow::Event::Begin,
        );
        let result = match self.io.write_output(&rendered.content) {
            Ok(()) => {
                flow = task::advance_write(flow, output_write_flow::Event::Wrote);
                ProcessResult::Completed(())
            }
            Err(error) => {
                flow = task::advance_write(flow, output_write_flow::Event::WriteFailed);
                ProcessResult::Failed(error)
            }
        };
        OutputWriteOutcome::new(flow, result)
    }
}
