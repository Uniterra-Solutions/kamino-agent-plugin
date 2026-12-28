#![allow(dead_code, unused_imports)]

pub mod clock;
pub mod iris;
pub mod rpc;
pub mod signer;
pub mod store;
pub mod wire;

use std::fs;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use base64::Engine as _;
use serde_json::{Value, json};
use solana_pubkey::Pubkey;
use uniclaviger_data::bridge::{
    BridgeChain, BridgeMode, BridgeRecipient, BridgeRoute, BridgeStepRecord, BridgeStepState,
    BridgeTransferId, BridgeTransferRecord, BridgeTransferStatus, BridgeWriteStep, CctpDomain,
    EvmAddress, MessageId, UsdcAmount, UsdcFee,
};
use uniclaviger_data::shapes::{MintId, RequestId, Timestamp, WalletAddress};
use uniclaviger_data::write::MessageDigest;
use uniclaviger_host::host::bridge::BridgeRunConfig;

use clock::{RecordingSleeper, TestClock};
use iris::ScriptedIris;
use rpc::ScriptedEvm;
use rpc::ScriptedSolana;
use signer::FakeSigner;
use store::TempRoot;

pub const ETH_URL: &str = "https://bridge-eth.invalid/rpc";
pub const ARB_URL: &str = "https://bridge-arb.invalid/rpc";
pub const SOL_URL: &str = "https://bridge-sol.invalid/rpc";
pub const IRIS_URL: &str = "https://bridge-iris.invalid";
pub const USDC_MINT: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";
pub const TOKEN_PROGRAM: &str = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";
pub const ATA_PROGRAM: &str = "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL";
pub const TM_PROGRAM: &str = "CCTPV2vPZJS2u2BBsUoscuikbYjnpFmbFsvVuJdgUMQe";
pub const MT_PROGRAM: &str = "CCTPV2Sm4AdWt5296sk4P66VBZ7bEhcARwFaaS9YPbeC";
pub const MESSAGE_TRANSMITTER_EVM: &str = "0x81d40f21f12a8f0e3252bccb954d722d4c464b64";
pub const TOKEN_MESSENGER_EVM: &str = "0x28b5a0e9c621a5badaa536219b3a228c8168cf5d";
pub const PAYER_EVM_OTHER: &str = "0x2222222222222222222222222222222222222222";

pub fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .and_then(Path::parent)
        .expect("workspace root")
        .to_path_buf()
}

pub fn fixture_json(relative: &str) -> Value {
    let path = workspace_root().join("fixtures").join(relative);
    let text = fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("read fixture {}: {error}", path.display()));
    serde_json::from_str(&text).expect("fixture JSON")
}

pub fn derive_ata(owner: &WalletAddress) -> WalletAddress {
    let owner_key = Pubkey::new_from_array(owner.bytes());
    let token = Pubkey::from_str(TOKEN_PROGRAM).expect("token program");
    let mint = Pubkey::from_str(USDC_MINT).expect("usdc mint");
    let ata = Pubkey::from_str(ATA_PROGRAM).expect("ata program");
    let (address, _) =
        Pubkey::find_program_address(&[owner_key.as_ref(), token.as_ref(), mint.as_ref()], &ata);
    WalletAddress::from_bytes(address.to_bytes())
}

pub fn mint_account_value() -> Value {
    let mut data = vec![0u8; 82];
    data[44] = 6;
    data[45] = 1;
    json!({
        "lamports": 1_461_600u64,
        "owner": TOKEN_PROGRAM,
        "data": [base64::engine::general_purpose::STANDARD.encode(&data), "base64"],
        "executable": false,
        "rentEpoch": 0u64
    })
}

pub fn ata_account_value(owner: &WalletAddress, amount: u64) -> Value {
    let mut data = vec![0u8; 165];
    let mint = WalletAddress::parse(USDC_MINT).unwrap();
    data[0..32].copy_from_slice(&mint.bytes());
    data[32..64].copy_from_slice(&owner.bytes());
    data[64..72].copy_from_slice(&amount.to_le_bytes());
    data[108] = 1;
    json!({
        "lamports": 2_039_280u64,
        "owner": TOKEN_PROGRAM,
        "data": [base64::engine::general_purpose::STANDARD.encode(&data), "base64"],
        "executable": false,
        "rentEpoch": 0u64
    })
}

pub fn message_sent_account_value(raw: &[u8], rent_payer: &WalletAddress) -> Value {
    let mut data = Vec::new();
    data.extend_from_slice(&[0x83, 0x64, 0x85, 0x38, 0xa6, 0xe1, 0x97, 0x3c]);
    data.extend_from_slice(&rent_payer.bytes());
    data.extend_from_slice(&1_700_000_000i64.to_le_bytes());
    data.extend_from_slice(&(raw.len() as u32).to_le_bytes());
    data.extend_from_slice(raw);
    json!({
        "lamports": 2_039_280u64,
        "owner": MT_PROGRAM,
        "data": [base64::engine::general_purpose::STANDARD.encode(&data), "base64"],
        "executable": false,
        "rentEpoch": 0u64
    })
}

