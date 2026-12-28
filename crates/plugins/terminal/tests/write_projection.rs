//! Terminal write-preview, write-report and confirmation-input contract tests.

use std::collections::VecDeque;

use uniclaviger_data::contracts::{OutputMode, ProcessResult, RenderedOutput};
use uniclaviger_data::position::*;
use uniclaviger_data::shapes::*;
use uniclaviger_data::write::*;
use uniclaviger_terminal::{
    OutputWriteTask, PositionReportProjectionTask, TerminalIo, WriteConfirmationAnswer,
    WriteConfirmationInputTask, WritePreviewProjectionTask, WriteReportProjectionTask,
    output_write_flow, position_report_exit_code, write_confirmation_input_flow,
};

const WALLET: &str = "Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r";
const MARKET: &str = "7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF";
const OBLIGATION: &str = "FWNcAvZnAqR8LAjv7YSjKtRq9MYieuNvxXMseLZRqFNh";
const RESERVE: &str = "D6q6wuQSrifJKZYpR1M8R4YawnLDtDsMmWM1NbBmgJ59";
const MINT: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";
const PDA: &str = "CTWj6wfgYeqsKCEUMqzK2fu2icoPQ1iTqFTnnFXygkq8";

fn wallet() -> WalletAddress {
    WalletAddress::parse(WALLET).unwrap()
}

fn intent(create: bool) -> WriteIntent {
    let resolution = if create {
        ObligationResolution::create_new_vanilla(AccountId::new(PDA), true).unwrap()
    } else {
        ObligationResolution::use_existing(AccountId::new(OBLIGATION)).unwrap()
    };
    WriteIntent::new(
        WriteOperation::DepositCollateral,
        Network::MainnetBeta,
        wallet(),
        AccountId::new(MARKET),
        AccountId::new(if create { PDA } else { OBLIGATION }),
        resolution,
        AccountId::new(RESERVE),
        MintId(MINT.to_string()),
        AmountSpec::LiquidityBaseUnits(1_000_001),
        FeeBound::new(5_000).unwrap(),
        RentBound::new(10_000_000).unwrap(),
        QuoteBounds::new(1_000_000, 1_000_000).unwrap(),
        PolicyVersion(1),
        "nonce".to_string(),
    )
    .unwrap()
}

fn preview(create: bool) -> Preview {
    let quote = CollateralQuote::deposit(1_000_001, 1_000_000, 333_333, 6, 6, 1_000_000, 1_000_000)
        .unwrap();
    let rent = if create {
        vec![
            RentEstimate::new(1_000_000, 1_032, Slot(42)).unwrap(),
            RentEstimate::new(2_500_000, 3_344, Slot(42)).unwrap(),
        ]
    } else {
        Vec::new()
    };
    let instructions = if create {
        vec![
            InstructionKind::ComputeBudget,
            InstructionKind::InitUserMetadata,
            InstructionKind::InitObligation,
            InstructionKind::RefreshReserve,
            InstructionKind::RefreshObligation,
            InstructionKind::DepositCollateralV2,
        ]
    } else {
        vec![
            InstructionKind::ComputeBudget,
            InstructionKind::RefreshReserve,
            InstructionKind::RefreshObligation,
            InstructionKind::DepositCollateralV2,
        ]
    };
    Preview::new(
        intent(create),
        quote,
        rent,
        Some(10_000_000_000),
        instructions,
        vec![
            "IrreversibleTransaction".to_string(),
            "ObligationWillBeCreated".to_string(),
        ],
        ConfirmationDigest::from_bytes([0xab; 32]),
        SignerPublicKey::from_bytes(wallet().bytes()),
        Some(Slot(42)),
    )
    .unwrap()
}

fn report(created: bool) -> WriteReport {
    let quote = CollateralQuote::deposit(1_000_001, 1_000_000, 333_333, 6, 6, 1_000_000, 1_000_000)
        .unwrap();
    let rent = if created {
        vec![
            RentEstimate::new(1_000_000, 1_032, Slot(42)).unwrap(),
            RentEstimate::new(2_500_000, 3_344, Slot(42)).unwrap(),
        ]
    } else {
        Vec::new()
    };
    WriteReport::new(
        WriteCommand::DepositCollateral,
        WriteOperation::DepositCollateral,
        Network::MainnetBeta,
        wallet(),
        Some(SignerPublicKey::from_bytes(wallet().bytes())),
        AccountId::new(MARKET),
        Some(AccountId::new(if created { PDA } else { OBLIGATION })),
        AccountId::new(RESERVE),
        MintId(MINT.to_string()),
        6,
        6,
        AmountSpec::LiquidityBaseUnits(1_000_001),
        Some(quote),
        if created {
            WriteObligationAction::created(AccountId::new(PDA), 0, 0, true, 3_500_000).unwrap()
        } else {
            WriteObligationAction::existing(AccountId::new(OBLIGATION)).unwrap()
        },
        if created {
            Some(AccountId::new(PDA))
        } else {
            None
        },
        created,
        rent,
        if created { 3_500_000 } else { 0 },
        Some(5_000),
        Some(ConfirmationDigest::from_bytes([0xab; 32])),
        1,
        WriteStatus::Confirmed,
        Some(SignatureBytes::from_bytes([7u8; 64])),
        Some(Slot(43)),
        Some(Timestamp::from_millis(1_700_000_000_000)),
        None,
        vec!["IrreversibleTransaction".to_string()],
        Vec::new(),
        Some("none".to_string()),
        None,
    )
}

fn rendered_content(result: ProcessResult<RenderedOutput>) -> String {
    match result {
        ProcessResult::Completed(rendered) => rendered.content,
        other => panic!("expected rendered output, got {other:?}"),
    }
}

#[test]
fn write_preview_text_and_json_expose_existing_and_create_fields_without_zero_placeholders() {
    let existing = preview(false);
    let text = rendered_content(WritePreviewProjectionTask::run(&existing, OutputMode::Text));
    let json = rendered_content(WritePreviewProjectionTask::run(&existing, OutputMode::Json));
    assert!(text.contains("Obligation: existing "));
    assert!(!text.contains("will-create"));
    assert!(text.contains("Confirmation digest: abab"));
    assert!(text.contains(
        "Instructions: ComputeBudget, RefreshReserve, RefreshObligation, DepositCollateralV2"
    ));
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["schemaVersion"], "tx-preview/v1");
    assert_eq!(value["obligationAction"]["kind"], "existing");
    assert_eq!(value["confirmationDigest"], "ab".repeat(32));
    assert_eq!(value["amount"]["baseUnits"], "1000001");
    assert_eq!(value["amount"]["decimal"], "1.000001");
    assert_eq!(value["walletSolBalanceLamports"], "10000000000");

    let create = preview(true);
    let text = rendered_content(WritePreviewProjectionTask::run(&create, OutputMode::Text));
    let json = rendered_content(WritePreviewProjectionTask::run(&create, OutputMode::Json));
    assert!(text.contains("Obligation: will-create "));
    assert!(text.contains("tag=0, id=0, create_user_metadata=true"));
    assert!(text.contains("ObligationWillBeCreated"));
    assert!(text.contains("Total rent (lamports): 3500000"));
    assert!(text.contains("InitUserMetadata"));
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["obligationAction"]["kind"], "will_create");
    assert_eq!(value["obligationAction"]["pda"], PDA);
    assert_eq!(value["obligationAction"]["tag"], 0);
    assert_eq!(value["obligationAction"]["id"], 0);
    assert_eq!(value["obligationAction"]["createUserMetadata"], true);
    assert_eq!(value["totalRentLamports"], "3500000");
    assert_eq!(value["rent"].as_array().unwrap().len(), 2);
    assert_eq!(value["rent"][0]["bytes"], 1032);
    assert_eq!(value["rent"][1]["bytes"], 3344);
}

#[test]
fn write_report_text_and_json_share_semantics_for_success_and_failure() {
    let success = report(true);
    let text = rendered_content(WriteReportProjectionTask::run(&success, OutputMode::Text));
    let json = rendered_content(WriteReportProjectionTask::run(&success, OutputMode::Json));
    assert!(text.contains("Schema version: tx-output/v1"));
    assert!(text.contains("Status: confirmed"));
    assert!(text.contains("Obligation action: created "));
    assert!(text.contains("Created user metadata: true"));
    assert!(text.contains("Total rent (lamports): 3500000"));
    assert!(!text.contains("PRIVATE KEY"));
    assert!(!text.contains("passphrase"));
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["schemaVersion"], "tx-output/v1");
    assert_eq!(value["command"], "deposit-collateral");
    assert_eq!(value["status"], "confirmed");
    assert_eq!(value["obligationAction"]["kind"], "created");
    assert_eq!(value["createdObligation"], PDA);
    assert_eq!(value["createdUserMetadata"], true);
    assert_eq!(value["totalRentLamports"], "3500000");
    assert_eq!(value["feeLamports"], "5000");
    assert_eq!(value["amount"]["decimal"], "1.000001");
    assert_eq!(value["quote"]["actualLiquidityBaseUnits"], "1000000");
    assert!(value["signature"].as_str().is_some());
    assert!(value["slot"] == "43");

    // Failure report keeps fixed error code and never claims created.
    let failure = report(false);
    let failure = WriteReport::new(
        failure.command(),
        failure.operation(),
        failure.network(),
        failure.wallet().clone(),
        failure.signer_public_key().cloned(),
        failure.market().clone(),
        failure.obligation().cloned(),
        failure.reserve().clone(),
        failure.liquidity_mint().clone(),
        6,
        6,
        failure.amount(),
        None,
        WriteObligationAction::existing(AccountId::new(OBLIGATION)).unwrap(),
        None,
        false,
        Vec::new(),
        0,
        None,
        None,
        1,
        WriteStatus::SimulationFailed,
        None,
        None,
        None,
        None,
        vec!["IrreversibleTransaction".to_string()],
        vec![WriteIssue::new(
            WriteErrorCode::InsufficientLiquidity,
            "InsufficientLiquidity",
            "Resolve the reported condition and start a new preview.",
        )],
        Some("Resolve the reported condition and start a new preview.".to_string()),
        Some(WriteErrorCode::InsufficientLiquidity),
    );
    let text = rendered_content(WriteReportProjectionTask::run(&failure, OutputMode::Text));
    let json = rendered_content(WriteReportProjectionTask::run(&failure, OutputMode::Json));
    assert!(text.contains("Status: simulation_failed"));
    assert!(text.contains("Error code: InsufficientLiquidity"));
    assert!(text.contains("Created obligation: none"));
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["status"], "simulation_failed");
    assert_eq!(value["errorCode"], "InsufficientLiquidity");
    assert_eq!(value["createdObligation"], serde_json::Value::Null);
    assert_eq!(value["quote"], serde_json::Value::Null);
    assert_eq!(value["issues"][0]["code"], "InsufficientLiquidity");
    assert!(value["signature"].is_null());
}

