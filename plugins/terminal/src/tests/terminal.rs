//! Integration tests for terminal input validation and the two report
//! projections. All I/O uses in-memory doubles; no real stdin, stdout, file or
//! network is touched.

use std::collections::VecDeque;
use std::fmt;

use crate::input::{
    ADDRESS_PROMPT, INPUT_READ_FAILED, NETWORK_PROMPT, NO_ADDRESS_PROVIDED, OUTPUT_WRITE_FAILED,
    PROMPT_WRITE_FAILED, parse_confirmation_answer, parse_network_input, prompt_for_network,
    prompt_for_rebind_confirmation,
};
use crate::render::{format_timestamp, multiply_decimal_by_100, project_output};
use crate::{AddressInputTask, OutputWriteTask, TerminalIo};
use kamino_agent_data::contracts::READ_ONLY_PURPOSE;
use kamino_agent_data::contracts::{
    ConfirmationOutcome, OutputMode, OutputRequest, ProcessResult, RebindConfirmation,
};
use kamino_agent_data::positions::{JSON_SCHEMA_VERSION, PAGE_VERSION};
use kamino_agent_data::shapes::*;

const WALLET_A: &str = "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a";
const WALLET_B: &str = "8qbVKHS3o5A7Lgxowd2qQ4ZCiCaueRW8wxnaxH4DXMH";
const SECRET_ARRAY: &str = "[11,22,33,44,55,66,77,88]";
const LONG_KEY: &str =
    "1GMkH3brNXiNNs1tiFZHu4yZSRrzJwxi5wB9bHFtMinfCXNnR1adh8Vo8NTheK4evneedH4qmvjeqcBBNAefgS";

// ---------------------------------------------------------------------------
// In-memory terminal double
// ---------------------------------------------------------------------------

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

// ---------------------------------------------------------------------------
// Report builders
// ---------------------------------------------------------------------------

fn wallet(text: &str) -> WalletAddress {
    WalletAddress::parse(text).unwrap()
}

fn scope() -> Scope {
    Scope::new("config-default", Network::MainnetBeta)
}

fn target_for(wallet_address: &WalletAddress) -> QueryTarget {
    QueryTarget {
        request_id: RequestId("req-terminal-1".to_string()),
        scope: scope(),
        wallet: wallet_address.clone(),
        binding_revision: Revision(2),
        read_started_at: Timestamp::from_millis(1_700_000_000_000),
        page_version: PageVersion::new(PAGE_VERSION),
    }
}

fn source(origin: SourceOrigin, locator: &str) -> SourceRef {
    SourceRef {
        origin,
        locator: locator.to_string(),
    }
}

fn obligation_key(wallet_address: &WalletAddress, obligation: &str) -> PositionKey {
    PositionKey::obligation(
        Network::MainnetBeta,
        wallet_address.clone(),
        EquityKind::Lending,
        "GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq",
        obligation,
    )
}

fn observation(
    key: &PositionKey,
    line: Option<AssetLine>,
    field: &str,
    value: ObservationValue,
    unit: Unit,
) -> Observation {
    Observation {
        key: key.clone(),
        line,
        field: FieldId::new(field),
        value,
        unit,
        source: source(SourceOrigin::KlendProgram, "fixture:terminal"),
        observed_at: Timestamp::from_millis(1_700_000_000_000),
        data_time: Some(Timestamp::from_millis(1_700_000_000_000)),
        slot: Some(Slot(1000)),
    }
}

fn decimal(value: &str) -> ObservationValue {
    ObservationValue::Decimal(ExactDecimal::parse(value).unwrap())
}

fn issue(
    code: IssueCode,
    affected: Vec<AffectedItem>,
    reason: &str,
    next: &str,
    retryable: bool,
) -> Issue {
    Issue {
        code,
        affected,
        reason: reason.to_string(),
        next_step: next.to_string(),
        retryable,
    }
}

fn base_report(status: Completeness) -> Report {
    let wallet_a = wallet(WALLET_A);
    Report {
        schema_version: FormatVersion::new(JSON_SCHEMA_VERSION),
        command: CommandKind::Query,
        binding: Binding::bound(Revision(2), wallet_a.clone()),
        scope: Some(target_for(&wallet_a).scope.clone()),
        target: Some(target_for(&wallet_a)),
        observed_at: Timestamp::from_millis(1_700_000_000_000),
        slot_range: Some(SlotRange::new(Some(Slot(1000)), Some(Slot(1001)))),
        scope_version: PageVersion::new(PAGE_VERSION),
        status,
        coverage: Coverage {
            sections: Vec::new(),
            accounts: Vec::new(),
            conflicts: Vec::new(),
            slot_range: Some(SlotRange::new(Some(Slot(1000)), Some(Slot(1001)))),
        },
        groups: Vec::new(),
        positions: Vec::new(),
        issues: Vec::new(),
    }
}

