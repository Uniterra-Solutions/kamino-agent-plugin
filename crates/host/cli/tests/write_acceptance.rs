//! Offline end-to-end acceptance for the KLend collateral write commands.
//!
//! Uses synthetic public fixtures (owner bytes rewritten to a runtime-generated
//! test key so the fake signer can produce a valid Ed25519 signature without
//! any secret in the repository), a fake Unix sign-socket server, scripted RPC
//! responses, a fixed/varying clock and a recording sleeper.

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
}

impl ScriptedSource {
    fn new(accounts: BTreeMap<String, ChainAccount>) -> Self {
        Self {
            accounts,
            pages: VecDeque::new(),
        }
    }

    fn with_page(mut self, page: ScanPage) -> Self {
        self.pages.push_back(page);
        self
    }
}

impl KlendAccountSource for ScriptedSource {
    fn scan_program_accounts(&mut self, _query: &AccountScanQuery) -> ScanPage {
        self.pages.pop_front().unwrap_or(ScanPage::Failed {
            reason: StopReason::SourceFailed,
            context_slot: Some(Slot(SLOT)),
        })
    }

    fn get_account(&mut self, address: &AccountId) -> AccountResponse {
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

#[test]
fn existing_sample_deposit_preview_confirm_succeeds_without_init_instructions() {
    let temp = TempDir::new("deposit");
    let key = runtime_key();
    let wallet = wallet_for(&key);
    let signer = FakeSignerServer::start(&temp.path, key, SignerMode::Normal);
    let (accounts, obligations) = adapt_fixture("existing-7u3.json", &wallet, false);
    let rpc = ScriptedRpc::new();
    rpc.state
        .borrow_mut()
        .statuses
        .push_back(StatusScript::Confirmed(555));
    let source = ScriptedSource::new(accounts).with_page(page_with(obligations));
    let mut io = TestIo::new();
    let request = write_request(
        WriteOperation::DepositCollateral,
        wallet.clone(),
        MARKET_7U3,
        RESERVE_7U3,
        None,
        AmountSpec::LiquidityBaseUnits(1_000_001),
        OutputMode::Json,
        None,
    );
    let first = execute_write(
        &temp,
        signer.socket_path(),
        rpc.clone(),
        source,
        base_config(),
        request.clone(),
        &mut io,
        None,
    );
    assert_eq!(first.status, HostStatus::Reported);
    assert!(first.output_written);
    let preview = first.preview.clone().expect("preview");
    assert!(
        preview
            .instruction_summary()
            .iter()
            .all(|kind| *kind != InstructionKind::InitUserMetadata
                && *kind != InstructionKind::InitObligation)
    );
    assert!(matches!(
        preview.obligation_resolution(),
        ObligationResolution::UseExisting { .. }
    ));
    let preview_output = io.outputs.last().expect("preview output").content.clone();
    assert!(preview_output.contains("\"confirmationDigest\""));
    assert!(!preview_output.contains("\"will_create\""));
    let digest = *preview.confirmation_digest();
    assert_eq!(signer.sign_calls(), 0, "preview stage must not sign");

    let (accounts, obligations) = adapt_fixture("existing-7u3.json", &wallet, false);
    let source = ScriptedSource::new(accounts).with_page(page_with(obligations));
    let mut confirm_request = request;
    confirm_request.confirm_digest = Some(digest);
    let second = execute_write(
        &temp,
        signer.socket_path(),
        rpc.clone(),
        source,
        base_config(),
        confirm_request,
        &mut io,
        None,
    );
    assert_eq!(second.status, HostStatus::Reported);
    let report = second.report.expect("report");
    assert_eq!(report.status(), WriteStatus::Confirmed);
    assert_eq!(
        report.obligation_action().clone(),
        WriteObligationAction::existing(AccountId::new(OBLIGATION_7U3)).unwrap()
    );
    assert!(report.created_obligation().is_none());
    assert!(!report.created_user_metadata());
    assert_eq!(report.slot(), Some(Slot(555)));
    assert!(report.signature().is_some());
    assert!(report.error_code().is_none());
    assert!(
        report
            .warnings()
            .iter()
            .any(|w| w == "IrreversibleTransaction")
    );
    assert_eq!(signer.sign_calls(), 1, "exactly one signature request");
    assert_eq!(rpc.sent_payloads().len(), 1);
    let requests = signer.requests();
    assert_eq!(requests.len(), 1);
    assert!(requests[0].get("message_bytes").is_some());
    assert!(requests[0].get("message_digest").is_some());
    assert!(!requests[0].to_string().contains("passphrase"));
    assert!(!requests[0].to_string().contains("PRIVATE KEY"));
}

#[test]
fn existing_sample_withdraw_all_warns_and_reports_obligation_close() {
    let temp = TempDir::new("withdraw");
    let key = runtime_key();
    let wallet = wallet_for(&key);
    let signer = FakeSignerServer::start(&temp.path, key, SignerMode::Normal);
    let (accounts, obligations) = adapt_fixture("existing-btu.json", &wallet, false);
    let rpc = ScriptedRpc::new();
    rpc.state
        .borrow_mut()
        .statuses
        .push_back(StatusScript::Confirmed(777));
    let source = ScriptedSource::new(accounts.clone()).with_page(page_with(obligations.clone()));
    let mut io = TestIo::new();
    let request = write_request(
        WriteOperation::WithdrawCollateral,
        wallet.clone(),
        MARKET_BTU,
        RESERVE_BTU,
        None,
        AmountSpec::AllCollateral,
        OutputMode::Json,
        None,
    );
    let first = execute_write(
        &temp,
        signer.socket_path(),
        rpc.clone(),
        source,
        base_config(),
        request.clone(),
        &mut io,
        None,
    );
    let preview = first.preview.clone().expect("preview");
    assert!(
        preview
            .warnings()
            .iter()
            .any(|w| w == "ObligationWillClose")
    );
    assert!(matches!(
        preview.quote(),
        CollateralQuote::Withdraw {
            closes_obligation: true,
            ..
        }
    ));
    // Destination ATA exists; no create-ATA instruction.
    assert!(
        preview
            .instruction_summary()
            .iter()
            .all(|kind| *kind != InstructionKind::CreateAssociatedTokenAccount)
    );
    let digest = *preview.confirmation_digest();
    let source = ScriptedSource::new(accounts).with_page(page_with(obligations));
    let mut confirm = request;
    confirm.confirm_digest = Some(digest);
    let outcome = execute_write(
        &temp,
        signer.socket_path(),
        rpc,
        source,
        base_config(),
        confirm,
        &mut io,
        None,
    );
    let report = outcome.report.expect("report");
    assert_eq!(report.status(), WriteStatus::Confirmed);
    assert!(report.warnings().iter().any(|w| w == "ObligationWillClose"));
    assert!(
        report
            .issues()
            .iter()
            .any(|issue| issue.code() == WriteErrorCode::ObligationClosed)
    );
}

// ------------------------- tests: create new obligation / rent -------------------------

#[test]
fn create_obligation_without_metadata_previews_rent_and_confirms_created() {
    let temp = TempDir::new("create");
    let key = runtime_key();
    let wallet = wallet_for(&key);
    let signer = FakeSignerServer::start(&temp.path, key, SignerMode::Normal);
    let (accounts, _) = adapt_fixture("no-obligation-7u3.json", &wallet, false);
    let rpc = ScriptedRpc::new();
    rpc.state
        .borrow_mut()
        .statuses
        .push_back(StatusScript::Confirmed(888));
    let source = ScriptedSource::new(accounts.clone()).with_page(empty_page());
    let mut io = TestIo::new();
    let request = write_request(
        WriteOperation::DepositCollateral,
        wallet.clone(),
        MARKET_7U3,
        RESERVE_7U3,
        None,
        AmountSpec::LiquidityBaseUnits(1_000_001),
        OutputMode::Json,
        None,
    );
    let first = execute_write(
        &temp,
        signer.socket_path(),
        rpc.clone(),
        source,
        base_config(),
        request.clone(),
        &mut io,
        None,
    );
    let preview = first.preview.clone().expect("preview");
    let expected_pda = derive_vanilla_obligation_pda(&wallet, MARKET_7U3);
    assert_eq!(
        preview.obligation_resolution(),
        &ObligationResolution::CreateNew {
            pda: AccountId::new(expected_pda.clone()),
            tag: 0,
            id: 0,
            create_user_metadata: true,
        }
    );
    let kinds: Vec<InstructionKind> = preview.instruction_summary().to_vec();
    assert!(kinds.contains(&InstructionKind::InitUserMetadata));
    assert!(kinds.contains(&InstructionKind::InitObligation));
    assert!(
        preview
            .warnings()
            .iter()
            .any(|w| w == "ObligationWillBeCreated")
    );
    assert_eq!(preview.rent().len(), 2);
    assert!(preview.rent().iter().any(|r| r.bytes() == 1032));
    assert!(preview.rent().iter().any(|r| r.bytes() == 3344));
    assert_eq!(preview.total_rent_lamports(), 3_500_000);
    let digest = *preview.confirmation_digest();
    let source = ScriptedSource::new(accounts).with_page(empty_page());
    let mut confirm = request;
    confirm.confirm_digest = Some(digest);
    let outcome = execute_write(
        &temp,
        signer.socket_path(),
        rpc,
        source,
        base_config(),
        confirm,
        &mut io,
        None,
    );
    let report = outcome.report.expect("report");
    assert_eq!(report.status(), WriteStatus::Confirmed);
    assert_eq!(
        report.obligation_action(),
        &WriteObligationAction::created(
            AccountId::new(expected_pda.clone()),
            0,
            0,
            true,
            3_500_000
        )
        .unwrap()
    );
    assert_eq!(
        report.created_obligation(),
        Some(&AccountId::new(expected_pda))
    );
    assert!(report.created_user_metadata());
    assert_eq!(report.total_rent_lamports(), 3_500_000);
}

#[test]
fn create_obligation_with_existing_metadata_skips_init_user_metadata() {
    let temp = TempDir::new("create-meta");
    let key = runtime_key();
    let wallet = wallet_for(&key);
    let signer = FakeSignerServer::start(&temp.path, key, SignerMode::Normal);
    let (accounts, _) = adapt_fixture("no-obligation-7u3.json", &wallet, true);
    let rpc = ScriptedRpc::new();
    let source = ScriptedSource::new(accounts).with_page(empty_page());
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
        signer.socket_path(),
        rpc.clone(),
        source,
        base_config(),
        request,
        &mut io,
        None,
    );
    let preview = outcome.preview.expect("preview");
    assert!(matches!(
        preview.obligation_resolution(),
        ObligationResolution::CreateNew {
            create_user_metadata: false,
            ..
        }
    ));
    assert!(
        preview
            .instruction_summary()
            .iter()
            .all(|kind| *kind != InstructionKind::InitUserMetadata)
    );
    assert_eq!(preview.rent().len(), 1);
    assert_eq!(preview.rent()[0].bytes(), 3344);
    // No signing during preview stage.
    assert_eq!(signer.sign_calls(), 0);
}

// ------------------------- tests: fail-closed terminal states -------------------------

#[test]
fn discovery_and_signer_fail_closed_cover_multiple_missing_scan_occupied_and_signer_states() {
    let temp = TempDir::new("failures");

    // Multiple obligations without --obligation.
    {
        let key = runtime_key();
        let wallet = wallet_for(&key);
        let signer = FakeSignerServer::start(&temp.path, key, SignerMode::Normal);
        let (accounts, mut obligations) = adapt_fixture("existing-7u3.json", &wallet, false);
        let mut second = obligations[0].clone();
        second.address = AccountId::new("g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT");
        obligations.push(second);
        let source = ScriptedSource::new(accounts).with_page(page_with(obligations));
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
            signer.socket_path(),
            ScriptedRpc::new(),
            source,
            base_config(),
            request,
            &mut io,
            None,
        );
        let report = outcome.report.expect("report");
        assert_eq!(
            report.error_code(),
            Some(WriteErrorCode::MultipleObligationsInMarket)
        );
        assert_eq!(signer.sign_calls(), 0);
    }