#[derive(Clone)]
struct SharedTerminal {
    interactions: bool,
    prompts: Vec<String>,
    lines: VecDeque<Result<Option<String>, SafeError>>,
    outputs: Vec<String>,
    fail_prompt: bool,
    fail_read: bool,
}

impl SharedTerminal {
    fn new(interactive: bool, lines: Vec<Result<Option<String>, SafeError>>) -> Self {
        Self {
            interactions: interactive,
            prompts: Vec::new(),
            lines: VecDeque::from(lines),
            outputs: Vec::new(),
            fail_prompt: false,
            fail_read: false,
        }
    }
}

impl TerminalIo for SharedTerminal {
    fn write_prompt(&mut self, prompt: &str) -> Result<(), SafeError> {
        if self.fail_prompt {
            return Err(SafeError::new(SafeErrorCode::OutputFailed, "prompt failed"));
        }
        self.prompts.push(prompt.to_string());
        Ok(())
    }

    fn read_line(&mut self) -> Result<Option<String>, SafeError> {
        if self.fail_read {
            return Err(SafeError::new(SafeErrorCode::InvalidInput, "read failed"));
        }
        self.lines.pop_front().unwrap_or(Ok(None))
    }

    fn write_output(&mut self, content: &str) -> Result<(), SafeError> {
        self.outputs.push(content.to_string());
        Ok(())
    }

    fn is_interactive(&self) -> bool {
        self.interactions
    }
}

#[test]
fn write_confirmation_task_requires_explicit_full_digest_on_tty_and_staged_digest_otherwise() {
    let preview = preview(false);
    let digest = preview.confirmation_digest().to_hex();

    // Exact digest on interactive text TTY confirms and prompts separately.
    let mut io = SharedTerminal::new(true, vec![Ok(Some(format!("{digest}\n")))]);
    let outcome = WriteConfirmationInputTask::new(&mut io).run(&preview, OutputMode::Text);
    assert_eq!(
        outcome.terminal,
        write_confirmation_input_flow::State::Confirmed
    );
    assert_eq!(
        outcome.result,
        ProcessResult::Completed(WriteConfirmationAnswer::Confirmed)
    );
    assert_eq!(io.prompts.len(), 1);
    assert!(io.prompts[0].contains(&digest));
    assert!(io.outputs.is_empty());

    // Blank, wrong digest and EOF never confirm.
    for line in ["\n", "  \n", "deadbeef\n"] {
        let mut io = SharedTerminal::new(true, vec![Ok(Some(line.to_string()))]);
        let outcome = WriteConfirmationInputTask::new(&mut io).run(&preview, OutputMode::Text);
        assert_ne!(
            outcome.terminal,
            write_confirmation_input_flow::State::Confirmed
        );
        assert!(!matches!(
            outcome.result,
            ProcessResult::Completed(WriteConfirmationAnswer::Confirmed)
        ));
    }
    let mut eof = SharedTerminal::new(true, Vec::new());
    let outcome = WriteConfirmationInputTask::new(&mut eof).run(&preview, OutputMode::Text);
    assert_eq!(
        outcome.result,
        ProcessResult::Completed(WriteConfirmationAnswer::RequiresDigest)
    );

    // Explicit cancel declines.
    let mut cancel = SharedTerminal::new(true, vec![Ok(Some("no\n".into()))]);
    let outcome = WriteConfirmationInputTask::new(&mut cancel).run(&preview, OutputMode::Text);
    assert_eq!(
        outcome.result,
        ProcessResult::Completed(WriteConfirmationAnswer::Declined)
    );

    // Non-interactive or JSON mode never prompts and returns RequiresDigest.
    for (interactive, mode) in [(false, OutputMode::Text), (true, OutputMode::Json)] {
        let mut io = SharedTerminal::new(interactive, vec![Ok(Some(format!("{digest}\n")))]);
        let outcome = WriteConfirmationInputTask::new(&mut io).run(&preview, mode);
        assert_eq!(
            outcome.terminal,
            write_confirmation_input_flow::State::RequiresDigest
        );
        assert_eq!(
            outcome.result,
            ProcessResult::Completed(WriteConfirmationAnswer::RequiresDigest)
        );
        assert!(io.prompts.is_empty());
    }

    // Prompt and read failures map to the Failed terminal without echo.
    let mut prompt_fail = SharedTerminal::new(true, Vec::new());
    prompt_fail.fail_prompt = true;
    let outcome = WriteConfirmationInputTask::new(&mut prompt_fail).run(&preview, OutputMode::Text);
    assert_eq!(
        outcome.terminal,
        write_confirmation_input_flow::State::Failed
    );
    assert!(matches!(outcome.result, ProcessResult::Failed(_)));

    let mut read_fail = SharedTerminal::new(true, Vec::new());
    read_fail.fail_read = true;
    let outcome = WriteConfirmationInputTask::new(&mut read_fail).run(&preview, OutputMode::Text);
    assert_eq!(
        outcome.terminal,
        write_confirmation_input_flow::State::Failed
    );
    assert!(matches!(outcome.result, ProcessResult::Failed(_)));
}

// ---------------------------------------------------------------------------
// v2 position-management output contract
// ---------------------------------------------------------------------------

fn position_meta(address: AccountId, signer: bool, writable: bool) -> AccountMetaPlan {
    AccountMetaPlan::new(address, signer, writable).unwrap()
}

fn position_target(
    collateral: u64,
    debt: &str,
    wallet_liquidity: Option<u64>,
) -> PositionTargetView {
    PositionTargetView::new(
        collateral,
        ExactDecimal::parse(debt).unwrap(),
        wallet_liquidity,
    )
    .unwrap()
}

fn position_risk_values(
    ltv: Option<&str>,
    health: Option<&str>,
    reason: Option<RiskRatioReason>,
) -> PositionRiskValues {
    PositionRiskValues::new(
        ExactDecimal::parse("200").unwrap(),
        ExactDecimal::parse("50").unwrap(),
        ExactDecimal::parse("50").unwrap(),
        ExactDecimal::parse("150").unwrap(),
        ExactDecimal::parse("160").unwrap(),
        ExactDecimal::parse("100").unwrap(),
        ltv.map(|value| ExactDecimal::parse(value).unwrap()),
        if ltv.is_none() { reason } else { None },
        ltv.map(|value| ExactDecimal::parse(value).unwrap()),
        health.map(|value| ExactDecimal::parse(value).unwrap()),
        if health.is_none() { reason } else { None },
    )
    .unwrap()
}

fn position_risk(healthy: bool) -> PositionRisk {
    let before = position_risk_values(Some("0.25"), Some("3.2"), None);
    let after = if healthy {
        position_risk_values(Some("0.2"), Some("4"), None)
    } else {
        position_risk_values(None, None, Some(RiskRatioReason::NoDebt))
    };
    PositionRisk::new(before, after)
}

fn position_bounds(min: u64, max: u64) -> QuoteBounds {
    QuoteBounds::new(min, max).unwrap()
}

fn position_fees(network: Option<u64>, rent: u64) -> PositionFeeBreakdown {
    PositionFeeBreakdown::new(network, rent, 0, 0, 0, 0).unwrap()
}

fn position_simulation() -> SimulationReceipt {
    SimulationReceipt::new(
        UnsignedMessage::new(vec![0x80, 1, 2, 3, 4]).unwrap(),
        MessageDigest::from_bytes([1u8; 32]),
        Slot(42),
        SimulationOutcome::passed(Some(120_000)),
        vec![
            SimulatedAccountDiff::new(
                AccountId::new(RESERVE),
                AccountId::new(MARKET),
                7_000,
                7_100,
                vec![1, 2],
                vec![3, 4],
            )
            .unwrap(),
        ],
    )
    .unwrap()
}

fn position_deposit_quote(rent: u64, requested: u64) -> PositionQuote {
    PositionQuote::Deposit(
        PositionDepositQuote::new(
            requested,
            requested,
            requested.saturating_sub(1).max(1),
            6,
            6,
            position_bounds(requested, requested),
            position_target(0, "0", Some(1_000)),
            position_target(198, "0", Some(1_000 - requested.min(1_000))),
            position_fees(Some(5_000), rent),
        )
        .unwrap(),
    )
}

fn position_withdraw_quote(rent: u64, all: bool) -> PositionQuote {
    let requested = if all {
        WithdrawAmount::All
    } else {
        WithdrawAmount::Collateral(CollateralN::new(50).unwrap())
    };
    PositionQuote::Withdraw(
        PositionWithdrawQuote::new(
            requested,
            50,
            90,
            6,
            6,
            position_bounds(80, 100),
            position_target(198, "0", Some(1_000)),
            position_target(148, "0", Some(1_090)),
            position_fees(Some(5_000), rent),
            false,
        )
        .unwrap(),
    )
}

fn position_repay_quote(rent: u64) -> PositionQuote {
    PositionQuote::Repay(
        PositionRepayQuote::new(
            40,
            ExactDecimal::parse("40").unwrap(),
            40,
            0,
            position_bounds(40, 40),
            position_target(198, "100", Some(1_000)),
            position_target(198, "60", Some(960)),
            position_fees(Some(5_000), rent),
        )
        .unwrap(),
    )
}

