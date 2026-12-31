//! Canonical legacy message encoding, local Ed25519 verification over frozen
//! bytes and explicit fee/rent fact vectors.

use std::fs;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use ed25519_dalek::{Signer, SigningKey};
use serde_json::Value;
use sha2::{Digest, Sha256};
use solana_pubkey::Pubkey;
use uniclaviger_data::bridge::*;
use uniclaviger_data::bridge::{UnknownReason, UnknownReasonCode};
use uniclaviger_data::shapes::{MintId, Slot, WalletAddress};
use uniclaviger_data::write::{MessageDigest, SignatureBytes, UnsignedMessage};
use uniclaviger_solana_cctp::{
    AssembleReceiveInput, AssembleReceiveOutcome, AssembleReceiveTask, AssessFeesInput,
    AssessFeesOutcome, AssessFeesTask, BurnPlan, BurnPlanRequest, CctpPlan, CctpSignerSignature,
    CompileInput, CompileOutcome, CompileTask, CompiledCctpTransaction, ObservedSolanaAccount,
    PlanBurnInput, PlanBurnOutcome, PlanBurnTask, PlanReceiveInput, PlanReceiveOutcome,
    PlanReceiveTask, ReceivePlan, ReceivePlanRequest, SolanaFeeAccount, SolanaFeeQuote,
    VerifiedSolanaTransaction, VerifyFrozenInput, VerifyFrozenOutcome, VerifyFrozenTask,
    VerifySignatureInput, VerifySignatureOutcome, VerifySignatureTask,
};

const USDC_MINT: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";
const TOKEN_PROGRAM: &str = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";
const ATA_PROGRAM: &str = "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL";
const TM_PROGRAM: &str = "CCTPV2vPZJS2u2BBsUoscuikbYjnpFmbFsvVuJdgUMQe";
const BLOCKHASH: &str = "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d";
const FEE_RECIPIENT: &str = "5TeWSsjg2gbxCyWVniXeCmwM7UtHTCK7svzJr5xYJzHf";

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

fn assemble_receive(
    unsigned_message: &UnsignedMessage,
    expected_digest: &MessageDigest,
    signatures: &[CctpSignerSignature],
) -> Result<FrozenSignedBytes, BridgeError> {
    match AssembleReceiveTask::new().run(AssembleReceiveInput {
        unsigned_message,
        expected_digest,
        signatures,
    }) {
        AssembleReceiveOutcome::Frozen(envelope) => Ok(envelope),
        AssembleReceiveOutcome::Rejected(error) => Err(error),
    }
}

fn wallet(text: &str) -> WalletAddress {
    WalletAddress::parse(text).expect("wallet")
}

fn verify_signature(
    unsigned_message: &UnsignedMessage,
    expected_signer: &WalletAddress,
    signature: &SignatureBytes,
) -> Result<(), BridgeError> {
    match VerifySignatureTask::new().run(VerifySignatureInput {
        unsigned_message,
        expected_signer,
        signature,
    }) {
        VerifySignatureOutcome::Verified => Ok(()),
        VerifySignatureOutcome::Rejected(error) => Err(error),
    }
}

fn verify_frozen(
    envelope: &FrozenSignedBytes,
    expected_signers: &[WalletAddress],
) -> Result<VerifiedSolanaTransaction, BridgeError> {
    match VerifyFrozenTask::new().run(VerifyFrozenInput {
        envelope,
        expected_signers,
    }) {
        VerifyFrozenOutcome::Verified(verified) => Ok(verified),
        VerifyFrozenOutcome::Rejected(error) => Err(error),
    }
}

fn key(seed: u8) -> (SigningKey, WalletAddress) {
    let signing = SigningKey::from_bytes(&[seed; 32]);
    let address = WalletAddress::from_bytes(signing.verifying_key().to_bytes());
    (signing, address)
}

fn sign(message: &[u8], signing: &SigningKey, signer: &WalletAddress) -> CctpSignerSignature {
    let signature = signing.sign(message);
    CctpSignerSignature {
        signer: signer.clone(),
        signature: SignatureBytes::from_bytes(signature.to_bytes()),
    }
}

