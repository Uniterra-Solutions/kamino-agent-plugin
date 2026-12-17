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
pub mod task;

pub use input::{
    ADDRESS_PROMPT, ConfirmationInputTask, NETWORK_PROMPT, StdioTerminal, TerminalIo,
    parse_address_input, parse_confirmation_answer, parse_network_input, prompt_for_address,
    prompt_for_network, prompt_for_rebind_confirmation, read_address_candidate,
};
pub use render::{
    OutputProjectionTask, format_timestamp, multiply_decimal_by_100, project_output,
    render_report_json, render_report_text,
};
pub use task::{
    AddressInputOutcome, ConfirmationInputOutcome, OutputProjectionOutcome, OutputWriteOutcome,
    address_input_flow, confirmation_input_flow, output_projection_flow, output_write_flow,
};

use kamino_agent_data::contracts::{ProcessResult, RenderedOutput};

/// Write one rendered document to the output stream through the declared
/// output-write machine. Prompts use a separate stream, so a JSON output
/// document is never mixed with interactive text.
pub fn write_rendered_output_task(
    io: &mut impl TerminalIo,
    rendered: &RenderedOutput,
) -> OutputWriteOutcome {
    let mut flow = task::advance_write(
        output_write_flow::State::Accepted,
        output_write_flow::Event::Begin,
    );
    let result = match io.write_output(&rendered.content) {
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

/// Write one rendered document to the output stream.
pub fn write_rendered_output(
    io: &mut impl TerminalIo,
    rendered: &RenderedOutput,
) -> ProcessResult<()> {
    write_rendered_output_task(io, rendered).result
}
