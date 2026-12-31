//! Two-signature burn assembly over the frozen unsigned transaction and the
//! read-only event-account status presentation.

use std::fs;
use std::path::Path;
use std::str::FromStr;

use ed25519_dalek::{Signer, SigningKey};
use serde_json::Value;
use solana_pubkey::Pubkey;
use uniclaviger_data::bridge::*;
use uniclaviger_data::shapes::WalletAddress;
use uniclaviger_data::write::SignatureBytes;
use uniclaviger_solana_cctp::{
    AssembleBurnInput, AssembleBurnOutcome, AssembleBurnTask, BurnPlan, BurnPlanRequest, CctpPlan,
    CctpSignerSignature, CheckEventAccountInput, CheckEventAccountOutcome, CheckEventAccountTask,
    CompileInput, CompileOutcome, CompileTask, CompiledCctpTransaction, ObservedSolanaAccount,
    PlanBurnInput, PlanBurnOutcome, PlanBurnTask, SolanaFeeQuote, VerifyFrozenInput,
    VerifyFrozenOutcome, VerifyFrozenTask,
};

const USDC_MINT: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";
const TOKEN_PROGRAM: &str = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";
const ATA_PROGRAM: &str = "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL";
const MT_PROGRAM: &str = "CCTPV2Sm4AdWt5296sk4P66VBZ7bEhcARwFaaS9YPbeC";
const BLOCKHASH: &str = "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d";

fn fixture_vector(id: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../fixtures/bridge/profiles/solana-mainnet-beta.json");
    let text = fs::read_to_string(path).expect("read fixture");
    let document: Value = serde_json::from_str(&text).unwrap();
    document["vectors"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["id"].as_str() == Some(id))
        .unwrap()["value"]
        .clone()
}

fn wallet(text: &str) -> WalletAddress {
    WalletAddress::parse(text).unwrap()
}

fn key(seed: u8) -> (SigningKey, WalletAddress) {
    let signing = SigningKey::from_bytes(&[seed; 32]);
    let address = WalletAddress::from_bytes(signing.verifying_key().to_bytes());
    (signing, address)
}

fn derive_ata(owner: &WalletAddress, mint: &WalletAddress) -> WalletAddress {
    let token_program = Pubkey::from_str(TOKEN_PROGRAM).unwrap();
    let ata_program = Pubkey::from_str(ATA_PROGRAM).unwrap();
    let (ata, _) = Pubkey::find_program_address(
        &[
            owner.bytes().as_ref(),
            token_program.as_ref(),
            mint.bytes().as_ref(),
        ],
        &ata_program,
    );
    WalletAddress::from_bytes(ata.to_bytes())
}

fn valid_mint_account() -> ObservedSolanaAccount {
    use base64::Engine as _;
    let value = fixture_vector("sample.solana-mainnet-beta.usdc-mint");
    ObservedSolanaAccount {
        address: wallet(value["accountAddress"].as_str().unwrap()),
        owner_program: Some(wallet(value["ownerProgram"].as_str().unwrap())),
        exists: true,
        data: Some(
            base64::engine::general_purpose::STANDARD
                .decode(value["dataBase64"].as_str().unwrap())
                .unwrap(),
        ),
    }
}

fn token_account(
    owner: &WalletAddress,
    mint: &WalletAddress,
    ata: &WalletAddress,
) -> ObservedSolanaAccount {
    let mut data = vec![0u8; 165];
    data[0..32].copy_from_slice(&mint.bytes());
    data[32..64].copy_from_slice(&owner.bytes());
    data[64..72].copy_from_slice(&100_000_000u64.to_le_bytes());
    data[108] = 1;
    ObservedSolanaAccount {
        address: ata.clone(),
        owner_program: Some(wallet(TOKEN_PROGRAM)),
        exists: true,
        data: Some(data),
    }
}

fn plan_burn(request: &BurnPlanRequest) -> Result<BurnPlan, BridgeError> {
    match PlanBurnTask::new().run(PlanBurnInput { request }) {
        PlanBurnOutcome::Planned(plan) => Ok(plan),
        PlanBurnOutcome::Rejected(error) => Err(error),
    }
}

