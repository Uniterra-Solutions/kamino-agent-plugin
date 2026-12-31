//! Crate-internal unit tests for terminal input: prompts, redaction,
//! confirmations and output-stream isolation. These tests live inside the
//! `input` module so they can call the private input helpers directly.

use std::collections::VecDeque;
use std::fmt;

use super::*;
use crate::{OutputProjectionTask, OutputWriteTask};
use uniclaviger_data::contracts::READ_ONLY_PURPOSE;
use uniclaviger_data::contracts::{OutputMode, OutputRequest};
use uniclaviger_data::positions::{JSON_SCHEMA_VERSION, PAGE_VERSION};
use uniclaviger_data::shapes::*;

const WALLET_A: &str = "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a";
const WALLET_B: &str = "8qbVKHS3o5A7Lgxowd2qQ4ZCiCaueRW8wxnaxH4DXMH";
const SECRET_ARRAY: &str = "[11,22,33,44,55,66,77,88]";
const LONG_KEY: &str =
    "1GMkH3brNXiNNs1tiFZHu4yZSRrzJwxi5wB9bHFtMinfCXNnR1adh8Vo8NTheK4evneedH4qmvjeqcBBNAefgS";

struct MemoryIo {
    prompts: Vec<String>,
    lines: VecDeque<Result<Option<String>, SafeError>>,
    outputs: Vec<String>,
    fail_prompt: bool,
    fail_read: bool,
    fail_output: bool,
}

impl MemoryIo {
    fn new() -> Self {
        Self {
            prompts: Vec::new(),
            lines: VecDeque::new(),
            outputs: Vec::new(),
            fail_prompt: false,
            fail_read: false,
            fail_output: false,
        }
    }

    fn with_line(line: impl Into<String>) -> Self {
        let mut io = Self::new();
        io.lines.push_back(Ok(Some(line.into())));
        io
    }
}

impl TerminalIo for MemoryIo {
    fn write_prompt(&mut self, prompt: &str) -> Result<(), SafeError> {
        if self.fail_prompt {
            return Err(SafeError::new(
                SafeErrorCode::OutputFailed,
                PROMPT_WRITE_FAILED,
            ));
        }
        self.prompts.push(prompt.to_string());
        Ok(())
    }

    fn read_line(&mut self) -> Result<Option<String>, SafeError> {
        if self.fail_read {
            return Err(SafeError::new(
                SafeErrorCode::InvalidInput,
                INPUT_READ_FAILED,
            ));
        }
        match self.lines.pop_front() {
            Some(result) => result,
            None => Ok(None),
        }
    }

    fn write_output(&mut self, content: &str) -> Result<(), SafeError> {
        if self.fail_output {
            return Err(SafeError::new(
                SafeErrorCode::OutputFailed,
                OUTPUT_WRITE_FAILED,
            ));
        }
        self.outputs.push(content.to_string());
        Ok(())
    }
}

fn expect_completed<T: fmt::Debug>(result: ProcessResult<T>) -> T {
    match result {
        ProcessResult::Completed(value) => value,
        other => panic!("expected completed result, got {other:?}"),
    }
}

fn expect_refused<T: fmt::Debug>(result: ProcessResult<T>) -> SafeError {
    match result {
        ProcessResult::Refused(error) => error,
        other => panic!("expected refused result, got {other:?}"),
    }
}

fn expect_failed<T: fmt::Debug>(result: ProcessResult<T>) -> SafeError {
    match result {
        ProcessResult::Failed(error) => error,
        other => panic!("expected failed result, got {other:?}"),
    }
}

fn assert_no_raw(text: &str, raw: &str) {
    let needle = raw.trim();
    if !needle.is_empty() {
        assert!(
            !text.contains(needle),
            "raw input {raw:?} leaked into {text:?}"
        );
    }
}
fn wallet(text: &str) -> WalletAddress {
    WalletAddress::parse(text).unwrap()
}

fn scope() -> Scope {
    Scope::new("config-default", Network::MainnetBeta)
}

// ---------------------------------------------------------------------------
// Tests: terminal input and prompts
// ---------------------------------------------------------------------------

