//! Independent instruction layout vectors for Solana CCTP V2 burn and receive.

use std::fs;
use std::path::{Path, PathBuf};

use base64::Engine;
use serde_json::Value;
use uniclaviger_data::bridge::*;
use uniclaviger_data::shapes::{MintId, Slot, WalletAddress};
use uniclaviger_solana_cctp::{
    BurnPlan, BurnPlanRequest, ObservedSolanaAccount, PlanBurnInput, PlanBurnOutcome, PlanBurnTask,
    PlanReceiveInput, PlanReceiveOutcome, PlanReceiveTask, ReceivePlan, ReceivePlanRequest,
    SolanaCctpTask, SolanaFeeQuote,
};

const TM_PROGRAM: &str = "CCTPV2vPZJS2u2BBsUoscuikbYjnpFmbFsvVuJdgUMQe";
const MT_PROGRAM: &str = "CCTPV2Sm4AdWt5296sk4P66VBZ7bEhcARwFaaS9YPbeC";
const USDC_MINT: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";
const TOKEN_PROGRAM: &str = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";
const ATA_PROGRAM: &str = "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL";
const OWNER: &str = "Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r";
const RECIPIENT_ATA: &str = "378XdUDfAMrGFQM3SZr5KK91bWb1spob78HEwA9fGg9H";
const EVENT_ACCOUNT: &str = "BPDK5gCzy8Hwad2axp3xnwQpVQ6hhea7fCH4JjgKcQVu";
const FEE_RECIPIENT: &str = "5TeWSsjg2gbxCyWVniXeCmwM7UtHTCK7svzJr5xYJzHf";
const ZERO_CALLER: [u8; 32] = [0u8; 32];

fn fixture_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../fixtures/bridge/profiles/solana-mainnet-beta.json")
}

fn fixture_vector(id: &str) -> Value {
    let text = fs::read_to_string(fixture_path()).expect("read Solana profile fixture");
    let document: Value = serde_json::from_str(&text).expect("parse fixture JSON");
    document["vectors"]
        .as_array()
        .expect("vectors array")
        .iter()
        .find(|vector| vector["id"].as_str() == Some(id))
        .unwrap_or_else(|| panic!("missing fixture vector {id}"))["value"]
        .clone()
}

fn message_fixture_raw(id: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../fixtures/bridge/messages/burn-messages.json");
    let text = fs::read_to_string(path).expect("read message fixture");
    let document: Value = serde_json::from_str(&text).expect("parse fixture JSON");
    let value = &document["vectors"]
        .as_array()
        .expect("vectors array")
        .iter()
        .find(|vector| vector["id"].as_str() == Some(id))
        .unwrap_or_else(|| panic!("missing message fixture {id}"))["value"];
    hex_bytes(value["rawHex"].as_str().expect("rawHex"))
}

fn wallet(text: &str) -> WalletAddress {
    WalletAddress::parse(text).expect("wallet")
}

fn hex_bytes(text: &str) -> Vec<u8> {
    let text = text.strip_prefix("0x").unwrap_or(text);
    (0..text.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&text[index..index + 2], 16).expect("hex"))
        .collect()
}

fn plan_burn(request: &BurnPlanRequest) -> Result<BurnPlan, BridgeError> {
    match PlanBurnTask::new().run(PlanBurnInput { request }) {
        PlanBurnOutcome::Planned(plan) => Ok(plan),
        PlanBurnOutcome::Rejected(error) => Err(error),
    }
}

fn plan_receive(request: &ReceivePlanRequest) -> Result<ReceivePlan, BridgeError> {
    match PlanReceiveTask::new().run(PlanReceiveInput { request }) {
        PlanReceiveOutcome::Planned(plan) => Ok(plan),
        PlanReceiveOutcome::Rejected(error) => Err(error),
    }
}

fn fixture_account(value: &Value) -> ObservedSolanaAccount {
    ObservedSolanaAccount {
        address: wallet(value["accountAddress"].as_str().expect("accountAddress")),
        owner_program: value["accountOwnerProgram"]
            .as_str()
            .or_else(|| value["ownerProgram"].as_str())
            .map(wallet),
        exists: value["accountExists"].as_bool().unwrap_or(true),
        data: value["dataBase64"].as_str().map(|encoded| {
            base64::engine::general_purpose::STANDARD
                .decode(encoded)
                .expect("base64 account")
        }),
    }
}

