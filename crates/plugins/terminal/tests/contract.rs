//! Contract tests for the terminal plugin task machines.

use std::collections::VecDeque;

use uniclaviger_data::contracts::READ_ONLY_PURPOSE;
use uniclaviger_data::contracts::*;
use uniclaviger_data::positions::{JSON_SCHEMA_VERSION, PAGE_VERSION};
use uniclaviger_data::shapes::*;
use uniclaviger_kernel::{MachineSpec, validate_machine};
use uniclaviger_terminal::{
    AddressInputTask, ConfirmRebindTask, OutputProjectionTask, OutputWriteTask, TerminalIo,
    address_input_flow, confirm_rebind_flow, output_projection_flow, output_write_flow,
};

const WALLET_A: &str = "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a";
const WALLET_B: &str = "8qbVKHS3o5A7Lgxowd2qQ4ZCiCaueRW8wxnaxH4DXMH";
const NOW: i64 = 1_700_000_000_000;

fn wallet(text: &str) -> WalletAddress {
    WalletAddress::parse(text).unwrap()
}

fn scope() -> Scope {
    Scope::new("config-contract", Network::MainnetBeta)
}

fn assert_machine(name: &str, spec: &MachineSpec, path: &[&str], expected: &[&str]) {
    assert_eq!(spec.name, name);
    validate_machine(spec).unwrap_or_else(|error| panic!("{name} invalid: {error}"));
    let mut state = spec.initial;
    let mut visited = vec![state];
    for event in path {
        let transition = spec
            .transitions
            .iter()
            .find(|transition| transition.from == state && transition.event == *event)
            .unwrap_or_else(|| {
                panic!("{name}: no declared transition from {state} on event {event}")
            });
        state = transition.target;
        visited.push(state);
    }
    assert_eq!(visited, expected, "{name}: transition path mismatch");
}

#[test]
fn terminal_task_machines_have_declared_transition_paths() {
    assert_machine(
        "address_input_flow",
        &address_input_flow::SPEC,
        &["Begin", "PromptWritten", "CandidateRead"],
        &["Accepted", "Prompting", "Reading", "AddressAccepted"],
    );
    assert_machine(
        "address_input_flow",
        &address_input_flow::SPEC,
        &["Begin", "PromptWritten", "EndOfInput"],
        &["Accepted", "Prompting", "Reading", "Refused"],
    );
    assert_machine(
        "address_input_flow",
        &address_input_flow::SPEC,
        &["Begin", "PromptWritten", "ReadFailed"],
        &["Accepted", "Prompting", "Reading", "Failed"],
    );
    assert_machine(
        "address_input_flow",
        &address_input_flow::SPEC,
        &["Begin", "PromptFailed"],
        &["Accepted", "Prompting", "Failed"],
    );
    assert!(address_input_flow::SPEC.open.is_empty());
    assert!(
        address_input_flow::State::Accepted
            .step(address_input_flow::Event::CandidateRead)
            .is_none()
    );
    assert_machine(
        "confirm_rebind_flow",
        &confirm_rebind_flow::SPEC,
        &["Start", "PromptWritten", "AnswerRead", "AnsweredYes"],
        &["Requested", "Prompting", "Reading", "Deciding", "Yes"],
    );
    assert_machine(
        "confirm_rebind_flow",
        &confirm_rebind_flow::SPEC,
        &["Start", "PromptWritten", "AnswerRead", "AnsweredNo"],
        &["Requested", "Prompting", "Reading", "Deciding", "No"],
    );
    assert_machine(
        "confirm_rebind_flow",
        &confirm_rebind_flow::SPEC,
        &["Start", "PromptWritten", "AnswerRead", "AnsweredCancelled"],
        &["Requested", "Prompting", "Reading", "Deciding", "Cancelled"],
    );
    assert_machine(
        "confirm_rebind_flow",
        &confirm_rebind_flow::SPEC,
        &["Start", "PromptWritten", "EndOfInput"],
        &["Requested", "Prompting", "Reading", "Cancelled"],
    );
    assert_machine(
        "confirm_rebind_flow",
        &confirm_rebind_flow::SPEC,
        &["Start", "PromptWritten", "ReadFailed"],
        &["Requested", "Prompting", "Reading", "InvalidInput"],
    );
    assert_machine(
        "confirm_rebind_flow",
        &confirm_rebind_flow::SPEC,
        &["Start", "PromptFailed"],
        &["Requested", "Prompting", "Failed"],
    );
    assert!(confirm_rebind_flow::SPEC.open.is_empty());
    assert!(
        confirm_rebind_flow::State::Requested
            .step(confirm_rebind_flow::Event::AnsweredYes)
            .is_none()
    );
    assert_machine(
        "output_projection_flow",
        &output_projection_flow::SPEC,
        &["Begin", "RenderText"],
        &["Accepted", "Rendering", "TextRendered"],
    );
    assert_machine(
        "output_projection_flow",
        &output_projection_flow::SPEC,
        &["Begin", "RenderJson"],
        &["Accepted", "Rendering", "JsonRendered"],
    );
    assert_machine(
        "output_write_flow",
        &output_write_flow::SPEC,
        &["Begin", "Wrote"],
        &["Accepted", "Writing", "Written"],
    );
    assert_machine(
        "output_write_flow",
        &output_write_flow::SPEC,
        &["Begin", "WriteFailed"],
        &["Accepted", "Writing", "Failed"],
    );
}