    // --obligation address that does not exist.
    {
        let key = runtime_key();
        let wallet = wallet_for(&key);
        let signer = FakeSignerServer::start(&temp.path, key, SignerMode::Normal);
        let (accounts, obligations) = adapt_fixture("existing-7u3.json", &wallet, false);
        let source = ScriptedSource::new(accounts).with_page(page_with(obligations));
        let mut io = TestIo::new();
        let request = write_request(
            WriteOperation::DepositCollateral,
            wallet,
            MARKET_7U3,
            RESERVE_7U3,
            Some("g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT"),
            AmountSpec::LiquidityBaseUnits(1_000_001),
            OutputMode::Json,
            None,
        );
        let outcome = execute_write(
            &temp,
            signer.socket_path(),
            ScriptedRpc::new(),
            source,
            base_config(),
            request,
            &mut io,
            None,
        );
        assert_eq!(
            outcome.report.expect("report").error_code(),
            Some(WriteErrorCode::ObligationNotFound)
        );
        assert_eq!(signer.sign_calls(), 0);
    }

    // Incomplete discovery scan (failed / truncated / missing slot).
    {
        let key = runtime_key();
        let wallet = wallet_for(&key);
        let signer = FakeSignerServer::start(&temp.path, key, SignerMode::Normal);
        let (accounts, _) = adapt_fixture("existing-7u3.json", &wallet, false);
        let source = ScriptedSource::new(accounts).with_page(ScanPage::Failed {
            reason: StopReason::Timeout,
            context_slot: None,
        });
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
            signer.socket_path(),
            ScriptedRpc::new(),
            source,
            base_config(),
            request,
            &mut io,
            None,
        );
        assert_eq!(
            outcome.report.expect("report").error_code(),
            Some(WriteErrorCode::ObligationDiscoveryIncomplete)
        );
        assert_eq!(signer.sign_calls(), 0);
    }

    // Occupied Vanilla PDA on create path.
    {
        let key = runtime_key();
        let wallet = wallet_for(&key);
        let signer = FakeSignerServer::start(&temp.path, key, SignerMode::Normal);
        let (mut accounts, _) = adapt_fixture("no-obligation-7u3.json", &wallet, false);
        let pda = derive_vanilla_obligation_pda(&wallet, MARKET_7U3);
        accounts.insert(
            pda.clone(),
            ChainAccount {
                address: AccountId::new(pda),
                owner: AccountId::new(PROGRAM),
                data: vec![0u8; 16],
                slot: Some(Slot(SLOT)),
            },
        );
        let source = ScriptedSource::new(accounts).with_page(empty_page());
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
            signer.socket_path(),
            ScriptedRpc::new(),
            source,
            base_config(),
            request,
            &mut io,
            None,
        );
        assert_eq!(
            outcome.report.expect("report").error_code(),
            Some(WriteErrorCode::ObligationPdaOccupied)
        );
        assert_eq!(signer.sign_calls(), 0);
    }

    // Withdraw with zero obligations never creates one.
    {
        let key = runtime_key();
        let wallet = wallet_for(&key);
        let signer = FakeSignerServer::start(&temp.path, key, SignerMode::Normal);
        let (accounts, _) = adapt_fixture("no-obligation-7u3.json", &wallet, false);
        let source = ScriptedSource::new(accounts).with_page(empty_page());
        let mut io = TestIo::new();
        let request = write_request(
            WriteOperation::WithdrawCollateral,
            wallet.clone(),
            MARKET_7U3,
            RESERVE_7U3,
            None,
            AmountSpec::AllCollateral,
            OutputMode::Json,
            None,
        );
        let outcome = execute_write(
            &temp,
            signer.socket_path(),
            ScriptedRpc::new(),
            source,
            base_config(),
            request,
            &mut io,
            None,
        );
        assert_eq!(
            outcome.report.expect("report").error_code(),
            Some(WriteErrorCode::ObligationInitUnsupportedForWithdraw)
        );
        let _ = wallet;
    }

    // Signer locked / denied / unavailable / identity mismatch / provider.
    for mode in [
        SignerMode::Locked,
        SignerMode::Denied,
        SignerMode::ProviderHardware,
        SignerMode::WrongSignedKey,
    ] {
        let key = runtime_key();
        let wallet = wallet_for(&key);
        let signer = FakeSignerServer::start(&temp.path, key, mode);
        let rpc = ScriptedRpc::new();
        let (accounts, obligations) = adapt_fixture("existing-7u3.json", &wallet, false);
        let source = ScriptedSource::new(accounts).with_page(page_with(obligations));
        let mut io = TestIo::new();
        let request = write_request(
            WriteOperation::DepositCollateral,
            wallet.clone(),
            MARKET_7U3,
            RESERVE_7U3,
            None,
            AmountSpec::LiquidityBaseUnits(1_000_001),
            OutputMode::Json,
            None,
        );
        let first = execute_write(
            &temp,
            signer.socket_path(),
            rpc.clone(),
            source,
            base_config(),
            request.clone(),
            &mut io,
            None,
        );
        if let Some(preview) = first.preview.clone() {
            let digest = *preview.confirmation_digest();
            let (accounts, obligations) = adapt_fixture("existing-7u3.json", &wallet, false);
            let source = ScriptedSource::new(accounts).with_page(page_with(obligations));
            let mut confirm = request;
            confirm.confirm_digest = Some(digest);
            let outcome = execute_write(
                &temp,
                signer.socket_path(),
                rpc,
                source,
                base_config(),
                confirm,
                &mut io,
                None,
            );
            let report = outcome.report.expect("report");
            let expected = match mode {
                SignerMode::Locked => WriteErrorCode::SignerLocked,
                SignerMode::Denied => WriteErrorCode::SignerDenied,
                SignerMode::WrongSignedKey => WriteErrorCode::SignerIdentityMismatch,
                _ => WriteErrorCode::SignerProviderUnsupported,
            };
            assert_eq!(report.error_code(), Some(expected), "mode rejected");
            assert_eq!(report.status(), WriteStatus::FailedBeforeSignature);
        } else {
            let report = first.report.expect("report");
            assert_eq!(
                report.error_code(),
                Some(WriteErrorCode::SignerProviderUnsupported)
            );
        }
    }

    // Signer unavailable (no socket) -> refused without chain reads.
    {
        let temp2 = TempDir::new("unavail");
        let key = runtime_key();
        let wallet = wallet_for(&key);
        let socket =
            SignerSocketPath::parse(temp2.path.join("missing.sock").to_str().unwrap()).unwrap();
        let rpc = ScriptedRpc::new();
        let (accounts, obligations) = adapt_fixture("existing-7u3.json", &wallet, false);
        let source = ScriptedSource::new(accounts).with_page(page_with(obligations));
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
            socket,
            rpc.clone(),
            source,
            base_config(),
            request,
            &mut io,
            None,
        );
        assert_eq!(
            outcome.report.expect("report").error_code(),
            Some(WriteErrorCode::SignerUnavailable)
        );
        assert!(rpc.methods().is_empty());
    }

    // Signer identity public key mismatch.
    {
        let key = runtime_key();
        let other_key = runtime_key();
        let wallet = wallet_for(&key);
        let signer = FakeSignerServer::start(&temp.path, other_key, SignerMode::Normal);
        let rpc = ScriptedRpc::new();
        let (accounts, obligations) = adapt_fixture("existing-7u3.json", &wallet, false);
        let source = ScriptedSource::new(accounts).with_page(page_with(obligations));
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
            signer.socket_path(),
            rpc,
            source,
            base_config(),
            request,
            &mut io,
            None,
        );
        assert_eq!(
            outcome.report.expect("report").error_code(),
            Some(WriteErrorCode::SignerIdentityMismatch)
        );
        assert_eq!(signer.sign_calls(), 0);
    }
}