fn valid_mint_account() -> ObservedSolanaAccount {
    fixture_account(&fixture_vector("sample.solana-mainnet-beta.usdc-mint"))
}

fn valid_ata_account() -> ObservedSolanaAccount {
    fixture_account(&fixture_vector("sample.solana-mainnet-beta.ata-valid"))
}

fn fees() -> SolanaFeeQuote {
    SolanaFeeQuote {
        network_fee_lamports: Fact::Known(5_000),
        rent_lamports: Fact::Known(2_039_280),
        available_lamports: Fact::Known(1_000_000_000),
    }
}

fn burn_request() -> BurnPlanRequest {
    BurnPlanRequest {
        route: BridgeRoute::new(BridgeChain::SolanaMainnetBeta, BridgeChain::EthereumMainnet),
        owner: wallet(OWNER),
        burn_token_account: valid_ata_account(),
        usdc_mint_account: valid_mint_account(),
        mint_recipient: EvmAddress::parse("0x2222222222222222222222222222222222222222")
            .expect("recipient"),
        destination_caller: None,
        amount: UsdcAmount::parse_decimal("100").expect("amount"),
        mode: BridgeMode::Standard,
        fee_bound: UsdcFee::parse_decimal("0.5").expect("fee bound"),
        event_account: wallet(EVENT_ACCOUNT),
        fee_quote: fees(),
    }
}

fn evm_bytes32(address: &str) -> [u8; 32] {
    let raw = hex_bytes(address);
    assert_eq!(raw.len(), 20);
    let mut out = [0u8; 32];
    out[12..].copy_from_slice(&raw);
    out
}

fn uint256_u64(value: u64) -> [u8; 32] {
    let mut out = [0u8; 32];
    out[24..].copy_from_slice(&value.to_be_bytes());
    out
}

fn independent_cctp_message(source_domain: u32, mint_recipient: [u8; 32], amount: u64) -> Vec<u8> {
    let mut message = Vec::with_capacity(148 + 228);
    message.extend_from_slice(&1u32.to_be_bytes());
    message.extend_from_slice(&source_domain.to_be_bytes());
    message.extend_from_slice(&5u32.to_be_bytes());
    message.extend_from_slice(&[0x11u8; 32]);
    message.extend_from_slice(&evm_bytes32("0x28b5a0e9C621a5BadaA536219b3a228C8168cf5d"));
    message.extend_from_slice(&wallet(TM_PROGRAM).bytes());
    message.extend_from_slice(&ZERO_CALLER);
    message.extend_from_slice(&2_000u32.to_be_bytes());
    message.extend_from_slice(&2_000u32.to_be_bytes());

    message.extend_from_slice(&1u32.to_be_bytes());
    message.extend_from_slice(&evm_bytes32("0xA0b86991c6218b36c1d19D4a2e9Eb0cE3606eB48"));
    message.extend_from_slice(&mint_recipient);
    message.extend_from_slice(&uint256_u64(amount));
    message.extend_from_slice(&evm_bytes32("0x1111111111111111111111111111111111111111"));
    message.extend_from_slice(&uint256_u64(0));
    message.extend_from_slice(&uint256_u64(0));
    message.extend_from_slice(&uint256_u64(25_000_000));
    message
}

fn receive_request(message: Vec<u8>, attestation: Vec<u8>, slot: u64) -> ReceivePlanRequest {
    let fixture = fixture_vector("sample.solana-mainnet-beta.ata-valid");
    let recipient = SolanaUsdcRecipient::new(
        wallet(OWNER),
        MintId(USDC_MINT.to_string()),
        wallet(RECIPIENT_ATA),
        MintId(USDC_MINT.to_string()),
        wallet(OWNER),
    )
    .expect("checked recipient");
    let _ = fixture;
    ReceivePlanRequest {
        message,
        attestation,
        recipient,
        recipient_token_account: valid_ata_account(),
        usdc_mint_account: valid_mint_account(),
        payer: wallet(OWNER),
        fee_recipient: wallet(FEE_RECIPIENT),
        current_slot: Slot(slot),
        fee_quote: fees(),
    }
}

