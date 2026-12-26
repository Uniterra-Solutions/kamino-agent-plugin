//! T41 private stale/Farm contract tests.
//!
//! The private module is compiled by Rust path so no library public helper or
//! backdoor is added. This is a pure rule contract (no state machine); the
//! discrete input domain is enumerated exhaustively: four actions × four
//! target configurations × four non-target configurations = 64 combinations,
//! plus all eight stale-bit combinations and all source/price/farm failure
//! rows. Invalid/failure evidence is asserted before positive evidence.

#[path = "../src/position_farm.rs"]
mod position_farm;

use kamino_agent_data::position::{PositionAction, PositionError, PositionPlanUsage};
use kamino_agent_data::write::WriteErrorCode;

use position_farm::{
    CheckedPair, ContractFailure, ContractInput, ContractRequirements, CreateNewWarehouse,
    ExistingWarehouse, FarmAccountRequirement, FarmConfig, FarmOperationRequirement, FarmRole,
    FarmSide, MandatoryFreshPrice, NonTargetReserve, PairDisposition, PositionContract,
    PriceSupply, ReserveOracle, ReserveRefreshRequirement, ReserveRelation, RoleAccess,
    SourceFacts, StaleRefreshValue, TargetReserve, Warehouse, derive_contract, strictest_usage,
};

fn all_actions() -> [PositionAction; 4] {
    [
        PositionAction::deposit(100).expect("valid deposit"),
        PositionAction::withdraw_collateral(100).expect("valid withdraw"),
        PositionAction::repay(100).expect("valid repay"),
        PositionAction::borrow(100).expect("valid borrow"),
    ]
}

fn action_name(action: PositionAction) -> &'static str {
    match action {
        PositionAction::Deposit(_) => "deposit",
        PositionAction::Withdraw(_) => "withdraw",
        PositionAction::Repay(_) => "repay",
        PositionAction::Borrow(_) => "borrow",
    }
}

fn target_reserve(stale: bool, oracle: ReserveOracle) -> TargetReserve {
    TargetReserve {
        reserve: "USDC".to_string(),
        deposited: true,
        borrowed: false,
        stale,
        oracle,
    }
}

fn non_target_reserve(
    stale: bool,
    oracle: ReserveOracle,
    farm_config: FarmConfig,
) -> NonTargetReserve {
    NonTargetReserve {
        reserve: "cbBTC".to_string(),
        deposited: false,
        borrowed: true,
        stale,
        oracle,
        farm_config,
    }
}

fn base_source() -> SourceFacts {
    SourceFacts {
        batch_complete: true,
        strict_observed: true,
        scope_decode: true,
        base_usage: PositionPlanUsage::SimulationOnly,
        price_supply: PriceSupply::FreshSpotAndTwap,
    }
}

fn base_input(
    action: PositionAction,
    target_config: FarmConfig,
    non_target_config: FarmConfig,
) -> ContractInput {
    ContractInput {
        action,
        warehouse: Warehouse::Existing(ExistingWarehouse {
            obligation_stale: false,
            target: target_reserve(false, ReserveOracle::ScopeSingleSegment),
            non_targets: vec![non_target_reserve(
                false,
                ReserveOracle::ScopeSingleSegment,
                non_target_config,
            )],
        }),
        target_config,
        source: base_source(),
    }
}

fn set_stale_bits(input: &mut ContractInput, mask: u8) {
    let obligation = mask & 0b100 != 0;
    let target = mask & 0b010 != 0;
    let non_target = mask & 0b001 != 0;
    match &mut input.warehouse {
        Warehouse::Existing(existing) => {
            existing.obligation_stale = obligation;
            existing.target.stale = target;
            existing.non_targets[0].stale = non_target;
        }
        Warehouse::CreateNew(created) => {
            created.target.stale = target;
        }
    }
}

fn assert_failure(input: &ContractInput, expected: ContractFailure, expected_code: &str) {
    let failure = derive_contract(input).expect_err("counterexample must be rejected");
    assert_eq!(failure, expected);
    assert_eq!(failure.position_error().code(), expected_code);
    assert_eq!(failure.code(), expected_code);
}

fn checked_pair<'a>(
    contract: &'a PositionContract,
    relation: ReserveRelation,
    reserve: &str,
    side: FarmSide,
) -> &'a CheckedPair {
    contract
        .checked_pairs
        .iter()
        .find(|pair| pair.relation == relation && pair.reserve == reserve && pair.side == side)
        .unwrap_or_else(|| panic!("missing checked pair {relation:?}/{reserve}/{side:?}"))
}

fn refresh_for<'a, 'b>(
    requirements: &'b [ReserveRefreshRequirement],
    reserve: &str,
) -> &'b ReserveRefreshRequirement {
    requirements
        .iter()
        .find(|entry| entry.reserve == reserve)
        .unwrap_or_else(|| panic!("missing refresh requirement for {reserve}"))
}

fn price_for<'a>(prices: &'a [MandatoryFreshPrice], reserve: &str) -> &'a MandatoryFreshPrice {
    prices
        .iter()
        .find(|entry| entry.reserve == reserve)
        .unwrap_or_else(|| panic!("missing mandatory price for {reserve}"))
}