fn keccakless_digest(bytes: &[u8]) -> MessageDigest {
    let hash = Sha256::digest(bytes);
    let mut out = [0u8; 32];
    out.copy_from_slice(&hash);
    MessageDigest::from_bytes(out)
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
    use base64::Engine;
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

fn fees() -> SolanaFeeQuote {
    SolanaFeeQuote {
        network_fee_lamports: Fact::Known(5_000),
        rent_lamports: Fact::Known(2_039_280),
        available_lamports: Fact::Known(1_000_000_000),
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
        fee_quote: fees(),
    }
}

fn evm_bytes32(address: &str) -> [u8; 32] {
    let text = address.strip_prefix("0x").unwrap_or(address);
    let raw: Vec<u8> = (0..text.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&text[index..index + 2], 16).unwrap())
        .collect();
    let mut out = [0u8; 32];
    out[12..].copy_from_slice(&raw);
    out
}

fn uint256_u64(value: u64) -> [u8; 32] {
    let mut out = [0u8; 32];
    out[24..].copy_from_slice(&value.to_be_bytes());
    out
}

fn receive_message(mint_recipient: [u8; 32]) -> Vec<u8> {
    let mut message = Vec::new();
    message.extend_from_slice(&1u32.to_be_bytes());
    message.extend_from_slice(&0u32.to_be_bytes());
    message.extend_from_slice(&5u32.to_be_bytes());
    message.extend_from_slice(&[0x11u8; 32]);
    message.extend_from_slice(&evm_bytes32("0x28b5a0e9C621a5BadaA536219b3a228C8168cf5d"));
    message.extend_from_slice(&wallet(TM_PROGRAM).bytes());
    message.extend_from_slice(&[0u8; 32]);
    message.extend_from_slice(&2_000u32.to_be_bytes());
    message.extend_from_slice(&2_000u32.to_be_bytes());
    message.extend_from_slice(&1u32.to_be_bytes());
    message.extend_from_slice(&evm_bytes32("0xA0b86991c6218b36c1d19D4a2e9Eb0cE3606eB48"));
    message.extend_from_slice(&mint_recipient);
    message.extend_from_slice(&uint256_u64(100_000_000));
    message.extend_from_slice(&evm_bytes32("0x1111111111111111111111111111111111111111"));
    message.extend_from_slice(&uint256_u64(0));
    message.extend_from_slice(&uint256_u64(0));
    message.extend_from_slice(&uint256_u64(25_000_000));
    message
}

