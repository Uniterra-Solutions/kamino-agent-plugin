//! T11 KLend position core acceptance: rejects before accepts for verified
//! confirmed observations, shared refresh prefix, referrer token state padding,
//! interest/price/health/group/threshold primitives and instruction skeleton.
//!
//! The private modules are compiled by Rust path through
//! `tests/position_support/mod.rs`; no library public helper or backdoor is
//! added.

mod position_support;

pub(crate) use position_support::{collateral, fixed, layout, rpc};

#[path = "../src/position_core.rs"]
mod position_core;

#[path = "../src/position_deposit.rs"]
mod position_deposit;
#[path = "../../../components/write-transaction/src/position_policy.rs"]
mod position_policy;

use std::collections::BTreeMap;
use std::str::FromStr;

use solana_pubkey::Pubkey;
use uniclaviger_data::shapes::{AccountId, ChainAccount, Slot, WalletAddress};
use uniclaviger_data::write::{AccountMetaPlan, InstructionKind, InstructionPlan, WriteErrorCode};

use position_support::collateral::position_risk::{
    ChainClock, FixedRatio, HealthMetrics, OracleConfidence, OracleKind, OracleObservation,
    OracleQuote, PriceStatusFlags, RiskError,
};
use position_support::collateral::refresh::{
    build_position_prefix, build_position_prefix_refreshed, build_single_v2_instructions,
    build_single_v2_instructions_refreshed, referrer_refresh_accounts, refresh_create_reserve,
    refresh_position, refresh_reserve_instruction, stored_health, validate_instruction_sequence,
    verified_reserve_limits,
};
use position_support::collateral::snapshot::{
    ConfirmedObservation, PositionVerifyRequest, VerifiedPosition, verify_confirmed_position,
    verify_position,
};
use position_support::{
    Json, address_by_role, common_fixture, configure_scope_reserve_data, decode_hex,
    fixture_accounts_by_role, patch_bytes, scope_observations, source_from_roles, write_u64,
};

const ATA_PROGRAM_BYTES: [u8; 32] = [
    140, 151, 37, 143, 78, 36, 137, 241, 187, 61, 16, 41, 20, 142, 13, 131, 11, 90, 19, 153, 218,
    255, 16, 132, 4, 142, 123, 216, 219, 233, 248, 89,
];
const KLEND_PROGRAM_BYTES: [u8; 32] = [
    4, 178, 172, 177, 18, 88, 204, 227, 104, 44, 65, 139, 168, 114, 255, 61, 249, 17, 2, 113, 47,
    21, 175, 18, 182, 190, 105, 179, 67, 91, 0, 8,
];

fn ata_program_text() -> String {
    Pubkey::new_from_array(ATA_PROGRAM_BYTES).to_string()
}

fn klend_program_text() -> String {
    Pubkey::new_from_array(KLEND_PROGRAM_BYTES).to_string()
}

fn slot(fixture: &Json) -> Slot {
    Slot(fixture.get("slot").as_u64())
}

fn timestamp(fixture: &Json) -> u64 {
    fixture.get("unix_timestamp").as_u64()
}

fn clock(fixture: &Json, offset_slots: u64) -> ChainClock {
    ChainClock {
        slot: fixture.get("slot").as_u64() + offset_slots,
        unix_timestamp: timestamp(fixture) + offset_slots,
    }
}

fn request(
    fixture: &Json,
    clock: ChainClock,
    target_role: &str,
    target_requires_referrer_state: bool,
) -> PositionVerifyRequest {
    let roles = fixture.get("roles");
    let target_reserve = if let Some(address) = fixture
        .get("accounts")
        .as_arr()
        .iter()
        .find(|entry| entry.get("role").as_str() == target_role)
        .map(|entry| entry.get("address").as_str().to_string())
    {
        address
    } else {
        roles.get(target_role).as_str().to_string()
    };
    PositionVerifyRequest {
        program_id: AccountId::new(fixture.get("program_id").as_str()),
        market: AccountId::new(roles.get("market").as_str()),
        wallet: WalletAddress::parse(roles.get("wallet").as_str()).unwrap(),
        obligation: AccountId::new(roles.get("obligation").as_str()),
        target_reserve: AccountId::new(target_reserve),
        observed_slot: slot(fixture),
        min_context_slot: Some(slot(fixture)),
        clock,
        target_requires_referrer_state,
    }
}

fn observations(fixture: &Json, clock: ChainClock) -> BTreeMap<String, Vec<OracleObservation>> {
    let roles = fixture.get("roles");
    let oracle = roles.get("oracle").as_str().to_string();
    let quote = OracleQuote {
        value: 1,
        exponent: 0,
        timestamp: clock.unix_timestamp,
        confidence: Some(OracleConfidence {
            value: 0,
            exponent: 0,
        }),
        available: true,
    };
    let mut reserve_addresses: Vec<String> = Vec::new();
    for list in [
        roles.get("deposit_reserves").as_arr(),
        roles.get("borrow_reserves").as_arr(),
    ] {
        for item in list {
            reserve_addresses.push(item.as_str().to_string());
        }
    }
    reserve_addresses.push(roles.get("target_reserve").as_str().to_string());
    let mut map = BTreeMap::new();
    for address in reserve_addresses {
        map.insert(
            address,
            vec![OracleObservation {
                kind: OracleKind::Pyth,
                address: oracle.clone(),
                twap_address: None,
                price: quote.clone(),
                twap: None,
                full_verification: true,
            }],
        );
    }
    map
}

fn health_expected(health: &HealthMetrics, expected: &Json) {
    assert_eq!(
        health.deposited_value_sf,
        expected.get("deposited_value_sf").as_u128()
    );
    assert_eq!(
        health.borrowed_assets_market_value_sf,
        expected.get("borrowed_assets_market_value_sf").as_u128()
    );
    assert_eq!(
        health.borrow_factor_adjusted_debt_value_sf,
        expected
            .get("borrow_factor_adjusted_debt_value_sf")
            .as_u128()
    );
    assert_eq!(
        health.allowed_borrow_value_sf,
        expected.get("allowed_borrow_value_sf").as_u128()
    );
    assert_eq!(
        health.unhealthy_borrow_value_sf,
        expected.get("unhealthy_borrow_value_sf").as_u128()
    );
    assert_eq!(
        health.ltv.expect("ltv").bits,
        expected.get("ltv_bits").as_u128()
    );
    assert_eq!(
        health.raw_ltv.expect("raw ltv").bits,
        expected.get("raw_ltv_bits").as_u128()
    );
    assert_eq!(
        health.health.expect("health").bits,
        expected.get("health_bits").as_u128()
    );
    assert_eq!(
        health.borrowable_value_sf,
        expected.get("borrowable_value_sf").as_u128()
    );
}

#[test]
fn t11_fixture_metadata_and_vectors_are_nonzero() {
    let fixture = common_fixture();
    assert_eq!(
        fixture.get("task").as_str(),
        "T11 KLend full position selection and refresh"
    );
    assert_eq!(
        fixture.get("program_id").as_str(),
        klend_program_text().as_str()
    );
    assert_eq!(fixture.get("source").as_str(), "synthetic");
    let accounts = fixture.get("accounts").as_arr();
    assert_eq!(accounts.len(), 10);
    let roles = fixture.get("roles");
    assert_eq!(roles.get("deposit_reserves").as_arr().len(), 2);
    assert_eq!(roles.get("borrow_reserves").as_arr().len(), 2);
    assert!(!roles.get("referrer_states").as_obj().is_empty());
    let rejects = fixture.get("reject").as_arr();
    assert_eq!(rejects.len(), 44);
    assert!(
        rejects
            .iter()
            .all(|case| !case.get("id").as_str().is_empty())
    );
    let reject_ids: std::collections::BTreeSet<&str> =
        rejects.iter().map(|case| case.get("id").as_str()).collect();
    assert_eq!(reject_ids.len(), rejects.len());
    let accept = fixture.get("accept");
    assert!(
        accept
            .get("base_refresh")
            .get("health_after")
            .get("health_bits")
            .as_u128()
            > 0
    );
    assert!(
        accept
            .get("interest_refresh")
            .get("clock_offset_slots")
            .as_u64()
            > 0
    );
}

fn apply_reject(fixture: &Json, vector: &Json) -> Result<VerifiedPosition, WriteErrorCode> {
    let mut roles = fixture_accounts_by_role(fixture);
    let mut verify_request = request(fixture, clock(fixture, 0), "reserve_target", true);
    let kind = vector.get("kind").as_str();
    match kind {
        "request_program" => {
            verify_request.program_id = AccountId::new(vector.get("value").as_str());
        }
        "min_context_slot" => {
            verify_request.min_context_slot = Some(Slot(vector.get("value").as_u64()));
        }
        "clock_slot" => {
            verify_request.clock.slot = vector.get("value").as_u64();
        }
        "request_target" => {
            verify_request.target_reserve = AccountId::new(vector.get("value").as_str());
        }
        "observation_slot" => {
            let context_slot = Slot(vector.get("value").as_u64());
            let observation = ConfirmedObservation::from_accounts(
                context_slot,
                roles.values().cloned().collect::<Vec<_>>(),
            )
            .unwrap();
            return verify_confirmed_position(&observation, &verify_request);
        }
        "remove_account" => {
            roles.remove(vector.get("role").as_str());
        }
        "remove_target_referrer" => {
            roles.remove(vector.get("role").as_str());
        }
        "set_owner" => {
            roles.get_mut(vector.get("role").as_str()).unwrap().owner =
                AccountId::new(vector.get("owner").as_str());
        }
        "truncate" => {
            let length = usize::try_from(vector.get("length").as_u64()).unwrap();
            roles
                .get_mut(vector.get("role").as_str())
                .unwrap()
                .data
                .truncate(length);
        }
        "set_slot" => {
            roles.get_mut(vector.get("role").as_str()).unwrap().slot =
                Some(Slot(vector.get("slot").as_u64()));
        }
        "patch" => {
            let account = roles.get_mut(vector.get("role").as_str()).unwrap();
            let offset = usize::try_from(vector.get("offset").as_u64()).unwrap();
            patch_bytes(
                &mut account.data,
                offset,
                &decode_hex(vector.get("hex").as_str()),
            );
        }
        "increment_u64" => {
            let account = roles.get_mut(vector.get("role").as_str()).unwrap();
            let offset = usize::try_from(vector.get("offset").as_u64()).unwrap();
            let value = u64::from_le_bytes(account.data[offset..offset + 8].try_into().unwrap());
            write_u64(&mut account.data, offset, value.wrapping_add(1));
        }
        "zero_range" => {
            let account = roles.get_mut(vector.get("role").as_str()).unwrap();
            let offset = usize::try_from(vector.get("offset").as_u64()).unwrap();
            let length = usize::try_from(vector.get("length").as_u64()).unwrap();
            account.data[offset..offset + length].fill(0);
        }
        "fail_account" => {
            let address = address_by_role(fixture, vector.get("role").as_str());
            let mut source = source_from_roles(&roles).with_failure(&address);
            return verify_position(&mut source, &verify_request);
        }
        other => panic!("unknown reject kind {other}"),
    }
    let mut source = source_from_roles(&roles);
    verify_position(&mut source, &verify_request)
}

fn verified_position(fixture: &Json, offset: u64, target_role: &str) -> VerifiedPosition {
    let roles = fixture_accounts_by_role(fixture);
    let mut source = source_from_roles(&roles);
    let request = request(
        fixture,
        clock(fixture, offset),
        target_role,
        target_role == "reserve_target",
    );
    verify_position(&mut source, &request).expect("verified position")
}

fn assert_error_label(result: Result<VerifiedPosition, WriteErrorCode>, label: &str) {
    match result {
        Ok(_) => panic!("{label}: expected rejection but verification succeeded"),
        Err(code) => {
            let expected = WriteErrorCode::from_code_str(label)
                .unwrap_or_else(|| panic!("unknown expected error code {label}"));
            assert_eq!(code, expected, "{label}: wrong rejection code");
        }
    }
}

#[test]
fn t11_verification_rejects_before_accept_evidence() {
    let fixture = common_fixture();
    let rejects = fixture.get("reject").as_arr();
    // Counterexamples first, in fixture order.
    for vector in rejects {
        let id = vector.get("id").as_str();
        let expected = vector.get("expected").as_str();
        let result = apply_reject(&fixture, vector);
        assert_error_label(result, expected);
        assert!(!id.is_empty());
    }
    assert!(!rejects.is_empty());

    // Accept evidence: verified position from scripted confirmed accounts.
    let roles = fixture_accounts_by_role(&fixture);
    let fixture_roles = fixture.get("roles");
    let base_request = request(&fixture, clock(&fixture, 0), "reserve_target", true);
    let source_accounts: Vec<ChainAccount> = roles.values().cloned().collect();
    let observation = ConfirmedObservation::from_accounts(slot(&fixture), source_accounts).unwrap();
    let verified = verify_confirmed_position(&observation, &base_request).unwrap();
    assert_eq!(verified.observed_slot, slot(&fixture));
    assert_eq!(verified.clock, clock(&fixture, 0));
    assert_eq!(
        verified.market_address.as_str(),
        fixture_roles.get("market").as_str()
    );
    assert_eq!(
        verified.obligation_address.as_str(),
        fixture_roles.get("obligation").as_str()
    );
    assert_eq!(
        verified.target_reserve.as_str(),
        address_by_role(&fixture, "reserve_target")
    );
    let expected_order: Vec<String> = fixture_roles
        .get("deposit_reserves")
        .as_arr()
        .iter()
        .chain(fixture_roles.get("borrow_reserves").as_arr().iter())
        .map(|item| item.as_str().to_string())
        .chain(std::iter::once(address_by_role(&fixture, "reserve_target")))
        .collect();
    let actual_order: Vec<String> = verified
        .reserves()
        .iter()
        .map(|entry| entry.address.clone())
        .collect();
    assert_eq!(actual_order, expected_order);
    assert_eq!(verified.obligation.deposits.len(), 2);
    assert_eq!(verified.obligation.borrows.len(), 2);
    let fixture_states = fixture_roles.get("referrer_states");
    assert_eq!(verified.referrer_states.len(), 3);
    for role in ["reserve_borrow_pad", "reserve_borrow_fee", "reserve_target"] {
        let state = verified
            .referrer_state(&address_by_role(&fixture, role))
            .unwrap_or_else(|| panic!("missing referrer state for {role}"));
        assert_eq!(state.address.to_string(), fixture_states.get(role).as_str());
        assert_eq!(
            state.referrer.to_string(),
            fixture_roles.get("referrer").as_str()
        );
    }
    let meta = verified
        .borrow_referrer_meta(address_by_role(&fixture, "reserve_target").as_str())
        .unwrap()
        .expect("target referrer state required");
    assert_eq!(
        meta.address().as_str(),
        fixture_states.get("reserve_target").as_str()
    );
    assert!(meta.is_writable());
    assert!(!meta.is_signer());

    // Same observation through the source trait path.
    let mut source = source_from_roles(&roles);
    let verified_from_source = verify_position(&mut source, &base_request).unwrap();
    assert_eq!(verified_from_source, verified);

    // Target reserve without a required referrer state does not fetch it, but
    // a borrow target helper still refuses to fabricate a missing meta.
    let mut roles_missing_target_state = roles.clone();
    let target_state_address = address_by_role(&fixture, "rts_target");
    roles_missing_target_state
        .retain(|_, account| account.address.as_str() != target_state_address);
    let mut source = source_from_roles(&roles_missing_target_state);
    let no_target_request = request(&fixture, clock(&fixture, 0), "reserve_target", false);
    let verified_without_target_state = verify_position(&mut source, &no_target_request).unwrap();
    assert_eq!(verified_without_target_state.referrer_states.len(), 2);
    assert_eq!(
        verified_without_target_state
            .borrow_referrer_meta(address_by_role(&fixture, "reserve_target").as_str())
            .unwrap_err(),
        WriteErrorCode::ContractViolation
    );

    // An obligation without a referrer needs no token states and borrow meta
    // stays an explicit placeholder decision (None).
    let mut roles_no_referrer = roles.clone();
    let obligation = roles_no_referrer.get_mut("obligation").unwrap();
    patch_bytes(&mut obligation.data, 2288, &[0u8; 32]);
    let mut source = source_from_roles(&roles_no_referrer);
    let verified_no_referrer = verify_position(&mut source, &base_request).unwrap();
    assert!(verified_no_referrer.referrer_states.is_empty());
    assert_eq!(
        verified_no_referrer
            .borrow_referrer_meta(address_by_role(&fixture, "reserve_target").as_str())
            .unwrap(),
        None
    );
}

