//! Independent CCTP V2 message and event account extraction vectors.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;
use uniclaviger_data::bridge::{BridgeChain, BridgeError, CctpDomain};
use uniclaviger_data::shapes::WalletAddress;
use uniclaviger_solana_cctp::{
    ExtractReceivedInput, ExtractReceivedOutcome, ExtractReceivedTask, ExtractSentInput,
    ExtractSentOutcome, ExtractSentTask, ExtractedCctpMessage, MatchEventTemplateInput,
    MatchEventTemplateOutcome, MatchEventTemplateTask, MessageReceivedEvent, MessageSentEvent,
    ObservedSolanaAccount, ObservedSolanaInstruction, ObservedSolanaTransaction, ParseMessageInput,
    ParseMessageOutcome, ParseMessageTask,
};

const MT_PROGRAM: &str = "CCTPV2Sm4AdWt5296sk4P66VBZ7bEhcARwFaaS9YPbeC";
const TM_PROGRAM: &str = "CCTPV2vPZJS2u2BBsUoscuikbYjnpFmbFsvVuJdgUMQe";
const OWNER: &str = "Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r";

fn fixture_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../fixtures/bridge/messages/burn-messages.json")
}

fn fixture_vector(id: &str) -> Value {
    let text = fs::read_to_string(fixture_path()).expect("read message fixture");
    let document: Value = serde_json::from_str(&text).expect("parse fixture JSON");
    document["vectors"]
        .as_array()
        .expect("vectors array")
        .iter()
        .find(|vector| vector["id"].as_str() == Some(id))
        .unwrap_or_else(|| panic!("missing fixture vector {id}"))["value"]
        .clone()
}

fn wallet(text: &str) -> WalletAddress {
    WalletAddress::parse(text).expect("wallet")
}

fn parse_message(raw: &[u8]) -> Result<ExtractedCctpMessage, BridgeError> {
    match ParseMessageTask::new().run(ParseMessageInput { message: raw }) {
        ParseMessageOutcome::Message(parsed) => Ok(parsed),
        ParseMessageOutcome::Rejected(error) => Err(error),
    }
}

fn hex_bytes(text: &str) -> Vec<u8> {
    let text = text.strip_prefix("0x").unwrap_or(text);
    (0..text.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&text[index..index + 2], 16).expect("hex"))
        .collect()
}

fn raw_message(id: &str) -> Vec<u8> {
    let value = fixture_vector(id);
    hex_bytes(value["rawHex"].as_str().expect("rawHex"))
}

fn observed_account(owner: Option<&WalletAddress>, exists: bool, data: Option<&[u8]>) -> ObservedSolanaAccount {
    ObservedSolanaAccount {
        address: wallet(OWNER),
        owner_program: owner.cloned(),
        exists,
        data: data.map(|bytes| bytes.to_vec()),
    }
}

fn extract_sent_account(
    owner: Option<&WalletAddress>,
    data: &[u8],
) -> Result<MessageSentEvent, BridgeError> {
    let account = observed_account(owner, true, Some(data));
    match ExtractSentTask::new().run(ExtractSentInput::Account { account: &account }) {
        ExtractSentOutcome::Event(event) => Ok(event),
        ExtractSentOutcome::Rejected(error) => Err(error),
        ExtractSentOutcome::EventAccounts(_) => panic!("account input must not locate accounts"),
    }
}

fn extract_received_event(event_data: &[u8]) -> Result<MessageReceivedEvent, BridgeError> {
    match ExtractReceivedTask::new().run(ExtractReceivedInput { event_data }) {
        ExtractReceivedOutcome::Event(event) => Ok(event),
        ExtractReceivedOutcome::Rejected(error) => Err(error),
    }
}

