//! Shared offline test doubles and assertions for position-management tasks.
//!
//! This module consolidates the reusable pieces of `write_acceptance.rs`,
//! `write_wiring.rs` and the public fixtures: scripted read/transaction RPC
//! transports with an exact trace, a fixed/discrete clock and fake sleeper, a
//! runtime-key Unix signer socket, an independent v0 wire inspector, a
//! filesystem-backed cross-process temp root/store, and a CLI/Host I/O harness.
//! Undeclared calls fail immediately; no test here opens an external network
//! connection, reads real configuration or touches a real signer/keychain.
#![allow(dead_code, unused_imports)]

pub mod clock;
pub mod rpc;
pub mod signer;
pub mod store;
pub mod wire;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::str::FromStr;

use base64::Engine as _;
use solana_pubkey::Pubkey;
use uniclaviger_component_task_contract::contracts::{TaskContract, TaskKind};
use uniclaviger_data::contracts::*;
use uniclaviger_data::shapes::*;
use uniclaviger_data::write::{Preview, WriteErrorCode, WriteStatus};
use uniclaviger_host::{HostIo, HostStatus};
use uniclaviger_klend::ScanPage;
use uniclaviger_terminal::{TerminalIo, WriteConfirmationAnswer};

pub use clock::{
    FIXED_BLOCK_HEIGHT, FIXED_BLOCKHASH, FIXED_CONFIRMATION_DIGEST_BYTES, FIXED_GENESIS_HASH,
    FIXED_LAST_VALID_BLOCK_HEIGHT, FIXED_NONCE, FIXED_NOW_MILLIS, FIXED_REQUEST_ID, FIXED_SLOT,
    PREVIEW_TTL_MILLIS, RecordingSleeper, TestClock,
};
pub use rpc::{
    ForbiddenMetricsSource, ForbiddenMetricsTransport, ForbiddenPortfolioTransport, RpcTraceEntry,
    ScriptMetadata, ScriptResponse, ScriptedKlendSource, ScriptedReadTransport, ScriptedRpc,
    ScriptedTxTransport, TransportKind,
};
pub use signer::{
    FakeSignerServer, RuntimeKey, SignerMode, SignerStats, client_for, missing_socket_path,
    verify_ed25519,
};
pub use store::{FileSnapshot, TempRoot, bind_wallet, read_binding, test_scope};
pub use wire::{
    InspectedMessage, InspectedTransaction, WireError, WireHeader, WireInstruction, WireLookup,
    WireLookupTable, WireMessage, WireVersion, inspect_message, inspect_transaction,
};

pub const KLEND_PROGRAM: &str = "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD";
pub const KLEND_PROGRAM_ID: &str = "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD";
pub const MARKET_7U3: &str = "7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF";
pub const MARKET_BTU: &str = "Btu8835QDYgdTnMJJBSidbfQhrZzryZbMhCpty6h6Xdk";
pub const OBLIGATION_7U3: &str = "FWNcAvZnAqR8LAjv7YSjKtRq9MYieuNvxXMseLZRqFNh";
pub const RESERVE_7U3: &str = "D6q6wuQSrifJKZYpR1M8R4YawnLDtDsMmWM1NbBmgJ59";
pub const RESERVE_BTU: &str = "5rvXFUUZp1JsJ3bhJUYwWC2bEzo6WEnmAXZ9vnku9dDR";
pub const RESERVE_7U3_BORROW: &str = "37Jk2zkz23vkAYBT66HM2gaqJuNg2nYLsCreQAVt5MWK";
pub const USDC_MINT: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";
pub const VECTOR_WALLET: &str = "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a";
pub const ATA_PROGRAM: &str = "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL";
pub const TOKEN_PROGRAM_BYTES: [u8; 32] = [
    6, 221, 246, 225, 215, 101, 161, 147, 217, 203, 225, 70, 206, 235, 121, 172, 28, 180, 133, 237,
    95, 91, 55, 145, 58, 140, 245, 133, 126, 255, 0, 169,
];