#[test]
fn t11_refresh_prefix_referrer_padding_and_instruction_skeleton() {
    let fixture = common_fixture();
    let verified = verified_position(&fixture, 0, "reserve_target");
    let roles = fixture.get("roles");

    // Referrer state ordering: fee-taking borrow first, zero-take padding last,
    // even though the obligation's borrow order is padding then fee.
    let referrer_accounts = referrer_refresh_accounts(&verified).unwrap();
    assert_eq!(referrer_accounts.len(), 2);
    assert_eq!(
        referrer_accounts[0].address.to_string(),
        roles
            .get("referrer_states")
            .get("reserve_borrow_fee")
            .as_str()
    );
    assert_eq!(
        referrer_accounts[1].address.to_string(),
        roles
            .get("referrer_states")
            .get("reserve_borrow_pad")
            .as_str()
    );
    assert!(referrer_accounts[0].protocol_takes_fees);
    assert!(referrer_accounts[0].consumed);
    assert!(!referrer_accounts[1].protocol_takes_fees);
    assert!(!referrer_accounts[1].consumed);

    // Market referral fee off: ordering is unchanged but nothing is consumed.
    let mut roles_no_referral_fee = fixture_accounts_by_role(&fixture);
    patch_bytes(
        &mut roles_no_referral_fee.get_mut("market").unwrap().data,
        120,
        &0u16.to_le_bytes(),
    );
    let mut source = source_from_roles(&roles_no_referral_fee);
    let verified_no_referral_fee = verify_position(
        &mut source,
        &request(&fixture, clock(&fixture, 0), "reserve_target", true),
    )
    .unwrap();
    let no_referral_accounts = referrer_refresh_accounts(&verified_no_referral_fee).unwrap();
    assert_eq!(
        no_referral_accounts[0].address.to_string(),
        roles
            .get("referrer_states")
            .get("reserve_borrow_fee")
            .as_str()
    );
    assert_eq!(
        no_referral_accounts[1].address.to_string(),
        roles
            .get("referrer_states")
            .get("reserve_borrow_pad")
            .as_str()
    );
    assert!(no_referral_accounts[0].protocol_takes_fees);
    assert!(!no_referral_accounts[0].consumed);
    assert!(!no_referral_accounts[1].consumed);

    // Shared refresh prefix for a new target reserve: other reserves in
    // deposit-then-borrow order, target once, refreshObligation last.
    let prefix = build_position_prefix(&verified, Vec::new()).unwrap();
    let kinds: Vec<InstructionKind> = prefix
        .iter()
        .map(|instruction| instruction.kind())
        .collect();
    assert_eq!(
        kinds,
        vec![
            InstructionKind::ComputeBudget,
            InstructionKind::RefreshReserve,
            InstructionKind::RefreshReserve,
            InstructionKind::RefreshReserve,
            InstructionKind::RefreshReserve,
            InstructionKind::RefreshReserve,
            InstructionKind::RefreshObligation,
        ]
    );
    let refreshed_reserves: Vec<String> = prefix[1..6]
        .iter()
        .map(|instruction| instruction.accounts()[0].address().as_str().to_string())
        .collect();
    let mut expected_refreshed: Vec<String> = roles
        .get("deposit_reserves")
        .as_arr()
        .iter()
        .chain(roles.get("borrow_reserves").as_arr().iter())
        .map(|item| item.as_str().to_string())
        .collect();
    expected_refreshed.push(address_by_role(&fixture, "reserve_target"));
    assert_eq!(refreshed_reserves, expected_refreshed);
    let refresh_obligation = prefix.last().unwrap();
    let metas = refresh_obligation.accounts();
    let addresses: Vec<String> = metas
        .iter()
        .map(|meta| meta.address().as_str().to_string())
        .collect();
    let fixture_states = roles.get("referrer_states");
    assert_eq!(
        addresses,
        vec![
            roles.get("market").as_str().to_string(),
            roles.get("obligation").as_str().to_string(),
            address_by_role(&fixture, "reserve_dep1"),
            address_by_role(&fixture, "reserve_dep2"),
            address_by_role(&fixture, "reserve_borrow_pad"),
            address_by_role(&fixture, "reserve_borrow_fee"),
            fixture_states
                .get("reserve_borrow_fee")
                .as_str()
                .to_string(),
            fixture_states
                .get("reserve_borrow_pad")
                .as_str()
                .to_string(),
        ]
    );
    assert!(!metas[0].is_writable());
    assert!(metas[1].is_writable());
    assert!(metas[2..].iter().all(AccountMetaPlan::is_writable));

    // Existing target reserve is skipped in the "other reserves" loop and
    // refreshed exactly once after them; refreshObligation order never dedupes.
    let existing_verified = verified_position(&fixture, 0, "reserve_dep1");
    let existing_prefix = build_position_prefix(&existing_verified, Vec::new()).unwrap();
    let existing_refreshed: Vec<String> = existing_prefix[1..5]
        .iter()
        .map(|instruction| instruction.accounts()[0].address().as_str().to_string())
        .collect();
    assert_eq!(
        existing_refreshed,
        vec![
            address_by_role(&fixture, "reserve_dep2"),
            address_by_role(&fixture, "reserve_borrow_pad"),
            address_by_role(&fixture, "reserve_borrow_fee"),
            address_by_role(&fixture, "reserve_dep1"),
        ]
    );
    let existing_obligation_metas: Vec<String> = existing_prefix
        .last()
        .unwrap()
        .accounts()
        .iter()
        .map(|meta| meta.address().as_str().to_string())
        .collect();
    assert_eq!(
        existing_obligation_metas[2..6],
        [
            address_by_role(&fixture, "reserve_dep1"),
            address_by_role(&fixture, "reserve_dep2"),
            address_by_role(&fixture, "reserve_borrow_pad"),
            address_by_role(&fixture, "reserve_borrow_fee"),
        ]
    );

    // Single V2 instruction skeleton with pre-refresh init/ATA instructions.
    let pre_refresh = vec![
        InstructionPlan::new(
            InstructionKind::CreateAssociatedTokenAccount,
            AccountId::new(ata_program_text()),
            Vec::new(),
            vec![1],
        )
        .unwrap(),
    ];
    let main = InstructionPlan::new(
        InstructionKind::BorrowV2,
        AccountId::new(fixture.get("program_id").as_str()),
        Vec::new(),
        vec![1, 2, 3],
    )
    .unwrap();
    let instructions = build_single_v2_instructions(&verified, pre_refresh, main.clone()).unwrap();
    assert_eq!(instructions[0].kind(), InstructionKind::ComputeBudget);
    assert_eq!(
        instructions[1].kind(),
        InstructionKind::CreateAssociatedTokenAccount
    );
    assert_eq!(instructions.last().unwrap(), &main);
    validate_instruction_sequence(&instructions).unwrap();

    // Skeleton counterexamples.
    assert_eq!(
        validate_instruction_sequence(&instructions[1..]).unwrap_err(),
        WriteErrorCode::ContractViolation
    );
    let mut wrong_main = instructions.clone();
    *wrong_main.last_mut().unwrap() = InstructionPlan::new(
        InstructionKind::RefreshReserve,
        AccountId::new(fixture.get("program_id").as_str()),
        Vec::new(),
        Vec::new(),
    )
    .unwrap();
    assert_eq!(
        validate_instruction_sequence(&wrong_main).unwrap_err(),
        WriteErrorCode::ContractViolation
    );
    let mut extra_after_main = instructions.clone();
    extra_after_main.push(main.clone());
    assert_eq!(
        validate_instruction_sequence(&extra_after_main).unwrap_err(),
        WriteErrorCode::ContractViolation
    );
    let mut missing_refresh_obligation = instructions[..instructions.len() - 2].to_vec();
    missing_refresh_obligation.push(main.clone());
    assert_eq!(
        validate_instruction_sequence(&missing_refresh_obligation).unwrap_err(),
        WriteErrorCode::ContractViolation
    );
    let wrong_program_main = InstructionPlan::new(
        InstructionKind::BorrowV2,
        AccountId::new(ata_program_text()),
        Vec::new(),
        vec![1],
    )
    .unwrap();
    assert_eq!(
        build_single_v2_instructions(&verified, Vec::new(), wrong_program_main).unwrap_err(),
        WriteErrorCode::ContractViolation
    );
    let wrong_kind_main = InstructionPlan::new(
        InstructionKind::RefreshObligation,
        AccountId::new(fixture.get("program_id").as_str()),
        Vec::new(),
        Vec::new(),
    )
    .unwrap();
    assert_eq!(
        build_single_v2_instructions(&verified, Vec::new(), wrong_kind_main).unwrap_err(),
        WriteErrorCode::ContractViolation
    );

    // Missing reserves never get skipped; missing validated referrer states
    // reject instead of being fabricated.
    let mut missing_borrow_reserve = verified.clone();
    let fee_address = address_by_role(&fixture, "reserve_borrow_fee");
    missing_borrow_reserve
        .reserves
        .retain(|entry| entry.address != fee_address);
    assert_eq!(
        build_position_prefix(&missing_borrow_reserve, Vec::new()).unwrap_err(),
        WriteErrorCode::ReserveNotFound
    );
    let mut missing_target = verified.clone();
    let target_address = address_by_role(&fixture, "reserve_target");
    missing_target
        .reserves
        .retain(|entry| entry.address != target_address);
    assert_eq!(
        build_position_prefix(&missing_target, Vec::new()).unwrap_err(),
        WriteErrorCode::ReserveNotFound
    );
    let mut missing_state = verified.clone();
    let pad_address = address_by_role(&fixture, "reserve_borrow_pad");
    missing_state.referrer_states.remove(&pad_address);
    assert_eq!(
        build_position_prefix(&missing_state, Vec::new()).unwrap_err(),
        WriteErrorCode::ContractViolation
    );
}

#[test]
fn t11_refresh_health_interest_price_group_and_thresholds() {
    let fixture = common_fixture();
    let accept = fixture.get("accept");

    // Base refresh: no elapsed interest, full health expected values.
    let base_verified = verified_position(&fixture, 0, "reserve_target");
    let base_clock = clock(&fixture, 0);
    let base_observations = observations(&fixture, base_clock);
    let base_refresh = refresh_position(&base_verified, &base_observations).unwrap();
    let before = stored_health(&base_verified).unwrap();
    health_expected(&before, accept.get("base_refresh").get("health_before"));
    health_expected(
        &base_refresh.health_before,
        accept.get("base_refresh").get("health_before"),
    );
    health_expected(
        &base_refresh.health_after,
        accept.get("base_refresh").get("health_after"),
    );
    let limits = verified_reserve_limits(
        &base_verified,
        &address_by_role(&fixture, "reserve_borrow_fee"),
    )
    .unwrap();
    assert_eq!(limits.utilization_rate_sf, 1u128 << 59);
    assert_eq!(limits.current_borrow_rate_sf, (500u128 << 60) / 10_000);
    assert!(limits.remaining_borrow_capacity_sf > 0);

    // Interest refresh: 100000 elapsed slots accrue both borrows using the
    // vendored compound/curve rules and update health after exactly.
    let interest_offset = accept
        .get("interest_refresh")
        .get("clock_offset_slots")
        .as_u64();
    let interest_verified = verified_position(&fixture, interest_offset, "reserve_target");
    let interest_clock = clock(&fixture, interest_offset);
    let interest_obs = observations(&fixture, interest_clock);
    let interest_refresh = refresh_position(&interest_verified, &interest_obs).unwrap();
    let expected_interest = accept.get("interest_refresh");
    let pad_address = address_by_role(&fixture, "reserve_borrow_pad");
    let fee_address = address_by_role(&fixture, "reserve_borrow_fee");
    let pad_borrow = interest_refresh
        .obligation
        .borrows
        .iter()
        .find(|borrow| borrow.reserve == pad_address)
        .unwrap();
    let fee_borrow = interest_refresh
        .obligation
        .borrows
        .iter()
        .find(|borrow| borrow.reserve == fee_address)
        .unwrap();
    assert_eq!(
        pad_borrow.borrowed_amount_sf,
        expected_interest
            .get("borrow_pad_borrowed_amount_sf")
            .as_u128()
    );
    assert_eq!(
        fee_borrow.borrowed_amount_sf,
        expected_interest
            .get("borrow_fee_borrowed_amount_sf")
            .as_u128()
    );
    let expected_limbs: [u64; 4] = core::array::from_fn(|index| {
        expected_interest
            .get("borrow_pad_cumulative_limbs")
            .as_arr()[index]
            .as_u64()
    });
    let pad_reserve = interest_refresh
        .reserves
        .iter()
        .find(|entry| entry.address == pad_address)
        .unwrap();
    assert_eq!(
        pad_reserve
            .reserve
            .cumulative_borrow_rate_sf
            .value()
            .to_u128(),
        Some(to_u128_limbs(expected_limbs))
    );
    health_expected(
        &interest_refresh.health_after,
        expected_interest.get("health_after"),
    );
    assert!(
        interest_refresh
            .health_after
            .borrow_factor_adjusted_debt_value_sf
            > base_refresh
                .health_after
                .borrow_factor_adjusted_debt_value_sf
    );

    // Price/age/emergency/oracle counterexamples before accepted refresh.
    let mut stale_obs = base_observations.clone();
    for list in stale_obs.values_mut() {
        list[0].price.timestamp -= 61;
    }
    assert_eq!(
        refresh_position(&base_verified, &stale_obs).unwrap_err(),
        RiskError::PriceNotValid
    );
    let mut unavailable_obs = base_observations.clone();
    for list in unavailable_obs.values_mut() {
        list[0].price.available = false;
    }
    assert_eq!(
        refresh_position(&base_verified, &unavailable_obs).unwrap_err(),
        RiskError::PriceNotValid
    );
    let empty_obs = BTreeMap::new();
    assert_eq!(
        refresh_position(&base_verified, &empty_obs).unwrap_err(),
        RiskError::InvalidOracleConfig
    );
    let mut emergency_roles = fixture_accounts_by_role(&fixture);
    patch_bytes(
        &mut emergency_roles.get_mut("reserve_target").unwrap().data,
        4864,
        &[1],
    );
    let mut source = source_from_roles(&emergency_roles);
    assert_eq!(
        verify_position(
            &mut source,
            &request(&fixture, base_clock, "reserve_target", true)
        )
        .unwrap_err(),
        WriteErrorCode::ReserveEmergencyMode
    );

    // Elevation group rules: group LTV/threshold applies and limits are
    // checked; two borrow reserves inside one group reject.
    let mut group_roles = fixture_accounts_by_role(&fixture);
    let group_patches = accept.get("elevation_group_accept").get("patches").as_arr();
    for patch in group_patches {
        let role = patch.get("role").as_str();
        let offset = usize::try_from(patch.get("offset").as_u64()).unwrap();
        let bytes = decode_hex(patch.get("hex").as_str());
        patch_bytes(&mut group_roles.get_mut(role).unwrap().data, offset, &bytes);
    }
    let mut source = source_from_roles(&group_roles);
    let group_verified = verify_position(
        &mut source,
        &request(&fixture, base_clock, "reserve_target", true),
    )
    .unwrap();
    let group_refresh = refresh_position(&group_verified, &base_observations).unwrap();
    health_expected(
        &group_refresh.health_after,
        accept.get("elevation_group_accept").get("health_after"),
    );
    let group = group_refresh.elevation_group.expect("elevation group");
    assert_eq!(group.id, 1);
    assert_eq!(group.ltv_pct, 85);
    assert_eq!(group.liquidation_threshold_pct, 90);

    // Two borrows with an elevation group must reject: the second borrow is
    // not the group's configured debt reserve.
    let mut two_borrow_group_roles = fixture_accounts_by_role(&fixture);
    patch_bytes(
        &mut two_borrow_group_roles.get_mut("obligation").unwrap().data,
        2285,
        &[1],
    );
    let mut source = source_from_roles(&two_borrow_group_roles);
    let two_borrow_group = verify_position(
        &mut source,
        &request(&fixture, base_clock, "reserve_target", true),
    )
    .unwrap();
    let two_borrow_refresh = refresh_position(&two_borrow_group, &base_observations).unwrap_err();
    assert_eq!(
        two_borrow_refresh,
        RiskError::ElevationGroupHasAnotherDebtReserve
    );

    // Threshold equality cases at the primitive boundary: borrow equality
    // passes LTV equality, liabilities equality rejects; withdraw LTV equality
    // with unhealthy rejects (non-zero LTV).
    let scale = 1u128 << 60;
    assert!(
        position_policy::check_post_borrow_invariants(scale, scale - 1, scale, scale, scale, 0)
            .is_ok()
    );
    assert_eq!(
        position_policy::check_post_borrow_invariants(scale, scale, scale, scale, scale, 0)
            .unwrap_err(),
        position_policy::BorrowRiskRejection::LiabilitiesBiggerThanAssets
    );
    assert!(
        position_policy::check_post_withdraw_invariants(scale, scale + 1, scale - 1, scale).is_ok()
    );
    assert_eq!(
        position_policy::check_post_withdraw_invariants(scale, scale, scale - 1, scale)
            .unwrap_err(),
        position_policy::WithdrawRiskRejection::WorseLtvThanUnhealthyLtv
    );
    // Keep the raw fixed ratio helper checked without relying on floats.
    let ratio = FixedRatio {
        numerator: 1,
        denominator: 2,
        bits: scale / 2,
    };
    assert_eq!(ratio.as_fraction_string(), "1/2");
    assert_eq!(PriceStatusFlags::ALL_CHECKS.bits(), 0x3f);
    // Silence unused AccountMetaPlan import via a real meta check above.
    let _: Option<AccountMetaPlan> = None;
    let _: Option<Pubkey> = None;
}

