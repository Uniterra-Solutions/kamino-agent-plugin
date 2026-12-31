//! T16 KLend net-liquidity borrow acceptance: counterexamples first, then
//! independently derived vendor fee/risk/instruction vectors.
//!
//! The private borrow module is compiled by Rust path through the shared T11
//! test support; no library public helper or backdoor is added and no signer,
//! submitter or network path exists in this target.

mod position_support;

use position_support::{collateral, fixed, layout, rpc};

#[path = "../src/position_borrow.rs"]
mod position_borrow;
#[path = "../../../components/write-transaction/src/position_policy.rs"]
mod position_policy;

use std::collections::{BTreeMap, BTreeSet};

use uniclaviger_data::position::{
    NetLiquidityN, PositionAction, PositionError, PositionMode, PositionPolicy, PositionQuote,
    PositionRequest, PositionRiskValues, RiskRatioReason,
};
use uniclaviger_data::shapes::{AccountId, ChainAccount, Network, Scope, Slot, WalletAddress};
use uniclaviger_data::write::{
    AccountMetaPlan, FeeBound, InstructionKind, InstructionPlan, ObligationResolution, QuoteBounds,
    RentBound, RentEstimate, WriteErrorCode,
};

use position_borrow::{
    BORROW_V2_DISCRIMINATOR, BorrowPlanContext, BorrowPlanRequest, plan_borrow,
    plan_borrow_refreshed,
};
use position_support::collateral::position_risk::{
    ChainClock, OracleConfidence, OracleKind, OracleObservation, OracleQuote,
};
use position_support::collateral::refresh::refresh_position;
use position_support::collateral::snapshot::{
    PositionVerifyRequest, VerifiedPosition, verify_position,
};
use position_support::{
    Json, ScriptedAccounts, address_by_role, configure_scope_reserve_data, decode_hex,
    fixture_accounts_by_role, patch_bytes, scope_observations, source_from_roles, write_u64,
};

const MAX_POSITION_AMOUNT: u64 = 18_446_744_073_709_551_614;

fn fixture() -> Json {
    position_support::load_json("../../../fixtures/klend/position/borrow.json")
}