fn rich_report() -> Report {
    let wallet_a = wallet(WALLET_A);
    let key = obligation_key(&wallet_a, "g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT");
    let sol_mint = MintId("2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK".to_string());
    let usdc_mint = MintId("2Yp9s1Anx9zSri2UZCFDPDCKvXHbB5WgP2oxgrc6dZXf".to_string());
    let sol_line = AssetLine {
        direction: Direction::Deposit,
        reserve: Some(AccountId::new(
            "2M63RiFcaBhnuEY26tPQJUw7ALwr67d3etXXd5wWSctG",
        )),
        mint: sol_mint.clone(),
    };
    let borrow_line = AssetLine {
        direction: Direction::Borrow,
        reserve: Some(AccountId::new(
            "2QzT5CyhU2CWJvezcPerCQgLRMWco4ixEkqR8HFWARYc",
        )),
        mint: usdc_mint,
    };
    let withdrawal_line = AssetLine {
        direction: Direction::Ticket,
        reserve: None,
        mint: sol_mint,
    };
    let observations = vec![
        observation(
            &key,
            Some(sol_line),
            "borrowing.deposit_quantity",
            decimal("10"),
            Unit::TokenAmount(9),
        ),
        observation(
            &key,
            Some(borrow_line),
            "borrowing.borrow_quantity",
            decimal("250"),
            Unit::TokenAmount(6),
        ),
        observation(
            &key,
            Some(withdrawal_line.clone()),
            "withdraw_ticket.remaining_shares",
            decimal("0.000000001"),
            Unit::TokenAmount(9),
        ),
        observation(
            &key,
            Some(withdrawal_line.clone()),
            "multiply.ltv",
            decimal("-0.0446"),
            Unit::Ratio,
        ),
        observation(
            &key,
            Some(withdrawal_line.clone()),
            "earn.total_earned",
            ObservationValue::Null,
            Unit::Usd,
        ),
        observation(
            &key,
            Some(withdrawal_line.clone()),
            "borrowing.deposit_usd",
            ObservationValue::Missing(MissingReason::PriceUnavailable),
            Unit::Usd,
        ),
        observation(
            &key,
            Some(withdrawal_line.clone()),
            "withdraw_ticket.invalid_flag",
            ObservationValue::Boolean(true),
            Unit::Boolean,
        ),
        observation(
            &key,
            Some(withdrawal_line),
            "unknown_product.name",
            ObservationValue::Text("quote \" and \\ slash and\nline".to_string()),
            Unit::Text,
        ),
        observation(&key, None, "borrowing.net_value", decimal("0"), Unit::Usd),
    ];
    let price_issue = issue(
        IssueCode::PriceUnavailable,
        vec![AffectedItem::Field(FieldId::new("borrowing.deposit_usd"))],
        "price source unavailable for deposit valuation",
        "retry after the price source recovers",
        true,
    );
    let record = PositionRecord {
        key: key.clone(),
        group: PageGroup::Borrowing,
        observations: observations.clone(),
        issues: vec![price_issue.clone()],
    };
    let group = PositionGroup {
        group: PageGroup::Borrowing,
        label: "Borrowing".to_string(),
        position_count: Some(1),
        records: vec![record.clone()],
    };
    let section = SectionEvidence {
        section: PortfolioSection::Lending,
        indexed: Some(true),
        applied_slot: Some(Slot(1000)),
        min_slot: Some(Slot(1000)),
        read_at: Timestamp::from_millis(1_700_000_000_000),
        price_updated_at: None,
        equity_updated_at: None,
        stream_held: false,
        outcome: SectionOutcome::Responded,
        issue: None,
    };
    let account = AccountEvidence {
        obligation: AccountId::new("g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT"),
        market: MarketId("GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq".to_string()),
        program_owner: AccountId::new("2gdreoMtSHnPQVPxVzqaa1iKRh4ZZ6JQXJnWFRxh6hWi"),
        wallet_owner: AccountId::new(WALLET_A),
        layout: "obligation-v2".to_string(),
        program_owner_verified: true,
        wallet_owner_verified: true,
        market_verified: true,
        layout_supported: true,
        slot: Some(Slot(1000)),
        observed_at: Timestamp::from_millis(1_700_000_000_000),
        source: source(SourceOrigin::KlendProgram, "fixture:terminal"),
    };
    let conflict = ConflictingObservation {
        key: key.clone(),
        field: FieldId::new("borrowing.deposit_quantity"),
        first: observation(
            &key,
            Some(AssetLine {
                direction: Direction::Deposit,
                reserve: None,
                mint: MintId("2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK".to_string()),
            }),
            "borrowing.deposit_quantity",
            decimal("10"),
            Unit::TokenAmount(9),
        ),
        second: observation(
            &key,
            Some(AssetLine {
                direction: Direction::Deposit,
                reserve: None,
                mint: MintId("2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK".to_string()),
            }),
            "borrowing.deposit_quantity",
            decimal("11"),
            Unit::TokenAmount(9),
        ),
        reason: "two sources disagree on deposit quantity".to_string(),
    };
    let mut report = base_report(Completeness::Partial);
    report.coverage.sections = vec![section];
    report.coverage.accounts = vec![account];
    report.coverage.conflicts = vec![conflict];
    report.groups = vec![group];
    report.positions = vec![record];
    report.issues = vec![price_issue];
    report
}