fn to_u128_limbs(limbs: [u64; 4]) -> u128 {
    u128::from(limbs[0]) | (u128::from(limbs[1]) << 64)
}

// ---------------------------------------------------------------------------
// T24 simulation evidence and same-call readback validation.
// ---------------------------------------------------------------------------

use std::collections::VecDeque;

use position_core::{
    AccountLifecycle, SimulationEvidence, describe_post_accounts, validate_simulation,
};
use position_support::ScriptedAccounts;
use position_support::rpc::{KlendAccountSource, ScanPage};
use sha2::{Digest, Sha256};
use uniclaviger_data::position::{
    LiquidityN, PositionAccountSnapshot, PositionAction, PositionChainContext,
    PositionCompletenessEvidence, PositionDepositQuote, PositionFeeBreakdown, PositionPlan,
    PositionPolicy, PositionQuote, PositionRisk, PositionRiskValues, PositionSnapshot,
    PositionTargetView, PositionTaskResult, SimulatedAccountDiff, SimulationReceipt,
};
use uniclaviger_data::shapes::{ExactDecimal, Network, Scope, Timestamp};
use uniclaviger_data::write::{
    FeeBound, MessageDigest, QuoteBounds, RentBound, RentEstimate, SimulationOutcome,
    UnsignedMessage,
};

fn token_program_bytes() -> [u8; 32] {
    [
        6, 221, 246, 225, 215, 101, 161, 147, 217, 203, 225, 70, 206, 235, 121, 172, 28, 180, 133,
        237, 95, 91, 55, 145, 58, 140, 245, 133, 126, 255, 0, 169,
    ]
}

fn token_program_text() -> String {
    Pubkey::new_from_array(token_program_bytes()).to_string()
}

fn t24_derive_ata(wallet: &str, mint: &str) -> String {
    let program = ata_program_text().parse::<Pubkey>().unwrap();
    Pubkey::find_program_address(
        &[
            wallet.parse::<Pubkey>().unwrap().as_ref(),
            token_program_bytes().as_ref(),
            mint.parse::<Pubkey>().unwrap().as_ref(),
        ],
        &program,
    )
    .0
    .to_string()
}

fn t24_token_data(mint: &str, token_owner: &str, amount: u64) -> Vec<u8> {
    let mut data = vec![0u8; 165];
    position_support::write_pubkey_text(&mut data, 0, mint);
    position_support::write_pubkey_text(&mut data, 32, token_owner);
    write_u64(&mut data, 64, amount);
    data[108] = 1;
    data
}

fn t24_token_account(
    address: &str,
    mint: &str,
    token_owner: &str,
    amount: u64,
    slot: Slot,
) -> ChainAccount {
    ChainAccount {
        address: AccountId::new(address),
        owner: AccountId::new(token_program_text()),
        data: t24_token_data(mint, token_owner, amount),
        slot: Some(slot),
    }
}

fn t24_snapshot(
    accounts: &BTreeMap<String, ChainAccount>,
    wallet: &str,
    market: &str,
    obligation: Option<&str>,
    target_reserve: &str,
    slot: u64,
) -> PositionSnapshot {
    let scope = Scope::new("t24-sim-evidence", Network::MainnetBeta);
    let genesis = AccountId::new("11111111111111111111111111111111");
    let chain = PositionChainContext::new(
        Network::MainnetBeta,
        genesis,
        Slot(slot),
        None,
        None,
        Timestamp::from_millis(slot as i64 * 1000),
    )
    .unwrap();
    let list: Vec<PositionAccountSnapshot> = accounts
        .values()
        .map(|account| {
            PositionAccountSnapshot::new(
                account.address.clone(),
                account.owner.clone(),
                1_000_000,
                account.data.clone(),
            )
            .unwrap()
        })
        .collect();
    let evidence = PositionCompletenessEvidence::new(
        AccountId::new(klend_program_text()),
        Slot(slot),
        1,
        u32::try_from(list.len()).unwrap(),
        true,
        true,
    )
    .unwrap();
    PositionSnapshot::new(
        scope,
        chain,
        evidence,
        WalletAddress::parse(wallet).unwrap(),
        AccountId::new(market),
        obligation.map(AccountId::new),
        AccountId::new(target_reserve),
        list,
    )
    .unwrap()
}

fn t24_zero() -> ExactDecimal {
    ExactDecimal::parse("0").unwrap()
}

fn t24_zero_risk() -> PositionRiskValues {
    PositionRiskValues::new(
        t24_zero(),
        t24_zero(),
        t24_zero(),
        t24_zero(),
        t24_zero(),
        t24_zero(),
        Some(t24_zero()),
        None,
        Some(t24_zero()),
        Some(t24_zero()),
        None,
    )
    .unwrap()
}

fn t24_to_position_plan(
    deposit: position_deposit::DepositPlan,
    scope: Scope,
    wallet: WalletAddress,
    policy: PositionPolicy,
) -> PositionPlan {
    let actual = deposit.quote.actual_liquidity;
    let bounds = deposit
        .quote
        .bounds
        .unwrap_or_else(|| QuoteBounds::new(actual, actual).unwrap());
    let before = PositionTargetView::new(
        deposit.quote.previous_collateral,
        t24_zero(),
        Some(deposit.quote.source_balance_before),
    )
    .unwrap();
    let after = PositionTargetView::new(
        deposit.quote.resulting_collateral,
        t24_zero(),
        Some(deposit.quote.source_balance_after),
    )
    .unwrap();
    let fees = PositionFeeBreakdown::new(None, deposit.total_rent_lamports, 0, 0, 0, 0).unwrap();
    let quote = PositionDepositQuote::new(
        deposit.quote.requested_liquidity,
        deposit.quote.actual_liquidity,
        deposit.quote.minted_collateral,
        deposit.quote.liquidity_decimals,
        deposit.quote.collateral_decimals,
        bounds,
        before,
        after,
        fees,
    )
    .unwrap();
    let risk = PositionRisk::new(t24_zero_risk(), t24_zero_risk());
    PositionPlan::new(
        scope,
        wallet.clone(),
        wallet.clone(),
        wallet,
        deposit.market,
        Some(deposit.obligation),
        deposit.reserve,
        deposit.liquidity_mint,
        PositionAction::Deposit(LiquidityN::new(deposit.quote.requested_liquidity).unwrap()),
        deposit.resolution,
        deposit.instructions,
        deposit.compute_unit_limit,
        deposit.rent,
        deposit.requires_ata_creation,
        PositionQuote::Deposit(quote),
        risk,
        policy,
    )
    .unwrap()
}

fn t24_policy() -> PositionPolicy {
    PositionPolicy::new(
        FeeBound::new(5_000).unwrap(),
        RentBound::new(10_000_000).unwrap(),
    )
    .unwrap()
}

fn t24_rent_context(fixture: &Json, slot: Slot) -> position_deposit::DepositRentContext {
    let rent = fixture.get("rent");
    position_deposit::DepositRentContext {
        wallet_sol_balance: Some(10_000_000_000),
        user_metadata_rent: Some(
            RentEstimate::new(
                rent.get("user_metadata").get("lamports").as_u64(),
                rent.get("user_metadata").get("bytes").as_u32(),
                slot,
            )
            .unwrap(),
        ),
        obligation_rent: Some(
            RentEstimate::new(
                rent.get("obligation").get("lamports").as_u64(),
                rent.get("obligation").get("bytes").as_u32(),
                slot,
            )
            .unwrap(),
        ),
        rent_bound: RentBound::new(10_000_000).unwrap(),
    }
}

struct T24Source {
    accounts: BTreeMap<String, ChainAccount>,
    pages: VecDeque<ScanPage>,
}

impl KlendAccountSource for T24Source {
    fn scan_program_accounts(
        &mut self,
        _query: &position_support::rpc::AccountScanQuery,
    ) -> ScanPage {
        self.pages.pop_front().unwrap_or(ScanPage::Failed {
            reason: uniclaviger_data::contracts::StopReason::SourceFailed,
            context_slot: None,
        })
    }

    fn get_account(&mut self, address: &AccountId) -> position_support::rpc::AccountResponse {
        match self.accounts.get(address.as_str()) {
            Some(account) => position_support::rpc::AccountResponse::Found(account.clone()),
            None => position_support::rpc::AccountResponse::NotFound { context_slot: None },
        }
    }
}

fn t24_existing_deposit_plan() -> (PositionSnapshot, PositionPlan, Slot) {
    let common = common_fixture();
    let deposit_fixture =
        position_support::load_json("../../../fixtures/klend/position/deposit.json");
    let roles = common.get("roles");
    let slot = Slot(common.get("slot").as_u64());
    let wallet = roles.get("wallet").as_str();
    let market = roles.get("market").as_str();
    let obligation = roles.get("obligation").as_str();
    let target_reserve = address_by_role(&common, "reserve_dep1");
    let mint = roles.get("mints").get("reserve_dep1").as_str();
    let role_accounts = fixture_accounts_by_role(&common);
    let reserve_account = role_accounts.get("reserve_dep1").unwrap();
    let decoded = layout::decode_reserve(&reserve_account.data).unwrap();
    let supply_vault = decoded.supply_vault.clone();
    let mut accounts: BTreeMap<String, ChainAccount> = role_accounts
        .values()
        .map(|account| (account.address.as_str().to_string(), account.clone()))
        .collect();
    let ata = t24_derive_ata(wallet, mint);
    let source = t24_token_account(&ata, mint, wallet, 10_000_000, slot);
    accounts.insert(ata.clone(), source.clone());
    accounts.entry(supply_vault.clone()).or_insert_with(|| {
        t24_token_account(
            &supply_vault,
            mint,
            &Pubkey::new_from_array([5u8; 32]).to_string(),
            5_000_000,
            slot,
        )
    });
    let request = PositionVerifyRequest {
        program_id: AccountId::new(klend_program_text()),
        market: AccountId::new(market),
        wallet: WalletAddress::parse(wallet).unwrap(),
        obligation: AccountId::new(obligation),
        target_reserve: AccountId::new(&target_reserve),
        observed_slot: slot,
        min_context_slot: Some(slot),
        clock: ChainClock {
            slot: slot.get(),
            unix_timestamp: common.get("unix_timestamp").as_u64(),
        },
        target_requires_referrer_state: false,
    };
    let mut source_accounts = ScriptedAccounts::new(accounts.clone());
    let verified = verify_position(&mut source_accounts, &request).unwrap();
    let plan_request = position_deposit::DepositPlanRequest {
        requested_liquidity: 100_000,
        source_liquidity: source,
        rent: t24_rent_context(&deposit_fixture, slot),
        quote_bounds: None,
    };
    let deposit_plan = position_deposit::plan_deposit(
        &position_deposit::VerifiedDepositPosition::Existing(verified),
        &plan_request,
    )
    .unwrap();
    let plan = t24_to_position_plan(
        deposit_plan,
        Scope::new("t24-sim-evidence", Network::MainnetBeta),
        WalletAddress::parse(wallet).unwrap(),
        t24_policy(),
    );
    let snapshot = t24_snapshot(
        &accounts,
        wallet,
        market,
        Some(obligation),
        &target_reserve,
        slot.get(),
    );
    (snapshot, plan, slot)
}

fn t24_create_deposit_plan() -> (PositionSnapshot, PositionPlan, Slot) {
    let common = common_fixture();
    let deposit_fixture =
        position_support::load_json("../../../fixtures/klend/position/deposit.json");
    let common_slot = Slot(common.get("slot").as_u64());
    let fixture_roles = deposit_fixture.get("roles");
    let new_wallet = fixture_roles.get("new_wallet").as_str();
    let market = fixture_roles.get("market").as_str();
    let target_reserve = fixture_roles.get("target_reserve").as_str();
    let mint = fixture_roles.get("mint").as_str();
    let role_accounts = fixture_accounts_by_role(&common);
    let mut accounts = BTreeMap::new();
    for role in ["market", "reserve_target"] {
        let account = role_accounts.get(role).unwrap().clone();
        accounts.insert(account.address.as_str().to_string(), account);
    }
    let reserve_account = accounts
        .get(
            &role_accounts
                .get("reserve_target")
                .unwrap()
                .address
                .as_str()
                .to_string(),
        )
        .unwrap();
    let decoded = layout::decode_reserve(&reserve_account.data).unwrap();
    let supply_vault = decoded.supply_vault.clone();
    accounts.insert(
        supply_vault.clone(),
        t24_token_account(
            &supply_vault,
            mint,
            &Pubkey::new_from_array([5u8; 32]).to_string(),
            5_000_000,
            common_slot,
        ),
    );
    let requested = deposit_fixture
        .get("accept")
        .get("create_missing_metadata")
        .get("requested_liquidity")
        .as_u64();
    let ata = t24_derive_ata(new_wallet, mint);
    let source = t24_token_account(&ata, mint, new_wallet, requested, common_slot);
    accounts.insert(ata.clone(), source.clone());
    let empty_page = ScanPage::Page {
        accounts: Vec::new(),
        next_cursor: None,
        context_slot: Some(common_slot),
    };
    let mut source_accounts = T24Source {
        accounts: accounts.clone(),
        pages: VecDeque::from([empty_page]),
    };
    let discovery_request = position_deposit::DepositDiscoveryRequest {
        program_id: AccountId::new(klend_program_text()),
        wallet: WalletAddress::parse(new_wallet).unwrap(),
        market: AccountId::new(market),
        target_reserve: AccountId::new(target_reserve),
        requested_obligation: None,
        observed_slot: common_slot,
        min_context_slot: Some(common_slot),
        clock: ChainClock {
            slot: common_slot.get(),
            unix_timestamp: common.get("unix_timestamp").as_u64(),
        },
    };
    let discovered =
        position_deposit::discover_deposit_position(&mut source_accounts, &discovery_request)
            .unwrap();
    let plan_request = position_deposit::DepositPlanRequest {
        requested_liquidity: requested,
        source_liquidity: source,
        rent: t24_rent_context(&deposit_fixture, common_slot),
        quote_bounds: None,
    };
    let deposit_plan = position_deposit::plan_deposit(&discovered, &plan_request).unwrap();
    let plan = t24_to_position_plan(
        deposit_plan,
        Scope::new("t24-sim-evidence", Network::MainnetBeta),
        WalletAddress::parse(new_wallet).unwrap(),
        t24_policy(),
    );
    let snapshot = t24_snapshot(
        &accounts,
        new_wallet,
        market,
        None,
        target_reserve,
        common_slot.get(),
    );
    (snapshot, plan, common_slot)
}

fn t24_obligation_template() -> Vec<u8> {
    let common = common_fixture();
    fixture_accounts_by_role(&common)
        .get("obligation")
        .unwrap()
        .data
        .clone()
}

fn t24_patch_obligation(
    data: &mut [u8],
    obligation: &position_core::ObligationExpectation,
    slot: u64,
) {
    // last_update: stale=0, slot and timestamp.
    data[24] = 0;
    write_u64(data, 16, slot);
    data[28..32].copy_from_slice(&2_000_000_000u32.to_le_bytes());
    position_support::write_pubkey_text(data, 32, obligation.market());
    position_support::write_pubkey_text(data, 64, obligation.wallet());
    data[2760..2792].fill(0);
    // Find or allocate the target deposit slot, then set its exact cToken amount.
    let target = obligation.target_reserve().parse::<Pubkey>().unwrap();
    let mut chosen = None;
    for index in 0..8usize {
        let base = 96 + index * 136;
        if &data[base..base + 32] == target.as_ref() {
            chosen = Some(base);
            break;
        }
        if data[base..base + 32].iter().all(|byte| *byte == 0) && chosen.is_none() {
            chosen = Some(base);
        }
    }
    let base = chosen.expect("obligation deposit slot");
    data[base..base + 32].copy_from_slice(target.as_ref());
    write_u64(data, base + 32, obligation.expected_collateral());
}