#[test]
fn fixture_messages_parse_into_exact_header_and_burn_body_fields() {
    for (id, source_domain, destination_domain) in [
        (
            "message.valid.ethereum-mainnet->solana-mainnet-beta.standard",
            0u32,
            5u32,
        ),
        (
            "message.valid.solana-mainnet-beta->ethereum-mainnet.standard",
            5u32,
            0u32,
        ),
    ] {
        let value = fixture_vector(id);
        let raw = hex_bytes(value["rawHex"].as_str().expect("rawHex"));
        let extracted = parse_message(&raw).expect("valid fixture message parses");
        let header = &value["header"];
        let body = &value["body"];
        assert_eq!(extracted.version, 1, "{id}");
        assert_eq!(
            extracted.source_domain,
            CctpDomain::new(source_domain).unwrap()
        );
        assert_eq!(
            extracted.destination_domain,
            CctpDomain::new(destination_domain).unwrap()
        );
        assert_eq!(
            extracted.nonce.as_slice(),
            hex_bytes(header["nonce"].as_str().unwrap()).as_slice()
        );
        assert_eq!(
            extracted.sender.as_slice(),
            hex_bytes(header["sender"].as_str().unwrap()).as_slice()
        );
        assert_eq!(
            extracted.recipient.as_slice(),
            hex_bytes(header["recipient"].as_str().unwrap()).as_slice()
        );
        assert_eq!(
            extracted.destination_caller.as_slice(),
            hex_bytes(header["destinationCaller"].as_str().unwrap()).as_slice()
        );
        assert_eq!(
            extracted.min_finality_threshold,
            header["minFinalityThreshold"].as_u64().unwrap() as u32
        );
        assert_eq!(
            extracted.finality_threshold_executed,
            header["finalityThresholdExecuted"].as_u64().unwrap() as u32
        );
        assert_eq!(
            extracted.burn_message_version,
            body["version"].as_u64().unwrap() as u32
        );
        assert_eq!(
            extracted.burn_token.as_slice(),
            hex_bytes(body["burnToken"].as_str().unwrap()).as_slice()
        );
        assert_eq!(
            extracted.mint_recipient.as_slice(),
            hex_bytes(body["mintRecipient"].as_str().unwrap()).as_slice()
        );
        assert_eq!(
            extracted.amount_base_units,
            body["amountBaseUnits"]
                .as_str()
                .unwrap()
                .parse::<u64>()
                .unwrap()
        );
        assert_eq!(
            extracted.message_sender.as_slice(),
            hex_bytes(body["messageSender"].as_str().unwrap()).as_slice()
        );
        assert_eq!(
            extracted.max_fee_base_units,
            body["maxFeeBaseUnits"]
                .as_str()
                .unwrap()
                .parse::<u64>()
                .unwrap()
        );
        assert_eq!(
            extracted.fee_executed_base_units,
            body["feeExecutedBaseUnits"]
                .as_str()
                .unwrap()
                .parse::<u64>()
                .unwrap()
        );
        assert_eq!(
            extracted.expiration_block,
            body["expirationBlock"]
                .as_str()
                .unwrap()
                .parse::<u64>()
                .unwrap()
        );
        assert_eq!(
            extracted.hook_data,
            hex_bytes(body["hookDataHex"].as_str().unwrap())
        );
        assert_eq!(extracted.raw, raw);
    }
}

#[test]
fn message_sent_event_account_extracts_frozen_message() {
    let message = raw_message("message.valid.solana-mainnet-beta->ethereum-mainnet.standard");
    let rent_payer = wallet(OWNER);
    let created_at = 1_700_000_000i64;
    let mut data = Vec::new();
    data.extend_from_slice(&[0x83, 0x64, 0x85, 0x38, 0xa6, 0xe1, 0x97, 0x3c]);
    data.extend_from_slice(&rent_payer.bytes());
    data.extend_from_slice(&created_at.to_le_bytes());
    data.extend_from_slice(&(message.len() as u32).to_le_bytes());
    data.extend_from_slice(&message);
    assert_eq!(data.len(), 52 + message.len());

    let event = extract_sent_account(Some(&wallet(MT_PROGRAM)), &data)
        .expect("valid MessageSent event account");
    assert_eq!(event.rent_payer, rent_payer);
    assert_eq!(event.created_at, created_at);
    assert_eq!(event.message, message);
    assert_eq!(
        event.parsed.source_domain,
        CctpDomain::for_chain(BridgeChain::SolanaMainnetBeta)
    );
    assert_eq!(
        event.parsed.destination_domain,
        CctpDomain::for_chain(BridgeChain::EthereumMainnet)
    );
    assert_eq!(event.parsed.amount_base_units, 100_000_000);
    assert_eq!(
        event.parsed.burn_token.as_slice(),
        hex_bytes("c6fa7af3bedbad3a3d65f36aabc97431b1bbe4c2d2f6e0e47ca60203452f5d61").as_slice()
    );
    assert_eq!(
        event.parsed.mint_recipient.as_slice(),
        hex_bytes("0000000000000000000000002222222222222222222222222222222222222222").as_slice()
    );

    let wrong_owner = extract_sent_account(Some(&wallet(TM_PROGRAM)), &data)
        .expect_err("wrong account owner");
    assert_eq!(wrong_owner.code().as_str(), "InvalidInput");

    let mut bad_discriminator = data.clone();
    bad_discriminator[0] ^= 0xFF;
    assert!(
        extract_sent_account(Some(&wallet(MT_PROGRAM)), &bad_discriminator).is_err()
    );

    let mut trailing = data.clone();
    trailing.push(0);
    assert!(
        extract_sent_account(Some(&wallet(MT_PROGRAM)), &trailing).is_err()
    );

    let truncated = &data[..data.len() - 1];
    assert!(
        extract_sent_account(Some(&wallet(MT_PROGRAM)), truncated).is_err()
    );
}