#[test]
fn burn_instruction_layout_matches_independent_vector() {
    let plan = plan_burn(&burn_request()).expect("valid burn plan");
    let instruction = plan.instruction();
    assert_eq!(instruction.program.as_str(), TM_PROGRAM);
    // Independent fixed vector: Anchor discriminator + Borsh little-endian
    // params (amount, domain, padded mint recipient, zero caller, max fee,
    // min finality threshold).
    let expected_hex = concat!(
        "d73c3d2e723780b0",
        "00e1f50500000000",
        "00000000",
        "0000000000000000000000002222222222222222222222222222222222222222",
        "0000000000000000000000000000000000000000000000000000000000000000",
        "20a1070000000000",
        "d0070000"
    );
    assert_eq!(instruction.data, hex_bytes(expected_hex));
    assert_eq!(instruction.accounts.len(), 18);
    // Fixed account order from DepositForBurnContext + event-CPI accounts.
    assert_eq!(instruction.accounts[0].address, wallet(OWNER));
    assert!(instruction.accounts[0].is_signer && !instruction.accounts[0].is_writable);
    assert_eq!(instruction.accounts[1].address, wallet(OWNER));
    assert!(instruction.accounts[1].is_signer && instruction.accounts[1].is_writable);
    assert_eq!(instruction.accounts[3].address, wallet(RECIPIENT_ATA));
    assert!(instruction.accounts[3].is_writable);
    assert_ne!(instruction.accounts[4].address, wallet(EVENT_ACCOUNT));
    assert_eq!(instruction.accounts[10].address, wallet(USDC_MINT));
    assert_eq!(instruction.accounts[11].address, wallet(EVENT_ACCOUNT));
    assert!(instruction.accounts[11].is_signer && instruction.accounts[11].is_writable);
    assert_eq!(instruction.accounts[12].address.as_str(), MT_PROGRAM);
    assert_eq!(instruction.accounts[13].address.as_str(), TM_PROGRAM);
    assert_eq!(instruction.accounts[14].address.as_str(), TOKEN_PROGRAM);
    assert_eq!(
        instruction.accounts[15].address.as_str(),
        "11111111111111111111111111111111"
    );
    assert_eq!(instruction.accounts[16].is_signer, false);
    assert_eq!(instruction.accounts[17].address.as_str(), TM_PROGRAM);
    assert!(
        instruction
            .accounts
            .iter()
            .all(|account| account.address.as_str() != ATA_PROGRAM)
    );
}

#[test]
fn receive_instruction_layout_matches_independent_vector() {
    let message = independent_cctp_message(0, wallet(RECIPIENT_ATA).bytes(), 100_000_000);
    let attestation = vec![0xABu8; 65];
    let plan = plan_receive(&receive_request(
        message.clone(),
        attestation.clone(),
        24_000_000,
    ))
    .expect("valid receive plan");
    let instruction = plan.instruction();
    assert_eq!(instruction.program.as_str(), MT_PROGRAM);
    assert_eq!(instruction.accounts.len(), 20);

    let expected = {
        let mut data = Vec::new();
        data.extend_from_slice(&hex_bytes("26907fe11fe1ee19"));
        data.extend_from_slice(&(message.len() as u32).to_le_bytes());
        data.extend_from_slice(&message);
        data.extend_from_slice(&(attestation.len() as u32).to_le_bytes());
        data.extend_from_slice(&attestation);
        data
    };
    assert_eq!(instruction.data, expected);
    assert_eq!(&instruction.data[..8], hex_bytes("26907fe11fe1ee19"));
    assert_eq!(&instruction.data[8..12], &[0x78, 0x01, 0x00, 0x00]);

    assert_eq!(instruction.accounts[0].address, wallet(OWNER));
    assert!(instruction.accounts[0].is_signer && instruction.accounts[0].is_writable);
    assert_eq!(instruction.accounts[1].address, wallet(OWNER));
    assert!(instruction.accounts[1].is_signer && !instruction.accounts[1].is_writable);
    assert_eq!(instruction.accounts[5].address.as_str(), TM_PROGRAM);
    assert_eq!(
        instruction.accounts[6].address.as_str(),
        "11111111111111111111111111111111"
    );
    assert_eq!(instruction.accounts[8].address.as_str(), MT_PROGRAM);
    assert_eq!(instruction.accounts[15].address, wallet(RECIPIENT_ATA));
    assert!(instruction.accounts[15].is_writable);
    assert_eq!(instruction.accounts[17].address.as_str(), TOKEN_PROGRAM);
    assert_eq!(instruction.accounts[19].address.as_str(), TM_PROGRAM);
    assert!(
        instruction
            .accounts
            .iter()
            .all(|account| account.address.as_str() != ATA_PROGRAM)
    );
    assert_eq!(plan.payer(), &wallet(OWNER));
    assert_eq!(plan.recipient_ata(), &wallet(RECIPIENT_ATA));
    assert_eq!(plan.source_domain(), CctpDomain::new(0).unwrap());
    assert_eq!(plan.amount_base_units(), 100_000_000);
}