// ---------------------------------------------------------------------------
// Minimal independent JSON parser for verifying the emitted document
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
enum Json {
    Null,
    Bool(bool),
    Number(String),
    String(String),
    Array(Vec<Json>),
    Object(Vec<(String, Json)>),
}

impl Json {
    fn get(&self, key: &str) -> &Json {
        match self {
            Json::Object(entries) => entries
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value)
                .unwrap_or_else(|| panic!("missing json key {key}")),
            other => panic!("json value is not an object: {other:?}"),
        }
    }

    fn keys(&self) -> Vec<&str> {
        match self {
            Json::Object(entries) => entries.iter().map(|(name, _)| name.as_str()).collect(),
            other => panic!("json value is not an object: {other:?}"),
        }
    }

    fn as_str(&self) -> &str {
        match self {
            Json::String(text) => text,
            other => panic!("json value is not a string: {other:?}"),
        }
    }

    fn as_bool(&self) -> bool {
        match self {
            Json::Bool(value) => *value,
            other => panic!("json value is not a bool: {other:?}"),
        }
    }

    fn as_number(&self) -> &str {
        match self {
            Json::Number(text) => text,
            other => panic!("json value is not a number: {other:?}"),
        }
    }

    fn as_array(&self) -> &[Json] {
        match self {
            Json::Array(items) => items,
            other => panic!("json value is not an array: {other:?}"),
        }
    }
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    position: usize,
}

impl<'a> JsonParser<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            bytes: text.as_bytes(),
            position: 0,
        }
    }

    fn parse_document(mut self) -> Result<Json, String> {
        self.skip_whitespace();
        let value = self.parse_value()?;
        self.skip_whitespace();
        if self.position != self.bytes.len() {
            return Err(format!("trailing content at byte {}", self.position));
        }
        Ok(value)
    }

    fn skip_whitespace(&mut self) {
        while let Some(byte) = self.bytes.get(self.position) {
            if matches!(byte, b' ' | b'\n' | b'\r' | b'\t') {
                self.position += 1;
            } else {
                break;
            }
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.position).copied()
    }

    fn expect(&mut self, byte: u8) -> Result<(), String> {
        if self.peek() == Some(byte) {
            self.position += 1;
            Ok(())
        } else {
            Err(format!(
                "expected {} at byte {}",
                byte as char, self.position
            ))
        }
    }

    fn parse_value(&mut self) -> Result<Json, String> {
        self.skip_whitespace();
        match self.peek() {
            Some(b'{') => self.parse_object(),
            Some(b'[') => self.parse_array(),
            Some(b'"') => Ok(Json::String(self.parse_string()?)),
            Some(b't') => {
                self.expect_literal(b"true")?;
                Ok(Json::Bool(true))
            }
            Some(b'f') => {
                self.expect_literal(b"false")?;
                Ok(Json::Bool(false))
            }
            Some(b'n') => {
                self.expect_literal(b"null")?;
                Ok(Json::Null)
            }
            Some(b'-') | Some(b'0'..=b'9') => self.parse_number(),
            other => Err(format!(
                "unexpected token {:?} at byte {}",
                other, self.position
            )),
        }
    }

    fn expect_literal(&mut self, literal: &[u8]) -> Result<(), String> {
        if self.bytes[self.position..].starts_with(literal) {
            self.position += literal.len();
            Ok(())
        } else {
            Err(format!("expected literal at byte {}", self.position))
        }
    }

    fn parse_object(&mut self) -> Result<Json, String> {
        self.expect(b'{')?;
        let mut entries = Vec::new();
        self.skip_whitespace();
        if self.peek() == Some(b'}') {
            self.position += 1;
            return Ok(Json::Object(entries));
        }
        loop {
            self.skip_whitespace();
            let key = self.parse_string()?;
            self.skip_whitespace();
            self.expect(b':')?;
            let value = self.parse_value()?;
            entries.push((key, value));
            self.skip_whitespace();
            match self.peek() {
                Some(b',') => {
                    self.position += 1;
                }
                Some(b'}') => {
                    self.position += 1;
                    break;
                }
                _ => return Err(format!("expected , or }} at byte {}", self.position)),
            }
        }
        Ok(Json::Object(entries))
    }

    fn parse_array(&mut self) -> Result<Json, String> {
        self.expect(b'[')?;
        let mut items = Vec::new();
        self.skip_whitespace();
        if self.peek() == Some(b']') {
            self.position += 1;
            return Ok(Json::Array(items));
        }
        loop {
            let value = self.parse_value()?;
            items.push(value);
            self.skip_whitespace();
            match self.peek() {
                Some(b',') => {
                    self.position += 1;
                }
                Some(b']') => {
                    self.position += 1;
                    break;
                }
                _ => return Err(format!("expected , or ] at byte {}", self.position)),
            }
        }
        Ok(Json::Array(items))
    }

    fn parse_string(&mut self) -> Result<String, String> {
        self.expect(b'"')?;
        let mut out = String::new();
        loop {
            let byte = self
                .bytes
                .get(self.position)
                .copied()
                .ok_or_else(|| "unterminated string".to_string())?;
            self.position += 1;
            match byte {
                b'"' => return Ok(out),
                b'\\' => {
                    let escape = self
                        .bytes
                        .get(self.position)
                        .copied()
                        .ok_or_else(|| "unterminated escape".to_string())?;
                    self.position += 1;
                    match escape {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{08}'),
                        b'f' => out.push('\u{0c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let hex = std::str::from_utf8(
                                self.bytes
                                    .get(self.position..self.position + 4)
                                    .ok_or_else(|| "short unicode escape".to_string())?,
                            )
                            .map_err(|_| "invalid unicode escape".to_string())?;
                            let code = u32::from_str_radix(hex, 16)
                                .map_err(|_| "invalid unicode escape".to_string())?;
                            out.push(
                                char::from_u32(code)
                                    .ok_or_else(|| "invalid unicode scalar".to_string())?,
                            );
                            self.position += 4;
                        }
                        other => return Err(format!("unknown escape \\{}", other as char)),
                    }
                }
                b if b < 0x20 => return Err("raw control character in string".to_string()),
                b if b < 0x80 => out.push(b as char),
                _ => {
                    let start = self.position - 1;
                    let rest = std::str::from_utf8(&self.bytes[start..])
                        .map_err(|_| "invalid utf-8 in string".to_string())?;
                    let ch = rest.chars().next().unwrap();
                    out.push(ch);
                    self.position = start + ch.len_utf8();
                }
            }
        }
    }

    fn parse_number(&mut self) -> Result<Json, String> {
        let start = self.position;
        if self.peek() == Some(b'-') {
            self.position += 1;
        }
        let digits_start = self.position;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.position += 1;
        }
        if self.position == digits_start {
            return Err("expected digits".to_string());
        }
        if self.peek() == Some(b'.') {
            self.position += 1;
            let fraction_start = self.position;
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.position += 1;
            }
            if self.position == fraction_start {
                return Err("expected fraction digits".to_string());
            }
        }
        let text = std::str::from_utf8(&self.bytes[start..self.position]).unwrap();
        Ok(Json::Number(text.to_string()))
    }
}