pub fn burn_message_fixture(route: &str, mode: &str) -> (Vec<u8>, MessageId) {
    let document = fixture_json("bridge/messages/burn-messages.json");
    for vector in document["vectors"].as_array().unwrap() {
        let value = &vector["value"];
        if value["caseKind"].as_str() == Some("valid")
            && value["routeId"].as_str() == Some(route)
            && value["mode"].as_str() == Some(mode)
        {
            let raw = wire::hex_decode(value["rawHex"].as_str().unwrap());
            let id_text = value["messageHashKeccak256"]
                .as_str()
                .unwrap()
                .strip_prefix("0x")
                .unwrap();
            let id = MessageId::parse_hex(id_text).unwrap();
            return (raw, id);
        }
    }
    panic!("missing burn message fixture {route} {mode}");
}

pub fn iris_ready_body(raw_message: &[u8], proof: &[u8]) -> String {
    let message_hex = format!("0x{}", hex_string(raw_message));
    let proof_hex = format!("0x{}", hex_string(proof));
    json!({
        "messages": [{
            "cctpVersion": 2,
            "message": message_hex,
            "status": "complete",
            "attestation": proof_hex
        }]
    })
    .to_string()
}

pub fn iris_pending_body(raw_message: &[u8]) -> String {
    let message_hex = format!("0x{}", hex_string(raw_message));
    json!({
        "messages": [{
            "cctpVersion": 2,
            "message": message_hex,
            "status": "pending",
            "attestation": null
        }]
    })
    .to_string()
}