fn t24_build_diffs(evidence: &SimulationEvidence, receipt_slot: Slot) -> Vec<SimulatedAccountDiff> {
    let mut diffs = Vec::new();
    for expectation in evidence.accounts() {
        let before = expectation.before();
        let (owner, lamports_before, data_before) = match before {
            Some(before) => (
                before.owner().clone(),
                before.lamports(),
                before.data().to_vec(),
            ),
            None => (expectation.owner().clone(), 0, Vec::new()),
        };
        let closed = expectation.lifecycle() == AccountLifecycle::Closed;
        let (after_lamports, after_data) = if closed {
            (0, Vec::new())
        } else if let Some(token) = expectation.token() {
            let lamports = before.map_or_else(
                || expectation.min_lamports_after().unwrap_or(1_000_000),
                PositionAccountSnapshot::lamports,
            );
            let amount = match (before, token.balance_after()) {
                (_, Some(expected)) => expected,
                (Some(before), None) => {
                    u64::from_le_bytes(before.data()[64..72].try_into().unwrap())
                }
                (None, None) => 0,
            };
            let mut data = match before {
                Some(before) => before.data().to_vec(),
                None => t24_token_data(token.mint(), token.token_owner(), 0),
            };
            write_u64(&mut data, 64, amount);
            (lamports, data)
        } else if let Some(obligation) = expectation.obligation() {
            let lamports = before.map_or_else(
                || expectation.min_lamports_after().unwrap_or(3_000_000),
                PositionAccountSnapshot::lamports,
            );
            let mut data = match before {
                Some(before) => before.data().to_vec(),
                None => t24_obligation_template(),
            };
            if before.is_none() {
                data[96..96 + 8 * 136].fill(0);
                data[1208..1208 + 8 * 200].fill(0);
            }
            t24_patch_obligation(&mut data, obligation, receipt_slot.get());
            (lamports, data)
        } else if expectation.is_metadata() {
            (
                expectation.min_lamports_after().unwrap_or(1_000_000),
                vec![7u8; 1_032],
            )
        } else {
            // Refreshed reserve: progress last_update_slot and timestamp.
            let mut data = data_before.clone();
            let timestamp = u32::from_le_bytes(data[28..32].try_into().unwrap());
            data[24] = 0;
            write_u64(&mut data, 16, receipt_slot.get());
            data[28..32].copy_from_slice(&timestamp.wrapping_add(1).to_le_bytes());
            (lamports_before, data)
        };
        diffs.push(
            SimulatedAccountDiff::new(
                expectation.address().clone(),
                owner,
                lamports_before,
                after_lamports,
                data_before,
                after_data,
            )
            .unwrap(),
        );
    }
    diffs
}

fn t24_message() -> (UnsignedMessage, MessageDigest) {
    let message = UnsignedMessage::new(vec![0x80, 1, 2, 3, 4, 5]).unwrap();
    let digest: [u8; 32] = Sha256::digest(message.bytes()).into();
    (message, MessageDigest::from_bytes(digest))
}

fn t24_receipt(
    _evidence: &SimulationEvidence,
    slot: Slot,
    diffs: Vec<SimulatedAccountDiff>,
) -> SimulationReceipt {
    let (message, digest) = t24_message();
    SimulationReceipt::new(
        message,
        digest,
        slot,
        SimulationOutcome::passed(Some(12_345)),
        diffs,
    )
    .unwrap()
}

fn t24_expect_failure<T: std::fmt::Debug>(result: PositionTaskResult<T>, expected_code: &str) {
    match result {
        PositionTaskResult::Completed(value) => {
            panic!("expected failure {expected_code}, got completion {value:?}")
        }
        PositionTaskResult::Failed(failure) => {
            assert_eq!(failure.code(), expected_code, "wrong fixed failure code");
        }
    }
}

fn t24_replace_diff(
    diffs: &mut Vec<SimulatedAccountDiff>,
    address: &AccountId,
    f: impl FnOnce(&SimulatedAccountDiff) -> (u64, u64, Vec<u8>, Vec<u8>, AccountId),
) {
    let index = diffs
        .iter()
        .position(|diff| diff.address() == address)
        .expect("diff address present");
    let old = &diffs[index];
    let (before, after, before_data, after_data, owner) = f(old);
    diffs[index] = SimulatedAccountDiff::new(
        old.address().clone(),
        owner,
        before,
        after,
        before_data,
        after_data,
    )
    .unwrap();
}

#[test]
fn t24_evidence_rejects_insufficient_and_mismatched_readback_before_accepting() {
    assert!(
        position_core::describe_post_accounts_flow::SPEC
            .open
            .is_empty()
    );
    assert!(
        position_core::validate_simulation_flow::SPEC
            .open
            .is_empty()
    );
    assert_eq!(
        position_core::describe_post_accounts_flow::State::Accepted
            .step(position_core::describe_post_accounts_flow::Event::Derived),
        None
    );
    assert_eq!(
        position_core::validate_simulation_flow::State::Accepted
            .step(position_core::validate_simulation_flow::Event::Verified),
        None
    );
    let (snapshot, plan, base_slot) = t24_existing_deposit_plan();
    let review_slot = Slot(base_slot.get() + 2);
    let blockhash_slot = Slot(base_slot.get() + 3);
    let evidence = describe_post_accounts(&plan, &snapshot, Some(review_slot), blockhash_slot)
        .completed()
        .expect("simulation evidence");
    assert_eq!(evidence.minimum_slot(), blockhash_slot);
    let required = evidence
        .required_post_accounts()
        .completed()
        .expect("post account request snapshots");
    assert!(required.len() >= 4);
    assert!(evidence.addresses().iter().any(|a| a == plan.reserve()));
    assert!(
        evidence
            .addresses()
            .iter()
            .any(|a| Some(a) == plan.obligation())
    );

    // Counterexample: minimum floor calculation never accepts zero slots.
    let bad_floor = describe_post_accounts(&plan, &snapshot, Some(Slot(0)), blockhash_slot);
    t24_expect_failure(bad_floor, "ContractViolation");
    let bad_blockhash = describe_post_accounts(&plan, &snapshot, Some(review_slot), Slot(0));
    t24_expect_failure(bad_blockhash, "ContractViolation");
    assert!(position_core::simulation_floor(Slot(0), Slot(0), Some(Slot(1)), Slot(2)).is_err());
    assert!(position_core::simulation_floor(Slot(1), Slot(0), Some(Slot(0)), Slot(2)).is_err());
    assert!(position_core::simulation_floor(Slot(1), Slot(0), Some(Slot(2)), Slot(0)).is_err());
    assert_eq!(
        position_core::simulation_floor(Slot(100), Slot(0), Some(Slot(120)), Slot(130)).unwrap(),
        Slot(130)
    );
    assert_eq!(
        position_core::simulation_floor(Slot(100), Slot(0), None, Slot(120)).unwrap(),
        Slot(120)
    );

    let receipt_slot = Slot(base_slot.get() + 5);
    let valid_diffs = t24_build_diffs(&evidence, receipt_slot);
    let valid_receipt = t24_receipt(&evidence, receipt_slot, valid_diffs.clone());

    // Counterexample: err=null with empty evidence is still rejected.
    let empty = t24_receipt(&evidence, receipt_slot, Vec::new());
    t24_expect_failure(validate_simulation(&evidence, &empty), "SimulationFailed");

    // Counterexample: missing one required post account.
    let mut missing = valid_diffs.clone();
    missing.pop();
    t24_expect_failure(
        validate_simulation(&evidence, &t24_receipt(&evidence, receipt_slot, missing)),
        "SimulationFailed",
    );

    // Counterexample: extra account not derived as required.
    let mut extra = valid_diffs.clone();
    let stray = AccountId::new(Pubkey::new_from_array([42u8; 32]).to_string());
    extra.push(
        SimulatedAccountDiff::new(
            stray,
            AccountId::new(klend_program_text()),
            1,
            1,
            vec![1],
            vec![1],
        )
        .unwrap(),
    );
    t24_expect_failure(
        validate_simulation(&evidence, &t24_receipt(&evidence, receipt_slot, extra)),
        "SimulationFailed",
    );

    // Counterexample: before values disagree with the confirmed snapshot.
    let obligation_address = evidence.obligation_address().clone();
    let mut wrong_before = valid_diffs.clone();
    t24_replace_diff(&mut wrong_before, &obligation_address, |old| {
        (
            old.lamports_before().saturating_add(1),
            old.lamports_after(),
            old.data_before().to_vec(),
            old.data_after().to_vec(),
            old.owner().clone(),
        )
    });
    t24_expect_failure(
        validate_simulation(
            &evidence,
            &t24_receipt(&evidence, receipt_slot, wrong_before),
        ),
        "SimulationFailed",
    );

    // Counterexample: token account delta is wrong.
    let token_account = evidence
        .accounts()
        .iter()
        .find(|account| {
            account
                .token()
                .is_some_and(|token| token.balance_after().is_some())
                && account.lifecycle() == AccountLifecycle::Existing
                && account
                    .before()
                    .is_some_and(|before| !before.data().is_empty())
        })
        .expect("token expectation")
        .address()
        .clone();
    let mut wrong_delta = valid_diffs.clone();
    t24_replace_diff(&mut wrong_delta, &token_account, |old| {
        let mut data = old.data_after().to_vec();
        let amount = u64::from_le_bytes(data[64..72].try_into().unwrap());
        write_u64(&mut data, 64, amount.saturating_add(1));
        (
            old.lamports_before(),
            old.lamports_after(),
            old.data_before().to_vec(),
            data,
            old.owner().clone(),
        )
    });
    t24_expect_failure(
        validate_simulation(
            &evidence,
            &t24_receipt(&evidence, receipt_slot, wrong_delta),
        ),
        "SimulationFailed",
    );

    // Counterexample: obligation target collateral delta is wrong.
    let mut wrong_collateral = valid_diffs.clone();
    t24_replace_diff(&mut wrong_collateral, &obligation_address, |old| {
        let mut data = old.data_after().to_vec();
        let obligation = evidence
            .account(&obligation_address)
            .and_then(|account| account.obligation())
            .unwrap();
        let target = obligation.target_reserve().parse::<Pubkey>().unwrap();
        for index in 0..8usize {
            let base = 96 + index * 136;
            if &data[base..base + 32] == target.as_ref() {
                write_u64(
                    &mut data,
                    base + 32,
                    obligation.expected_collateral().saturating_add(1),
                );
                break;
            }
        }
        (
            old.lamports_before(),
            old.lamports_after(),
            old.data_before().to_vec(),
            data,
            old.owner().clone(),
        )
    });
    t24_expect_failure(
        validate_simulation(
            &evidence,
            &t24_receipt(&evidence, receipt_slot, wrong_collateral),
        ),
        "SimulationFailed",
    );

    // Counterexample: obligation metadata goes backwards (regression).
    let mut regression = valid_diffs.clone();
    t24_replace_diff(&mut regression, &obligation_address, |old| {
        let mut data = old.data_after().to_vec();
        write_u64(&mut data, 16, base_slot.get().saturating_sub(1));
        (
            old.lamports_before(),
            old.lamports_after(),
            old.data_before().to_vec(),
            data,
            old.owner().clone(),
        )
    });
    t24_expect_failure(
        validate_simulation(&evidence, &t24_receipt(&evidence, receipt_slot, regression)),
        "SimulationFailed",
    );

    // Counterexample: refreshed reserve metadata goes backwards.
    let reserve_address = plan.reserve().clone();
    let mut reserve_regression = valid_diffs.clone();
    t24_replace_diff(&mut reserve_regression, &reserve_address, |old| {
        let mut data = old.data_after().to_vec();
        write_u64(&mut data, 16, base_slot.get().saturating_sub(1));
        (
            old.lamports_before(),
            old.lamports_after(),
            old.data_before().to_vec(),
            data,
            old.owner().clone(),
        )
    });
    t24_expect_failure(
        validate_simulation(
            &evidence,
            &t24_receipt(&evidence, receipt_slot, reserve_regression),
        ),
        "SimulationFailed",
    );

    // Counterexample: an existing account unexpectedly closes.
    let mut unexpected_close = valid_diffs.clone();
    t24_replace_diff(&mut unexpected_close, &token_account, |old| {
        (
            old.lamports_before(),
            0,
            old.data_before().to_vec(),
            Vec::new(),
            old.owner().clone(),
        )
    });
    t24_expect_failure(
        validate_simulation(
            &evidence,
            &t24_receipt(&evidence, receipt_slot, unexpected_close),
        ),
        "SimulationFailed",
    );

    // Counterexample: receipt slot is earlier than the newest floor.
    let early_slot = Slot(evidence.minimum_slot().get() - 1);
    let early = t24_receipt(
        &evidence,
        early_slot,
        t24_build_diffs(&evidence, early_slot),
    );
    t24_expect_failure(validate_simulation(&evidence, &early), "SimulationFailed");

    // Counterexample: message digest is not bound to the receipt message.
    let (message, _) = t24_message();
    let wrong_digest_receipt = SimulationReceipt::new(
        message,
        MessageDigest::from_bytes([0xAA; 32]),
        receipt_slot,
        SimulationOutcome::passed(None),
        valid_diffs.clone(),
    )
    .unwrap();
    t24_expect_failure(
        validate_simulation(&evidence, &wrong_digest_receipt),
        "SimulationFailed",
    );

    // Counterexample: non-null simulation failure surfaces its fixed code.
    let (message, digest) = t24_message();
    let failed_receipt = SimulationReceipt::new(
        message,
        digest,
        receipt_slot,
        SimulationOutcome::failed(WriteErrorCode::InsufficientLiquidity, Some(99)),
        valid_diffs.clone(),
    )
    .unwrap();
    t24_expect_failure(
        validate_simulation(&evidence, &failed_receipt),
        "InsufficientLiquidity",
    );

    // Positive: newer receipt slot is valid once every expected change matches.
    let completed = validate_simulation(&evidence, &valid_receipt)
        .completed()
        .expect("valid readback");
    assert_eq!(completed, valid_receipt);
    assert_eq!(completed.slot(), receipt_slot);
}

#[test]
fn t24_creation_and_closure_have_explicit_decisions() {
    let (snapshot, plan, base_slot) = t24_create_deposit_plan();
    let evidence = describe_post_accounts(&plan, &snapshot, None, Slot(base_slot.get() + 1))
        .completed()
        .expect("create evidence");
    let created: Vec<_> = evidence
        .accounts()
        .iter()
        .filter(|account| account.lifecycle() == AccountLifecycle::Created)
        .collect();
    assert!(
        created.len() >= 2,
        "expected obligation and user metadata creation"
    );
    let required = evidence
        .required_post_accounts()
        .completed()
        .expect("required post accounts");
    for account in &created {
        let placeholder = required
            .iter()
            .find(|snapshot| snapshot.address() == account.address())
            .unwrap();
        assert_eq!(placeholder.lamports(), 0);
        assert!(placeholder.data().is_empty());
        assert_eq!(placeholder.owner(), account.owner());
    }
    let metadata_address = created
        .iter()
        .find(|account| account.is_metadata())
        .expect("metadata creation")
        .address()
        .clone();
    let obligation_address = evidence.obligation_address().clone();
    let receipt_slot = Slot(base_slot.get() + 4);
    let valid_diffs = t24_build_diffs(&evidence, receipt_slot);
    let valid_receipt = t24_receipt(&evidence, receipt_slot, valid_diffs.clone());

    // Counterexample: missing a required created account readback.
    let missing_created = valid_diffs
        .iter()
        .filter(|diff| diff.address() != &obligation_address)
        .filter(|diff| diff.address() != &metadata_address)
        .cloned()
        .collect::<Vec<_>>();
    t24_expect_failure(
        validate_simulation(
            &evidence,
            &t24_receipt(&evidence, receipt_slot, missing_created),
        ),
        "SimulationFailed",
    );

    // Counterexample: created account carries non-empty before evidence.
    let mut fake_before = valid_diffs.clone();
    t24_replace_diff(&mut fake_before, &obligation_address, |old| {
        (
            1,
            old.lamports_after(),
            vec![9],
            old.data_after().to_vec(),
            old.owner().clone(),
        )
    });
    t24_expect_failure(
        validate_simulation(
            &evidence,
            &t24_receipt(&evidence, receipt_slot, fake_before),
        ),
        "SimulationFailed",
    );

    // Counterexample: expected creation ends closed/absent.
    let mut closed_creation = valid_diffs.clone();
    t24_replace_diff(&mut closed_creation, &obligation_address, |old| {
        (
            old.lamports_before(),
            0,
            old.data_before().to_vec(),
            Vec::new(),
            old.owner().clone(),
        )
    });
    t24_expect_failure(
        validate_simulation(
            &evidence,
            &t24_receipt(&evidence, receipt_slot, closed_creation),
        ),
        "SimulationFailed",
    );

    // Positive: all created accounts present with expected delta are accepted.
    assert_eq!(
        validate_simulation(&evidence, &valid_receipt)
            .completed()
            .expect("valid creation readback")
            .slot(),
        receipt_slot
    );

    // Closure decision: an existing account explicitly expected to close.
    let (existing_snapshot, existing_plan, existing_slot) = t24_existing_deposit_plan();
    let mut closable =
        describe_post_accounts(&existing_plan, &existing_snapshot, None, existing_slot)
            .completed()
            .expect("existing evidence");
    let close_address = closable
        .accounts()
        .iter()
        .find(|account| {
            account.lifecycle() == AccountLifecycle::Existing
                && account.token().is_some()
                && account.before().is_some()
        })
        .expect("existing token account")
        .address()
        .clone();
    let close_receipt_slot = Slot(existing_slot.get() + 2);
    let mut closed_diffs = t24_build_diffs(&closable, close_receipt_slot);
    t24_replace_diff(&mut closed_diffs, &close_address, |old| {
        (
            old.lamports_before(),
            0,
            old.data_before().to_vec(),
            Vec::new(),
            old.owner().clone(),
        )
    });
    // Without an explicit closure expectation the same close is rejected.
    t24_expect_failure(
        validate_simulation(
            &closable,
            &t24_receipt(&closable, close_receipt_slot, closed_diffs.clone()),
        ),
        "SimulationFailed",
    );
    // Counterexample: expected closure but the account remains present.
    let still_present = t24_build_diffs(&closable, close_receipt_slot);
    closable
        .expect_account_closed(&close_address)
        .completed()
        .expect("mark expected closure");
    t24_expect_failure(
        validate_simulation(
            &closable,
            &t24_receipt(&closable, close_receipt_slot, still_present),
        ),
        "SimulationFailed",
    );
    // Positive: expected closure with explicit closed readback is accepted.
    assert_eq!(
        validate_simulation(
            &closable,
            &t24_receipt(&closable, close_receipt_slot, closed_diffs),
        )
        .completed()
        .expect("valid closure readback")
        .slot(),
        close_receipt_slot
    );
    // Creation expectations cannot be retargeted as closures.
    let mut creation_check =
        describe_post_accounts(&plan, &snapshot, None, Slot(base_slot.get() + 1))
            .completed()
            .unwrap();
    t24_expect_failure(
        creation_check.expect_account_closed(&obligation_address),
        "ContractViolation",
    );
}

