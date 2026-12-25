//! Offline end-to-end acceptance for the KLend collateral write commands.
//!
//! Uses synthetic public fixtures (owner bytes rewritten to a runtime-generated
//! test key so the fake signer can produce a valid Ed25519 signature without
//! any secret in the repository), a fake Unix sign-socket server, scripted RPC
//! responses, a fixed/varying clock and a recording sleeper.
//!
//! T01 seals the legacy write entry point: these tests keep the reusable
//! offline fixture/harness vectors and assert legacy requests are refused
//! before any signer, confirmation prompt or RPC dispatch.
#![allow(dead_code, unused_imports)]

use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::str::FromStr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use base64::Engine as _;
use ed25519_dalek::{Signer as _, SigningKey};
use kamino_agent_component_task_contract::contracts::TaskKind;
use kamino_agent_data::contracts::*;
use kamino_agent_data::shapes::*;
use kamino_agent_data::signer::{
    SIGNER_PROTOCOL_VERSION, SignatureScheme, SignedMessage, SignerIdentity, SignerProvider,
    SignerState,
};
use kamino_agent_data::write::*;
use kamino_agent_host::{
    FixedClock, Host, HostConfig, HostIo, HostRetryPolicy, HostSleeper, HostStatus, RealTaskRunner,
    WriteHostRequest,
};
use kamino_agent_plugin_klend::{AccountResponse, AccountScanQuery, KlendAccountSource, ScanPage};
use kamino_agent_plugin_metrics::MetricTable;
use kamino_agent_plugin_portfolio::{
    HttpRequest, HttpResponse, HttpTransport, PortfolioConfig, TransportError,
};
use kamino_agent_plugin_store::LocalStore;
use kamino_agent_plugin_terminal::{TerminalIo, WriteConfirmationAnswer};
use kamino_agent_plugin_tx_submit::{
    RpcHttpRequest as SolRpcRequest, RpcHttpResponse as SolRpcResponse,
    RpcTransportError as SolTransportError, SolanaRpcTransport,
};
use solana_pubkey::Pubkey;

const PROGRAM: &str = "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD";
const MARKET_7U3: &str = "7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF";
const MARKET_BTU: &str = "Btu8835QDYgdTnMJJBSidbfQhrZzryZbMhCpty6h6Xdk";
const OBLIGATION_7U3: &str = "FWNcAvZnAqR8LAjv7YSjKtRq9MYieuNvxXMseLZRqFNh";
const RESERVE_7U3: &str = "D6q6wuQSrifJKZYpR1M8R4YawnLDtDsMmWM1NbBmgJ59";
const RESERVE_BTU: &str = "5rvXFUUZp1JsJ3bhJUYwWC2bEzo6WEnmAXZ9vnku9dDR";
const USDC_MINT: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";
const SLOT: u64 = 483_058_428;
const ATA_PROGRAM: &str = "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL";
const TOKEN_PROGRAM_BYTES: [u8; 32] = [
    6, 221, 246, 225, 215, 101, 161, 147, 217, 203, 225, 70, 206, 235, 121, 172, 28, 180, 133, 237,
    95, 91, 55, 145, 58, 140, 245, 133, 126, 255, 0, 169,
];
const NOW: i64 = 1_700_000_000_000;
const BLOCKHASH: &str = "11111111111111111111111111111111";
const LAST_VALID_HEIGHT: u64 = 1000;

fn token_program() -> String {
    Pubkey::new_from_array(TOKEN_PROGRAM_BYTES).to_string()
}

fn fixture_path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../fixtures/klend/collateral")
        .join(name)
}