#[test]
fn address_input_returns_redacted_candidate_without_echo() {
    for raw in [WALLET_A, WALLET_B, "1", "0OIl", SECRET_ARRAY, LONG_KEY] {
        let mut io = MemoryIo::with_line(raw);
        let outcome = AddressInputTask::new(&mut io).run();
        assert_eq!(
            outcome.terminal,
            crate::address_input_flow::State::AddressAccepted
        );
        match outcome.result {
            ProcessResult::Completed(candidate) => {
                assert_eq!(candidate.raw_input(), raw);
                assert_eq!(format!("{candidate:?}"), "AddressCandidate(<redacted>)");
                assert_eq!(format!("{candidate}"), "<redacted address input>");
            }
            other => panic!("expected raw candidate, got {other:?}"),
        }
        assert_eq!(io.prompts, vec![ADDRESS_PROMPT.to_string()]);
        assert_no_raw(&io.prompts[0], raw);
        assert!(io.outputs.is_empty());
    }

    let mut eof_io = MemoryIo::new();
    let eof = AddressInputTask::new(&mut eof_io).run();
    let eof_error = expect_refused(eof.result);
    assert_eq!(eof_error.code, SafeErrorCode::InvalidInput);
    assert_eq!(eof_error.message, NO_ADDRESS_PROVIDED);

    let mut failed_io = MemoryIo::new();
    failed_io.fail_read = true;
    let read_error = expect_failed(AddressInputTask::new(&mut failed_io).run().result);
    assert_eq!(read_error.code, SafeErrorCode::InvalidInput);
    assert_eq!(read_error.message, INPUT_READ_FAILED);

    let mut prompt_failed_io = MemoryIo::with_line(WALLET_A);
    prompt_failed_io.fail_prompt = true;
    let prompt_error = expect_failed(AddressInputTask::new(&mut prompt_failed_io).run().result);
    assert_eq!(prompt_error.code, SafeErrorCode::OutputFailed);
    assert_eq!(prompt_error.message, PROMPT_WRITE_FAILED);
    assert_eq!(
        prompt_failed_io.lines.len(),
        1,
        "input not read after prompt failure"
    );
}

#[test]
fn network_parser_and_prompt_use_fixed_rejections_without_echo() {
    for (raw, expected) in [
        ("mainnet-beta", Network::MainnetBeta),
        ("devnet\n", Network::Devnet),
        (" testnet ", Network::Testnet),
    ] {
        assert_eq!(expect_completed(parse_network_input(raw)), expected);
    }
    for raw in ["unknown-secret-name", "[1,2,3]", "", LONG_KEY] {
        let mut io = MemoryIo::with_line(raw);
        let error = expect_refused(prompt_for_network(&mut io));
        assert_eq!(error.code, SafeErrorCode::InvalidInput);
        assert_eq!(error.message, "unsupported network name");
        assert_no_raw(&error.message, raw);
        assert_eq!(io.prompts, vec![NETWORK_PROMPT.to_string()]);
        assert_no_raw(&io.prompts[0], raw);
        assert!(io.outputs.is_empty());
    }
    let mut eof_io = MemoryIo::new();
    let eof_error = expect_refused(prompt_for_network(&mut eof_io));
    assert_eq!(eof_error.message, "no network was provided");
}

#[test]
fn rebind_prompt_shows_verified_addresses_and_answer_never_leaks_or_confirms_implicitly() {
    let confirmation = RebindConfirmation {
        scope: scope(),
        current: wallet(WALLET_A),
        proposed: wallet(WALLET_B),
    };
    let cases = [
        ("yes", ConfirmationOutcome::Confirmed),
        ("Y\n", ConfirmationOutcome::Confirmed),
        ("no", ConfirmationOutcome::Cancelled),
        (" N ", ConfirmationOutcome::Cancelled),
        ("", ConfirmationOutcome::Unconfirmed),
        ("maybe", ConfirmationOutcome::Unconfirmed),
        (SECRET_ARRAY, ConfirmationOutcome::Unconfirmed),
        (LONG_KEY, ConfirmationOutcome::Unconfirmed),
    ];
    for (answer, expected) in cases {
        let mut io = MemoryIo::with_line(answer);
        let outcome = expect_completed(ConfirmRebindTask::new(&mut io).run(&confirmation).result);
        assert_eq!(outcome, expected, "answer {answer:?}");
        assert_eq!(io.prompts.len(), 1);
        let prompt = &io.prompts[0];
        assert!(prompt.contains(WALLET_A));
        assert!(prompt.contains(WALLET_B));
        assert!(prompt.contains("mainnet-beta"));
        assert!(prompt.contains("config-default"));
        assert!(prompt.contains("read-only"));
        if matches!(answer, SECRET_ARRAY | LONG_KEY | "maybe") {
            assert_no_raw(prompt, answer);
        }
        assert_no_raw(prompt, SECRET_ARRAY);
        assert_no_raw(prompt, LONG_KEY);
        assert!(!prompt.contains("yes\n") && !prompt.contains("maybe"));
        assert!(io.outputs.is_empty());
    }

    let mut eof_io = MemoryIo::new();
    assert_eq!(
        expect_completed(
            ConfirmRebindTask::new(&mut eof_io)
                .run(&confirmation)
                .result
        ),
        ConfirmationOutcome::Unconfirmed
    );

    let mut failed_io = MemoryIo::new();
    failed_io.fail_read = true;
    let error = expect_failed(
        ConfirmRebindTask::new(&mut failed_io)
            .run(&confirmation)
            .result,
    );
    assert_eq!(error.code, SafeErrorCode::InvalidInput);
    assert_eq!(error.message, INPUT_READ_FAILED);

    let mut prompt_failed_io = MemoryIo::with_line("yes");
    prompt_failed_io.fail_prompt = true;
    let error = expect_failed(
        ConfirmRebindTask::new(&mut prompt_failed_io)
            .run(&confirmation)
            .result,
    );
    assert_eq!(error.code, SafeErrorCode::OutputFailed);
    assert_eq!(error.message, PROMPT_WRITE_FAILED);

    assert_eq!(
        parse_confirmation_answer("YES"),
        ConfirmationOutcome::Confirmed
    );
    assert_eq!(
        parse_confirmation_answer("secret answer"),
        ConfirmationOutcome::Unconfirmed
    );
}