fn position_borrow_quote(rent: u64) -> PositionQuote {
    PositionQuote::Borrow(
        PositionBorrowQuote::new(
            100,
            103,
            position_bounds(100, 100),
            position_target(198, "0", Some(1_000)),
            position_target(198, "103", Some(1_100)),
            PositionFeeBreakdown::new(Some(5_000), rent, 3, 2, 1, 0).unwrap(),
        )
        .unwrap(),
    )
}

#[allow(clippy::too_many_arguments)]
fn position_report(
    mode: PositionMode,
    status: PositionStatus,
    submitted: Option<bool>,
    signature: Option<SignatureBytes>,
    action: PositionAction,
    obligation: Option<AccountId>,
    quote: Option<PositionQuote>,
    fees: Option<PositionFeeBreakdown>,
    rent: Vec<RentEstimate>,
    risk: Option<PositionRisk>,
    simulation: Option<SimulationReceipt>,
    warnings: Vec<&str>,
    confirmation_digest: Option<ConfirmationDigest>,
    expires_at: Option<Timestamp>,
    error: Option<PositionError>,
    next_action: Option<&str>,
    missing_reasons: Vec<(&str, &str)>,
) -> PositionReport {
    let mut reasons: Vec<PositionFieldReason> = missing_reasons
        .into_iter()
        .map(|(field, reason)| PositionFieldReason::new(field, reason).unwrap())
        .collect();
    let mut seen: std::collections::BTreeSet<String> = reasons
        .iter()
        .map(|entry| entry.field().to_string())
        .collect();
    let mut add_reason = |field: &str, reason: &str| {
        if seen.insert(field.to_string()) {
            reasons.push(PositionFieldReason::new(field, reason).unwrap());
        }
    };
    if obligation.is_none() {
        add_reason("obligation", "no obligation selected");
    }
    if quote.is_none() {
        add_reason("quote", "not available before planning");
    }
    if fees.is_none() {
        add_reason("fees", "not available before planning");
    }
    if rent.is_empty() {
        add_reason("rent", "no rent estimates");
    }
    if risk.is_none() {
        add_reason("risk", "not available before planning");
    }
    if simulation.is_none() {
        add_reason("simulation", "not simulated");
    }
    if signature.is_none() {
        add_reason("signature", "not signed");
    }
    if confirmation_digest.is_none() {
        add_reason("confirmationDigest", "no preview digest");
    }
    if expires_at.is_none() {
        add_reason("expiresAt", "no preview expiry");
    }
    if error.is_none() {
        add_reason("error", "no error");
    }
    PositionReport::new(
        PolicyVersion(POSITION_POLICY_VERSION),
        mode,
        status,
        submitted,
        signature,
        wallet(),
        wallet(),
        AccountId::new(MARKET),
        obligation.clone(),
        action,
        AccountId::new(RESERVE),
        MintId(MINT.to_string()),
        vec![position_meta(AccountId::new(wallet().as_str()), true, true)],
        quote,
        fees,
        rent,
        risk,
        simulation,
        warnings.into_iter().map(str::to_string).collect(),
        confirmation_digest,
        expires_at,
        error,
        next_action.map(str::to_string),
        reasons,
    )
    .unwrap()
}

fn position_fixture_report() -> PositionReport {
    position_report(
        PositionMode::Simulate,
        PositionStatus::Simulated,
        Some(false),
        None,
        PositionAction::repay(40).unwrap(),
        Some(AccountId::new(OBLIGATION)),
        Some(position_repay_quote(0)),
        Some(position_fees(Some(5_000), 0)),
        Vec::new(),
        Some(position_risk(true)),
        Some(position_simulation()),
        vec!["PreviewExpiresIn300Seconds"],
        Some(ConfirmationDigest::from_bytes([0xab; 32])),
        Some(Timestamp::from_millis(1_700_000_300_000)),
        None,
        Some("Confirm with the digest to execute the simulated plan."),
        vec![
            ("signature", "simulation mode never signs or sends"),
            ("error", "simulation succeeded without error"),
            ("rent", "repay does not create accounts"),
        ],
    )
}

fn position_schema() -> serde_json::Value {
    let path = format!(
        "{}/../../../contracts/position/tx-output-v2.schema.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let text =
        std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("read {path}: {error}"));
    serde_json::from_str(&text).unwrap()
}

fn position_fixture_file() -> serde_json::Value {
    let path = format!(
        "{}/../../../fixtures/transactions/position-output.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let text =
        std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("read {path}: {error}"));
    serde_json::from_str(&text).unwrap()
}

fn validate_type(value: &serde_json::Value, expected: &str) -> bool {
    match expected {
        "object" => value.is_object(),
        "array" => value.is_array(),
        "string" => value.is_string(),
        "boolean" => value.is_boolean(),
        "null" => value.is_null(),
        "integer" => value.is_i64() || value.is_u64(),
        "number" => value.is_number(),
        _ => false,
    }
}

fn validate_against_schema(
    value: &serde_json::Value,
    schema: &serde_json::Value,
    root: &serde_json::Value,
) -> Result<(), String> {
    if let Some(reference) = schema.get("$ref").and_then(serde_json::Value::as_str) {
        let name = reference
            .strip_prefix("#/$defs/")
            .ok_or_else(|| format!("unsupported schema ref: {reference}"))?;
        let target = root
            .get("$defs")
            .and_then(|defs| defs.get(name))
            .ok_or_else(|| format!("missing schema definition: {name}"))?;
        return validate_against_schema(value, target, root);
    }
    if let Some(options) = schema.get("allOf").and_then(serde_json::Value::as_array) {
        for option in options {
            validate_against_schema(value, option, root)?;
        }
    }
    if let Some(condition) = schema.get("if") {
        if validate_against_schema(value, condition, root).is_ok() {
            if let Some(then_schema) = schema.get("then") {
                validate_against_schema(value, then_schema, root)?;
            }
        } else if let Some(else_schema) = schema.get("else") {
            validate_against_schema(value, else_schema, root)?;
        }
    }
    if let Some(inner) = schema.get("not") {
        if validate_against_schema(value, inner, root).is_ok() {
            return Err("not branch matched".to_string());
        }
    }
    if let Some(options) = schema.get("oneOf").and_then(serde_json::Value::as_array) {
        let matches = options
            .iter()
            .filter(|option| validate_against_schema(value, option, root).is_ok())
            .count();
        if matches != 1 {
            return Err(format!("oneOf matched {matches} branches"));
        }
    }
    if let Some(options) = schema.get("anyOf").and_then(serde_json::Value::as_array) {
        if !options
            .iter()
            .any(|option| validate_against_schema(value, option, root).is_ok())
        {
            return Err("anyOf matched no branch".to_string());
        }
    }
    if let Some(expected) = schema.get("const") {
        if value != expected {
            return Err(format!("const mismatch: expected {expected}, got {value}"));
        }
    }
    if let Some(options) = schema.get("enum").and_then(serde_json::Value::as_array) {
        if !options.contains(value) {
            return Err(format!("enum mismatch: {value}"));
        }
    }
    if let Some(types) = schema.get("type") {
        let matches = match types {
            serde_json::Value::String(name) => validate_type(value, name),
            serde_json::Value::Array(names) => names
                .iter()
                .filter_map(serde_json::Value::as_str)
                .any(|name| validate_type(value, name)),
            _ => false,
        };
        if !matches {
            return Err(format!("type mismatch: expected {types}, got {value}"));
        }
    }
    if let Some(min) = schema.get("minimum").and_then(serde_json::Value::as_u64) {
        if value.as_u64().is_some_and(|actual| actual < min) {
            return Err(format!("value below minimum {min}"));
        }
    }
    if let Some(min) = schema.get("minLength").and_then(serde_json::Value::as_u64) {
        if value.as_str().is_some_and(|text| (text.len() as u64) < min) {
            return Err(format!("string shorter than minLength {min}"));
        }
    }
    if let Some(required) = schema.get("required").and_then(serde_json::Value::as_array) {
        let object = value
            .as_object()
            .ok_or_else(|| "required applies to non-object".to_string())?;
        for key in required.iter().filter_map(serde_json::Value::as_str) {
            if !object.contains_key(key) {
                return Err(format!("missing required field: {key}"));
            }
        }
    }
    if let Some(properties) = schema
        .get("properties")
        .and_then(serde_json::Value::as_object)
    {
        if let Some(object) = value.as_object() {
            for (key, subschema) in properties {
                if let Some(inner) = object.get(key) {
                    validate_against_schema(inner, subschema, root)
                        .map_err(|error| format!("{key}: {error}"))?;
                }
            }
            if schema.get("additionalProperties") == Some(&serde_json::Value::Bool(false)) {
                for key in object.keys() {
                    if !properties.contains_key(key) {
                        return Err(format!("unexpected additional property: {key}"));
                    }
                }
            }
        }
    }
    if let Some(items) = schema.get("items") {
        if let Some(array) = value.as_array() {
            for (index, item) in array.iter().enumerate() {
                validate_against_schema(item, items, root)
                    .map_err(|error| format!("[{index}]: {error}"))?;
            }
        }
    }
    if let Some(array) = value.as_array() {
        if let Some(min) = schema.get("minItems").and_then(serde_json::Value::as_u64) {
            if (array.len() as u64) < min {
                return Err(format!("array shorter than minItems {min}"));
            }
        }
        if let Some(max) = schema.get("maxItems").and_then(serde_json::Value::as_u64) {
            if (array.len() as u64) > max {
                return Err(format!("array longer than maxItems {max}"));
            }
        }
        if let Some(contains) = schema.get("contains") {
            let min = schema
                .get("minContains")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(1);
            let matches = array
                .iter()
                .filter(|item| validate_against_schema(item, contains, root).is_ok())
                .count() as u64;
            if matches < min {
                return Err(format!("contains matched {matches} < {min}"));
            }
        }
    }
    Ok(())
}

fn position_rendered(report: &PositionReport, mode: OutputMode) -> RenderedOutput {
    match PositionReportProjectionTask::run(report, mode) {
        ProcessResult::Completed(rendered) => rendered,
        other => panic!("expected completed position projection, got {other:?}"),
    }
}