fn parse_json(text: &str) -> Json {
    JsonParser::new(text)
        .parse_document()
        .unwrap_or_else(|error| panic!("output was not one valid JSON document: {error}\n{text}"))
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
        let outcome = expect_completed(prompt_for_rebind_confirmation(&mut io, &confirmation));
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
        expect_completed(prompt_for_rebind_confirmation(&mut eof_io, &confirmation)),
        ConfirmationOutcome::Unconfirmed
    );

    let mut failed_io = MemoryIo::new();
    failed_io.fail_read = true;
    let error = expect_failed(prompt_for_rebind_confirmation(
        &mut failed_io,
        &confirmation,
    ));
    assert_eq!(error.code, SafeErrorCode::InvalidInput);
    assert_eq!(error.message, INPUT_READ_FAILED);

    let mut prompt_failed_io = MemoryIo::with_line("yes");
    prompt_failed_io.fail_prompt = true;
    let error = expect_failed(prompt_for_rebind_confirmation(
        &mut prompt_failed_io,
        &confirmation,
    ));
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

// ---------------------------------------------------------------------------
// Tests: text and JSON projections
// ---------------------------------------------------------------------------

#[test]
fn same_report_projects_to_text_and_one_json_document_with_consistent_details() {
    let report = rich_report();
    let request = OutputRequest {
        report: report.clone(),
        mode: OutputMode::Json,
        read_only_purpose: READ_ONLY_PURPOSE.to_string(),
    };
    let rendered_json = expect_completed(project_output(request));
    assert_eq!(rendered_json.mode, OutputMode::Json);
    let parsed = parse_json(&rendered_json.content);

    let keys = parsed.keys();
    for required in [
        "schemaVersion",
        "command",
        "binding",
        "scope",
        "target",
        "observedAt",
        "slotRange",
        "scopeVersion",
        "coverage",
        "status",
        "groups",
        "positions",
        "issues",
    ] {
        assert!(keys.contains(&required), "missing top-level key {required}");
    }
    assert_eq!(keys.len(), 13, "single declared top-level field set");
    assert_eq!(parsed.get("schemaVersion").as_str(), JSON_SCHEMA_VERSION);
    assert_eq!(parsed.get("command").as_str(), "query");
    assert_eq!(parsed.get("status").as_str(), "partial");
    assert_eq!(parsed.get("scopeVersion").as_str(), PAGE_VERSION);
    assert_eq!(
        parsed.get("scope").get("configId").as_str(),
        "config-default"
    );
    assert_eq!(parsed.get("scope").get("network").as_str(), "mainnet-beta");
    assert_eq!(
        parsed.get("observedAt").as_str(),
        "2023-11-14T22:13:20.000Z"
    );
    assert_eq!(parsed.get("slotRange").get("min").as_number(), "1000");
    assert_eq!(parsed.get("slotRange").get("max").as_number(), "1001");
    assert_eq!(parsed.get("binding").get("state").as_str(), "bound");
    assert_eq!(parsed.get("binding").get("revision").as_number(), "2");
    assert_eq!(parsed.get("binding").get("wallet").as_str(), WALLET_A);
    assert_eq!(parsed.get("target").get("wallet").as_str(), WALLET_A);
    assert_eq!(
        parsed.get("target").get("scope").get("network").as_str(),
        "mainnet-beta"
    );
    assert_eq!(
        parsed.get("target").get("readStartedAt").as_str(),
        "2023-11-14T22:13:20.000Z"
    );
    assert_eq!(
        parsed.get("target").get("pageVersion").as_str(),
        PAGE_VERSION
    );
    assert_eq!(parsed.get("positions").as_array().len(), 1);
    assert_eq!(parsed.get("groups").as_array().len(), 1);

    let position = &parsed.get("positions").as_array()[0];
    assert_eq!(position.get("group").as_str(), "borrowing");
    assert_eq!(
        position
            .get("key")
            .get("subject")
            .get("obligation")
            .as_str(),
        "g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT"
    );
    assert_eq!(
        position.get("key").get("subject").get("market").as_str(),
        "GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq"
    );
    let observations = position.get("observations").as_array();
    let find_observation = |field: &str| {
        observations
            .iter()
            .find(|obs| obs.get("field").as_str() == field)
            .unwrap_or_else(|| panic!("missing observation field {field}"))
    };

    let tiny = find_observation("withdraw_ticket.remaining_shares");
    assert_eq!(tiny.get("value").get("kind").as_str(), "decimal");
    assert_eq!(tiny.get("value").get("text").as_str(), "0.000000001");
    assert_eq!(tiny.get("unit").get("kind").as_str(), "token_amount");
    assert_eq!(tiny.get("unit").get("decimals").as_number(), "9");

    let ratio = find_observation("multiply.ltv");
    assert_eq!(ratio.get("value").get("text").as_str(), "-0.0446");
    assert_eq!(ratio.get("unit").get("kind").as_str(), "ratio");

    let null_value = find_observation("earn.total_earned");
    assert_eq!(null_value.get("value").get("kind").as_str(), "null");

    let missing = find_observation("borrowing.deposit_usd");
    assert_eq!(missing.get("value").get("kind").as_str(), "missing");
    assert_eq!(
        missing.get("value").get("reason").as_str(),
        "price_unavailable"
    );

    let flag = find_observation("withdraw_ticket.invalid_flag");
    assert_eq!(flag.get("value").get("kind").as_str(), "boolean");
    assert!(flag.get("value").get("value").as_bool());

    let escaped = find_observation("unknown_product.name");
    assert_eq!(
        escaped.get("value").get("text").as_str(),
        "quote \" and \\ slash and\nline"
    );

    let issue_json = &parsed.get("issues").as_array()[0];
    assert_eq!(issue_json.get("code").as_str(), "price_unavailable");
    assert_eq!(
        issue_json.get("reason").as_str(),
        "price source unavailable for deposit valuation"
    );
    assert_eq!(
        issue_json.get("nextStep").as_str(),
        "retry after the price source recovers"
    );
    assert!(issue_json.get("retryable").as_bool());
    assert_eq!(
        issue_json.get("affected").as_array()[0]
            .get("field")
            .as_str(),
        "borrowing.deposit_usd"
    );

    let coverage = parsed.get("coverage");
    assert_eq!(coverage.get("sections").as_array().len(), 1);
    assert_eq!(
        coverage.get("accounts").as_array()[0]
            .get("obligation")
            .as_str(),
        "g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT"
    );
    assert_eq!(
        coverage.get("conflicts").as_array()[0]
            .get("first")
            .get("value")
            .get("text")
            .as_str(),
        "10"
    );
    assert_eq!(
        coverage.get("conflicts").as_array()[0]
            .get("second")
            .get("value")
            .get("text")
            .as_str(),
        "11"
    );

    let rendered_text = expect_completed(project_output(OutputRequest {
        report: report.clone(),
        mode: OutputMode::Text,
        read_only_purpose: READ_ONLY_PURPOSE.to_string(),
    }));
    assert_eq!(rendered_text.mode, OutputMode::Text);
    let text = rendered_text.content;
    for expected in [
        WALLET_A,
        "mainnet-beta",
        "g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT",
        "GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq",
        "2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK",
        "field=borrowing.deposit_quantity value=10 unit=token_amount/9",
        "field=borrowing.borrow_quantity value=250 unit=token_amount/6",
        "field=withdraw_ticket.remaining_shares value=0.000000001 unit=token_amount/9",
        "field=multiply.ltv value=-4.46% unit=ratio",
        "field=earn.total_earned value=null (source returned null) unit=usd",
        "field=borrowing.deposit_usd value=missing (price_unavailable) unit=usd",
        "field=withdraw_ticket.invalid_flag value=true unit=boolean",
        "quote \" and \\ slash and",
        "price source unavailable for deposit valuation",
        "retry after the price source recovers",
        "retryable",
        "partial",
        "2023-11-14T22:13:20.000Z",
        "1000..=1001",
        "streamHeld=false",
        "two sources disagree on deposit quantity",
    ] {
        assert!(
            text.contains(expected),
            "text projection missing {expected:?}\n{text}"
        );
    }
    assert!(!text.contains("no positions found"));
    assert!(!text.contains("-0.0446%"));
}