#[test]
fn message_received_event_extracts_exact_body_and_rejects_malformed() {
    let message = raw_message("message.valid.ethereum-mainnet->solana-mainnet-beta.standard");
    let body = message[148..].to_vec();
    let caller = wallet(OWNER);
    let nonce = [0x44u8; 32];
    let sender = [0x55u8; 32];
    let mut event_data = Vec::new();
    event_data.extend_from_slice(&[0xe7, 0x44, 0x2f, 0x4d, 0xad, 0xf1, 0x9d, 0xa6]);
    event_data.extend_from_slice(&caller.bytes());
    event_data.extend_from_slice(&0u32.to_le_bytes());
    event_data.extend_from_slice(&nonce);
    event_data.extend_from_slice(&sender);
    event_data.extend_from_slice(&2_000u32.to_le_bytes());
    event_data.extend_from_slice(&(body.len() as u32).to_le_bytes());
    event_data.extend_from_slice(&body);

    let event = extract_received_event(&event_data)
        .expect("valid MessageReceived event payload");
    assert_eq!(event.caller, caller);
    assert_eq!(event.source_domain, CctpDomain::new(0).unwrap());
    assert_eq!(event.nonce, nonce);
    assert_eq!(event.sender, sender);
    assert_eq!(event.finality_threshold_executed, 2_000);
    assert_eq!(event.message_body, body);

    let mut wrong_disc = event_data.clone();
    wrong_disc[7] ^= 0x01;
    assert!(extract_received_event(&wrong_disc).is_err());
    let mut trailing = event_data.clone();
    trailing.push(0);
    assert!(extract_received_event(&trailing).is_err());
    assert!(
        extract_received_event(&event_data[..event_data.len() - 1]).is_err()
    );
}

#[test]
fn fixture_negative_message_mutations_reject_or_carry_hook_for_receive_rejection() {
    let wrong_version = raw_message("message.reject.wrong-version");
    let error = parse_message(&wrong_version).expect_err("unsupported message version");
    assert_eq!(error.code().as_str(), "ProtocolVersionUnsupported");

    let fee_exceeds = raw_message("message.reject.fee-exceeds-max-fee");
    assert!(parse_message(&fee_exceeds).is_err());

    let hook = raw_message("message.reject.hook-data-not-empty");
    let extracted = parse_message(&hook).expect("hook message parses with hook data");
    assert_eq!(extracted.hook_data, vec![0xde, 0xad, 0xbe, 0xef]);
}

#[test]
fn sent_event_account_location_uses_fixed_program_and_account_index() {
    let event_account = wallet(OWNER);
    let transaction = ObservedSolanaTransaction {
        account_keys: vec![
            TM_PROGRAM.to_string(),
            "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA".to_string(),
            event_account.as_str().to_string(),
        ],
        instructions: vec![
            ObservedSolanaInstruction {
                program_id_index: 1,
                accounts: vec![Some(2); 12],
            },
            ObservedSolanaInstruction {
                program_id_index: 0,
                accounts: vec![Some(0); 11],
            },
            ObservedSolanaInstruction {
                program_id_index: 0,
                accounts: {
                    let mut accounts = vec![None; 12];
                    accounts[11] = Some(2);
                    accounts
                },
            },
        ],
    };
    match ExtractSentTask::new().run(ExtractSentInput::Transaction {
        transaction: &transaction,
    }) {
        ExtractSentOutcome::EventAccounts(accounts) => assert_eq!(accounts, vec![event_account]),
        other => panic!("unexpected locate outcome: {other:?}"),
    }
}

#[test]
fn event_template_matching_relaxes_only_zero_placeholder_nonce_and_finality() {
    let message = raw_message("message.valid.ethereum-mainnet->solana-mainnet-beta.standard");
    let mut placeholder = message.clone();
    placeholder[12..44].fill(0);
    placeholder[144..148].fill(0);
    let task = MatchEventTemplateTask::new();
    assert_eq!(
        task.run(MatchEventTemplateInput {
            canonical: &message,
            event: &placeholder,
        }),
        MatchEventTemplateOutcome::Matched
    );
    assert_eq!(
        task.run(MatchEventTemplateInput {
            canonical: &message,
            event: &message,
        }),
        MatchEventTemplateOutcome::Matched
    );
    let mut mismatched = placeholder.clone();
    mismatched[148] ^= 0x01;
    assert_eq!(
        task.run(MatchEventTemplateInput {
            canonical: &message,
            event: &mismatched,
        }),
        MatchEventTemplateOutcome::Mismatch
    );
    let mut non_placeholder_nonce = placeholder.clone();
    non_placeholder_nonce[12] = 1;
    assert_eq!(
        task.run(MatchEventTemplateInput {
            canonical: &message,
            event: &non_placeholder_nonce,
        }),
        MatchEventTemplateOutcome::Mismatch
    );
}