fn assert_sensitive_scan_free(content: &str) {
    let lowered = content.to_ascii_lowercase();
    for marker in [
        "private key",
        "begin private",
        "begin openssh",
        "seed phrase",
        "passphrase",
        "keychain",
        "uniclaviger_signer_socket",
        "uniclaviger_rpc_url",
        "http://",
        "https://",
        "api-key=",
        "authorization:",
    ] {
        assert!(
            !lowered.contains(marker),
            "output leaked sensitive marker {marker:?}: {content}"
        );
    }
}

#[test]
fn position_output_matches_fixture_and_schema_for_simulated_repay() {
    let report = position_fixture_report();
    let schema = position_schema();
    let fixture = position_fixture_file();
    validate_against_schema(&fixture, &schema, &schema).unwrap();

    let json = position_rendered(&report, OutputMode::Json);
    let value: serde_json::Value = serde_json::from_str(&json.content).unwrap();
    assert_eq!(value, fixture);
    validate_against_schema(&value, &schema, &schema).unwrap();
    assert_eq!(value["schemaVersion"], "tx-output/v2");
    assert_eq!(value["mode"], "simulate");
    assert_eq!(value["status"], "simulated");
    assert_eq!(value["command"], "repay");
    assert_eq!(value["submitted"], false);
    assert_eq!(value["signature"], serde_json::Value::Null);
    assert_eq!(
        value["amount"],
        serde_json::json!({"unit":"liquidity-base-units","value":"40"})
    );
    assert_eq!(value["quote"]["before"]["debt"], "100");
    assert_eq!(value["quote"]["after"]["debt"], "60");
    assert_eq!(value["quote"]["actualDebit"], "40");
    assert_eq!(value["fees"]["networkFeeLamports"], "5000");
    assert_eq!(value["fees"]["rentLamports"], "0");
    assert_eq!(value["totalRentLamports"], "0");
    assert_eq!(value["risk"]["before"]["ltv"], "0.25");
    assert_eq!(value["risk"]["after"]["health"], "4");
    assert_eq!(value["simulation"]["slot"], "42");
    assert_eq!(value["confirmationDigest"], "ab".repeat(32));
    assert_eq!(value["expiresAt"], "2023-11-14T22:18:20.000Z");
    assert_eq!(value["error"], serde_json::Value::Null);
    assert_eq!(
        value["nextAction"],
        "Confirm with the digest to execute the simulated plan."
    );
    assert!(
        value["missingReasons"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["field"] == "signature")
    );

    let text = position_rendered(&report, OutputMode::Text);
    assert!(text.content.contains("Schema version: tx-output/v2"));
    assert!(text.content.contains("Mode: simulate"));
    assert!(text.content.contains("Status: simulated"));
    assert!(text.content.contains("Quote: kind=repay requestedCap=40"));
    assert!(
        text.content
            .contains("Signature: null (simulation mode never signs or sends)")
    );
    assert!(text.content.contains("Confirmation digest: abab"));
    assert!(
        text.content
            .contains("Expires at: 2023-11-14T22:18:20.000Z")
    );
    assert_sensitive_scan_free(&text.content);
    assert_sensitive_scan_free(&json.content);
    assert_eq!(position_report_exit_code(&report), 0);
}

#[test]
fn position_output_preserves_exact_large_amounts_and_stringifies_quantities() {
    let large: u64 = 9_007_199_254_740_993;
    let upper = MAX_POSITION_AMOUNT;
    for value in [large, upper] {
        let quote = PositionQuote::Deposit(
            PositionDepositQuote::new(
                value,
                value,
                1,
                6,
                6,
                position_bounds(value, value),
                position_target(0, "0", Some(value)),
                position_target(1, "0", None),
                position_fees(Some(5_000), 0),
            )
            .unwrap(),
        );
        let report = position_report(
            PositionMode::Simulate,
            PositionStatus::Simulated,
            Some(false),
            None,
            PositionAction::deposit(value).unwrap(),
            Some(AccountId::new(OBLIGATION)),
            Some(quote),
            Some(position_fees(Some(5_000), 0)),
            Vec::new(),
            Some(position_risk(true)),
            Some(position_simulation()),
            Vec::new(),
            Some(ConfirmationDigest::from_bytes([3u8; 32])),
            Some(Timestamp::from_millis(1_700_000_300_000)),
            None,
            Some("Confirm with the digest to execute."),
            vec![],
        );
        let json = position_rendered(&report, OutputMode::Json);
        let value_json: serde_json::Value = serde_json::from_str(&json.content).unwrap();
        assert_eq!(value_json["amount"]["value"], value.to_string());
        assert_eq!(value_json["action"]["deposit"], value.to_string());
        assert_eq!(value_json["quote"]["requestedLiquidity"], value.to_string());
        assert_eq!(
            value_json["quote"]["before"]["walletLiquidity"],
            value.to_string()
        );
        assert!(value_json["amount"]["value"].is_string());
        assert!(value_json["quote"]["requestedLiquidity"].is_string());
        let parsed: PositionReport =
            serde_json::from_str(&serde_json::to_string(&report).unwrap()).unwrap();
        assert_eq!(parsed, report);
        let text = position_rendered(&report, OutputMode::Text);
        assert!(text.content.contains(&value.to_string()));
        assert_sensitive_scan_free(&json.content);
        assert_sensitive_scan_free(&text.content);
    }
}

#[test]
fn position_output_covers_all_statuses_text_json_schema_and_exit_codes() {
    let schema = position_schema();
    let rent = vec![RentEstimate::new(2_000_000, 3_344, Slot(42)).unwrap()];
    let action = PositionAction::deposit(100).unwrap();
    let quote = position_deposit_quote(2_000_000, 100);
    let fees = position_fees(Some(5_000), 2_000_000);
    let digest = ConfirmationDigest::from_bytes([4u8; 32]);
    let signature = SignatureBytes::from_bytes([5u8; 64]);
    let expiry = Some(Timestamp::from_millis(1_700_000_300_000));
    let obligation = Some(AccountId::new(OBLIGATION));
    let simulation = Some(position_simulation());
    let risk = Some(position_risk(true));

    let simulated = position_report(
        PositionMode::Simulate,
        PositionStatus::Simulated,
        Some(false),
        None,
        action,
        obligation.clone(),
        Some(quote.clone()),
        Some(fees),
        rent.clone(),
        risk.clone(),
        simulation.clone(),
        vec!["DepositRoundsDown"],
        Some(digest),
        expiry,
        None,
        Some("Confirm with the digest to execute."),
        vec![],
    );
    let confirmed = position_report(
        PositionMode::Execute(digest),
        PositionStatus::Confirmed,
        Some(true),
        Some(signature),
        action,
        obligation.clone(),
        Some(quote),
        Some(fees),
        rent,
        risk.clone(),
        simulation.clone(),
        vec![],
        Some(digest),
        expiry,
        None,
        Some("Record the confirmed result."),
        vec![],
    );
    let refused = position_report(
        PositionMode::Simulate,
        PositionStatus::Refused,
        Some(false),
        None,
        action,
        None,
        None,
        None,
        Vec::new(),
        None,
        None,
        vec![],
        None,
        None,
        Some(PositionError::NoDebt),
        None,
        vec![
            ("obligation", "no obligation selected"),
            ("quote", "refused before planning"),
            ("fees", "refused before planning"),
            ("risk", "refused before planning"),
            ("simulation", "refused before simulation"),
            ("signature", "refused before signing"),
            ("confirmationDigest", "no preview created"),
            ("expiresAt", "no preview created"),
        ],
    );
    let simulation_failed = position_report(
        PositionMode::Simulate,
        PositionStatus::SimulationFailed,
        Some(false),
        None,
        action,
        obligation.clone(),
        Some(position_deposit_quote(0, 100)),
        Some(position_fees(Some(5_000), 0)),
        Vec::new(),
        risk.clone(),
        None,
        vec!["SimulationFailed"],
        None,
        None,
        Some(PositionError::from_write(WriteErrorCode::SimulationFailed)),
        Some("Resolve the simulation failure and preview again."),
        vec![],
    );
    let needs_preview = position_report(
        PositionMode::Simulate,
        PositionStatus::NeedsPreview,
        Some(false),
        None,
        action,
        obligation.clone(),
        Some(position_deposit_quote(0, 100)),
        Some(position_fees(Some(5_000), 0)),
        Vec::new(),
        risk.clone(),
        simulation,
        vec!["PreviewUnavailable"],
        None,
        None,
        Some(PositionError::PreviewUnavailable),
        Some("Run a fresh simulation preview and confirm its digest."),
        vec![
            ("confirmationDigest", "preview could not be persisted"),
            ("expiresAt", "preview could not be persisted"),
        ],
    );
    let failed = position_report(
        PositionMode::Execute(digest),
        PositionStatus::Failed,
        Some(true),
        Some(signature),
        action,
        obligation.clone(),
        Some(position_deposit_quote(0, 100)),
        Some(position_fees(Some(5_000), 0)),
        Vec::new(),
        risk.clone(),
        None,
        vec!["OnChainFailure"],
        Some(digest),
        expiry,
        Some(PositionError::from_write(WriteErrorCode::SubmitRejected)),
        Some("Inspect the transaction status before deciding."),
        vec![],
    );
    let rejected = position_report(
        PositionMode::Execute(digest),
        PositionStatus::Rejected,
        Some(false),
        None,
        action,
        obligation.clone(),
        Some(position_deposit_quote(0, 100)),
        Some(position_fees(Some(5_000), 0)),
        Vec::new(),
        risk.clone(),
        None,
        vec!["RpcRejected"],
        Some(digest),
        expiry,
        Some(PositionError::from_write(WriteErrorCode::SubmitRejected)),
        Some("Inspect the rejection reason and preview again."),
        vec![],
    );
    let unknown = position_report(
        PositionMode::Execute(digest),
        PositionStatus::Unknown,
        None,
        Some(signature),
        action,
        obligation.clone(),
        Some(position_deposit_quote(0, 100)),
        Some(position_fees(Some(5_000), 0)),
        Vec::new(),
        risk,
        None,
        vec!["CheckSignatureStatus"],
        Some(digest),
        expiry,
        Some(PositionError::from_write(WriteErrorCode::SubmitUnknown)),
        None,
        vec![],
    );

    let cases = [
        (simulated, "simulate", "simulated", 0),
        (confirmed, "execute", "confirmed", 0),
        (refused, "simulate", "refused", 1),
        (simulation_failed, "simulate", "simulation_failed", 1),
        (needs_preview, "simulate", "needs_preview", 1),
        (failed, "execute", "failed", 1),
        (rejected, "execute", "rejected", 1),
        (unknown, "execute", "unknown", 1),
    ];
    for (report, mode, status, exit_code) in cases {
        assert_eq!(position_report_exit_code(&report), exit_code, "{status}");
        let json = position_rendered(&report, OutputMode::Json);
        let value: serde_json::Value = serde_json::from_str(&json.content).unwrap();
        validate_against_schema(&value, &schema, &schema)
            .unwrap_or_else(|error| panic!("schema rejected {status}: {error}\n{value:#}"));
        assert_eq!(value["schemaVersion"], "tx-output/v2");
        assert_eq!(value["mode"], mode);
        assert_eq!(value["status"], status);
        assert_eq!(value["command"], "deposit-collateral");
        assert_eq!(value["network"], "mainnet-beta");
        assert_eq!(value["wallet"], WALLET);
        assert_eq!(value["expectedSigner"], WALLET);
        assert_eq!(value["market"], MARKET);
        assert_eq!(value["reserve"], RESERVE);
        assert_eq!(value["mint"], MINT);
        assert!(value.get("submitted").is_some());
        assert!(value.get("signature").is_some());
        assert!(value.get("error").is_some());
        assert!(value.get("nextAction").is_some());
        if status == "unknown" {
            assert_eq!(value["submitted"], serde_json::Value::Null);
            assert!(value["signature"].is_string());
            assert_eq!(value["error"], "SubmitUnknown");
            assert!(!value["nextAction"].as_str().unwrap().is_empty());
        }
        if status == "confirmed" || status == "failed" {
            assert_eq!(value["submitted"], true);
            assert!(value["signature"].is_string());
        }
        if status == "refused" {
            assert_eq!(value["error"], "NoDebt");
            assert_eq!(value["nextAction"], PositionError::NoDebt.next_action());
            assert_eq!(value["obligation"], serde_json::Value::Null);
            assert_eq!(value["quote"], serde_json::Value::Null);
            assert_eq!(value["risk"], serde_json::Value::Null);
            assert_eq!(value["simulation"], serde_json::Value::Null);
            assert_eq!(value["confirmationDigest"], serde_json::Value::Null);
            assert_eq!(value["expiresAt"], serde_json::Value::Null);
        }
        assert_sensitive_scan_free(&json.content);

        let text = position_rendered(&report, OutputMode::Text);
        assert!(text.content.contains("Schema version: tx-output/v2"));
        assert!(text.content.contains(&format!("Mode: {mode}")));
        assert!(text.content.contains(&format!("Status: {status}")));
        assert!(text.content.contains("Next action: "));
        assert!(text.content.ends_with('\n'));
        assert_eq!(text.content.matches("Schema version:").count(), 1);
        assert_sensitive_scan_free(&text.content);
    }
}

