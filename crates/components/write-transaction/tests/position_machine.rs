//! T10 decision-machine tests: canonical v2 digest fixed vectors, per-field
//! mutation, TTL and limit boundaries, exhaustive machine tables/reachable
//! paths, simulate isolation, explicit execution authorization, pre-sign hash
//! resimulation and no re-sign after signature.

use std::fs;
use std::path::PathBuf;

use serde_json::Value;
use sha2::{Digest, Sha256};
use uniclaviger_component_write_transaction::{
    AssessPlanFacts, AssessPlanInput, AssessPlanOutcome, AssessPlanSession, AssessPlanStart,
    MAX_PRE_SIGN_REBUILDS, MAX_SAME_BYTES_RESENDS, PositionExecutionAuthority, PositionPreview,
    PositionTask, PositionTaskRequirement, PositionTaskStep, assess_plan_flow,
    position_confirmation_flow, position_execution_flow,
};
use uniclaviger_data::position::*;
use uniclaviger_data::shapes::{
    AccountId, ExactDecimal, MintId, Network, Revision, Scope, Slot, Timestamp, WalletAddress,
};
use uniclaviger_data::write::{
    AccountMetaPlan, ConfirmationDigest, FeeBound, InstructionKind, InstructionPlan, MessageDigest,
    ObligationResolution, QuoteBounds, RentBound, RentEstimate, SignatureBytes, SignerPublicKey,
    SimulationOutcome, UnsignedMessage, WriteErrorCode,
};
use uniclaviger_kernel::validate_machine;

const KLEND: &str = "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD";
const COMPUTE: &str = "ComputeBudget111111111111111111111111111111";
const DOMAIN: &str = "kamino-write-confirmation/v2";

fn addr(byte: u8) -> AccountId {
    AccountId::new(WalletAddress::from_bytes([byte; 32]).to_string())
}

fn wallet() -> WalletAddress {
    WalletAddress::from_bytes([7u8; 32])
}

fn mint() -> MintId {
    MintId(WalletAddress::from_bytes([9u8; 32]).to_string())
}

fn wallet_account() -> AccountId {
    AccountId::new(wallet().as_str())
}

fn meta(address: AccountId, signer: bool, writable: bool) -> AccountMetaPlan {
    AccountMetaPlan::new(address, signer, writable).unwrap()
}

fn instruction(
    kind: InstructionKind,
    program: &str,
    accounts: Vec<AccountMetaPlan>,
    data: Vec<u8>,
) -> InstructionPlan {
    InstructionPlan::new(kind, AccountId::new(program), accounts, data).unwrap()
}

fn target(collateral: u64, debt: &str, wallet_liquidity: Option<u64>) -> PositionTargetView {
    PositionTargetView::new(
        collateral,
        ExactDecimal::parse(debt).unwrap(),
        wallet_liquidity,
    )
    .unwrap()
}

fn risk_values(debt: &str, health: Option<&str>) -> PositionRiskValues {
    let ltv = if debt == "0" { None } else { Some("0.25") };
    let ltv_reason = if debt == "0" {
        Some(RiskRatioReason::NoDebt)
    } else {
        None
    };
    PositionRiskValues::new(
        ExactDecimal::parse("200").unwrap(),
        ExactDecimal::parse(debt).unwrap(),
        ExactDecimal::parse(debt).unwrap(),
        ExactDecimal::parse("150").unwrap(),
        ExactDecimal::parse("160").unwrap(),
        ExactDecimal::parse("100").unwrap(),
        ltv.map(|value| ExactDecimal::parse(value).unwrap()),
        ltv_reason,
        ltv.map(|value| ExactDecimal::parse(value).unwrap()),
        health.map(|value| ExactDecimal::parse(value).unwrap()),
        if health.is_some() {
            None
        } else {
            Some(RiskRatioReason::NoDebt)
        },
    )
    .unwrap()
}

fn risk() -> PositionRisk {
    PositionRisk::new(
        risk_values("50", Some("3.2")),
        risk_values("50", Some("3.2")),
    )
}

fn policy() -> PositionPolicy {
    PositionPolicy::new(
        FeeBound::new(MAX_NETWORK_FEE_LAMPORTS).unwrap(),
        RentBound::new(MAX_RENT_LAMPORTS).unwrap(),
    )
    .unwrap()
}

fn repay_plan() -> PositionPlan {
    let quote = PositionQuote::Repay(
        PositionRepayQuote::new(
            40,
            ExactDecimal::parse("40").unwrap(),
            40,
            0,
            QuoteBounds::new(40, 40).unwrap(),
            target(198, "100", Some(1_000)),
            target(198, "60", Some(960)),
            PositionFeeBreakdown::new(Some(5_000), 2_000_000, 0, 0, 0, 0).unwrap(),
        )
        .unwrap(),
    );
    let mut accounts = vec![
        meta(wallet_account(), true, true),
        meta(addr(2), false, true),
        meta(addr(1), false, false),
        meta(addr(3), false, true),
        meta(addr(4), false, false),
        meta(addr(5), false, true),
        meta(wallet_account(), false, true),
        meta(addr(6), false, false),
        meta(addr(7), false, false),
        meta(addr(8), false, false),
        meta(addr(9), false, false),
        meta(addr(10), false, true),
    ];
    accounts[0] = meta(wallet_account(), true, true);
    PositionPlan::new(
        Scope::new("config-main", Network::MainnetBeta),
        wallet(),
        wallet(),
        wallet(),
        addr(1),
        Some(addr(2)),
        addr(3),
        mint(),
        PositionAction::repay(40).unwrap(),
        ObligationResolution::use_existing(addr(2)).unwrap(),
        vec![
            instruction(
                InstructionKind::ComputeBudget,
                COMPUTE,
                Vec::new(),
                vec![2, 64, 66, 15, 0],
            ),
            instruction(
                InstructionKind::RefreshReserve,
                KLEND,
                vec![meta(addr(3), false, true), meta(addr(1), false, false)],
                vec![8, 0],
            ),
            instruction(
                InstructionKind::RefreshObligation,
                KLEND,
                vec![
                    meta(addr(1), false, false),
                    meta(addr(2), false, true),
                    meta(addr(3), false, true),
                ],
                vec![8, 1],
            ),
            instruction(
                InstructionKind::RepayV2,
                KLEND,
                accounts,
                vec![
                    0x74, 0xae, 0xd5, 0x4c, 0xb4, 0x35, 0xd2, 0x90, 40, 0, 0, 0, 0, 0, 0, 0,
                ],
            ),
        ],
        400_000,
        vec![RentEstimate::new(2_000_000, 3_344, Slot(42)).unwrap()],
        false,
        quote,
        risk(),
        policy(),
    )
    .unwrap()
}

fn deposit_plan(create: bool, metadata: bool) -> PositionPlan {
    let resolution = if create {
        ObligationResolution::create_new_vanilla(addr(20), metadata).unwrap()
    } else {
        ObligationResolution::use_existing(addr(2)).unwrap()
    };
    let obligation = if create { addr(20) } else { addr(2) };
    let quote = PositionQuote::Deposit(
        PositionDepositQuote::new(
            100,
            99,
            198,
            6,
            6,
            QuoteBounds::new(90, 100).unwrap(),
            target(0, "0", Some(1_000)),
            target(198, "0", Some(901)),
            PositionFeeBreakdown::new(Some(5_000), 2_000_000, 0, 0, 0, 0).unwrap(),
        )
        .unwrap(),
    );
    let mut instructions = vec![instruction(
        InstructionKind::ComputeBudget,
        COMPUTE,
        Vec::new(),
        vec![2, 0, 0, 0],
    )];
    if create {
        if metadata {
            instructions.push(instruction(
                InstructionKind::InitUserMetadata,
                KLEND,
                vec![meta(wallet_account(), true, true)],
                vec![1],
            ));
        }
        instructions.push(instruction(
            InstructionKind::InitObligation,
            KLEND,
            vec![meta(addr(20), false, true)],
            vec![2],
        ));
    }
    instructions.push(instruction(
        InstructionKind::DepositCollateralV2,
        KLEND,
        vec![meta(wallet_account(), true, true)],
        vec![3],
    ));
    PositionPlan::new(
        Scope::new("config-main", Network::MainnetBeta),
        wallet(),
        wallet(),
        wallet(),
        addr(1),
        Some(obligation),
        addr(3),
        mint(),
        PositionAction::deposit(100).unwrap(),
        resolution,
        instructions,
        400_000,
        vec![RentEstimate::new(2_000_000, 3_344, Slot(42)).unwrap()],
        false,
        quote,
        risk(),
        policy(),
    )
    .unwrap()
}

fn withdraw_plan(all: bool) -> PositionPlan {
    let action = if all {
        PositionAction::withdraw_all()
    } else {
        PositionAction::withdraw_collateral(50).unwrap()
    };
    let requested = if all {
        WithdrawAmount::All
    } else {
        WithdrawAmount::Collateral(CollateralN::new(50).unwrap())
    };
    let quote = PositionQuote::Withdraw(
        PositionWithdrawQuote::new(
            requested,
            50,
            90,
            6,
            6,
            QuoteBounds::new(80, 100).unwrap(),
            target(198, "0", Some(1_000)),
            target(148, "0", Some(1_090)),
            PositionFeeBreakdown::new(Some(5_000), 0, 0, 0, 0, 0).unwrap(),
            false,
        )
        .unwrap(),
    );
    PositionPlan::new(
        Scope::new("config-main", Network::MainnetBeta),
        wallet(),
        wallet(),
        wallet(),
        addr(1),
        Some(addr(2)),
        addr(3),
        mint(),
        action,
        ObligationResolution::use_existing(addr(2)).unwrap(),
        vec![instruction(
            InstructionKind::WithdrawCollateralV2,
            KLEND,
            vec![meta(wallet_account(), true, true)],
            vec![3],
        )],
        400_000,
        Vec::new(),
        false,
        quote,
        risk(),
        policy(),
    )
    .unwrap()
}

fn borrow_plan() -> PositionPlan {
    let quote = PositionQuote::Borrow(
        PositionBorrowQuote::new(
            100,
            103,
            QuoteBounds::new(100, 100).unwrap(),
            target(198, "0", Some(1_000)),
            target(198, "103", Some(1_100)),
            PositionFeeBreakdown::new(Some(5_000), 0, 3, 2, 1, 0).unwrap(),
        )
        .unwrap(),
    );
    PositionPlan::new(
        Scope::new("config-main", Network::MainnetBeta),
        wallet(),
        wallet(),
        wallet(),
        addr(1),
        Some(addr(2)),
        addr(3),
        mint(),
        PositionAction::borrow(100).unwrap(),
        ObligationResolution::use_existing(addr(2)).unwrap(),
        vec![instruction(
            InstructionKind::BorrowV2,
            KLEND,
            vec![meta(wallet_account(), true, true)],
            vec![3],
        )],
        400_000,
        Vec::new(),
        false,
        quote,
        risk(),
        policy(),
    )
    .unwrap()
}

struct Fixture {
    plan: PositionPlan,
    nonce: String,
    issued_at: Timestamp,
    expires_at: Timestamp,
    payload: Vec<u8>,
    digest: ConfirmationDigest,
    valid_now: Timestamp,
    expired_now: Timestamp,
    regressed_now: Timestamp,
}

fn fixture() -> Fixture {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../fixtures/transactions/position-digest.json");
    let raw = fs::read_to_string(path).expect("read position-digest fixture");
    let value: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(value["domain"], DOMAIN);
    assert_eq!(value["secretMaterial"], false);
    let vector = &value["vectors"][0];
    let plan: PositionPlan = serde_json::from_value(vector["plan"].clone()).unwrap();
    let nonce = vector["nonce"].as_str().unwrap().to_string();
    let issued_at = Timestamp::from_millis(vector["issuedAtMillis"].as_i64().unwrap());
    let expires_at = Timestamp::from_millis(vector["expiresAtMillis"].as_i64().unwrap());
    let payload =
        hex_decode(vector["canonicalPayloadHex"].as_str().unwrap()).expect("fixture payload hex");
    let digest = ConfirmationDigest::parse_hex(vector["digestHex"].as_str().unwrap()).unwrap();
    Fixture {
        plan,
        nonce,
        issued_at,
        expires_at,
        payload,
        digest,
        valid_now: Timestamp::from_millis(value["boundaries"]["validNowMillis"].as_i64().unwrap()),
        expired_now: Timestamp::from_millis(
            value["boundaries"]["expiredNowMillis"].as_i64().unwrap(),
        ),
        regressed_now: Timestamp::from_millis(
            value["boundaries"]["regressedNowMillis"].as_i64().unwrap(),
        ),
    }
}

fn hex_decode(text: &str) -> Option<Vec<u8>> {
    let raw = text.as_bytes();
    if raw.len() % 2 != 0 {
        return None;
    }
    let digit = |byte: u8| match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    };
    let mut out = Vec::with_capacity(raw.len() / 2);
    for pair in raw.chunks_exact(2) {
        out.push((digit(pair[0])? << 4) | digit(pair[1])?);
    }
    Some(out)
}

fn request_for(plan: &PositionPlan, mode: PositionMode) -> PositionRequest {
    PositionRequest::new(
        plan.scope().clone(),
        Some(plan.wallet().clone()),
        plan.market().clone(),
        plan.obligation().cloned(),
        plan.reserve().clone(),
        plan.action(),
        mode,
    )
    .unwrap()
}

fn receipt_for(plan: &PositionPlan) -> SimulationReceipt {
    let message_bytes = vec![0x80, 1, 2, 3, 4, 5];
    let digest = MessageDigest::from_bytes(Sha256::digest(&message_bytes).into());
    let diff = SimulatedAccountDiff::new(
        plan.reserve().clone(),
        plan.market().clone(),
        7_000,
        7_100,
        vec![1],
        vec![2],
    )
    .unwrap();
    SimulationReceipt::new(
        UnsignedMessage::new(message_bytes).unwrap(),
        digest,
        Slot(42),
        SimulationOutcome::passed(Some(120_000)),
        vec![diff],
    )
    .unwrap()
}

fn record_for(fx: &Fixture) -> PreviewRecord {
    PreviewRecord::new(
        fx.digest,
        fx.payload.clone(),
        fx.nonce.clone(),
        fx.issued_at,
        fx.expires_at,
        Revision::INITIAL,
        PreviewState::Available,
    )
    .unwrap()
}

fn claim_task(
    task: &mut PositionTask,
    fx: &Fixture,
    now: Timestamp,
) -> Result<PositionTaskStep, PositionError> {
    let claimed = PreviewRecord::new(
        fx.digest,
        fx.payload.clone(),
        fx.nonce.clone(),
        fx.issued_at,
        fx.expires_at,
        Revision::INITIAL.next(),
        PreviewState::Claimed { claimed_at: now },
    )
    .unwrap();
    task.claim_result(now, PositionTaskResult::Completed(claimed))
}

fn claim_denied(
    task: &mut PositionTask,
    now: Timestamp,
    error: PositionError,
) -> Result<PositionTaskStep, PositionError> {
    task.claim_result(now, PositionTaskResult::Failed(PositionFailure::new(error)))
}

fn mutate_plan<F: FnOnce(&mut Value)>(base: &PositionPlan, mutate: F) -> PositionPlan {
    let mut value = serde_json::to_value(base).unwrap();
    mutate(&mut value);
    serde_json::from_value(value).unwrap()
}

fn repay_planned(plan: &PositionPlan, usage: PositionPlanUsage) -> PlannedPosition {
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
        _ => panic!("repay_planned requires a repay plan"),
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
    PlannedPosition::with_repay_facts(plan.clone(), usage, facts)
}

fn preview_for(plan: &PositionPlan, fx: &Fixture) -> PositionPreview {
    PositionPreview::build(plan, &fx.nonce, fx.issued_at, fx.expires_at).unwrap()
}

// ---------------------------------------------------------------------------
// Canonical v2 digest fixed vector + per-field mutations
// ---------------------------------------------------------------------------