fn t36_meta(address: AccountId, signer: bool, writable: bool) -> AccountMetaPlan {
    AccountMetaPlan::new(address, signer, writable).unwrap()
}

fn t36_instruction(
    kind: InstructionKind,
    program: &str,
    accounts: Vec<AccountMetaPlan>,
    data: Vec<u8>,
) -> InstructionPlan {
    InstructionPlan::new(kind, AccountId::new(program), accounts, data).unwrap()
}

#[test]
fn t36_scope_refresh_prefix_every_reserve_once_and_sixth_meta_feed_readonly() {
    let common = common_fixture();
    let vectors = position_support::load_json(
        "../../../fixtures/klend/position/scope/actions/t36_scope_actions.json",
    );
    let feed = vectors.get("scopeFeed").as_str().to_string();
    let market = AccountId::new(common.get("roles").get("market").as_str());
    let target_role = "reserve_target";
    let target = address_by_role(&common, target_role);
    let roles_orig = fixture_accounts_by_role(&common);
    let reserve_addresses: Vec<String> = roles_orig
        .values()
        .filter(|account| layout::decode_reserve(&account.data).is_ok())
        .map(|account| account.address.as_str().to_string())
        .collect();
    let mut roles = roles_orig.clone();
    for account in roles.values_mut() {
        if layout::decode_reserve(&account.data).is_ok() {
            configure_scope_reserve_data(&mut account.data, &feed, 13, 456);
            // Clear the stored status to prove the refreshed round supplies it.
            account.data[25] = 0;
        }
    }
    let clock = clock(&common, 0);
    let timestamp = clock.unix_timestamp;
    let observations = scope_observations(
        &reserve_addresses,
        &feed,
        1_000_000,
        6,
        timestamp,
        1_000_000,
        6,
        timestamp,
    );
    let mut source = source_from_roles(&roles);
    let verified =
        verify_position(&mut source, &request(&common, clock, target_role, true)).unwrap();
    let refresh = refresh_position(&verified, &observations).unwrap();
    for entry in &refresh.reserves {
        assert_eq!(
            PriceStatusFlags::from_bits_truncate(entry.reserve.price_status).bits(),
            PriceStatusFlags::ALL_CHECKS.bits()
        );
    }
    let prefix = build_position_prefix_refreshed(&verified, &refresh, Vec::new()).unwrap();
    let refresh_reserves: Vec<&InstructionPlan> = prefix
        .iter()
        .filter(|instruction| instruction.kind() == InstructionKind::RefreshReserve)
        .collect();
    let mut expected_order: Vec<String> = Vec::new();
    for borrow in &verified.obligation.borrows {
        if borrow.reserve != target && !expected_order.contains(&borrow.reserve) {
            expected_order.push(borrow.reserve.clone());
        }
    }
    for deposit in &verified.obligation.deposits {
        if deposit.reserve != target && !expected_order.contains(&deposit.reserve) {
            // Deposit order precedes borrow order per vendor prefix contract.
            expected_order.insert(
                expected_order
                    .iter()
                    .position(|address| {
                        verified
                            .obligation
                            .borrows
                            .iter()
                            .any(|borrow| &borrow.reserve == address)
                    })
                    .unwrap_or(expected_order.len()),
                deposit.reserve.clone(),
            );
        }
    }
    expected_order.push(target.clone());
    let actual_order: Vec<String> = refresh_reserves
        .iter()
        .map(|instruction| instruction.accounts()[0].address().as_str().to_string())
        .collect();
    assert_eq!(actual_order, expected_order);
    assert_eq!(refresh_reserves.len(), expected_order.len());
    for (index, instruction) in refresh_reserves.iter().enumerate() {
        assert_eq!(instruction.program_id().as_str(), klend_program_text());
        let metas = instruction.accounts();
        assert_eq!(metas.len(), 6);
        assert!(metas[0].is_writable() && !metas[0].is_signer());
        assert_eq!(metas[1].address(), &market);
        assert!(!metas[1].is_writable() && !metas[1].is_signer());
        for meta in &metas[2..5] {
            assert!(!meta.is_writable() && !meta.is_signer());
            assert_eq!(meta.address().as_str(), klend_program_text().as_str());
        }
        // Scope-only reserve: Pyth/Switchboard slots are KLend placeholders
        // and the sixth meta is the read-only Scope feed account.
        assert!(!metas[5].is_writable() && !metas[5].is_signer());
        assert_eq!(metas[5].address().as_str(), feed.as_str());
        assert_ne!(
            metas[5].address().as_str(),
            instruction.accounts()[0].address().as_str()
        );
        let _ = index;
    }
    assert_eq!(
        prefix
            .iter()
            .filter(|instruction| instruction.kind() == InstructionKind::RefreshObligation)
            .count(),
        1
    );
    assert_eq!(prefix[0].kind(), InstructionKind::ComputeBudget);
    assert!(prefix.iter().all(|instruction| !matches!(
        instruction.kind(),
        InstructionKind::InitUserMetadata
            | InstructionKind::InitObligation
            | InstructionKind::CreateAssociatedTokenAccount
    )));
    assert!(
        !prefix
            .iter()
            .flat_map(|instruction| instruction.accounts().iter())
            .any(|meta| meta.address().as_str().contains("SysvarC1ock"))
    );

    // Compile-ready sequence from the same refreshed round: one prefix, one
    // RefreshObligation, exactly one V2 main instruction.
    let main = t36_instruction(
        InstructionKind::DepositCollateralV2,
        &klend_program_text(),
        vec![t36_meta(
            AccountId::new(wallet_address(&common).as_str()),
            true,
            true,
        )],
        vec![1],
    );
    let sequence =
        build_single_v2_instructions_refreshed(&verified, &refresh, Vec::new(), main).unwrap();
    validate_instruction_sequence(&sequence).unwrap();
    assert_eq!(
        sequence.last().unwrap().kind(),
        InstructionKind::DepositCollateralV2
    );
    assert_eq!(
        sequence
            .iter()
            .filter(|instruction| matches!(
                instruction.kind(),
                InstructionKind::DepositCollateralV2
                    | InstructionKind::WithdrawCollateralV2
                    | InstructionKind::RepayV2
                    | InstructionKind::BorrowV2
            ))
            .count(),
        1
    );
}

fn wallet_address(common: &Json) -> String {
    common.get("roles").get("wallet").as_str().to_string()
}

#[test]
fn t36_transaction_evidence_checks_refresh_roles_and_scope_feed_meta() {
    let (snapshot, plan, slot) = t24_existing_deposit_plan();
    let rebuilt = |instructions: Vec<InstructionPlan>| {
        PositionPlan::new(
            plan.scope().clone(),
            plan.wallet().clone(),
            plan.payer().clone(),
            plan.signer().clone(),
            plan.market().clone(),
            plan.obligation().cloned(),
            plan.reserve().clone(),
            plan.liquidity_mint().clone(),
            plan.action(),
            plan.obligation_resolution().clone(),
            instructions,
            plan.compute_unit_limit(),
            plan.rent().to_vec(),
            plan.requires_ata_creation(),
            plan.quote().clone(),
            plan.risk().clone(),
            plan.policy(),
        )
        .unwrap()
    };
    // Baseline evidence accepts the canonical six-meta refresh instructions.
    assert!(position_core::describe_post_accounts(&plan, &snapshot, None, slot).is_completed());
    let reserve_index = plan
        .instructions()
        .iter()
        .position(|instruction| instruction.kind() == InstructionKind::RefreshReserve)
        .expect("refresh reserve");
    // Wrong sixth meta (scope feed replaced by another program placeholder)
    // cannot pass refresh-role evidence.
    let mut mutated = plan.instructions().to_vec();
    let mut metas = mutated[reserve_index].accounts().to_vec();
    metas[5] = t36_meta(
        AccountId::new("ComputeBudget111111111111111111111111111111"),
        false,
        false,
    );
    mutated[reserve_index] = InstructionPlan::new(
        InstructionKind::RefreshReserve,
        klend_program_text_account(),
        metas,
        mutated[reserve_index].data().to_vec(),
    )
    .unwrap();
    let bad_meta = rebuilt(mutated);
    assert!(
        position_core::describe_post_accounts(&bad_meta, &snapshot, None, slot)
            .failure()
            .is_some()
    );
    // Writable or signer oracle slot is rejected.
    let mut mutated = plan.instructions().to_vec();
    let mut metas = mutated[reserve_index].accounts().to_vec();
    metas[5] = t36_meta(metas[5].address().clone(), false, true);
    mutated[reserve_index] = InstructionPlan::new(
        InstructionKind::RefreshReserve,
        klend_program_text_account(),
        metas,
        mutated[reserve_index].data().to_vec(),
    )
    .unwrap();
    assert!(
        position_core::describe_post_accounts(&rebuilt(mutated), &snapshot, None, slot)
            .failure()
            .is_some()
    );
    // Removing one RefreshReserve (missing non-target/target role) is rejected.
    let mut missing = plan.instructions().to_vec();
    missing.remove(reserve_index);
    assert!(
        position_core::describe_post_accounts(&rebuilt(missing), &snapshot, None, slot)
            .failure()
            .is_some()
    );
}

fn klend_program_text_account() -> AccountId {
    AccountId::new(klend_program_text())
}

#[test]
fn t36_create_new_scope_target_passes_price_checks_and_keeps_feed_meta() {
    let common = common_fixture();
    let actions = position_support::load_json(
        "../../../fixtures/klend/position/scope/actions/t36_scope_actions.json",
    );
    let feed = actions.get("scopeFeed").as_str().to_string();
    let target_role = "reserve_target";
    let target_address = address_by_role(&common, target_role);
    let roles = fixture_accounts_by_role(&common);
    let target_account = roles
        .values()
        .find(|account| account.address.as_str() == target_address.as_str())
        .unwrap();
    let market_account = roles
        .values()
        .find(|account| account.address.as_str() == common.get("roles").get("market").as_str())
        .unwrap();
    let market = layout::decode_market(&market_account.data).unwrap();
    let clock = clock(&common, 0);
    let observations = scope_observations(
        &[target_address.clone()],
        &feed,
        1_000_000,
        6,
        clock.unix_timestamp,
        1_000_000,
        6,
        clock.unix_timestamp,
    );
    let target_observations = observations.get(&target_address).unwrap();
    let mut data = target_account.data.clone();
    configure_scope_reserve_data(&mut data, &feed, 13, 456);
    data[25] = 0;
    let reserve = layout::decode_reserve(&data).unwrap();
    // Negative: missing and stale observations are rejected before any quote.
    assert!(matches!(
        refresh_create_reserve(&target_address, &reserve, &market, &clock, &[]),
        Err(RiskError::InvalidOracleConfig)
    ));
    let stale = scope_observations(
        &[target_address.clone()],
        &feed,
        1_000_000,
        6,
        clock.unix_timestamp.saturating_sub(1_000),
        1_000_000,
        6,
        clock.unix_timestamp.saturating_sub(1_000),
    );
    assert!(matches!(
        refresh_create_reserve(
            &target_address,
            &reserve,
            &market,
            &clock,
            stale.get(&target_address).unwrap()
        ),
        Err(RiskError::PriceNotValid)
    ));
    // Negative: emergency reserve is rejected for create-new too.
    let mut emergency = data.clone();
    emergency[4864] = 1;
    let emergency_reserve = layout::decode_reserve(&emergency).unwrap();
    assert!(matches!(
        refresh_create_reserve(
            &target_address,
            &emergency_reserve,
            &market,
            &clock,
            target_observations
        ),
        Err(RiskError::InvalidOracleConfig)
    ));
    // Accepted: refreshed target flags and the read-only Scope feed meta.
    let refreshed = refresh_create_reserve(
        &target_address,
        &reserve,
        &market,
        &clock,
        target_observations,
    )
    .unwrap();
    assert_eq!(
        PriceStatusFlags::from_bits_truncate(refreshed.reserve.price_status).bits(),
        PriceStatusFlags::ALL_CHECKS.bits()
    );
    assert_eq!(
        refreshed.reserve.scope_prices.as_deref(),
        Some(feed.as_str())
    );
    let program_key = Pubkey::from_str(klend_program_text().as_str()).unwrap();
    let market_key = Pubkey::from_str(common.get("roles").get("market").as_str()).unwrap();
    let instruction = refresh_reserve_instruction(
        &program_key,
        &target_address,
        &refreshed.reserve,
        &market_key,
    )
    .unwrap();
    let metas = instruction.accounts();
    assert_eq!(metas.len(), 6);
    for meta in &metas[2..5] {
        assert_eq!(meta.address(), &AccountId::new(klend_program_text()));
        assert!(!meta.is_writable() && !meta.is_signer());
    }
    assert_eq!(metas[5].address().as_str(), feed.as_str());
    assert!(!metas[5].is_writable() && !metas[5].is_signer());
}

// ------------------------- T45 FarmState/UserState receipts -------------------------

use uniclaviger_data::position::{
    CollateralN, PositionBorrowQuote, PositionRepayQuote, PositionWithdrawQuote, WithdrawAmount,
};

fn t45_write_pubkey(data: &mut [u8], offset: usize, key: &Pubkey) {
    data[offset..offset + 32].copy_from_slice(&key.to_bytes());
}

fn t45_write_u128(data: &mut [u8], offset: usize, value: u128) {
    data[offset..offset + 16].copy_from_slice(&value.to_le_bytes());
}

fn t45_farms_program() -> Pubkey {
    layout::farm_layout::farms_program_key()
}

fn t45_market_authority(market: &str) -> Pubkey {
    Pubkey::find_program_address(
        &[b"lma", market.parse::<Pubkey>().unwrap().as_ref()],
        &Pubkey::new_from_array(KLEND_PROGRAM_BYTES),
    )
    .0
}