fn load_fixture_accounts(name: &str) -> BTreeMap<String, ChainAccount> {
    let text = fs::read_to_string(fixture_path(name)).expect("read fixture");
    let root: serde_json::Value = serde_json::from_str(&text).expect("fixture json");
    let mut accounts = BTreeMap::new();
    for item in root["accounts"].as_array().expect("accounts") {
        let address = item["address"].as_str().expect("address").to_string();
        let owner = item["owner"].as_str().expect("owner").to_string();
        let data = base64::engine::general_purpose::STANDARD
            .decode(item["data_base64"].as_str().expect("data"))
            .expect("fixture base64");
        let slot = item["slot"].as_u64().unwrap_or(SLOT);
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

fn wallet_pubkey_bytes(wallet: &WalletAddress) -> [u8; 32] {
    wallet.bytes()
}

fn write_pubkey(data: &mut [u8], offset: usize, bytes: [u8; 32]) {
    data[offset..offset + 32].copy_from_slice(&bytes);
}

fn write_u64(data: &mut [u8], offset: usize, value: u64) {
    data[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn write_i64(data: &mut [u8], offset: usize, value: i64) {
    data[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn write_u128(data: &mut [u8], offset: usize, value: u128) {
    data[offset..offset + 16].copy_from_slice(&value.to_le_bytes());
}

fn other_pubkey(seed: u8) -> [u8; 32] {
    Pubkey::new_from_array([seed; 32]).to_bytes()
}

const RESERVE_7U3_BORROW: &str = "37Jk2zkz23vkAYBT66HM2gaqJuNg2nYLsCreQAVt5MWK";
const SCALE_SF: u128 = 1u128 << 60;

fn derive_ata(owner: &WalletAddress, mint: &str) -> String {
    let ata_program = Pubkey::from_str(ATA_PROGRAM).unwrap();
    let token_program = Pubkey::from_str(&token_program()).unwrap();
    let mint = Pubkey::from_str(mint).unwrap();
    let owner = Pubkey::new_from_array(owner.bytes());
    Pubkey::find_program_address(
        &[owner.as_ref(), token_program.as_ref(), mint.as_ref()],
        &ata_program,
    )
    .0
    .to_string()
}

fn derive_vanilla_obligation_pda(wallet: &WalletAddress, market: &str) -> String {
    let program = Pubkey::from_str(PROGRAM).unwrap();
    let default = Pubkey::default();
    let owner = Pubkey::new_from_array(wallet.bytes());
    let market = Pubkey::from_str(market).unwrap();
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

fn derive_user_metadata_pda(wallet: &WalletAddress) -> String {
    let program = Pubkey::from_str(PROGRAM).unwrap();
    let owner = Pubkey::new_from_array(wallet.bytes());
    Pubkey::find_program_address(&[b"user_meta", owner.as_ref()], &program)
        .0
        .to_string()
}

/// Rewrite fixture owners to the runtime test wallet and add its derived ATA.
fn adapt_fixture(
    fixture: &str,
    wallet: &WalletAddress,
    include_metadata: bool,
) -> (BTreeMap<String, ChainAccount>, Vec<ChainAccount>) {
    let mut accounts = load_fixture_accounts(fixture);
    let wallet_bytes = wallet_pubkey_bytes(wallet);
    let owner_text = wallet.as_str().to_string();
    let fixture_json: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(fixture_path(fixture)).unwrap()).unwrap();
    let mut obligations = Vec::new();
    let old_ata = fixture_json
        .get("source_liquidity_ata")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let mut old_ata_account = None;
    // Rewrite obligation owner field (layout offset 64) in any KLend 3344-byte
    // obligation account, and collect obligations for the scan page.
    for account in accounts.values_mut() {
        if account.owner.as_str() == PROGRAM && account.data.len() == 3344 {
            write_pubkey(&mut account.data, 64, wallet_bytes);
            obligations.push(account.clone());
        }
        if account.address.as_str() == old_ata {
            write_pubkey(&mut account.data, 32, wallet_bytes);
            old_ata_account = Some(account.clone());
        }
    }
    if let Some(ata) = old_ata_account {
        let new_address = derive_ata(wallet, USDC_MINT);
        accounts.remove(&old_ata);
        let mut ata = ata;
        ata.address = AccountId::new(new_address.clone());
        accounts.insert(new_address, ata);
    }
    // Metadata fixture if needed: place at derived PDA with owner field = wallet.
    if include_metadata {
        let meta_json: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(fixture_path("user-metadata.json")).unwrap())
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
                owner: AccountId::new(PROGRAM),
                data,
                slot: Some(Slot(SLOT)),
            },
        );
    }
    let _ = owner_text;
    (accounts, obligations)
}

struct ScriptedSource {
    accounts: BTreeMap<String, ChainAccount>,
    pages: VecDeque<ScanPage>,
    calls: Rc<RefCell<Vec<&'static str>>>,
}

impl ScriptedSource {
    fn new(accounts: BTreeMap<String, ChainAccount>) -> Self {
        Self {
            accounts,
            pages: VecDeque::new(),
            calls: Rc::new(RefCell::new(Vec::new())),
        }
    }

    fn with_page(mut self, page: ScanPage) -> Self {
        self.pages.push_back(page);
        self
    }

    fn calls(&self) -> Rc<RefCell<Vec<&'static str>>> {
        Rc::clone(&self.calls)
    }
}

impl KlendAccountSource for ScriptedSource {
    fn scan_program_accounts(&mut self, _query: &AccountScanQuery) -> ScanPage {
        self.calls.borrow_mut().push("scan_program_accounts");
        self.pages.pop_front().unwrap_or(ScanPage::Failed {
            reason: StopReason::SourceFailed,
            context_slot: Some(Slot(SLOT)),
        })
    }

    fn get_account(&mut self, address: &AccountId) -> AccountResponse {
        self.calls.borrow_mut().push("get_account");
        self.accounts
            .get(address.as_str())
            .cloned()
            .map(AccountResponse::Found)
            .unwrap_or(AccountResponse::NotFound {
                context_slot: Some(Slot(SLOT)),
            })
    }
}

fn page_with(accounts: Vec<ChainAccount>) -> ScanPage {
    ScanPage::Page {
        accounts,
        next_cursor: None,
        context_slot: Some(Slot(SLOT)),
    }
}

fn empty_page() -> ScanPage {
    page_with(Vec::new())
}

// ------------------------- scripted RPC -------------------------

#[allow(dead_code)]
#[derive(Clone)]
enum SimScript {
    Pass,
    Fail(String),
    FailLogs(Vec<String>),
}

#[allow(dead_code)]
#[derive(Clone)]
enum SendScript {
    Accepted,
    Duplicate,
    PreflightError(String),
    JsonRpcError(i64, String),
    Timeout,
    WrongSignature,
}

#[allow(dead_code)]
#[derive(Clone)]
enum StatusScript {
    Confirmed(u64),
    Finalized(u64),
    Processed(u64),
    NotFound,
    Failed(String),
    JsonRpcError,
}

#[derive(Default)]
struct RpcState {
    balance: Option<u64>,
    balance_error: bool,
    rent_error_bytes: Option<u32>,
    blockhash_error: bool,
    block_height_default: u64,
    block_heights: VecDeque<Result<u64, ()>>,
    simulations: VecDeque<SimScript>,
    sends: VecDeque<SendScript>,
    statuses: VecDeque<StatusScript>,
    requests: Vec<serde_json::Value>,
    sent_payloads: Vec<Vec<u8>>,
}

#[derive(Clone)]
struct ScriptedRpc {
    state: Rc<RefCell<RpcState>>,
}

impl ScriptedRpc {
    fn new() -> Self {
        Self {
            state: Rc::new(RefCell::new(RpcState {
                balance: Some(10_000_000_000),
                block_height_default: 900,
                ..RpcState::default()
            })),
        }
    }

    fn methods(&self) -> Vec<String> {
        self.state
            .borrow()
            .requests
            .iter()
            .filter_map(|request| request["method"].as_str().map(str::to_string))
            .collect()
    }

    fn sent_payloads(&self) -> Vec<Vec<u8>> {
        self.state.borrow().sent_payloads.clone()
    }
}

fn ok_response(result: serde_json::Value) -> SolRpcResponse {
    SolRpcResponse {
        status: 200,
        body: serde_json::json!({"jsonrpc":"2.0","id":1,"result": result}).to_string(),
    }
}

fn rpc_error(code: i64, message: &str) -> SolRpcResponse {
    SolRpcResponse {
        status: 200,
        body: serde_json::json!({"jsonrpc":"2.0","id":1,"error":{"code":code,"message":message}})
            .to_string(),
    }
}

impl SolanaRpcTransport for ScriptedRpc {
    fn post(&self, request: &SolRpcRequest) -> Result<SolRpcResponse, SolTransportError> {
        let body: serde_json::Value =
            serde_json::from_str(&request.body).map_err(|_| SolTransportError::ConnectionFailed)?;
        let method = body["method"].as_str().unwrap_or("").to_string();
        let mut state = self.state.borrow_mut();
        state.requests.push(body.clone());
        match method.as_str() {
            "getBalance" => {
                if state.balance_error {
                    return Ok(rpc_error(-32000, "balance unavailable"));
                }
                Ok(ok_response(serde_json::json!({
                    "context": {"slot": SLOT},
                    "value": state.balance.unwrap_or(0),
                })))
            }
            "getLatestBlockhash" => {
                if state.blockhash_error {
                    return Ok(rpc_error(-32000, "blockhash unavailable"));
                }
                Ok(ok_response(serde_json::json!({
                    "context": {"slot": SLOT},
                    "value": {
                        "blockhash": BLOCKHASH,
                        "lastValidBlockHeight": LAST_VALID_HEIGHT,
                    }
                })))
            }
            "getMinimumBalanceForRentExemption" => {
                let bytes = body["params"][0].as_u64().unwrap_or(0) as u32;
                if state.rent_error_bytes == Some(bytes) {
                    return Ok(SolRpcResponse {
                        status: 500,
                        body: "rent unavailable".to_string(),
                    });
                }
                let lamports = match bytes {
                    1032 => 1_000_000u64,
                    3344 => 2_500_000u64,
                    165 => 2_039_280u64,
                    _ => 1_000_000u64,
                };
                Ok(ok_response(serde_json::json!(lamports)))
            }
            "simulateTransaction" => {
                let script = state.simulations.pop_front().unwrap_or(SimScript::Pass);
                let (err, logs) = match script {
                    SimScript::Pass => (serde_json::Value::Null, Vec::<String>::new()),
                    SimScript::Fail(text) => (
                        serde_json::Value::String(text),
                        vec!["Program log: Error: failed".to_string()],
                    ),
                    SimScript::FailLogs(logs) => (
                        serde_json::Value::String("InstructionError".to_string()),
                        logs,
                    ),
                };
                Ok(ok_response(serde_json::json!({
                    "context": {"slot": SLOT},
                    "value": {
                        "err": err,
                        "logs": logs,
                        "unitsConsumed": 12345,
                    }
                })))
            }
            "sendTransaction" => {
                let encoded = body["params"][0].as_str().unwrap_or("");
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(encoded)
                    .unwrap_or_default();
                state.sent_payloads.push(bytes.clone());
                let script = state.sends.pop_front().unwrap_or(SendScript::Accepted);
                match script {
                    SendScript::Accepted => {
                        let signature = signed_transaction_signature(&bytes);
                        Ok(ok_response(serde_json::json!(signature)))
                    }
                    SendScript::Duplicate => Ok(SolRpcResponse {
                        status: 200,
                        body: serde_json::json!({
                            "jsonrpc": "2.0",
                            "id": 1,
                            "error": {"code": -32002, "message": "Transaction already processed"},
                        })
                        .to_string(),
                    }),
                    SendScript::PreflightError(text) => Ok(SolRpcResponse {
                        status: 200,
                        body: serde_json::json!({
                            "jsonrpc": "2.0",
                            "id": 1,
                            "error": {
                                "code": -32002,
                                "message": format!("Transaction simulation failed: {text}"),
                            },
                        })
                        .to_string(),
                    }),
                    SendScript::JsonRpcError(code, message) => Ok(rpc_error(code, &message)),
                    SendScript::Timeout => Err(SolTransportError::Timeout),
                    SendScript::WrongSignature => {
                        let wrong = bs58::encode([9u8; 64]).into_string();
                        Ok(ok_response(serde_json::json!(wrong)))
                    }
                }
            }
            "getSignatureStatuses" => {
                let script = state.statuses.pop_front().unwrap_or(StatusScript::NotFound);
                let value = match script {
                    StatusScript::Confirmed(slot) => serde_json::json!([{
                        "slot": slot,
                        "confirmations": 1,
                        "err": null,
                        "confirmationStatus": "confirmed",
                    }]),
                    StatusScript::Finalized(slot) => serde_json::json!([{
                        "slot": slot,
                        "confirmations": null,
                        "err": null,
                        "confirmationStatus": "finalized",
                    }]),
                    StatusScript::Processed(slot) => serde_json::json!([{
                        "slot": slot,
                        "confirmations": 0,
                        "err": null,
                        "confirmationStatus": "processed",
                    }]),
                    StatusScript::NotFound => serde_json::json!([null]),
                    StatusScript::Failed(text) => serde_json::json!([{
                        "slot": SLOT,
                        "confirmations": null,
                        "err": text,
                        "confirmationStatus": "confirmed",
                    }]),
                    StatusScript::JsonRpcError => {
                        return Ok(rpc_error(-32000, "status unavailable"));
                    }
                };
                Ok(ok_response(serde_json::json!({
                    "context": {"slot": SLOT},
                    "value": value,
                })))
            }
            "getBlockHeight" => {
                let height = state
                    .block_heights
                    .pop_front()
                    .unwrap_or(Ok(state.block_height_default));
                match height {
                    Ok(height) => Ok(ok_response(serde_json::json!(height))),
                    Err(()) => Ok(rpc_error(-32000, "block height unavailable")),
                }
            }
            "getFeeForMessage" => Ok(ok_response(serde_json::json!({
                "context": {"slot": SLOT},
                "value": 5000,
            }))),
            _ => Ok(rpc_error(-32601, "method not found")),
        }
    }
}

fn signed_transaction_signature(bytes: &[u8]) -> String {
    // Signed transaction layout: compact-u16 signature count (1 byte for 1),
    // then the 64-byte signature, then the message bytes.
    if bytes.len() >= 65 && bytes[0] == 1 {
        bs58::encode(&bytes[1..65]).into_string()
    } else {
        bs58::encode([0u8; 64]).into_string()
    }
}

// ------------------------- fake signer server -------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum SignerMode {
    Normal,
    Locked,
    Denied,
    ProviderHardware,
    WrongSignedKey,
}

struct FakeSignerState {
    key: SigningKey,
    mode: SignerMode,
    requests: Vec<serde_json::Value>,
    sign_calls: usize,
}

struct FakeSignerServer {
    path: PathBuf,
    stop: Arc<AtomicBool>,
    state: Arc<Mutex<FakeSignerState>>,
    handle: Option<JoinHandle<()>>,
}

impl FakeSignerServer {
    fn start(root: &Path, key: SigningKey, mode: SignerMode) -> Self {
        let path = root.join("sign.sock");
        let _ = fs::remove_file(&path);
        let listener = UnixListener::bind(&path).expect("bind fake signer socket");
        listener
            .set_nonblocking(true)
            .expect("nonblocking listener");
        let stop = Arc::new(AtomicBool::new(false));
        let state = Arc::new(Mutex::new(FakeSignerState {
            key,
            mode,
            requests: Vec::new(),
            sign_calls: 0,
        }));
        let stop_thread = stop.clone();
        let state_thread = state.clone();
        let handle = std::thread::spawn(move || {
            while !stop_thread.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let _ = handle_signer_connection(stream, &state_thread);
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::yield_now();
                    }
                    Err(error) => {
                        eprintln!("FAKE SIGNER ACCEPT ERROR: {error}");
                        break;
                    }
                }
            }
        });
        Self {
            path,
            stop,
            state,
            handle: Some(handle),
        }
    }

    fn socket_path(&self) -> SignerSocketPath {
        SignerSocketPath::parse(self.path.to_str().expect("utf8 socket path")).unwrap()
    }

    fn sign_calls(&self) -> usize {
        self.state.lock().expect("signer state").sign_calls
    }

    fn requests(&self) -> Vec<serde_json::Value> {
        self.state.lock().expect("signer state").requests.clone()
    }
}