#[test]
fn only_complete_empty_report_may_say_no_positions_and_partial_or_error_preserve_reasons() {
    // Complete empty report.
    let complete_empty = base_report(Completeness::Complete);
    let complete_text = expect_completed(project_output(OutputRequest {
        report: complete_empty.clone(),
        mode: OutputMode::Text,
        read_only_purpose: READ_ONLY_PURPOSE.to_string(),
    }))
    .content;
    assert!(complete_text.contains("no positions found in the verified scope"));
    assert!(!complete_text.contains("coverage is incomplete"));
    let complete_json = parse_json(
        &expect_completed(project_output(OutputRequest {
            report: complete_empty,
            mode: OutputMode::Json,
            read_only_purpose: READ_ONLY_PURPOSE.to_string(),
        }))
        .content,
    );
    assert_eq!(complete_json.get("status").as_str(), "complete");
    assert!(complete_json.get("positions").as_array().is_empty());
    assert!(complete_json.get("issues").as_array().is_empty());

    // Partial report with a known position keeps the position and warns.
    let mut partial = rich_report();
    partial.status = Completeness::Partial;
    let partial_text = expect_completed(project_output(OutputRequest {
        report: partial.clone(),
        mode: OutputMode::Text,
        read_only_purpose: READ_ONLY_PURPOSE.to_string(),
    }))
    .content;
    assert!(!partial_text.contains("no positions found"));
    assert!(partial_text.contains("Result: partial"));
    assert!(partial_text.contains("10"));
    assert!(partial_text.contains("coverage is incomplete"));
    assert!(partial_text.contains("price source unavailable for deposit valuation"));
    assert!(partial_text.contains("retry after the price source recovers"));
    let partial_json = parse_json(
        &expect_completed(project_output(OutputRequest {
            report: partial,
            mode: OutputMode::Json,
            read_only_purpose: READ_ONLY_PURPOSE.to_string(),
        }))
        .content,
    );
    assert_eq!(partial_json.get("status").as_str(), "partial");
    assert_eq!(partial_json.get("positions").as_array().len(), 1);
    assert_eq!(
        partial_json.get("issues").as_array()[0]
            .get("nextStep")
            .as_str(),
        "retry after the price source recovers"
    );

    // Partial report with no known positions must not claim an empty wallet.
    let partial_empty = base_report(Completeness::Partial);
    let partial_empty_text = expect_completed(project_output(OutputRequest {
        report: partial_empty,
        mode: OutputMode::Text,
        read_only_purpose: READ_ONLY_PURPOSE.to_string(),
    }))
    .content;
    assert!(!partial_empty_text.contains("no positions found"));
    assert!(partial_empty_text.contains("coverage is incomplete"));
    assert!(partial_empty_text.contains("none confirmed in the examined scope"));

    // Error report has no usable facts and carries failure reason plus retry hint.
    let timeout_issue = issue(
        IssueCode::Timeout,
        vec![AffectedItem::All],
        "all portfolio and chain sources timed out",
        "retry the query when the sources respond",
        true,
    );
    let mut error_report = base_report(Completeness::Error);
    error_report.issues = vec![timeout_issue];
    let error_text = expect_completed(project_output(OutputRequest {
        report: error_report.clone(),
        mode: OutputMode::Text,
        read_only_purpose: READ_ONLY_PURPOSE.to_string(),
    }))
    .content;
    assert!(!error_text.contains("no positions found"));
    assert!(!error_text.contains("none confirmed"));
    assert!(error_text.contains("positions could not be determined"));
    assert!(error_text.contains("all portfolio and chain sources timed out"));
    assert!(error_text.contains("retry the query when the sources respond"));
    assert!(error_text.contains("timeout"));
    let error_json = parse_json(
        &expect_completed(project_output(OutputRequest {
            report: error_report,
            mode: OutputMode::Json,
            read_only_purpose: READ_ONLY_PURPOSE.to_string(),
        }))
        .content,
    );
    assert_eq!(error_json.get("status").as_str(), "error");
    assert!(error_json.get("positions").as_array().is_empty());
    assert_eq!(
        error_json.get("issues").as_array()[0].get("code").as_str(),
        "timeout"
    );
    assert_eq!(
        error_json.get("issues").as_array()[0]
            .get("reason")
            .as_str(),
        "all portfolio and chain sources timed out"
    );
    assert_eq!(
        error_json.get("issues").as_array()[0]
            .get("nextStep")
            .as_str(),
        "retry the query when the sources respond"
    );
}