fn t45_farm_state_data(farm_key: &Pubkey, market_authority: &Pubkey, total: u64) -> Vec<u8> {
    use layout::farm_layout::{
        FARM_DELEGATE_AUTHORITY_OFFSET, FARM_DELEGATED_OFFSET, FARM_FROZEN_OFFSET,
        FARM_STATE_DISCRIMINATOR, FARM_STATE_LEN, FARM_TIME_UNIT_OFFSET,
        FARM_TOTAL_ACTIVE_STAKE_SCALED_OFFSET, FARM_TOTAL_STAKED_AMOUNT_OFFSET,
        FARM_VAULTS_AUTHORITY_BUMP_OFFSET, FARM_VAULTS_AUTHORITY_OFFSET,
    };
    let farms = t45_farms_program();
    let (authority, bump) =
        Pubkey::find_program_address(&[b"authority", farm_key.as_ref()], &farms);
    let mut data = vec![0u8; FARM_STATE_LEN];
    data[..8].copy_from_slice(&FARM_STATE_DISCRIMINATOR);
    write_u64(&mut data, FARM_TOTAL_STAKED_AMOUNT_OFFSET, total);
    t45_write_pubkey(&mut data, FARM_VAULTS_AUTHORITY_OFFSET, &authority);
    write_u64(
        &mut data,
        FARM_VAULTS_AUTHORITY_BUMP_OFFSET,
        u64::from(bump),
    );
    t45_write_pubkey(&mut data, FARM_DELEGATE_AUTHORITY_OFFSET, market_authority);
    data[FARM_TIME_UNIT_OFFSET] = 0;
    data[FARM_FROZEN_OFFSET] = 0;
    data[FARM_DELEGATED_OFFSET] = 1;
    t45_write_u128(
        &mut data,
        FARM_TOTAL_ACTIVE_STAKE_SCALED_OFFSET,
        u128::from(total),
    );
    data
}

fn t45_user_state_data(
    farm_key: &Pubkey,
    user_key: &Pubkey,
    wallet: &Pubkey,
    obligation: &Pubkey,
    stake: u64,
    last_stake_ts: u64,
) -> Vec<u8> {
    use layout::farm_layout::{
        USER_ACTIVE_STAKE_SCALED_OFFSET, USER_BUMP_OFFSET, USER_DELEGATED_OFFSET,
        USER_DELEGATEE_OFFSET, USER_FARM_STATE_OFFSET, USER_LAST_STAKE_TS_OFFSET,
        USER_OWNER_OFFSET, USER_STATE_DISCRIMINATOR, USER_STATE_LEN,
    };
    let farms = t45_farms_program();
    let (derived_user, bump) =
        Pubkey::find_program_address(&[b"user", farm_key.as_ref(), obligation.as_ref()], &farms);
    assert_eq!(&derived_user, user_key);
    let mut data = vec![0u8; USER_STATE_LEN];
    data[..8].copy_from_slice(&USER_STATE_DISCRIMINATOR);
    t45_write_pubkey(&mut data, USER_FARM_STATE_OFFSET, farm_key);
    t45_write_pubkey(&mut data, USER_OWNER_OFFSET, wallet);
    data[USER_DELEGATED_OFFSET] = 1;
    t45_write_u128(
        &mut data,
        USER_ACTIVE_STAKE_SCALED_OFFSET,
        u128::from(stake),
    );
    write_u64(&mut data, USER_BUMP_OFFSET, u64::from(bump));
    t45_write_pubkey(&mut data, USER_DELEGATEE_OFFSET, obligation);
    write_u64(&mut data, USER_LAST_STAKE_TS_OFFSET, last_stake_ts);
    data
}

struct T45FarmScenario {
    snapshot: PositionSnapshot,
    plan: PositionPlan,
    slot: Slot,
    farm_key_level: Pubkey,
    user_key_level: Pubkey,
    old_stake: u64,
}

fn t45_farm_scenario() -> T45FarmScenario {
    let common = common_fixture();
    let deposit_fixture =
        position_support::load_json("../../../fixtures/klend/position/deposit.json");
    let roles = common.get("roles");
    let slot = Slot(common.get("slot").as_u64());
    let wallet = roles.get("wallet").as_str().to_string();
    let market = roles.get("market").as_str().to_string();
    let obligation = roles.get("obligation").as_str().to_string();
    let target_reserve = address_by_role(&common, "reserve_dep1");
    let mint = roles.get("mints").get("reserve_dep1").as_str().to_string();
    let role_accounts = fixture_accounts_by_role(&common);
    let reserve_account = role_accounts.get("reserve_dep1").unwrap();
    let decoded = layout::decode_reserve(&reserve_account.data).unwrap();
    let supply_vault = decoded.supply_vault.clone();
    let fee_vault = decoded.fee_vault.clone();
    let mut accounts: BTreeMap<String, ChainAccount> = role_accounts
        .values()
        .map(|account| (account.address.as_str().to_string(), account.clone()))
        .collect();
    let ata = t24_derive_ata(&wallet, &mint);
    let source = t24_token_account(&ata, &mint, &wallet, 10_000_000, slot);
    accounts.insert(ata.clone(), source.clone());
    accounts.entry(supply_vault.clone()).or_insert_with(|| {
        t24_token_account(
            &supply_vault,
            &mint,
            &Pubkey::new_from_array([5u8; 32]).to_string(),
            5_000_000,
            slot,
        )
    });
    accounts.entry(fee_vault.clone()).or_insert_with(|| {
        t24_token_account(
            &fee_vault,
            &mint,
            &Pubkey::new_from_array([5u8; 32]).to_string(),
            0,
            slot,
        )
    });
    let request = PositionVerifyRequest {
        program_id: AccountId::new(klend_program_text()),
        market: AccountId::new(&market),
        wallet: WalletAddress::parse(&wallet).unwrap(),
        obligation: AccountId::new(&obligation),
        target_reserve: AccountId::new(&target_reserve),
        observed_slot: slot,
        min_context_slot: Some(slot),
        clock: ChainClock {
            slot: slot.get(),
            unix_timestamp: common.get("unix_timestamp").as_u64(),
        },
        target_requires_referrer_state: false,
    };
    let mut source_accounts = ScriptedAccounts::new(accounts.clone());
    let mut verified = verify_position(&mut source_accounts, &request).unwrap();
    let obligation_account = role_accounts.get("obligation").unwrap();
    let decoded_obligation = layout::decode_obligation(&obligation_account.data).unwrap();
    let old_stake = decoded_obligation
        .deposits
        .iter()
        .find(|deposit| deposit.reserve == target_reserve)
        .map(|deposit| deposit.deposited_certificate_atoms)
        .expect("target deposit");
    assert!(old_stake > 0);
    let farm_key = Pubkey::new_from_array([0xa7; 32]);
    let obligation_key = obligation.parse::<Pubkey>().unwrap();
    let wallet_key = wallet.parse::<Pubkey>().unwrap();
    let market_authority = t45_market_authority(&market);
    let farms = t45_farms_program();
    let (user_key, _) = Pubkey::find_program_address(
        &[b"user", farm_key.as_ref(), obligation_key.as_ref()],
        &farms,
    );
    let farm_data = t45_farm_state_data(&farm_key, &market_authority, old_stake);
    let user_data = t45_user_state_data(
        &farm_key,
        &user_key,
        &wallet_key,
        &obligation_key,
        old_stake,
        common.get("unix_timestamp").as_u64(),
    );
    let target_index = verified
        .reserves
        .iter()
        .position(|entry| entry.address == target_reserve)
        .unwrap();
    verified.reserves[target_index].reserve.farm_collateral = Some(farm_key.to_string());
    let plan_request = position_deposit::DepositPlanRequest {
        requested_liquidity: 100_000,
        source_liquidity: source,
        rent: t24_rent_context(&deposit_fixture, slot),
        quote_bounds: None,
    };
    let deposit_plan = position_deposit::plan_existing_deposit(&verified, &plan_request).unwrap();
    let plan = t24_to_position_plan(
        deposit_plan,
        Scope::new("t24-sim-evidence", Network::MainnetBeta),
        WalletAddress::parse(&wallet).unwrap(),
        t24_policy(),
    );
    // B snapshot: reserve carries farm_collateral pointer plus the two live
    // Farm accounts (non-executable, owned by Farms).
    let reserve_chain = accounts.get_mut(&target_reserve).unwrap();
    reserve_chain.data[64..96].copy_from_slice(farm_key.to_bytes().as_slice());
    accounts.insert(
        farm_key.to_string(),
        ChainAccount {
            address: AccountId::new(farm_key.to_string()),
            owner: AccountId::new(farms.to_string()),
            data: farm_data,
            slot: Some(slot),
        },
    );
    accounts.insert(
        user_key.to_string(),
        ChainAccount {
            address: AccountId::new(user_key.to_string()),
            owner: AccountId::new(farms.to_string()),
            data: user_data,
            slot: Some(slot),
        },
    );
    let snapshot = t24_snapshot(
        &accounts,
        &wallet,
        &market,
        Some(&obligation),
        &target_reserve,
        slot.get(),
    );
    T45FarmScenario {
        snapshot,
        plan,
        slot,
        farm_key_level: farm_key,
        user_key_level: user_key,
        old_stake,
    }
}

fn t45_rebuild_snapshot(
    scenario: &T45FarmScenario,
    mutate: impl FnOnce(&mut Vec<PositionAccountSnapshot>),
) -> PositionSnapshot {
    let mut accounts = scenario.snapshot.accounts().to_vec();
    mutate(&mut accounts);
    let evidence = scenario.snapshot.evidence();
    let rebuilt_evidence = PositionCompletenessEvidence::with_scan_slot(
        evidence.scanned_program().clone(),
        evidence.min_context_slot(),
        evidence.scan_slot(),
        evidence.scan_pages(),
        u32::try_from(accounts.len()).unwrap(),
        true,
        true,
    )
    .unwrap();
    PositionSnapshot::new(
        scenario.snapshot.scope().clone(),
        scenario.snapshot.chain().clone(),
        rebuilt_evidence,
        scenario.snapshot.wallet().clone(),
        scenario.snapshot.market().clone(),
        scenario.snapshot.obligation().cloned(),
        scenario.snapshot.target_reserve().clone(),
        accounts,
    )
    .unwrap()
}

fn t45_replace_snapshot_account(
    accounts: &mut Vec<PositionAccountSnapshot>,
    address: &AccountId,
    f: impl FnOnce(PositionAccountSnapshot) -> PositionAccountSnapshot,
) {
    let index = accounts
        .iter()
        .position(|account| account.address() == address)
        .expect("snapshot account present");
    let old = accounts[index].clone();
    accounts[index] = f(old);
}

fn t45_replace_diff_data(
    diffs: &mut Vec<SimulatedAccountDiff>,
    expectation: &position_core::SimulationAccountExpectation,
    after_data: Vec<u8>,
) {
    let index = diffs
        .iter()
        .position(|diff| diff.address() == expectation.address())
        .expect("diff present");
    let before = expectation.before().expect("existing before");
    diffs[index] = SimulatedAccountDiff::new(
        expectation.address().clone(),
        expectation.owner().clone(),
        before.lamports(),
        before.lamports(),
        before.data().to_vec(),
        after_data,
    )
    .unwrap();
}

fn t45_build_diffs(
    evidence: &SimulationEvidence,
    receipt_slot: Slot,
    reward_update: bool,
) -> Vec<SimulatedAccountDiff> {
    let mut diffs = t24_build_diffs(evidence, receipt_slot);
    for expectation in evidence.accounts() {
        if let Some(farm) = expectation.farm_state() {
            use layout::farm_layout::{
                FARM_TOTAL_ACTIVE_STAKE_SCALED_OFFSET, FARM_TOTAL_STAKED_AMOUNT_OFFSET,
            };
            let before = expectation.before().unwrap();
            let (_, _, total_after) = farm.stakes();
            let mut after = before.data().to_vec();
            write_u64(&mut after, FARM_TOTAL_STAKED_AMOUNT_OFFSET, total_after);
            t45_write_u128(
                &mut after,
                FARM_TOTAL_ACTIVE_STAKE_SCALED_OFFSET,
                u128::from(total_after),
            );
            if reward_update {
                after[200] ^= 0x5a;
            }
            t45_replace_diff_data(&mut diffs, expectation, after);
        }
        if let Some(user) = expectation.user_state() {
            use layout::farm_layout::USER_ACTIVE_STAKE_SCALED_OFFSET;
            let before = expectation.before().unwrap();
            let mut after = before.data().to_vec();
            t45_write_u128(
                &mut after,
                USER_ACTIVE_STAKE_SCALED_OFFSET,
                u128::from(user.stake_after()),
            );
            if reward_update && user.stake_after() != 0 {
                after[88] ^= 0x5a;
            }
            t45_replace_diff_data(&mut diffs, expectation, after);
        }
    }
    diffs
}

fn t45_rebuilt_plan(
    base: &PositionPlan,
    action: PositionAction,
    quote: PositionQuote,
    main: InstructionPlan,
) -> PositionPlan {
    let mut instructions = base.instructions().to_vec();
    let last = instructions.len() - 1;
    instructions[last] = main;
    PositionPlan::new(
        base.scope().clone(),
        base.wallet().clone(),
        base.payer().clone(),
        base.signer().clone(),
        base.market().clone(),
        base.obligation().cloned(),
        base.reserve().clone(),
        base.liquidity_mint().clone(),
        action,
        base.obligation_resolution().clone(),
        instructions,
        base.compute_unit_limit(),
        base.rent().to_vec(),
        base.requires_ata_creation(),
        quote,
        base.risk().clone(),
        base.policy(),
    )
    .unwrap()
}

fn t45_withdraw_plan(
    base: &PositionPlan,
    old_stake: u64,
    actual_collateral: u64,
    after_collateral: u64,
    expected_liquidity: u64,
    closes: bool,
) -> PositionPlan {
    let wallet_before = 10_000_000u64;
    let wallet_after = wallet_before + expected_liquidity;
    let zero = t24_zero();
    let before = PositionTargetView::new(old_stake, zero.clone(), Some(wallet_before)).unwrap();
    let after = PositionTargetView::new(after_collateral, zero, Some(wallet_after)).unwrap();
    let requested = if closes {
        WithdrawAmount::All
    } else {
        WithdrawAmount::Collateral(CollateralN::new(actual_collateral).unwrap())
    };
    let fees = PositionFeeBreakdown::new(None, 0, 0, 0, 0, 0).unwrap();
    let quote = PositionWithdrawQuote::new(
        requested,
        actual_collateral,
        expected_liquidity,
        6,
        6,
        QuoteBounds::new(expected_liquidity, expected_liquidity).unwrap(),
        before,
        after,
        fees,
        closes,
    )
    .unwrap();
    let action = if closes {
        PositionAction::withdraw_all()
    } else {
        PositionAction::withdraw_collateral(actual_collateral).unwrap()
    };
    let base_main = base.instructions().last().unwrap();
    let mut data = vec![235, 52, 119, 152, 149, 197, 20, 7];
    data.extend_from_slice(&actual_collateral.to_le_bytes());
    let main = InstructionPlan::new(
        InstructionKind::WithdrawCollateralV2,
        AccountId::new(klend_program_text()),
        base_main.accounts().to_vec(),
        data,
    )
    .unwrap();
    t45_rebuilt_plan(base, action, PositionQuote::Withdraw(quote), main)
}

fn t45_debt_meta(address: AccountId) -> AccountMetaPlan {
    AccountMetaPlan::new(address, false, false).unwrap()
}

fn t45_debt_plan(base: &PositionPlan, old_stake: u64, action: PositionAction) -> PositionPlan {
    let zero = t24_zero();
    let fees = PositionFeeBreakdown::new(None, 0, 0, 0, 0, 0).unwrap();
    let program = AccountId::new(klend_program_text());
    let farms = AccountId::new(t45_farms_program().to_string());
    match action {
        PositionAction::Repay(_) => {
            let before = PositionTargetView::new(
                old_stake,
                ExactDecimal::parse("100").unwrap(),
                Some(10_000_000),
            )
            .unwrap();
            let after = PositionTargetView::new(
                old_stake,
                ExactDecimal::parse("60").unwrap(),
                Some(9_999_960),
            )
            .unwrap();
            let quote = PositionRepayQuote::new(
                40,
                ExactDecimal::parse("40").unwrap(),
                40,
                0,
                QuoteBounds::new(40, 40).unwrap(),
                before,
                after,
                fees,
            )
            .unwrap();
            let mut metas: Vec<AccountMetaPlan> = (0..9u8)
                .map(|i| {
                    t45_debt_meta(AccountId::new(
                        Pubkey::new_from_array([0x60 + i; 32]).to_string(),
                    ))
                })
                .collect();
            metas.push(t45_debt_meta(program.clone()));
            metas.push(t45_debt_meta(program));
            metas.push(t45_debt_meta(AccountId::new(
                t45_market_authority(base.market().as_str()).to_string(),
            )));
            metas.push(t45_debt_meta(farms));
            let mut data = vec![116, 174, 213, 76, 180, 53, 210, 144];
            data.extend_from_slice(&40u64.to_le_bytes());
            let main = InstructionPlan::new(
                InstructionKind::RepayV2,
                AccountId::new(klend_program_text()),
                metas,
                data,
            )
            .unwrap();
            t45_rebuilt_plan(base, action, PositionQuote::Repay(quote), main)
        }
        PositionAction::Borrow(_) => {
            let before =
                PositionTargetView::new(old_stake, zero.clone(), Some(10_000_000)).unwrap();
            let after = PositionTargetView::new(
                old_stake,
                ExactDecimal::parse("40").unwrap(),
                Some(10_000_040),
            )
            .unwrap();
            let quote = PositionBorrowQuote::new(
                40,
                40,
                QuoteBounds::new(40, 40).unwrap(),
                before,
                after,
                fees,
            )
            .unwrap();
            let mut metas: Vec<AccountMetaPlan> = (0..12u8)
                .map(|i| {
                    t45_debt_meta(AccountId::new(
                        Pubkey::new_from_array([0x70 + i; 32]).to_string(),
                    ))
                })
                .collect();
            metas.push(t45_debt_meta(program.clone()));
            metas.push(t45_debt_meta(program));
            metas.push(t45_debt_meta(farms));
            let mut data = vec![0xa1, 0x80, 0x8f, 0xf5, 0xab, 0xc7, 0xc2, 0x06];
            data.extend_from_slice(&40u64.to_le_bytes());
            let main = InstructionPlan::new(
                InstructionKind::BorrowV2,
                AccountId::new(klend_program_text()),
                metas,
                data,
            )
            .unwrap();
            t45_rebuilt_plan(base, action, PositionQuote::Borrow(quote), main)
        }
        _ => panic!("expected debt action"),
    }
}