impl Drop for FakeSignerServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
        let _ = fs::remove_file(&self.path);
    }
}

fn read_frame(stream: &mut UnixStream) -> std::io::Result<(u8, Vec<u8>)> {
    let mut length = [0u8; 4];
    stream.read_exact(&mut length)?;
    let length = u32::from_be_bytes(length) as usize;
    let mut payload = vec![0u8; length];
    stream.read_exact(&mut payload)?;
    let kind = payload[2];
    Ok((kind, payload[3..].to_vec()))
}

fn write_frame(stream: &mut UnixStream, kind: u8, body: &[u8]) -> std::io::Result<()> {
    let payload_len = 3 + body.len();
    stream.write_all(&(payload_len as u32).to_be_bytes())?;
    stream.write_all(&1u16.to_be_bytes())?;
    stream.write_all(&[kind])?;
    stream.write_all(body)?;
    stream.flush()
}

fn handle_signer_connection(
    mut stream: UnixStream,
    state: &Arc<Mutex<FakeSignerState>>,
) -> std::io::Result<()> {
    let (kind, body) = read_frame(&mut stream)?;
    match kind {
        1 => {
            let state = state.lock().expect("signer state");
            let key = state.key.verifying_key().to_bytes();
            let public_key = SignerPublicKey::from_bytes(key);
            let provider = if state.mode == SignerMode::ProviderHardware {
                SignerProvider::Hardware
            } else {
                SignerProvider::OpenSsl
            };
            let identity = SignerIdentity::new(
                SIGNER_PROTOCOL_VERSION,
                SignatureScheme::Ed25519,
                public_key,
                vec![Network::MainnetBeta],
                provider,
                SignerState::Unlocked,
            )
            .expect("identity");
            write_frame(&mut stream, 1, &serde_json::to_vec(&identity).unwrap())?;
            Ok(())
        }
        2 => {
            let request: serde_json::Value =
                serde_json::from_slice(&body).map_err(|_| std::io::ErrorKind::InvalidData)?;
            let mut state = state.lock().expect("signer state");
            state.requests.push(request.clone());
            state.sign_calls += 1;
            let mode = state.mode;
            match mode {
                SignerMode::Locked => {
                    write_frame(
                        &mut stream,
                        3,
                        &serde_json::to_vec(&WriteErrorCode::SignerLocked).unwrap(),
                    )?;
                    return Ok(());
                }
                SignerMode::Denied => {
                    write_frame(
                        &mut stream,
                        3,
                        &serde_json::to_vec(&WriteErrorCode::SignerDenied).unwrap(),
                    )?;
                    return Ok(());
                }
                _ => {}
            }
            let message = base64::engine::general_purpose::STANDARD
                .decode(request["message_bytes"].as_str().unwrap_or(""))
                .unwrap_or_default();
            let request_id = RequestId(request["request_id"].as_str().unwrap_or("").to_string());
            let signature = state.key.sign(&message).to_bytes();
            let signer_key = if mode == SignerMode::WrongSignedKey {
                SigningKey::from_bytes(&[7u8; 32])
                    .verifying_key()
                    .to_bytes()
            } else {
                state.key.verifying_key().to_bytes()
            };
            let signed = SignedMessage::new(
                request_id,
                SignatureBytes::from_bytes(signature),
                SignerPublicKey::from_bytes(signer_key),
            )
            .expect("signed message");
            write_frame(&mut stream, 2, &serde_json::to_vec(&signed).unwrap())?;
            Ok(())
        }
        _ => {
            write_frame(
                &mut stream,
                3,
                &serde_json::to_vec(&WriteErrorCode::ContractViolation).unwrap(),
            )?;
            Ok(())
        }
    }
}

