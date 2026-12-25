//! T11 KLend position core acceptance: rejects before accepts for verified
//! confirmed observations, shared refresh prefix, referrer token state padding,
//! interest/price/health/group/threshold primitives and instruction skeleton.
//!
//! The private modules are compiled by Rust path through
//! `tests/position_support/mod.rs`; no library public helper or backdoor is
//! added.

mod position_support;

use std::collections::BTreeMap;

use kamino_agent_data::shapes::{AccountId, ChainAccount, Slot, WalletAddress};
use kamino_agent_data::write::{AccountMetaPlan, InstructionKind, InstructionPlan, WriteErrorCode};
use solana_pubkey::Pubkey;

use position_support::collateral::position_risk::{
    ChainClock, FixedRatio, HealthMetrics, OracleConfidence, OracleKind, OracleObservation,
    OracleQuote, PriceStatusFlags, RiskError, check_post_borrow_invariants,
    check_post_withdraw_invariants,
};
use position_support::collateral::refresh::{
    build_position_prefix, build_single_v2_instructions, referrer_refresh_accounts,
    refresh_position, stored_health, validate_instruction_sequence, verified_reserve_limits,
};
use position_support::collateral::snapshot::{
    ConfirmedObservation, PositionVerifyRequest, VerifiedPosition, verify_confirmed_position,
    verify_position,
};
use position_support::{
    Json, address_by_role, common_fixture, decode_hex, fixture_accounts_by_role, patch_bytes,
    source_from_roles, write_u64,
};

const ATA_PROGRAM: &str = "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL";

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
        "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD"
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
            AccountId::new(ATA_PROGRAM),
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
        AccountId::new(ATA_PROGRAM),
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
    assert!(check_post_borrow_invariants(scale, scale - 1, scale, scale, scale, 0).is_ok());
    assert_eq!(
        check_post_borrow_invariants(scale, scale, scale, scale, scale, 0).unwrap_err(),
        RiskError::LiabilitiesBiggerThanAssets
    );
    assert!(check_post_withdraw_invariants(scale, scale + 1, scale - 1, scale).is_ok());
    assert_eq!(
        check_post_withdraw_invariants(scale, scale, scale - 1, scale).unwrap_err(),
        RiskError::WorseLtvThanUnhealthyLtv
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
