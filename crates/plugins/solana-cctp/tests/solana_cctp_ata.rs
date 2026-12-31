//! ATA/mint acceptance and rejection vectors from frozen F05 fixtures.

use std::fs;
use std::path::{Path, PathBuf};

use base64::Engine;
use serde_json::Value;
use uniclaviger_data::bridge::*;
use uniclaviger_data::shapes::{Slot, WalletAddress};
use uniclaviger_solana_cctp::{
    BurnPlanRequest, ObservedSolanaAccount, ResolveRecipientInput, ResolveRecipientOutcome,
    ResolveRecipientTask, SolanaCctpTask, SolanaFeeQuote,
};

const MINT_ID: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";
const EVENT_ACCOUNT: &str = "BPDK5gCzy8Hwad2axp3xnwQpVQ6hhea7fCH4JjgKcQVu";
const DEST_EVM: &str = "0x2222222222222222222222222222222222222222";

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

fn wallet(text: &str) -> WalletAddress {
    WalletAddress::parse(text).expect("fixture wallet")
}

fn decode_account(value: &Value) -> ObservedSolanaAccount {
    let address = wallet(value["accountAddress"].as_str().expect("account address"));
    let owner_program = value["accountOwnerProgram"]
        .as_str()
        .or_else(|| value["ownerProgram"].as_str())
        .map(wallet);
    let exists = value["accountExists"]
        .as_bool()
        .or_else(|| value["dataBase64"].as_str().map(|_| true))
        .unwrap_or(false);
    let data = value["dataBase64"].as_str().map(|encoded| {
        base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .expect("base64 fixture account")
    });
    ObservedSolanaAccount {
        address,
        owner_program,
        exists,
        data,
    }
}

fn valid_mint_account() -> ObservedSolanaAccount {
    decode_account(&fixture_vector("sample.solana-mainnet-beta.usdc-mint"))
}

fn valid_ata_account() -> ObservedSolanaAccount {
    decode_account(&fixture_vector("sample.solana-mainnet-beta.ata-valid"))
}

fn valid_fee_quote() -> SolanaFeeQuote {
    SolanaFeeQuote {
        network_fee_lamports: Fact::Known(5_000),
        rent_lamports: Fact::Known(2_039_280),
        available_lamports: Fact::Known(1_000_000_000),
    }
}

fn burn_request(
    owner: WalletAddress,
    burn_token_account: ObservedSolanaAccount,
    usdc_mint_account: ObservedSolanaAccount,
) -> BurnPlanRequest {
    BurnPlanRequest {
        route: BridgeRoute::new(BridgeChain::SolanaMainnetBeta, BridgeChain::EthereumMainnet),
        owner,
        burn_token_account,
        usdc_mint_account,
        mint_recipient: EvmAddress::parse(DEST_EVM).expect("EVM recipient"),
        destination_caller: None,
        amount: UsdcAmount::parse_decimal("100").expect("amount"),
        mode: BridgeMode::Standard,
        fee_bound: UsdcFee::parse_decimal("0.5").expect("fee bound"),
        event_account: wallet(EVENT_ACCOUNT),
        fee_quote: valid_fee_quote(),
    }
}

#[test]
fn valid_fixture_mint_and_ata_produce_exactly_one_cctp_burn_instruction() {
    let owner = wallet("Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r");
    let task = SolanaCctpTask::new();
    let plan = task
        .plan_burn(&burn_request(
            owner.clone(),
            valid_ata_account(),
            valid_mint_account(),
        ))
        .expect("valid ATA and native mint accepted");
    let instruction = plan.instruction();
    assert_eq!(
        instruction.program.as_str(),
        "CCTPV2vPZJS2u2BBsUoscuikbYjnpFmbFsvVuJdgUMQe"
    );
    assert_eq!(instruction.accounts.len(), 18);
    assert_eq!(plan.owner(), &owner);
    assert_eq!(
        plan.burn_token_account().as_str(),
        "378XdUDfAMrGFQM3SZr5KK91bWb1spob78HEwA9fGg9H"
    );
    assert_eq!(plan.destination_domain(), CctpDomain::new(0).unwrap());
    assert_eq!(plan.amount(), UsdcAmount::parse_decimal("100").unwrap());
    assert_eq!(
        plan.required_signers(),
        vec![owner.clone(), wallet(EVENT_ACCOUNT)]
    );
    assert_eq!(
        instruction.data[..8],
        [0xd7, 0x3c, 0x3d, 0x2e, 0x72, 0x37, 0x80, 0xb0]
    );
    // No ATA creation instruction/program is ever emitted.
    assert!(
        instruction
            .accounts
            .iter()
            .all(|account| account.address.as_str()
                != "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL")
    );
    assert!(plan.fee().error.is_none());
    assert!(plan.fee().sufficient);
    let address =
        ResolveRecipientTask::new().run(ResolveRecipientInput::Address { owner: &owner });
    assert_eq!(
        address,
        ResolveRecipientOutcome::Address {
            owner: owner.clone(),
            usdc_mint: wallet(MINT_ID),
            ata: plan.burn_token_account().clone(),
        }
    );
    let resolved = ResolveRecipientTask::new().run(ResolveRecipientInput::Observed {
        expected_owner: Some(&owner),
        recipient_token_account: &valid_ata_account(),
        usdc_mint_account: Some(&valid_mint_account()),
    });
    match resolved {
        ResolveRecipientOutcome::Recipient(recipient) => {
            assert_eq!(recipient.owner(), &owner);
            assert_eq!(recipient.ata(), plan.burn_token_account());
            assert_eq!(recipient.usdc_mint().0, MINT_ID);
        }
        other => panic!("valid ATA must resolve: {other:?}"),
    }
}