// ------------------------- test harness -------------------------

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "kamino-{prefix}-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("temp dir");
        Self { path }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

struct DummyPortfolioTransport;

impl HttpTransport for DummyPortfolioTransport {
    fn send(&self, _request: &HttpRequest) -> Result<HttpResponse, TransportError> {
        Err(TransportError::ConnectionFailed)
    }
}

struct TestTerminal;

impl TerminalIo for TestTerminal {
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

struct TestIo {
    outputs: Vec<RenderedOutput>,
    confirm_answer: Option<Result<WriteConfirmationAnswer, SafeError>>,
    prompts: Vec<(String, OutputMode)>,
}

impl TestIo {
    fn new() -> Self {
        Self {
            outputs: Vec::new(),
            confirm_answer: None,
            prompts: Vec::new(),
        }
    }
}

impl HostIo for TestIo {
    fn read_address(&mut self) -> ProcessResult<AddressCandidate> {
        ProcessResult::Refused(SafeError::new(
            SafeErrorCode::InvalidInput,
            "not used in write acceptance",
        ))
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

#[derive(Default)]
struct RecordingSleeper {
    sleeps: Rc<RefCell<Vec<Duration>>>,
}

impl HostSleeper for RecordingSleeper {
    fn sleep(&self, duration: Duration) {
        self.sleeps.borrow_mut().push(duration);
    }
}

struct TickingClock {
    now: Rc<RefCell<i64>>,
    step_millis: i64,
}

impl kamino_agent_host::HostClock for TickingClock {
    fn now(&self) -> Timestamp {
        let mut now = self.now.borrow_mut();
        let value = *now;
        *now += self.step_millis;
        Timestamp::from_millis(value)
    }
}

fn runtime_key() -> SigningKey {
    let mut seed = [0u8; 32];
    let mut file = fs::File::open("/dev/urandom").expect("urandom");
    file.read_exact(&mut seed).expect("read seed");
    SigningKey::from_bytes(&seed)
}

fn wallet_for(key: &SigningKey) -> WalletAddress {
    WalletAddress::from_bytes(key.verifying_key().to_bytes())
}

#[allow(clippy::too_many_arguments)]
fn write_request(
    operation: WriteOperation,
    wallet: WalletAddress,
    market: &str,
    reserve: &str,
    obligation: Option<&str>,
    amount: AmountSpec,
    mode: OutputMode,
    confirm_digest: Option<ConfirmationDigest>,
) -> WriteHostRequest {
    WriteHostRequest {
        request_id: RequestId("req-write-test".to_string()),
        scope: Scope::new("default", Network::MainnetBeta),
        operation,
        mode,
        wallet: Some(wallet),
        market: AccountId::new(market),
        obligation: obligation.map(AccountId::new),
        reserve: AccountId::new(reserve),
        amount,
        confirm_digest,
    }
}

// Helper that runs one request with an injected clock option.
#[allow(clippy::too_many_arguments)]
fn execute_write(
    temp: &TempDir,
    signer_socket: SignerSocketPath,
    rpc: ScriptedRpc,
    source: ScriptedSource,
    config: HostConfig,
    request: WriteHostRequest,
    io: &mut TestIo,
    clock: Option<TickingClock>,
) -> kamino_agent_host::WriteHostOutcome {
    let store = LocalStore::new(&temp.path);
    let runner = RealTaskRunner::new(
        store,
        Box::new(DummyPortfolioTransport),
        PortfolioConfig::default(),
        Box::new(source),
        Box::new(MetricTable::new()),
        Box::new(TestTerminal),
    )
    .with_write_transport(Box::new(rpc))
    .with_write_rpc_url("https://rpc.invalid/rpc")
    .with_signer_socket(signer_socket.clone());
    let config = config.with_signer_socket(signer_socket);
    let mut tasks = runner;
    let fixed;
    let ticking;
    let clock_ref: &dyn kamino_agent_host::HostClock = match clock {
        Some(clock) => {
            ticking = clock;
            &ticking
        }
        None => {
            fixed = FixedClock::new(Timestamp::from_millis(NOW));
            &fixed
        }
    };
    let sleeper = RecordingSleeper::default();
    let mut host = Host::new_with_sleeper(&mut tasks, clock_ref, io, config, &sleeper);
    host.run_write(request)
}

fn base_config() -> HostConfig {
    HostConfig::standard()
        .with_rpc_url("https://rpc.invalid/rpc")
        .with_retry_policy(HostRetryPolicy::new(
            2,
            Duration::from_millis(5),
            Duration::from_millis(20),
        ))
        .with_write_attempts(3, 2)
        .with_write_confirmation_ttl(Duration::from_secs(300))
}

// ------------------------- tests: existing deposit/withdraw -------------------------

// ------------------------- reusable offline vectors -------------------------

#[test]
fn offline_fixture_vectors_remain_reusable_without_any_write_entry() {
    // Fixture manifests and synthetic account bytes stay loadable offline.
    let existing_7u3 = load_fixture_accounts("existing-7u3.json");
    assert_eq!(existing_7u3.len(), 5);
    assert_eq!(
        existing_7u3[OBLIGATION_7U3].data.len(),
        3344,
        "obligation fixture keeps the vendor layout size"
    );
    assert_eq!(existing_7u3[RESERVE_7U3].data.len(), 8624);
    assert_eq!(existing_7u3[RESERVE_7U3_BORROW].data.len(), 8624);

    let existing_btu = load_fixture_accounts("existing-btu.json");
    assert_eq!(existing_btu.len(), 4);
    assert!(existing_btu.contains_key(RESERVE_BTU));

    let no_obligation = load_fixture_accounts("no-obligation-7u3.json");
    assert!(
        no_obligation
            .values()
            .all(|account| account.data.len() != 3344),
        "no-obligation fixture must not hide an obligation account"
    );

    // PDA vectors are recomputed from public seeds only.
    let vector_wallet =
        WalletAddress::parse("4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a").unwrap();
    assert_eq!(
        derive_vanilla_obligation_pda(&vector_wallet, MARKET_7U3),
        "CTWj6wfgYeqsKCEUMqzK2fu2icoPQ1iTqFTnnFXygkq8"
    );
    assert_eq!(
        derive_user_metadata_pda(&vector_wallet),
        "8by4w1MD8cEp6HsFZbYsdFMv5SRH8QVaUZ95ctBuiAuN"
    );
    assert_eq!(
        derive_ata(&vector_wallet, USDC_MINT),
        "6NLn3a74zyhh9E88PNbMHFrrvU2Xyc5Kw7ban4ytcrx"
    );

    // pda-vectors.json records the same obligation/user-metadata bytes.
    let pda_json: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(fixture_path("pda-vectors.json")).unwrap())
            .unwrap();
    let expected_bytes = |key: &str| -> [u8; 32] {
        let items = pda_json["address_vectors"][key].as_array().unwrap();
        let mut bytes = [0u8; 32];
        for (index, item) in items.iter().enumerate() {
            bytes[index] = item.as_u64().unwrap() as u8;
        }
        bytes
    };
    assert_eq!(
        Pubkey::from_str(&derive_vanilla_obligation_pda(&vector_wallet, MARKET_7U3))
            .unwrap()
            .to_bytes(),
        expected_bytes("vanilla_obligation_wallet_4vjm_market_7u3")
    );
    assert_eq!(
        Pubkey::from_str(&derive_user_metadata_pda(&vector_wallet))
            .unwrap()
            .to_bytes(),
        expected_bytes("user_metadata_wallet_4vjm")
    );

    // Runtime-key fixture adaptation rewrites owners and keeps one obligation.
    let key = runtime_key();
    let wallet = wallet_for(&key);
    let (accounts, obligations) = adapt_fixture("existing-7u3.json", &wallet, false);
    assert_eq!(obligations.len(), 1);
    assert!(accounts.contains_key(&derive_ata(&wallet, USDC_MINT)));
    let obligation = accounts.get(OBLIGATION_7U3).unwrap();
    assert_eq!(&obligation.data[64..96], &wallet.bytes());
    let (accounts, obligations) = adapt_fixture("no-obligation-7u3.json", &wallet, true);
    assert!(obligations.is_empty());
    assert!(accounts.contains_key(&derive_user_metadata_pda(&wallet)));

    // Request shapes stay frozen for both old operations and modes.
    for (operation, amount) in [
        (
            WriteOperation::DepositCollateral,
            AmountSpec::LiquidityBaseUnits(1_000_001),
        ),
        (
            WriteOperation::WithdrawCollateral,
            AmountSpec::CollateralBaseUnits(1),
        ),
        (
            WriteOperation::WithdrawCollateral,
            AmountSpec::AllCollateral,
        ),
    ] {
        for mode in [OutputMode::Json, OutputMode::Text] {
            let request = write_request(
                operation,
                wallet.clone(),
                MARKET_7U3,
                RESERVE_7U3,
                None,
                amount,
                mode,
                None,
            );
            assert_eq!(request.operation, operation);
            assert_eq!(request.amount, amount);
            assert_eq!(request.mode, mode);
            assert!(request.wallet.is_some());
            assert!(request.confirm_digest.is_none());
        }
    }

    // Rounding vectors stay exact and reusable for later KLend work.
    let rounding: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(fixture_path("rounding-vectors.json")).unwrap())
            .unwrap();
    assert!(!rounding["deposit"].as_array().unwrap().is_empty());
    assert!(!rounding["withdraw"].as_array().unwrap().is_empty());
}

// ------------------------- sealed legacy refusal -------------------------

#[test]
fn legacy_write_is_refused_before_signer_confirmation_or_rpc_for_all_inputs() {
    let temp = TempDir::new("legacy-refuse");
    let key = runtime_key();
    let wallet = wallet_for(&key);
    let signer = FakeSignerServer::start(&temp.path, key, SignerMode::Normal);

    // Even with a live fake signer, queued RPC responses, TTY answer and a
    // matching digest, the legacy entry refuses before any external call.
    for (operation, mode, confirm_digest, tty) in [
        (
            WriteOperation::DepositCollateral,
            OutputMode::Json,
            None,
            false,
        ),
        (
            WriteOperation::DepositCollateral,
            OutputMode::Text,
            None,
            true,
        ),
        (
            WriteOperation::DepositCollateral,
            OutputMode::Json,
            Some(ConfirmationDigest::from_bytes([0x22u8; 32])),
            false,
        ),
        (
            WriteOperation::WithdrawCollateral,
            OutputMode::Json,
            None,
            false,
        ),
        (
            WriteOperation::WithdrawCollateral,
            OutputMode::Text,
            Some(ConfirmationDigest::from_bytes([0x33u8; 32])),
            true,
        ),
    ] {
        let rpc = ScriptedRpc::new();
        {
            let mut state = rpc.state.borrow_mut();
            state.sends.push_back(SendScript::Accepted);
            state.statuses.push_back(StatusScript::Confirmed(555));
        }
        let (accounts, obligations) = adapt_fixture("existing-7u3.json", &wallet, false);
        let source = ScriptedSource::new(accounts).with_page(page_with(obligations));
        let source_calls = source.calls();
        let mut io = TestIo::new();
        if tty {
            io.confirm_answer = Some(Ok(WriteConfirmationAnswer::Confirmed));
        }
        let amount = match operation {
            WriteOperation::DepositCollateral => AmountSpec::LiquidityBaseUnits(1_000_001),
            WriteOperation::WithdrawCollateral => AmountSpec::AllCollateral,
        };
        let request = write_request(
            operation,
            wallet.clone(),
            MARKET_7U3,
            RESERVE_7U3,
            None,
            amount,
            mode,
            confirm_digest,
        );
        let outcome = execute_write(
            &temp,
            signer.socket_path(),
            rpc.clone(),
            source,
            base_config()
                .with_rpc_url("https://override.invalid/rpc")
                .with_write_confirmation_ttl(Duration::from_secs(300)),
            request,
            &mut io,
            None,
        );
        assert_eq!(outcome.status, HostStatus::Reported);
        assert!(
            outcome.preview.is_none(),
            "legacy refusal must not fabricate a preview or simulation"
        );
        assert!(outcome.output_written);
        assert_eq!(io.outputs.len(), 1, "only the refused report is emitted");
        assert!(
            io.prompts.is_empty(),
            "TTY confirmation must never be requested"
        );
        let report = outcome.report.expect("refused report");
        assert_eq!(report.status(), WriteStatus::Refused);
        assert_eq!(
            report.error_code(),
            Some(WriteErrorCode::UnsupportedOperation)
        );
        assert!(report.signature().is_none());
        assert!(report.slot().is_none());
        assert!(report.confirmed_at().is_none());
        assert!(report.preview_digest().is_none());
        assert_eq!(
            outcome.task_order,
            vec![TaskKind::ProjectWriteOutput],
            "only report projection runs; no signer/confirmation/RPC task"
        );
        assert!(rpc.methods().is_empty(), "zero RPC dispatch");
        assert!(rpc.sent_payloads().is_empty(), "zero transaction sends");
        assert!(source_calls.borrow().is_empty(), "zero account reads");
        assert!(signer.requests().is_empty(), "zero signer requests");
        assert_eq!(signer.sign_calls(), 0, "zero signatures");
    }
}

#[test]
fn legacy_write_without_signer_or_binding_is_still_refused_without_preview() {
    let temp = TempDir::new("legacy-no-signer");
    let key = runtime_key();
    let wallet = wallet_for(&key);
    let missing_socket =
        SignerSocketPath::parse(temp.path.join("missing.sock").to_str().unwrap()).unwrap();
    let rpc = ScriptedRpc::new();
    let (accounts, obligations) = adapt_fixture("existing-7u3.json", &wallet, false);
    let source = ScriptedSource::new(accounts).with_page(page_with(obligations));
    let source_calls = source.calls();
    let mut io = TestIo::new();
    let request = write_request(
        WriteOperation::DepositCollateral,
        wallet,
        MARKET_7U3,
        RESERVE_7U3,
        None,
        AmountSpec::LiquidityBaseUnits(1_000_001),
        OutputMode::Json,
        None,
    );
    let outcome = execute_write(
        &temp,
        missing_socket,
        rpc.clone(),
        source,
        base_config().with_signer_socket(
            SignerSocketPath::parse(temp.path.join("other-missing.sock").to_str().unwrap())
                .unwrap(),
        ),
        request,
        &mut io,
        None,
    );
    assert_eq!(outcome.status, HostStatus::Reported);
    assert!(outcome.preview.is_none());
    let report = outcome.report.expect("refused report");
    assert_eq!(report.status(), WriteStatus::Refused);
    assert_eq!(
        report.error_code(),
        Some(WriteErrorCode::UnsupportedOperation),
        "missing signer is no longer the refusal reason"
    );
    assert!(report.signature().is_none());
    assert!(rpc.methods().is_empty());
    assert!(rpc.sent_payloads().is_empty());
    assert!(source_calls.borrow().is_empty());
    assert!(io.prompts.is_empty());
}

#[test]
fn legacy_write_direct_call_never_modifies_binding_store() {
    let temp = TempDir::new("legacy-store");
    let key = runtime_key();
    let wallet = wallet_for(&key);
    let store = LocalStore::new(&temp.path);
    let proposal = ConditionalWriteProposal {
        scope: Scope::new("default", Network::MainnetBeta),
        expected_revision: Revision::INITIAL,
        change: BindingChange::Set(wallet.clone()),
    };
    let result = kamino_agent_plugin_store::StoreWriteTask::new(&store)
        .run(&proposal)
        .result;
    assert!(matches!(result, StoreWriteResult::Applied(_)));
    let snapshot_files = |root: &Path| -> Vec<(PathBuf, Vec<u8>)> {
        fn collect(dir: &Path, out: &mut Vec<(PathBuf, Vec<u8>)>) {
            let Ok(entries) = fs::read_dir(dir) else {
                return;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    collect(&path, out);
                } else if path.file_name().and_then(|name| name.to_str()) != Some("sign.sock") {
                    out.push((path.clone(), fs::read(&path).unwrap_or_default()));
                }
            }
        }
        let mut out = Vec::new();
        collect(root, &mut out);
        out.sort();
        out
    };
    let before_files = snapshot_files(&temp.path);
    assert!(!before_files.is_empty(), "binding file must exist before");