#[test]
fn burn_message_encoding_signature_verification_and_frozen_envelope() {
    let (owner_signing, owner) = key(1);
    let (event_signing, event) = key(2);
    let ata = derive_ata(&owner, &wallet(USDC_MINT));
    let plan = plan_burn(&burn_request(&owner, &event, &ata)).expect("burn plan");
    let compiled = compile(&CctpPlan::Burn(plan), BLOCKHASH).expect("compile burn");
    let message_bytes = compiled.unsigned_message().bytes();
    assert!(message_bytes.len() <= 1232);
    assert_eq!(message_bytes[0], 2); // owner + event account signers
    assert_eq!(message_bytes[1], 0); // no read-only signers
    assert_eq!(compiled.message_digest(), keccakless_digest(message_bytes));
    assert_eq!(compiled.required_signers(), &[owner.clone(), event.clone()]);
    assert_eq!(compiled.recent_blockhash(), BLOCKHASH);

    let owner_signature = sign(message_bytes, &owner_signing, &owner);
    let event_signature = sign(message_bytes, &event_signing, &event);
    verify_signature(
        compiled.unsigned_message(),
        &owner,
        &owner_signature.signature,
    )
    .expect("owner signature verifies");
    verify_signature(
        compiled.unsigned_message(),
        &event,
        &event_signature.signature,
    )
    .expect("event signature verifies");

    // Signatures may be supplied out of order; assembly orders them by the
    // message's required signer order.
    let envelope = assemble_receive(
        compiled.unsigned_message(),
        &compiled.message_digest(),
        &[event_signature.clone(), owner_signature.clone()],
    )
    .expect("assemble frozen envelope");
    assert_eq!(envelope.chain(), BridgeChain::SolanaMainnetBeta);
    assert_eq!(envelope.unsigned_digest(), compiled.message_digest());
    let signed = envelope.bytes();
    assert_eq!(signed[0], 2);
    assert_eq!(&signed[1..65], &owner_signature.signature.bytes());
    assert_eq!(&signed[65..129], &event_signature.signature.bytes());
    assert_eq!(&signed[129..], message_bytes);

    let verified = verify_frozen(&envelope, compiled.required_signers())
        .expect("frozen envelope verifies");
    assert_eq!(verified.message_digest(), compiled.message_digest());
    assert_eq!(verified.unsigned_message().bytes(), message_bytes);
    assert_eq!(verified.signatures().len(), 2);

    // Wrong expected identity, wrong signature bytes and tampered message bytes
    // all reject locally.
    let (_other_signing, other) = key(9);
    let error = verify_signature(
            compiled.unsigned_message(),
            &other,
            &owner_signature.signature,
        )
        .expect_err("wrong identity");
    assert_eq!(error.code().as_str(), "SignerIdentityMismatch");
    let wrong_signed = sign(b"other bytes", &owner_signing, &owner);
    let error = verify_signature(compiled.unsigned_message(), &owner, &wrong_signed.signature)
        .expect_err("wrong message signature");
    assert_eq!(error.code().as_str(), "InvalidSignature");
    let mut tampered = message_bytes.to_vec();
    let last = tampered.len() - 1;
    tampered[last] ^= 0x01;
    let tampered_message = UnsignedMessage::new(tampered).unwrap();
    let error = verify_signature(&tampered_message, &owner, &owner_signature.signature)
        .expect_err("tampered bytes");
    assert_eq!(error.code().as_str(), "InvalidSignature");

    let error = assemble_receive(
        compiled.unsigned_message(),
        &compiled.message_digest(),
        &[owner_signature.clone()],
    )
    .expect_err("missing signature");
    assert_eq!(error.code().as_str(), "SignerIdentityMismatch");
    let error = assemble_receive(
        compiled.unsigned_message(),
        &compiled.message_digest(),
        &[owner_signature.clone(), wrong_signed.clone()],
    )
    .expect_err("unexpected signer identity");
    assert_eq!(error.code().as_str(), "SignerIdentityMismatch");
    let wrong_digest = MessageDigest::from_bytes([0u8; 32]);
    let error = assemble_receive(
        compiled.unsigned_message(),
        &wrong_digest,
        &[owner_signature.clone(), event_signature.clone()],
    )
    .expect_err("wrong digest");
    assert_eq!(error.code().as_str(), "InvalidSignature");

    let error = verify_frozen(&envelope, &[owner.clone(), other.clone()])
        .expect_err("wrong expected signer set");
    assert_eq!(error.code().as_str(), "SignerIdentityMismatch");

    let mut tampered_bytes = signed.to_vec();
    tampered_bytes[1] ^= 0x01;
    let tampered_envelope = FrozenSignedBytes::new(
        BridgeChain::SolanaMainnetBeta,
        tampered_bytes,
        compiled.message_digest(),
    )
    .unwrap();
    let error = verify_frozen(&tampered_envelope, compiled.required_signers())
        .expect_err("tampered signature byte");
    assert_eq!(error.code().as_str(), "InvalidSignature");

    let wrong_chain = FrozenSignedBytes::new(
        BridgeChain::EthereumMainnet,
        signed.to_vec(),
        compiled.message_digest(),
    )
    .unwrap();
    let error = verify_frozen(&wrong_chain, compiled.required_signers())
        .expect_err("wrong chain envelope");
    assert_eq!(error.code().as_str(), "WrongChain");
}