fn compile(
    plan: &CctpPlan,
    recent_blockhash: &str,
) -> Result<CompiledCctpTransaction, BridgeError> {
    match CompileTask::new().run(CompileInput {
        plan,
        recent_blockhash,
    }) {
        CompileOutcome::Compiled(compiled) => Ok(compiled),
        CompileOutcome::Rejected(error) => Err(error),
    }
}

fn assemble_burn(
    unsigned_message: &uniclaviger_data::write::UnsignedMessage,
    expected_digest: &uniclaviger_data::write::MessageDigest,
    owner: &WalletAddress,
    event_account: &WalletAddress,
    message_account: &WalletAddress,
    signatures: &[CctpSignerSignature],
) -> Result<FrozenSignedBytes, BridgeError> {
    match AssembleBurnTask::new().run(AssembleBurnInput {
        unsigned_message,
        expected_digest,
        owner,
        event_account,
        message_account,
        signatures,
    }) {
        AssembleBurnOutcome::Frozen(envelope) => Ok(envelope),
        AssembleBurnOutcome::Rejected(error) => Err(error),
    }
}

fn burn_request(
    owner: &WalletAddress,
    event: &WalletAddress,
    ata: &WalletAddress,
) -> BurnPlanRequest {
    BurnPlanRequest {
        route: BridgeRoute::new(BridgeChain::SolanaMainnetBeta, BridgeChain::EthereumMainnet),
        owner: owner.clone(),
        burn_token_account: token_account(owner, &wallet(USDC_MINT), ata),
        usdc_mint_account: valid_mint_account(),
        mint_recipient: EvmAddress::parse("0x2222222222222222222222222222222222222222").unwrap(),
        destination_caller: None,
        amount: UsdcAmount::parse_decimal("100").unwrap(),
        mode: BridgeMode::Standard,
        fee_bound: UsdcFee::parse_decimal("0.5").unwrap(),
        event_account: event.clone(),
        fee_quote: SolanaFeeQuote {
            network_fee_lamports: Fact::Known(5_000),
            rent_lamports: Fact::Known(2_039_280),
            available_lamports: Fact::Known(1_000_000_000),
        },
    }
}

fn sign(message: &[u8], signing: &SigningKey, signer: &WalletAddress) -> CctpSignerSignature {
    CctpSignerSignature {
        signer: signer.clone(),
        signature: SignatureBytes::from_bytes(signing.sign(message).to_bytes()),
    }
}

#[test]
fn burn_frozen_bytes_bind_both_identities_event_account_and_message_account() {
    let (owner_key, owner) = key(21);
    let (event_key, event) = key(22);
    let (other_key, other) = key(23);
    let ata = derive_ata(&owner, &wallet(USDC_MINT));
    let plan = plan_burn(&burn_request(&owner, &event, &ata)).unwrap();
    let compiled = compile(&CctpPlan::Burn(plan), BLOCKHASH).unwrap();
    let message = compiled.unsigned_message().bytes();
    assert_eq!(compiled.required_signers(), &[owner.clone(), event.clone()]);
    let owner_signature = sign(message, &owner_key, &owner);
    let event_signature = sign(message, &event_key, &event);
    let message_account = wallet(MT_PROGRAM);

    let envelope = assemble_burn(
        compiled.unsigned_message(),
        &compiled.message_digest(),
        &owner,
        &event,
        &message_account,
        &[owner_signature.clone(), event_signature.clone()],
    )
    .expect("two signatures bind exact frozen bytes");
    assert_eq!(envelope.bytes()[0], 2);
    assert_eq!(&envelope.bytes()[1..65], &owner_signature.signature.bytes());
    assert_eq!(
        &envelope.bytes()[65..129],
        &event_signature.signature.bytes()
    );
    assert_eq!(envelope.unsigned_digest(), compiled.message_digest());
    let verified = match VerifyFrozenTask::new().run(VerifyFrozenInput {
        envelope: &envelope,
        expected_signers: &[owner.clone(), event.clone()],
    }) {
        VerifyFrozenOutcome::Verified(verified) => verified,
        VerifyFrozenOutcome::Rejected(error) => panic!("frozen envelope rejected: {error:?}"),
    };
    assert_eq!(verified.signatures().len(), 2);

    // Missing/extra signature, wrong identity order, wrong event key and
    // wrong message account all fail closed.
    assert!(
        assemble_burn(
            compiled.unsigned_message(),
            &compiled.message_digest(),
            &owner,
            &event,
            &message_account,
            &[owner_signature.clone()],
        )
        .is_err()
    );
    let wrong_event_signature = sign(message, &other_key, &other);
    assert!(
        assemble_burn(
            compiled.unsigned_message(),
            &compiled.message_digest(),
            &owner,
            &event,
            &message_account,
            &[
                owner_signature.clone(),
                CctpSignerSignature {
                    signer: event.clone(),
                    signature: wrong_event_signature.signature,
                },
            ],
        )
        .is_err()
    );
    assert!(
        assemble_burn(
            compiled.unsigned_message(),
            &compiled.message_digest(),
            &event,
            &owner,
            &message_account,
            &[owner_signature.clone(), event_signature.clone()],
        )
        .is_err()
    );
    assert!(
        assemble_burn(
            compiled.unsigned_message(),
            &compiled.message_digest(),
            &owner,
            &event,
            &other,
            &[owner_signature.clone(), event_signature.clone()],
        )
        .is_err()
    );
    assert!(
        assemble_burn(
            compiled.unsigned_message(),
            &compiled.message_digest(),
            &owner,
            &other,
            &message_account,
            &[owner_signature.clone(), event_signature.clone()],
        )
        .is_err()
    );
}