#[test]
fn reservation_of_signature_and_confirmation_failures_do_not_sign() {
    let temp = TempDir::new("confirm");
    let key = runtime_key();
    let wallet = wallet_for(&key);
    let signer = FakeSignerServer::start(&temp.path, key, SignerMode::Normal);
    let (accounts, obligations) = adapt_fixture("existing-7u3.json", &wallet, false);
    let rpc = ScriptedRpc::new();
    let source = ScriptedSource::new(accounts.clone()).with_page(page_with(obligations.clone()));
    let mut io = TestIo::new();
    let request = write_request(
        WriteOperation::DepositCollateral,
        wallet.clone(),
        MARKET_7U3,
        RESERVE_7U3,
        None,
        AmountSpec::LiquidityBaseUnits(1_000_001),
        OutputMode::Json,
        None,
    );
    let first = execute_write(
        &temp,
        signer.socket_path(),
        rpc.clone(),
        source,
        base_config(),
        request.clone(),
        &mut io,
        None,
    );
    let digest = *first.preview.expect("preview").confirmation_digest();

    // Wrong digest fails before any signature request.
    let source = ScriptedSource::new(accounts.clone()).with_page(page_with(obligations.clone()));
    let mut wrong = request.clone();
    wrong.confirm_digest = Some(ConfirmationDigest::from_bytes([0u8; 32]));
    let outcome = execute_write(
        &temp,
        signer.socket_path(),
        rpc.clone(),
        source,
        base_config(),
        wrong,
        &mut io,
        None,
    );
    let report = outcome.report.expect("report");
    assert_eq!(report.status(), WriteStatus::FailedBeforeSignature);
    assert_eq!(
        report.error_code(),
        Some(WriteErrorCode::ConfirmationDigestMismatch)
    );
    assert_eq!(signer.sign_calls(), 0);

    // Confirmation expiry using a ticking clock: first now() preview time, second
    // now() confirmation time exceeds configured TTL.
    let source = ScriptedSource::new(accounts.clone()).with_page(page_with(obligations.clone()));
    let mut confirm = request.clone();
    confirm.confirm_digest = Some(digest);
    let clock = TickingClock {
        now: Rc::new(RefCell::new(NOW)),
        step_millis: 60_000,
    };
    let outcome = execute_write(
        &temp,
        signer.socket_path(),
        rpc.clone(),
        source,
        base_config().with_write_confirmation_ttl(Duration::from_secs(30)),
        confirm,
        &mut io,
        Some(clock),
    );
    let report = outcome.report.expect("report");
    assert_eq!(report.status(), WriteStatus::NeedsPreview);
    assert_eq!(
        report.error_code(),
        Some(WriteErrorCode::ConfirmationExpired)
    );
    assert_eq!(signer.sign_calls(), 0);

    // TTY interactive decline via injected HostIo answer.
    let source = ScriptedSource::new(accounts).with_page(page_with(obligations));
    let mut text_request = request;
    text_request.mode = OutputMode::Text;
    let mut decline_io = TestIo::new();
    decline_io.confirm_answer = Some(Ok(WriteConfirmationAnswer::Declined));
    let outcome = execute_write(
        &temp,
        signer.socket_path(),
        rpc,
        source,
        base_config(),
        text_request,
        &mut decline_io,
        None,
    );
    let report = outcome.report.expect("report");
    assert_eq!(report.status(), WriteStatus::Cancelled);
    assert_eq!(
        report.error_code(),
        Some(WriteErrorCode::ConfirmationRequired)
    );
    assert_eq!(signer.sign_calls(), 0);
}