#[test]
fn receive_message_compiles_single_signer_and_rejects_bad_blockhash() {
    let (payer_signing, payer) = key(7);
    let mint = wallet(USDC_MINT);
    let ata = derive_ata(&payer, &mint);
    let recipient = SolanaUsdcRecipient::new(
        payer.clone(),
        MintId(USDC_MINT.to_string()),
        ata.clone(),
        MintId(USDC_MINT.to_string()),
        payer.clone(),
    )
    .unwrap();
    let request = ReceivePlanRequest {
        message: receive_message(ata.bytes()),
        attestation: vec![0xABu8; 65],
        recipient,
        recipient_token_account: token_account(&payer, &mint, &ata),
        usdc_mint_account: valid_mint_account(),
        payer: payer.clone(),
        fee_recipient: wallet(FEE_RECIPIENT),
        current_slot: Slot(24_000_000),
        fee_quote: fees(),
    };
    let plan = plan_receive(&request).expect("receive plan");
    assert_eq!(plan.fee().account_bytes, 9);
    let compiled = compile(&CctpPlan::Receive(plan), BLOCKHASH).expect("compile receive");
    let message_bytes = compiled.unsigned_message().bytes();
    assert_eq!(message_bytes[0], 1);
    assert_eq!(compiled.required_signers(), &[payer.clone()]);
    let signature = sign(message_bytes, &payer_signing, &payer);
    let envelope = assemble_receive(
        compiled.unsigned_message(),
        &compiled.message_digest(),
        &[signature],
    )
    .expect("assemble receive envelope");
    assert_eq!(envelope.bytes()[0], 1);
    assert_eq!(envelope.bytes().len(), 1 + 64 + message_bytes.len());
    verify_frozen(&envelope, &[payer])
        .expect("verify receive envelope");

    let error = compile(
        &CctpPlan::Receive(plan_receive(&request).unwrap()),
        "not a blockhash",
    )
    .expect_err("invalid blockhash");
    assert_eq!(error.code().as_str(), "InvalidInput");
}