    let signer = FakeSignerServer::start(&temp.path, runtime_key(), SignerMode::Normal);
    let rpc = ScriptedRpc::new();
    let (accounts, obligations) = adapt_fixture("existing-7u3.json", &wallet, false);
    let source = ScriptedSource::new(accounts).with_page(page_with(obligations));
    let source_calls = source.calls();
    let mut io = TestIo::new();
    let request = WriteHostRequest {
        request_id: RequestId("req-binding".to_string()),
        scope: Scope::new("default", Network::MainnetBeta),
        operation: WriteOperation::DepositCollateral,
        mode: OutputMode::Json,
        wallet: None,
        market: AccountId::new(MARKET_7U3),
        obligation: None,
        reserve: AccountId::new(RESERVE_7U3),
        amount: AmountSpec::LiquidityBaseUnits(1_000_001),
        confirm_digest: None,
    };
    let outcome = execute_write(
        &temp,
        signer.socket_path(),
        rpc.clone(),
        source,
        base_config(),
        request,
        &mut io,
        None,
    );
    let report = outcome.report.expect("refused report");
    assert_eq!(report.status(), WriteStatus::Refused);
    assert_eq!(
        report.error_code(),
        Some(WriteErrorCode::UnsupportedOperation)
    );
    assert!(outcome.preview.is_none());
    assert_eq!(
        snapshot_files(&temp.path),
        before_files,
        "binding store bytes and mtimes are untouched"
    );
    assert!(rpc.methods().is_empty());
    assert!(source_calls.borrow().is_empty());
    assert!(signer.requests().is_empty());
    assert_eq!(signer.sign_calls(), 0);
}