#[test]
fn position_output_projects_null_reasons_and_error_next_action() {
    let report = position_report(
        PositionMode::Simulate,
        PositionStatus::Refused,
        Some(false),
        None,
        PositionAction::deposit(100).unwrap(),
        None,
        None,
        None,
        Vec::new(),
        None,
        None,
        vec![],
        None,
        None,
        Some(PositionError::NoDebt),
        None,
        vec![
            ("obligation", "no obligation selected"),
            ("quote", "refused before planning"),
            ("fees", "refused before planning"),
            ("risk", "refused before planning"),
            ("simulation", "refused before simulation"),
            ("signature", "refused before signing"),
            ("confirmationDigest", "no preview created"),
            ("expiresAt", "no preview created"),
        ],
    );
    let json = position_rendered(&report, OutputMode::Json);
    let value: serde_json::Value = serde_json::from_str(&json.content).unwrap();
    assert_eq!(value["quote"], serde_json::Value::Null);
    assert_eq!(value["nextAction"], PositionError::NoDebt.next_action());
    assert_eq!(value["missingReasons"].as_array().unwrap().len(), 9);
    assert!(
        value["missingReasons"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["field"] == "rent")
    );
    assert_eq!(
        value["missingReasons"][0],
        serde_json::json!({"field":"obligation","reason":"no obligation selected"})
    );
    let text = position_rendered(&report, OutputMode::Text);
    assert!(
        text.content
            .contains("Obligation: null (no obligation selected)")
    );
    assert!(
        text.content
            .contains("Quote: null (refused before planning)")
    );
    assert!(text.content.contains("Rent: none (no rent estimates)"));
    assert!(
        text.content
            .contains("Fees: null (refused before planning)")
    );
    assert!(
        text.content
            .contains("Risk: null (refused before planning)")
    );
    assert!(
        text.content
            .contains("Simulation: null (refused before simulation)")
    );
    assert!(
        text.content
            .contains("Signature: null (refused before signing)")
    );
    assert!(
        text.content
            .contains("Confirmation digest: null (no preview created)")
    );
    assert!(
        text.content
            .contains("Expires at: null (no preview created)")
    );
    assert!(
        text.content
            .contains("Next action: Adjust the requested amount or position and preview again.")
    );
    assert!(text.content.contains("Missing field reasons:"));
    assert!(!text.content.contains("value=0 ("));
    assert_sensitive_scan_free(&json.content);
    assert_sensitive_scan_free(&text.content);
}

#[test]
fn position_output_withholds_sensitive_material_in_text_and_json() {
    for warning in [
        "https://user:pass@rpc.example/path?api-key=topsecret",
        "PRIVATE KEY material",
        "wallet passphrase material",
        "/tmp/uniclaviger-signer.sock socket",
    ] {
        let report = position_report(
            PositionMode::Simulate,
            PositionStatus::Simulated,
            Some(false),
            None,
            PositionAction::repay(40).unwrap(),
            Some(AccountId::new(OBLIGATION)),
            Some(position_repay_quote(0)),
            Some(position_fees(Some(5_000), 0)),
            Vec::new(),
            Some(position_risk(true)),
            Some(position_simulation()),
            vec![warning],
            Some(ConfirmationDigest::from_bytes([0xab; 32])),
            Some(Timestamp::from_millis(1_700_000_300_000)),
            None,
            Some("Confirm with the digest to execute."),
            vec![],
        );
        for mode in [OutputMode::Text, OutputMode::Json] {
            let outcome = PositionReportProjectionTask::run(&report, mode);
            match outcome {
                ProcessResult::Refused(error) => {
                    assert_eq!(error.code, SafeErrorCode::SensitiveInput);
                    assert!(!error.message.contains("topsecret"));
                    assert!(!error.message.contains("PRIVATE KEY"));
                    assert!(!error.message.contains("passphrase"));
                }
                other => panic!("expected sensitive output refusal, got {other:?}"),
            }
        }
    }
}

#[test]
fn v1_write_projection_source_stays_v1_only_and_v2_lives_in_position_output() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let v1 = std::fs::read_to_string(root.join("src/render/write.rs")).unwrap();
    assert_eq!(WRITE_OUTPUT_SCHEMA_VERSION, "tx-output/v1");
    assert!(v1.contains("tx-preview/v1"));
    assert!(!v1.contains("tx-output/v2"));
    assert!(!v1.contains("PositionReport"));
    assert!(!v1.contains("position_input"));
    let v2 = std::fs::read_to_string(root.join("src/position_output.rs")).unwrap();
    assert!(v2.contains("tx-output/v2"));
    assert!(!v2.contains("tx-output/v1"));
    assert!(!v2.contains("tx-preview/v1"));
    let input = std::fs::read_to_string(root.join("src/position_input.rs")).unwrap();
    assert!(input.contains("--simulate-only"));
    assert!(input.contains("--execute"));
    assert!(input.contains("--confirm-digest"));
    assert!(input.contains("UNICLAVIGER_RPC_URL"));
    // Read-only query/binding output stays on cli-output/v1 and never picks
    // up the position-management v2 schema.
    assert_eq!(
        uniclaviger_data::positions::JSON_SCHEMA_VERSION,
        "cli-output/v1"
    );
    let query_render = std::fs::read_to_string(root.join("src/render.rs")).unwrap();
    assert!(query_render.contains("report.schema_version.as_str()"));
    assert!(!query_render.contains("tx-output/v2"));
    assert!(!query_render.contains("PositionReport"));
}