#[test]
fn stream_held_warning_and_slot_evidence_agree_between_text_and_json() {
    let held_issue = issue(
        IssueCode::StreamHeld,
        vec![AffectedItem::Section(PortfolioSection::WithdrawTickets)],
        "withdraw ticket stream is held and may be incomplete",
        "retry when the withdraw ticket stream resumes",
        true,
    );
    let section = SectionEvidence {
        section: PortfolioSection::WithdrawTickets,
        indexed: Some(true),
        applied_slot: Some(Slot(1000)),
        min_slot: Some(Slot(999)),
        read_at: Timestamp::from_millis(1_700_000_000_000),
        price_updated_at: Some(Timestamp::from_millis(1_699_999_000_000)),
        equity_updated_at: Some(Timestamp::from_millis(1_699_999_500_000)),
        stream_held: true,
        outcome: SectionOutcome::Responded,
        issue: Some(held_issue.clone()),
    };
    let mut report = base_report(Completeness::Partial);
    report.coverage.sections = vec![section];
    report.issues = vec![held_issue];

    let json_text = expect_completed(project_output(OutputRequest {
        report: report.clone(),
        mode: OutputMode::Json,
        read_only_purpose: READ_ONLY_PURPOSE.to_string(),
    }))
    .content;
    let parsed = parse_json(&json_text);
    let section_json = &parsed.get("coverage").get("sections").as_array()[0];
    assert_eq!(section_json.get("section").as_str(), "withdrawTickets");
    assert!(section_json.get("streamHeld").as_bool());
    assert_eq!(section_json.get("appliedSlot").as_number(), "1000");
    assert_eq!(section_json.get("minSlot").as_number(), "999");
    assert_eq!(
        section_json.get("priceUpdatedAt").as_str(),
        "2023-11-14T21:56:40.000Z"
    );
    assert_eq!(
        section_json.get("equityUpdatedAt").as_str(),
        "2023-11-14T22:05:00.000Z"
    );
    assert_eq!(
        section_json.get("issue").get("reason").as_str(),
        "withdraw ticket stream is held and may be incomplete"
    );

    let text = expect_completed(project_output(OutputRequest {
        report,
        mode: OutputMode::Text,
        read_only_purpose: READ_ONLY_PURPOSE.to_string(),
    }))
    .content;
    for expected in [
        "section withdrawTickets",
        "streamHeld=true",
        "appliedSlot=1000",
        "minSlot=999",
        "withdraw ticket stream is held and may be incomplete",
        "retry when the withdraw ticket stream resumes",
        "section:withdrawTickets",
    ] {
        assert!(text.contains(expected), "missing {expected:?}\n{text}");
    }
    assert!(json_text.contains("withdraw ticket stream is held and may be incomplete"));
    assert!(json_text.contains("retry when the withdraw ticket stream resumes"));
}