#[test]
fn canonical_v2_digest_matches_independent_fixed_vector() {
    let fx = fixture();
    let preview = preview_for(&fx.plan, &fx);
    assert_eq!(preview.canonical_payload(), fx.payload.as_slice());
    assert_eq!(preview.digest(), fx.digest);
    assert_eq!(preview.nonce(), fx.nonce);
    assert_eq!(preview.issued_at(), fx.issued_at);
    assert_eq!(preview.expires_at(), fx.expires_at);
    assert_eq!(
        Sha256::digest(preview.canonical_payload()).as_slice(),
        preview.digest().bytes().as_slice()
    );
    // The payload starts with the fixed domain field prefix encoding.
    let domain_name = b"domain";
    assert_eq!(
        &preview.canonical_payload()[..4],
        &(domain_name.len() as u32).to_be_bytes()
    );
    assert_eq!(
        &preview.canonical_payload()[4..4 + domain_name.len()],
        domain_name
    );
    // The domain field value and lowercase 64-hex digest format are frozen;
    // digest parsing accepts either hex case via the shared digest shape.
    let domain_len =
        u64::from_be_bytes(preview.canonical_payload()[10..18].try_into().unwrap()) as usize;
    assert_eq!(
        &preview.canonical_payload()[18..18 + domain_len],
        DOMAIN.as_bytes()
    );
    let digest_hex = preview.digest().to_hex();
    assert_eq!(digest_hex.len(), 64);
    assert_eq!(digest_hex, digest_hex.to_ascii_lowercase());
    assert_eq!(
        ConfirmationDigest::parse_hex(&digest_hex.to_ascii_uppercase()).unwrap(),
        preview.digest()
    );
    // Two independent constructions of the same plan agree.
    assert_eq!(preview_for(&repay_plan(), &fx).digest(), fx.digest);
}

#[test]
fn every_canonical_field_mutation_changes_the_digest() {
    let fx = fixture();
    let base = preview_for(&fx.plan, &fx).digest();
    let other_addr = WalletAddress::from_bytes([8u8; 32]).to_string();

    let mutations: Vec<(&str, PositionPlan)> = vec![
        (
            "policy fee bound",
            mutate_plan(&fx.plan, |v| {
                v["policy"]["feeBound"]["max_lamports"] = Value::from(4_999);
            }),
        ),
        (
            "policy rent bound",
            mutate_plan(&fx.plan, |v| {
                v["policy"]["rentBound"]["max_lamports"] = Value::from(9_999_999);
            }),
        ),
        (
            "scope config id",
            mutate_plan(&fx.plan, |v| {
                v["scope"]["config_id"] = Value::from("config-other");
            }),
        ),
        (
            "wallet/payer/signer",
            mutate_plan(&fx.plan, |v| {
                v["wallet"] = Value::from(other_addr.clone());
                v["payer"] = Value::from(other_addr.clone());
                v["signer"] = Value::from(other_addr.clone());
            }),
        ),
        (
            "market",
            mutate_plan(&fx.plan, |v| {
                v["market"] = Value::from(addr(0x21).as_str().to_string());
            }),
        ),
        (
            "obligation",
            mutate_plan(&fx.plan, |v| {
                v["obligation"] = Value::from(addr(0x22).as_str().to_string());
                v["obligationResolution"]["use_existing"]["address"] =
                    Value::from(addr(0x22).as_str().to_string());
            }),
        ),
        (
            "reserve",
            mutate_plan(&fx.plan, |v| {
                v["reserve"] = Value::from(addr(0x23).as_str().to_string());
            }),
        ),
        (
            "liquidity mint",
            mutate_plan(&fx.plan, |v| {
                v["liquidityMint"] = Value::from(addr(0x24).as_str().to_string());
            }),
        ),
        (
            "action amount",
            mutate_plan(&fx.plan, |v| {
                v["action"]["repay"] = Value::from("41");
                v["quote"]["repay"]["requestedCap"] = Value::from(41);
            }),
        ),
        (
            "instructions kind",
            mutate_plan(&fx.plan, |v| {
                v["instructions"][1]["kind"] = Value::from("refresh_obligation");
            }),
        ),
        (
            "instructions program",
            mutate_plan(&fx.plan, |v| {
                v["instructions"][1]["program_id"] = Value::from(addr(0x25).as_str().to_string());
            }),
        ),
        (
            "instructions data",
            mutate_plan(&fx.plan, |v| {
                v["instructions"][1]["data"]
                    .as_array_mut()
                    .unwrap()
                    .push(Value::from(9));
            }),
        ),
        (
            "instructions account address",
            mutate_plan(&fx.plan, |v| {
                v["instructions"][1]["accounts"][0]["address"] =
                    Value::from(addr(0x26).as_str().to_string());
            }),
        ),
        (
            "instructions account signer flag",
            mutate_plan(&fx.plan, |v| {
                v["instructions"][1]["accounts"][0]["is_signer"] = Value::from(true);
            }),
        ),
        (
            "instructions account writable flag",
            mutate_plan(&fx.plan, |v| {
                v["instructions"][1]["accounts"][1]["is_writable"] = Value::from(true);
            }),
        ),
        (
            "instructions order",
            mutate_plan(&fx.plan, |v| {
                v["instructions"].as_array_mut().unwrap().swap(1, 2);
            }),
        ),
        (
            "instructions count",
            mutate_plan(&fx.plan, |v| {
                v["instructions"].as_array_mut().unwrap().remove(1);
            }),
        ),
        (
            "compute unit limit",
            mutate_plan(&fx.plan, |v| {
                v["computeUnitLimit"] = Value::from(400_001);
            }),
        ),
        (
            "rent lamports",
            mutate_plan(&fx.plan, |v| {
                v["rent"][0]["lamports"] = Value::from(2_000_001);
                v["totalRentLamports"] = Value::from(2_000_001);
                v["quote"]["repay"]["fees"]["rentLamports"] = Value::from(2_000_001);
            }),
        ),
        (
            "rent bytes",
            mutate_plan(&fx.plan, |v| {
                v["rent"][0]["bytes"] = Value::from(3_345);
            }),
        ),
        (
            "rent count",
            mutate_plan(&fx.plan, |v| {
                v["rent"].as_array_mut().unwrap().push(serde_json::json!({
                    "lamports": 1,
                    "bytes": 100,
                    "slot": 42
                }));
                v["totalRentLamports"] = Value::from(2_000_001);
                v["quote"]["repay"]["fees"]["rentLamports"] = Value::from(2_000_001);
            }),
        ),
        (
            "quote bounds min",
            mutate_plan(&fx.plan, |v| {
                v["quote"]["repay"]["bounds"]["min_liquidity"] = Value::from(39);
            }),
        ),
        (
            "quote bounds max",
            mutate_plan(&fx.plan, |v| {
                v["quote"]["repay"]["bounds"]["max_liquidity"] = Value::from(41);
            }),
        ),
        (
            "quote before collateral",
            mutate_plan(&fx.plan, |v| {
                v["quote"]["repay"]["before"]["collateral"] = Value::from(199);
            }),
        ),
        (
            "quote before debt",
            mutate_plan(&fx.plan, |v| {
                v["quote"]["repay"]["before"]["debt"] = Value::from("101");
            }),
        ),
        (
            "quote before wallet liquidity",
            mutate_plan(&fx.plan, |v| {
                v["quote"]["repay"]["before"]["walletLiquidity"] = Value::from(1001);
            }),
        ),
        (
            "quote before wallet liquidity absent",
            mutate_plan(&fx.plan, |v| {
                v["quote"]["repay"]["before"]["walletLiquidity"] = Value::Null;
            }),
        ),
        (
            "quote after collateral",
            mutate_plan(&fx.plan, |v| {
                v["quote"]["repay"]["after"]["collateral"] = Value::from(197);
            }),
        ),
        (
            "quote after debt",
            mutate_plan(&fx.plan, |v| {
                v["quote"]["repay"]["after"]["debt"] = Value::from("61");
            }),
        ),
        (
            "quote after wallet liquidity",
            mutate_plan(&fx.plan, |v| {
                v["quote"]["repay"]["after"]["walletLiquidity"] = Value::from(959);
            }),
        ),
        (
            "quote network fee",
            mutate_plan(&fx.plan, |v| {
                v["quote"]["repay"]["fees"]["networkFeeLamports"] = Value::from(4_999);
            }),
        ),
        (
            "quote network fee absent",
            mutate_plan(&fx.plan, |v| {
                v["quote"]["repay"]["fees"]["networkFeeLamports"] = Value::Null;
            }),
        ),
        (
            "quote repayment penalty",
            mutate_plan(&fx.plan, |v| {
                v["quote"]["repay"]["penaltyLiquidity"] = Value::from(1);
                v["quote"]["repay"]["fees"]["repaymentPenaltyLiquidity"] = Value::from(1);
            }),
        ),
        (
            "quote repay requested cap",
            mutate_plan(&fx.plan, |v| {
                v["quote"]["repay"]["requestedCap"] = Value::from(41);
            }),
        ),
        (
            "quote repay settled debt",
            mutate_plan(&fx.plan, |v| {
                v["quote"]["repay"]["settledDebt"] = Value::from("39");
            }),
        ),
        (
            "quote repay actual debit",
            mutate_plan(&fx.plan, |v| {
                v["quote"]["repay"]["actualDebit"] = Value::from(39);
            }),
        ),
        (
            "risk before total deposit value",
            mutate_plan(&fx.plan, |v| {
                v["risk"]["before"]["totalDepositValue"] = Value::from("201");
            }),
        ),
        (
            "risk before unweighted debt",
            mutate_plan(&fx.plan, |v| {
                v["risk"]["before"]["unweightedDebt"] = Value::from("51");
            }),
        ),
        (
            "risk before weighted debt",
            mutate_plan(&fx.plan, |v| {
                v["risk"]["before"]["weightedDebt"] = Value::from("51");
            }),
        ),
        (
            "risk before allowed borrow value",
            mutate_plan(&fx.plan, |v| {
                v["risk"]["before"]["allowedBorrowValue"] = Value::from("151");
            }),
        ),
        (
            "risk before liquidation threshold",
            mutate_plan(&fx.plan, |v| {
                v["risk"]["before"]["liquidationThreshold"] = Value::from("161");
            }),
        ),
        (
            "risk before borrowable value",
            mutate_plan(&fx.plan, |v| {
                v["risk"]["before"]["borrowableValue"] = Value::from("101");
            }),
        ),
        (
            "risk before ltv",
            mutate_plan(&fx.plan, |v| {
                v["risk"]["before"]["ltv"] = Value::from("0.26");
                v["risk"]["before"]["rawLtv"] = Value::from("0.25");
                v["risk"]["before"]["ltvReason"] = Value::Null;
            }),
        ),
        (
            "risk before raw ltv",
            mutate_plan(&fx.plan, |v| {
                v["risk"]["before"]["rawLtv"] = Value::from("0.26");
            }),
        ),
        (
            "risk before ltv absent reason",
            mutate_plan(&fx.plan, |v| {
                v["risk"]["before"]["ltv"] = Value::Null;
                v["risk"]["before"]["rawLtv"] = Value::Null;
                v["risk"]["before"]["ltvReason"] = Value::from("no_debt");
            }),
        ),
        (
            "risk before health",
            mutate_plan(&fx.plan, |v| {
                v["risk"]["before"]["health"] = Value::from("3.3");
            }),
        ),
        (
            "risk before health absent reason",
            mutate_plan(&fx.plan, |v| {
                v["risk"]["before"]["health"] = Value::Null;
                v["risk"]["before"]["healthReason"] = Value::from("no_debt");
            }),
        ),
        (
            "risk after total deposit value",
            mutate_plan(&fx.plan, |v| {
                v["risk"]["after"]["totalDepositValue"] = Value::from("202");
            }),
        ),
        (
            "risk after unweighted debt",
            mutate_plan(&fx.plan, |v| {
                v["risk"]["after"]["unweightedDebt"] = Value::from("49");
            }),
        ),
        (
            "risk after weighted debt",
            mutate_plan(&fx.plan, |v| {
                v["risk"]["after"]["weightedDebt"] = Value::from("49");
            }),
        ),
        (
            "risk after allowed borrow value",
            mutate_plan(&fx.plan, |v| {
                v["risk"]["after"]["allowedBorrowValue"] = Value::from("149");
            }),
        ),
        (
            "risk after liquidation threshold",
            mutate_plan(&fx.plan, |v| {
                v["risk"]["after"]["liquidationThreshold"] = Value::from("159");
            }),
        ),
        (
            "risk after borrowable value",
            mutate_plan(&fx.plan, |v| {
                v["risk"]["after"]["borrowableValue"] = Value::from("99");
            }),
        ),
        (
            "risk after ltv",
            mutate_plan(&fx.plan, |v| {
                v["risk"]["after"]["ltv"] = Value::from("0.24");
                v["risk"]["after"]["rawLtv"] = Value::from("0.25");
            }),
        ),
        (
            "risk after raw ltv",
            mutate_plan(&fx.plan, |v| {
                v["risk"]["after"]["rawLtv"] = Value::from("0.24");
            }),
        ),
        (
            "risk after ltv absent reason",
            mutate_plan(&fx.plan, |v| {
                v["risk"]["after"]["ltv"] = Value::Null;
                v["risk"]["after"]["rawLtv"] = Value::Null;
                v["risk"]["after"]["ltvReason"] = Value::from("no_debt");
            }),
        ),
        (
            "risk after health",
            mutate_plan(&fx.plan, |v| {
                v["risk"]["after"]["health"] = Value::from("3.1");
            }),
        ),
        (
            "risk after health absent reason",
            mutate_plan(&fx.plan, |v| {
                v["risk"]["after"]["health"] = Value::Null;
                v["risk"]["after"]["healthReason"] = Value::from("no_debt");
            }),
        ),
    ];
    for (name, mutated) in mutations {
        let digest = preview_for(&mutated, &fx).digest();
        assert_ne!(
            digest, base,
            "mutation `{name}` did not change the v2 digest"
        );
    }

    // Time window and nonce are bound too.
    let mut changed = PositionPreview::build(&fx.plan, "nonce_01-Abd", fx.issued_at, fx.expires_at)
        .unwrap()
        .digest();
    assert_ne!(changed, base);
    changed = PositionPreview::build(
        &fx.plan,
        &fx.nonce,
        Timestamp::from_millis(fx.issued_at.as_millis() + 1),
        Timestamp::from_millis(fx.expires_at.as_millis() + 1),
    )
    .unwrap()
    .digest();
    assert_ne!(changed, base);

    // The rent source slot is an observation slot, not an authorization field.
    let slot_only = mutate_plan(&fx.plan, |v| {
        v["rent"][0]["slot"] = Value::from(43);
    });
    assert_eq!(preview_for(&slot_only, &fx).digest(), base);

    // Other action variants and fee splits are bound.
    let deposit = deposit_plan(false, false);
    let deposit_digest = preview_for(&deposit, &fx).digest();
    let created = deposit_plan(true, true);
    let created_digest = preview_for(&created, &fx).digest();
    assert_ne!(created_digest, deposit_digest);
    let created_no_meta = deposit_plan(true, false);
    assert_ne!(preview_for(&created_no_meta, &fx).digest(), created_digest);
    let deposit_mut = mutate_plan(&deposit, |v| {
        v["quote"]["deposit"]["mintedCollateral"] = Value::from(199);
    });
    assert_ne!(preview_for(&deposit_mut, &fx).digest(), deposit_digest);
    let deposit_amount = mutate_plan(&deposit, |v| {
        v["quote"]["deposit"]["actualLiquidity"] = Value::from(98);
    });
    assert_ne!(preview_for(&deposit_amount, &fx).digest(), deposit_digest);
    let deposit_requested = mutate_plan(&deposit, |v| {
        v["quote"]["deposit"]["requestedLiquidity"] = Value::from(101);
    });
    assert_ne!(
        preview_for(&deposit_requested, &fx).digest(),
        deposit_digest
    );
    let created_pda = mutate_plan(&created, |v| {
        let pda = addr(0x27).as_str().to_string();
        v["obligation"] = Value::from(pda.clone());
        v["obligationResolution"]["create_new"]["pda"] = Value::from(pda);
    });
    assert_ne!(preview_for(&created_pda, &fx).digest(), created_digest);
    let deposit_decimals = mutate_plan(&deposit, |v| {
        v["quote"]["deposit"]["liquidityDecimals"] = Value::from(9);
    });
    assert_ne!(preview_for(&deposit_decimals, &fx).digest(), deposit_digest);

    let withdraw = withdraw_plan(false);
    let withdraw_digest = preview_for(&withdraw, &fx).digest();
    let withdraw_all = withdraw_plan(true);
    assert_ne!(preview_for(&withdraw_all, &fx).digest(), withdraw_digest);
    let withdraw_closes = mutate_plan(&withdraw, |v| {
        v["quote"]["withdraw"]["closesObligation"] = Value::from(true);
    });
    assert_ne!(preview_for(&withdraw_closes, &fx).digest(), withdraw_digest);
    let withdraw_liquidity = mutate_plan(&withdraw, |v| {
        v["quote"]["withdraw"]["expectedLiquidity"] = Value::from(91);
    });
    assert_ne!(
        preview_for(&withdraw_liquidity, &fx).digest(),
        withdraw_digest
    );
    let withdraw_collateral = mutate_plan(&withdraw, |v| {
        v["quote"]["withdraw"]["requested"]["collateral"] = Value::from("51");
        v["quote"]["withdraw"]["actualCollateral"] = Value::from(51);
    });
    assert_ne!(
        preview_for(&withdraw_collateral, &fx).digest(),
        withdraw_digest
    );
    let withdraw_decimals = mutate_plan(&withdraw, |v| {
        v["quote"]["withdraw"]["collateralDecimals"] = Value::from(9);
    });
    assert_ne!(
        preview_for(&withdraw_decimals, &fx).digest(),
        withdraw_digest
    );

    let borrow = borrow_plan();
    let borrow_digest = preview_for(&borrow, &fx).digest();
    let borrow_gross = mutate_plan(&borrow, |v| {
        v["quote"]["borrow"]["grossLiquidity"] = Value::from(104);
        v["quote"]["borrow"]["fees"]["originationFeeLiquidity"] = Value::from(4);
        v["quote"]["borrow"]["fees"]["protocolFeeLiquidity"] = Value::from(4);
        v["quote"]["borrow"]["fees"]["referralFeeLiquidity"] = Value::from(0);
    });
    assert_ne!(preview_for(&borrow_gross, &fx).digest(), borrow_digest);
    let borrow_net = mutate_plan(&borrow, |v| {
        v["quote"]["borrow"]["requestedNetLiquidity"] = Value::from(101);
        v["quote"]["borrow"]["grossLiquidity"] = Value::from(104);
    });
    assert_ne!(preview_for(&borrow_net, &fx).digest(), borrow_digest);
    let borrow_fee = mutate_plan(&borrow, |v| {
        v["quote"]["borrow"]["fees"]["protocolFeeLiquidity"] = Value::from(1);
        v["quote"]["borrow"]["fees"]["referralFeeLiquidity"] = Value::from(2);
    });
    assert_ne!(preview_for(&borrow_fee, &fx).digest(), borrow_digest);
    let borrow_origination = mutate_plan(&borrow, |v| {
        v["quote"]["borrow"]["fees"]["originationFeeLiquidity"] = Value::from(4);
        v["quote"]["borrow"]["fees"]["protocolFeeLiquidity"] = Value::from(3);
        v["quote"]["borrow"]["fees"]["referralFeeLiquidity"] = Value::from(1);
        v["quote"]["borrow"]["grossLiquidity"] = Value::from(104);
    });
    assert_ne!(
        preview_for(&borrow_origination, &fx).digest(),
        borrow_digest
    );

    let mut with_ata = deposit_plan(false, false);
    let mut value = serde_json::to_value(&with_ata).unwrap();
    value["instructions"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "kind": "create_associated_token_account",
            "program_id": KLEND,
            "accounts": [],
            "data": []
        }));
    value["requiresAtaCreation"] = Value::from(true);
    with_ata = serde_json::from_value(value).unwrap();
    assert_ne!(
        preview_for(&with_ata, &fx).digest(),
        preview_for(&deposit_plan(false, false), &fx).digest()
    );
}

