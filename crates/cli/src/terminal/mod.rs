//! Terminal plugin: isolated prompts, safe external input validation and the
//! two projections of one sealed report.
//!
//! * [`input`] owns prompts and validation of addresses, networks and explicit
//!   rebind confirmations. Rejected input never appears in a prompt, an error or
//!   an output stream.
//! * [`render`] projects exactly one [`kamino_agent_data::shapes::Report`] into a
//!   text document or one parseable JSON document. Text and JSON derive exact
//!   amounts, field states, reasons and retry hints from the same report.

pub mod input;
pub mod render;

pub use input::{
    ADDRESS_PROMPT, NETWORK_PROMPT, StdioTerminal, TerminalIo, parse_address_input,
    parse_confirmation_answer, parse_network_input, prompt_for_address, prompt_for_network,
    prompt_for_rebind_confirmation,
};
pub use render::{
    format_timestamp, multiply_decimal_by_100, project_output, render_report_json,
    render_report_text,
};

use kamino_agent_data::contracts::{ProcessResult, RenderedOutput};

/// Write one rendered document to the output stream. Prompts use a separate
/// stream, so a JSON output document is never mixed with interactive text.
pub fn write_rendered_output(
    io: &mut impl TerminalIo,
    rendered: &RenderedOutput,
) -> ProcessResult<()> {
    match io.write_output(&rendered.content) {
        Ok(()) => ProcessResult::Completed(()),
        Err(error) => ProcessResult::Failed(error),
    }
}