#[test]
fn exact_decimal_and_timestamp_projection_never_floats_or_hides_tiny_values() {
    assert_eq!(multiply_decimal_by_100("-0.0446"), "-4.46");
    assert_eq!(multiply_decimal_by_100("0.5"), "50");
    assert_eq!(multiply_decimal_by_100("0"), "0");
    assert_eq!(multiply_decimal_by_100("0.000000001"), "0.0000001");
    assert_eq!(multiply_decimal_by_100("12.34"), "1234");
    assert_eq!(multiply_decimal_by_100("-1.20"), "-120");
    assert_eq!(
        format_timestamp(Timestamp::from_millis(1_700_000_000_000)),
        "2023-11-14T22:13:20.000Z"
    );
    assert_eq!(
        format_timestamp(Timestamp::from_millis(0)),
        "1970-01-01T00:00:00.000Z"
    );

    let mut report = base_report(Completeness::Complete);
    report.slot_range = Some(SlotRange::new(Some(Slot(42)), Some(Slot(42))));
    let text = expect_completed(project_output(OutputRequest {
        report: report.clone(),
        mode: OutputMode::Text,
        read_only_purpose: READ_ONLY_PURPOSE.to_string(),
    }))
    .content;
    assert!(text.contains("Slot range: 42\n"));
    let json = parse_json(
        &expect_completed(project_output(OutputRequest {
            report,
            mode: OutputMode::Json,
            read_only_purpose: READ_ONLY_PURPOSE.to_string(),
        }))
        .content,
    );
    assert_eq!(json.get("slotRange").get("min").as_number(), "42");
    assert_eq!(json.get("slotRange").get("max").as_number(), "42");
}