// ---------------------------------------------------------------------------
// TTL and policy limit boundaries
// ---------------------------------------------------------------------------

#[test]
fn ttl_299999_valid_and_300000_or_backwards_rejected() {
    let fx = fixture();
    let mode = PositionMode::Execute(fx.digest);
    let request = request_for(&fx.plan, mode);
    let record = record_for(&fx);

    // 299999 ms after issue is still valid.
    let mut task = PositionTask::new(
        request.clone(),
        PositionExecutionAuthority::ExplicitlyAuthorized,
    )
    .unwrap();
    assert_eq!(
        task.start().unwrap(),
        PositionTaskStep::NextTask(PositionTaskRequirement::LoadOriginalPreview {
            digest: fx.digest
        })
    );
    assert_eq!(
        task.load_original(record.clone(), fx.valid_now).unwrap(),
        PositionTaskStep::NextTask(PositionTaskRequirement::PlanPosition)
    );

    // Exactly 300000 ms is expired, and any later instant is expired too.
    for expired_now in [
        fx.expired_now,
        Timestamp::from_millis(fx.expired_now.as_millis() + 1),
        Timestamp::from_millis(fx.expired_now.as_millis() + 1_000),
    ] {
        let mut expired = PositionTask::new(
            request.clone(),
            PositionExecutionAuthority::ExplicitlyAuthorized,
        )
        .unwrap();
        expired.start().unwrap();
        let step = expired.load_original(record.clone(), expired_now).unwrap();
        match step {
            PositionTaskStep::Terminal(report) => {
                assert_eq!(report.status(), PositionStatus::NeedsPreview);
                assert_eq!(
                    report.error(),
                    Some(PositionError::Write {
                        code: WriteErrorCode::ConfirmationExpired
                    })
                );
                assert_eq!(report.submitted(), Some(false));
                assert_eq!(report.signature(), None);
                assert_eq!(report.confirmation_digest(), None);
            }
            other => panic!("expected terminal expiry, got {other:?}"),
        }
        // Expired confirmation has zero later signature or broadcast effect.
        no_effect_after_terminal(&mut expired, &fx.plan, &fx);
    }

    // A backwards clock is rejected before replanning.
    let mut regressed =
        PositionTask::new(request, PositionExecutionAuthority::ExplicitlyAuthorized).unwrap();
    regressed.start().unwrap();
    let step = regressed.load_original(record, fx.regressed_now).unwrap();
    match step {
        PositionTaskStep::Terminal(report) => {
            assert_eq!(report.status(), PositionStatus::NeedsPreview);
            assert_eq!(
                report.error(),
                Some(PositionError::Write {
                    code: WriteErrorCode::ConfirmationExpired
                })
            );
            assert_eq!(report.submitted(), Some(false));
            assert_eq!(report.signature(), None);
            assert_eq!(report.confirmation_digest(), None);
        }
        other => panic!("expected terminal regression, got {other:?}"),
    }
    no_effect_after_terminal(&mut regressed, &fx.plan, &fx);
}

#[test]
fn limits_accept_equality_and_reject_one_unit_over() {
    let policy = policy();
    assert_eq!(
        PositionTask::check_limits(policy, MAX_NETWORK_FEE_LAMPORTS, MAX_RENT_LAMPORTS),
        Ok(())
    );
    assert_eq!(
        PositionTask::check_limits(
            policy,
            MAX_NETWORK_FEE_LAMPORTS + 1,
            MAX_RENT_LAMPORTS
        ),
        Err(PositionError::FeeExceeded)
    );
    assert_eq!(
        PositionTask::check_limits(
            policy,
            MAX_NETWORK_FEE_LAMPORTS,
            MAX_RENT_LAMPORTS + 1
        ),
        Err(PositionError::Write {
            code: WriteErrorCode::BoundsExceeded
        })
    );

    // A plan whose quoted network fee equals the bound is accepted; one over
    // is refused with FeeExceeded.
    let fx = fixture();
    let equal = mutate_plan(&fx.plan, |v| {
        v["quote"]["repay"]["fees"]["networkFeeLamports"] = Value::from(5_000);
    });
    let mut task = PositionTask::new(
        request_for(&equal, PositionMode::Simulate),
        PositionExecutionAuthority::Disabled,
    )
    .unwrap();
    task.start().unwrap();
    assert_eq!(
        task.plan_planned(repay_planned(&equal, PositionPlanUsage::ExecuteAllowed))
            .unwrap(),
        PositionTaskStep::NextTask(PositionTaskRequirement::CompilePositionPlan)
    );

    let over = mutate_plan(&fx.plan, |v| {
        v["quote"]["repay"]["fees"]["networkFeeLamports"] = Value::from(5_001);
    });
    let mut task = PositionTask::new(
        request_for(&over, PositionMode::Simulate),
        PositionExecutionAuthority::Disabled,
    )
    .unwrap();
    task.start().unwrap();
    match task
        .plan_planned(repay_planned(&over, PositionPlanUsage::ExecuteAllowed))
        .unwrap()
    {
        PositionTaskStep::Terminal(report) => {
            assert_eq!(report.status(), PositionStatus::Refused);
            assert_eq!(report.error(), Some(PositionError::FeeExceeded));
            assert_eq!(report.submitted(), Some(false));
            assert_eq!(report.signature(), None);
        }
        other => panic!("expected fee refusal, got {other:?}"),
    }

    // Rent equal to the bound constructs; one over fails the frozen plan
    // constructor and is also refused by measured check_limits.
    let rent_equal = PositionPlan::new(
        fx.plan.scope().clone(),
        wallet(),
        wallet(),
        wallet(),
        addr(1),
        Some(addr(2)),
        addr(3),
        mint(),
        PositionAction::repay(40).unwrap(),
        ObligationResolution::use_existing(addr(2)).unwrap(),
        fx.plan.instructions().to_vec(),
        400_000,
        vec![RentEstimate::new(MAX_RENT_LAMPORTS, 3_344, Slot(42)).unwrap()],
        false,
        PositionQuote::Repay(
            PositionRepayQuote::new(
                40,
                ExactDecimal::parse("40").unwrap(),
                40,
                0,
                QuoteBounds::new(40, 40).unwrap(),
                target(198, "100", Some(1_000)),
                target(198, "60", Some(960)),
                PositionFeeBreakdown::new(Some(5_000), MAX_RENT_LAMPORTS, 0, 0, 0, 0).unwrap(),
            )
            .unwrap(),
        ),
        risk(),
        PositionPolicy::new(
            FeeBound::new(5_000).unwrap(),
            RentBound::new(MAX_RENT_LAMPORTS).unwrap(),
        )
        .unwrap(),
    )
    .unwrap();
    let mut task = PositionTask::new(
        request_for(&rent_equal, PositionMode::Simulate),
        PositionExecutionAuthority::Disabled,
    )
    .unwrap();
    task.start().unwrap();
    assert_eq!(
        task.plan_planned(repay_planned(
            &rent_equal,
            PositionPlanUsage::ExecuteAllowed
        ))
        .unwrap(),
        PositionTaskStep::NextTask(PositionTaskRequirement::CompilePositionPlan)
    );
    let too_much_rent = PositionPlan::new(
        fx.plan.scope().clone(),
        wallet(),
        wallet(),
        wallet(),
        addr(1),
        Some(addr(2)),
        addr(3),
        mint(),
        PositionAction::repay(40).unwrap(),
        ObligationResolution::use_existing(addr(2)).unwrap(),
        fx.plan.instructions().to_vec(),
        400_000,
        vec![RentEstimate::new(MAX_RENT_LAMPORTS + 1, 3_344, Slot(42)).unwrap()],
        false,
        PositionQuote::Repay(
            PositionRepayQuote::new(
                40,
                ExactDecimal::parse("40").unwrap(),
                40,
                0,
                QuoteBounds::new(40, 40).unwrap(),
                target(198, "100", Some(1_000)),
                target(198, "60", Some(960)),
                PositionFeeBreakdown::new(Some(5_000), MAX_RENT_LAMPORTS + 1, 0, 0, 0, 0).unwrap(),
            )
            .unwrap(),
        ),
        risk(),
        PositionPolicy::new(
            FeeBound::new(5_000).unwrap(),
            RentBound::new(MAX_RENT_LAMPORTS).unwrap(),
        )
        .unwrap(),
    );
    assert!(too_much_rent.is_err());
}

// ---------------------------------------------------------------------------
// Machine full grid, bounded reachable paths and failures not ignored
// ---------------------------------------------------------------------------

fn assert_machine_shape(spec: &uniclaviger_kernel::MachineSpec) {
    assert_eq!(validate_machine(spec), Ok(()), "{} invalid", spec.name);
    assert!(
        spec.open.is_empty(),
        "{} must declare every cell",
        spec.name
    );
    for state in spec.states {
        if spec.terminal.contains(state) {
            continue;
        }
        for event in spec.events {
            assert!(
                spec.transitions
                    .iter()
                    .any(|transition| transition.from == *state && transition.event == *event),
                "{} missing cell ({state}, {event})",
                spec.name
            );
        }
    }
    for transition in spec.transitions {
        assert!(
            !spec.terminal.contains(&transition.from),
            "{} terminal {} has outgoing edge",
            spec.name,
            transition.from
        );
    }
}

fn bounded_walk<S, E, F>(events: &[E], initial: S, depth: usize, step: &F) -> usize
where
    S: Copy,
    E: Copy,
    F: Fn(S, E) -> Option<S>,
{
    if depth == 0 {
        return 1;
    }
    let mut count = 0;
    for event in events {
        let next = step(initial, *event).unwrap_or(initial);
        count += bounded_walk(events, next, depth - 1, step);
    }
    count
}

#[test]
fn every_machine_has_full_cells_and_bounded_reachable_paths() {
    for spec in [
        &assess_plan_flow::SPEC,
        &position_confirmation_flow::SPEC,
        &position_execution_flow::SPEC,
    ] {
        assert_machine_shape(spec);
    }

    // AssessPlan: every cell and bounded sequences; terminal states have no
    // outgoing event.
    assert_eq!(
        bounded_walk(
            assess_plan_flow::Event::ALL,
            assess_plan_flow::State::Requested,
            3,
            &|state, event| state.step(event),
        ),
        assess_plan_flow::Event::ALL.len().pow(3)
    );
    for terminal in [
        assess_plan_flow::State::ExecutionEligible,
        assess_plan_flow::State::SimulationOnly,
        assess_plan_flow::State::InputRejected,
    ] {
        for event in assess_plan_flow::Event::ALL {
            assert_eq!(terminal.step(*event), None);
        }
    }

    // Confirmation: every cell and bounded sequences.
    assert_eq!(
        bounded_walk(
            position_confirmation_flow::Event::ALL,
            position_confirmation_flow::State::Draft,
            3,
            &|state, event| state.step(event),
        ),
        position_confirmation_flow::Event::ALL.len().pow(3)
    );
    for terminal in [
        position_confirmation_flow::State::Simulated,
        position_confirmation_flow::State::Confirmed,
        position_confirmation_flow::State::Refused,
        position_confirmation_flow::State::NeedsPreview,
        position_confirmation_flow::State::SimulationFailed,
    ] {
        for event in position_confirmation_flow::Event::ALL {
            assert_eq!(terminal.step(*event), None);
        }
    }
    // Simulate machine events contain no sign/send/status vocabulary.
    for event in position_confirmation_flow::Event::ALL {
        let name = event.name().to_ascii_lowercase();
        for forbidden in ["sign", "submit", "broadcast", "status", "resend"] {
            assert!(
                !name.contains(forbidden),
                "confirmation machine leaks effect event {name}"
            );
        }
    }

    // Execution: every cell and bounded sequences.
    assert_eq!(
        bounded_walk(
            position_execution_flow::Event::ALL,
            position_execution_flow::State::Execute,
            3,
            &|state, event| state.step(event),
        ),
        position_execution_flow::Event::ALL.len().pow(3)
    );
    for terminal in [
        position_execution_flow::State::Confirmed,
        position_execution_flow::State::Failed,
        position_execution_flow::State::Rejected,
        position_execution_flow::State::Unknown,
        position_execution_flow::State::NeedsPreview,
        position_execution_flow::State::SimulationFailed,
        position_execution_flow::State::Refused,
    ] {
        for event in position_execution_flow::Event::ALL {
            assert_eq!(terminal.step(*event), None);
        }
    }

    // Execution admission and one-time claim are answered by the machine:
    // denial refuses without entering LoadOriginal, and only the
    // IdentityVerified state may acquire the single claim.
    assert_eq!(
        position_execution_flow::State::Execute
            .step(position_execution_flow::Event::AdmissionDenied),
        Some(position_execution_flow::State::Refused)
    );
    assert_eq!(
        position_execution_flow::State::ReadyToSign
            .step(position_execution_flow::Event::ClaimAcquired),
        None
    );
    assert_eq!(
        position_execution_flow::State::IdentityVerified
            .step(position_execution_flow::Event::ClaimAcquired),
        Some(position_execution_flow::State::Claimed)
    );
    assert_eq!(
        position_execution_flow::State::IdentityVerified
            .step(position_execution_flow::Event::BlockhashChangedBeforeSign),
        Some(position_execution_flow::State::Replan)
    );
    assert_eq!(
        position_execution_flow::State::Claimed
            .step(position_execution_flow::Event::BlockhashChangedBeforeSign),
        None
    );

    // Every state is reachable from the initial state (bounded BFS).
    let mut reached = vec![position_execution_flow::State::Execute];
    loop {
        let before = reached.len();
        for state in reached.clone() {
            for event in position_execution_flow::Event::ALL {
                if let Some(next) = state.step(*event) {
                    if !reached.contains(&next) {
                        reached.push(next);
                    }
                }
            }
        }
        if reached.len() == before {
            break;
        }
    }
    assert_eq!(reached.len(), position_execution_flow::State::ALL.len());
}