fn exhaustive_failure_code(failure: ContractFailure) -> &'static str {
    // Deliberately exhaustive match: adding a failure variant must update the
    // table test below instead of silently escaping the named table.
    match failure {
        ContractFailure::InvalidWarehouse => "ContractViolation",
        ContractFailure::IncompleteBatch => "SnapshotIncomplete",
        ContractFailure::LegacyApiUnsupported => "UnsupportedConfiguration",
        ContractFailure::NewPositionUnsupported => "UnsupportedConfiguration",
        ContractFailure::NonScopeUnsupported => "UnsupportedConfiguration",
        ContractFailure::ScopeDecodeMissing => "UnsupportedConfiguration",
        ContractFailure::ObligationStaleUnsupported => "ObligationStale",
        ContractFailure::TargetReserveStaleUnsupported => "ReserveStale",
        ContractFailure::NonTargetReserveStaleUnsupported => "ReserveStale",
        ContractFailure::TargetDebtFarmUnsupported => "UnsupportedConfiguration",
        ContractFailure::TargetCollateralFarmUnsupportedPath => "CollateralStakedInFarm",
        ContractFailure::NonTargetDebtFarmUnsupportedPath => "UnsupportedConfiguration",
        ContractFailure::NonTargetCollateralFarmUnsupportedPath => "CollateralStakedInFarm",
        ContractFailure::MissingMandatoryPrice => "PriceInvalid",
        ContractFailure::OldCachedPriceRejected => "PriceInvalid",
        ContractFailure::SameSlotNoPriceRejected => "PriceInvalid",
        ContractFailure::MissingTwapRejected => "PriceInvalid",
    }
}

