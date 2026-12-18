//! Terminal write-preview, write-report and confirmation-input contract tests.

use std::collections::VecDeque;

use kamino_agent_data::contracts::{OutputMode, ProcessResult, RenderedOutput};
use kamino_agent_data::shapes::*;
use kamino_agent_data::write::*;
use kamino_agent_plugin_terminal::{
    TerminalIo, WriteConfirmationAnswer, WriteConfirmationInputTask, WritePreviewProjectionTask,
    WriteReportProjectionTask, write_confirmation_input_flow,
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
