//! Terminal plugin: isolated prompts, safe external input and the two
//! projections of one sealed report.
//!
//! * input owns prompts and reads raw/redacted candidates, network names and
//!   explicit rebind confirmations. Address validation belongs to the binding
//!   component's validation task. Rejected or raw input never appears in a
//!   prompt, an error or an output stream.
//! * render projects exactly one [`kamino_agent_data::shapes::Report`] into a
//!   text document or one parseable JSON document. Text and JSON derive exact
//!   amounts, field states, reasons and retry hints from the same report.
//!
//! Only the declared task machines, task handles and input/answer types are
//! public; input, rendering and pure display helpers stay private:
//!
//! ```compile_fail
//! use kamino_agent_plugin_terminal::input::TerminalIo;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_terminal::input::parse_confirmation_answer;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_terminal::input::ADDRESS_PROMPT;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_terminal::render::render_report_json;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_terminal::render::OutputProjectionTask;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_terminal::format_timestamp;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_terminal::multiply_decimal_by_100;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_terminal::render_report_text;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_terminal::render_report_json;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_terminal::parse_confirmation_answer;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_terminal::ADDRESS_PROMPT;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_terminal::task::advance_address;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_terminal::AddressInputOutcome;
//!
//! fn main() {
//!     let _ = AddressInputOutcome::new(unreachable!(), unreachable!());
//! }
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_terminal::task::advance_write;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_terminal::OutputWriteTask;
//! use kamino_agent_plugin_terminal::TerminalIo;
//!
//! fn build(io: &mut dyn TerminalIo) {
//!     let _ = OutputWriteTask { io };
//! }
//! ```

//! ```compile_fail
//! use kamino_agent_plugin_terminal::position_input::parse_position_argv;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_terminal::position_output::render_position_json;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_terminal::ParsedPositionCommand;
//!
//! fn build(request: kamino_agent_data::position::PositionRequest, rpc_url: String) {
//!     let _ = ParsedPositionCommand { request, rpc_url, output_mode: unreachable!() };
//! }
//! ```

mod input;
mod position_input;
mod position_output;
mod render;

/// Terminal task state machines and answer classes.
pub mod task;

pub use input::{
    AddressInputTask, ConfirmationInputTask, StdioTerminal, TerminalIo, WriteConfirmationInputTask,
};
pub use position_input::{
    ParsedPositionCommand, PositionParseOutcome, PositionSyntaxError, parse_position_argv,
    position_help_text,
};
pub use position_output::{PositionReportProjectionTask, position_report_exit_code};
pub use render::{OutputProjectionTask, WritePreviewProjectionTask, WriteReportProjectionTask};
pub use task::{
    AddressInputOutcome, ConfirmationInputOutcome, OutputProjectionOutcome, OutputWriteOutcome,
    WriteConfirmationAnswer, WriteConfirmationInputOutcome, address_input_flow,
    confirmation_input_flow, output_projection_flow, output_write_flow,
    write_confirmation_input_flow,
};

use kamino_agent_data::contracts::{ProcessResult, RenderedOutput};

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