#[test]
fn advance_failures_are_reported_and_never_ignored() {
    use position_execution_flow::{Event, State};
    let fx = fixture();
    let sim_request = request_for(&fx.plan, PositionMode::Simulate);

    // Out-of-stage event keeps state and records a contract violation.
    let mut task = PositionTask::new(sim_request.clone(), PositionExecutionAuthority::Disabled)
        .unwrap();
    assert!(task.compiled().is_err());
    assert_eq!(task.confirmation_state(), position_confirmation_flow::State::Draft);
    assert_eq!(task.execution_state(), State::Execute);
    assert_eq!(
        task.last_error(),
        Some(PositionError::Write {
            code: WriteErrorCode::ContractViolation
        })
    );
    assert_eq!(task.contract_errors().len(), 1);

    // Correct path then event after terminal is rejected, not silently ignored.
    assert_eq!(
        task.start().unwrap(),
        PositionTaskStep::NextTask(PositionTaskRequirement::PlanPosition)
    );
    assert_eq!(
        task.confirmation_state(),
        position_confirmation_flow::State::Permitted
    );

    // A denied execute request refuses through the execution admission machine.
    let request = request_for(&fx.plan, PositionMode::Execute(fx.digest));
    let mut denied = PositionTask::new(request, PositionExecutionAuthority::Disabled).unwrap();
    let report = match denied.start().unwrap() {
        PositionTaskStep::Terminal(report) => report,
        other => panic!("expected early refusal, got {other:?}"),
    };
    assert_eq!(report.status(), PositionStatus::Refused);
    assert_eq!(report.error(), Some(PositionError::ExecutionDisabled));
    assert_eq!(denied.execution_state(), State::Refused);
    assert_eq!(denied.last_error(), Some(PositionError::ExecutionDisabled));
    assert_eq!(State::Refused.step(Event::AdmissionDenied), None);
    assert_eq!(State::Refused.step(Event::ClaimAcquired), None);
    assert!(denied.start().is_err());
    assert!(denied.contract_errors().len() >= 1);

    // Simulate is permitted even with disabled execution authorization.
    let mut sim =
        PositionTask::new(sim_request.clone(), PositionExecutionAuthority::Disabled).unwrap();
    assert_eq!(
        sim.start().unwrap(),
        PositionTaskStep::NextTask(PositionTaskRequirement::PlanPosition)
    );
    assert_eq!(
        sim.confirmation_state(),
        position_confirmation_flow::State::Permitted
    );

    // Out-of-order task methods return an error and record a contract error.
    let mut task = PositionTask::new(sim_request, PositionExecutionAuthority::Disabled).unwrap();
    assert!(
        task.plan_planned(repay_planned(&fx.plan, PositionPlanUsage::ExecuteAllowed))
            .is_err()
    );
    assert!(!task.contract_errors().is_empty());
    task.start().unwrap();
    assert!(task.compiled().is_err());
    assert!(!task.contract_errors().is_empty());
}

// ---------------------------------------------------------------------------
// Simulate path isolation and unauthorized execution refusal
// ---------------------------------------------------------------------------

fn run_simulate(
    plan: &PositionPlan,
    fx: &Fixture,
    store_ok: bool,
) -> (Vec<PositionTaskRequirement>, PositionReport) {
    let request = request_for(plan, PositionMode::Simulate);
    let mut task = PositionTask::new(request, PositionExecutionAuthority::Disabled).unwrap();
    let mut requirements = Vec::new();
    match task.start().unwrap() {
        PositionTaskStep::NextTask(requirement) => requirements.push(requirement),
        other => panic!("unexpected {other:?}"),
    }
    match task
        .plan_planned(repay_planned(plan, PositionPlanUsage::ExecuteAllowed))
        .unwrap()
    {
        PositionTaskStep::NextTask(requirement) => requirements.push(requirement),
        other => panic!("unexpected {other:?}"),
    }
    match task.compiled().unwrap() {
        PositionTaskStep::NextTask(requirement) => requirements.push(requirement),
        other => panic!("unexpected {other:?}"),
    }
    let receipt = receipt_for(plan);
    match task
        .simulation_ready(receipt, &fx.nonce, fx.issued_at)
        .unwrap()
    {
        PositionTaskStep::NextTask(requirement) => requirements.push(requirement),
        other => panic!("unexpected {other:?}"),
    }
    let report = if store_ok {
        match task.preview_stored(fx.issued_at).unwrap() {
            PositionTaskStep::Terminal(report) => report,
            other => panic!("unexpected {other:?}"),
        }
    } else {
        match task.preview_unavailable(fx.issued_at).unwrap() {
            PositionTaskStep::Terminal(report) => report,
            other => panic!("unexpected {other:?}"),
        }
    };
    (requirements, report)
}

#[test]
fn simulate_path_never_reaches_signer_or_send_and_stays_isolated() {
    let fx = fixture();
    let (requirements, report) = run_simulate(&fx.plan, &fx, true);
    assert_eq!(requirements.len(), 4);
    assert_eq!(requirements[0], PositionTaskRequirement::PlanPosition);
    assert_eq!(
        requirements[1],
        PositionTaskRequirement::CompilePositionPlan
    );
    assert_eq!(
        requirements[2],
        PositionTaskRequirement::SimulatePositionTransaction
    );
    assert!(matches!(
        &requirements[3],
        PositionTaskRequirement::StorePreview { record } if record.digest() == fx.digest
    ));
    for requirement in &requirements {
        match requirement {
            PositionTaskRequirement::ClaimPreview { .. }
            | PositionTaskRequirement::CheckSignerIdentity
            | PositionTaskRequirement::PrepareSignRequest
            | PositionTaskRequirement::PersistFrozenSignature { .. }
            | PositionTaskRequirement::BroadcastFrozenTransaction
            | PositionTaskRequirement::CheckSignatureStatus { .. }
            | PositionTaskRequirement::ResendFrozenTransaction
            | PositionTaskRequirement::LoadOriginalPreview { .. } => {
                panic!("simulate path emitted signer/send requirement {requirement:?}")
            }
            _ => {}
        }
    }
    assert_eq!(report.status(), PositionStatus::Simulated);
    assert_eq!(report.submitted(), Some(false));
    assert_eq!(report.signature(), None);
    assert_eq!(report.error(), None);
    assert_eq!(report.confirmation_digest(), Some(fx.digest));
    assert_eq!(report.expires_at(), Some(fx.expires_at));
    assert!(report.simulation().is_some());

    // Store failure still reports simulated with PreviewUnavailable warning,
    // no usable digest and a repair next action.
    let (requirements, report) = run_simulate(&fx.plan, &fx, false);
    assert_eq!(requirements.len(), 4);
    assert_eq!(report.status(), PositionStatus::Simulated);
    assert_eq!(report.submitted(), Some(false));
    assert_eq!(report.signature(), None);
    assert_eq!(report.confirmation_digest(), None);
    assert_eq!(report.expires_at(), None);
    assert!(
        report
            .warnings()
            .iter()
            .any(|warning| warning == "PreviewUnavailable")
    );
    assert!(
        report
            .next_action()
            .unwrap_or_default()
            .to_ascii_lowercase()
            .contains("storage")
    );
}

#[test]
fn unauthorized_execute_is_refused_with_zero_signer_or_send() {
    let fx = fixture();
    let request = request_for(&fx.plan, PositionMode::Execute(fx.digest));
    let mut task = PositionTask::new(request, PositionExecutionAuthority::Disabled).unwrap();
    // Policy refusal seals the single early terminal immediately: it never
    // asks for PlanPosition, so no chain read is possible and no mint is
    // fabricated.
    let report = match task.start().unwrap() {
        PositionTaskStep::Terminal(report) => report,
        other => panic!("expected early refusal, got {other:?}"),
    };
    assert_eq!(report.status(), PositionStatus::Refused);
    assert_eq!(report.error(), Some(PositionError::ExecutionDisabled));
    assert_eq!(report.submitted(), Some(false));
    assert_eq!(report.signature(), None);
    assert_eq!(report.mint_opt(), None);
    assert_eq!(report.variant(), PositionReportVariant::EarlyRefusal);
    assert_eq!(report.confirmation_digest(), None);
    assert_eq!(report.expires_at(), None);
    // Any further effect call is rejected as a contract violation and cannot
    // replace the first terminal.
    assert!(
        task.plan_planned(repay_planned(&fx.plan, PositionPlanUsage::ExecuteAllowed))
            .is_err()
    );
    assert!(task.load_original(record_for(&fx), fx.issued_at).is_err());
    assert!(!task.contract_errors().is_empty());
}

// ---------------------------------------------------------------------------
// Execute path, pre-sign hash change and post-sign no re-sign
// ---------------------------------------------------------------------------

fn authorized_execute_to_ready(fx: &Fixture) -> (PositionTask, SimulationReceipt, PreviewRecord) {
    let plan = fx.plan.clone();
    let request = request_for(&plan, PositionMode::Execute(fx.digest));
    let mut task =
        PositionTask::new(request, PositionExecutionAuthority::ExplicitlyAuthorized).unwrap();
    let record = record_for(fx);
    assert_eq!(
        task.start().unwrap(),
        PositionTaskStep::NextTask(PositionTaskRequirement::LoadOriginalPreview {
            digest: fx.digest
        })
    );
    assert_eq!(
        task.load_original(record.clone(), fx.valid_now).unwrap(),
        PositionTaskStep::NextTask(PositionTaskRequirement::PlanPosition)
    );
    assert_eq!(
        task.plan_planned(repay_planned(&plan, PositionPlanUsage::ExecuteAllowed))
            .unwrap(),
        PositionTaskStep::NextTask(PositionTaskRequirement::CompilePositionPlan)
    );
    assert_eq!(
        task.compiled().unwrap(),
        PositionTaskStep::NextTask(PositionTaskRequirement::SimulatePositionTransaction)
    );
    let receipt = receipt_for(&plan);
    assert_eq!(
        task.resimulation_ready(receipt.clone(), fx.valid_now)
            .unwrap(),
        PositionTaskStep::NextTask(PositionTaskRequirement::CheckSignerIdentity)
    );
    (task, receipt, record)
}

fn signer_key(plan: &PositionPlan) -> SignerPublicKey {
    SignerPublicKey::from_bytes(plan.signer().bytes())
}

