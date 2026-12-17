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
//! use kamino_agent_plugin_terminal::format_timestamp;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_terminal::render_report_text;
//! ```

mod input;
mod render;

#[cfg(test)]
mod tests;

/// Terminal task state machines and answer classes.
pub mod task;

pub use input::{AddressInputTask, ConfirmationInputTask, StdioTerminal, TerminalIo};
pub use render::OutputProjectionTask;
pub use task::{
    AddressInputOutcome, ConfirmationInputOutcome, OutputProjectionOutcome, OutputWriteOutcome,
    address_input_flow, confirmation_input_flow, output_projection_flow, output_write_flow,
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