#[test]
fn receive_fee_recipient_matches_current_mainnet_token_messenger_configuration() {
    let task = SolanaCctpTask::new();
    let fee_recipient = task.fee_recipient();
    assert_eq!(
        fee_recipient.as_str(),
        "4BPnUzFDibVcWQ5zzixGodRUHwqDxHYpUPdPYus3Bn56"
    );
    let message = independent_cctp_message(0, wallet(RECIPIENT_ATA).bytes(), 100_000_000);
    let mut request = receive_request(message, vec![0xABu8; 65], 24_000_000);
    request.fee_recipient = fee_recipient;
    let plan = plan_receive(&request).expect("valid receive plan");
    let instruction = plan.instruction();
    assert_eq!(
        instruction.accounts[14].address.as_str(),
        "6zNSMmZGMhNyqZMHkx2L63DLuqh5qoqBhaQJPJD7Fvt3"
    );
    assert!(instruction.accounts[14].is_writable);
}

#[test]
fn receive_plan_rejects_expired_wrong_asset_bad_attestation_and_missing_ata() {
    let message = independent_cctp_message(0, wallet(RECIPIENT_ATA).bytes(), 100_000_000);
    let attestation = vec![0xABu8; 65];

    let error = plan_receive(&receive_request(
        message.clone(),
        attestation.clone(),
        25_000_000,
    ))
    .expect_err("expired message");
    assert_eq!(error.code().as_str(), "MessageExpired");

    let empty = plan_receive(&receive_request(message.clone(), vec![], 24_000_000))
        .expect_err("empty attestation");
    assert_eq!(empty.code().as_str(), "InvalidAttestation");
    let short = plan_receive(&receive_request(message.clone(), vec![0u8; 64], 24_000_000))
        .expect_err("bad attestation length");
    assert_eq!(short.code().as_str(), "InvalidAttestation");

    let mut wrong_asset = message.clone();
    wrong_asset[148 + 4..148 + 36]
        .copy_from_slice(&evm_bytes32("0xaf88d065e77c8cc2239327c5edb3a432268e5831"));
    let error = plan_receive(&receive_request(
        wrong_asset,
        attestation.clone(),
        24_000_000,
    ))
    .expect_err("wrong source USDC asset");
    assert_eq!(error.code().as_str(), "MessageMismatch");

    let mut hook = message;
    hook.push(0xDE);
    let error = plan_receive(&receive_request(hook, attestation, 24_000_000))
        .expect_err("hook data unsupported");
    assert_eq!(error.code().as_str(), "InvalidInput");

    let message = independent_cctp_message(0, wallet(RECIPIENT_ATA).bytes(), 100_000_000);
    let mut request = receive_request(message.clone(), vec![0xABu8; 65], 24_000_000);
    request.recipient_token_account.exists = false;
    request.recipient_token_account.data = None;
    request.recipient_token_account.owner_program = None;
    let error = plan_receive(&request).expect_err("missing recipient ATA stops before receive");
    assert_eq!(error.code().as_str(), "MissingAta");

    let mut request = receive_request(message, vec![0xABu8; 65], 24_000_000);
    let missing = fixture_account(&fixture_vector("sample.solana-mainnet-beta.ata-missing"));
    request.recipient_token_account = missing;
    let error = plan_receive(&request).expect_err("non-canonical recipient ATA address rejects");
    assert_eq!(error.code().as_str(), "InvalidInput");
}

#[test]
fn real_frozen_ethereum_and_arbitrum_to_solana_messages_plan_receive() {
    for id in [
        "message.valid.ethereum-mainnet->solana-mainnet-beta.standard",
        "message.valid.ethereum-mainnet->solana-mainnet-beta.fast",
        "message.valid.arbitrum-one->solana-mainnet-beta.standard",
        "message.valid.arbitrum-one->solana-mainnet-beta.fast",
    ] {
        let message = message_fixture_raw(id);
        let plan = plan_receive(&receive_request(message, vec![0xABu8; 65], 24_000_000))
            .unwrap_or_else(|error| panic!("{id} must plan receive: {}", error.code().as_str()));
        assert_eq!(plan.recipient_ata(), &wallet(RECIPIENT_ATA), "{id}");
        assert_eq!(plan.required_signers(), vec![wallet(OWNER)], "{id}");
    }
}