/// Repository root derived from the crate manifest directory.
pub fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .and_then(Path::parent)
        .expect("workspace root")
        .to_path_buf()
}

/// Absolute path of one public fixture below `fixtures/`.
pub fn fixture_path(relative: &str) -> PathBuf {
    workspace_root().join("fixtures").join(relative)
}

/// Fix the fixture account path used by `write_acceptance.rs`.
pub fn klend_fixture_path(name: &str) -> PathBuf {
    fixture_path("klend/collateral").join(name)
}

pub fn token_program() -> String {
    Pubkey::new_from_array(TOKEN_PROGRAM_BYTES).to_string()
}

/// Load synthetic KLend account fixtures as shared `ChainAccount` values.
pub fn load_klend_accounts(name: &str) -> BTreeMap<String, ChainAccount> {
    let text = fs::read_to_string(klend_fixture_path(name)).expect("read KLend fixture");
    let root: serde_json::Value = serde_json::from_str(&text).expect("KLend fixture JSON");
    let mut accounts = BTreeMap::new();
    for item in root["accounts"].as_array().expect("fixture accounts") {
        let address = item["address"].as_str().expect("address").to_string();
        let owner = item["owner"].as_str().expect("owner").to_string();
        let data = base64::engine::general_purpose::STANDARD
            .decode(item["data_base64"].as_str().expect("data_base64"))
            .expect("fixture base64");
        let slot = item["slot"].as_u64().unwrap_or(FIXED_SLOT);
        accounts.insert(
            address.clone(),
            ChainAccount {
                address: AccountId::new(address),
                owner: AccountId::new(owner),
                data,
                slot: Some(Slot(slot)),
            },
        );
    }
    accounts
}

pub fn write_pubkey(data: &mut [u8], offset: usize, bytes: [u8; 32]) {
    data[offset..offset + 32].copy_from_slice(&bytes);
}