#[test]
fn binding_commands_project_scope_network_and_state_without_old_positions() {
    let wallet_a = wallet(WALLET_A);
    let cases = [
        (
            CommandKind::Bind,
            Binding::bound(Revision(1), wallet_a.clone()),
            "bind",
            "bound",
            Some(WALLET_A),
        ),
        (
            CommandKind::ViewBinding,
            Binding::unbound(Revision::INITIAL),
            "view_binding",
            "unbound",
            None,
        ),
        (
            CommandKind::Rebind,
            Binding::bound(Revision(2), wallet_a),
            "rebind",
            "bound",
            Some(WALLET_A),
        ),
        (
            CommandKind::Unbind,
            Binding::cleared(Revision(3)),
            "unbind",
            "cleared",
            None,
        ),
    ];
    let binding_scope = Scope::new("config-default", Network::Devnet);
    for (command, binding, command_text, state_text, expected_wallet) in cases {
        let mut report = base_report(Completeness::Complete);
        report.command = command;
        report.binding = binding.clone();
        report.scope = Some(binding_scope.clone());
        report.target = None;
        report.slot_range = None;
        report.coverage.slot_range = None;

        let json = parse_json(
            &expect_completed(project_output(OutputRequest {
                report: report.clone(),
                mode: OutputMode::Json,
                read_only_purpose: READ_ONLY_PURPOSE.to_string(),
            }))
            .content,
        );
        assert_eq!(json.get("command").as_str(), command_text);
        assert_eq!(json.get("binding").get("state").as_str(), state_text);
        assert_eq!(
            json.get("binding").get("revision").as_number(),
            binding.revision.get().to_string()
        );
        match expected_wallet {
            Some(wallet_text) => {
                assert_eq!(json.get("binding").get("wallet").as_str(), wallet_text);
            }
            None => {
                assert_eq!(json.get("binding").get("wallet"), &Json::Null);
            }
        }
        assert_eq!(json.get("scope").get("configId").as_str(), "config-default");
        assert_eq!(json.get("scope").get("network").as_str(), "devnet");
        assert_eq!(json.get("target"), &Json::Null);
        assert_eq!(json.get("slotRange"), &Json::Null);
        assert!(json.get("positions").as_array().is_empty());
        assert!(json.get("issues").as_array().is_empty());

        let text = expect_completed(project_output(OutputRequest {
            report,
            mode: OutputMode::Text,
            read_only_purpose: READ_ONLY_PURPOSE.to_string(),
        }))
        .content;
        assert!(text.contains(&format!("Command: {command_text}")));
        assert!(text.contains(&format!("Binding: {state_text}")));
        assert!(text.contains("Network: devnet\n"));
        assert!(text.contains("Configuration: config-default\n"));
        assert!(text.contains("Slot range: unavailable"));
        assert!(text.contains("no positions found in the verified scope"));
        assert!(!text.contains("Position ["));
    }
}

#[test]
fn target_scope_wins_over_report_scope_without_duplicating_identity_lines() {
    let mut report = base_report(Completeness::Complete);
    report.scope = Some(Scope::new("other-config", Network::Devnet));
    let json = parse_json(
        &expect_completed(project_output(OutputRequest {
            report: report.clone(),
            mode: OutputMode::Json,
            read_only_purpose: READ_ONLY_PURPOSE.to_string(),
        }))
        .content,
    );
    assert_eq!(json.get("scope").get("configId").as_str(), "config-default");
    assert_eq!(json.get("scope").get("network").as_str(), "mainnet-beta");
    assert_eq!(
        json.get("target").get("scope").get("network").as_str(),
        "mainnet-beta"
    );

    let text = expect_completed(project_output(OutputRequest {
        report,
        mode: OutputMode::Text,
        read_only_purpose: READ_ONLY_PURPOSE.to_string(),
    }))
    .content;
    assert_eq!(text.matches("Network: mainnet-beta").count(), 1);
    assert_eq!(text.matches("Configuration: config-default").count(), 1);
    assert!(!text.contains("devnet"));
    assert!(!text.contains("other-config"));

    let mut no_scope = base_report(Completeness::Complete);
    no_scope.scope = None;
    no_scope.target = None;
    let no_scope_json = parse_json(
        &expect_completed(project_output(OutputRequest {
            report: no_scope.clone(),
            mode: OutputMode::Json,
            read_only_purpose: READ_ONLY_PURPOSE.to_string(),
        }))
        .content,
    );
    assert_eq!(no_scope_json.get("scope"), &Json::Null);
    let no_scope_text = expect_completed(project_output(OutputRequest {
        report: no_scope,
        mode: OutputMode::Text,
        read_only_purpose: READ_ONLY_PURPOSE.to_string(),
    }))
    .content;
    assert!(!no_scope_text.contains("Network:"));
    assert!(!no_scope_text.contains("Configuration:"));
}

#[test]
fn prompts_stay_isolated_from_single_json_stdout_and_output_errors_are_fixed() {
    let mut io = MemoryIo::with_line(WALLET_A);
    let candidate = expect_completed(AddressInputTask::new(&mut io).run().result);
    assert_eq!(candidate.raw_input(), WALLET_A);

    let report = rich_report();
    let rendered = expect_completed(project_output(OutputRequest {
        report,
        mode: OutputMode::Json,
        read_only_purpose: READ_ONLY_PURPOSE.to_string(),
    }));
    expect_completed(OutputWriteTask::new(&mut io).run(&rendered).result);

    assert_eq!(io.prompts.len(), 1);
    assert_eq!(io.prompts[0], ADDRESS_PROMPT);
    assert_eq!(io.outputs.len(), 1, "stdout carries exactly one document");
    let document = &io.outputs[0];
    assert!(!document.contains(ADDRESS_PROMPT));
    assert!(!document.contains("Public Solana address"));
    let parsed = parse_json(document);
    assert_eq!(parsed.get("schemaVersion").as_str(), JSON_SCHEMA_VERSION);

    let mut failing = MemoryIo::new();
    failing.fail_output = true;
    let error = expect_failed(OutputWriteTask::new(&mut failing).run(&rendered).result);
    assert_eq!(error.code, SafeErrorCode::OutputFailed);
    assert_eq!(error.message, OUTPUT_WRITE_FAILED);
    assert_no_raw(&error.message, SECRET_ARRAY);
    assert_no_raw(&error.message, LONG_KEY);
    assert!(failing.outputs.is_empty());
}