#[test]
fn t41_contract_counterexamples_then_positive_evidence() {
    // ---------------------------------------------------------------------
    // Counterexamples first.
    // ---------------------------------------------------------------------

    // Failure table: every named row maps to one existing fixed error code
    // with a unique name and no new public code.
    let all_failures = ContractFailure::ALL;
    assert_eq!(all_failures.len(), 17);
    let mut seen_names = std::collections::BTreeSet::new();
    for failure in all_failures {
        assert!(
            seen_names.insert(failure.as_str()),
            "duplicate failure name"
        );
        let expected = exhaustive_failure_code(failure);
        assert_eq!(failure.code(), expected, "failure row {:?}", failure);
        assert_eq!(
            failure.position_error().code(),
            expected,
            "position error row {:?}",
            failure
        );
        assert!(
            failure
                .as_str()
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte == b'_'),
            "failure name must be a named snake_case row"
        );
    }
    assert_eq!(
        ContractFailure::InvalidWarehouse.position_error(),
        PositionError::Write {
            code: WriteErrorCode::ContractViolation
        }
    );
    assert_eq!(
        ContractFailure::ObligationStaleUnsupported.position_error(),
        PositionError::Write {
            code: WriteErrorCode::ObligationStale
        }
    );
    assert_eq!(
        ContractFailure::TargetReserveStaleUnsupported.position_error(),
        PositionError::Write {
            code: WriteErrorCode::ReserveStale
        }
    );
    assert_eq!(
        ContractFailure::NonTargetReserveStaleUnsupported.position_error(),
        PositionError::Write {
            code: WriteErrorCode::ReserveStale
        }
    );
    assert_eq!(
        ContractFailure::TargetCollateralFarmUnsupportedPath.position_error(),
        PositionError::Write {
            code: WriteErrorCode::CollateralStakedInFarm
        }
    );
    assert_eq!(
        ContractFailure::MissingMandatoryPrice.position_error(),
        PositionError::PriceInvalid
    );

    // Invalid warehouse boundaries: empty target, duplicate/aliased
    // non-target, orphan non-target (neither deposited nor borrowed), and
    // empty create-new target.
    let deposit = PositionAction::deposit(100).unwrap();
    let mut input = base_input(deposit, FarmConfig::NONE, FarmConfig::NONE);
    if let Warehouse::Existing(existing) = &mut input.warehouse {
        existing.target.reserve.clear();
    }
    assert_failure(
        &input,
        ContractFailure::InvalidWarehouse,
        "ContractViolation",
    );

    let mut input = base_input(deposit, FarmConfig::NONE, FarmConfig::NONE);
    if let Warehouse::Existing(existing) = &mut input.warehouse {
        let duplicate = existing.non_targets[0].clone();
        existing.non_targets.push(duplicate);
    }
    assert_failure(
        &input,
        ContractFailure::InvalidWarehouse,
        "ContractViolation",
    );

    let mut input = base_input(deposit, FarmConfig::NONE, FarmConfig::NONE);
    if let Warehouse::Existing(existing) = &mut input.warehouse {
        existing.non_targets[0].reserve = "USDC".to_string();
    }
    assert_failure(
        &input,
        ContractFailure::InvalidWarehouse,
        "ContractViolation",
    );

    let mut input = base_input(deposit, FarmConfig::NONE, FarmConfig::NONE);
    if let Warehouse::Existing(existing) = &mut input.warehouse {
        existing.non_targets[0].deposited = false;
        existing.non_targets[0].borrowed = false;
    }
    assert_failure(
        &input,
        ContractFailure::InvalidWarehouse,
        "ContractViolation",
    );

    let created = ContractInput {
        action: deposit,
        warehouse: Warehouse::CreateNew(CreateNewWarehouse {
            target: TargetReserve {
                reserve: String::new(),
                deposited: false,
                borrowed: false,
                stale: false,
                oracle: ReserveOracle::ScopeSingleSegment,
            },
        }),
        target_config: FarmConfig::NONE,
        source: base_source(),
    };
    assert_failure(
        &created,
        ContractFailure::InvalidWarehouse,
        "ContractViolation",
    );

    // Incomplete batch B rejects every stale combination with
    // SnapshotIncomplete before any stale/farm admission.
    for mask in 0..8u8 {
        let mut input = base_input(deposit, FarmConfig::COLLATERAL_ONLY, FarmConfig::BOTH);
        set_stale_bits(&mut input, mask);
        input.source.batch_complete = false;
        assert_failure(
            &input,
            ContractFailure::IncompleteBatch,
            "SnapshotIncomplete",
        );
    }

    // Non-Scope reserves never enter the extension: clean rejects as
    // UnsupportedConfiguration; obligation stale keeps ObligationStale;
    // target or non-target stale keeps ReserveStale in old precedence order.
    for mask in 0..8u8 {
        let mut input = base_input(deposit, FarmConfig::NONE, FarmConfig::NONE);
        if let Warehouse::Existing(existing) = &mut input.warehouse {
            existing.target.oracle = ReserveOracle::NonScope;
            existing.non_targets[0].oracle = ReserveOracle::NonScope;
        }
        input.source.scope_decode = false;
        set_stale_bits(&mut input, mask);
        let (expected, code) = match mask {
            0b000 => (
                ContractFailure::NonScopeUnsupported,
                "UnsupportedConfiguration",
            ),
            0b001 => (
                ContractFailure::NonTargetReserveStaleUnsupported,
                "ReserveStale",
            ),
            0b010 | 0b011 => (
                ContractFailure::TargetReserveStaleUnsupported,
                "ReserveStale",
            ),
            _ => (
                ContractFailure::ObligationStaleUnsupported,
                "ObligationStale",
            ),
        };
        assert_failure(&input, expected, code);
    }

    // Legacy old API is not relaxed: all stale combinations keep old stale
    // failures or reject clean legacy; farm configurations keep old farm
    // rejections even when the warehouse is otherwise fresh.
    for mask in 0..8u8 {
        let mut input = base_input(deposit, FarmConfig::NONE, FarmConfig::NONE);
        input.source.strict_observed = false;
        set_stale_bits(&mut input, mask);
        let (expected, code) = match mask {
            0b000 => (
                ContractFailure::LegacyApiUnsupported,
                "UnsupportedConfiguration",
            ),
            0b001 => (
                ContractFailure::NonTargetReserveStaleUnsupported,
                "ReserveStale",
            ),
            0b010 | 0b011 => (
                ContractFailure::TargetReserveStaleUnsupported,
                "ReserveStale",
            ),
            _ => (
                ContractFailure::ObligationStaleUnsupported,
                "ObligationStale",
            ),
        };
        assert_failure(&input, expected, code);
    }
    let mut legacy_farm = base_input(deposit, FarmConfig::COLLATERAL_ONLY, FarmConfig::NONE);
    legacy_farm.source.strict_observed = false;
    assert_failure(
        &legacy_farm,
        ContractFailure::TargetCollateralFarmUnsupportedPath,
        "CollateralStakedInFarm",
    );
    let mut legacy_farm = base_input(deposit, FarmConfig::DEBT_ONLY, FarmConfig::NONE);
    legacy_farm.source.strict_observed = false;
    assert_failure(
        &legacy_farm,
        ContractFailure::TargetDebtFarmUnsupported,
        "UnsupportedConfiguration",
    );
    let mut legacy_farm = base_input(deposit, FarmConfig::NONE, FarmConfig::BOTH);
    legacy_farm.source.strict_observed = false;
    assert_failure(
        &legacy_farm,
        ContractFailure::NonTargetCollateralFarmUnsupportedPath,
        "CollateralStakedInFarm",
    );
    let mut legacy_farm = base_input(deposit, FarmConfig::NONE, FarmConfig::DEBT_ONLY);
    legacy_farm.source.strict_observed = false;
    assert_failure(
        &legacy_farm,
        ContractFailure::NonTargetDebtFarmUnsupportedPath,
        "UnsupportedConfiguration",
    );

    // New position is rejected for every extension input: stale target keeps
    // ReserveStale, collateral farm keeps CollateralStakedInFarm, debt farm is
    // UnsupportedConfiguration, and clean new position is explicitly rejected.
    let new_base = |target_config: FarmConfig, stale: bool| ContractInput {
        action: deposit,
        warehouse: Warehouse::CreateNew(CreateNewWarehouse {
            target: TargetReserve {
                reserve: "USDC".to_string(),
                deposited: false,
                borrowed: false,
                stale,
                oracle: ReserveOracle::ScopeSingleSegment,
            },
        }),
        target_config,
        source: base_source(),
    };
    assert_failure(
        &new_base(FarmConfig::NONE, true),
        ContractFailure::TargetReserveStaleUnsupported,
        "ReserveStale",
    );
    assert_failure(
        &new_base(FarmConfig::COLLATERAL_ONLY, false),
        ContractFailure::TargetCollateralFarmUnsupportedPath,
        "CollateralStakedInFarm",
    );
    assert_failure(
        &new_base(FarmConfig::DEBT_ONLY, false),
        ContractFailure::TargetDebtFarmUnsupported,
        "UnsupportedConfiguration",
    );
    assert_failure(
        &new_base(FarmConfig::BOTH, false),
        ContractFailure::TargetDebtFarmUnsupported,
        "UnsupportedConfiguration",
    );
    assert_failure(
        &new_base(FarmConfig::NONE, false),
        ContractFailure::NewPositionUnsupported,
        "UnsupportedConfiguration",
    );

    // NoExternalDecode can carry ExecuteAllowed but cannot bypass the Scope
    // extension capability: clean Scope input rejects ScopeDecodeMissing; stale
    // input still rejects with old stale code; plain non-Scope rejects
    // NonScopeUnsupported.
    let mut no_decode = base_input(deposit, FarmConfig::NONE, FarmConfig::NONE);
    no_decode.source.scope_decode = false;
    no_decode.source.base_usage = PositionPlanUsage::ExecuteAllowed;
    assert_failure(
        &no_decode,
        ContractFailure::ScopeDecodeMissing,
        "UnsupportedConfiguration",
    );
    set_stale_bits(&mut no_decode, 0b111);
    assert_failure(
        &no_decode,
        ContractFailure::ObligationStaleUnsupported,
        "ObligationStale",
    );
    let mut no_decode_farm = base_input(deposit, FarmConfig::COLLATERAL_ONLY, FarmConfig::NONE);
    no_decode_farm.source.scope_decode = false;
    no_decode_farm.source.base_usage = PositionPlanUsage::ExecuteAllowed;
    assert_failure(
        &no_decode_farm,
        ContractFailure::TargetCollateralFarmUnsupportedPath,
        "CollateralStakedInFarm",
    );
    let mut plain_non_scope = base_input(deposit, FarmConfig::NONE, FarmConfig::NONE);
    if let Warehouse::Existing(existing) = &mut plain_non_scope.warehouse {
        existing.target.oracle = ReserveOracle::NonScope;
        existing.non_targets[0].oracle = ReserveOracle::NonScope;
    }
    plain_non_scope.source.scope_decode = false;
    assert_failure(
        &plain_non_scope,
        ContractFailure::NonScopeUnsupported,
        "UnsupportedConfiguration",
    );

    // A stale non-Scope reserve cannot free-ride on another Scope reserve.
    let mut mixed = base_input(deposit, FarmConfig::NONE, FarmConfig::NONE);
    if let Warehouse::Existing(existing) = &mut mixed.warehouse {
        existing.target.oracle = ReserveOracle::ScopeSingleSegment;
        existing.non_targets[0].oracle = ReserveOracle::NonScope;
        existing.non_targets[0].stale = true;
    }
    assert_failure(
        &mixed,
        ContractFailure::NonTargetReserveStaleUnsupported,
        "ReserveStale",
    );
    let mut mixed = base_input(deposit, FarmConfig::NONE, FarmConfig::NONE);
    if let Warehouse::Existing(existing) = &mut mixed.warehouse {
        existing.target.oracle = ReserveOracle::NonScope;
        existing.target.stale = true;
        existing.non_targets[0].oracle = ReserveOracle::ScopeSingleSegment;
    }
    assert_failure(
        &mixed,
        ContractFailure::TargetReserveStaleUnsupported,
        "ReserveStale",
    );

    // Non-Scope path also rejects all configured farms with old codes, even
    // when no stale bit is set.
    let mut non_scope_farm = base_input(deposit, FarmConfig::COLLATERAL_ONLY, FarmConfig::NONE);
    if let Warehouse::Existing(existing) = &mut non_scope_farm.warehouse {
        existing.target.oracle = ReserveOracle::NonScope;
        existing.non_targets[0].oracle = ReserveOracle::NonScope;
    }
    assert_failure(
        &non_scope_farm,
        ContractFailure::TargetCollateralFarmUnsupportedPath,
        "CollateralStakedInFarm",
    );
    let mut non_scope_farm = base_input(deposit, FarmConfig::NONE, FarmConfig::COLLATERAL_ONLY);
    if let Warehouse::Existing(existing) = &mut non_scope_farm.warehouse {
        existing.target.oracle = ReserveOracle::NonScope;
        existing.non_targets[0].oracle = ReserveOracle::NonScope;
    }
    assert_failure(
        &non_scope_farm,
        ContractFailure::NonTargetCollateralFarmUnsupportedPath,
        "CollateralStakedInFarm",
    );
    let mut non_scope_farm = base_input(deposit, FarmConfig::NONE, FarmConfig::DEBT_ONLY);
    if let Warehouse::Existing(existing) = &mut non_scope_farm.warehouse {
        existing.target.oracle = ReserveOracle::NonScope;
        existing.non_targets[0].oracle = ReserveOracle::NonScope;
    }
    assert_failure(
        &non_scope_farm,
        ContractFailure::NonTargetDebtFarmUnsupportedPath,
        "UnsupportedConfiguration",
    );

    // Target debt Farm configuration is rejected for every action, including
    // debt-only and both-sides configs (and even when the action side itself
    // is Collateral).
    for action in all_actions() {
        for target_config in [FarmConfig::DEBT_ONLY, FarmConfig::BOTH] {
            let input = base_input(action, target_config, FarmConfig::NONE);
            assert_failure(
                &input,
                ContractFailure::TargetDebtFarmUnsupported,
                "UnsupportedConfiguration",
            );
        }
    }

    // Mandatory fresh price counterexamples all reject PriceInvalid: missing
    // spot/TWAP, old cached reserve price, same-slot None fallback, missing
    // TWAP. Even a fresh warehouse with all stale bits clean still needs a
    // current-round explicit price for target and non-target.
    for (supply, expected) in [
        (
            PriceSupply::MissingPrice,
            ContractFailure::MissingMandatoryPrice,
        ),
        (
            PriceSupply::OldCache,
            ContractFailure::OldCachedPriceRejected,
        ),
        (
            PriceSupply::SameSlotNone,
            ContractFailure::SameSlotNoPriceRejected,
        ),
        (
            PriceSupply::MissingTwap,
            ContractFailure::MissingTwapRejected,
        ),
    ] {
        let mut input = base_input(deposit, FarmConfig::COLLATERAL_ONLY, FarmConfig::BOTH);
        assert_eq!(input.source.price_supply, PriceSupply::FreshSpotAndTwap);
        input.source.price_supply = supply;
        assert_failure(&input, expected, "PriceInvalid");
    }

    // Side is derived only from the complete action, never from the old
    // `allow_create_new` / `target_requires_referrer_state` guesses. Withdraw
    // and repay share the same old false/false flags yet require opposite
    // sides; borrow is not guessed as collateral because of its old boolean.
    for action in all_actions() {
        let allow_create_new = matches!(action, PositionAction::Deposit(_));
        let target_requires_referrer_state = matches!(action, PositionAction::Borrow(_));
        let side = FarmSide::for_action(action);
        let expected = match action {
            PositionAction::Deposit(_) | PositionAction::Withdraw(_) => FarmSide::Collateral,
            PositionAction::Repay(_) | PositionAction::Borrow(_) => FarmSide::Debt,
        };
        assert_eq!(side, expected, "side for {}", action_name(action));
        assert_eq!(
            side == FarmSide::Debt,
            matches!(action, PositionAction::Repay(_) | PositionAction::Borrow(_))
        );
        match action {
            PositionAction::Deposit(_) => {
                assert!(allow_create_new && !target_requires_referrer_state);
                assert_eq!(side, FarmSide::Collateral);
            }
            PositionAction::Withdraw(_) => {
                assert!(!allow_create_new && !target_requires_referrer_state);
                assert_eq!(side, FarmSide::Collateral);
            }
            PositionAction::Repay(_) => {
                assert!(!allow_create_new && !target_requires_referrer_state);
                assert_eq!(side, FarmSide::Debt);
            }
            PositionAction::Borrow(_) => {
                assert!(!allow_create_new && target_requires_referrer_state);
                assert_eq!(side, FarmSide::Debt);
            }
        }
    }

    // Strictest usage rule table: extension capability always forces
    // SimulationOnly; only without extension capability may ExecuteAllowed
    // remain ExecuteAllowed.
    assert_eq!(
        strictest_usage(PositionPlanUsage::ExecuteAllowed, true),
        PositionPlanUsage::SimulationOnly
    );
    assert_eq!(
        strictest_usage(PositionPlanUsage::SimulationOnly, true),
        PositionPlanUsage::SimulationOnly
    );
    assert_eq!(
        strictest_usage(PositionPlanUsage::ExecuteAllowed, false),
        PositionPlanUsage::ExecuteAllowed
    );
    assert_eq!(
        strictest_usage(PositionPlanUsage::SimulationOnly, false),
        PositionPlanUsage::SimulationOnly
    );

    // ---------------------------------------------------------------------
    // Positive evidence.
    // ---------------------------------------------------------------------

    // Exhaustive 64-combination rule grid: 4 actions × 4 target configs × 4
    // non-target configs. Every combination uses the T40-like 111 stale bits.
    let mut grid_total = 0usize;
    let mut grid_success = 0usize;
    let mut grid_target_debt_fail = 0usize;
    let mut grid_sync_roles = 0usize;
    let mut grid_placeholder = 0usize;
    for action in all_actions() {
        for target_config in FarmConfig::ALL {
            for non_target_config in FarmConfig::ALL {
                grid_total += 1;
                let mut input = base_input(action, target_config, non_target_config);
                set_stale_bits(&mut input, 0b111);
                let result = derive_contract(&input);
                if target_config.debt {
                    let failure = result.expect_err("target debt farm must be rejected");
                    assert_eq!(failure, ContractFailure::TargetDebtFarmUnsupported);
                    assert_eq!(failure.code(), "UnsupportedConfiguration");
                    grid_target_debt_fail += 1;
                    continue;
                }
                let contract = result.expect("supported target config must succeed");
                grid_success += 1;
                let side = FarmSide::for_action(action);
                assert_eq!(contract.action, action);
                assert_eq!(contract.side, side);
                assert_eq!(
                    contract.usage_ceiling,
                    PositionPlanUsage::SimulationOnly,
                    "extension is always simulation-only"
                );
                assert!(contract.scope_decode_required);

                // Stale pending values: obligation, target and non-target all
                // observed stale=1 and admitted together; every reserve is
                // refreshed explicitly in non-target-then-target order.
                assert!(contract.requirements.obligation_refresh_required);
                assert_eq!(
                    contract.requirements.reserve_refresh_order,
                    vec!["cbBTC".to_string(), "USDC".to_string()]
                );
                assert_eq!(
                    contract.obligation_refresh.stale_pending,
                    StaleRefreshValue::RefreshWithExplicitPrice
                );
                assert!(contract.obligation_refresh.refresh_required);
                assert_eq!(
                    contract.target_refresh.stale_pending,
                    StaleRefreshValue::RefreshWithExplicitPrice
                );
                assert_eq!(contract.target_refresh.relation, ReserveRelation::Target);
                assert_eq!(
                    contract.target_refresh.oracle,
                    ReserveOracle::ScopeSingleSegment
                );
                assert!(contract.target_refresh.refresh_required);
                assert!(contract.target_refresh.explicit_current_price_required);
                assert_eq!(contract.non_target_refreshes.len(), 1);
                let non_target = refresh_for(&contract.non_target_refreshes, "cbBTC");
                assert_eq!(non_target.relation, ReserveRelation::NonTarget);
                assert_eq!(
                    non_target.stale_pending,
                    StaleRefreshValue::RefreshWithExplicitPrice
                );
                assert!(non_target.refresh_required);
                assert!(non_target.explicit_current_price_required);

                // Mandatory current-round price for every reserve, regardless
                // of stale bit, stale cache/fallback, or missing TWAP.
                assert_eq!(contract.mandatory_fresh_prices.len(), 2);
                assert_eq!(
                    contract
                        .mandatory_fresh_prices
                        .iter()
                        .map(|entry| entry.reserve.as_str())
                        .collect::<Vec<_>>(),
                    vec!["cbBTC", "USDC"]
                );
                for price in &contract.mandatory_fresh_prices {
                    assert_eq!(price.oracle, ReserveOracle::ScopeSingleSegment);
                    assert_eq!(
                        price.stale_pending,
                        StaleRefreshValue::RefreshWithExplicitPrice
                    );
                    assert!(price.must_use_current_round_price);
                    assert!(price.must_not_use_old_cache);
                    assert!(price.must_not_accept_same_slot_none);
                    assert!(price.spot_and_twap_required);
                }
                assert_eq!(
                    price_for(&contract.mandatory_fresh_prices, "USDC").relation,
                    ReserveRelation::Target
                );
                assert_eq!(
                    price_for(&contract.mandatory_fresh_prices, "cbBTC").relation,
                    ReserveRelation::NonTarget
                );

                // Checked `(reserve, side)` pairs: target Collateral/Debt and
                // non-target Collateral/Debt. Non-target configs are checked
                // but never enter this CPI; target debt config never reaches
                // here; target collateral is only synced when it is the action
                // side (deposit/withdraw).
                assert_eq!(contract.checked_pairs.len(), 4);
                let target_collateral = checked_pair(
                    &contract,
                    ReserveRelation::Target,
                    "USDC",
                    FarmSide::Collateral,
                );
                assert_eq!(target_collateral.configured, target_config.collateral);
                let target_debt =
                    checked_pair(&contract, ReserveRelation::Target, "USDC", FarmSide::Debt);
                assert!(
                    !target_debt.configured,
                    "target debt config rejected earlier"
                );
                assert_eq!(
                    target_debt.disposition,
                    if side == FarmSide::Debt {
                        PairDisposition::TargetPlaceholder
                    } else {
                        PairDisposition::TargetOppositeSideNotInOperation
                    }
                );
                assert_eq!(
                    target_collateral.disposition,
                    if side == FarmSide::Collateral {
                        if target_config.collateral {
                            PairDisposition::TargetSync
                        } else {
                            PairDisposition::TargetPlaceholder
                        }
                    } else {
                        PairDisposition::TargetOppositeSideNotInOperation
                    }
                );
                for pair_side in FarmSide::ALL {
                    let non_target_pair =
                        checked_pair(&contract, ReserveRelation::NonTarget, "cbBTC", pair_side);
                    assert_eq!(
                        non_target_pair.configured,
                        non_target_config.configured(pair_side)
                    );
                    assert_eq!(
                        non_target_pair.disposition,
                        PairDisposition::NonTargetNotInOperation,
                        "non-target config never enters target CPI"
                    );
                }

                // Farm operation roles: only deposit/withdraw with configured
                // target collateral gets UserState+FarmState sync roles.
                let farm = &contract.requirements.farm;
                assert_eq!(farm.side, side);
                assert_eq!(farm.farms_program, FarmAccountRequirement::FARMS_PROGRAM);
                assert_eq!(farm.farms_program.role, FarmRole::FarmsProgram);
                assert_eq!(farm.farms_program.access, RoleAccess::ReadonlyExecutable);
                let expect_sync = side == FarmSide::Collateral && target_config.collateral;
                assert_eq!(farm.sync_enabled, expect_sync);
                if expect_sync {
                    grid_sync_roles += 1;
                    assert_eq!(
                        farm.sync_roles,
                        vec![
                            FarmAccountRequirement::USER_STATE,
                            FarmAccountRequirement::FARM_STATE
                        ]
                    );
                    assert_eq!(farm.sync_roles[0].role, FarmRole::UserState);
                    assert_eq!(farm.sync_roles[0].access, RoleAccess::WritableNonSigner);
                    assert_eq!(farm.sync_roles[1].role, FarmRole::FarmState);
                    assert_eq!(farm.sync_roles[1].access, RoleAccess::WritableNonSigner);
                    assert_eq!(farm.readonly_placeholder_count, 0);
                } else {
                    grid_placeholder += 1;
                    assert!(farm.sync_roles.is_empty());
                    assert_eq!(farm.readonly_placeholder_count, 2);
                }
            }
        }
    }
    assert_eq!(grid_total, 64);
    assert_eq!(grid_success, 32);
    assert_eq!(grid_target_debt_fail, 32);
    assert_eq!(grid_sync_roles, 8);
    assert_eq!(grid_placeholder, 24);

    // Source stale-bit combinations on the eligible existing Scope path: all
    // eight combinations succeed; pending values mirror the three bits and
    // mandatory current-round prices remain required even when bits are clean.
    for mask in 0..8u8 {
        let mut input = base_input(deposit, FarmConfig::NONE, FarmConfig::NONE);
        set_stale_bits(&mut input, mask);
        let contract = derive_contract(&input).expect("all 8 stale-bit combos admitted");
        let obligation = mask & 0b100 != 0;
        let target = mask & 0b010 != 0;
        let non_target = mask & 0b001 != 0;
        assert_eq!(
            contract.obligation_refresh.stale_pending,
            StaleRefreshValue::from_stale(obligation)
        );
        assert_eq!(
            contract.target_refresh.stale_pending,
            StaleRefreshValue::from_stale(target)
        );
        assert_eq!(
            refresh_for(&contract.non_target_refreshes, "cbBTC").stale_pending,
            StaleRefreshValue::from_stale(non_target)
        );
        assert_eq!(
            price_for(&contract.mandatory_fresh_prices, "USDC").stale_pending,
            StaleRefreshValue::from_stale(target)
        );
        assert_eq!(
            price_for(&contract.mandatory_fresh_prices, "cbBTC").stale_pending,
            StaleRefreshValue::from_stale(non_target)
        );
        assert_eq!(contract.side, FarmSide::Collateral);
        assert_eq!(contract.usage_ceiling, PositionPlanUsage::SimulationOnly);
        assert!(contract.scope_decode_required);
    }

    // Source usage ceiling is narrowed: a source claiming ExecuteAllowed
    // (NoExternalDecode shape) still yields SimulationOnly once Scope decode
    // and extension capability are present, never ExecuteAllowed.
    let mut elevated = base_input(
        PositionAction::repay(100).unwrap(),
        FarmConfig::COLLATERAL_ONLY,
        FarmConfig::NONE,
    );
    set_stale_bits(&mut elevated, 0b111);
    elevated.source.base_usage = PositionPlanUsage::ExecuteAllowed;
    let contract = derive_contract(&elevated).expect("strictest ceiling narrows");
    assert_eq!(contract.usage_ceiling, PositionPlanUsage::SimulationOnly);
    assert_eq!(contract.side, FarmSide::Debt);
    assert!(contract.requirements.farm.sync_roles.is_empty());
    assert_eq!(contract.requirements.farm.readonly_placeholder_count, 2);

    // Refresh order: deposits first, then borrows, deduplicated once, target
    // last; mandatory prices and non-target refreshes follow that order.
    let order_input = ContractInput {
        action: deposit,
        warehouse: Warehouse::Existing(ExistingWarehouse {
            obligation_stale: false,
            target: target_reserve(false, ReserveOracle::ScopeSingleSegment),
            non_targets: vec![
                NonTargetReserve {
                    reserve: "B2".to_string(),
                    deposited: false,
                    borrowed: true,
                    stale: false,
                    oracle: ReserveOracle::ScopeSingleSegment,
                    farm_config: FarmConfig::NONE,
                },
                NonTargetReserve {
                    reserve: "D1".to_string(),
                    deposited: true,
                    borrowed: false,
                    stale: false,
                    oracle: ReserveOracle::ScopeSingleSegment,
                    farm_config: FarmConfig::NONE,
                },
                NonTargetReserve {
                    reserve: "B1".to_string(),
                    deposited: false,
                    borrowed: true,
                    stale: false,
                    oracle: ReserveOracle::ScopeSingleSegment,
                    farm_config: FarmConfig::NONE,
                },
                NonTargetReserve {
                    reserve: "DB".to_string(),
                    deposited: true,
                    borrowed: true,
                    stale: true,
                    oracle: ReserveOracle::ScopeSingleSegment,
                    farm_config: FarmConfig::BOTH,
                },
            ],
        }),
        target_config: FarmConfig::NONE,
        source: base_source(),
    };
    let contract = derive_contract(&order_input).expect("multi-reserve warehouse");
    assert_eq!(
        contract.requirements.reserve_refresh_order,
        vec![
            "D1".to_string(),
            "DB".to_string(),
            "B2".to_string(),
            "B1".to_string(),
            "USDC".to_string()
        ]
    );
    assert_eq!(
        contract
            .mandatory_fresh_prices
            .iter()
            .map(|entry| entry.reserve.as_str())
            .collect::<Vec<_>>(),
        vec!["D1", "DB", "B2", "B1", "USDC"]
    );
    assert_eq!(
        contract
            .non_target_refreshes
            .iter()
            .map(|entry| entry.reserve.as_str())
            .collect::<Vec<_>>(),
        vec!["D1", "DB", "B2", "B1"]
    );
    assert_eq!(contract.checked_pairs.len(), 2 + 4 * 2);
    assert!(
        refresh_for(&contract.non_target_refreshes, "DB")
            .stale_pending
            .is_pending()
    );
    assert!(
        !refresh_for(&contract.non_target_refreshes, "D1")
            .stale_pending
            .is_pending()
    );
    for reserve in ["D1", "DB", "B2", "B1"] {
        for pair_side in FarmSide::ALL {
            let pair = checked_pair(&contract, ReserveRelation::NonTarget, reserve, pair_side);
            assert_eq!(pair.disposition, PairDisposition::NonTargetNotInOperation);
        }
    }

    // Boundary: an existing warehouse with only the target reserve succeeds
    // with a one-entry refresh order, one mandatory price and only the two
    // target checked pairs.
    let target_only = ContractInput {
        action: PositionAction::withdraw_all(),
        warehouse: Warehouse::Existing(ExistingWarehouse {
            obligation_stale: false,
            target: target_reserve(false, ReserveOracle::ScopeSingleSegment),
            non_targets: Vec::new(),
        }),
        target_config: FarmConfig::COLLATERAL_ONLY,
        source: base_source(),
    };
    let contract = derive_contract(&target_only).expect("target-only existing position");
    assert_eq!(contract.side, FarmSide::Collateral);
    assert_eq!(
        contract.requirements.reserve_refresh_order,
        vec!["USDC".to_string()]
    );
    assert_eq!(contract.non_target_refreshes.len(), 0);
    assert_eq!(contract.mandatory_fresh_prices.len(), 1);
    assert_eq!(contract.checked_pairs.len(), 2);
    assert!(contract.requirements.farm.sync_enabled);
    assert_eq!(contract.requirements.farm.sync_roles.len(), 2);
    assert_eq!(contract.requirements.farm.readonly_placeholder_count, 0);
    assert_eq!(
        checked_pair(
            &contract,
            ReserveRelation::Target,
            "USDC",
            FarmSide::Collateral
        )
        .disposition,
        PairDisposition::TargetSync
    );
    assert_eq!(
        checked_pair(&contract, ReserveRelation::Target, "USDC", FarmSide::Debt).disposition,
        PairDisposition::TargetOppositeSideNotInOperation
    );

    // Observable positive invariants for role/pair tables: only the supported
    // target collateral config yields sync roles; placeholder always keeps the
    // readonly executable Farms program, and no non-target config adds roles.
    let no_farm = derive_contract(&base_input(deposit, FarmConfig::NONE, FarmConfig::BOTH))
        .expect("placeholder target config");
    let req: &ContractRequirements = &no_farm.requirements;
    let farm: &FarmOperationRequirement = &req.farm;
    assert!(!farm.sync_enabled);
    assert!(farm.sync_roles.is_empty());
    assert_eq!(farm.readonly_placeholder_count, 2);
    assert_eq!(
        farm.farms_program,
        FarmAccountRequirement {
            role: FarmRole::FarmsProgram,
            access: RoleAccess::ReadonlyExecutable
        }
    );
    assert_eq!(no_farm.usage_ceiling, PositionPlanUsage::SimulationOnly);
    assert!(no_farm.scope_decode_required);
}