#[test]
fn position_output_projects_withdraw_all_collateral_and_borrow_quote_shapes() {
    let schema = position_schema();
    let digest = ConfirmationDigest::from_bytes([6u8; 32]);
    let expiry = Some(Timestamp::from_millis(1_700_000_300_000));
    let obligation = Some(AccountId::new(OBLIGATION));
    let cases = [
        (
            PositionAction::withdraw_all(),
            position_withdraw_quote(0, true),
            serde_json::json!({"withdraw":"all"}),
            serde_json::json!({"unit":"all-collateral","value":null}),
            serde_json::json!({"kind":"withdraw","requested":"all"}),
        ),
        (
            PositionAction::withdraw_collateral(50).unwrap(),
            position_withdraw_quote(0, false),
            serde_json::json!({"withdraw":{"collateral":"50"}}),
            serde_json::json!({"unit":"collateral-base-units","value":"50"}),
            serde_json::json!({"kind":"withdraw","requested":{"collateral":"50"}}),
        ),
        (
            PositionAction::borrow(100).unwrap(),
            position_borrow_quote(0),
            serde_json::json!({"borrow":"100"}),
            serde_json::json!({"unit":"liquidity-base-units","value":"100"}),
            serde_json::json!({"kind":"borrow","requestedNetLiquidity":"100","grossLiquidity":"103"}),
        ),
    ];
    for (action, quote, expected_action, expected_amount, expected_quote) in cases {
        let fees = quote.fees();
        let report = position_report(
            PositionMode::Simulate,
            PositionStatus::Simulated,
            Some(false),
            None,
            action,
            obligation.clone(),
            Some(quote),
            Some(fees),
            Vec::new(),
            Some(position_risk(true)),
            Some(position_simulation()),
            Vec::new(),
            Some(digest),
            expiry,
            None,
            Some("Confirm with the digest to execute."),
            vec![],
        );
        let json = position_rendered(&report, OutputMode::Json);
        let value: serde_json::Value = serde_json::from_str(&json.content).unwrap();
        validate_against_schema(&value, &schema, &schema).unwrap();
        assert_eq!(value["action"], expected_action);
        assert_eq!(value["amount"], expected_amount);
        if let (Some(actual), Some(expected)) =
            (value["quote"].as_object(), expected_quote.as_object())
        {
            for (key, expected_value) in expected {
                assert_eq!(actual.get(key), Some(expected_value), "quote.{key}");
            }
        } else {
            panic!("expected object quote: {value:#}");
        }
        let text = position_rendered(&report, OutputMode::Text);
        assert!(text.content.contains("Status: simulated"));
        assert_sensitive_scan_free(&json.content);
        assert_sensitive_scan_free(&text.content);
    }
}

// ---------------------------------------------------------------------------
// T26 projection/delivery: early refusal, schema negatives and injection
// ---------------------------------------------------------------------------

fn t26_early_refusal_without_wallet_or_mint() -> PositionReport {
    let error = PositionError::SnapshotIncomplete;
    PositionReport::early_refusal(
        PolicyVersion(POSITION_POLICY_VERSION),
        PositionCommand::Repay,
        PositionMode::Simulate,
        None,
        None,
        Some(AccountId::new(MARKET)),
        None,
        Some(PositionAction::repay(40).unwrap()),
        Some(AccountId::new(RESERVE)),
        None,
        vec!["EarlyRefusalBeforePlan".to_string()],
        error,
        Some(error.next_action().to_string()),
        vec![
            PositionFieldReason::new("wallet", "wallet was not resolved").unwrap(),
            PositionFieldReason::new("expectedSigner", "signer was not resolved").unwrap(),
            PositionFieldReason::new("obligation", "no obligation selected").unwrap(),
            PositionFieldReason::new("mint", "mint was not read").unwrap(),
            PositionFieldReason::new("accounts", "no plan accounts").unwrap(),
            PositionFieldReason::new("quote", "refused before planning").unwrap(),
            PositionFieldReason::new("fees", "refused before planning").unwrap(),
            PositionFieldReason::new("rent", "refused before planning").unwrap(),
            PositionFieldReason::new("risk", "refused before planning").unwrap(),
            PositionFieldReason::new("simulation", "refused before simulation").unwrap(),
            PositionFieldReason::new("signature", "refused before signing").unwrap(),
            PositionFieldReason::new("confirmationDigest", "refused before preview").unwrap(),
            PositionFieldReason::new("expiresAt", "refused before preview").unwrap(),
        ],
    )
    .unwrap()
}

fn t26_early_refusal_before_any_identity() -> PositionReport {
    let error = PositionError::ExecutionDisabled;
    PositionReport::early_refusal(
        PolicyVersion(POSITION_POLICY_VERSION),
        PositionCommand::Borrow,
        PositionMode::Simulate,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        Vec::new(),
        error,
        Some(error.next_action().to_string()),
        vec![
            PositionFieldReason::new("wallet", "wallet was not resolved").unwrap(),
            PositionFieldReason::new("expectedSigner", "signer was not resolved").unwrap(),
            PositionFieldReason::new("market", "market was not resolved").unwrap(),
            PositionFieldReason::new("obligation", "no obligation selected").unwrap(),
            PositionFieldReason::new("action", "action was not resolved").unwrap(),
            PositionFieldReason::new("amount", "no amount before planning").unwrap(),
            PositionFieldReason::new("reserve", "reserve was not resolved").unwrap(),
            PositionFieldReason::new("mint", "mint was not read").unwrap(),
            PositionFieldReason::new("accounts", "no plan accounts").unwrap(),
            PositionFieldReason::new("quote", "refused before planning").unwrap(),
            PositionFieldReason::new("fees", "refused before planning").unwrap(),
            PositionFieldReason::new("rent", "refused before planning").unwrap(),
            PositionFieldReason::new("risk", "refused before planning").unwrap(),
            PositionFieldReason::new("simulation", "refused before simulation").unwrap(),
            PositionFieldReason::new("signature", "refused before signing").unwrap(),
            PositionFieldReason::new("confirmationDigest", "refused before preview").unwrap(),
            PositionFieldReason::new("expiresAt", "refused before preview").unwrap(),
        ],
    )
    .unwrap()
}

fn t26_null_or_empty_fields(value: &serde_json::Value) -> Vec<String> {
    let mut fields = Vec::new();
    for field in [
        "wallet",
        "expectedSigner",
        "market",
        "obligation",
        "action",
        "reserve",
        "mint",
        "amount",
        "quote",
        "fees",
        "risk",
        "simulation",
        "signature",
        "confirmationDigest",
        "expiresAt",
        "nextAction",
        "error",
    ] {
        if value[field].is_null() {
            fields.push(field.to_string());
        }
    }
    if value["accounts"].as_array().is_some_and(Vec::is_empty) {
        fields.push("accounts".to_string());
    }
    if value["rent"].as_array().is_some_and(Vec::is_empty) {
        fields.push("rent".to_string());
    }
    fields.sort();
    fields
}

fn t26_missing_reason_fields(value: &serde_json::Value) -> Vec<String> {
    let mut fields: Vec<String> = value["missingReasons"]
        .as_array()
        .expect("missingReasons array")
        .iter()
        .map(|entry| entry["field"].as_str().expect("reason field").to_string())
        .collect();
    fields.sort();
    fields
}

#[test]
fn t26_early_refusal_projects_complete_report_with_null_identity_and_unique_reasons() {
    let schema = position_schema();

    // Counterexamples first: null planned identity, missing reason, duplicate
    // reason and early refusal carrying plan data are rejected.
    let fixture = position_fixture_file();
    validate_against_schema(&fixture, &schema, &schema).unwrap();
    let mut planned_null_wallet = fixture.clone();
    planned_null_wallet["wallet"] = serde_json::Value::Null;
    assert!(validate_against_schema(&planned_null_wallet, &schema, &schema).is_err());

    let early = t26_early_refusal_without_wallet_or_mint();
    let early_json = position_rendered(&early, OutputMode::Json);
    let early_value: serde_json::Value = serde_json::from_str(&early_json.content).unwrap();
    validate_against_schema(&early_value, &schema, &schema).unwrap();

    let mut missing_reason = early_value.clone();
    missing_reason["missingReasons"]
        .as_array_mut()
        .unwrap()
        .retain(|entry| entry["field"] != "wallet");
    assert!(validate_against_schema(&missing_reason, &schema, &schema).is_err());
    assert!(serde_json::from_value::<PositionReport>(missing_reason).is_err());

    let mut duplicate_reason = early_value.clone();
    duplicate_reason["missingReasons"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({"field": "wallet", "reason": "duplicate reason"}));
    assert!(serde_json::from_value::<PositionReport>(duplicate_reason).is_err());

    let mut smuggled_plan = early_value.clone();
    smuggled_plan["quote"] = fixture["quote"].clone();
    assert!(serde_json::from_value::<PositionReport>(smuggled_plan).is_err());

    // Positive early refusal without wallet/mint: every unknown field is null
    // or empty, each has exactly one missing reason, and both text/JSON agree.
    assert_eq!(early.status(), PositionStatus::Refused);
    assert_eq!(early.variant(), PositionReportVariant::EarlyRefusal);
    assert_eq!(position_report_exit_code(&early), 1);
    assert_eq!(early_value["schemaVersion"], "tx-output/v2");
    assert_eq!(early_value["command"], "repay");
    assert_eq!(early_value["mode"], "simulate");
    assert_eq!(early_value["status"], "refused");
    assert_eq!(early_value["submitted"], false);
    assert_eq!(early_value["error"], "SnapshotIncomplete");
    for field in [
        "wallet",
        "expectedSigner",
        "obligation",
        "mint",
        "amount",
        "quote",
        "fees",
        "risk",
        "simulation",
        "signature",
        "confirmationDigest",
        "expiresAt",
    ] {
        if field == "amount" {
            // Action is present, so amount is derived from it.
            continue;
        }
        assert_eq!(early_value[field], serde_json::Value::Null, "{field}");
    }
    assert!(early_value["action"].is_object());
    assert_eq!(
        early_value["amount"],
        serde_json::json!({"unit":"liquidity-base-units","value":"40"})
    );
    assert_eq!(early_value["accounts"], serde_json::json!([]));
    assert_eq!(early_value["rent"], serde_json::json!([]));
    let reason_fields = t26_missing_reason_fields(&early_value);
    let null_fields = t26_null_or_empty_fields(&early_value);
    assert_eq!(reason_fields, null_fields);
    let unique: std::collections::BTreeSet<_> = reason_fields.iter().collect();
    assert_eq!(unique.len(), reason_fields.len());

    let text = position_rendered(&early, OutputMode::Text);
    assert_eq!(text.content.matches("Schema version:").count(), 1);
    assert!(text.content.contains("Schema version: tx-output/v2"));
    assert!(text.content.contains("Command: repay"));
    assert!(text.content.contains("Status: refused"));
    assert!(text.content.contains("Submitted: false"));
    assert!(
        text.content
            .contains("Wallet: null (wallet was not resolved)")
    );
    assert!(
        text.content
            .contains("Expected signer: null (signer was not resolved)")
    );
    assert!(
        text.content
            .contains("Obligation: null (no obligation selected)")
    );
    assert!(text.content.contains("Mint: null (mint was not read)"));
    assert!(text.content.contains("Accounts: null (no plan accounts)"));
    assert!(
        text.content
            .contains("Quote: null (refused before planning)")
    );
    assert!(
        text.content
            .contains("Rent: none (refused before planning)")
    );
    assert!(
        text.content
            .contains("Signature: null (refused before signing)")
    );
    assert!(
        text.content
            .contains("Confirmation digest: null (refused before preview)")
    );
    assert!(
        text.content
            .contains("Expires at: null (refused before preview)")
    );
    assert!(text.content.contains(&format!(
        "Next action: {}",
        PositionError::SnapshotIncomplete.next_action()
    )));
    assert_sensitive_scan_free(&text.content);
    assert_sensitive_scan_free(&early_json.content);

    // A refusal before any identity exists still projects complete JSON/text
    // without pretending any address, action or amount is known.
    let before_any = t26_early_refusal_before_any_identity();
    let before_json = position_rendered(&before_any, OutputMode::Json);
    let before_value: serde_json::Value = serde_json::from_str(&before_json.content).unwrap();
    validate_against_schema(&before_value, &schema, &schema).unwrap();
    assert_eq!(before_value["command"], "borrow");
    assert_eq!(before_value["status"], "refused");
    for field in [
        "wallet",
        "expectedSigner",
        "market",
        "obligation",
        "action",
        "reserve",
        "mint",
        "amount",
        "quote",
        "fees",
        "risk",
        "simulation",
        "signature",
        "confirmationDigest",
        "expiresAt",
    ] {
        assert_eq!(before_value[field], serde_json::Value::Null, "{field}");
    }
    assert_eq!(
        t26_missing_reason_fields(&before_value),
        t26_null_or_empty_fields(&before_value)
    );
    assert_eq!(position_report_exit_code(&before_any), 1);
    let before_text = position_rendered(&before_any, OutputMode::Text);
    for expected in [
        "Market: null (market was not resolved)",
        "Action: null (action was not resolved)",
        "Reserve: null (reserve was not resolved)",
        "Amount: null (no amount before planning)",
        "Status: refused",
        PositionError::ExecutionDisabled.next_action(),
    ] {
        assert!(
            before_text.content.contains(expected),
            "missing {expected:?} in:\n{}",
            before_text.content
        );
    }
    assert_sensitive_scan_free(&before_text.content);
    assert_sensitive_scan_free(&before_json.content);
}