#[test]
fn legacy_cli_binary_refuses_write_commands_and_keeps_syntax_errors() {
    use std::process::{Command, Stdio};
    let temp = TempDir::new("cli-write");
    let config_home = temp.path.join("xdg");
    fs::create_dir_all(&config_home).unwrap();
    let binary = env!("CARGO_BIN_EXE_kamino-agent");
    let run = |args: &[&str]| -> (i32, String, String) {
        let output = Command::new(binary)
            .args(args)
            .env("XDG_CONFIG_HOME", &config_home)
            .env_remove("KAMINO_SIGNER_SOCKET")
            .env("KAMINO_RPC_URL", "http://127.0.0.1:1/never-called")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .expect("run CLI");
        (
            output.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&output.stdout).to_string(),
            String::from_utf8_lossy(&output.stderr).to_string(),
        )
    };
    let wallet = wallet_for(&runtime_key());
    let (code, stdout, stderr) = run(&[
        "deposit-collateral",
        "--market",
        MARKET_7U3,
        "--reserve",
        RESERVE_7U3,
        "--liquidity-base-units",
        "1000000",
        "--wallet",
        wallet.as_str(),
        "--json",
    ]);
    assert_eq!(code, 1, "stderr: {stderr}");
    let report: serde_json::Value = serde_json::from_str(&stdout).expect("write report JSON");
    assert_eq!(report["schemaVersion"], "tx-output/v1");
    assert_eq!(report["status"], "refused");
    assert_eq!(report["errorCode"], "UnsupportedOperation");
    assert!(report["signature"].is_null());
    assert!(!stdout.contains("passphrase"));
    assert!(!stderr.contains("passphrase"));

    // Legacy command syntax errors remain parse-time exits (2) and never reach
    // the Host write path.
    for flag in ["--obligation-id", "--obligation-tag"] {
        let (code, _, _) = run(&[
            "deposit-collateral",
            "--market",
            MARKET_7U3,
            "--reserve",
            RESERVE_7U3,
            "--liquidity-base-units",
            "1",
            flag,
            "5",
        ]);
        assert_eq!(code, 2, "{flag} must be rejected");
    }
    let (code, _, _) = run(&[
        "withdraw-collateral",
        "--market",
        MARKET_7U3,
        "--reserve",
        RESERVE_7U3,
        "--liquidity-base-units",
        "1",
    ]);
    assert_eq!(code, 2);
    let (code, _, _) = run(&["view", "--json", "--wallet", wallet.as_str()]);
    assert_eq!(code, 2);
}
