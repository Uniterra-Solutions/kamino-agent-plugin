//! Failure injection for the terminal plugin.

use uniclaviger_data::contracts::READ_ONLY_PURPOSE;
use uniclaviger_data::contracts::*;
use uniclaviger_data::positions::{JSON_SCHEMA_VERSION, PAGE_VERSION};
use uniclaviger_data::shapes::*;
use uniclaviger_terminal::{
    AddressInputTask, ConfirmRebindTask, OutputProjectionTask, OutputWriteTask, TerminalIo,
    output_projection_flow, output_write_flow,
};

const WALLET_A: &str = "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a";
const WALLET_B: &str = "8qbVKHS3o5A7Lgxowd2qQ4ZCiCaueRW8wxnaxH4DXMH";
const NOW: i64 = 1_700_000_000_000;

fn wallet(text: &str) -> WalletAddress {
    WalletAddress::parse(text).unwrap()
}

fn scope() -> Scope {
    Scope::new("config-failure", Network::MainnetBeta)
}

struct FailingIo {
    fail_prompt: bool,
    fail_read: bool,
    fail_output: bool,
    line: Option<String>,
}

impl TerminalIo for FailingIo {
    fn write_prompt(&mut self, _prompt: &str) -> Result<(), SafeError> {
        if self.fail_prompt {
            return Err(SafeError::new(SafeErrorCode::OutputFailed, "prompt failed"));
        }
        Ok(())
    }

    fn read_line(&mut self) -> Result<Option<String>, SafeError> {
        if self.fail_read {
            return Err(SafeError::new(SafeErrorCode::InvalidInput, "read failed"));
        }
        Ok(self.line.take())
    }

    fn write_output(&mut self, _content: &str) -> Result<(), SafeError> {
        if self.fail_output {
            return Err(SafeError::new(SafeErrorCode::OutputFailed, "write failed"));
        }
        Ok(())
    }
}

#[test]
fn terminal_input_and_output_failures_map_to_declared_classes() {
    let mut prompt_failure = FailingIo {
        fail_prompt: true,
        fail_read: false,
        fail_output: false,
        line: None,
    };
    let outcome = AddressInputTask::new(&mut prompt_failure).run();
    assert_eq!(outcome.terminal.name(), "Failed");
    assert!(matches!(outcome.result, ProcessResult::Failed(_)));

    let mut read_failure = FailingIo {
        fail_prompt: false,
        fail_read: true,
        fail_output: false,
        line: None,
    };
    let outcome = AddressInputTask::new(&mut read_failure).run();
    assert_eq!(outcome.terminal.name(), "Failed");

    let mut eof = FailingIo {
        fail_prompt: false,
        fail_read: false,
        fail_output: false,
        line: None,
    };
    let outcome = AddressInputTask::new(&mut eof).run();
    assert_eq!(outcome.terminal.name(), "Refused");

    let mut confirmation = FailingIo {
        fail_prompt: false,
        fail_read: true,
        fail_output: false,
        line: None,
    };
    let outcome = ConfirmRebindTask::new(&mut confirmation).run(&RebindConfirmation {
        scope: scope(),
        current: wallet(WALLET_A),
        proposed: wallet(WALLET_B),
    });
    assert_eq!(outcome.terminal.name(), "InvalidInput");
    assert!(matches!(outcome.result, ProcessResult::Failed(_)));

    let rendered = RenderedOutput {
        mode: OutputMode::Json,
        content: "{}".to_string(),
    };
    let mut output_failure = FailingIo {
        fail_prompt: false,
        fail_read: false,
        fail_output: true,
        line: None,
    };
    let outcome = OutputWriteTask::new(&mut output_failure).run(&rendered);
    assert_eq!(outcome.terminal, output_write_flow::State::Failed);
    assert!(matches!(outcome.result, ProcessResult::Failed(_)));

    // Projection itself remains deterministic and has no hidden failure path.
    let projection = OutputProjectionTask::run(OutputRequest {
        report: Report {
            schema_version: FormatVersion::new(JSON_SCHEMA_VERSION),
            command: CommandKind::ViewBinding,
            binding: Binding::unbound(Revision::INITIAL),
            scope: Some(scope()),
            target: None,
            observed_at: Timestamp::from_millis(NOW),
            slot_range: None,
            scope_version: PageVersion::new(PAGE_VERSION),
            status: Completeness::Complete,
            proven_empty_scope: false,
            requires_retry: false,
            coverage: Coverage {
                sections: Vec::new(),
                accounts: Vec::new(),
                conflicts: Vec::new(),
                slot_range: None,
            },
            groups: Vec::new(),
            positions: Vec::new(),
            issues: Vec::new(),
        },
        mode: OutputMode::Text,
        read_only_purpose: READ_ONLY_PURPOSE.to_string(),
    });
    assert_eq!(
        projection.terminal,
        output_projection_flow::State::TextRendered
    );
    assert!(matches!(projection.result, ProcessResult::Completed(_)));
}