#[test]
fn simulation_failure_submit_unknown_and_same_bytes_resend_are_fail_closed() {
    let temp = TempDir::new("sim");

    // Simulation failure before signature.
    {
        let key = runtime_key();
        let wallet = wallet_for(&key);
        let signer = FakeSignerServer::start(&temp.path, key, SignerMode::Normal);
        let rpc = ScriptedRpc::new();
        rpc.state
            .borrow_mut()
            .simulations
            .push_back(SimScript::Fail("InsufficientLiquidity".to_string()));
        let (accounts, obligations) = adapt_fixture("existing-7u3.json", &wallet, false);
        let source =
            ScriptedSource::new(accounts.clone()).with_page(page_with(obligations.clone()));
        let mut io = TestIo::new();
        let request = write_request(
            WriteOperation::DepositCollateral,
            wallet.clone(),
            MARKET_7U3,
            RESERVE_7U3,
            None,
            AmountSpec::LiquidityBaseUnits(1_000_001),
            OutputMode::Json,
            None,
        );
        let first = execute_write(
            &temp,
            signer.socket_path(),
            rpc.clone(),
            source,
            base_config(),
            request.clone(),
            &mut io,
            None,
        );
        let digest = *first.preview.expect("preview").confirmation_digest();
        let source = ScriptedSource::new(accounts).with_page(page_with(obligations));
        let mut confirm = request;
        confirm.confirm_digest = Some(digest);
        let outcome = execute_write(
            &temp,
            signer.socket_path(),
            rpc,
            source,
            base_config(),
            confirm,
            &mut io,
            None,
        );
        let report = outcome.report.expect("report");
        assert_eq!(report.status(), WriteStatus::SimulationFailed);
        assert_eq!(
            report.error_code(),
            Some(WriteErrorCode::InsufficientLiquidity)
        );
        assert_eq!(signer.sign_calls(), 0);
    }

    // Submit ambiguous -> status absent -> resend same bytes -> confirmed.
    {
        let key = runtime_key();
        let wallet = wallet_for(&key);
        let signer = FakeSignerServer::start(&temp.path, key, SignerMode::Normal);
        let rpc = ScriptedRpc::new();
        {
            let mut state = rpc.state.borrow_mut();
            state.sends.push_back(SendScript::Timeout);
            state.sends.push_back(SendScript::Accepted);
            state.statuses.push_back(StatusScript::NotFound);
            state.statuses.push_back(StatusScript::Confirmed(999));
        }
        let (accounts, obligations) = adapt_fixture("existing-7u3.json", &wallet, false);
        let source =
            ScriptedSource::new(accounts.clone()).with_page(page_with(obligations.clone()));
        let mut io = TestIo::new();
        let request = write_request(
            WriteOperation::DepositCollateral,
            wallet.clone(),
            MARKET_7U3,
            RESERVE_7U3,
            None,
            AmountSpec::LiquidityBaseUnits(1_000_001),
            OutputMode::Json,
            None,
        );
        let first = execute_write(
            &temp,
            signer.socket_path(),
            rpc.clone(),
            source,
            base_config(),
            request.clone(),
            &mut io,
            None,
        );
        let digest = *first.preview.expect("preview").confirmation_digest();
        let source = ScriptedSource::new(accounts).with_page(page_with(obligations));
        let mut confirm = request;
        confirm.confirm_digest = Some(digest);
        let outcome = execute_write(
            &temp,
            signer.socket_path(),
            rpc.clone(),
            source,
            base_config(),
            confirm,
            &mut io,
            None,
        );
        let report = outcome.report.expect("report");
        assert_eq!(report.status(), WriteStatus::Confirmed);
        assert_eq!(signer.sign_calls(), 1, "resend must not re-sign");
        let payloads = rpc.sent_payloads();
        assert_eq!(payloads.len(), 2);
        assert_eq!(
            payloads[0], payloads[1],
            "resends must use identical signed bytes"
        );
    }

    // Bound exceeded on resend attempts -> SubmittedUnknown with signature.
    {
        let key = runtime_key();
        let wallet = wallet_for(&key);
        let signer = FakeSignerServer::start(&temp.path, key, SignerMode::Normal);
        let rpc = ScriptedRpc::new();
        {
            let mut state = rpc.state.borrow_mut();
            state.sends.push_back(SendScript::Timeout);
            state.sends.push_back(SendScript::Timeout);
            state.sends.push_back(SendScript::Timeout);
            for _ in 0..4 {
                state.statuses.push_back(StatusScript::NotFound);
            }
        }
        let (accounts, obligations) = adapt_fixture("existing-7u3.json", &wallet, false);
        let source =
            ScriptedSource::new(accounts.clone()).with_page(page_with(obligations.clone()));
        let mut io = TestIo::new();
        let request = write_request(
            WriteOperation::DepositCollateral,
            wallet.clone(),
            MARKET_7U3,
            RESERVE_7U3,
            None,
            AmountSpec::LiquidityBaseUnits(1_000_001),
            OutputMode::Json,
            None,
        );
        let first = execute_write(
            &temp,
            signer.socket_path(),
            rpc.clone(),
            source,
            base_config(),
            request.clone(),
            &mut io,
            None,
        );
        let digest = *first.preview.expect("preview").confirmation_digest();
        let source = ScriptedSource::new(accounts).with_page(page_with(obligations));
        let mut confirm = request;
        confirm.confirm_digest = Some(digest);
        let outcome = execute_write(
            &temp,
            signer.socket_path(),
            rpc.clone(),
            source,
            base_config().with_write_attempts(2, 1),
            confirm,
            &mut io,
            None,
        );
        let report = outcome.report.expect("report");
        assert_eq!(report.status(), WriteStatus::SubmittedUnknown);
        assert_eq!(report.error_code(), Some(WriteErrorCode::SubmitUnknown));
        assert!(report.signature().is_some());
        assert_eq!(signer.sign_calls(), 1);
        assert_eq!(rpc.sent_payloads().len(), 2);
    }

    // Signed transaction expired before broadcast is never sent or re-signed.
    {
        let key = runtime_key();
        let wallet = wallet_for(&key);
        let signer = FakeSignerServer::start(&temp.path, key, SignerMode::Normal);
        let rpc = ScriptedRpc::new();
        rpc.state
            .borrow_mut()
            .block_heights
            .push_back(Ok(LAST_VALID_HEIGHT + 1));
        let (accounts, obligations) = adapt_fixture("existing-7u3.json", &wallet, false);
        let source =
            ScriptedSource::new(accounts.clone()).with_page(page_with(obligations.clone()));
        let mut io = TestIo::new();
        let request = write_request(
            WriteOperation::DepositCollateral,
            wallet.clone(),
            MARKET_7U3,
            RESERVE_7U3,
            None,
            AmountSpec::LiquidityBaseUnits(1_000_001),
            OutputMode::Json,
            None,
        );
        let first = execute_write(
            &temp,
            signer.socket_path(),
            rpc.clone(),
            source,
            base_config(),
            request.clone(),
            &mut io,
            None,
        );
        let digest = *first.preview.expect("preview").confirmation_digest();
        let source = ScriptedSource::new(accounts).with_page(page_with(obligations));
        let mut confirm = request;
        confirm.confirm_digest = Some(digest);
        let outcome = execute_write(
            &temp,
            signer.socket_path(),
            rpc.clone(),
            source,
            base_config(),
            confirm,
            &mut io,
            None,
        );
        let report = outcome.report.expect("report");
        assert_eq!(report.status(), WriteStatus::NotConfirmed);
        assert_eq!(
            report.error_code(),
            Some(WriteErrorCode::ExpiredBeforeBroadcast)
        );
        assert_eq!(signer.sign_calls(), 1);
        assert!(rpc.sent_payloads().is_empty());
    }
}