#[test]
fn missing_ata_stops_before_burn_with_fixture_reason() {
    let value = fixture_vector("sample.solana-mainnet-beta.ata-missing");
    let owner = wallet(value["owner"].as_str().expect("owner"));
    let account = decode_account(&value);
    assert!(!account.exists);
    let error = SolanaCctpTask::new()
        .plan_burn(&burn_request(
            owner.clone(),
            account.clone(),
            valid_mint_account(),
        ))
        .expect_err("missing ATA must stop before burn");
    assert_eq!(error.code().as_str(), "MissingAta");
    let resolved = ResolveRecipientTask::new().run(ResolveRecipientInput::Observed {
        expected_owner: Some(&owner),
        recipient_token_account: &account,
        usdc_mint_account: Some(&valid_mint_account()),
    });
    match resolved {
        ResolveRecipientOutcome::Rejected(error) => {
            assert_eq!(error.code().as_str(), "MissingAta");
        }
        other => panic!("missing ATA must be refused: {other:?}"),
    }
}

#[test]
fn wrong_mint_owner_and_derivation_are_rejected_before_burn() {
    let task = SolanaCctpTask::new();
    for (id, expected_code) in [
        ("sample.solana-mainnet-beta.ata-wrong-mint", "WrongMint"),
        ("sample.solana-mainnet-beta.ata-wrong-owner", "WrongOwner"),
        (
            "sample.solana-mainnet-beta.ata-wrong-derivation",
            "InvalidInput",
        ),
    ] {
        let value = fixture_vector(id);
        let owner = wallet(value["owner"].as_str().expect("owner"));
        let account = decode_account(&value);
        assert!(account.exists);
        let error = task
            .plan_burn(&burn_request(
                owner.clone(),
                account.clone(),
                valid_mint_account(),
            ))
            .expect_err("bad ATA must reject before burn");
        assert_eq!(error.code().as_str(), expected_code, "fixture {id}");
        let resolved = ResolveRecipientTask::new().run(ResolveRecipientInput::Observed {
            expected_owner: Some(&owner),
            recipient_token_account: &account,
            usdc_mint_account: Some(&valid_mint_account()),
        });
        match resolved {
            ResolveRecipientOutcome::Rejected(error) => {
                assert_eq!(error.code().as_str(), expected_code, "fixture {id}");
            }
            other => panic!("bad ATA fixture {id} must be refused: {other:?}"),
        }
    }
}

#[test]
fn non_native_or_fake_usdc_mint_is_rejected_before_burn() {
    let fake = decode_account(&fixture_vector("sample.solana-mainnet-beta.usdc-mint-fake"));
    let owner = wallet("Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r");
    let error = SolanaCctpTask::new()
        .plan_burn(&burn_request(
            owner.clone(),
            valid_ata_account(),
            fake.clone(),
        ))
        .expect_err("fake USDC mint must reject");
    assert_eq!(error.code().as_str(), "WrongMint");
    let resolved = ResolveRecipientTask::new().run(ResolveRecipientInput::Observed {
        expected_owner: Some(&owner),
        recipient_token_account: &valid_ata_account(),
        usdc_mint_account: Some(&fake),
    });
    match resolved {
        ResolveRecipientOutcome::Rejected(error) => assert_eq!(error.code().as_str(), "WrongMint"),
        other => panic!("fake USDC mint must be refused: {other:?}"),
    }

    // A real-shaped mint account whose address is not the canonical mint.
    let mut wrong_address = valid_mint_account();
    wrong_address.address = wallet("HtitnHRYqZFdsdXt3gYhjqwi2hbKNtdzh1d3a2CmnHdj");
    let error = SolanaCctpTask::new()
        .plan_burn(&burn_request(owner, valid_ata_account(), wrong_address))
        .expect_err("non-canonical USDC mint must reject");
    assert_eq!(error.code().as_str(), "WrongMint");
    assert_eq!(wallet(MINT_ID).as_str(), MINT_ID);
}

#[test]
fn frozen_ata_is_rejected_and_does_not_plan_burn() {
    let mut ata = valid_ata_account();
    let data = ata.data.as_mut().expect("ATA data");
    data[108] = 2; // frozen token account state
    let owner = wallet("Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r");
    let error = SolanaCctpTask::new()
        .plan_burn(&burn_request(
            owner.clone(),
            ata.clone(),
            valid_mint_account(),
        ))
        .expect_err("frozen ATA must reject");
    assert_eq!(error.code().as_str(), "Frozen");
    let resolved = ResolveRecipientTask::new().run(ResolveRecipientInput::Observed {
        expected_owner: Some(&owner),
        recipient_token_account: &ata,
        usdc_mint_account: Some(&valid_mint_account()),
    });
    match resolved {
        ResolveRecipientOutcome::Rejected(error) => assert_eq!(error.code().as_str(), "Frozen"),
        other => panic!("frozen ATA must be refused: {other:?}"),
    }
    let _ = Slot(0);
}