#[test]
fn t26_early_refusal_uses_position_task_result_code_without_text_parsing() {
    let failure = PositionTaskResult::<PositionPlan>::Failed(PositionFailure::new(
        PositionError::SnapshotIncomplete,
    ));
    let failure = failure.failure().expect("typed failure");
    assert_eq!(failure.code(), "SnapshotIncomplete");
    assert_eq!(failure.error(), PositionError::SnapshotIncomplete);
    let report = PositionReport::early_refusal(
        PolicyVersion(POSITION_POLICY_VERSION),
        PositionCommand::Borrow,
        PositionMode::Simulate,
        None,
        None,
        Some(AccountId::new(MARKET)),
        None,
        Some(PositionAction::borrow(100).unwrap()),
        Some(AccountId::new(RESERVE)),
        None,
        Vec::new(),
        failure.error(),
        Some(failure.next_action().to_string()),
        vec![
            PositionFieldReason::new("wallet", "wallet was not resolved").unwrap(),
            PositionFieldReason::new("expectedSigner", "signer was not resolved").unwrap(),
            PositionFieldReason::new("obligation", "no obligation selected").unwrap(),
            PositionFieldReason::new("mint", "mint was not read").unwrap(),
            PositionFieldReason::new("accounts", "no plan accounts").unwrap(),
            PositionFieldReason::new("quote", "refused before planning").unwrap(),
            PositionFieldReason::new("fees", "refused before planning").unwrap(),
            PositionFieldReason::new("rent", "refused before planning").unwrap(),
            PositionFieldReason::new("risk", "refused before planning").unwrap(),
            PositionFieldReason::new("simulation", "refused before simulation").unwrap(),
            PositionFieldReason::new("signature", "refused before signing").unwrap(),
            PositionFieldReason::new("confirmationDigest", "refused before preview").unwrap(),
            PositionFieldReason::new("expiresAt", "refused before preview").unwrap(),
        ],
    )
    .unwrap();
    let json = position_rendered(&report, OutputMode::Json);
    let value: serde_json::Value = serde_json::from_str(&json.content).unwrap();
    assert_eq!(value["error"], failure.code());
    assert_eq!(value["nextAction"], failure.next_action());
    assert_eq!(value["action"], serde_json::json!({"borrow":"100"}));
    assert_eq!(value["amount"]["unit"], "liquidity-base-units");
    assert_eq!(value["amount"]["value"], "100");
    assert_eq!(position_report_exit_code(&report), 1);
}

#[derive(Clone)]
struct DeliveryTerminal {
    fail_stderr: bool,
    fail_before_write: bool,
    partial_write: bool,
    output_calls: usize,
    stdout_attempts: Vec<String>,
    stderr: Vec<String>,
    stderr_calls: usize,
}

impl DeliveryTerminal {
    fn new() -> Self {
        Self {
            fail_stderr: false,
            fail_before_write: false,
            partial_write: false,
            output_calls: 0,
            stdout_attempts: Vec::new(),
            stderr: Vec::new(),
            stderr_calls: 0,
        }
    }
}

impl TerminalIo for DeliveryTerminal {
    fn write_prompt(&mut self, prompt: &str) -> Result<(), SafeError> {
        self.stderr_calls += 1;
        if self.fail_stderr {
            return Err(SafeError::new(
                SafeErrorCode::OutputFailed,
                "terminal prompt could not be written",
            ));
        }
        self.stderr.push(prompt.to_string());
        Ok(())
    }

    fn read_line(&mut self) -> Result<Option<String>, SafeError> {
        Ok(None)
    }

    fn write_output(&mut self, content: &str) -> Result<(), SafeError> {
        self.output_calls += 1;
        if self.fail_before_write {
            return Err(SafeError::new(
                SafeErrorCode::OutputFailed,
                "terminal output could not be written",
            ));
        }
        if self.partial_write {
            let mid = content.len() / 2;
            let boundary = content
                .char_indices()
                .map(|(index, _)| index)
                .find(|index| *index >= mid)
                .unwrap_or(content.len());
            self.stdout_attempts.push(content[..boundary].to_string());
            return Err(SafeError::new(
                SafeErrorCode::OutputFailed,
                "terminal output could not be written",
            ));
        }
        self.stdout_attempts.push(content.to_string());
        Ok(())
    }
}

struct DeliveryOutcome {
    reported: bool,
    rendered: Option<RenderedOutput>,
    output_written: bool,
    diagnostic_calls: usize,
}

fn t26_attempt_delivery(
    report: &PositionReport,
    mode: OutputMode,
    terminal: &mut DeliveryTerminal,
) -> DeliveryOutcome {
    let projected = PositionReportProjectionTask::run(report, mode);
    match projected {
        ProcessResult::Completed(rendered) => {
            let written = OutputWriteTask::new(terminal).run(&rendered);
            if written.result == ProcessResult::Completed(())
                && written.terminal == output_write_flow::State::Written
            {
                DeliveryOutcome {
                    reported: true,
                    rendered: Some(rendered),
                    output_written: true,
                    diagnostic_calls: 0,
                }
            } else {
                // Sealed-report delivery failure: one safe diagnostic line on
                // the independent channel, never report contents.
                let _ = terminal.write_prompt("position report output failed\n");
                DeliveryOutcome {
                    reported: false,
                    rendered: Some(rendered),
                    output_written: false,
                    diagnostic_calls: 1,
                }
            }
        }
        _ => {
            let _ = terminal.write_prompt("position report projection failed\n");
            DeliveryOutcome {
                reported: false,
                rendered: None,
                output_written: false,
                diagnostic_calls: 1,
            }
        }
    }
}