#[test]
fn event_account_status_is_read_only_and_reports_original_rent_payer() {
    let rent_payer = key(31).1;
    let account = key(32).1;
    let owner = wallet(MT_PROGRAM);
    let fixture_message = {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../fixtures/bridge/messages/burn-messages.json");
        let text = fs::read_to_string(path).unwrap();
        let document: Value = serde_json::from_str(&text).unwrap();
        let raw = document["vectors"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| {
                v["id"].as_str()
                    == Some("message.valid.solana-mainnet-beta->ethereum-mainnet.standard")
            })
            .unwrap()["value"]["rawHex"]
            .as_str()
            .unwrap();
        let raw = raw.strip_prefix("0x").unwrap_or(raw);
        (0..raw.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&raw[i..i + 2], 16).unwrap())
            .collect::<Vec<u8>>()
    };
    let mut data = Vec::new();
    data.extend_from_slice(&[0x83, 0x64, 0x85, 0x38, 0xa6, 0xe1, 0x97, 0x3c]);
    data.extend_from_slice(&rent_payer.bytes());
    data.extend_from_slice(&1_700_000_000i64.to_le_bytes());
    data.extend_from_slice(&(fixture_message.len() as u32).to_le_bytes());
    data.extend_from_slice(&fixture_message);

    let check = |address: &WalletAddress,
                 owner_program: Option<&WalletAddress>,
                 exists: bool,
                 data: Option<&[u8]>| {
        let observed = ObservedSolanaAccount {
            address: address.clone(),
            owner_program: owner_program.cloned(),
            exists,
            data: data.map(|bytes| bytes.to_vec()),
        };
        match CheckEventAccountTask::new().run(CheckEventAccountInput { account: &observed }) {
            CheckEventAccountOutcome::Status(status) => status,
        }
    };
    let status = check(&account, Some(&owner), true, Some(&data));
    assert_eq!(status.account, account);
    assert!(status.exists);
    assert!(status.owner_matches_message_transmitter);
    assert_eq!(status.rent_payer, Some(rent_payer.clone()));
    assert_eq!(status.created_at, Some(1_700_000_000));
    assert!(status.message_present);
    assert!(status.reclaim_eligible);
    assert!(!status.reclaim_action_supported);

    let missing = check(&account, Some(&owner), false, None);
    assert!(!missing.exists);
    assert!(!missing.reclaim_eligible);
    assert_eq!(missing.rent_payer, None);
    let wrong_owner = check(&account, Some(&account), true, Some(&data));
    assert!(!wrong_owner.owner_matches_message_transmitter);
    assert!(!wrong_owner.reclaim_eligible);
    let malformed = check(&account, Some(&owner), true, Some(&[0u8; 16]));
    assert!(malformed.owner_matches_message_transmitter);
    assert!(!malformed.message_present);
    assert!(!malformed.reclaim_eligible);
}