pub fn write_u64(data: &mut [u8], offset: usize, value: u64) {
    data[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

pub fn write_i64(data: &mut [u8], offset: usize, value: i64) {
    data[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

pub fn write_u128(data: &mut [u8], offset: usize, value: u128) {
    data[offset..offset + 16].copy_from_slice(&value.to_le_bytes());
}

pub fn other_pubkey(seed: u8) -> [u8; 32] {
    Pubkey::new_from_array([seed; 32]).to_bytes()
}

pub fn derive_ata(owner: &WalletAddress, mint: &str) -> String {
    let ata_program = Pubkey::from_str(ATA_PROGRAM).expect("ATA program id");
    let token_program = Pubkey::from_str(&token_program()).expect("token program id");
    let mint = Pubkey::from_str(mint).expect("mint");
    let owner = Pubkey::new_from_array(owner.bytes());
    Pubkey::find_program_address(
        &[owner.as_ref(), token_program.as_ref(), mint.as_ref()],
        &ata_program,
    )
    .0
    .to_string()
}

pub fn derive_vanilla_obligation_pda(wallet: &WalletAddress, market: &str) -> String {
    let program = Pubkey::from_str(KLEND_PROGRAM_ID).expect("KLend program id");
    let default = Pubkey::default();
    let owner = Pubkey::new_from_array(wallet.bytes());
    let market = Pubkey::from_str(market).expect("market");
    Pubkey::find_program_address(
        &[
            &[0u8],
            &[0u8],
            owner.as_ref(),
            market.as_ref(),
            default.as_ref(),
            default.as_ref(),
        ],
        &program,
    )
    .0
    .to_string()
}

pub fn derive_user_metadata_pda(wallet: &WalletAddress) -> String {
    let program = Pubkey::from_str(KLEND_PROGRAM_ID).expect("KLend program id");
    let owner = Pubkey::new_from_array(wallet.bytes());
    Pubkey::find_program_address(&[b"user_meta", owner.as_ref()], &program)
        .0
        .to_string()
}

/// Rewrite a synthetic fixture's embedded owner bytes to the runtime test
/// wallet, add its derived ATA and optionally insert UserMetadata at the PDA.
pub fn adapt_klend_fixture(
    fixture: &str,
    wallet: &WalletAddress,
    include_metadata: bool,
) -> (BTreeMap<String, ChainAccount>, Vec<ChainAccount>) {
    let mut accounts = load_klend_accounts(fixture);
    let wallet_bytes = wallet.bytes();
    let fixture_json: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(klend_fixture_path(fixture)).unwrap()).unwrap();
    let old_ata = fixture_json
        .get("source_liquidity_ata")
        .and_then(|value| value.as_str())
        .unwrap_or("")
        .to_string();
    let mut obligations = Vec::new();
    let mut old_ata_account = None;
    for account in accounts.values_mut() {
        if account.owner.as_str() == KLEND_PROGRAM && account.data.len() == 3344 {
            write_pubkey(&mut account.data, 64, wallet_bytes);
            obligations.push(account.clone());
        }
        if account.address.as_str() == old_ata {
            write_pubkey(&mut account.data, 32, wallet_bytes);
            old_ata_account = Some(account.clone());
        }
    }
    if let Some(mut ata) = old_ata_account {
        let new_address = derive_ata(wallet, USDC_MINT);
        accounts.remove(&old_ata);
        ata.address = AccountId::new(new_address.clone());
        accounts.insert(new_address, ata);
    }
    if include_metadata {
        let meta_json: serde_json::Value = serde_json::from_str(
            &fs::read_to_string(klend_fixture_path("user-metadata.json")).unwrap(),
        )
        .unwrap();
        let mut data = base64::engine::general_purpose::STANDARD
            .decode(meta_json["data_base64"].as_str().unwrap())
            .unwrap();
        write_pubkey(&mut data, 80, wallet_bytes);
        let address = derive_user_metadata_pda(wallet);
        accounts.insert(
            address.clone(),
            ChainAccount {
                address: AccountId::new(address),
                owner: AccountId::new(KLEND_PROGRAM),
                data,
                slot: Some(Slot(FIXED_SLOT)),
            },
        );
    }
    (accounts, obligations)
}

pub fn page_with(accounts: Vec<ChainAccount>) -> ScanPage {
    ScanPage::Page {
        accounts,
        next_cursor: None,
        context_slot: Some(Slot(FIXED_SLOT)),
    }
}

pub fn empty_page() -> ScanPage {
    page_with(Vec::new())
}

/// Silent terminal adapter for offline Host runners.
pub struct NullTerminal;

impl TerminalIo for NullTerminal {
    fn write_prompt(&mut self, _prompt: &str) -> Result<(), SafeError> {
        Ok(())
    }

    fn read_line(&mut self) -> Result<Option<String>, SafeError> {
        Ok(None)
    }

    fn write_output(&mut self, _content: &str) -> Result<(), SafeError> {
        Ok(())
    }
}

/// Recording Host I/O double reused by Host wiring and CLI-flow tests.
pub struct ScriptedHostIo {
    pub outputs: Vec<RenderedOutput>,
    pub prompts: Vec<(String, OutputMode)>,
    confirm_answer: Option<Result<WriteConfirmationAnswer, SafeError>>,
    address: Option<String>,
}

impl ScriptedHostIo {
    pub fn new() -> Self {
        Self {
            outputs: Vec::new(),
            prompts: Vec::new(),
            confirm_answer: None,
            address: None,
        }
    }

    pub fn with_confirm_answer(mut self, answer: WriteConfirmationAnswer) -> Self {
        self.confirm_answer = Some(Ok(answer));
        self
    }

    pub fn with_confirm_error(mut self, error: SafeError) -> Self {
        self.confirm_answer = Some(Err(error));
        self
    }

    pub fn with_address(mut self, address: impl Into<String>) -> Self {
        self.address = Some(address.into());
        self
    }

    pub fn assert_no_prompts(&self) {
        assert!(
            self.prompts.is_empty(),
            "TTY confirmation must not be requested: {:?}",
            self.prompts
        );
    }
}

impl Default for ScriptedHostIo {
    fn default() -> Self {
        Self::new()
    }
}

impl HostIo for ScriptedHostIo {
    fn read_address(&mut self) -> ProcessResult<AddressCandidate> {
        match self.address.take() {
            Some(address) => ProcessResult::Completed(AddressCandidate::from_input(address)),
            None => ProcessResult::Refused(SafeError::new(
                SafeErrorCode::InvalidInput,
                "not used in this harness case",
            )),
        }
    }

    fn write_output(&mut self, rendered: &RenderedOutput) -> ProcessResult<()> {
        self.outputs.push(rendered.clone());
        ProcessResult::Completed(())
    }

    fn confirm_write(
        &mut self,
        preview: &Preview,
        mode: OutputMode,
    ) -> ProcessResult<WriteConfirmationAnswer> {
        self.prompts
            .push((preview.confirmation_digest().to_hex(), mode));
        match self.confirm_answer.take() {
            Some(Ok(answer)) => ProcessResult::Completed(answer),
            Some(Err(error)) => ProcessResult::Failed(error),
            None => ProcessResult::Completed(WriteConfirmationAnswer::RequiresDigest),
        }
    }
}

/// One captured CLI subprocess result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliRun {
    pub args: Vec<String>,
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

impl CliRun {
    pub fn assert_exit(&self, expected: i32) {
        assert_eq!(
            self.code, expected,
            "CLI {:?} exited {}\nstdout:\n{}\nstderr:\n{}",
            self.args, self.code, self.stdout, self.stderr
        );
    }

    pub fn json(&self) -> serde_json::Value {
        serde_json::from_str(&self.stdout).unwrap_or_else(|error| {
            panic!(
                "CLI {:?} stdout is not JSON ({error})\nstdout:\n{}\nstderr:\n{}",
                self.args, self.stdout, self.stderr
            )
        })
    }

    pub fn assert_no_sensitive_output(&self) {
        for token in [
            "PRIVATE KEY",
            "BEGIN ENCRYPTED PRIVATE KEY",
            "passphrase",
            "secretKey",
            "seed_phrase",
            "control_socket",
            "control-socket",
            "uniclaviger-host-signer",
            "uniclaviger-openssl-signer",
        ] {
            assert!(
                !self.stdout.contains(token),
                "CLI stdout leaked forbidden token {token:?}"
            );
            assert!(
                !self.stderr.contains(token),
                "CLI stderr leaked forbidden token {token:?}"
            );
        }
    }

    pub fn assert_no_root_path(&self, root: &TempRoot) {
        let text = root.path().to_string_lossy();
        assert!(
            !self.stdout.contains(text.as_ref()),
            "CLI stdout leaked temp root path"
        );
        assert!(
            !self.stderr.contains(text.as_ref()),
            "CLI stderr leaked temp root path"
        );
    }
}

/// CLI subprocess harness with isolated HOME/XDG and all external settings
/// removed or pointed at an immediately refusing local port.
pub struct CliHarness {
    root: TempRoot,
    home: PathBuf,
}

impl CliHarness {
    pub fn new(prefix: &str) -> Self {
        let root = TempRoot::new(prefix);
        let home = root.isolated_home();
        Self { root, home }
    }

    pub fn root(&self) -> &TempRoot {
        &self.root
    }

    pub fn run(&self, args: &[&str]) -> CliRun {
        self.run_with_env(args, &[])
    }

    pub fn run_with_env(&self, args: &[&str], extra_env: &[(&str, &str)]) -> CliRun {
        let mut command = Command::new(env!("CARGO_BIN_EXE_uniclaviger"));
        command
            .args(args)
            .env("HOME", &self.home)
            .env("XDG_CONFIG_HOME", &self.home)
            .env_remove("UNICLAVIGER_SIGNER_SOCKET")
            .env_remove("UNICLAVIGER_PORTFOLIO_URL")
            .env_remove("UNICLAVIGER_METRICS_URL")
            .env(
                "UNICLAVIGER_RPC_URL",
                "http://127.0.0.1:1/position-harness-never",
            )
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for (key, value) in extra_env {
            command.env(key, value);
        }
        let output = command.output().expect("run uniclaviger CLI");
        CliRun {
            args: args.iter().map(|arg| (*arg).to_string()).collect(),
            code: output.status.code().unwrap_or(-1),
            stdout: String::from_utf8_lossy(&output.stdout).to_string(),
            stderr: String::from_utf8_lossy(&output.stderr).to_string(),
        }
    }
}

/// Build a real repay `PlannedPosition` from a frozen repay plan and matching
/// in-memory `RepayFacts` for scripted planner test doubles.
pub fn planned_repay(
    plan: uniclaviger_data::position::PositionPlan,
    usage: uniclaviger_data::position::PositionPlanUsage,
) -> uniclaviger_data::position::PlannedPosition {
    use uniclaviger_data::position::{PlannedPosition, PositionAction, PositionQuote, RepayFacts};
    let (cap, actual, penalty, source_before) = match (plan.action(), plan.quote()) {
        (PositionAction::Repay(cap), PositionQuote::Repay(quote)) => (
            cap.get(),
            quote.actual_debit(),
            quote.penalty_liquidity(),
            quote
                .before()
                .wallet_liquidity()
                .unwrap_or(quote.actual_debit())
                .max(quote.actual_debit()),
        ),
        _ => panic!("planned_repay requires a repay plan"),
    };
    let base = actual.checked_sub(penalty).expect("valid repay penalty");
    let facts = RepayFacts::new(
        cap,
        u128::from(base) << 60,
        penalty,
        source_before,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
    )
    .expect("scripted repay facts");
    PlannedPosition::with_repay_facts(plan, usage, facts)
}

/// Explicit scripted-planner answer for the KLend DescribePrices entry.
///
/// Test doubles must declare their own Pyth-only price demand; the production
/// `PositionPlannerPort` has no fabricated `NoExternalDecode` default.
pub fn scripted_describe_prices(
    task: uniclaviger_component_task_contract::contracts::TaskDescriptor,
    _request: &uniclaviger_data::position::PositionRequest,
    _snapshot: &uniclaviger_data::position::PositionSnapshot,
) -> uniclaviger_data::position::PositionTaskResult<uniclaviger_data::oracle::PriceDemand> {
    if task != uniclaviger_component_task_contract::contracts::DescribePricesTask::descriptor() {
        return uniclaviger_data::position::PositionTaskResult::Failed(
            uniclaviger_data::position::PositionFailure::new(
                uniclaviger_data::position::PositionError::Write {
                    code: uniclaviger_data::write::WriteErrorCode::ContractViolation,
                },
            ),
        );
    }
    uniclaviger_data::position::PositionTaskResult::Completed(
        uniclaviger_data::oracle::PriceDemand::NoExternalDecode,
    )
}

/// Explicit scripted-planner failure for the Scope decode entry: scripted
/// Pyth-only doubles never decode prices, and no default answer is supplied.
pub fn scripted_decode_scope_prices(
    task: uniclaviger_component_task_contract::contracts::TaskDescriptor,
    _input: uniclaviger_data::oracle::OracleDecodeInput,
) -> uniclaviger_data::position::PositionTaskResult<uniclaviger_data::oracle::OracleDecodeAnswer> {
    if task != uniclaviger_component_task_contract::contracts::DecodeScopePricesTask::descriptor() {
        return uniclaviger_data::position::PositionTaskResult::Failed(
            uniclaviger_data::position::PositionFailure::new(
                uniclaviger_data::position::PositionError::Write {
                    code: uniclaviger_data::write::WriteErrorCode::ContractViolation,
                },
            ),
        );
    }
    uniclaviger_data::position::PositionTaskResult::Failed(
        uniclaviger_data::position::PositionFailure::new(
            uniclaviger_data::position::PositionError::UnsupportedConfiguration,
        ),
    )
}