struct MemoryIo {
    prompts: Vec<String>,
    lines: VecDeque<Result<Option<String>, SafeError>>,
    outputs: Vec<String>,
    fail_prompt: bool,
}

impl MemoryIo {
    fn new(lines: Vec<Result<Option<String>, SafeError>>) -> Self {
        Self {
            prompts: Vec::new(),
            lines: VecDeque::from(lines),
            outputs: Vec::new(),
            fail_prompt: false,
        }
    }
}

impl TerminalIo for MemoryIo {
    fn write_prompt(&mut self, prompt: &str) -> Result<(), SafeError> {
        if self.fail_prompt {
            return Err(SafeError::new(SafeErrorCode::OutputFailed, "prompt failed"));
        }
        self.prompts.push(prompt.to_string());
        Ok(())
    }

    fn read_line(&mut self) -> Result<Option<String>, SafeError> {
        self.lines.pop_front().unwrap_or(Ok(None))
    }

    fn write_output(&mut self, content: &str) -> Result<(), SafeError> {
        self.outputs.push(content.to_string());
        Ok(())
    }
}

fn base_report() -> Report {
    Report {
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
    }
}

#[test]
fn terminal_tasks_expose_declared_terminal_classes_without_echo() {
    let mut accepted = MemoryIo::new(vec![Ok(Some(format!("{WALLET_A}\n")))]);
    let candidate = AddressInputTask::new(&mut accepted).run();
    assert_eq!(
        candidate.terminal,
        address_input_flow::State::AddressAccepted
    );
    assert!(matches!(candidate.result, ProcessResult::Completed(_)));
    assert_eq!(accepted.prompts.len(), 1);

    let mut eof = MemoryIo::new(Vec::new());
    let refused = AddressInputTask::new(&mut eof).run();
    assert_eq!(refused.terminal, address_input_flow::State::Refused);
    assert!(matches!(refused.result, ProcessResult::Refused(_)));

    let mut failed = MemoryIo::new(Vec::new());
    failed.fail_prompt = true;
    let prompt_failed = AddressInputTask::new(&mut failed).run();
    assert_eq!(prompt_failed.terminal, address_input_flow::State::Failed);
    assert!(matches!(prompt_failed.result, ProcessResult::Failed(_)));

    let text = OutputProjectionTask::run(OutputRequest {
        report: base_report(),
        mode: OutputMode::Text,
        read_only_purpose: READ_ONLY_PURPOSE.to_string(),
    });
    assert_eq!(text.terminal, output_projection_flow::State::TextRendered);
    assert!(matches!(text.result, ProcessResult::Completed(_)));

    let json = OutputProjectionTask::run(OutputRequest {
        report: base_report(),
        mode: OutputMode::Json,
        read_only_purpose: READ_ONLY_PURPOSE.to_string(),
    });
    assert_eq!(json.terminal, output_projection_flow::State::JsonRendered);
    let rendered = match json.result {
        ProcessResult::Completed(rendered) => rendered,
        other => panic!("expected rendered json, got {other:?}"),
    };
    assert_eq!(rendered.mode, OutputMode::Json);

    let mut io = MemoryIo::new(Vec::new());
    let written = OutputWriteTask::new(&mut io).run(&rendered);
    assert_eq!(written.terminal, output_write_flow::State::Written);
    assert_eq!(written.result, ProcessResult::Completed(()));
    assert_eq!(io.outputs, vec![rendered.content]);

    let confirmation = RebindConfirmation {
        scope: scope(),
        current: wallet(WALLET_A),
        proposed: wallet(WALLET_B),
    };
    let mut yes = MemoryIo::new(vec![Ok(Some("yes\n".to_string()))]);
    let confirmed = ConfirmRebindTask::new(&mut yes).run(&confirmation);
    assert_eq!(confirmed.terminal, confirm_rebind_flow::State::Yes);
    assert_eq!(
        confirmed.result,
        ProcessResult::Completed(ConfirmationOutcome::Confirmed)
    );
    let mut cancelled = MemoryIo::new(vec![Ok(Some("no\n".to_string()))]);
    let cancelled = ConfirmRebindTask::new(&mut cancelled).run(&confirmation);
    assert_eq!(cancelled.terminal, confirm_rebind_flow::State::No);
    assert_eq!(
        cancelled.result,
        ProcessResult::Completed(ConfirmationOutcome::Cancelled)
    );
}