#[test]
fn fee_and_rent_facts_are_explicit_and_unknown_never_becomes_zero() {
    let assess_task = AssessFeesTask::new();
    let assess = |account: SolanaFeeAccount, quote: &SolanaFeeQuote| match assess_task
        .run(AssessFeesInput::Assess { account, quote })
    {
        AssessFeesOutcome::Costs(assessment) => assessment,
        other => panic!("expected Costs, got {other:?}"),
    };
    let burn_account = SolanaFeeAccount::BurnEvent {
        amount: UsdcAmount::parse_decimal("100").unwrap(),
        fee_bound: UsdcFee::parse_decimal("0.5").unwrap(),
    };
    let known = assess(
        burn_account,
        &SolanaFeeQuote {
            network_fee_lamports: Fact::Known(5_000),
            rent_lamports: Fact::Known(2_039_280),
            available_lamports: Fact::Known(3_000_000),
        },
    );
    assert_eq!(known.account_bytes, 428);
    assert_eq!(known.network_fee.known().unwrap().base_units(), 5_000);
    assert_eq!(
        known.network_fee.known().unwrap().currency(),
        NativeCurrency::Sol
    );
    assert_eq!(known.rent.known().unwrap().lamports(), 2_039_280);
    assert_eq!(known.rent.known().unwrap().account_bytes(), 428);
    assert_eq!(known.total_lamports.known().copied(), Some(2_044_280));
    assert!(known.sufficient);
    assert!(known.error.is_none());

    let reason = UnknownReason::new(UnknownReasonCode::RateLimited, "RPC rate limited").unwrap();
    let unknown_fee = assess(
        burn_account,
        &SolanaFeeQuote {
            network_fee_lamports: Fact::Unknown(reason.clone()),
            rent_lamports: Fact::Known(2_039_280),
            available_lamports: Fact::Known(3_000_000),
        },
    );
    assert!(unknown_fee.network_fee.known().is_none());
    assert_eq!(
        unknown_fee.network_fee.unknown_reason().unwrap().code(),
        UnknownReasonCode::RateLimited
    );
    assert!(unknown_fee.total_lamports.known().is_none());
    assert!(!unknown_fee.sufficient);
    assert_eq!(
        unknown_fee.error.as_ref().unwrap().code().as_str(),
        "FeeUnknown"
    );

    let unknown_rent = assess(
        SolanaFeeAccount::UsedNonce,
        &SolanaFeeQuote {
            network_fee_lamports: Fact::Known(5_000),
            rent_lamports: Fact::Unknown(
                UnknownReason::new(UnknownReasonCode::NotQueried, "rent not queried").unwrap(),
            ),
            available_lamports: Fact::Known(3_000_000),
        },
    );
    assert_eq!(unknown_rent.account_bytes, 9);
    assert!(unknown_rent.rent.known().is_none());
    assert!(unknown_rent.total_lamports.known().is_none());
    assert!(!unknown_rent.sufficient);
    assert_eq!(
        unknown_rent.error.as_ref().unwrap().code().as_str(),
        "FeeUnknown"
    );

    let zero_quote = assess(
        burn_account,
        &SolanaFeeQuote {
            network_fee_lamports: Fact::Known(0),
            rent_lamports: Fact::Known(2_039_280),
            available_lamports: Fact::Known(3_000_000),
        },
    );
    assert!(zero_quote.network_fee.known().is_none());
    assert_eq!(
        zero_quote.error.as_ref().unwrap().code().as_str(),
        "FeeUnknown"
    );

    let no_chain_fee = assess(
        burn_account,
        &SolanaFeeQuote {
            network_fee_lamports: Fact::Known(5_000),
            rent_lamports: Fact::Known(2_039_280),
            available_lamports: Fact::Known(4_999),
        },
    );
    assert_eq!(
        no_chain_fee.error.as_ref().unwrap().code().as_str(),
        "InsufficientChainFee"
    );
    let no_rent = assess(
        burn_account,
        &SolanaFeeQuote {
            network_fee_lamports: Fact::Known(5_000),
            rent_lamports: Fact::Known(2_039_280),
            available_lamports: Fact::Known(5_000),
        },
    );
    assert_eq!(
        no_rent.error.as_ref().unwrap().code().as_str(),
        "InsufficientRent"
    );

    let missing_account = assess(
        SolanaFeeAccount::Explicit(0),
        &SolanaFeeQuote {
            network_fee_lamports: Fact::Known(5_000),
            rent_lamports: Fact::Known(2_039_280),
            available_lamports: Fact::Known(3_000_000),
        },
    );
    assert_eq!(missing_account.account_bytes, 0);
    assert_eq!(
        missing_account.error.as_ref().unwrap().code().as_str(),
        "InvalidInput"
    );

    let account_bytes = |account: SolanaFeeAccount| match assess_task
        .run(AssessFeesInput::AccountBytes { account })
    {
        AssessFeesOutcome::AccountBytes(bytes) => bytes,
        other => panic!("expected AccountBytes, got {other:?}"),
    };
    assert_eq!(account_bytes(burn_account), 428);
    assert_eq!(account_bytes(SolanaFeeAccount::UsedNonce), 9);
    assert_eq!(account_bytes(SolanaFeeAccount::RecipientAta), 165);

    let rent = |account: SolanaFeeAccount, rent_lamports: &Fact<u64>| match assess_task.run(
        AssessFeesInput::Rent {
            account,
            rent_lamports,
        },
    ) {
        AssessFeesOutcome::Rent(fact) => fact,
        other => panic!("expected Rent, got {other:?}"),
    };
    let recipient_rent = rent(SolanaFeeAccount::RecipientAta, &Fact::Known(2_039_280));
    assert_eq!(recipient_rent.known().unwrap().account_bytes(), 165);
    assert_eq!(recipient_rent.known().unwrap().lamports(), 2_039_280);
    let unknown_rent_reason =
        UnknownReason::new(UnknownReasonCode::SourceUnavailable, "rent unavailable").unwrap();
    let unknown_rent_fact = rent(
        SolanaFeeAccount::RecipientAta,
        &Fact::Unknown(unknown_rent_reason.clone()),
    );
    assert!(unknown_rent_fact.known().is_none());
    assert_eq!(
        unknown_rent_fact.unknown_reason().unwrap().code(),
        UnknownReasonCode::SourceUnavailable
    );
    let zero_rent_fact = rent(SolanaFeeAccount::RecipientAta, &Fact::Known(0));
    assert!(zero_rent_fact.known().is_none());
    assert_eq!(
        zero_rent_fact.unknown_reason().unwrap().code(),
        UnknownReasonCode::UnsupportedFormat
    );

    let (owner_signing, owner) = key(3);
    let _ = owner_signing;
    let (_, event) = key(4);
    let ata = derive_ata(&owner, &wallet(USDC_MINT));
    let mut request = burn_request(&owner, &event, &ata);
    request.fee_quote.network_fee_lamports = Fact::Known(0);
    let error = plan_burn(&request).expect_err("unknown/zero fee blocks plan");
    assert_eq!(error.code().as_str(), "FeeUnknown");

    let _ = wallet(TM_PROGRAM);
}