#[test]
fn t45_farm_receipts_reject_counterexamples_then_accept_positive_transitions() {
    let scenario = t45_farm_scenario();
    let base_slot = scenario.slot;
    let review_slot = Slot(base_slot.get() + 2);
    let blockhash_slot = Slot(base_slot.get() + 3);
    let evidence = describe_post_accounts(
        &scenario.plan,
        &scenario.snapshot,
        Some(review_slot),
        blockhash_slot,
    )
    .completed()
    .expect("farm deposit evidence");
    assert_eq!(evidence.minimum_slot(), blockhash_slot);
    let farm_expectation = evidence
        .accounts()
        .iter()
        .find(|account| account.farm_state().is_some())
        .expect("farm state expectation");
    let user_expectation = evidence
        .accounts()
        .iter()
        .find(|account| account.user_state().is_some())
        .expect("user state expectation");
    assert_eq!(
        farm_expectation.address().as_str(),
        scenario.farm_key_level.to_string()
    );
    assert_eq!(
        user_expectation.address().as_str(),
        scenario.user_key_level.to_string()
    );
    assert_eq!(farm_expectation.lifecycle(), AccountLifecycle::Existing);
    assert_eq!(user_expectation.lifecycle(), AccountLifecycle::Existing);
    let required_post = evidence.required_post_accounts().completed().unwrap();
    assert!(
        required_post
            .iter()
            .any(|account| account.address() == farm_expectation.address())
    );
    assert!(
        required_post
            .iter()
            .any(|account| account.address() == user_expectation.address())
    );
    let mut not_closable = evidence.clone();
    t24_expect_failure(
        not_closable.expect_account_closed(farm_expectation.address()),
        "ContractViolation",
    );
    t24_expect_failure(
        not_closable.expect_account_closed(user_expectation.address()),
        "ContractViolation",
    );
    let farm_exp = farm_expectation.farm_state().unwrap();
    let user_exp = user_expectation.user_state().unwrap();
    let (stake_before, stake_after, total_after) = farm_exp.stakes();
    assert_eq!(stake_before, scenario.old_stake);
    assert!(stake_after > stake_before);
    assert_eq!(total_after, stake_after);
    assert_eq!(user_exp.stake_after(), stake_after);

    // Counterexamples first: malformed/executable/owner/lamports B evidence
    // or missing farm accounts must reject before any positive receipt.
    let farm_address = AccountId::new(scenario.farm_key_level.to_string());
    let user_address = AccountId::new(scenario.user_key_level.to_string());
    for address in [&farm_address, &user_address] {
        let executable_snapshot = t45_rebuild_snapshot(&scenario, |accounts| {
            t45_replace_snapshot_account(accounts, address, |old| {
                PositionAccountSnapshot::with_executable(
                    old.address().clone(),
                    old.owner().clone(),
                    old.lamports(),
                    true,
                    old.data().to_vec(),
                )
                .unwrap()
            });
        });
        t24_expect_failure(
            describe_post_accounts(
                &scenario.plan,
                &executable_snapshot,
                Some(review_slot),
                blockhash_slot,
            ),
            "ContractViolation",
        );
        let wrong_owner_source = t45_rebuild_snapshot(&scenario, |accounts| {
            t45_replace_snapshot_account(accounts, address, |old| {
                PositionAccountSnapshot::with_executable(
                    old.address().clone(),
                    AccountId::new(klend_program_text()),
                    old.lamports(),
                    false,
                    old.data().to_vec(),
                )
                .unwrap()
            });
        });
        t24_expect_failure(
            describe_post_accounts(
                &scenario.plan,
                &wrong_owner_source,
                Some(review_slot),
                blockhash_slot,
            ),
            "SnapshotIncomplete",
        );
        let zero_lamports = t45_rebuild_snapshot(&scenario, |accounts| {
            t45_replace_snapshot_account(accounts, address, |old| {
                PositionAccountSnapshot::with_executable(
                    old.address().clone(),
                    old.owner().clone(),
                    0,
                    false,
                    old.data().to_vec(),
                )
                .unwrap()
            });
        });
        t24_expect_failure(
            describe_post_accounts(
                &scenario.plan,
                &zero_lamports,
                Some(review_slot),
                blockhash_slot,
            ),
            "SnapshotIncomplete",
        );
        let short_data = t45_rebuild_snapshot(&scenario, |accounts| {
            t45_replace_snapshot_account(accounts, address, |old| {
                let mut data = old.data().to_vec();
                data.truncate(data.len() - 1);
                PositionAccountSnapshot::with_executable(
                    old.address().clone(),
                    old.owner().clone(),
                    old.lamports(),
                    false,
                    data,
                )
                .unwrap()
            });
        });
        t24_expect_failure(
            describe_post_accounts(
                &scenario.plan,
                &short_data,
                Some(review_slot),
                blockhash_slot,
            ),
            "SimulationFailed",
        );
        let missing_account = t45_rebuild_snapshot(&scenario, |accounts| {
            accounts.retain(|account| account.address() != address);
        });
        t24_expect_failure(
            describe_post_accounts(
                &scenario.plan,
                &missing_account,
                Some(review_slot),
                blockhash_slot,
            ),
            "SnapshotIncomplete",
        );
    }
    // B old user stake must match the obligation's target collateral.
    let bad_old_stake = t45_rebuild_snapshot(&scenario, |accounts| {
        t45_replace_snapshot_account(accounts, &user_address, |old| {
            let mut data = old.data().to_vec();
            t45_write_u128(
                &mut data,
                layout::farm_layout::USER_ACTIVE_STAKE_SCALED_OFFSET,
                u128::from(scenario.old_stake + 1),
            );
            PositionAccountSnapshot::with_executable(
                old.address().clone(),
                old.owner().clone(),
                old.lamports(),
                false,
                data,
            )
            .unwrap()
        });
    });
    t24_expect_failure(
        describe_post_accounts(
            &scenario.plan,
            &bad_old_stake,
            Some(review_slot),
            blockhash_slot,
        ),
        "ContractViolation",
    );
    // Target debt farm configured must be rejected at evidence derivation.
    let debt_configured = t45_rebuild_snapshot(&scenario, |accounts| {
        t45_replace_snapshot_account(accounts, scenario.plan.reserve(), |old| {
            let mut data = old.data().to_vec();
            data[96..128].copy_from_slice(scenario.farm_key_level.to_bytes().as_slice());
            PositionAccountSnapshot::with_executable(
                old.address().clone(),
                old.owner().clone(),
                old.lamports(),
                old.executable(),
                data,
            )
            .unwrap()
        });
    });
    t24_expect_failure(
        describe_post_accounts(
            &scenario.plan,
            &debt_configured,
            Some(review_slot),
            blockhash_slot,
        ),
        "ContractViolation",
    );

    // Wrong instruction order (main before RefreshObligation) is rejected.
    let mut bad_order_instructions = scenario.plan.instructions().to_vec();
    let last = bad_order_instructions.len() - 1;
    bad_order_instructions.swap(last - 1, last);
    let bad_order_plan = PositionPlan::new(
        scenario.plan.scope().clone(),
        scenario.plan.wallet().clone(),
        scenario.plan.payer().clone(),
        scenario.plan.signer().clone(),
        scenario.plan.market().clone(),
        scenario.plan.obligation().cloned(),
        scenario.plan.reserve().clone(),
        scenario.plan.liquidity_mint().clone(),
        scenario.plan.action(),
        scenario.plan.obligation_resolution().clone(),
        bad_order_instructions,
        scenario.plan.compute_unit_limit(),
        scenario.plan.rent().to_vec(),
        scenario.plan.requires_ata_creation(),
        scenario.plan.quote().clone(),
        scenario.plan.risk().clone(),
        scenario.plan.policy(),
    )
    .unwrap();
    t24_expect_failure(
        describe_post_accounts(
            &bad_order_plan,
            &scenario.snapshot,
            Some(review_slot),
            blockhash_slot,
        ),
        "ContractViolation",
    );

    let receipt_slot = Slot(base_slot.get() + 5);
    let valid_diffs = t45_build_diffs(&evidence, receipt_slot, false);
    let valid_receipt = t24_receipt(&evidence, receipt_slot, valid_diffs.clone());
    // Counterexample: missing farm or user post account.
    for address in [farm_expectation.address(), user_expectation.address()] {
        let missing = valid_diffs
            .iter()
            .filter(|diff| diff.address() != address)
            .cloned()
            .collect();
        t24_expect_failure(
            validate_simulation(&evidence, &t24_receipt(&evidence, receipt_slot, missing)),
            "SimulationFailed",
        );
    }

    // Counterexample: wrong owner on post farm/user account.
    for expectation in [farm_expectation, user_expectation] {
        let mut wrong_owner = valid_diffs.clone();
        let index = wrong_owner
            .iter()
            .position(|diff| diff.address() == expectation.address())
            .unwrap();
        let old = wrong_owner[index].clone();
        wrong_owner[index] = SimulatedAccountDiff::new(
            old.address().clone(),
            AccountId::new(klend_program_text()),
            old.lamports_before(),
            old.lamports_after(),
            old.data_before().to_vec(),
            old.data_after().to_vec(),
        )
        .unwrap();
        t24_expect_failure(
            validate_simulation(
                &evidence,
                &t24_receipt(&evidence, receipt_slot, wrong_owner),
            ),
            "SimulationFailed",
        );
    }

    // Counterexample: missing/short farm or user data or bad discriminator.
    for expectation in [farm_expectation, user_expectation] {
        for mutate in [0u8, 1] {
            let mut bad = valid_diffs.clone();
            let index = bad
                .iter()
                .position(|diff| diff.address() == expectation.address())
                .unwrap();
            let old = bad[index].clone();
            let mut data = old.data_after().to_vec();
            if mutate == 0 {
                data.truncate(data.len() - 1);
            } else {
                data[0] ^= 0xff;
            }
            bad[index] = SimulatedAccountDiff::new(
                old.address().clone(),
                old.owner().clone(),
                old.lamports_before(),
                old.lamports_after(),
                old.data_before().to_vec(),
                data,
            )
            .unwrap();
            t24_expect_failure(
                validate_simulation(&evidence, &t24_receipt(&evidence, receipt_slot, bad)),
                "SimulationFailed",
            );
        }
    }

    // Counterexample: lamports disappear or change after simulation.
    for expectation in [farm_expectation, user_expectation] {
        for after_lamports in [0u64, expectation.before().unwrap().lamports() + 1] {
            let mut bad = valid_diffs.clone();
            let index = bad
                .iter()
                .position(|diff| diff.address() == expectation.address())
                .unwrap();
            let old = bad[index].clone();
            bad[index] = SimulatedAccountDiff::new(
                old.address().clone(),
                old.owner().clone(),
                old.lamports_before(),
                after_lamports,
                old.data_before().to_vec(),
                old.data_after().to_vec(),
            )
            .unwrap();
            t24_expect_failure(
                validate_simulation(&evidence, &t24_receipt(&evidence, receipt_slot, bad)),
                "SimulationFailed",
            );
        }
    }

    // Counterexample: Farm total off by one or user stake inconsistent with
    // post obligation/quote.
    let mut off_total = valid_diffs.clone();
    {
        use layout::farm_layout::FARM_TOTAL_STAKED_AMOUNT_OFFSET;
        let index = off_total
            .iter()
            .position(|diff| diff.address() == farm_expectation.address())
            .unwrap();
        let old = off_total[index].clone();
        let mut data = old.data_after().to_vec();
        write_u64(&mut data, FARM_TOTAL_STAKED_AMOUNT_OFFSET, total_after + 1);
        t45_write_u128(
            &mut data,
            layout::farm_layout::FARM_TOTAL_ACTIVE_STAKE_SCALED_OFFSET,
            u128::from(total_after + 1),
        );
        off_total[index] = SimulatedAccountDiff::new(
            old.address().clone(),
            old.owner().clone(),
            old.lamports_before(),
            old.lamports_after(),
            old.data_before().to_vec(),
            data,
        )
        .unwrap();
    }
    t24_expect_failure(
        validate_simulation(&evidence, &t24_receipt(&evidence, receipt_slot, off_total)),
        "SimulationFailed",
    );
    let mut wrong_stake = valid_diffs.clone();
    {
        let index = wrong_stake
            .iter()
            .position(|diff| diff.address() == user_expectation.address())
            .unwrap();
        let old = wrong_stake[index].clone();
        let mut data = old.data_after().to_vec();
        t45_write_u128(
            &mut data,
            layout::farm_layout::USER_ACTIVE_STAKE_SCALED_OFFSET,
            u128::from(stake_after + 1),
        );
        wrong_stake[index] = SimulatedAccountDiff::new(
            old.address().clone(),
            old.owner().clone(),
            old.lamports_before(),
            old.lamports_after(),
            old.data_before().to_vec(),
            data,
        )
        .unwrap();
    }
    t24_expect_failure(
        validate_simulation(
            &evidence,
            &t24_receipt(&evidence, receipt_slot, wrong_stake),
        ),
        "SimulationFailed",
    );

    let mut wrong_obligation_collateral = valid_diffs.clone();
    let obligation_address_for_collateral = evidence.obligation_address().clone();
    t24_replace_diff(
        &mut wrong_obligation_collateral,
        &obligation_address_for_collateral,
        |old| {
            let mut data = old.data_after().to_vec();
            let obligation = evidence
                .account(&obligation_address_for_collateral)
                .and_then(|account| account.obligation())
                .unwrap();
            let target = obligation.target_reserve().parse::<Pubkey>().unwrap();
            for index in 0..8usize {
                let base = 96 + index * 136;
                if &data[base..base + 32] == target.as_ref() {
                    write_u64(
                        &mut data,
                        base + 32,
                        obligation.expected_collateral().saturating_add(1),
                    );
                    break;
                }
            }
            (
                old.lamports_before(),
                old.lamports_after(),
                old.data_before().to_vec(),
                data,
                old.owner().clone(),
            )
        },
    );
    t24_expect_failure(
        validate_simulation(
            &evidence,
            &t24_receipt(&evidence, receipt_slot, wrong_obligation_collateral),
        ),
        "SimulationFailed",
    );

    // Counterexample: wrong update slot and stale non-target vs allowed target
    // re-marked stale.
    let mut wrong_slot = valid_diffs.clone();
    t24_replace_diff(&mut wrong_slot, scenario.plan.reserve(), |old| {
        let mut data = old.data_after().to_vec();
        write_u64(&mut data, 16, receipt_slot.get() - 1);
        (
            old.lamports_before(),
            old.lamports_after(),
            old.data_before().to_vec(),
            data,
            old.owner().clone(),
        )
    });
    t24_expect_failure(
        validate_simulation(&evidence, &t24_receipt(&evidence, receipt_slot, wrong_slot)),
        "SimulationFailed",
    );
    let non_target_reserve = scenario
        .snapshot
        .accounts()
        .iter()
        .filter(|account| account.owner().as_str() == klend_program_text())
        .filter(|account| account.address() != scenario.plan.reserve())
        .find(|account| layout::decode_reserve(account.data()).is_ok())
        .map(|account| account.address().clone())
        .expect("non-target reserve");
    {
        let non_target = non_target_reserve;
        let mut stale_non_target = valid_diffs.clone();
        t24_replace_diff(&mut stale_non_target, &non_target, |old| {
            let mut data = old.data_after().to_vec();
            data[24] = 1;
            (
                old.lamports_before(),
                old.lamports_after(),
                old.data_before().to_vec(),
                data,
                old.owner().clone(),
            )
        });
        t24_expect_failure(
            validate_simulation(
                &evidence,
                &t24_receipt(&evidence, receipt_slot, stale_non_target),
            ),
            "SimulationFailed",
        );
    }
    let mut target_stale = valid_diffs.clone();
    t24_replace_diff(&mut target_stale, scenario.plan.reserve(), |old| {
        let mut data = old.data_after().to_vec();
        data[24] = 1;
        (
            old.lamports_before(),
            old.lamports_after(),
            old.data_before().to_vec(),
            data,
            old.owner().clone(),
        )
    });
    validate_simulation(
        &evidence,
        &t24_receipt(&evidence, receipt_slot, target_stale),
    )
    .completed()
    .expect("target reserve may be marked stale after V2 main");

    // Counterexample: obligation update slot wrong/stale allow? obligation
    // stale is allowed after V2, but wrong slot rejects.
    let obligation_address = evidence.obligation_address().clone();
    let mut obligation_slot = valid_diffs.clone();
    t24_replace_diff(&mut obligation_slot, &obligation_address, |old| {
        let mut data = old.data_after().to_vec();
        write_u64(&mut data, 16, receipt_slot.get() - 1);
        (
            old.lamports_before(),
            old.lamports_after(),
            old.data_before().to_vec(),
            data,
            old.owner().clone(),
        )
    });
    t24_expect_failure(
        validate_simulation(
            &evidence,
            &t24_receipt(&evidence, receipt_slot, obligation_slot),
        ),
        "SimulationFailed",
    );
    let mut obligation_stale = valid_diffs.clone();
    t24_replace_diff(&mut obligation_stale, &obligation_address, |old| {
        let mut data = old.data_after().to_vec();
        data[24] = 1;
        (
            old.lamports_before(),
            old.lamports_after(),
            old.data_before().to_vec(),
            data,
            old.owner().clone(),
        )
    });
    validate_simulation(
        &evidence,
        &t24_receipt(&evidence, receipt_slot, obligation_stale),
    )
    .completed()
    .expect("obligation may be marked stale after V2 main");

    // Counterexample: someone else changes the supply vault balance.
    let supply_vault = layout::decode_reserve(
        scenario
            .snapshot
            .accounts()
            .iter()
            .find(|account| account.address() == scenario.plan.reserve())
            .unwrap()
            .data(),
    )
    .unwrap()
    .supply_vault;
    let mut vault_tamper = valid_diffs.clone();
    t24_replace_diff(
        &mut vault_tamper,
        &AccountId::new(supply_vault.clone()),
        |old| {
            let mut data = old.data_after().to_vec();
            let amount = u64::from_le_bytes(data[64..72].try_into().unwrap());
            write_u64(&mut data, 64, amount.saturating_add(1));
            (
                old.lamports_before(),
                old.lamports_after(),
                old.data_before().to_vec(),
                data,
                old.owner().clone(),
            )
        },
    );
    t24_expect_failure(
        validate_simulation(
            &evidence,
            &t24_receipt(&evidence, receipt_slot, vault_tamper),
        ),
        "SimulationFailed",
    );

    // Counterexample: fixed FarmState/UserState fields, totals columns and
    // close preconditions are checked.
    for (offset, value) in [
        (layout::farm_layout::FARM_DELEGATE_AUTHORITY_OFFSET, 0x5au8),
        (layout::farm_layout::FARM_VAULTS_AUTHORITY_OFFSET, 0x5a),
        (layout::farm_layout::FARM_VAULTS_AUTHORITY_BUMP_OFFSET, 0x01),
        (layout::farm_layout::FARM_TIME_UNIT_OFFSET, 0x02),
        (layout::farm_layout::FARM_FROZEN_OFFSET, 0x01),
        (layout::farm_layout::FARM_DELEGATED_OFFSET, 0x00),
    ] {
        let mut bad = valid_diffs.clone();
        let index = bad
            .iter()
            .position(|diff| diff.address() == farm_expectation.address())
            .unwrap();
        let old = bad[index].clone();
        let mut data = old.data_after().to_vec();
        data[offset] = value;
        bad[index] = SimulatedAccountDiff::new(
            old.address().clone(),
            old.owner().clone(),
            old.lamports_before(),
            old.lamports_after(),
            old.data_before().to_vec(),
            data,
        )
        .unwrap();
        t24_expect_failure(
            validate_simulation(&evidence, &t24_receipt(&evidence, receipt_slot, bad)),
            "SimulationFailed",
        );
    }
    for offset in [layout::farm_layout::FARM_TOTAL_ACTIVE_STAKE_SCALED_OFFSET] {
        let mut bad = valid_diffs.clone();
        let index = bad
            .iter()
            .position(|diff| diff.address() == farm_expectation.address())
            .unwrap();
        let old = bad[index].clone();
        let mut data = old.data_after().to_vec();
        data[offset] = data[offset].wrapping_add(1);
        bad[index] = SimulatedAccountDiff::new(
            old.address().clone(),
            old.owner().clone(),
            old.lamports_before(),
            old.lamports_after(),
            old.data_before().to_vec(),
            data,
        )
        .unwrap();
        t24_expect_failure(
            validate_simulation(&evidence, &t24_receipt(&evidence, receipt_slot, bad)),
            "SimulationFailed",
        );
    }
    for (offset, value) in [
        (layout::farm_layout::USER_FARM_STATE_OFFSET, 0x5au8),
        (layout::farm_layout::USER_OWNER_OFFSET, 0x5a),
        (layout::farm_layout::USER_DELEGATED_OFFSET, 0x00),
        (layout::farm_layout::USER_DELEGATEE_OFFSET, 0x5a),
        (layout::farm_layout::USER_BUMP_OFFSET, 0x01),
    ] {
        let mut bad = valid_diffs.clone();
        let index = bad
            .iter()
            .position(|diff| diff.address() == user_expectation.address())
            .unwrap();
        let old = bad[index].clone();
        let mut data = old.data_after().to_vec();
        data[offset] = value;
        bad[index] = SimulatedAccountDiff::new(
            old.address().clone(),
            old.owner().clone(),
            old.lamports_before(),
            old.lamports_after(),
            old.data_before().to_vec(),
            data,
        )
        .unwrap();
        t24_expect_failure(
            validate_simulation(&evidence, &t24_receipt(&evidence, receipt_slot, bad)),
            "SimulationFailed",
        );
    }
    // A close plan whose quote still leaves target collateral is rejected
    // before accepting a zero-stake close.
    let bad_close_plan = t45_withdraw_plan(
        &scenario.plan,
        scenario.old_stake,
        scenario.old_stake,
        100,
        1_000_000,
        true,
    );
    t24_expect_failure(
        describe_post_accounts(
            &bad_close_plan,
            &scenario.snapshot,
            Some(review_slot),
            blockhash_slot,
        ),
        "ContractViolation",
    );

    // Positive success evidence: valid farm receipt and legitimate reward-page    // Positive success evidence: valid farm receipt and legitimate reward-page
    // update without changing fixed fields/stake.
    validate_simulation(&evidence, &valid_receipt)
        .completed()
        .expect("valid farm deposit receipt");
    let reward_diffs = t45_build_diffs(&evidence, receipt_slot, true);
    validate_simulation(
        &evidence,
        &t24_receipt(&evidence, receipt_slot, reward_diffs),
    )
    .completed()
    .expect("reward update accepted");

    // Positive negative signed delta: withdraw reduces stake and farm totals.
    let withdraw_amount = 1_000_000_000u64;
    let after_withdraw = scenario.old_stake - withdraw_amount;
    let withdraw_plan = t45_withdraw_plan(
        &scenario.plan,
        scenario.old_stake,
        withdraw_amount,
        after_withdraw,
        1_000_000,
        false,
    );
    let withdraw_evidence = describe_post_accounts(
        &withdraw_plan,
        &scenario.snapshot,
        Some(review_slot),
        blockhash_slot,
    )
    .completed()
    .expect("withdraw farm evidence");
    let farm_exp = withdraw_evidence
        .accounts()
        .iter()
        .find_map(|account| account.farm_state())
        .unwrap();
    let (before, after, total) = farm_exp.stakes();
    assert_eq!(before, scenario.old_stake);
    assert_eq!(after, after_withdraw);
    assert!(after < before);
    // Farm total after is old total - (before-after) = old_stake - withdraw.
    assert_eq!(total, scenario.old_stake - withdraw_amount);
    validate_simulation(
        &withdraw_evidence,
        &t24_receipt(
            &withdraw_evidence,
            receipt_slot,
            t45_build_diffs(&withdraw_evidence, receipt_slot, false),
        ),
    )
    .completed()
    .expect("valid negative-delta withdraw receipt");

    // Positive zero signed delta: stake unchanged allows CPI skipped (bytes
    // identical) and reward updates are accepted.
    let zero_plan = t45_withdraw_plan(
        &scenario.plan,
        scenario.old_stake,
        1,
        scenario.old_stake,
        1,
        false,
    );
    let zero_evidence = describe_post_accounts(
        &zero_plan,
        &scenario.snapshot,
        Some(review_slot),
        blockhash_slot,
    )
    .completed()
    .expect("zero-delta evidence");
    let zero_diff = t45_build_diffs(&zero_evidence, receipt_slot, false);
    for expectation in zero_evidence.accounts() {
        if expectation.farm_state().is_some() || expectation.user_state().is_some() {
            let diff = zero_diff
                .iter()
                .find(|diff| diff.address() == expectation.address())
                .unwrap();
            assert_eq!(
                diff.data_after(),
                diff.data_before(),
                "CPI skipped bytes equal"
            );
        }
    }
    validate_simulation(
        &zero_evidence,
        &t24_receipt(&zero_evidence, receipt_slot, zero_diff),
    )
    .completed()
    .expect("zero-delta skipped CPI receipt");
    let mut zero_off_total = t45_build_diffs(&zero_evidence, receipt_slot, false);
    {
        use layout::farm_layout::FARM_TOTAL_STAKED_AMOUNT_OFFSET;
        let farm_expect = zero_evidence
            .accounts()
            .iter()
            .find(|account| account.farm_state().is_some())
            .unwrap();
        let index = zero_off_total
            .iter()
            .position(|diff| diff.address() == farm_expect.address())
            .unwrap();
        let old = zero_off_total[index].clone();
        let mut data = old.data_after().to_vec();
        let total = u64::from_le_bytes(
            data[FARM_TOTAL_STAKED_AMOUNT_OFFSET..FARM_TOTAL_STAKED_AMOUNT_OFFSET + 8]
                .try_into()
                .unwrap(),
        );
        write_u64(&mut data, FARM_TOTAL_STAKED_AMOUNT_OFFSET, total + 1);
        t45_write_u128(
            &mut data,
            layout::farm_layout::FARM_TOTAL_ACTIVE_STAKE_SCALED_OFFSET,
            u128::from(total + 1),
        );
        zero_off_total[index] = SimulatedAccountDiff::new(
            old.address().clone(),
            old.owner().clone(),
            old.lamports_before(),
            old.lamports_after(),
            old.data_before().to_vec(),
            data,
        )
        .unwrap();
    }
    t24_expect_failure(
        validate_simulation(
            &zero_evidence,
            &t24_receipt(&zero_evidence, receipt_slot, zero_off_total),
        ),
        "SimulationFailed",
    );
    validate_simulation(
        &zero_evidence,
        &t24_receipt(
            &zero_evidence,
            receipt_slot,
            t45_build_diffs(&zero_evidence, receipt_slot, true),
        ),
    )
    .completed()
    .expect("zero-delta reward update receipt");

    // Close: open obligation is rejected before accepting zero user stake;
    // explicit closure + zero stake accepted; nonzero user stake rejected.
    let close_plan = t45_withdraw_plan(
        &scenario.plan,
        scenario.old_stake,
        scenario.old_stake,
        0,
        1_000_000,
        true,
    );
    let mut close_evidence = describe_post_accounts(
        &close_plan,
        &scenario.snapshot,
        Some(review_slot),
        blockhash_slot,
    )
    .completed()
    .expect("close evidence");
    let close_user_address = close_evidence
        .accounts()
        .iter()
        .find(|account| account.user_state().is_some())
        .expect("close user expectation")
        .address()
        .clone();
    let close_user = close_evidence
        .accounts()
        .iter()
        .find(|account| account.address() == &close_user_address)
        .unwrap();
    assert_eq!(close_user.user_state().unwrap().stake_after(), 0);
    assert_eq!(
        close_evidence
            .accounts()
            .iter()
            .find_map(|account| account.farm_state())
            .unwrap()
            .stakes(),
        (scenario.old_stake, 0, 0)
    );
    // Without explicit obligation close the zero-stake close readback fails.
    let open_close_diffs = t45_build_diffs(&close_evidence, receipt_slot, false);
    t24_expect_failure(
        validate_simulation(
            &close_evidence,
            &t24_receipt(&close_evidence, receipt_slot, open_close_diffs),
        ),
        "SimulationFailed",
    );
    // Closing Farm/User expectations is not allowed (must remain Existing).
    let obligation_address = close_evidence.obligation_address().clone();
    close_evidence
        .expect_account_closed(&obligation_address)
        .completed()
        .expect("obligation closure marker");
    let closed_diffs = t45_build_diffs(&close_evidence, receipt_slot, false);
    validate_simulation(
        &close_evidence,
        &t24_receipt(&close_evidence, receipt_slot, closed_diffs.clone()),
    )
    .completed()
    .expect("closed obligation with zero user stake");
    // Nonzero user stake after close rejects.
    let mut close_nonzero = closed_diffs;
    let user_index = close_nonzero
        .iter()
        .position(|diff| diff.address() == &close_user_address)
        .unwrap();
    let old = close_nonzero[user_index].clone();
    let mut data = old.data_after().to_vec();
    t45_write_u128(
        &mut data,
        layout::farm_layout::USER_ACTIVE_STAKE_SCALED_OFFSET,
        1,
    );
    close_nonzero[user_index] = SimulatedAccountDiff::new(
        old.address().clone(),
        old.owner().clone(),
        old.lamports_before(),
        old.lamports_after(),
        old.data_before().to_vec(),
        data,
    )
    .unwrap();
    t24_expect_failure(
        validate_simulation(
            &close_evidence,
            &t24_receipt(&close_evidence, receipt_slot, close_nonzero),
        ),
        "SimulationFailed",
    );
}