pub fn hex_string(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub fn evm_message_sent_log(raw_message: &[u8]) -> Value {
    let topic = format!("0x{}", hex_string(&uniclaviger_evm::MESSAGE_SENT_TOPIC));
    let mut data = Vec::new();
    let mut offset = [0u8; 32];
    offset[31] = 32;
    data.extend_from_slice(&offset);
    let mut length = [0u8; 32];
    length[24..].copy_from_slice(&(raw_message.len() as u64).to_be_bytes());
    data.extend_from_slice(&length);
    data.extend_from_slice(raw_message);
    while data.len() % 32 != 0 {
        data.push(0);
    }
    json!({
        "address": MESSAGE_TRANSMITTER_EVM,
        "topics": [topic],
        "data": format!("0x{}", hex_string(&data)),
        "logIndex": "0x0",
        "removed": false
    })
}

pub fn word_u64(value: u64) -> [u8; 32] {
    let mut out = [0u8; 32];
    out[24..].copy_from_slice(&value.to_be_bytes());
    out
}

pub fn evm_word(address: &str) -> [u8; 32] {
    let bytes = wire::hex_decode(address);
    let mut out = [0u8; 32];
    out[12..32].copy_from_slice(&bytes[..20]);
    out
}

#[allow(clippy::too_many_arguments)]
pub fn build_burn_message(
    source: BridgeChain,
    destination: BridgeChain,
    amount_units: u64,
    mint_recipient: [u8; 32],
    message_sender: [u8; 32],
    nonce: [u8; 32],
    min_finality: u32,
    finality_executed: u32,
    fee_executed: u64,
    max_fee: u64,
    expiration_block: u64,
) -> Vec<u8> {
    let mut out = Vec::with_capacity(376);
    out.extend_from_slice(&1u32.to_be_bytes());
    out.extend_from_slice(&source.domain().get().to_be_bytes());
    out.extend_from_slice(&destination.domain().get().to_be_bytes());
    out.extend_from_slice(&nonce);
    let sender_word = match source {
        BridgeChain::EthereumMainnet | BridgeChain::ArbitrumOne => evm_word(TOKEN_MESSENGER_EVM),
        BridgeChain::SolanaMainnetBeta => WalletAddress::parse(TM_PROGRAM).unwrap().bytes(),
    };
    let recipient_word = match destination {
        BridgeChain::EthereumMainnet | BridgeChain::ArbitrumOne => evm_word(TOKEN_MESSENGER_EVM),
        BridgeChain::SolanaMainnetBeta => WalletAddress::parse(TM_PROGRAM).unwrap().bytes(),
    };
    out.extend_from_slice(&sender_word);
    out.extend_from_slice(&recipient_word);
    out.extend_from_slice(&[0u8; 32]);
    out.extend_from_slice(&min_finality.to_be_bytes());
    out.extend_from_slice(&finality_executed.to_be_bytes());
    out.extend_from_slice(&1u32.to_be_bytes());
    let burn_token = match source {
        BridgeChain::EthereumMainnet => evm_word("0xa0b86991c6218b36c1d19d4a2e9eb0ce3606eb48"),
        BridgeChain::ArbitrumOne => evm_word("0xaf88d065e77c8cc2239327c5edb3a432268e5831"),
        BridgeChain::SolanaMainnetBeta => WalletAddress::parse(USDC_MINT).unwrap().bytes(),
    };
    out.extend_from_slice(&burn_token);
    out.extend_from_slice(&mint_recipient);
    out.extend_from_slice(&word_u64(amount_units));
    out.extend_from_slice(&message_sender);
    out.extend_from_slice(&word_u64(max_fee));
    out.extend_from_slice(&word_u64(fee_executed));
    out.extend_from_slice(&word_u64(expiration_block));
    out
}

pub fn message_id_of(raw: &[u8]) -> MessageId {
    MessageId::from_bytes(uniclaviger_evm::keccak256(raw)).unwrap()
}

pub fn sol_wallet_from_address(address: &str) -> WalletAddress {
    WalletAddress::parse(address).unwrap()
}

pub fn ts(millis: i64) -> Timestamp {
    Timestamp::from_millis(millis)
}

pub struct BridgeHarness {
    pub root: TempRoot,
    pub clock: TestClock,
    pub sleeper: RecordingSleeper,
    pub solana: ScriptedSolana,
    pub evm: ScriptedEvm,
    pub iris: ScriptedIris,
    pub signer: FakeSigner,
    pub config: BridgeRunConfig,
    pub eth_url: String,
    pub arb_url: String,
    pub sol_url: String,
    pub iris_url: String,
}

impl BridgeHarness {
    pub fn new(label: &str) -> Self {
        let clock = TestClock::new(1_700_000_000_000);
        let sleeper = RecordingSleeper::new(clock.clone(), true);
        Self {
            root: TempRoot::new(label),
            clock,
            sleeper,
            solana: ScriptedSolana::new(SOL_URL),
            evm: ScriptedEvm::new(ETH_URL, ARB_URL),
            iris: ScriptedIris::new(),
            signer: FakeSigner::new(),
            config: BridgeRunConfig::immediate(),
            eth_url: ETH_URL.to_string(),
            arb_url: ARB_URL.to_string(),
            sol_url: SOL_URL.to_string(),
            iris_url: IRIS_URL.to_string(),
        }
    }

    pub fn seed_solana_payer(&self, wallet: &WalletAddress) {
        let mint = WalletAddress::parse(USDC_MINT).unwrap();
        self.solana.set_account(&mint, Some(mint_account_value()));
        self.solana.set_account(
            &derive_ata(wallet),
            Some(ata_account_value(wallet, 1_000_000_000)),
        );
        self.solana.set_account(
            wallet,
            Some(json!({
                "lamports": 1_000_000_000u64,
                "owner": "11111111111111111111111111111111",
                "data": ["", "base64"],
                "executable": false,
                "rentEpoch": 0u64
            })),
        );
    }

    pub fn run(&mut self, argv: &[&str]) -> crate::bridge_cli::BridgeCliTerminal {
        self.run_env(argv, None, None, None)
    }

    pub fn run_env(
        &mut self,
        argv: &[&str],
        eth_env: Option<&str>,
        arb_env: Option<&str>,
        iris_env: Option<&str>,
    ) -> crate::bridge_cli::BridgeCliTerminal {
        self.run_env_signer(argv, eth_env, arb_env, iris_env, None)
    }

    pub fn run_env_signer(
        &mut self,
        argv: &[&str],
        eth_env: Option<&str>,
        arb_env: Option<&str>,
        iris_env: Option<&str>,
        signer_env: Option<&str>,
    ) -> crate::bridge_cli::BridgeCliTerminal {
        crate::bridge_cli::run_with_env_signer(
            &argv.iter().map(|arg| arg.to_string()).collect::<Vec<_>>(),
            Some(eth_env.unwrap_or(&self.eth_url)),
            Some(arb_env.unwrap_or(&self.arb_url)),
            Some(iris_env.unwrap_or(&self.iris_url)),
            signer_env,
            crate::bridge_cli::HostDependencies {
                clock: &self.clock,
                sleeper: &self.sleeper,
                store: self.root.store(),
                solana_transport: &self.solana,
                solana_read_transport: &self.solana,
                ethereum_transport: &self.evm,
                arbitrum_transport: &self.evm,
                iris_transport: &self.iris,
                signer: &mut self.signer,
                solana_rpc_url: Some(self.sol_url.clone()),
                config: self.config,
            },
        )
    }
}

pub fn outcome_json(terminal: crate::bridge_cli::BridgeCliTerminal) -> Value {
    match terminal {
        crate::bridge_cli::BridgeCliTerminal::Hosted(outcome) => {
            serde_json::from_str(&outcome.rendered.content).expect("bridge JSON output")
        }
        crate::bridge_cli::BridgeCliTerminal::Exit {
            code,
            stdout,
            stderr,
        } => panic!("expected hosted outcome, got exit {code} stdout={stdout} stderr={stderr}"),
    }
}

pub fn outcome_parts(terminal: crate::bridge_cli::BridgeCliTerminal) -> (u8, String) {
    match terminal {
        crate::bridge_cli::BridgeCliTerminal::Hosted(outcome) => {
            (outcome.exit_code, outcome.rendered.content)
        }
        crate::bridge_cli::BridgeCliTerminal::Exit {
            code,
            stdout,
            stderr,
        } => (code, if stdout.is_empty() { stderr } else { stdout }),
    }
}