#[test]
fn preflight_fail_closed_states_and_binding_store_are_not_modified() {
    let temp = TempDir::new("preflight");
    let key = runtime_key();
    let wallet = wallet_for(&key);
    let signer = FakeSignerServer::start(&temp.path, key, SignerMode::Normal);
    let store = LocalStore::new(&temp.path);

    // Bind a public address first, snapshot the binding file contents.
    {
        let mut io = TestIo::new();
        let mut runner = RealTaskRunner::new(
            store.clone(),
            Box::new(DummyPortfolioTransport),
            PortfolioConfig::default(),
            Box::new(ScriptedSource::new(BTreeMap::new())),
            Box::new(MetricTable::new()),
            Box::new(TestTerminal),
        );
        let fixed = FixedClock::new(Timestamp::from_millis(NOW));
        let host = Host::new(&mut runner, &fixed, &mut io, base_config());
        // Use read-only bind via a simple HostIo implementing read_address is not
        // available here; instead write binding via store task directly.
        let proposal = ConditionalWriteProposal {
            scope: Scope::new("default", Network::MainnetBeta),
            expected_revision: Revision::INITIAL,
            change: BindingChange::Set(wallet.clone()),
        };
        let result = kamino_agent_plugin_store::StoreWriteTask::new(&store)
            .run(&proposal)
            .result;
        assert!(matches!(result, StoreWriteResult::Applied(_)));
        let _ = host;
        let _ = &mut io;
    };
    let snapshot_files = |root: &Path| -> Vec<(PathBuf, Vec<u8>)> {
        fn collect(dir: &Path, out: &mut Vec<(PathBuf, Vec<u8>)>) {
            let Ok(entries) = fs::read_dir(dir) else {
                return;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    collect(&path, out);
                } else if path.file_name().and_then(|n| n.to_str()) != Some("sign.sock") {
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
    assert!(!before_files.is_empty());

    // Use read-only binding (no --wallet) on a write; store must not change.
    let (accounts, obligations) = adapt_fixture("existing-7u3.json", &wallet, false);
    let rpc = ScriptedRpc::new();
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
    let source = ScriptedSource::new(accounts).with_page(page_with(obligations));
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
    assert!(outcome.preview.is_some());
    let after_files = snapshot_files(&temp.path);
    assert_eq!(before_files, after_files, "binding store must not change");

    // Non-mainnet rejects before signer or RPC.
    {
        let rpc = ScriptedRpc::new();
        let (accounts, obligations) = adapt_fixture("existing-7u3.json", &wallet, false);
        let source = ScriptedSource::new(accounts).with_page(page_with(obligations));
        let mut io = TestIo::new();
        let mut request = write_request(
            WriteOperation::DepositCollateral,
            wallet.clone(),
            MARKET_7U3,
            RESERVE_7U3,
            None,
            AmountSpec::LiquidityBaseUnits(1_000_001),
            OutputMode::Json,
            None,
        );
        request.scope = Scope::new("default", Network::Devnet);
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
        assert_eq!(
            outcome.report.expect("report").error_code(),
            Some(WriteErrorCode::UnsupportedNetwork)
        );
        assert!(rpc.methods().is_empty());
    }

    // Reserve state fail closed: obsolete reserve.
    {
        let rpc = ScriptedRpc::new();
        let (mut accounts, obligations) = adapt_fixture("existing-7u3.json", &wallet, false);
        accounts.get_mut(RESERVE_7U3).unwrap().data[4856] = 1;
        let source = ScriptedSource::new(accounts).with_page(page_with(obligations));
        let mut io = TestIo::new();
        let request = write_request(
            WriteOperation::DepositCollateral,
            wallet.clone(),
            MARKET_7U3,
            RESERVE_7U3,
            None,
            AmountSpec::LiquidityBaseUnits(1_000_001),
            OutputMode::Json,
            None,
        );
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
        assert_eq!(
            outcome.report.expect("report").error_code(),
            Some(WriteErrorCode::ReserveObsolete)
        );
        assert_eq!(signer.sign_calls(), 0);
    }

    // Insufficient SOL for create rent.
    {
        let rpc = ScriptedRpc::new();
        rpc.state.borrow_mut().balance = Some(1_000);
        let (accounts, _) = adapt_fixture("no-obligation-7u3.json", &wallet, false);
        let source = ScriptedSource::new(accounts).with_page(empty_page());
        let mut io = TestIo::new();
        let request = write_request(
            WriteOperation::DepositCollateral,
            wallet.clone(),
            MARKET_7U3,
            RESERVE_7U3,
            None,
            AmountSpec::LiquidityBaseUnits(1_000_001),
            OutputMode::Json,
            None,
        );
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
        assert_eq!(
            outcome.report.expect("report").error_code(),
            Some(WriteErrorCode::InsufficientRentBalance)
        );
        assert_eq!(signer.sign_calls(), 0);
    }

    // Rent query failure is never treated as zero.
    {
        let rpc = ScriptedRpc::new();
        rpc.state.borrow_mut().rent_error_bytes = Some(3344);
        let (accounts, _) = adapt_fixture("no-obligation-7u3.json", &wallet, false);
        let source = ScriptedSource::new(accounts).with_page(empty_page());
        let mut io = TestIo::new();
        let request = write_request(
            WriteOperation::DepositCollateral,
            wallet.clone(),
            MARKET_7U3,
            RESERVE_7U3,
            None,
            AmountSpec::LiquidityBaseUnits(1_000_001),
            OutputMode::Json,
            None,
        );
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
        assert_eq!(
            outcome.report.expect("report").error_code(),
            Some(WriteErrorCode::RentEstimateUnavailable)
        );
    }
}

#[test]
fn create_obligation_simulation_failure_does_not_record_created() {
    let temp = TempDir::new("create-sim-fail");
    let key = runtime_key();
    let wallet = wallet_for(&key);
    let signer = FakeSignerServer::start(&temp.path, key, SignerMode::Normal);
    let rpc = ScriptedRpc::new();
    let (accounts, _) = adapt_fixture("no-obligation-7u3.json", &wallet, false);
    let source = ScriptedSource::new(accounts.clone()).with_page(empty_page());
    let mut io = TestIo::new();
    let request = write_request(
        WriteOperation::DepositCollateral,
        wallet.clone(),
        MARKET_7U3,
        RESERVE_7U3,
        None,
        AmountSpec::LiquidityBaseUnits(1_000_001),
        OutputMode::Json,
        None,
    );
    let first = execute_write(
        &temp,
        signer.socket_path(),
        rpc.clone(),
        source,
        base_config(),
        request.clone(),
        &mut io,
        None,
    );
    let digest = *first.preview.expect("preview").confirmation_digest();
    rpc.state
        .borrow_mut()
        .simulations
        .push_back(SimScript::Fail("InsufficientRentBalance".to_string()));
    let source = ScriptedSource::new(accounts).with_page(empty_page());
    let mut confirm = request;
    confirm.confirm_digest = Some(digest);
    let outcome = execute_write(
        &temp,
        signer.socket_path(),
        rpc,
        source,
        base_config(),
        confirm,
        &mut io,
        None,
    );
    let report = outcome.report.expect("report");
    assert_eq!(report.status(), WriteStatus::SimulationFailed);
    assert_eq!(
        report.error_code(),
        Some(WriteErrorCode::InsufficientRentBalance)
    );
    assert!(report.created_obligation().is_none());
    assert!(!report.created_user_metadata());
    assert!(matches!(
        report.obligation_action(),
        WriteObligationAction::Existing { .. }
    ));
    assert_eq!(signer.sign_calls(), 0);
}

#[test]
fn tty_confirmation_emits_preview_then_report_and_signs_once() {
    let temp = TempDir::new("tty");
    let key = runtime_key();
    let wallet = wallet_for(&key);
    let signer = FakeSignerServer::start(&temp.path, key, SignerMode::Normal);
    let rpc = ScriptedRpc::new();
    rpc.state
        .borrow_mut()
        .statuses
        .push_back(StatusScript::Confirmed(444));
    let (accounts, obligations) = adapt_fixture("existing-7u3.json", &wallet, false);
    let source = ScriptedSource::new(accounts).with_page(page_with(obligations));
    let mut io = TestIo::new();
    io.confirm_answer = Some(Ok(WriteConfirmationAnswer::Confirmed));
    let request = write_request(
        WriteOperation::DepositCollateral,
        wallet,
        MARKET_7U3,
        RESERVE_7U3,
        None,
        AmountSpec::LiquidityBaseUnits(1_000_001),
        OutputMode::Text,
        None,
    );
    let outcome = execute_write(
        &temp,
        signer.socket_path(),
        rpc,
        source,
        base_config(),
        request,
        &mut io,
        None,
    );
    let report = outcome.report.expect("report");
    assert_eq!(report.status(), WriteStatus::Confirmed);
    assert_eq!(signer.sign_calls(), 1);
    assert_eq!(io.prompts.len(), 1);
    assert_eq!(io.outputs.len(), 2, "preview then write report");
    assert!(
        io.outputs[0]
            .content
            .contains("Schema version: tx-preview/v1")
    );
    assert!(io.outputs[1].content.contains("Status: confirmed"));
}

#[test]
fn submit_duplicate_rejected_status_failure_and_expired_paths_are_final() {
    let temp = TempDir::new("submit-paths");
    let key = runtime_key();
    let wallet = wallet_for(&key);
    let signer = FakeSignerServer::start(&temp.path, key, SignerMode::Normal);
    let (accounts, obligations) = adapt_fixture("existing-7u3.json", &wallet, false);

    // Duplicate accepted then confirmed.
    {
        let rpc = ScriptedRpc::new();
        {
            let mut state = rpc.state.borrow_mut();
            state.sends.push_back(SendScript::Duplicate);
            state.statuses.push_back(StatusScript::Confirmed(611));
        }
        let source =
            ScriptedSource::new(accounts.clone()).with_page(page_with(obligations.clone()));
        let mut io = TestIo::new();
        let req = write_request(
            WriteOperation::DepositCollateral,
            wallet.clone(),
            MARKET_7U3,
            RESERVE_7U3,
            None,
            AmountSpec::LiquidityBaseUnits(1_000_001),
            OutputMode::Json,
            None,
        );
        let preview = execute_write(
            &temp,
            signer.socket_path(),
            rpc.clone(),
            source,
            base_config(),
            req.clone(),
            &mut io,
            None,
        )
        .preview
        .unwrap();
        let source =
            ScriptedSource::new(accounts.clone()).with_page(page_with(obligations.clone()));
        let mut confirm = req;
        confirm.confirm_digest = Some(*preview.confirmation_digest());
        let report = execute_write(
            &temp,
            signer.socket_path(),
            rpc,
            source,
            base_config(),
            confirm,
            &mut io,
            None,
        )
        .report
        .unwrap();
        assert_eq!(report.status(), WriteStatus::Confirmed);
        assert_eq!(report.slot(), Some(Slot(611)));
    }

    // Preflight rejection is FailedBeforeBroadcast with signature recorded.
    {
        let rpc = ScriptedRpc::new();
        rpc.state
            .borrow_mut()
            .sends
            .push_back(SendScript::PreflightError(
                "InsufficientLiquidity".to_string(),
            ));
        let source =
            ScriptedSource::new(accounts.clone()).with_page(page_with(obligations.clone()));
        let mut io = TestIo::new();
        let req = write_request(
            WriteOperation::DepositCollateral,
            wallet.clone(),
            MARKET_7U3,
            RESERVE_7U3,
            None,
            AmountSpec::LiquidityBaseUnits(1_000_001),
            OutputMode::Json,
            None,
        );
        let preview = execute_write(
            &temp,
            signer.socket_path(),
            rpc.clone(),
            source,
            base_config(),
            req.clone(),
            &mut io,
            None,
        )
        .preview
        .unwrap();
        let source =
            ScriptedSource::new(accounts.clone()).with_page(page_with(obligations.clone()));
        let mut confirm = req;
        confirm.confirm_digest = Some(*preview.confirmation_digest());
        let report = execute_write(
            &temp,
            signer.socket_path(),
            rpc,
            source,
            base_config(),
            confirm,
            &mut io,
            None,
        )
        .report
        .unwrap();
        assert_eq!(report.status(), WriteStatus::FailedBeforeBroadcast);
        assert_eq!(
            report.error_code(),
            Some(WriteErrorCode::InsufficientLiquidity)
        );
        assert!(report.signature().is_some());
    }

    // Confirmed but failed on chain -> Failed.
    {
        let rpc = ScriptedRpc::new();
        {
            let mut state = rpc.state.borrow_mut();
            state.sends.push_back(SendScript::Accepted);
            state
                .statuses
                .push_back(StatusScript::Failed("InsufficientLiquidity".to_string()));
        }
        let source =
            ScriptedSource::new(accounts.clone()).with_page(page_with(obligations.clone()));
        let mut io = TestIo::new();
        let req = write_request(
            WriteOperation::DepositCollateral,
            wallet.clone(),
            MARKET_7U3,
            RESERVE_7U3,
            None,
            AmountSpec::LiquidityBaseUnits(1_000_001),
            OutputMode::Json,
            None,
        );
        let preview = execute_write(
            &temp,
            signer.socket_path(),
            rpc.clone(),
            source,
            base_config(),
            req.clone(),
            &mut io,
            None,
        )
        .preview
        .unwrap();
        let source =
            ScriptedSource::new(accounts.clone()).with_page(page_with(obligations.clone()));
        let mut confirm = req;
        confirm.confirm_digest = Some(*preview.confirmation_digest());
        let report = execute_write(
            &temp,
            signer.socket_path(),
            rpc,
            source,
            base_config(),
            confirm,
            &mut io,
            None,
        )
        .report
        .unwrap();
        assert_eq!(report.status(), WriteStatus::Failed);
        assert_eq!(
            report.error_code(),
            Some(WriteErrorCode::InsufficientLiquidity)
        );
    }

    // Blockhash expires during status waiting -> NotConfirmed.
    {
        let rpc = ScriptedRpc::new();
        {
            let mut state = rpc.state.borrow_mut();
            state.sends.push_back(SendScript::Accepted);
            state.statuses.push_back(StatusScript::NotFound);
            state.block_heights.push_back(Ok(900)); // before broadcast
            state.block_heights.push_back(Ok(LAST_VALID_HEIGHT + 1)); // during polling
        }
        let source =
            ScriptedSource::new(accounts.clone()).with_page(page_with(obligations.clone()));
        let mut io = TestIo::new();
        let req = write_request(
            WriteOperation::DepositCollateral,
            wallet.clone(),
            MARKET_7U3,
            RESERVE_7U3,
            None,
            AmountSpec::LiquidityBaseUnits(1_000_001),
            OutputMode::Json,
            None,
        );
        let preview = execute_write(
            &temp,
            signer.socket_path(),
            rpc.clone(),
            source,
            base_config(),
            req.clone(),
            &mut io,
            None,
        )
        .preview
        .unwrap();
        let source =
            ScriptedSource::new(accounts.clone()).with_page(page_with(obligations.clone()));
        let mut confirm = req;
        confirm.confirm_digest = Some(*preview.confirmation_digest());
        let report = execute_write(
            &temp,
            signer.socket_path(),
            rpc,
            source,
            base_config(),
            confirm,
            &mut io,
            None,
        )
        .report
        .unwrap();
        assert_eq!(report.status(), WriteStatus::NotConfirmed);
        assert_eq!(report.error_code(), Some(WriteErrorCode::NotConfirmed));
        assert!(report.signature().is_some());
    }
}

#[test]
fn host_preflight_fail_closed_matrix_maps_fixed_error_codes() {
    let temp = TempDir::new("matrix");
    let key = runtime_key();
    let wallet = wallet_for(&key);
    let signer = FakeSignerServer::start(&temp.path, key, SignerMode::Normal);

    type Mutation = Box<dyn Fn(&mut BTreeMap<String, ChainAccount>, &WalletAddress)>;
    let deposit_cases: Vec<(WriteErrorCode, Mutation)> = vec![
        (
            WriteErrorCode::ReserveVersionMismatch,
            Box::new(|accounts, _| accounts.get_mut(RESERVE_7U3).unwrap().data[8] = 2),
        ),
        (
            WriteErrorCode::ReserveObsolete,
            Box::new(|accounts, _| accounts.get_mut(RESERVE_7U3).unwrap().data[4856] = 1),
        ),
        (
            WriteErrorCode::ReserveEmergencyMode,
            Box::new(|accounts, _| accounts.get_mut(RESERVE_7U3).unwrap().data[4864] = 1),
        ),
        (
            WriteErrorCode::ReserveStale,
            Box::new(|accounts, _| accounts.get_mut(RESERVE_7U3).unwrap().data[24] = 1),
        ),
        (
            WriteErrorCode::CollateralStakedInFarm,
            Box::new(|accounts, _| {
                write_pubkey(
                    &mut accounts.get_mut(RESERVE_7U3).unwrap().data,
                    64,
                    Pubkey::from_str("FarmsPZpWu9i7Kky8tPN37rs2TpmMrAZrC7S7vJa91Hr")
                        .unwrap()
                        .to_bytes(),
                );
            }),
        ),
        (
            WriteErrorCode::ReserveMarketMismatch,
            Box::new(|accounts, _| {
                write_pubkey(
                    &mut accounts.get_mut(RESERVE_7U3).unwrap().data,
                    32,
                    Pubkey::from_str(MARKET_BTU).unwrap().to_bytes(),
                );
            }),
        ),
        (
            WriteErrorCode::ObligationStale,
            Box::new(|accounts, _| accounts.get_mut(OBLIGATION_7U3).unwrap().data[24] = 1),
        ),
        (
            WriteErrorCode::ObligationMarketMismatch,
            Box::new(|accounts, _| {
                write_pubkey(
                    &mut accounts.get_mut(OBLIGATION_7U3).unwrap().data,
                    32,
                    Pubkey::from_str(MARKET_BTU).unwrap().to_bytes(),
                );
            }),
        ),
        (
            WriteErrorCode::ObligationOwnerMismatch,
            Box::new(|accounts, wallet| {
                let mut other = wallet.bytes();
                other[0] ^= 0xff;
                write_pubkey(
                    &mut accounts.get_mut(OBLIGATION_7U3).unwrap().data,
                    64,
                    other,
                );
            }),
        ),
        (
            WriteErrorCode::DepositLimitExceeded,
            Box::new(|accounts, _| {
                write_u64(
                    &mut accounts.get_mut(RESERVE_7U3).unwrap().data,
                    5016,
                    1_000,
                )
            }),
        ),
        (
            WriteErrorCode::DepositDisabledOutsideElevationGroup,
            Box::new(|accounts, _| {
                let data = &mut accounts.get_mut(RESERVE_7U3).unwrap().data;
                data[4870] = 10;
                data[5500] = 1;
            }),
        ),
        (
            WriteErrorCode::MaxReservesAsCollateral,
            Box::new(|accounts, _| {
                let data = &mut accounts.get_mut(OBLIGATION_7U3).unwrap().data;
                for index in 0..8 {
                    let base = 96 + index * 136;
                    write_pubkey(
                        data,
                        base,
                        Pubkey::from_str(RESERVE_7U3_BORROW).unwrap().to_bytes(),
                    );
                    write_u64(data, base + 32, 1);
                }
            }),
        ),
        (
            WriteErrorCode::SourceTokenAccountMissing,
            Box::new(|accounts, wallet| {
                let ata = derive_ata(wallet, USDC_MINT);
                let removed = accounts.remove(&ata);
                assert!(removed.is_some());
            }),
        ),
        (
            WriteErrorCode::InsufficientAmount,
            Box::new(|accounts, wallet| {
                let ata = derive_ata(wallet, USDC_MINT);
                write_u64(&mut accounts.get_mut(&ata).unwrap().data, 64, 1);
            }),
        ),
    ];
    for (expected, mutate) in deposit_cases {
        let (mut accounts, obligations) = adapt_fixture("existing-7u3.json", &wallet, false);
        mutate(&mut accounts, &wallet);
        let source = ScriptedSource::new(accounts).with_page(page_with(obligations));
        let mut io = TestIo::new();
        let req = write_request(
            WriteOperation::DepositCollateral,
            wallet.clone(),
            MARKET_7U3,
            RESERVE_7U3,
            None,
            AmountSpec::LiquidityBaseUnits(1_000_001),
            OutputMode::Json,
            None,
        );
        let report = execute_write(
            &temp,
            signer.socket_path(),
            ScriptedRpc::new(),
            source,
            base_config(),
            req,
            &mut io,
            None,
        )
        .report
        .unwrap();
        assert!(report.error_code().is_some(), "expected {expected:?}");
        assert_eq!(
            report.error_code().unwrap(),
            expected,
            "unexpected failure code; report issues: {:?}",
            report.issues()
        );
        assert_eq!(report.status(), WriteStatus::Refused);
    }

    // Create path corrupt UserMetadata.
    {
        let (mut accounts, _) = adapt_fixture("no-obligation-7u3.json", &wallet, true);
        let pda = derive_user_metadata_pda(&wallet);
        accounts.get_mut(&pda).unwrap().data[0] ^= 0xff;
        let source = ScriptedSource::new(accounts).with_page(empty_page());
        let mut io = TestIo::new();
        let req = write_request(
            WriteOperation::DepositCollateral,
            wallet.clone(),
            MARKET_7U3,
            RESERVE_7U3,
            None,
            AmountSpec::LiquidityBaseUnits(1_000_001),
            OutputMode::Json,
            None,
        );
        let report = execute_write(
            &temp,
            signer.socket_path(),
            ScriptedRpc::new(),
            source,
            base_config(),
            req,
            &mut io,
            None,
        )
        .report
        .unwrap();
        assert_eq!(
            report.error_code(),
            Some(WriteErrorCode::UserMetadataInvalid)
        );
    }

    // Withdraw fail-closed conditions (existing 7u3 with borrows).
    let withdraw_cases: Vec<(WriteErrorCode, Mutation)> = vec![
        (
            WriteErrorCode::InsufficientLiquidity,
            Box::new(|accounts, _| {
                write_u64(&mut accounts.get_mut(RESERVE_7U3).unwrap().data, 224, 1)
            }),
        ),
        (
            WriteErrorCode::WithdrawQueueRequired,
            Box::new(|accounts, _| {
                let data = &mut accounts.get_mut(RESERVE_7U3).unwrap().data;
                write_u64(data, 224, 1);
                write_u64(data, 6968, 900_000_000);
            }),
        ),
        (
            WriteErrorCode::WithdrawalCapReached,
            Box::new(|accounts, _| {
                let data = &mut accounts.get_mut(RESERVE_7U3).unwrap().data;
                write_i64(data, 5416, 100);
                write_i64(data, 5424, 0);
                write_u64(data, 5432, 1_700_000_000);
                write_u64(data, 5440, 1_000);
            }),
        ),
        (
            WriteErrorCode::WithdrawWouldViolateHealth,
            Box::new(|accounts, _| {
                let data = &mut accounts.get_mut(OBLIGATION_7U3).unwrap().data;
                write_u128(data, 2240, 575 * SCALE_SF);
            }),
        ),
        (
            WriteErrorCode::DestinationTokenAccountUnavailable,
            Box::new(|accounts, wallet| {
                let ata = derive_ata(wallet, USDC_MINT);
                let data = &mut accounts.get_mut(&ata).unwrap().data;
                write_pubkey(data, 0, Pubkey::from_str(USDC_MINT).unwrap().to_bytes());
                write_pubkey(data, 32, other_pubkey(200));
            }),
        ),
    ];
    for (expected, mutate) in withdraw_cases {
        let (mut accounts, obligations) = adapt_fixture("existing-7u3.json", &wallet, false);
        mutate(&mut accounts, &wallet);
        let source = ScriptedSource::new(accounts).with_page(page_with(obligations));
        let mut io = TestIo::new();
        let req = write_request(
            WriteOperation::WithdrawCollateral,
            wallet.clone(),
            MARKET_7U3,
            RESERVE_7U3,
            None,
            AmountSpec::CollateralBaseUnits(100_000_000),
            OutputMode::Json,
            None,
        );
        let report = execute_write(
            &temp,
            signer.socket_path(),
            ScriptedRpc::new(),
            source,
            base_config(),
            req,
            &mut io,
            None,
        )
        .report
        .unwrap();
        assert_eq!(report.error_code(), Some(expected), "withdraw matrix");
        assert_eq!(report.status(), WriteStatus::Refused);
    }

    // Withdraw from a reserve with no deposit in the obligation.
    {
        let (accounts, obligations) = adapt_fixture("existing-7u3.json", &wallet, false);
        let source = ScriptedSource::new(accounts).with_page(page_with(obligations));
        let mut io = TestIo::new();
        let req = write_request(
            WriteOperation::WithdrawCollateral,
            wallet.clone(),
            MARKET_7U3,
            RESERVE_7U3_BORROW,
            None,
            AmountSpec::CollateralBaseUnits(1),
            OutputMode::Json,
            None,
        );
        let report = execute_write(
            &temp,
            signer.socket_path(),
            ScriptedRpc::new(),
            source,
            base_config(),
            req,
            &mut io,
            None,
        )
        .report
        .unwrap();
        assert_eq!(
            report.error_code(),
            Some(WriteErrorCode::ObligationCollateralEmpty)
        );
    }
    assert_eq!(signer.sign_calls(), 0);
}

#[test]
fn simulation_failure_classification_maps_every_fixed_kind_without_signing() {
    let temp = TempDir::new("sim-matrix");
    let key = runtime_key();
    let wallet = wallet_for(&key);
    let signer = FakeSignerServer::start(&temp.path, key, SignerMode::Normal);
    let rpc = ScriptedRpc::new();
    let mut io = TestIo::new();
    let request = write_request(
        WriteOperation::DepositCollateral,
        wallet.clone(),
        MARKET_7U3,
        RESERVE_7U3,
        None,
        AmountSpec::LiquidityBaseUnits(1_000_001),
        OutputMode::Json,
        None,
    );
    let (accounts, obligations) = adapt_fixture("existing-7u3.json", &wallet, false);
    let source = ScriptedSource::new(accounts).with_page(page_with(obligations));
    let digest = *execute_write(
        &temp,
        signer.socket_path(),
        rpc.clone(),
        source,
        base_config(),
        request.clone(),
        &mut io,
        None,
    )
    .preview
    .unwrap()
    .confirmation_digest();

    let cases = [
        (
            "WithdrawTooLarge",
            WriteErrorCode::WithdrawWouldViolateHealth,
        ),
        (
            "WithdrawTooSmall",
            WriteErrorCode::WithdrawWouldViolateHealth,
        ),
        (
            "MaximumWithdrawValueZero",
            WriteErrorCode::WithdrawWouldViolateHealth,
        ),
        (
            "NetValueRemainingTooSmall",
            WriteErrorCode::NetValueRemainingTooSmall,
        ),
        (
            "LiabilitiesBiggerThanAssets",
            WriteErrorCode::LiabilitiesBiggerThanAssets,
        ),
        (
            "WorseLtvThanUnhealthyLtv",
            WriteErrorCode::WorseLtvThanUnhealthyLtv,
        ),
        (
            "ObligationCollateralEmpty",
            WriteErrorCode::ObligationCollateralEmpty,
        ),
        (
            "ObligationInObsoleteReserve",
            WriteErrorCode::ObligationInObsoleteReserve,
        ),
        (
            "InconsistentElevationGroup",
            WriteErrorCode::InconsistentElevationGroup,
        ),
        ("WorseLtvBlocked", WriteErrorCode::WorseLtvBlocked),
        ("DepositLimitExceeded", WriteErrorCode::DepositLimitExceeded),
        (
            "DepositDisabledOutsideElevationGroup",
            WriteErrorCode::DepositDisabledOutsideElevationGroup,
        ),
        (
            "SameElevationGroupMismatch",
            WriteErrorCode::SameElevationGroupMismatch,
        ),
        (
            "MaxReservesAsCollateral",
            WriteErrorCode::MaxReservesAsCollateral,
        ),
        (
            "InsufficientLiquidity",
            WriteErrorCode::InsufficientLiquidity,
        ),
        ("WithdrawalCapReached", WriteErrorCode::WithdrawalCapReached),
        (
            "CollateralStakedInFarm",
            WriteErrorCode::CollateralStakedInFarm,
        ),
        (
            "ObligationPdaOccupied",
            WriteErrorCode::ObligationPdaOccupied,
        ),
        ("UserMetadataInvalid", WriteErrorCode::UserMetadataInvalid),
        (
            "InsufficientRentBalance",
            WriteErrorCode::InsufficientRentBalance,
        ),
        ("ObligationStale", WriteErrorCode::ObligationStale),
        ("ReserveStale", WriteErrorCode::ReserveStale),
        ("ReserveObsolete", WriteErrorCode::ReserveObsolete),
        (
            "ReserveVersionMismatch",
            WriteErrorCode::ReserveVersionMismatch,
        ),
        ("ReserveEmergencyMode", WriteErrorCode::ReserveEmergencyMode),
        (
            "SourceTokenAccountMissing",
            WriteErrorCode::SourceTokenAccountMissing,
        ),
        (
            "DestinationTokenAccountUnavailable",
            WriteErrorCode::DestinationTokenAccountUnavailable,
        ),
        (
            "FarmAccountsMissing",
            WriteErrorCode::CollateralStakedInFarm,
        ),
        ("UnknownFailureText", WriteErrorCode::SimulationFailed),
    ];
    for (text, expected) in cases {
        rpc.state
            .borrow_mut()
            .simulations
            .push_back(SimScript::Fail(text.to_string()));
        let (accounts, obligations) = adapt_fixture("existing-7u3.json", &wallet, false);
        let source = ScriptedSource::new(accounts).with_page(page_with(obligations));
        let mut confirm = request.clone();
        confirm.confirm_digest = Some(digest);
        let report = execute_write(
            &temp,
            signer.socket_path(),
            rpc.clone(),
            source,
            base_config(),
            confirm,
            &mut io,
            None,
        )
        .report
        .unwrap();
        assert_eq!(report.status(), WriteStatus::SimulationFailed);
        assert_eq!(
            report.error_code(),
            Some(expected),
            "simulation text {text}"
        );
        assert!(report.signature().is_none());
    }
    assert_eq!(signer.sign_calls(), 0);
}

#[test]
fn cli_binary_write_commands_reject_missing_signer_and_forbidden_flags_offline() {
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
            .env_remove("KAMINO_RPC_URL")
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
    assert_eq!(report["errorCode"], "SignerUnavailable");
    assert!(!stdout.contains("passphrase"));
    assert!(!stderr.contains("passphrase"));

    // P0 does not expose obligation id/tag flags.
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
    // Withdraw requires one of --collateral-base-units or --all and does not
    // accept liquidity units.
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
    // Read-only commands reject write-only flags.
    let (code, _, _) = run(&["view", "--json", "--wallet", wallet.as_str()]);
    assert_eq!(code, 2);
}