#[test]
fn t45_debt_actions_keep_placeholders_and_require_no_farm_readback() {
    let scenario = t45_farm_scenario();
    let blockhash_slot = Slot(scenario.slot.get() + 1);
    for action in [
        PositionAction::repay(40).unwrap(),
        PositionAction::borrow(40).unwrap(),
    ] {
        let plan = t45_debt_plan(&scenario.plan, scenario.old_stake, action);
        let evidence = describe_post_accounts(&plan, &scenario.snapshot, None, blockhash_slot)
            .completed()
            .unwrap_or_else(|| panic!("{action:?}: evidence build failed"));
        assert!(
            evidence
                .accounts()
                .iter()
                .all(|account| account.farm_state().is_none() && account.user_state().is_none())
        );
        assert!(!evidence.addresses().iter().any(|address| address
            == &AccountId::new(scenario.farm_key_level.to_string())
            || address == &AccountId::new(scenario.user_key_level.to_string())));
        // Wrong placeholder slot rejects (farm/user account must not enter CPI).
        let bad_plan = plan.clone();
        let mut instructions = bad_plan.instructions().to_vec();
        let last = instructions.len() - 1;
        let mut metas = instructions[last].accounts().to_vec();
        let replace = if matches!(action, PositionAction::Repay(_)) {
            9
        } else {
            12
        };
        metas[replace] = AccountMetaPlan::new(
            AccountId::new(scenario.user_key_level.to_string()),
            false,
            true,
        )
        .unwrap();
        instructions[last] = InstructionPlan::new(
            instructions[last].kind(),
            instructions[last].program_id().clone(),
            metas,
            instructions[last].data().to_vec(),
        )
        .unwrap();
        let rebuilt = PositionPlan::new(
            plan.scope().clone(),
            plan.wallet().clone(),
            plan.payer().clone(),
            plan.signer().clone(),
            plan.market().clone(),
            plan.obligation().cloned(),
            plan.reserve().clone(),
            plan.liquidity_mint().clone(),
            plan.action(),
            plan.obligation_resolution().clone(),
            instructions,
            plan.compute_unit_limit(),
            plan.rent().to_vec(),
            plan.requires_ata_creation(),
            plan.quote().clone(),
            plan.risk().clone(),
            plan.policy(),
        )
        .unwrap();
        assert!(
            describe_post_accounts(&rebuilt, &scenario.snapshot, None, blockhash_slot)
                .failure()
                .is_some()
        );
    }
}