#[test]
fn execute_path_requires_identity_claim_and_signs_once() {
    let fx = fixture();
    let (mut task, _receipt, _record) = authorized_execute_to_ready(&fx);
    let signer = signer_key(&fx.plan);
    let wrong = SignerPublicKey::from_bytes([0x44; 32]);

    // Identity mismatch is rejected before claim/sign.
    let mut mismatch = task.clone();
    match mismatch
        .signer_identity(fx.valid_now, wrong.clone())
        .unwrap()
    {
        PositionTaskStep::Terminal(report) => {
            assert_eq!(report.status(), PositionStatus::Rejected);
            assert_eq!(
                report.error(),
                Some(PositionError::Write {
                    code: WriteErrorCode::SignerIdentityMismatch
                })
            );
            assert_eq!(report.signature(), None);
        }
        other => panic!("unexpected {other:?}"),
    }

    assert_eq!(
        task.signer_identity(fx.valid_now, signer.clone()).unwrap(),
        PositionTaskStep::NextTask(PositionTaskRequirement::ClaimPreview {
            digest: fx.digest,
            expected_revision: Revision::INITIAL,
        })
    );
    // Claim requires identity check and an unexpired clock.
    let mut expired_claim = task.clone();
    match claim_task(&mut expired_claim, &fx, fx.expired_now).unwrap() {
        PositionTaskStep::Terminal(report) => {
            assert_eq!(report.status(), PositionStatus::NeedsPreview);
            assert_eq!(report.signature(), None);
        }
        other => panic!("unexpected {other:?}"),
    }
    let mut lost_claim = task.clone();
    match claim_denied(&mut lost_claim, fx.valid_now, PositionError::PreviewConsumed).unwrap() {
        PositionTaskStep::Terminal(report) => {
            assert_eq!(report.status(), PositionStatus::NeedsPreview);
            assert_eq!(report.error(), Some(PositionError::PreviewConsumed));
        }
        other => panic!("unexpected {other:?}"),
    }
    // A returned record that is not a fresh one-time Claimed record cannot
    // satisfy the machine's single claim transition.
    let mut bad_claim_record = task.clone();
    let not_claimed = record_for(&fx);
    match bad_claim_record
        .claim_result(
            fx.valid_now,
            PositionTaskResult::Completed(not_claimed),
        )
        .unwrap()
    {
        PositionTaskStep::Terminal(report) => {
            assert_eq!(report.status(), PositionStatus::NeedsPreview);
            assert_eq!(report.error(), Some(PositionError::PreviewConsumed));
            assert_eq!(report.signature(), None);
        }
        other => panic!("unexpected {other:?}"),
    }

    assert_eq!(
        claim_task(&mut task, &fx, fx.valid_now).unwrap(),
        PositionTaskStep::NextTask(PositionTaskRequirement::PrepareSignRequest)
    );
    // A second claim answer is a contract error and cannot enter Claimed again.
    let mut repeated_claim = task.clone();
    assert!(claim_task(&mut repeated_claim, &fx, fx.valid_now).is_err());
    let signature = SignatureBytes::from_bytes([0x55; 64]);
    // Unverified or wrong signer signature is rejected.
    let mut bad_sig = task.clone();
    match bad_sig
        .signing_failed(PositionFailure::new(PositionError::InvalidSignature))
        .unwrap()
    {
        PositionTaskStep::Terminal(report) => {
            assert_eq!(report.status(), PositionStatus::Rejected);
            assert_eq!(report.error(), Some(PositionError::InvalidSignature));
        }
        other => panic!("unexpected {other:?}"),
    }
    let mut wrong_signer = task.clone();
    match wrong_signer
        .signature_verified(signature, wrong)
        .unwrap()
    {
        PositionTaskStep::Terminal(report) => {
            assert_eq!(report.status(), PositionStatus::Rejected);
        }
        other => panic!("unexpected {other:?}"),
    }

    assert_eq!(
        task.signature_verified(signature, signer.clone())
            .unwrap(),
        PositionTaskStep::NextTask(PositionTaskRequirement::PersistFrozenSignature { signature })
    );
    assert_eq!(task.signature(), Some(signature));
    // Second signing answer is rejected, signature unchanged.
    let repeated =
        task.signature_verified(SignatureBytes::from_bytes([0x66; 64]), signer.clone());
    assert!(repeated.is_err());
    assert_eq!(task.signature(), Some(signature));
    assert!(!task.contract_errors().is_empty());

    // Before freeze, height/expiry over the last valid block means zero send.
    let mut expired_broadcast = task.clone();
    match expired_broadcast.frozen(fx.valid_now, 101, 100).unwrap() {
        PositionTaskStep::Terminal(report) => {
            assert_eq!(report.status(), PositionStatus::Unknown);
            assert_eq!(report.submitted(), None);
            assert_eq!(report.signature(), Some(signature));
            assert_eq!(
                report.error(),
                Some(PositionError::Write {
                    code: WriteErrorCode::BlockhashExpired
                })
            );
        }
        other => panic!("unexpected {other:?}"),
    }

    assert_eq!(
        task.frozen(fx.valid_now, 100, 100).unwrap(),
        PositionTaskStep::NextTask(PositionTaskRequirement::BroadcastFrozenTransaction)
    );
    // Broadcast accepted with a different signature is contradictory -> Unknown.
    let mut mismatch_broadcast = task.clone();
    match mismatch_broadcast
        .broadcast_accepted(SignatureBytes::from_bytes([0x77; 64]), fx.valid_now)
        .unwrap()
    {
        PositionTaskStep::Terminal(report) => {
            assert_eq!(report.status(), PositionStatus::Unknown);
            assert_eq!(report.signature(), Some(signature));
        }
        other => panic!("unexpected {other:?}"),
    }
    // Broadcast definitely rejected is Rejected with no signature and no resend.
    let mut rejected = task.clone();
    match rejected
        .broadcast_rejected(
            PositionError::Write {
                code: WriteErrorCode::SubmitRejected,
            },
            fx.valid_now,
        )
        .unwrap()
    {
        PositionTaskStep::Terminal(report) => {
            assert_eq!(report.status(), PositionStatus::Rejected);
            assert_eq!(report.submitted(), Some(false));
            assert_eq!(report.signature(), None);
        }
        other => panic!("unexpected {other:?}"),
    }

    assert_eq!(
        task.broadcast_accepted(signature, fx.valid_now).unwrap(),
        PositionTaskStep::NextTask(PositionTaskRequirement::CheckSignatureStatus { signature })
    );
    // processed only queries, never resends.
    assert_eq!(
        task.status_processed(fx.valid_now).unwrap(),
        PositionTaskStep::NextTask(PositionTaskRequirement::CheckSignatureStatus { signature })
    );
    // At most two same-bytes resends.
    let errors_before_resends = task.contract_errors().len();
    for expected_attempt in 1..=MAX_SAME_BYTES_RESENDS {
        assert_eq!(task.contract_errors().len(), errors_before_resends);
        assert_eq!(
            task.resend_same_bytes(fx.valid_now).unwrap(),
            PositionTaskStep::NextTask(PositionTaskRequirement::ResendFrozenTransaction),
            "resend attempt {expected_attempt}"
        );
    }
    match task.resend_same_bytes(fx.valid_now).unwrap() {
        PositionTaskStep::Terminal(report) => {
            assert_eq!(report.status(), PositionStatus::Unknown);
            assert_eq!(report.submitted(), None);
            assert_eq!(report.signature(), Some(signature));
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn execute_status_terminals_are_distinct_and_safe() {
    let fx = fixture();
    let signature = SignatureBytes::from_bytes([0x55; 64]);
    let signer = signer_key(&fx.plan);

    let prepared = || {
        let (mut task, _receipt, _record) = authorized_execute_to_ready(&fx);
        task.signer_identity(fx.valid_now, signer.clone()).unwrap();
        claim_task(&mut task, &fx, fx.valid_now).unwrap();
        let sig = SignatureBytes::from_bytes([0x55; 64]);
        task.signature_verified(sig, signer.clone()).unwrap();
        task.frozen(fx.valid_now, 100, 100).unwrap();
        task.broadcast_accepted(sig, fx.valid_now).unwrap();
        task
    };

    // status_absent after expiry -> Unknown, never Failed.
    let mut absent = prepared();
    match absent.status_absent(fx.expired_now).unwrap() {
        PositionTaskStep::Terminal(report) => {
            assert_eq!(report.status(), PositionStatus::Unknown);
            assert_eq!(report.submitted(), None);
            assert_eq!(report.signature(), Some(signature));
        }
        other => panic!("unexpected {other:?}"),
    }
    // Still inside window: query status again, no new transaction.
    let mut still = prepared();
    assert_eq!(
        still.status_absent(fx.valid_now).unwrap(),
        PositionTaskStep::NextTask(PositionTaskRequirement::CheckSignatureStatus { signature })
    );

    let mut confirmed = prepared();
    match confirmed.status_confirmed(Slot(43), fx.valid_now).unwrap() {
        PositionTaskStep::Terminal(report) => {
            assert_eq!(report.status(), PositionStatus::Confirmed);
            assert_eq!(report.submitted(), Some(true));
            assert_eq!(report.signature(), Some(signature));
            assert_eq!(report.error(), None);
            assert!(report.simulation().is_some());
        }
        other => panic!("unexpected {other:?}"),
    }

    let mut failed = prepared();
    match failed
        .status_failed(
            PositionError::Write {
                code: WriteErrorCode::SimulationFailed,
            },
            fx.valid_now,
        )
        .unwrap()
    {
        PositionTaskStep::Terminal(report) => {
            assert_eq!(report.status(), PositionStatus::Failed);
            assert_eq!(report.submitted(), Some(true));
            assert_eq!(report.signature(), Some(signature));
            assert!(report.error().is_some());
        }
        other => panic!("unexpected {other:?}"),
    }

    let mut unresolved = prepared();
    match unresolved
        .status_unresolved(
            PositionError::Write {
                code: WriteErrorCode::SubmitUnknown,
            },
            fx.valid_now,
        )
        .unwrap()
    {
        PositionTaskStep::Terminal(report) => {
            assert_eq!(report.status(), PositionStatus::Unknown);
            assert_eq!(report.submitted(), None);
            assert_eq!(report.signature(), Some(signature));
            assert!(report.error().is_some());
        }
        other => panic!("unexpected {other:?}"),
    }

    // Freeze failure keeps signature and never broadcasts or re-signs.
    let mut freeze_failed = {
        let (mut task, _receipt, _record) = authorized_execute_to_ready(&fx);
        task.signer_identity(fx.valid_now, signer.clone()).unwrap();
        claim_task(&mut task, &fx, fx.valid_now).unwrap();
        task.signature_verified(signature, signer.clone())
            .unwrap();
        task
    };
    match freeze_failed.freeze_failed(fx.valid_now).unwrap() {
        PositionTaskStep::Terminal(report) => {
            assert_eq!(report.status(), PositionStatus::Unknown);
            assert_eq!(report.submitted(), None);
            assert_eq!(report.signature(), Some(signature));
        }
        other => panic!("unexpected {other:?}"),
    }
    assert!(freeze_failed.frozen(fx.valid_now, 1, 2).is_err());
    assert!(!freeze_failed.contract_errors().is_empty());
}

#[test]
fn pre_sign_blockhash_change_forces_resimulation_and_is_bounded() {
    use position_execution_flow::{Event, State};
    assert_eq!(
        State::ReadyToSign.step(Event::BlockhashChangedBeforeSign),
        Some(State::Replan)
    );

    let fx = fixture();
    let (mut task, _receipt, _record) = authorized_execute_to_ready(&fx);
    for rebuild in 1..=MAX_PRE_SIGN_REBUILDS {
        assert_eq!(task.execution_state(), State::ReadyToSign);
        assert_eq!(
            task.blockhash_changed_before_sign().unwrap(),
            PositionTaskStep::NextTask(PositionTaskRequirement::PlanPosition),
            "rebuild {rebuild}"
        );
        assert_eq!(task.execution_state(), State::Replan);
        assert_eq!(
            task.plan_planned(repay_planned(&fx.plan, PositionPlanUsage::ExecuteAllowed))
                .unwrap(),
            PositionTaskStep::NextTask(PositionTaskRequirement::CompilePositionPlan)
        );
        assert_eq!(
            task.compiled().unwrap(),
            PositionTaskStep::NextTask(PositionTaskRequirement::SimulatePositionTransaction)
        );
        assert_eq!(
            task.resimulation_ready(receipt_for(&fx.plan), fx.valid_now)
                .unwrap(),
            PositionTaskStep::NextTask(PositionTaskRequirement::CheckSignerIdentity)
        );
        assert!(task.signature().is_none());
    }
    match task.blockhash_changed_before_sign().unwrap() {
        PositionTaskStep::Terminal(report) => {
            assert_eq!(report.status(), PositionStatus::NeedsPreview);
            assert_eq!(
                report.error(),
                Some(PositionError::Write {
                    code: WriteErrorCode::BoundsExceeded
                })
            );
            assert_eq!(report.signature(), None);
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn post_signature_states_have_no_resign_or_pre_sign_edges() {
    use position_execution_flow::{Event, State};
    let pre_sign_or_sign = [
        State::Execute,
        State::LoadOriginal,
        State::ValidateOriginal,
        State::Replan,
        State::Resimulate,
        State::ReadyToSign,
        State::IdentityVerified,
        State::Claimed,
    ];
    let post_sign = [
        State::SignedVerified,
        State::Frozen,
        State::Submitted,
        State::Confirmed,
        State::Failed,
        State::Rejected,
        State::Unknown,
        State::NeedsPreview,
        State::SimulationFailed,
    ];
    let allowed_self_loop = |state: State, event: Event| {
        state == State::Submitted
            && matches!(
                event,
                Event::ResendSameBytes | Event::StatusAbsent | Event::StatusProcessed
            )
    };
    for state in post_sign {
        for event in Event::ALL {
            let Some(next) = state.step(*event) else {
                continue; // terminal states have no outgoing edge
            };
            assert!(
                !pre_sign_or_sign.contains(&next),
                "{state:?} + {event:?} returned to pre-sign/sign state {next:?}"
            );
            if next == state && !allowed_self_loop(state, *event) {
                // Catch-all self-loops keep state only so the session records
                // a contract violation; they never move to a signing state.
                assert!(
                    state == State::SignedVerified
                        || state == State::Frozen
                        || state == State::Submitted
                        || state == State::Confirmed
                        || state == State::Failed
                        || state == State::Rejected
                        || state == State::Unknown
                        || state == State::NeedsPreview
                        || state == State::SimulationFailed,
                    "unexpected self-loop {state:?} + {event:?}"
                );
            }
        }
    }
    // From Claimed/SignedVerified the signing event can never transition to
    // signing again from post-signature states.
    for state in [State::SignedVerified, State::Frozen, State::Submitted] {
        for event in [
            Event::SignedVerified,
            Event::ClaimAcquired,
            Event::Replanned,
            Event::Resimulated,
        ] {
            assert!(
                !matches!(state.step(event), Some(State::SignedVerified))
                    || state == State::SignedVerified,
                "{state:?} + {event:?} reached signing"
            );
        }
    }

    // Session-level: after signature verification, replaying any pre-sign
    // effect is a contract error and never changes the stored signature.
    let fx = fixture();
    let signer = signer_key(&fx.plan);
    let signature = SignatureBytes::from_bytes([0x55; 64]);
    let (mut task, _receipt, _record) = authorized_execute_to_ready(&fx);
    task.signer_identity(fx.valid_now, signer.clone()).unwrap();
    claim_task(&mut task, &fx, fx.valid_now).unwrap();
    task.signature_verified(signature, signer.clone())
        .unwrap();
    assert!(task.blockhash_changed_before_sign().is_err());
    assert!(
        task.resimulation_ready(receipt_for(&fx.plan), fx.valid_now)
            .is_err()
    );
    assert!(claim_task(&mut task, &fx, fx.valid_now).is_err());
    assert_eq!(task.signature(), Some(signature));
}

#[test]
fn original_record_tampering_and_replan_changes_require_new_preview() {
    let fx = fixture();
    let request = request_for(&fx.plan, PositionMode::Execute(fx.digest));

    // Tampered payload bytes keep the original digest mismatch visible.
    let mut tampered_payload = fx.payload.clone();
    let last = tampered_payload.len() - 1;
    tampered_payload[last] ^= 0x01;
    let tampered = PreviewRecord::new(
        fx.digest,
        tampered_payload,
        fx.nonce.clone(),
        fx.issued_at,
        fx.expires_at,
        Revision::INITIAL,
        PreviewState::Available,
    )
    .unwrap();
    let mut task = PositionTask::new(
        request.clone(),
        PositionExecutionAuthority::ExplicitlyAuthorized,
    )
    .unwrap();
    task.start().unwrap();
    match task.load_original(tampered, fx.valid_now).unwrap() {
        PositionTaskStep::Terminal(report) => {
            assert_eq!(report.status(), PositionStatus::NeedsPreview);
            assert_eq!(
                report.error(),
                Some(PositionError::Write {
                    code: WriteErrorCode::ConfirmationDigestMismatch
                })
            );
        }
        other => panic!("unexpected {other:?}"),
    }

    // Consumed state is refused.
    let consumed = PreviewRecord::new(
        fx.digest,
        fx.payload.clone(),
        fx.nonce.clone(),
        fx.issued_at,
        fx.expires_at,
        Revision::INITIAL,
        PreviewState::Claimed {
            claimed_at: fx.valid_now,
        },
    )
    .unwrap();
    let mut task = PositionTask::new(
        request.clone(),
        PositionExecutionAuthority::ExplicitlyAuthorized,
    )
    .unwrap();
    task.start().unwrap();
    match task.load_original(consumed, fx.valid_now).unwrap() {
        PositionTaskStep::Terminal(report) => {
            assert_eq!(report.status(), PositionStatus::NeedsPreview);
            assert_eq!(report.error(), Some(PositionError::PreviewConsumed));
        }
        other => panic!("unexpected {other:?}"),
    }

    // A replanned plan that changes any bound field no longer matches the
    // original payload/digest and is rejected instead of resetting TTL.
    let changed_plan = mutate_plan(&fx.plan, |v| {
        v["quote"]["repay"]["before"]["debt"] = Value::from("101");
    });
    let mut replan =
        PositionTask::new(request, PositionExecutionAuthority::ExplicitlyAuthorized).unwrap();
    replan.start().unwrap();
    replan.load_original(record_for(&fx), fx.valid_now).unwrap();
    replan
        .plan_planned(repay_planned(
            &changed_plan,
            PositionPlanUsage::ExecuteAllowed,
        ))
        .unwrap();
    replan.compiled().unwrap();
    match replan
        .resimulation_ready(receipt_for(&fx.plan), fx.valid_now)
        .unwrap()
    {
        PositionTaskStep::Terminal(report) => {
            assert_eq!(report.status(), PositionStatus::NeedsPreview);
            assert_eq!(
                report.error(),
                Some(PositionError::Write {
                    code: WriteErrorCode::ConfirmationDigestMismatch
                })
            );
            assert_eq!(report.signature(), None);
        }
        other => panic!("unexpected {other:?}"),
    }
    let (task, _receipt, _record) = authorized_execute_to_ready(&fx);
    assert_eq!(
        task.execution_state(),
        position_execution_flow::State::ReadyToSign
    );
}

// ---------------------------------------------------------------------------
// T25 single decision terminal, typed effect failures and early refusal
// ---------------------------------------------------------------------------

fn no_effect_after_terminal(task: &mut PositionTask, plan: &PositionPlan, fx: &Fixture) {
    let before = task.contract_errors().len();
    assert!(task.start().is_err());
    assert!(
        task.plan_planned(repay_planned(plan, PositionPlanUsage::ExecuteAllowed))
            .is_err()
    );
    assert!(task.load_original(record_for(fx), fx.valid_now).is_err());
    assert!(
        task.simulation_ready(receipt_for(plan), &fx.nonce, fx.issued_at)
            .is_err()
    );
    assert!(claim_task(task, &fx, fx.valid_now).is_err());
    assert!(
        task.signature_verified(SignatureBytes::from_bytes([0x55; 64]), signer_key(plan))
        .is_err()
    );
    assert!(task.broadcast_ambiguous(fx.valid_now).is_err());
    assert!(task.contract_errors().len() > before);
}

fn simulate_plan_only(fx: &Fixture) -> PositionTask {
    let mut task = PositionTask::new(
        request_for(&fx.plan, PositionMode::Simulate),
        PositionExecutionAuthority::Disabled,
    )
    .unwrap();
    assert_eq!(
        task.start().unwrap(),
        PositionTaskStep::NextTask(PositionTaskRequirement::PlanPosition)
    );
    assert_eq!(
        task.plan_planned(repay_planned(&fx.plan, PositionPlanUsage::ExecuteAllowed))
            .unwrap(),
        PositionTaskStep::NextTask(PositionTaskRequirement::CompilePositionPlan)
    );
    task
}

fn simulate_compiled(fx: &Fixture) -> PositionTask {
    let mut task = simulate_plan_only(fx);
    assert_eq!(
        task.compiled().unwrap(),
        PositionTaskStep::NextTask(PositionTaskRequirement::SimulatePositionTransaction)
    );
    task
}

fn execute_after_original(fx: &Fixture) -> PositionTask {
    let request = request_for(&fx.plan, PositionMode::Execute(fx.digest));
    let mut task =
        PositionTask::new(request, PositionExecutionAuthority::ExplicitlyAuthorized).unwrap();
    assert_eq!(
        task.start().unwrap(),
        PositionTaskStep::NextTask(PositionTaskRequirement::LoadOriginalPreview {
            digest: fx.digest
        })
    );
    assert_eq!(
        task.load_original(record_for(fx), fx.valid_now).unwrap(),
        PositionTaskStep::NextTask(PositionTaskRequirement::PlanPosition)
    );
    task
}

fn execute_compiled(fx: &Fixture) -> PositionTask {
    let mut task = execute_after_original(fx);
    assert_eq!(
        task.plan_planned(repay_planned(&fx.plan, PositionPlanUsage::ExecuteAllowed))
            .unwrap(),
        PositionTaskStep::NextTask(PositionTaskRequirement::CompilePositionPlan)
    );
    assert_eq!(
        task.compiled().unwrap(),
        PositionTaskStep::NextTask(PositionTaskRequirement::SimulatePositionTransaction)
    );
    task
}

#[test]
fn parsed_request_without_wallet_enters_task_and_seals_early_refusal() {
    // Counterexample: a request without a resolved wallet must not be
    // rejected at construction (no bare error) and must not request a plan or
    // any chain read. The negative check comes before the positive report
    // coverage.
    let fx = fixture();
    let request = PositionRequest::new(
        fx.plan.scope().clone(),
        None,
        fx.plan.market().clone(),
        fx.plan.obligation().cloned(),
        fx.plan.reserve().clone(),
        fx.plan.action(),
        PositionMode::Simulate,
    )
    .unwrap();
    let mut task = PositionTask::new(request, PositionExecutionAuthority::Disabled).unwrap();
    let report = match task.start().unwrap() {
        PositionTaskStep::Terminal(report) => report,
        other => panic!("missing wallet must seal a terminal, got {other:?}"),
    };
    assert_eq!(report.variant(), PositionReportVariant::EarlyRefusal);
    assert!(!report.has_plan());
    assert_eq!(report.status(), PositionStatus::Refused);
    assert_eq!(
        report.error(),
        Some(PositionError::UnsupportedConfiguration)
    );
    assert_eq!(report.submitted(), Some(false));
    assert_eq!(report.signature(), None);
    assert_eq!(report.confirmation_digest(), None);
    assert_eq!(report.expires_at(), None);
    assert!(report.wallet_opt().is_none());
    assert!(report.expected_signer_opt().is_none());
    assert!(report.mint_opt().is_none());
    assert_eq!(
        task.last_failure().unwrap().code(),
        "UnsupportedConfiguration"
    );
    assert_eq!(task.last_failure().unwrap().stage(), PositionStage::Read);

    // Every nullable plan field has one unique reason; duplicate or missing
    // reasons would have failed the checked constructor.
    let fields: Vec<&str> = report
        .missing_reasons()
        .iter()
        .map(|reason| reason.field())
        .collect();
    for required in [
        "wallet",
        "expectedSigner",
        "mint",
        "accounts",
        "quote",
        "fees",
        "rent",
        "risk",
        "simulation",
        "signature",
        "confirmationDigest",
        "expiresAt",
    ] {
        assert!(fields.contains(&required), "missing reason for {required}");
    }
    let mut unique = fields.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), fields.len());

    no_effect_after_terminal(&mut task, &fx.plan, &fx);

    // Authorized execute without a resolved wallet is also an early refusal
    // with no LoadOriginalPreview or PlanPosition requirement.
    let execute_request = PositionRequest::new(
        fx.plan.scope().clone(),
        None,
        fx.plan.market().clone(),
        fx.plan.obligation().cloned(),
        fx.plan.reserve().clone(),
        fx.plan.action(),
        PositionMode::Execute(fx.digest),
    )
    .unwrap();
    let mut execute = PositionTask::new(
        execute_request,
        PositionExecutionAuthority::ExplicitlyAuthorized,
    )
    .unwrap();
    match execute.start().unwrap() {
        PositionTaskStep::Terminal(report) => {
            assert_eq!(report.status(), PositionStatus::Refused);
            assert_eq!(
                report.error(),
                Some(PositionError::UnsupportedConfiguration)
            );
            assert_eq!(report.variant(), PositionReportVariant::EarlyRefusal);
            assert!(report.mint_opt().is_none());
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn typed_effect_failures_converge_to_one_terminal_without_later_effects() {
    let fx = fixture();

    // Read failure on the plan requirement: early refusal, no plan/mint, no
    // later effect can replace it.
    let mut read_failed = PositionTask::new(
        request_for(&fx.plan, PositionMode::Simulate),
        PositionExecutionAuthority::Disabled,
    )
    .unwrap();
    read_failed.start().unwrap();
    let failure = PositionFailure::new(PositionError::SnapshotIncomplete);
    match read_failed.read_failed(failure).unwrap() {
        PositionTaskStep::Terminal(report) => {
            assert_eq!(report.status(), PositionStatus::Refused);
            assert_eq!(report.error(), Some(PositionError::SnapshotIncomplete));
            assert_eq!(report.variant(), PositionReportVariant::EarlyRefusal);
            assert!(report.mint_opt().is_none());
        }
        other => panic!("unexpected {other:?}"),
    }
    assert_eq!(read_failed.last_failure().unwrap(), failure);
    no_effect_after_terminal(&mut read_failed, &fx.plan, &fx);

    // Planner typed failure: same unique early refusal path.
    let mut plan_failed = PositionTask::new(
        request_for(&fx.plan, PositionMode::Simulate),
        PositionExecutionAuthority::Disabled,
    )
    .unwrap();
    plan_failed.start().unwrap();
    let failure = PositionFailure::new(PositionError::NoDebt);
    match plan_failed.plan_failed(failure).unwrap() {
        PositionTaskStep::Terminal(report) => {
            assert_eq!(report.status(), PositionStatus::Refused);
            assert_eq!(report.error(), Some(PositionError::NoDebt));
            assert_eq!(report.variant(), PositionReportVariant::EarlyRefusal);
            assert_eq!(report.submitted(), Some(false));
        }
        other => panic!("unexpected {other:?}"),
    }
    assert_eq!(
        plan_failed.last_failure().unwrap().stage(),
        PositionStage::Plan
    );
    no_effect_after_terminal(&mut plan_failed, &fx.plan, &fx);

    // Compile failure keeps plan identity but maps to refused.
    let mut compile_failed = simulate_plan_only(&fx);
    let failure = PositionFailure::from_write(WriteErrorCode::TransactionTooLarge);
    match compile_failed
        .compiled_result(PositionTaskResult::Failed(failure))
        .unwrap()
    {
        PositionTaskStep::Terminal(report) => {
            assert_eq!(report.status(), PositionStatus::Refused);
            assert_eq!(report.error(), Some(failure.error()));
            assert!(report.mint_opt().is_some());
            assert_eq!(report.submitted(), Some(false));
            assert_eq!(report.confirmation_digest(), None);
        }
        other => panic!("unexpected {other:?}"),
    }
    assert_eq!(
        compile_failed.last_failure().unwrap().stage(),
        PositionStage::Compile
    );
    no_effect_after_terminal(&mut compile_failed, &fx.plan, &fx);

    // Pre-simulation fee/rent failure maps to refused even after compile.
    let mut fee_failed = simulate_compiled(&fx);
    let failure = PositionFailure::new(PositionError::FeeExceeded);
    match fee_failed.pre_simulation_failed(failure).unwrap() {
        PositionTaskStep::Terminal(report) => {
            assert_eq!(report.status(), PositionStatus::Refused);
            assert_eq!(report.error(), Some(PositionError::FeeExceeded));
            assert_eq!(report.submitted(), Some(false));
            assert_eq!(report.signature(), None);
        }
        other => panic!("unexpected {other:?}"),
    }
    assert_eq!(
        fee_failed.last_failure().unwrap().stage(),
        PositionStage::Simulate
    );
    no_effect_after_terminal(&mut fee_failed, &fx.plan, &fx);

    // Actual simulation failure maps to simulation_failed.
    let mut sim_failed = simulate_compiled(&fx);
    let failure = PositionFailure::from_write(WriteErrorCode::SimulationFailed);
    match sim_failed
        .simulation_result(PositionTaskResult::Failed(failure), &fx.nonce, fx.issued_at)
        .unwrap()
    {
        PositionTaskStep::Terminal(report) => {
            assert_eq!(report.status(), PositionStatus::SimulationFailed);
            assert_eq!(report.error(), Some(failure.error()));
            assert_eq!(report.submitted(), Some(false));
            assert_eq!(report.signature(), None);
            assert_eq!(report.confirmation_digest(), None);
        }
        other => panic!("unexpected {other:?}"),
    }
    assert_eq!(
        sim_failed.last_failure().unwrap().code(),
        "SimulationFailed"
    );
    no_effect_after_terminal(&mut sim_failed, &fx.plan, &fx);

    // Simulate receipt failure through the K-verified completed answer.
    let mut receipt_failed = simulate_compiled(&fx);
    let mut bad_receipt = receipt_for(&fx.plan);
    let message = bad_receipt.message().clone();
    let digest = bad_receipt.message_digest();
    let diff = bad_receipt.account_diffs().to_vec();
    bad_receipt = SimulationReceipt::new(
        message,
        digest,
        Slot(42),
        SimulationOutcome::failed(WriteErrorCode::InsufficientLiquidity, Some(100)),
        diff,
    )
    .unwrap();
    match receipt_failed
        .simulation_result(
            PositionTaskResult::Completed(bad_receipt),
            &fx.nonce,
            fx.issued_at,
        )
        .unwrap()
    {
        PositionTaskStep::Terminal(report) => {
            assert_eq!(report.status(), PositionStatus::SimulationFailed);
            assert_eq!(
                report.error(),
                Some(PositionError::Write {
                    code: WriteErrorCode::InsufficientLiquidity
                })
            );
        }
        other => panic!("unexpected {other:?}"),
    }
    no_effect_after_terminal(&mut receipt_failed, &fx.plan, &fx);

    // Execute path: compile failure and pre-simulation fee failure map to
    // refused with the plan identity; simulation failure maps to
    // simulation_failed.
    let mut exec_compile = execute_after_original(&fx);
    assert_eq!(
        exec_compile
            .plan_planned(repay_planned(&fx.plan, PositionPlanUsage::ExecuteAllowed))
            .unwrap(),
        PositionTaskStep::NextTask(PositionTaskRequirement::CompilePositionPlan)
    );
    let failure = PositionFailure::from_write(WriteErrorCode::TransactionTooLarge);
    match exec_compile.compile_failed(failure).unwrap() {
        PositionTaskStep::Terminal(report) => {
            assert_eq!(report.status(), PositionStatus::Refused);
            assert_eq!(report.error(), Some(failure.error()));
        }
        other => panic!("unexpected {other:?}"),
    }
    assert_eq!(
        exec_compile.execution_state(),
        position_execution_flow::State::Refused
    );
    assert_eq!(
        exec_compile.confirmation_state(),
        position_confirmation_flow::State::Refused
    );
    no_effect_after_terminal(&mut exec_compile, &fx.plan, &fx);

    // Execute read/plan failure before replan: early refusal without mint and
    // with no later effect.
    let mut exec_read = execute_after_original(&fx);
    match exec_read
        .read_failed(PositionFailure::new(PositionError::SnapshotIncomplete))
        .unwrap()
    {
        PositionTaskStep::Terminal(report) => {
            assert_eq!(report.status(), PositionStatus::Refused);
            assert_eq!(report.error(), Some(PositionError::SnapshotIncomplete));
            assert_eq!(report.variant(), PositionReportVariant::EarlyRefusal);
            assert!(report.mint_opt().is_none());
        }
        other => panic!("unexpected {other:?}"),
    }
    assert_eq!(
        exec_read.execution_state(),
        position_execution_flow::State::Refused
    );
    no_effect_after_terminal(&mut exec_read, &fx.plan, &fx);

    // Preview store failure still reports simulated with no usable digest and
    // one unique terminal.
    let mut store_failed = simulate_compiled(&fx);
    store_failed
        .simulation_ready(receipt_for(&fx.plan), &fx.nonce, fx.issued_at)
        .unwrap();
    match store_failed.preview_unavailable(fx.issued_at).unwrap() {
        PositionTaskStep::Terminal(report) => {
            assert_eq!(report.status(), PositionStatus::Simulated);
            assert_eq!(report.submitted(), Some(false));
            assert_eq!(report.confirmation_digest(), None);
            assert_eq!(report.expires_at(), None);
            assert!(
                report
                    .warnings()
                    .iter()
                    .any(|warning| warning == "PreviewUnavailable")
            );
        }
        other => panic!("unexpected {other:?}"),
    }
    assert_eq!(
        store_failed.last_failure().unwrap().code(),
        "PreviewUnavailable"
    );
    no_effect_after_terminal(&mut store_failed, &fx.plan, &fx);

    let mut exec_fee = execute_compiled(&fx);
    match exec_fee
        .pre_simulation_failed(PositionFailure::new(PositionError::FeeUnavailable))
        .unwrap()
    {
        PositionTaskStep::Terminal(report) => {
            assert_eq!(report.status(), PositionStatus::Refused);
            assert_eq!(report.error(), Some(PositionError::FeeUnavailable));
        }
        other => panic!("unexpected {other:?}"),
    }
    assert_eq!(
        exec_fee.execution_state(),
        position_execution_flow::State::Refused
    );
    no_effect_after_terminal(&mut exec_fee, &fx.plan, &fx);

    let mut exec_sim = execute_compiled(&fx);
    match exec_sim
        .resimulation_result(
            PositionTaskResult::Failed(PositionFailure::new(PositionError::Write {
                code: WriteErrorCode::SimulationFailed,
            })),
            fx.valid_now,
        )
        .unwrap()
    {
        PositionTaskStep::Terminal(report) => {
            assert_eq!(report.status(), PositionStatus::SimulationFailed);
            assert_eq!(
                report.error(),
                Some(PositionError::Write {
                    code: WriteErrorCode::SimulationFailed
                })
            );
        }
        other => panic!("unexpected {other:?}"),
    }
    no_effect_after_terminal(&mut exec_sim, &fx.plan, &fx);
}

#[test]
fn corrupted_preview_without_mint_seals_unique_early_terminal() {
    let fx = fixture();
    // A damaged record without any extractable mint cannot carry a fabricated
    // plan identity and must not force a PlanPosition request. It seals one
    // early terminal preserving the fixed error code.
    let payload = br#"{"schemaVersion":"position-plan/v2","damaged":true}"#.to_vec();
    let digest = ConfirmationDigest::from_bytes(Sha256::digest(&payload).into());
    let record = PreviewRecord::new(
        digest,
        payload,
        fx.nonce.clone(),
        fx.issued_at,
        fx.expires_at,
        Revision::INITIAL,
        PreviewState::Available,
    )
    .unwrap();
    let request = PositionRequest::new(
        fx.plan.scope().clone(),
        Some(fx.plan.wallet().clone()),
        fx.plan.market().clone(),
        fx.plan.obligation().cloned(),
        fx.plan.reserve().clone(),
        fx.plan.action(),
        PositionMode::Execute(digest),
    )
    .unwrap();
    let mut task = PositionTask::new(
        request.clone(),
        PositionExecutionAuthority::ExplicitlyAuthorized,
    )
    .unwrap();
    assert_eq!(
        task.start().unwrap(),
        PositionTaskStep::NextTask(PositionTaskRequirement::LoadOriginalPreview { digest })
    );
    let report = match task.load_original(record, fx.valid_now).unwrap() {
        PositionTaskStep::Terminal(report) => report,
        other => panic!("expected terminal for mint-less damaged preview, got {other:?}"),
    };
    assert_eq!(report.variant(), PositionReportVariant::EarlyRefusal);
    assert_eq!(report.status(), PositionStatus::Refused);
    assert_eq!(report.error(), Some(PositionError::PreviewUnavailable));
    assert_eq!(report.submitted(), Some(false));
    assert_eq!(report.signature(), None);
    assert_eq!(report.confirmation_digest(), None);
    assert!(report.mint_opt().is_none());
    assert!(
        report
            .missing_reasons()
            .iter()
            .any(|reason| reason.field() == "mint")
    );
    assert_eq!(task.last_failure().unwrap().stage(), PositionStage::Preview);
    no_effect_after_terminal(&mut task, &fx.plan, &fx);

    // Store load failure through the typed result has the same unique
    // terminal shape and never requests a plan.
    let failure = PositionFailure::new(PositionError::PreviewUnavailable);
    let mut load_failed =
        PositionTask::new(request, PositionExecutionAuthority::ExplicitlyAuthorized).unwrap();
    load_failed.start().unwrap();
    match load_failed
        .load_original_result(PositionTaskResult::Failed(failure), fx.valid_now)
        .unwrap()
    {
        PositionTaskStep::Terminal(report) => {
            assert_eq!(report.variant(), PositionReportVariant::EarlyRefusal);
            assert_eq!(report.error(), Some(PositionError::PreviewUnavailable));
            assert_eq!(report.submitted(), Some(false));
            assert!(report.mint_opt().is_none());
        }
        other => panic!("unexpected {other:?}"),
    }
    assert_eq!(load_failed.last_failure().unwrap(), failure);
    no_effect_after_terminal(&mut load_failed, &fx.plan, &fx);
}

#[test]
fn requirement_failures_map_to_exact_statuses_and_never_downgrade_unknown() {
    let fx = fixture();
    let signer = signer_key(&fx.plan);
    let signature = SignatureBytes::from_bytes([0x55; 64]);

    // Signer identity typed failure -> rejected, no signature, no broadcast.
    let (mut signer_failed, _receipt, _record) = authorized_execute_to_ready(&fx);
    let failure = PositionFailure::from_write(WriteErrorCode::SignerUnavailable);
    match signer_failed
        .signer_identity_result(fx.valid_now, PositionTaskResult::Failed(failure))
        .unwrap()
    {
        PositionTaskStep::Terminal(report) => {
            assert_eq!(report.status(), PositionStatus::Rejected);
            assert_eq!(report.error(), Some(failure.error()));
            assert_eq!(report.submitted(), Some(false));
            assert_eq!(report.signature(), None);
            assert_eq!(report.confirmation_digest(), None);
        }
        other => panic!("unexpected {other:?}"),
    }
    assert_eq!(
        signer_failed.last_failure().unwrap().stage(),
        PositionStage::Sign
    );
    no_effect_after_terminal(&mut signer_failed, &fx.plan, &fx);

    // Claim failure -> needs_preview.
    let (mut claim_failed, _receipt, _record) = authorized_execute_to_ready(&fx);
    claim_failed
        .signer_identity(fx.valid_now, signer.clone())
        .unwrap();
    let failure = PositionFailure::new(PositionError::PreviewConsumed);
    match claim_failed.claim_failed(fx.valid_now, failure).unwrap() {
        PositionTaskStep::Terminal(report) => {
            assert_eq!(report.status(), PositionStatus::NeedsPreview);
            assert_eq!(report.error(), Some(PositionError::PreviewConsumed));
            assert_eq!(report.submitted(), Some(false));
            assert_eq!(report.signature(), None);
        }
        other => panic!("unexpected {other:?}"),
    }
    assert_eq!(
        claim_failed.last_failure().unwrap().stage(),
        PositionStage::Preview
    );

    // Signing failure after claim -> rejected, zero send.
    let (mut signing_failed, _receipt, _record) = authorized_execute_to_ready(&fx);
    signing_failed
        .signer_identity(fx.valid_now, signer.clone())
        .unwrap();
    claim_task(&mut signing_failed, &fx, fx.valid_now).unwrap();
    let failure = PositionFailure::new(PositionError::InvalidSignature);
    match signing_failed.signing_failed(failure).unwrap() {
        PositionTaskStep::Terminal(report) => {
            assert_eq!(report.status(), PositionStatus::Rejected);
            assert_eq!(report.error(), Some(PositionError::InvalidSignature));
            assert_eq!(report.submitted(), Some(false));
            assert_eq!(report.signature(), None);
        }
        other => panic!("unexpected {other:?}"),
    }
    no_effect_after_terminal(&mut signing_failed, &fx.plan, &fx);

    // Broadcast accepted with signature mismatch -> unknown with signature
    // retained and submitted=null (never downgraded to unsent).
    let mut prepared = {
        let (mut task, _receipt, _record) = authorized_execute_to_ready(&fx);
        task.signer_identity(fx.valid_now, signer.clone()).unwrap();
        claim_task(&mut task, &fx, fx.valid_now).unwrap();
        task.signature_verified(signature, signer.clone())
            .unwrap();
        task.frozen(fx.valid_now, 100, 100).unwrap();
        task
    };
    match prepared
        .broadcast_accepted(SignatureBytes::from_bytes([0x66; 64]), fx.valid_now)
        .unwrap()
    {
        PositionTaskStep::Terminal(report) => {
            assert_eq!(report.status(), PositionStatus::Unknown);
            assert_eq!(report.submitted(), None);
            assert_eq!(report.signature(), Some(signature));
            assert_eq!(
                report.error(),
                Some(PositionError::Write {
                    code: WriteErrorCode::SubmitUnknown
                })
            );
        }
        other => panic!("unexpected {other:?}"),
    }
    no_effect_after_terminal(&mut prepared, &fx.plan, &fx);

    // Ambiguous broadcast followed by an explicit on-chain failure is failed
    // with submitted=true and signature; unresolved remains unknown/null.
    let mut ambiguous = {
        let (mut task, _receipt, _record) = authorized_execute_to_ready(&fx);
        task.signer_identity(fx.valid_now, signer.clone()).unwrap();
        claim_task(&mut task, &fx, fx.valid_now).unwrap();
        task.signature_verified(signature, signer.clone())
            .unwrap();
        task.frozen(fx.valid_now, 100, 100).unwrap();
        task.broadcast_ambiguous(fx.valid_now).unwrap();
        task
    };
    // A later pre-send rejection method is out of stage after broadcast and
    // cannot downgrade the ambiguous broadcast to unsent.
    assert!(
        ambiguous
            .broadcast_rejected(
                PositionError::Write {
                    code: WriteErrorCode::SubmitRejected
                },
                fx.valid_now
            )
            .is_err()
    );
    assert!(ambiguous.contract_errors().len() >= 1);
    let mut ambiguous_for_unknown = ambiguous.clone();
    match ambiguous
        .status_failed(
            PositionError::Write {
                code: WriteErrorCode::SimulationFailed,
            },
            fx.valid_now,
        )
        .unwrap()
    {
        PositionTaskStep::Terminal(report) => {
            assert_eq!(report.status(), PositionStatus::Failed);
            assert_eq!(report.submitted(), Some(true));
            assert_eq!(report.signature(), Some(signature));
        }
        other => panic!("unexpected {other:?}"),
    }
    match ambiguous_for_unknown
        .status_unresolved(
            PositionError::Write {
                code: WriteErrorCode::SubmitUnknown,
            },
            fx.valid_now,
        )
        .unwrap()
    {
        PositionTaskStep::Terminal(report) => {
            assert_eq!(report.status(), PositionStatus::Unknown);
            assert_eq!(report.submitted(), None);
            assert_eq!(report.signature(), Some(signature));
        }
        other => panic!("unexpected {other:?}"),
    }

    // Freeze failure keeps signature and is unknown, never not-sent.
    let mut freeze = {
        let (mut task, _receipt, _record) = authorized_execute_to_ready(&fx);
        task.signer_identity(fx.valid_now, signer.clone()).unwrap();
        claim_task(&mut task, &fx, fx.valid_now).unwrap();
        task.signature_verified(signature, signer.clone())
            .unwrap();
        task
    };
    match freeze.freeze_failed(fx.valid_now).unwrap() {
        PositionTaskStep::Terminal(report) => {
            assert_eq!(report.status(), PositionStatus::Unknown);
            assert_ne!(report.submitted(), Some(false));
            assert_eq!(report.submitted(), None);
            assert_eq!(report.signature(), Some(signature));
        }
        other => panic!("unexpected {other:?}"),
    }
    no_effect_after_terminal(&mut freeze, &fx.plan, &fx);
}

#[test]
fn simulation_result_reuses_typed_k_answer_and_preserves_fixed_failure_code() {
    let fx = fixture();
    // Negative pass: a typed failure must not be re-parsed from an error
    // string; its fixed code, stage and retry flag survive unchanged.
    let failure = PositionFailure::new(PositionError::FeeUnavailable);
    assert_eq!(failure.stage(), PositionStage::Simulate);
    assert!(failure.retryable());
    let mut task = simulate_compiled(&fx);
    match task
        .simulation_result(PositionTaskResult::Failed(failure), &fx.nonce, fx.issued_at)
        .unwrap()
    {
        PositionTaskStep::Terminal(report) => {
            assert_eq!(report.status(), PositionStatus::SimulationFailed);
            assert_eq!(report.error(), Some(failure.error()));
        }
        other => panic!("unexpected {other:?}"),
    }
    assert_eq!(task.last_failure(), Some(failure));

    // Positive pass: a completed K-verified receipt is reused as-is and asks
    // only to persist the preview.
    let mut task = simulate_compiled(&fx);
    let receipt = receipt_for(&fx.plan);
    match task
        .simulation_result(
            PositionTaskResult::Completed(receipt),
            &fx.nonce,
            fx.issued_at,
        )
        .unwrap()
    {
        PositionTaskStep::NextTask(PositionTaskRequirement::StorePreview { record }) => {
            assert_eq!(record.digest(), fx.digest);
        }
        other => panic!("unexpected {other:?}"),
    }
    // Still exactly one terminal after persistence.
    match task.preview_stored(fx.issued_at).unwrap() {
        PositionTaskStep::Terminal(report) => {
            assert_eq!(report.status(), PositionStatus::Simulated);
            assert_eq!(report.submitted(), Some(false));
        }
        other => panic!("unexpected {other:?}"),
    }
    no_effect_after_terminal(&mut task, &fx.plan, &fx);
}

// ---------------------------------------------------------------------------
// T34 restricted SimulationOnly plan ceiling and single checked entry
// ---------------------------------------------------------------------------

#[test]
fn t34_simulation_only_simulate_uses_dedicated_transition_without_preview() {
    let fx = fixture();
    let request = request_for(&fx.plan, PositionMode::Simulate);
    let mut task = PositionTask::new(request, PositionExecutionAuthority::Disabled).unwrap();
    let mut requirements = Vec::new();
    match task.start().unwrap() {
        PositionTaskStep::NextTask(requirement) => requirements.push(requirement),
        other => panic!("unexpected {other:?}"),
    }
    assert_eq!(
        task.plan_planned(repay_planned(&fx.plan, PositionPlanUsage::SimulationOnly))
            .unwrap(),
        PositionTaskStep::NextTask(PositionTaskRequirement::CompilePositionPlan)
    );
    assert_eq!(task.plan_usage(), Some(PositionPlanUsage::SimulationOnly));
    requirements.push(PositionTaskRequirement::CompilePositionPlan);
    assert_eq!(
        task.compiled().unwrap(),
        PositionTaskStep::NextTask(PositionTaskRequirement::SimulatePositionTransaction)
    );
    requirements.push(PositionTaskRequirement::SimulatePositionTransaction);

    let receipt = receipt_for(&fx.plan);
    let report = match task
        .simulation_result(
            PositionTaskResult::Completed(receipt.clone()),
            &fx.nonce,
            fx.issued_at,
        )
        .unwrap()
    {
        PositionTaskStep::Terminal(report) => report,
        other => panic!("restricted simulation must terminate directly, got {other:?}"),
    };
    assert_eq!(
        task.confirmation_state(),
        position_confirmation_flow::State::Simulated
    );
    assert_eq!(report.status(), PositionStatus::Simulated);
    assert_eq!(report.submitted(), Some(false));
    assert_eq!(report.signature(), None);
    assert_eq!(report.error(), None);
    assert_eq!(report.confirmation_digest(), None);
    assert_eq!(report.expires_at(), None);
    assert_eq!(report.next_action(), None);
    assert_eq!(report.simulation(), Some(&receipt));
    assert!(
        report
            .warnings()
            .iter()
            .any(|warning| warning == "SimulationOnly")
    );
    assert!(
        !report
            .warnings()
            .iter()
            .any(|warning| warning == "PreviewExpiresIn300Seconds")
    );
    assert!(
        !report
            .warnings()
            .iter()
            .any(|warning| warning == "PreviewUnavailable")
    );
    let fields: Vec<&str> = report
        .missing_reasons()
        .iter()
        .map(|reason| reason.field())
        .collect();
    for required in [
        "signature",
        "error",
        "confirmationDigest",
        "expiresAt",
        "nextAction",
    ] {
        assert!(fields.contains(&required), "missing reason for {required}");
    }
    let mut unique = fields.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), fields.len());
    for requirement in &requirements {
        match requirement {
            PositionTaskRequirement::CompilePositionPlan
            | PositionTaskRequirement::SimulatePositionTransaction => {}
            PositionTaskRequirement::StorePreview { .. }
            | PositionTaskRequirement::ClaimPreview { .. }
            | PositionTaskRequirement::CheckSignerIdentity
            | PositionTaskRequirement::PrepareSignRequest
            | PositionTaskRequirement::PersistFrozenSignature { .. }
            | PositionTaskRequirement::BroadcastFrozenTransaction
            | PositionTaskRequirement::CheckSignatureStatus { .. }
            | PositionTaskRequirement::ResendFrozenTransaction
            | PositionTaskRequirement::LoadOriginalPreview { .. } => {
                panic!("restricted simulate emitted forbidden requirement {requirement:?}")
            }
            _ => {}
        }
    }
    // Restrictive preview persistence effects cannot be entered after direct
    // terminal success, and no second terminal can replace the report.
    assert!(task.preview_stored(fx.issued_at).is_err());
    assert!(task.preview_unavailable(fx.issued_at).is_err());
    assert!(
        task.plan_planned(repay_planned(&fx.plan, PositionPlanUsage::SimulationOnly))
            .is_err()
    );
    no_effect_after_terminal(&mut task, &fx.plan, &fx);

    // Simulation failure under the restricted ceiling stays simulation_failed
    // and never asks for StorePreview.
    let mut failed_task = PositionTask::new(
        request_for(&fx.plan, PositionMode::Simulate),
        PositionExecutionAuthority::Disabled,
    )
    .unwrap();
    failed_task.start().unwrap();
    failed_task
        .plan_planned(repay_planned(&fx.plan, PositionPlanUsage::SimulationOnly))
        .unwrap();
    failed_task.compiled().unwrap();
    match failed_task
        .simulation_result(
            PositionTaskResult::Failed(PositionFailure::new(PositionError::FeeUnavailable)),
            &fx.nonce,
            fx.issued_at,
        )
        .unwrap()
    {
        PositionTaskStep::Terminal(report) => {
            assert_eq!(report.status(), PositionStatus::SimulationFailed);
            assert_eq!(report.submitted(), Some(false));
            assert_eq!(report.signature(), None);
            assert_eq!(report.confirmation_digest(), None);
            assert_eq!(report.expires_at(), None);
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn t34_simulation_only_execute_is_refused_before_resimulation_or_signer() {
    let fx = fixture();
    let request = request_for(&fx.plan, PositionMode::Execute(fx.digest));
    let mut task =
        PositionTask::new(request, PositionExecutionAuthority::ExplicitlyAuthorized).unwrap();
    assert_eq!(
        task.start().unwrap(),
        PositionTaskStep::NextTask(PositionTaskRequirement::LoadOriginalPreview {
            digest: fx.digest
        })
    );
    assert_eq!(
        task.load_original(record_for(&fx), fx.valid_now).unwrap(),
        PositionTaskStep::NextTask(PositionTaskRequirement::PlanPosition)
    );
    let report = match task
        .plan_planned(repay_planned(&fx.plan, PositionPlanUsage::SimulationOnly))
        .unwrap()
    {
        PositionTaskStep::Terminal(report) => report,
        other => panic!("restricted execute must refuse before resimulation, got {other:?}"),
    };
    assert_eq!(task.plan_usage(), Some(PositionPlanUsage::SimulationOnly));
    assert_eq!(report.status(), PositionStatus::Refused);
    assert_eq!(report.error(), Some(PositionError::ExecutionDisabled));
    assert_eq!(report.submitted(), Some(false));
    assert_eq!(report.signature(), None);
    assert_eq!(report.confirmation_digest(), None);
    assert_eq!(report.expires_at(), None);
    assert_eq!(
        report.next_action(),
        Some(PositionError::ExecutionDisabled.next_action())
    );
    assert_eq!(
        task.execution_state(),
        position_execution_flow::State::Refused
    );
    assert_eq!(
        task.confirmation_state(),
        position_confirmation_flow::State::Refused
    );
    // Every later effect is rejected as a contract violation: no resimulation,
    // signer identity, claim, signing, submission or status requirement can
    // ever be reached after this refusal.
    let receipt = receipt_for(&fx.plan);
    assert!(
        task.resimulation_result(PositionTaskResult::Completed(receipt), fx.valid_now)
            .is_err()
    );
    assert!(task.compiled().is_err());
    assert!(
        task.signer_identity(fx.valid_now, signer_key(&fx.plan))
            .is_err()
    );
    assert!(claim_task(&mut task, &fx, fx.valid_now).is_err());
    assert!(
        task.signature_verified(SignatureBytes::from_bytes([0x55; 64]), signer_key(&fx.plan))
        .is_err()
    );
    assert!(task.frozen(fx.valid_now, 100, 100).is_err());
    assert!(
        task.broadcast_accepted(SignatureBytes::from_bytes([0x55; 64]), fx.valid_now)
            .is_err()
    );
    assert!(task.status_confirmed(Slot(43), fx.valid_now).is_err());
    no_effect_after_terminal(&mut task, &fx.plan, &fx);

    // Invalid original preview still follows the existing two exits before any
    // plan is requested: expired/consumed with identity -> needs_preview;
    // damaged without identity -> early refusal.
    let mut expired = PositionTask::new(
        request_for(&fx.plan, PositionMode::Execute(fx.digest)),
        PositionExecutionAuthority::ExplicitlyAuthorized,
    )
    .unwrap();
    expired.start().unwrap();
    match expired
        .load_original(record_for(&fx), fx.expired_now)
        .unwrap()
    {
        PositionTaskStep::Terminal(report) => {
            assert_eq!(report.status(), PositionStatus::NeedsPreview);
            assert_eq!(
                report.error(),
                Some(PositionError::Write {
                    code: WriteErrorCode::ConfirmationExpired
                })
            );
            assert_eq!(report.confirmation_digest(), None);
            assert_eq!(report.expires_at(), None);
        }
        other => panic!("unexpected {other:?}"),
    }
    assert!(
        expired
            .plan_planned(repay_planned(&fx.plan, PositionPlanUsage::SimulationOnly))
            .is_err()
    );

    // SimulateOnly usage cannot be forged through JSON, missing usage or
    // stripped markers are rejected rather than treated as executable.
    let planned = repay_planned(&fx.plan, PositionPlanUsage::SimulationOnly);
    let mut value = serde_json::to_value(&planned).unwrap();
    value.as_object_mut().unwrap().remove("usage");
    assert!(serde_json::from_value::<PlannedPosition>(value).is_err());
    let mut forged = serde_json::to_value(&planned).unwrap();
    forged["usage"] = serde_json::Value::String("ExecuteAllowed".to_string());
    assert!(serde_json::from_value::<PlannedPosition>(forged).is_err());
    let bare = serde_json::to_value(&fx.plan).unwrap();
    assert!(serde_json::from_value::<PlannedPosition>(bare).is_err());
}

#[test]
fn t34_execute_allowed_checked_plan_keeps_non_scope_execute_flow() {
    let fx = fixture();
    let request = request_for(&fx.plan, PositionMode::Execute(fx.digest));
    let mut task =
        PositionTask::new(request, PositionExecutionAuthority::ExplicitlyAuthorized).unwrap();
    assert_eq!(
        task.start().unwrap(),
        PositionTaskStep::NextTask(PositionTaskRequirement::LoadOriginalPreview {
            digest: fx.digest
        })
    );
    assert_eq!(
        task.load_original(record_for(&fx), fx.valid_now).unwrap(),
        PositionTaskStep::NextTask(PositionTaskRequirement::PlanPosition)
    );
    assert_eq!(
        task.plan_planned(repay_planned(&fx.plan, PositionPlanUsage::ExecuteAllowed))
            .unwrap(),
        PositionTaskStep::NextTask(PositionTaskRequirement::CompilePositionPlan)
    );
    assert_eq!(task.plan_usage(), Some(PositionPlanUsage::ExecuteAllowed));
    assert_eq!(
        task.compiled().unwrap(),
        PositionTaskStep::NextTask(PositionTaskRequirement::SimulatePositionTransaction)
    );
    let receipt = receipt_for(&fx.plan);
    // TTL boundary remains checked on the non-Scope execute path.
    let mut expired = task.clone();
    match expired
        .resimulation_ready(receipt.clone(), fx.expired_now)
        .unwrap()
    {
        PositionTaskStep::Terminal(report) => {
            assert_eq!(report.status(), PositionStatus::NeedsPreview);
        }
        other => panic!("unexpected {other:?}"),
    }
    assert_eq!(
        task.resimulation_ready(receipt, fx.valid_now).unwrap(),
        PositionTaskStep::NextTask(PositionTaskRequirement::CheckSignerIdentity)
    );
    let signer = signer_key(&fx.plan);
    assert_eq!(
        task.signer_identity(fx.valid_now, signer.clone()).unwrap(),
        PositionTaskStep::NextTask(PositionTaskRequirement::ClaimPreview {
            digest: fx.digest,
            expected_revision: Revision::INITIAL,
        })
    );
    assert_eq!(
        claim_task(&mut task, &fx, fx.valid_now).unwrap(),
        PositionTaskStep::NextTask(PositionTaskRequirement::PrepareSignRequest)
    );
    let signature = SignatureBytes::from_bytes([0x55; 64]);
    assert_eq!(
        task.signature_verified(signature, signer).unwrap(),
        PositionTaskStep::NextTask(PositionTaskRequirement::PersistFrozenSignature { signature })
    );
    assert_eq!(
        task.frozen(fx.valid_now, 100, 100).unwrap(),
        PositionTaskStep::NextTask(PositionTaskRequirement::BroadcastFrozenTransaction)
    );
    assert_eq!(
        task.broadcast_accepted(signature, fx.valid_now).unwrap(),
        PositionTaskStep::NextTask(PositionTaskRequirement::CheckSignatureStatus { signature })
    );
    match task.status_confirmed(Slot(43), fx.valid_now).unwrap() {
        PositionTaskStep::Terminal(report) => {
            assert_eq!(report.status(), PositionStatus::Confirmed);
            assert_eq!(report.submitted(), Some(true));
            assert_eq!(report.signature(), Some(signature));
            assert_eq!(report.error(), None);
            assert!(report.simulation().is_some());
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn t46_old_valid_confirmation_replanned_restricted_refuses_before_any_effect() {
    let fx = fixture();
    let mut task = execute_after_original(&fx);
    let report = match task
        .plan_planned(repay_planned(&fx.plan, PositionPlanUsage::SimulationOnly))
        .unwrap()
    {
        PositionTaskStep::Terminal(report) => report,
        other => panic!("restricted replan must refuse before any effect, got {other:?}"),
    };
    assert_eq!(task.plan_usage(), Some(PositionPlanUsage::SimulationOnly));
    assert_eq!(report.status(), PositionStatus::Refused);
    assert_eq!(report.error(), Some(PositionError::ExecutionDisabled));
    assert_eq!(report.submitted(), Some(false));
    assert!(report.signature().is_none());
    assert!(report.confirmation_digest().is_none());
    assert!(report.expires_at().is_none());
    assert_eq!(
        report.next_action(),
        Some(PositionError::ExecutionDisabled.next_action())
    );
    assert_eq!(
        task.execution_state(),
        position_execution_flow::State::Refused
    );
    assert_eq!(
        task.confirmation_state(),
        position_confirmation_flow::State::Refused
    );
    assert!(
        task.resimulation_result(
            PositionTaskResult::Completed(receipt_for(&fx.plan)),
            fx.valid_now
        )
        .is_err()
    );
    assert!(task.compiled().is_err());
    assert!(
        task.signer_identity(fx.valid_now, signer_key(&fx.plan))
            .is_err()
    );
    assert!(claim_task(&mut task, &fx, fx.valid_now).is_err());
    assert!(
        task.signature_verified(SignatureBytes::from_bytes([0x55; 64]), signer_key(&fx.plan))
        .is_err()
    );
    assert!(task.frozen(fx.valid_now, 100, 100).is_err());
    assert!(
        task.broadcast_accepted(SignatureBytes::from_bytes([0x55; 64]), fx.valid_now)
            .is_err()
    );
    assert!(task.status_confirmed(Slot(43), fx.valid_now).is_err());
    assert!(task.preview_stored(fx.issued_at).is_err());
    assert!(task.preview_unavailable(fx.issued_at).is_err());
    no_effect_after_terminal(&mut task, &fx.plan, &fx);
}

// ---------------------------------------------------------------------------
// I15a exact admission policy owner (write-transaction AssessPlan)
// ---------------------------------------------------------------------------

const VERIFIED_MARKET: &str = "Btu8835QDYgdTnMJJBSidbfQhrZzryZbMhCpty6h6Xdk";
const VERIFIED_RESERVE: &str = "5rvXFUUZp1JsJ3bhJUYwWC2bEzo6WEnmAXZ9vnku9dDR";
const VERIFIED_FEED: &str = "3t4JZcueEzTbVP6kLxXrL3VpWx45jDer4eqysweBchNH";
const VERIFIED_OBLIGATION: &str = "2CepNy1SYr4eVAryUB8ReMoWTRMH6jCQX2EhpbhEBZpw";

fn assess_btu_request() -> PositionRequest {
    PositionRequest::new(
        Scope::new("default", Network::MainnetBeta),
        Some(WalletAddress::parse("Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r").unwrap()),
        AccountId::new(VERIFIED_MARKET),
        Some(AccountId::new(VERIFIED_OBLIGATION)),
        AccountId::new(VERIFIED_RESERVE),
        PositionAction::withdraw_collateral(100).unwrap(),
        PositionMode::Simulate,
    )
    .unwrap()
}

fn verified_btu_facts() -> AssessPlanFacts {
    AssessPlanFacts {
        source_evidence_present: true,
        scope_decode_present: true,
        source_usage: PositionPlanUsage::SimulationOnly,
        selection_existing: true,
        position_reserve_count: 1,
        scope_role_count: 1,
        scope_role_reserve: Some(AccountId::new(VERIFIED_RESERVE)),
        scope_role_feed: Some(AccountId::new(VERIFIED_FEED)),
        scope_role_spot_index: Some(13),
        scope_role_twap_index: None,
        position_reserve_address: Some(AccountId::new(VERIFIED_RESERVE)),
        reserve_lending_market: Some(AccountId::new(VERIFIED_MARKET)),
        reserve_scope_prices: Some(AccountId::new(VERIFIED_FEED)),
        reserve_scope_price_chain: Some([13, u16::MAX, u16::MAX, u16::MAX]),
        reserve_max_twap_divergence_bps: Some(0),
        reserve_has_pyth_oracle: false,
        reserve_has_switchboard_price_oracle: false,
        reserve_has_switchboard_twap_oracle: false,
        stale_refresh_active: true,
        farm_active: false,
        feed_account_address: Some(AccountId::new(VERIFIED_FEED)),
        feed_account_owner: Some(AccountId::new(uniclaviger_data::oracle::SCOPE_ORACLE_OWNER)),
        feed_account_executable: Some(false),
        feed_account_data_len: Some(uniclaviger_data::oracle::SCOPE_PRICES_ACCOUNT_BYTES),
        feed_account_discriminator: Some(uniclaviger_data::oracle::SCOPE_PRICES_DISCRIMINATOR),
    }
}

fn assess(request: PositionRequest, facts: AssessPlanFacts) -> AssessPlanOutcome {
    let mut session = AssessPlanSession::new();
    session.advance(AssessPlanInput::Start(AssessPlanStart { request, facts }))
}

#[test]
fn i15a_assess_plan_exact_allowlist_literals_and_boundaries() {
    // Exact reviewed market/reserve/feed/index/spOT-chain/traits are eligible.
    assert_eq!(
        assess(assess_btu_request(), verified_btu_facts()),
        AssessPlanOutcome::ExecutionEligible
    );
    assert_eq!(
        assess(assess_btu_request(), verified_btu_facts()).usage(),
        Some(PositionPlanUsage::ExecuteAllowed)
    );

    // Every exact literal trait is necessary: prefix/superset or any changed
    // character stays out of the allowlist and keeps SimulationOnly.
    let mut bad_market = assess_btu_request();
    bad_market = PositionRequest::new(
        bad_market.scope().clone(),
        bad_market.wallet().cloned(),
        AccountId::new("Btu8835QDYgdTnMJJBSidbfQhrZzryZbMhCpty6h6Xdz"),
        bad_market.obligation().cloned(),
        bad_market.reserve().clone(),
        bad_market.action(),
        bad_market.mode(),
    )
    .unwrap();
    assert_eq!(
        assess(bad_market, verified_btu_facts()),
        AssessPlanOutcome::SimulationOnly
    );

    let mut farm_configured = verified_btu_facts();
    farm_configured.farm_active = true;
    assert_eq!(
        assess(assess_btu_request(), farm_configured),
        AssessPlanOutcome::SimulationOnly
    );

    let mut twap_enabled = verified_btu_facts();
    twap_enabled.reserve_max_twap_divergence_bps = Some(300);
    assert_eq!(
        assess(assess_btu_request(), twap_enabled),
        AssessPlanOutcome::SimulationOnly
    );

    let mut other_feed = verified_btu_facts();
    other_feed.scope_role_feed = Some(AccountId::new(
        "9xQeWvG816bUx9EPjHmaT23yvVM2ZWbrrpZb9PusVFin",
    ));
    assert_eq!(
        assess(assess_btu_request(), other_feed),
        AssessPlanOutcome::SimulationOnly
    );

    let mut bad_feed_traits = verified_btu_facts();
    bad_feed_traits.feed_account_discriminator = Some([0u8; 8]);
    assert_eq!(
        assess(assess_btu_request(), bad_feed_traits),
        AssessPlanOutcome::SimulationOnly
    );

    let mut unverified_market = verified_btu_facts();
    unverified_market.reserve_lending_market = Some(AccountId::new(
        "7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF",
    ));
    assert_eq!(
        assess(assess_btu_request(), unverified_market),
        AssessPlanOutcome::SimulationOnly
    );

    // Missing evidence and missing Scope decode on a Scope/extension plan are
    // rejected through the single AssessPlan input-rejection cell with the
    // original UnsupportedConfiguration error.
    let mut missing_evidence = verified_btu_facts();
    missing_evidence.source_evidence_present = false;
    assert_eq!(
        assess(assess_btu_request(), missing_evidence),
        AssessPlanOutcome::InputRejected(PositionError::UnsupportedConfiguration)
    );
    let mut no_external = verified_btu_facts();
    no_external.scope_decode_present = false;
    no_external.source_usage = PositionPlanUsage::ExecuteAllowed;
    assert_eq!(
        assess(assess_btu_request(), no_external),
        AssessPlanOutcome::InputRejected(PositionError::UnsupportedConfiguration)
    );

    // Pyth / non-Scope positive remains execution eligible.
    let pyth_request = PositionRequest::new(
        Scope::new("default", Network::MainnetBeta),
        Some(wallet()),
        addr(1),
        Some(addr(2)),
        addr(3),
        PositionAction::deposit(100).unwrap(),
        PositionMode::Simulate,
    )
    .unwrap();
    let mut pyth_facts = verified_btu_facts();
    pyth_facts.scope_decode_present = false;
    pyth_facts.source_usage = PositionPlanUsage::ExecuteAllowed;
    pyth_facts.selection_existing = false;
    pyth_facts.position_reserve_count = 1;
    pyth_facts.scope_role_count = 0;
    pyth_facts.scope_role_reserve = None;
    pyth_facts.scope_role_feed = None;
    pyth_facts.scope_role_spot_index = None;
    pyth_facts.scope_role_twap_index = None;
    pyth_facts.position_reserve_address = Some(addr(3));
    pyth_facts.reserve_lending_market = Some(addr(1));
    pyth_facts.reserve_scope_prices = None;
    pyth_facts.reserve_scope_price_chain = None;
    pyth_facts.reserve_max_twap_divergence_bps = None;
    pyth_facts.stale_refresh_active = false;
    pyth_facts.farm_active = false;
    pyth_facts.feed_account_address = None;
    pyth_facts.feed_account_owner = None;
    pyth_facts.feed_account_executable = None;
    pyth_facts.feed_account_data_len = None;
    pyth_facts.feed_account_discriminator = None;
    assert_eq!(
        assess(pyth_request, pyth_facts),
        AssessPlanOutcome::ExecutionEligible
    );
}