#[test]
fn t26_delivery_failures_are_injectable_without_second_document_or_leak() {
    let schema = position_schema();
    let digest = ConfirmationDigest::from_bytes([4u8; 32]);
    let signature = SignatureBytes::from_bytes([5u8; 64]);
    let action = PositionAction::deposit(100).unwrap();
    let confirmed = position_report(
        PositionMode::Execute(digest),
        PositionStatus::Confirmed,
        Some(true),
        Some(signature.clone()),
        action,
        Some(AccountId::new(OBLIGATION)),
        Some(position_deposit_quote(0, 100)),
        Some(position_fees(Some(5_000), 0)),
        Vec::new(),
        Some(position_risk(true)),
        Some(position_simulation()),
        Vec::new(),
        Some(digest),
        Some(Timestamp::from_millis(1_700_000_300_000)),
        None,
        Some("Record the confirmed result."),
        vec![("rent", "deposit does not create accounts")],
    );
    let baseline = confirmed.clone();

    // Counterexample: sensitive warning refuses projection, writes no stdout,
    // and the diagnostic line does not echo the rejected material.
    let sensitive = position_report(
        PositionMode::Execute(digest),
        PositionStatus::Confirmed,
        Some(true),
        Some(signature.clone()),
        action,
        Some(AccountId::new(OBLIGATION)),
        Some(position_deposit_quote(0, 100)),
        Some(position_fees(Some(5_000), 0)),
        Vec::new(),
        Some(position_risk(true)),
        Some(position_simulation()),
        vec!["https://user:pass@rpc.example/path?api-key=topsecret"],
        Some(digest),
        Some(Timestamp::from_millis(1_700_000_300_000)),
        None,
        Some("Record the confirmed result."),
        vec![("rent", "deposit does not create accounts")],
    );
    for mode in [OutputMode::Text, OutputMode::Json] {
        let mut terminal = DeliveryTerminal::new();
        let outcome = t26_attempt_delivery(&sensitive, mode, &mut terminal);
        assert!(!outcome.reported);
        assert!(!outcome.output_written);
        assert!(outcome.rendered.is_none());
        assert_eq!(terminal.output_calls, 0, "refused projection wrote stdout");
        assert!(terminal.stdout_attempts.is_empty());
        assert_eq!(outcome.diagnostic_calls, 1);
        assert_eq!(terminal.stderr.len(), 1);
        let diagnostic = terminal.stderr.join("");
        assert!(!diagnostic.contains("topsecret"));
        assert!(!diagnostic.contains("rpc.example"));
        assert!(!diagnostic.contains("user:pass"));
        // Sealed report and its delivery evidence are untouched.
        assert_eq!(sensitive.status(), PositionStatus::Confirmed);
        assert_eq!(sensitive.submitted(), Some(true));
        assert_eq!(sensitive.signature(), Some(signature.clone()));
        assert_eq!(sensitive.confirmation_digest(), Some(digest));
    }

    // Counterexample: write fails before any byte is written; stdout has no
    // document/partial text, one attempt only, one diagnostic line.
    let mut pre_write_terminal = DeliveryTerminal::new();
    pre_write_terminal.fail_before_write = true;
    let pre_write = t26_attempt_delivery(&confirmed, OutputMode::Json, &mut pre_write_terminal);
    assert!(!pre_write.reported);
    assert!(!pre_write.output_written);
    assert_eq!(pre_write_terminal.output_calls, 1);
    assert!(pre_write_terminal.stdout_attempts.is_empty());
    let rendered = pre_write.rendered.expect("rendered document retained");
    let rendered_value: serde_json::Value = serde_json::from_str(&rendered.content).unwrap();
    validate_against_schema(&rendered_value, &schema, &schema).unwrap();
    assert_eq!(pre_write.diagnostic_calls, 1);
    assert_eq!(pre_write_terminal.stderr.len(), 1);
    assert_eq!(
        pre_write_terminal.stderr[0],
        "position report output failed\n"
    );
    assert_eq!(confirmed, baseline);

    // Counterexample: partial write is not retried or completed into a second
    // document, and the partial bytes are never echoed on stderr.
    let mut partial_terminal = DeliveryTerminal::new();
    partial_terminal.partial_write = true;
    let partial = t26_attempt_delivery(&confirmed, OutputMode::Json, &mut partial_terminal);
    assert!(!partial.reported);
    assert!(!partial.output_written);
    assert_eq!(partial_terminal.output_calls, 1);
    assert_eq!(partial_terminal.stdout_attempts.len(), 1);
    assert!(partial_terminal.stdout_attempts[0].len() < rendered.content.len());
    assert_eq!(partial.diagnostic_calls, 1);
    let diagnostic = partial_terminal.stderr.join("");
    assert_eq!(diagnostic, "position report output failed\n");
    assert!(!diagnostic.contains(&rendered.content));
    assert_eq!(
        partial.rendered.as_ref().map(|r| r.content.len()),
        Some(rendered.content.len())
    );
    assert_eq!(confirmed, baseline);

    // Counterexample: stderr itself fails after a partial write; the failure
    // is injectable without panic, second stdout document or lost evidence.
    let mut stderr_fail_terminal = DeliveryTerminal::new();
    stderr_fail_terminal.partial_write = true;
    stderr_fail_terminal.fail_stderr = true;
    let stderr_failed =
        t26_attempt_delivery(&confirmed, OutputMode::Json, &mut stderr_fail_terminal);
    assert!(!stderr_failed.reported);
    assert!(!stderr_failed.output_written);
    assert_eq!(stderr_fail_terminal.output_calls, 1);
    assert_eq!(stderr_fail_terminal.stdout_attempts.len(), 1);
    assert_eq!(stderr_fail_terminal.stderr_calls, 1);
    assert!(stderr_fail_terminal.stderr.is_empty());
    assert_eq!(confirmed, baseline);

    // Positive control: a healthy delivery writes exactly one stdout document,
    // no stderr, and reports the sealed confirmed evidence unchanged.
    let mut healthy = DeliveryTerminal::new();
    let success = t26_attempt_delivery(&confirmed, OutputMode::Json, &mut healthy);
    assert!(success.reported);
    assert!(success.output_written);
    assert_eq!(healthy.output_calls, 1);
    assert_eq!(healthy.stdout_attempts.len(), 1);
    assert_eq!(healthy.stdout_attempts[0], rendered.content);
    assert!(healthy.stderr.is_empty());
    assert_eq!(success.diagnostic_calls, 0);
    assert_eq!(confirmed, baseline);
    let success_value: serde_json::Value =
        serde_json::from_str(&healthy.stdout_attempts[0]).unwrap();
    assert_eq!(success_value["status"], "confirmed");
    assert_eq!(success_value["submitted"], true);
    assert!(success_value["signature"].is_string());
    assert_eq!(success_value["confirmationDigest"], "04".repeat(32));
    validate_against_schema(&success_value, &schema, &schema).unwrap();
}

#[test]
fn t26_host_diagnostic_channel_and_migration_doc_match_v2_contract() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(std::path::Path::parent)
        .and_then(std::path::Path::parent)
        .expect("workspace root");
    let host_mod = std::fs::read_to_string(root.join("crates/host/cli/src/host/mod.rs"))
        .expect("read host mod");
    assert!(
        host_mod.contains("fn write_diagnostic(&mut self, _message: &str) -> ProcessResult<()> {")
    );
    assert!(
        host_mod.contains("fn write_diagnostic(&mut self, message: &str) -> ProcessResult<()> {")
    );
    assert!(host_mod.contains("self.terminal.write_prompt(&line)"));
    let host_position = std::fs::read_to_string(root.join("crates/host/cli/src/host/position.rs"))
        .expect("read host position");
    assert!(host_position.contains("run.report = Some(report)"));
    assert!(host_position.contains("run.rendered = Some(rendered.clone())"));
    assert!(host_position.contains("HostStatus::OutputFailed"));

    let doc = std::fs::read_to_string(root.join("docs/position-output-migration.md"))
        .expect("read migration doc");
    for token in [
        "tx-output/v2",
        "tx-preview/v1",
        "tx-output/v1",
        "cli-output/v1",
        "early refusal",
        "missingReasons",
        "expectedSigner",
        "confirmationDigest",
        "OutputFailed",
        "stderr",
    ] {
        assert!(doc.contains(token), "migration doc missing {token:?}");
    }
    assert!(!doc.contains("tx-output/v3"));
    assert!(!doc.to_ascii_lowercase().contains("private key"));
}

fn t34_restricted_simulated_report() -> PositionReport {
    position_report(
        PositionMode::Simulate,
        PositionStatus::Simulated,
        Some(false),
        None,
        PositionAction::repay(40).unwrap(),
        Some(AccountId::new(OBLIGATION)),
        Some(position_repay_quote(0)),
        Some(position_fees(Some(5_000), 0)),
        Vec::new(),
        Some(position_risk(true)),
        Some(position_simulation()),
        vec!["SimulationOnly"],
        None,
        None,
        None,
        None,
        vec![
            ("signature", "simulation mode never signs or sends"),
            ("error", "simulation succeeded without error"),
            ("rent", "repay does not create accounts"),
            (
                "confirmationDigest",
                "simulation-only plans never issue a confirmation digest",
            ),
            ("expiresAt", "simulation-only plans never expire a preview"),
            (
                "nextAction",
                "simulation-only plans have no executable next action",
            ),
        ],
    )
}

#[test]
fn t34_restricted_simulated_projection_has_null_digest_expiry_and_next_action() {
    let report = t34_restricted_simulated_report();
    let schema = position_schema();
    let fixture_path = format!(
        "{}/../../../fixtures/positions/scope-output/simulated-simulation-only.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let fixture: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&fixture_path).unwrap()).unwrap();
    validate_against_schema(&fixture, &schema, &schema).unwrap();

    let json = position_rendered(&report, OutputMode::Json);
    let value: serde_json::Value = serde_json::from_str(&json.content).unwrap();
    assert_eq!(value, fixture);
    validate_against_schema(&value, &schema, &schema).unwrap();
    assert_eq!(value["schemaVersion"], "tx-output/v2");
    assert_eq!(value["status"], "simulated");
    assert_eq!(value["mode"], "simulate");
    assert_eq!(value["submitted"], false);
    assert_eq!(value["signature"], serde_json::Value::Null);
    assert_eq!(value["confirmationDigest"], serde_json::Value::Null);
    assert_eq!(value["expiresAt"], serde_json::Value::Null);
    assert_eq!(value["nextAction"], serde_json::Value::Null);
    assert_eq!(value["warnings"], serde_json::json!(["SimulationOnly"]));
    assert!(
        value["missingReasons"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["field"] == "confirmationDigest")
    );
    assert!(
        value["missingReasons"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["field"] == "expiresAt")
    );
    assert!(
        value["missingReasons"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["field"] == "nextAction")
    );
    let reason_fields: std::collections::BTreeSet<String> = value["missingReasons"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["field"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(
        reason_fields.len(),
        value["missingReasons"].as_array().unwrap().len()
    );
    assert_eq!(position_report_exit_code(&report), 0);

    let text = position_rendered(&report, OutputMode::Text);
    assert!(text.content.contains("Schema version: tx-output/v2"));
    assert!(text.content.contains("Mode: simulate"));
    assert!(text.content.contains("Status: simulated"));
    assert!(text.content.contains(
        "Confirmation digest: null (simulation-only plans never issue a confirmation digest)"
    ));
    assert!(
        text.content
            .contains("Expires at: null (simulation-only plans never expire a preview)")
    );
    assert!(
        text.content
            .contains("Next action: null (simulation-only plans have no executable next action)")
    );
    assert!(text.content.contains("Warnings: SimulationOnly"));
    let combined = format!("{}\n{}", text.content, json.content);
    assert!(!combined.contains("Confirm with the digest"));
    assert!(!combined.contains("PreviewExpiresIn300Seconds"));
    assert!(!combined.contains("PreviewUnavailable"));
    assert_sensitive_scan_free(&text.content);
    assert_sensitive_scan_free(&json.content);
}