fn clock(fixture: &Json) -> ChainClock {
    ChainClock {
        slot: fixture.get("slot").as_u64(),
        unix_timestamp: fixture.get("unix_timestamp").as_u64(),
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
    let mut reserves = Vec::new();
    for list in [
        roles.get("deposit_reserves").as_arr(),
        roles.get("borrow_reserves").as_arr(),
    ] {
        for item in list {
            reserves.push(item.as_str().to_string());
        }
    }
    reserves.push(address_by_role(fixture, "reserve_target"));
    for account in fixture.get("accounts").as_arr() {
        let role = account.get("role").as_str();
        if role.starts_with("reserve_extra") {
            reserves.push(account.get("address").as_str().to_string());
        }
    }
    let mut map = BTreeMap::new();
    for address in reserves {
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

fn policy(fixture: &Json) -> PositionPolicy {
    let policy = fixture.get("policy");
    PositionPolicy::new(
        FeeBound::new(policy.get("fee_bound_lamports").as_u64()).unwrap(),
        RentBound::new(policy.get("rent_bound_lamports").as_u64()).unwrap(),
    )
    .unwrap()
}

fn default_bounds() -> QuoteBounds {
    QuoteBounds::new(0, MAX_POSITION_AMOUNT).unwrap()
}

fn verify_request(
    fixture: &Json,
    target_reserve: &str,
    requires_referrer_state: bool,
) -> PositionVerifyRequest {
    let roles = fixture.get("roles");
    PositionVerifyRequest {
        program_id: AccountId::new(fixture.get("program_id").as_str()),
        market: AccountId::new(roles.get("market").as_str()),
        wallet: WalletAddress::parse(roles.get("wallet").as_str()).unwrap(),
        obligation: AccountId::new(roles.get("obligation").as_str()),
        target_reserve: AccountId::new(target_reserve),
        observed_slot: Slot(fixture.get("slot").as_u64()),
        min_context_slot: Some(Slot(fixture.get("slot").as_u64())),
        clock: clock(fixture),
        target_requires_referrer_state: requires_referrer_state,
    }
}

fn plan_request(
    fixture: &Json,
    target_reserve: &str,
    quote_bounds: QuoteBounds,
    observations: BTreeMap<String, Vec<OracleObservation>>,
    context: BorrowPlanContext,
) -> BorrowPlanRequest {
    BorrowPlanRequest {
        scope: Scope::new("t16-borrow-offline", Network::MainnetBeta),
        reserve: AccountId::new(target_reserve),
        policy: policy(fixture),
        quote_bounds,
        observations,
        context,
    }
}

struct CaseEnv {
    roles: BTreeMap<String, ChainAccount>,
    source: ScriptedAccounts,
    verified: VerifiedPosition,
}

fn verified_case(
    fixture: &Json,
    mut roles: BTreeMap<String, ChainAccount>,
    target_reserve: &str,
    requires_referrer_state: bool,
    with_failure: Option<&str>,
) -> CaseEnv {
    let mut source = source_from_roles(&roles);
    if let Some(address) = with_failure {
        source = ScriptedAccounts::new(std::mem::take(&mut source.accounts)).with_failure(address);
    }
    let request = verify_request(fixture, target_reserve, requires_referrer_state);
    let verified = verify_position(&mut source, &request).expect("verified position");
    roles.retain(|_, _| true);
    CaseEnv {
        roles,
        source,
        verified,
    }
}

fn patch_roles(roles: &mut BTreeMap<String, ChainAccount>, patches: &[Json]) {
    for patch in patches {
        let role = patch.get("role").as_str();
        let offset = usize::try_from(patch.get("offset").as_u64()).unwrap();
        let bytes = decode_hex(patch.get("hex").as_str());
        let account = roles
            .get_mut(role)
            .unwrap_or_else(|| panic!("missing patch role {role}"));
        patch_bytes(&mut account.data, offset, &bytes);
    }
}

fn apply_reject_roles(fixture: &Json, vector: &Json) -> BTreeMap<String, ChainAccount> {
    let mut roles = fixture_accounts_by_role(fixture);
    let kind = vector.get("kind").as_str();
    match kind {
        "patch" => {
            let role = vector.get("role").as_str();
            let offset = usize::try_from(vector.get("offset").as_u64()).unwrap();
            let bytes = decode_hex(vector.get("hex").as_str());
            patch_bytes(&mut roles.get_mut(role).unwrap().data, offset, &bytes);
        }
        "patch2" => patch_roles(&mut roles, vector.get("patches").as_arr()),
        "remove_account" | "verify_without_referrer_then_plan" => {
            roles.remove(vector.get("role").as_str());
        }
        "fill_borrow_slots" => {
            let obligation = roles.get_mut("obligation").unwrap();
            for (slot_index, extra_role) in [
                (2usize, "reserve_extra1"),
                (3, "reserve_extra2"),
                (4, "reserve_extra3"),
            ] {
                let base = 1208 + slot_index * 200;
                let extra = address_by_role(fixture, extra_role);
                let keys = extra.parse::<solana_pubkey::Pubkey>().unwrap();
                obligation.data[base..base + 32].copy_from_slice(keys.as_ref());
                for limb in 0..4u64 {
                    let value = if limb == 0 { 1u64 << 60 } else { 0 };
                    write_u64(&mut obligation.data, base + 32 + limb as usize * 8, value);
                }
                write_u64(&mut obligation.data, base + 88, 0);
                write_u64(&mut obligation.data, base + 96, 0);
            }
        }
        "zero_deposits" => {
            let obligation = roles.get_mut("obligation").unwrap();
            obligation.data[96..96 + 8 * 136].fill(0);
            obligation.data[1192..1208].fill(0);
        }
        "remove_destination_ata_no_rent"
        | "remove_destination_ata_wrong_rent"
        | "remove_destination_ata_insufficient_sol" => {
            roles.remove("destination_ata");
        }
        "net" | "fail_account" | "bounds" | "missing_observation" | "stale_observation" => {}
        other => panic!("unknown reject kind {other}"),
    }
    roles
}

fn admit_plan(
    planned: position_borrow::BorrowPlan,
    fixture: &Json,
    net: u64,
    target_reserve: &str,
) -> Result<position_borrow::BorrowPlan, PositionError> {
    let roles = fixture.get("roles");
    let wallet = WalletAddress::parse(roles.get("wallet").as_str()).unwrap();
    let action = PositionAction::borrow(net)
        .map_err(|_| PositionError::from_write(WriteErrorCode::InvalidAmount))?;
    let request = PositionRequest::new(
        Scope::new("default", Network::MainnetBeta),
        Some(wallet),
        AccountId::new(roles.get("market").as_str()),
        Some(AccountId::new(roles.get("obligation").as_str())),
        AccountId::new(target_reserve),
        action,
        PositionMode::Simulate,
    )
    .map_err(|_| PositionError::from_write(WriteErrorCode::ContractViolation))?;
    let mut session = position_policy::BorrowSession::new();
    let outcome = session.advance(position_policy::BorrowInput::Start(
        position_policy::BorrowStart {
            request,
            facts: planned.admission,
        },
    ));
    match outcome.error() {
        None => Ok(planned),
        Some(error) => Err(error),
    }
}

fn plan_error_label(
    result: Result<position_borrow::BorrowPlan, PositionError>,
    fixture: &Json,
    net: u64,
    target_reserve: &str,
) -> String {
    match result {
        Ok(planned) => match admit_plan(planned, fixture, net, target_reserve) {
            Ok(_) => "OK".to_string(),
            Err(error) => error.code().to_string(),
        },
        Err(error) => error.code().to_string(),
    }
}

fn verify_or_plan_reject(fixture: &Json, vector: &Json) -> String {
    let kind = vector.get("kind").as_str();
    let expected = vector.get("expected").as_str();
    let roles = apply_reject_roles(fixture, vector);
    let target = address_by_role(fixture, "reserve_target");
    let request = verify_request(fixture, &target, true);
    let mut source = source_from_roles(&roles);

    if kind == "remove_account" {
        // Referrer state content/PDA/missing rejection happens in verification.
        return match verify_position(&mut source, &request) {
            Ok(_) => "OK".to_string(),
            Err(code) => code.as_str().to_string(),
        };
    }

    if kind == "verify_without_referrer_then_plan" {
        let relaxed = verify_request(fixture, &target, false);
        let verified = verify_position(&mut source, &relaxed).expect("relaxed verify");
        let req = plan_request(
            fixture,
            &target,
            default_bounds(),
            observations(fixture, clock(fixture)),
            BorrowPlanContext {
                wallet_sol_balance: Some(1_000_000_000),
                ata_rent: None,
            },
        );
        return plan_error_label(
            plan_borrow(
                &mut source,
                &verified,
                NetLiquidityN::new(100_000_000).unwrap(),
                &req,
            ),
            fixture,
            100_000_000,
            &target,
        );
    }

    let verified = match verify_position(&mut source, &request) {
        Ok(verified) => verified,
        Err(code) => return code.as_str().to_string(),
    };
    let mut net = 100_000_000u64;
    let mut bounds = default_bounds();
    let mut obs = observations(fixture, clock(fixture));
    let mut context = BorrowPlanContext {
        wallet_sol_balance: Some(1_000_000_000),
        ata_rent: None,
    };
    let mut failed_address: Option<String> = None;
    match kind {
        "net" => net = vector.get("value").as_u64(),
        "bounds" => {
            bounds =
                QuoteBounds::new(vector.get("min").as_u64(), vector.get("max").as_u64()).unwrap();
        }
        "fail_account" => {
            failed_address = Some(address_by_role(fixture, vector.get("role").as_str()));
        }
        "missing_observation" => {
            obs.remove(&target);
        }
        "stale_observation" => {
            let stale_ts = clock(fixture).unix_timestamp.saturating_sub(61);
            for list in obs.values_mut() {
                for item in list {
                    item.price.timestamp = stale_ts;
                }
            }
        }
        "remove_destination_ata_no_rent" => {}
        "remove_destination_ata_wrong_rent" => {
            context.ata_rent = Some(
                RentEstimate::new(2_039_280, 164, Slot(fixture.get("slot").as_u64())).unwrap(),
            );
        }
        "remove_destination_ata_insufficient_sol" => {
            context.ata_rent = Some(
                RentEstimate::new(2_039_280, 165, Slot(fixture.get("slot").as_u64())).unwrap(),
            );
            context.wallet_sol_balance = Some(100);
        }
        _ => {}
    }
    if let Some(address) = failed_address {
        // Preserve the verified position but fail the destination lookup.
        let all: BTreeMap<String, ChainAccount> = roles
            .values()
            .map(|account| (account.address.as_str().to_string(), account.clone()))
            .collect();
        let mut source_with_failure = ScriptedAccounts::new(all).with_failure(&address);
        let req = plan_request(fixture, &target, bounds, obs, context);
        return plan_error_label(
            plan_borrow(
                &mut source_with_failure,
                &verified,
                NetLiquidityN::new(net).unwrap(),
                &req,
            ),
            fixture,
            net,
            &target,
        );
    }
    let req = plan_request(fixture, &target, bounds, obs, context);
    let result = plan_borrow(
        &mut source,
        &verified,
        NetLiquidityN::new(net).unwrap(),
        &req,
    );
    let label = plan_error_label(result, fixture, net, &target);
    let _ = expected;
    label
}

fn role_address(fixture: &Json, role: &str) -> String {
    let roles = fixture.get("roles");
    if let Some(name) = role.strip_prefix("derived:") {
        return roles.get("derived").get(name).as_str().to_string();
    }
    if let Some(name) = role.strip_prefix("mint:") {
        return roles.get("mints").get(name).as_str().to_string();
    }
    match role {
        "wallet" => roles.get("wallet").as_str().to_string(),
        "market" => roles.get("market").as_str().to_string(),
        "obligation" => roles.get("obligation").as_str().to_string(),
        "target_reserve" => roles.get("target_reserve").as_str().to_string(),
        "oracle" => roles.get("oracle").as_str().to_string(),
        "klend" => fixture.get("program_id").as_str().to_string(),
        "rts_target" => roles
            .get("referrer_states")
            .get("reserve_target")
            .as_str()
            .to_string(),
        "rts_borrow_pad" => roles
            .get("referrer_states")
            .get("reserve_borrow_pad")
            .as_str()
            .to_string(),
        "rts_borrow_fee" => roles
            .get("referrer_states")
            .get("reserve_borrow_fee")
            .as_str()
            .to_string(),
        other => address_by_role(fixture, other),
    }
}

fn assert_metas(_fixture: &Json, instruction: &InstructionPlan, expected: &[(String, bool, bool)]) {
    let actual: Vec<(String, bool, bool)> = instruction
        .accounts()
        .iter()
        .map(|meta: &AccountMetaPlan| {
            (
                meta.address().as_str().to_string(),
                meta.is_signer(),
                meta.is_writable(),
            )
        })
        .collect();
    assert_eq!(
        actual,
        expected,
        "instruction {:?} meta mismatch",
        instruction.kind()
    );
}

fn json_metas(fixture: &Json, entries: &[Json]) -> Vec<(String, bool, bool)> {
    entries
        .iter()
        .map(|entry| {
            (
                role_address(fixture, entry.get("role").as_str()),
                entry.get("signer").as_bool(),
                entry.get("writable").as_bool(),
            )
        })
        .collect()
}

fn assert_optional_decimal(
    value: Option<&uniclaviger_data::shapes::ExactDecimal>,
    expected: &Json,
) {
    match expected {
        Json::Null => assert!(value.is_none()),
        other => assert_eq!(value.expect("decimal value").as_str(), other.as_str()),
    }
}

fn assert_optional_reason(value: Option<RiskRatioReason>, expected: &Json) {
    match expected {
        Json::Null => assert!(value.is_none()),
        other => {
            let reason = match value.expect("reason") {
                RiskRatioReason::NoDebt => "no_debt",
                RiskRatioReason::EmptyCollateral => "empty_collateral",
            };
            assert_eq!(reason, other.as_str());
        }
    }
}

fn assert_risk(values: &PositionRiskValues, expected: &Json) {
    assert_eq!(
        values.total_deposit_value().as_str(),
        expected.get("total_deposit_value").as_str()
    );
    assert_eq!(
        values.unweighted_debt().as_str(),
        expected.get("unweighted_debt").as_str()
    );
    assert_eq!(
        values.weighted_debt().as_str(),
        expected.get("weighted_debt").as_str()
    );
    assert_eq!(
        values.allowed_borrow_value().as_str(),
        expected.get("allowed_borrow_value").as_str()
    );
    assert_eq!(
        values.liquidation_threshold().as_str(),
        expected.get("liquidation_threshold").as_str()
    );
    assert_eq!(
        values.borrowable_value().as_str(),
        expected.get("borrowable_value").as_str()
    );
    assert_optional_decimal(values.ltv(), expected.get("ltv"));
    assert_optional_reason(values.ltv_reason(), expected.get("ltv_reason"));
    assert_optional_decimal(values.raw_ltv(), expected.get("raw_ltv"));
    assert_optional_decimal(values.health(), expected.get("health"));
    assert_optional_reason(values.health_reason(), expected.get("health_reason"));
}

fn assert_wallet_option(actual: Option<u64>, expected: &Json) {
    match expected {
        Json::Null => assert!(actual.is_none()),
        other => assert_eq!(actual, Some(other.as_u64())),
    }
}

#[test]
fn t16_fixture_metadata_and_reject_vectors_run_before_accepts() {
    let fixture = fixture();
    assert_eq!(fixture.get("task").as_str(), "T16 net-liquidity borrow");
    assert_eq!(
        fixture.get("program_id").as_str(),
        "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD"
    );
    assert_eq!(fixture.get("source").as_str(), "synthetic");
    assert!(fixture.get("accounts").as_arr().len() >= 17);
    assert!(!fixture.get("accept").as_obj().is_empty());
    let rejects = fixture.get("reject").as_arr();
    assert!(rejects.len() >= 30);
    let ids: BTreeSet<&str> = rejects.iter().map(|case| case.get("id").as_str()).collect();
    assert_eq!(ids.len(), rejects.len());
    for vector in rejects {
        let expected = vector.get("expected").as_str();
        let actual = verify_or_plan_reject(&fixture, vector);
        assert_eq!(
            actual,
            expected,
            "reject {} produced {actual}",
            vector.get("id").as_str()
        );
    }
}

#[test]
fn t16_accept_vectors_quotes_fees_risk_and_borrow_instruction() {
    let fixture = fixture();
    let accept = fixture.get("accept").as_obj();
    assert!(accept.len() >= 14);
    for (case_id, case) in accept {
        let mut roles = fixture_accounts_by_role(&fixture);
        if let Some(patches) = case.opt("patches") {
            patch_roles(&mut roles, patches.as_arr());
        }
        if case.opt("patch_referrer_zero").is_some() {
            let obligation = roles.get_mut("obligation").unwrap();
            obligation.data[2288..2320].fill(0);
        }
        if case.opt("remove_destination_ata").is_some() {
            roles.remove("destination_ata");
        }
        let target = address_by_role(&fixture, "reserve_target");
        let env = verified_case(&fixture, roles, &target, true, None);
        let mut env = env;
        let context = BorrowPlanContext {
            wallet_sol_balance: Some(1_000_000_000),
            ata_rent: match case.opt("ata_rent") {
                Some(rent) => Some(
                    RentEstimate::new(
                        rent.get("lamports").as_u64(),
                        rent.get("bytes").as_u32(),
                        Slot(rent.get("slot").as_u64()),
                    )
                    .unwrap(),
                ),
                None => None,
            },
        };
        let net = case.get("net_liquidity").as_u64();
        let request = plan_request(
            &fixture,
            &target,
            default_bounds(),
            observations(&fixture, clock(&fixture)),
            context,
        );
        let planned = plan_borrow(
            &mut env.source,
            &env.verified,
            NetLiquidityN::new(net).unwrap(),
            &request,
        )
        .unwrap_or_else(|error| panic!("{case_id}: {error}"));
        let plan = admit_plan(planned, &fixture, net, &target)
            .unwrap_or_else(|error| panic!("{case_id}: {error}"))
            .plan;
        let _ = &env.roles;
        let expected = case.get("expected");

        assert_eq!(
            plan.action(),
            PositionAction::Borrow(NetLiquidityN::new(net).unwrap())
        );
        assert_eq!(plan.policy(), request.policy);
        assert_eq!(
            plan.wallet().as_str(),
            fixture.get("roles").get("wallet").as_str()
        );
        assert_eq!(plan.payer(), plan.wallet());
        assert_eq!(plan.signer(), plan.wallet());
        assert_eq!(
            plan.requires_ata_creation(),
            case.get("requires_ata_creation").as_bool()
        );
        assert_eq!(
            plan.obligation_resolution(),
            &ObligationResolution::use_existing(AccountId::new(
                fixture.get("roles").get("obligation").as_str()
            ))
            .unwrap()
        );
        assert_eq!(
            plan.total_rent_lamports(),
            case.get("rent_lamports").as_u64()
        );
        let rent: u64 = plan.rent().iter().map(RentEstimate::lamports).sum();
        assert_eq!(rent, plan.total_rent_lamports());
        if case.get("requires_ata_creation").as_bool() {
            assert_eq!(plan.rent().len(), 1);
            assert_eq!(plan.rent()[0].bytes(), 165);
        } else {
            assert!(plan.rent().is_empty());
        }

        let quote = match plan.quote() {
            PositionQuote::Borrow(quote) => quote,
            _ => panic!("{case_id}: not a borrow quote"),
        };
        assert_eq!(quote.requested_net_liquidity(), net);
        assert_eq!(
            quote.gross_liquidity(),
            case.get("gross_liquidity").as_u64()
        );
        let fees = quote.fees();
        assert_eq!(
            fees.origination_fee_liquidity(),
            case.get("origination_fee_liquidity").as_u64()
        );
        assert_eq!(
            fees.protocol_fee_liquidity(),
            case.get("protocol_fee_liquidity").as_u64()
        );
        assert_eq!(
            fees.referral_fee_liquidity(),
            case.get("referral_fee_liquidity").as_u64()
        );
        assert_eq!(fees.repayment_penalty_liquidity(), 0);
        assert_eq!(fees.network_fee_lamports(), None);
        assert_eq!(fees.rent_lamports(), plan.total_rent_lamports());
        assert_eq!(
            quote.before().debt().as_str(),
            expected.get("debt_before").as_str()
        );
        assert_eq!(
            quote.after().debt().as_str(),
            expected.get("debt_after").as_str()
        );
        assert_eq!(quote.before().collateral(), 0);
        assert_eq!(quote.after().collateral(), 0);
        assert_wallet_option(
            quote.before().wallet_liquidity(),
            expected.get("wallet_liquidity_before"),
        );
        assert_wallet_option(
            quote.after().wallet_liquidity(),
            expected.get("wallet_liquidity_after"),
        );

        assert_risk(plan.risk().before(), expected.get("risk_before"));
        assert_risk(plan.risk().after(), expected.get("risk_after"));

        // Full instruction sequence: ComputeBudget, optional ATA, refresh
        // reserves, refresh obligation (with referrer padding), BorrowV2.
        let instructions = plan.instructions();
        let mut index = 0usize;
        let compute = &instructions[index];
        assert_eq!(compute.kind(), InstructionKind::ComputeBudget);
        assert_eq!(
            compute.program_id().as_str(),
            "ComputeBudget111111111111111111111111111111"
        );
        assert_eq!(compute.data(), &[2u8, 0x40, 0x42, 0x0f, 0x00]);
        assert!(compute.accounts().is_empty());
        index += 1;
        if case.get("requires_ata_creation").as_bool() {
            let create = &instructions[index];
            assert_eq!(create.kind(), InstructionKind::CreateAssociatedTokenAccount);
            assert_eq!(
                create.program_id().as_str(),
                role_address(&fixture, "derived:ata_program")
            );
            let wallet = role_address(&fixture, "wallet");
            assert_metas(
                &fixture,
                create,
                &[
                    (wallet.clone(), true, true),
                    (role_address(&fixture, "destination_ata"), false, true),
                    (wallet, false, false),
                    (role_address(&fixture, "mint:reserve_target"), false, false),
                    (
                        role_address(&fixture, "derived:system_program"),
                        false,
                        false,
                    ),
                    (
                        role_address(&fixture, "derived:token_program"),
                        false,
                        false,
                    ),
                ],
            );
            assert_eq!(create.data(), &[1u8]);
            index += 1;
        }
        for role in expected.get("refresh_reserve_roles").as_arr() {
            let instruction = &instructions[index];
            assert_eq!(instruction.kind(), InstructionKind::RefreshReserve);
            assert_eq!(
                instruction.program_id().as_str(),
                role_address(&fixture, "klend")
            );
            let reserve_addr = role_address(&fixture, role.as_str());
            assert_metas(
                &fixture,
                instruction,
                &[
                    (reserve_addr, false, true),
                    (role_address(&fixture, "market"), false, false),
                    (role_address(&fixture, "oracle"), false, false),
                    (role_address(&fixture, "klend"), false, false),
                    (role_address(&fixture, "klend"), false, false),
                    (role_address(&fixture, "klend"), false, false),
                ],
            );
            assert_eq!(instruction.data(), &[2, 218, 138, 235, 79, 201, 25, 102]);
            index += 1;
        }
        let refresh_obligation = &instructions[index];
        assert_eq!(
            refresh_obligation.kind(),
            InstructionKind::RefreshObligation
        );
        assert_eq!(
            refresh_obligation.program_id().as_str(),
            role_address(&fixture, "klend")
        );
        let expected_obligation_metas = json_metas(
            &fixture,
            expected.get("refresh_obligation_accounts").as_arr(),
        );
        assert_metas(&fixture, refresh_obligation, &expected_obligation_metas);
        assert_eq!(
            refresh_obligation.data(),
            &[33, 132, 147, 228, 151, 192, 72, 89]
        );
        index += 1;
        let borrow_ix = &instructions[index];
        assert_eq!(borrow_ix.kind(), InstructionKind::BorrowV2);
        assert_eq!(
            borrow_ix.program_id().as_str(),
            role_address(&fixture, "klend")
        );
        let expected_borrow_metas = json_metas(
            &fixture,
            expected.get("borrow_instruction_accounts").as_arr(),
        );
        assert_metas(&fixture, borrow_ix, &expected_borrow_metas);
        let expected_data = decode_hex(expected.get("borrow_instruction_data_hex").as_str());
        assert_eq!(borrow_ix.data(), expected_data.as_slice());
        assert_eq!(&borrow_ix.data()[..8], &BORROW_V2_DISCRIMINATOR);
        assert_eq!(
            u64::from_le_bytes(borrow_ix.data()[8..16].try_into().unwrap()),
            net
        );
        assert_eq!(instructions.len(), index + 1);

        // Only the wallet is a signer; no other signer or submit/sign action exists.
        let mut signers = BTreeSet::new();
        for instruction in instructions {
            for meta in instruction.accounts() {
                if meta.is_signer() {
                    signers.insert(meta.address().as_str().to_string());
                }
            }
        }
        assert_eq!(signers, BTreeSet::from([role_address(&fixture, "wallet")]));
    }
}

#[test]
fn t36_scope_borrow_uses_refreshed_round_and_sixth_feed_meta() {
    let fixture = fixture();
    let actions = position_support::load_json(
        "../../../fixtures/klend/position/scope/actions/t36_scope_actions.json",
    );
    let feed = actions.get("scopeFeed").as_str().to_string();
    let mut roles = fixture_accounts_by_role(&fixture);
    let mut reserve_addresses = Vec::new();
    for account in roles.values_mut() {
        if layout::decode_reserve(&account.data).is_ok() {
            configure_scope_reserve_data(&mut account.data, &feed, 13, 456);
            account.data[25] = 0;
            reserve_addresses.push(account.address.as_str().to_string());
        }
    }
    let target = address_by_role(&fixture, "reserve_target");
    let clock = clock(&fixture);
    let mut env = verified_case(&fixture, roles, &target, true, None);
    let observations = scope_observations(
        &reserve_addresses,
        &feed,
        1_000_000,
        6,
        clock.unix_timestamp,
        1_000_000,
        6,
        clock.unix_timestamp,
    );
    // Negative: stale Scope twap observation is rejected before planning.
    let stale = scope_observations(
        &reserve_addresses,
        &feed,
        1_000_000,
        6,
        clock.unix_timestamp.saturating_sub(1_000),
        1_000_000,
        6,
        clock.unix_timestamp.saturating_sub(1_000),
    );
    assert!(matches!(
        refresh_position(&env.verified, &stale),
        Err(position_support::collateral::position_risk::RiskError::PriceNotValid)
    ));
    let refresh = refresh_position(&env.verified, &observations).unwrap();
    let case = fixture.get("accept").get("first_borrow_fee_vector");
    let net = case.get("net_liquidity").as_u64();
    let request = plan_request(
        &fixture,
        &target,
        default_bounds(),
        observations,
        BorrowPlanContext {
            wallet_sol_balance: Some(1_000_000_000),
            ata_rent: None,
        },
    );
    let planned = plan_borrow_refreshed(
        &mut env.source,
        &env.verified,
        &refresh,
        NetLiquidityN::new(net).unwrap(),
        &request,
    )
    .unwrap();
    let plan = admit_plan(planned, &fixture, net, &target).unwrap().plan;
    let instructions = plan.instructions();
    let kinds: Vec<InstructionKind> = instructions
        .iter()
        .map(|instruction| instruction.kind())
        .collect();
    assert_eq!(kinds[0], InstructionKind::ComputeBudget);
    assert_eq!(
        kinds
            .iter()
            .filter(|kind| **kind == InstructionKind::RefreshReserve)
            .count(),
        env.verified.reserves().len()
    );
    assert_eq!(
        kinds
            .iter()
            .filter(|kind| **kind == InstructionKind::RefreshObligation)
            .count(),
        1
    );
    assert_eq!(
        kinds
            .iter()
            .filter(|kind| **kind == InstructionKind::BorrowV2)
            .count(),
        1
    );
    assert_eq!(kinds.last(), Some(&InstructionKind::BorrowV2));
    assert!(!kinds.iter().any(|kind| matches!(
        kind,
        InstructionKind::DepositCollateralV2
            | InstructionKind::WithdrawCollateralV2
            | InstructionKind::RepayV2
            | InstructionKind::InitObligation
            | InstructionKind::InitUserMetadata
    )));
    for instruction in instructions {
        if instruction.kind() != InstructionKind::RefreshReserve {
            continue;
        }
        let metas = instruction.accounts();
        assert_eq!(metas.len(), 6);
        assert!(!metas[2].is_writable() && !metas[2].is_signer());
        assert!(!metas[3].is_writable() && !metas[3].is_signer());
        assert!(!metas[4].is_writable() && !metas[4].is_signer());
        assert_eq!(metas[5].address().as_str(), feed.as_str());
        assert!(!metas[5].is_writable() && !metas[5].is_signer());
    }
    let last_refresh = instructions
        .iter()
        .filter(|instruction| instruction.kind() == InstructionKind::RefreshReserve)
        .last()
        .unwrap();
    assert_eq!(
        last_refresh.accounts()[0].address().as_str(),
        target.as_str()
    );
}

#[test]
fn t44_borrow_debt_empty_keeps_placeholders_and_ignores_collateral_farm() {
    let fixture = fixture();
    let actions = position_support::load_json(
        "../../../fixtures/klend/position/scope/actions/t36_scope_actions.json",
    );
    let feed = actions.get("scopeFeed").as_str().to_string();
    let mut roles = fixture_accounts_by_role(&fixture);
    let mut reserve_addresses = Vec::new();
    for account in roles.values_mut() {
        if layout::decode_reserve(&account.data).is_ok() {
            configure_scope_reserve_data(&mut account.data, &feed, 13, 456);
            account.data[25] = 0;
            reserve_addresses.push(account.address.as_str().to_string());
        }
    }
    let target = address_by_role(&fixture, "reserve_target");
    let clock = clock(&fixture);
    let mut env = verified_case(&fixture, roles, &target, true, None);
    let farm_key = solana_pubkey::Pubkey::new_from_array([0xc7; 32]);
    let farm_text = farm_key.to_string();
    let target_index = env
        .verified
        .reserves
        .iter()
        .position(|entry| entry.address == target)
        .unwrap();
    env.verified.reserves[target_index].reserve.farm_collateral = Some(farm_text.clone());
    for entry in &mut env.verified.reserves {
        entry.reserve.stale = true;
        entry.reserve.price_status = 0;
    }
    env.verified.obligation.stale = true;
    let observations = scope_observations(
        &reserve_addresses,
        &feed,
        1_000_000,
        6,
        clock.unix_timestamp,
        1_000_000,
        6,
        clock.unix_timestamp,
    );
    let refresh = refresh_position(&env.verified, &observations).unwrap();
    let case = fixture.get("accept").get("first_borrow_fee_vector");
    let net = case.get("net_liquidity").as_u64();
    let request = plan_request(
        &fixture,
        &target,
        default_bounds(),
        observations.clone(),
        BorrowPlanContext {
            wallet_sol_balance: Some(1_000_000_000),
            ata_rent: None,
        },
    );
    // Counterexample first: target debt farm config is rejected by the Debt planner.
    let mut debt = env.verified.clone();
    debt.reserves[target_index].reserve.farm_debt = Some(farm_text.clone());
    let debt_refresh = refresh_position(&debt, &observations).unwrap();
    assert_eq!(
        plan_borrow_refreshed(
            &mut env.source,
            &debt,
            &debt_refresh,
            NetLiquidityN::new(net).unwrap(),
            &request,
        )
        .unwrap_err(),
        PositionError::UnsupportedConfiguration
    );

    let planned = plan_borrow_refreshed(
        &mut env.source,
        &env.verified,
        &refresh,
        NetLiquidityN::new(net).unwrap(),
        &request,
    )
    .unwrap();
    let plan = admit_plan(planned, &fixture, net, &target).unwrap().plan;
    let instructions = plan.instructions();
    let kinds: Vec<InstructionKind> = instructions.iter().map(|i| i.kind()).collect();
    assert_eq!(kinds[0], InstructionKind::ComputeBudget);
    assert_eq!(
        kinds
            .iter()
            .filter(|k| **k == InstructionKind::RefreshReserve)
            .count(),
        env.verified.reserves().len()
    );
    assert_eq!(
        kinds
            .iter()
            .filter(|k| **k == InstructionKind::RefreshObligation)
            .count(),
        1
    );
    assert_eq!(
        kinds
            .iter()
            .filter(|k| **k == InstructionKind::BorrowV2)
            .count(),
        1
    );
    assert_eq!(kinds.last(), Some(&InstructionKind::BorrowV2));
    let refreshes: Vec<_> = instructions
        .iter()
        .filter(|i| i.kind() == InstructionKind::RefreshReserve)
        .collect();
    assert_eq!(
        refreshes.last().unwrap().accounts()[0].address().as_str(),
        target
    );
    assert!(refreshes.iter().all(|i| i.accounts().len() == 6));
    let main = instructions.last().unwrap();
    let metas = main.accounts();
    let deposit_count = refresh.obligation.deposits.len();
    assert_eq!(metas.len(), 15 + deposit_count);
    assert_eq!(metas[12].address().as_str(), KLEND_PROGRAM_TEXT_FOR_TEST);
    assert_eq!(metas[13].address().as_str(), KLEND_PROGRAM_TEXT_FOR_TEST);
    assert_eq!(metas[14].address().as_str(), FARMS_PROGRAM_ID_FOR_TEST);
    for index in [12, 13, 14] {
        assert!(!metas[index].is_signer(), "meta {index} must not sign");
        assert!(!metas[index].is_writable(), "meta {index} must be readonly");
    }
    for (offset, deposit) in refresh.obligation.deposits.iter().enumerate() {
        let meta = &metas[15 + offset];
        assert_eq!(meta.address().as_str(), deposit.reserve.as_str());
        assert!(meta.is_writable() && !meta.is_signer());
    }
    assert!(
        !metas
            .iter()
            .any(|meta| meta.address().as_str() == farm_text)
    );
    assert_eq!(
        &main.data()[..8],
        &BORROW_V2_DISCRIMINATOR,
        "borrow discriminator"
    );
    assert_eq!(&main.data()[8..], &net.to_le_bytes());
}

const KLEND_PROGRAM_TEXT_FOR_TEST: &str = "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD";
const FARMS_PROGRAM_ID_FOR_TEST: &str = "FarmsPZpWu9i7Kky8tPN37rs2TpmMrAZrC7S7vJa91Hr";