#[test]
fn historical_write_confirmation_answer_requires_exact_full_digest_and_never_echoes() {
    let digest = "ab".repeat(32);
    assert_eq!(
        parse_write_confirmation_answer(&format!("{digest}\n"), &digest),
        HistoricalWriteConfirmationAnswer::Confirmed
    );
    assert_eq!(
        parse_write_confirmation_answer(&format!("{}\n", digest.to_uppercase()), &digest),
        HistoricalWriteConfirmationAnswer::Confirmed
    );
    for blank in ["", "\n", "  \n"] {
        assert_eq!(
            parse_write_confirmation_answer(blank, &digest),
            HistoricalWriteConfirmationAnswer::RequiresDigest
        );
    }
    assert_eq!(
        parse_write_confirmation_answer("deadbeef\n", &digest),
        HistoricalWriteConfirmationAnswer::DigestMismatch
    );
    for cancel in ["no\n", "n", "cancel\n"] {
        assert_eq!(
            parse_write_confirmation_answer(cancel, &digest),
            HistoricalWriteConfirmationAnswer::Declined
        );
    }
    assert_eq!(
        format!("{:?}", HistoricalWriteConfirmationAnswer::Confirmed),
        "Confirmed"
    );
}

// ---------------------------------------------------------------------------
// Tests: pure confirmation judgement
// ---------------------------------------------------------------------------

#[test]
fn terminal_confirmations_are_exhaustive() {
    let cases = [
        ("yes", ConfirmationOutcome::Confirmed),
        ("YES\n", ConfirmationOutcome::Confirmed),
        (" y \r\n", ConfirmationOutcome::Confirmed),
        ("no", ConfirmationOutcome::Cancelled),
        ("N", ConfirmationOutcome::Cancelled),
        ("", ConfirmationOutcome::Unconfirmed),
        ("maybe", ConfirmationOutcome::Unconfirmed),
        ("yes please", ConfirmationOutcome::Unconfirmed),
        ("true", ConfirmationOutcome::Unconfirmed),
    ];
    for (raw, expected) in cases {
        assert_eq!(parse_confirmation_answer(raw), expected, "input {raw:?}");
    }
}

// ---------------------------------------------------------------------------
// Tests: prompts stay isolated from report output
// ---------------------------------------------------------------------------

fn minimal_report() -> Report {
    Report {
        schema_version: FormatVersion::new(JSON_SCHEMA_VERSION),
        command: CommandKind::ViewBinding,
        binding: Binding::unbound(Revision::INITIAL),
        scope: Some(scope()),
        target: None,
        observed_at: Timestamp::from_millis(1_700_000_000_000),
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
fn prompts_stay_isolated_from_single_json_stdout_and_output_errors_are_fixed() {
    let mut io = MemoryIo::with_line(WALLET_A);
    let candidate = expect_completed(AddressInputTask::new(&mut io).run().result);
    assert_eq!(candidate.raw_input(), WALLET_A);

    let rendered = expect_completed(
        OutputProjectionTask::run(OutputRequest {
            report: minimal_report(),
            mode: OutputMode::Json,
            read_only_purpose: READ_ONLY_PURPOSE.to_string(),
        })
        .result,
    );
    expect_completed(OutputWriteTask::new(&mut io).run(&rendered).result);

    assert_eq!(io.prompts.len(), 1);
    assert_eq!(io.prompts[0], ADDRESS_PROMPT);
    assert_eq!(io.outputs.len(), 1, "stdout carries exactly one document");
    let document = &io.outputs[0];
    assert!(!document.contains(ADDRESS_PROMPT));
    assert!(!document.contains("Public Solana address"));
    assert!(document.starts_with('{') && document.ends_with('}'));
    assert!(document.contains(&format!("\"schemaVersion\":\"{JSON_SCHEMA_VERSION}\"")));

    let mut failing = MemoryIo::new();
    failing.fail_output = true;
    let error = expect_failed(OutputWriteTask::new(&mut failing).run(&rendered).result);
    assert_eq!(error.code, SafeErrorCode::OutputFailed);
    assert_eq!(error.message, OUTPUT_WRITE_FAILED);
    assert_no_raw(&error.message, SECRET_ARRAY);
    assert_no_raw(&error.message, LONG_KEY);
    assert!(failing.outputs.is_empty());
}
