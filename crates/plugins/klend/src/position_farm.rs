//! T41 private stale/Farm contract.
//!
//! This module is deliberately private to the KLend plugin: it defines no
//! public DTO, no new public constructor, no new instruction kind and no new
//! task or schema shape. It is the single pure-rule table from which later
//! slices derive stale refresh, mandatory current-round prices, checked
//! `(reserve, side)` pairs, V2 Farm synchronization requirements, usage
//! ceilings and the named failure table.
//!
//! Scope of the extension (architecture §15.1–§15.2):
//! - only an existing obligation on the observed Scope simulation-only path;
//! - the V2 side is derived from the complete `PositionAction` only
//!   (`deposit`/`withdraw` = Collateral, `repay`/`borrow` = Debt), never from
//!   old `allow_create_new` / `target_requires_referrer_state` guesses;
//! - every stale reserve must itself be supported single-segment Scope;
//! - target collateral Farm sync is allowed only on the supported path, target
//!   debt Farm configuration is always rejected, and non-target Farm
//!   configurations are checked but never enter this operation's CPI;
//! - every reserve (target and non-target) requires an explicit valid price in
//!   the current round, regardless of its stale bit or zero time delta;
//! - any accepted extension is `SimulationOnly`, taking the strictest ceiling
//!   between the source and the extension capability.

#![allow(dead_code)]

use uniclaviger_data::position::{PositionAction, PositionError, PositionPlanUsage};
use uniclaviger_data::write::WriteErrorCode;

#[path = "position_farm/layout.rs"]
pub(crate) mod layout;

pub(crate) use layout::FarmSide;

/// Side of a KLend reserve whose Farm configuration participates in V2.
/// Reuses the shared Farms layout side type so the action mapping has one owner.

/// Whether a reserve carries a configured Farm on each side.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub(crate) struct FarmConfig {
    pub(crate) collateral: bool,
    pub(crate) debt: bool,
}

impl FarmConfig {
    pub(crate) const NONE: Self = Self {
        collateral: false,
        debt: false,
    };
    pub(crate) const COLLATERAL_ONLY: Self = Self {
        collateral: true,
        debt: false,
    };
    pub(crate) const DEBT_ONLY: Self = Self {
        collateral: false,
        debt: true,
    };
    pub(crate) const BOTH: Self = Self {
        collateral: true,
        debt: true,
    };
    pub(crate) const ALL: [Self; 4] = [
        Self::NONE,
        Self::COLLATERAL_ONLY,
        Self::DEBT_ONLY,
        Self::BOTH,
    ];

    pub(crate) const fn configured(self, side: FarmSide) -> bool {
        match side {
            FarmSide::Collateral => self.collateral,
            FarmSide::Debt => self.debt,
        }
    }

    pub(crate) const fn any(self) -> bool {
        self.collateral || self.debt
    }

    pub(crate) const fn from_presence(collateral: bool, debt: bool) -> Self {
        Self { collateral, debt }
    }

    pub(crate) const fn configured_is_debt(self, is_debt: bool) -> bool {
        if is_debt { self.debt } else { self.collateral }
    }
}

/// Oracle shape of one reserve as observed in the complete warehouse.
///
/// The new refresh/Farm extension is restricted to single-segment Scope
/// reserves. Anything else (Pyth, legacy, mixed/multi-segment or unsupported)
/// is `NonScope` for this contract and stays on the old rejection path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum ReserveOracle {
    ScopeSingleSegment,
    NonScope,
}

impl ReserveOracle {
    pub(crate) const ALL: [Self; 2] = [Self::ScopeSingleSegment, Self::NonScope];

    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::ScopeSingleSegment => "scope_single_segment",
            Self::NonScope => "non_scope",
        }
    }
}

/// Whether a reserve is the operation target or one of the obligation's
/// non-target reserves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum ReserveRelation {
    Target,
    NonTarget,
}

impl ReserveRelation {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Target => "target",
            Self::NonTarget => "non_target",
        }
    }
}

/// Target reserve facts from the complete warehouse.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TargetReserve {
    pub(crate) reserve: String,
    pub(crate) deposited: bool,
    pub(crate) borrowed: bool,
    pub(crate) stale: bool,
    pub(crate) oracle: ReserveOracle,
}

/// Non-target reserve facts from the complete warehouse. `farm_config` is
/// checked for old-path preservation, but non-target Farm accounts never enter
/// this operation's V2 CPI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NonTargetReserve {
    pub(crate) reserve: String,
    pub(crate) deposited: bool,
    pub(crate) borrowed: bool,
    pub(crate) stale: bool,
    pub(crate) oracle: ReserveOracle,
    pub(crate) farm_config: FarmConfig,
}

/// Existing position warehouse. The target is always refreshed last; the
/// non-target list is ordered by obligation deposits first, then borrows,
/// with duplicates removed when deriving the refresh order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ExistingWarehouse {
    pub(crate) obligation_stale: bool,
    pub(crate) target: TargetReserve,
    pub(crate) non_targets: Vec<NonTargetReserve>,
}

/// New position warehouse. The stale/Farm extension does not apply to a new
/// position; it is represented explicitly so the contract can keep rejecting
/// it with the old named failures.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CreateNewWarehouse {
    pub(crate) target: TargetReserve,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Warehouse {
    Existing(ExistingWarehouse),
    CreateNew(CreateNewWarehouse),
}

/// Availability of the mandatory current-round price evidence.
///
/// Only `FreshSpotAndTwap` can pass. The other variants are named
/// counterexamples: missing price, old cached reserve price, same-slot None
/// fallback, and missing TWAP.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum PriceSupply {
    FreshSpotAndTwap,
    MissingPrice,
    OldCache,
    SameSlotNone,
    MissingTwap,
}

impl PriceSupply {
    pub(crate) const ALL: [Self; 5] = [
        Self::FreshSpotAndTwap,
        Self::MissingPrice,
        Self::OldCache,
        Self::SameSlotNone,
        Self::MissingTwap,
    ];

    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::FreshSpotAndTwap => "fresh_spot_and_twap",
            Self::MissingPrice => "missing_price",
            Self::OldCache => "old_cache",
            Self::SameSlotNone => "same_slot_none",
            Self::MissingTwap => "missing_twap",
        }
    }
}

/// Source facts for the complete batch B and the old API shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SourceFacts {
    pub(crate) batch_complete: bool,
    /// `true` for the observed strict B path; `false` for the legacy old API.
    pub(crate) strict_observed: bool,
    /// Whether this round carries the Scope external-decode capability.
    pub(crate) scope_decode: bool,
    /// Source ceiling before extension narrowing; `NoExternalDecode` can carry
    /// `ExecuteAllowed`, but it can never bypass the extension capability.
    pub(crate) base_usage: PositionPlanUsage,
    pub(crate) price_supply: PriceSupply,
}

/// Pure contract input derived from action, complete warehouse, target
/// configuration and source facts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ContractInput {
    pub(crate) action: PositionAction,
    pub(crate) warehouse: Warehouse,
    pub(crate) target_config: FarmConfig,
    pub(crate) source: SourceFacts,
}

/// Named contract failure table. Every row maps to an existing fixed
/// `PositionError`/`WriteErrorCode`; no new code or public shape is introduced.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum ContractFailure {
    InvalidWarehouse,
    IncompleteBatch,
    LegacyApiUnsupported,
    NewPositionUnsupported,
    NonScopeUnsupported,
    ScopeDecodeMissing,
    ObligationStaleUnsupported,
    TargetReserveStaleUnsupported,
    NonTargetReserveStaleUnsupported,
    TargetDebtFarmUnsupported,
    TargetCollateralFarmUnsupportedPath,
    NonTargetDebtFarmUnsupportedPath,
    NonTargetCollateralFarmUnsupportedPath,
    MissingMandatoryPrice,
    OldCachedPriceRejected,
    SameSlotNoPriceRejected,
    MissingTwapRejected,
}

impl ContractFailure {
    pub(crate) const ALL: [Self; 17] = [
        Self::InvalidWarehouse,
        Self::IncompleteBatch,
        Self::LegacyApiUnsupported,
        Self::NewPositionUnsupported,
        Self::NonScopeUnsupported,
        Self::ScopeDecodeMissing,
        Self::ObligationStaleUnsupported,
        Self::TargetReserveStaleUnsupported,
        Self::NonTargetReserveStaleUnsupported,
        Self::TargetDebtFarmUnsupported,
        Self::TargetCollateralFarmUnsupportedPath,
        Self::NonTargetDebtFarmUnsupportedPath,
        Self::NonTargetCollateralFarmUnsupportedPath,
        Self::MissingMandatoryPrice,
        Self::OldCachedPriceRejected,
        Self::SameSlotNoPriceRejected,
        Self::MissingTwapRejected,
    ];

    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidWarehouse => "invalid_warehouse",
            Self::IncompleteBatch => "incomplete_batch",
            Self::LegacyApiUnsupported => "legacy_api_unsupported",
            Self::NewPositionUnsupported => "new_position_unsupported",
            Self::NonScopeUnsupported => "non_scope_unsupported",
            Self::ScopeDecodeMissing => "scope_decode_missing",
            Self::ObligationStaleUnsupported => "obligation_stale_unsupported",
            Self::TargetReserveStaleUnsupported => "target_reserve_stale_unsupported",
            Self::NonTargetReserveStaleUnsupported => "non_target_reserve_stale_unsupported",
            Self::TargetDebtFarmUnsupported => "target_debt_farm_unsupported",
            Self::TargetCollateralFarmUnsupportedPath => "target_collateral_farm_unsupported_path",
            Self::NonTargetDebtFarmUnsupportedPath => "non_target_debt_farm_unsupported_path",
            Self::NonTargetCollateralFarmUnsupportedPath => {
                "non_target_collateral_farm_unsupported_path"
            }
            Self::MissingMandatoryPrice => "missing_mandatory_price",
            Self::OldCachedPriceRejected => "old_cached_price_rejected",
            Self::SameSlotNoPriceRejected => "same_slot_no_price_rejected",
            Self::MissingTwapRejected => "missing_twap_rejected",
        }
    }

    pub(crate) const fn position_error(self) -> PositionError {
        match self {
            Self::InvalidWarehouse => PositionError::Write {
                code: WriteErrorCode::ContractViolation,
            },
            Self::IncompleteBatch => PositionError::SnapshotIncomplete,
            Self::LegacyApiUnsupported => PositionError::UnsupportedConfiguration,
            Self::NewPositionUnsupported => PositionError::UnsupportedConfiguration,
            Self::NonScopeUnsupported => PositionError::UnsupportedConfiguration,
            Self::ScopeDecodeMissing => PositionError::UnsupportedConfiguration,
            Self::ObligationStaleUnsupported => PositionError::Write {
                code: WriteErrorCode::ObligationStale,
            },
            Self::TargetReserveStaleUnsupported => PositionError::Write {
                code: WriteErrorCode::ReserveStale,
            },
            Self::NonTargetReserveStaleUnsupported => PositionError::Write {
                code: WriteErrorCode::ReserveStale,
            },
            Self::TargetDebtFarmUnsupported => PositionError::UnsupportedConfiguration,
            Self::TargetCollateralFarmUnsupportedPath => PositionError::Write {
                code: WriteErrorCode::CollateralStakedInFarm,
            },
            Self::NonTargetDebtFarmUnsupportedPath => PositionError::UnsupportedConfiguration,
            Self::NonTargetCollateralFarmUnsupportedPath => PositionError::Write {
                code: WriteErrorCode::CollateralStakedInFarm,
            },
            Self::MissingMandatoryPrice => PositionError::PriceInvalid,
            Self::OldCachedPriceRejected => PositionError::PriceInvalid,
            Self::SameSlotNoPriceRejected => PositionError::PriceInvalid,
            Self::MissingTwapRejected => PositionError::PriceInvalid,
        }
    }

    pub(crate) fn code(self) -> &'static str {
        self.position_error().code()
    }
}

/// Pending stale value of one stale-bit source. `Clean` means the bit was
/// `false`; `RefreshWithExplicitPrice` means the bit was `true` and admitted
/// only under the restricted branch, requiring an explicit current-round price
/// to clear it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum StaleRefreshValue {
    Clean,
    RefreshWithExplicitPrice,
}

impl StaleRefreshValue {
    pub(crate) const fn from_stale(stale: bool) -> Self {
        if stale {
            Self::RefreshWithExplicitPrice
        } else {
            Self::Clean
        }
    }

    pub(crate) const fn is_pending(self) -> bool {
        matches!(self, Self::RefreshWithExplicitPrice)
    }

    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Clean => "clean",
            Self::RefreshWithExplicitPrice => "refresh_with_explicit_price",
        }
    }
}

/// Obligation stale requirement: always refreshed once after all reserves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ObligationRefreshRequirement {
    pub(crate) stale_pending: StaleRefreshValue,
    pub(crate) refresh_required: bool,
}

/// Per-reserve stale pending value and refresh requirement. Every reserve in
/// the warehouse is refreshed once with explicit price, whether stale or not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ReserveRefreshRequirement {
    pub(crate) reserve: String,
    pub(crate) relation: ReserveRelation,
    pub(crate) oracle: ReserveOracle,
    pub(crate) stale_pending: StaleRefreshValue,
    pub(crate) refresh_required: bool,
    pub(crate) explicit_current_price_required: bool,
}

/// Mandatory current-round valid price requirement for one reserve. No old
/// cache, same-slot None fallback, or missing TWAP is allowed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MandatoryFreshPrice {
    pub(crate) reserve: String,
    pub(crate) relation: ReserveRelation,
    pub(crate) oracle: ReserveOracle,
    pub(crate) stale_pending: StaleRefreshValue,
    pub(crate) must_use_current_round_price: bool,
    pub(crate) must_not_use_old_cache: bool,
    pub(crate) must_not_accept_same_slot_none: bool,
    pub(crate) spot_and_twap_required: bool,
}

/// Private Farm account roles and their exact final-meta access.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum FarmRole {
    UserState,
    FarmState,
    FarmsProgram,
}

impl FarmRole {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::UserState => "user_state",
            Self::FarmState => "farm_state",
            Self::FarmsProgram => "farms_program",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum RoleAccess {
    WritableNonSigner,
    ReadonlyExecutable,
}

impl RoleAccess {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::WritableNonSigner => "writable_non_signer",
            Self::ReadonlyExecutable => "readonly_executable",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct FarmAccountRequirement {
    pub(crate) role: FarmRole,
    pub(crate) access: RoleAccess,
}

impl FarmAccountRequirement {
    pub(crate) const USER_STATE: Self = Self {
        role: FarmRole::UserState,
        access: RoleAccess::WritableNonSigner,
    };
    pub(crate) const FARM_STATE: Self = Self {
        role: FarmRole::FarmState,
        access: RoleAccess::WritableNonSigner,
    };
    pub(crate) const FARMS_PROGRAM: Self = Self {
        role: FarmRole::FarmsProgram,
        access: RoleAccess::ReadonlyExecutable,
    };
}

/// V2 Farm operation requirement for the target reserve action side.
///
/// Configured supported target side: writable non-signer UserState + writable
/// non-signer FarmState replace the two readonly KLend ID placeholders, and
/// the readonly executable Farms program remains. Empty/placeholder side:
/// two readonly placeholders plus the readonly executable Farms program, and
/// no FarmState/UserState roles.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FarmOperationRequirement {
    pub(crate) side: FarmSide,
    pub(crate) sync_enabled: bool,
    pub(crate) sync_roles: Vec<FarmAccountRequirement>,
    pub(crate) readonly_placeholder_count: u8,
    pub(crate) farms_program: FarmAccountRequirement,
}

/// Disposition of one checked `(reserve, side)` pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum PairDisposition {
    TargetSync,
    TargetPlaceholder,
    TargetOppositeSideNotInOperation,
    NonTargetNotInOperation,
}

impl PairDisposition {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::TargetSync => "target_sync",
            Self::TargetPlaceholder => "target_placeholder",
            Self::TargetOppositeSideNotInOperation => "target_opposite_side_not_in_operation",
            Self::NonTargetNotInOperation => "non_target_not_in_operation",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CheckedPair {
    pub(crate) reserve: String,
    pub(crate) relation: ReserveRelation,
    pub(crate) side: FarmSide,
    pub(crate) configured: bool,
    pub(crate) disposition: PairDisposition,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ContractRequirements {
    pub(crate) obligation_refresh_required: bool,
    pub(crate) reserve_refresh_order: Vec<String>,
    pub(crate) farm: FarmOperationRequirement,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PositionContract {
    pub(crate) action: PositionAction,
    pub(crate) side: FarmSide,
    pub(crate) requirements: ContractRequirements,
    pub(crate) obligation_refresh: ObligationRefreshRequirement,
    pub(crate) target_refresh: ReserveRefreshRequirement,
    pub(crate) non_target_refreshes: Vec<ReserveRefreshRequirement>,
    pub(crate) mandatory_fresh_prices: Vec<MandatoryFreshPrice>,
    pub(crate) checked_pairs: Vec<CheckedPair>,
    pub(crate) usage_ceiling: PositionPlanUsage,
    pub(crate) scope_decode_required: bool,
}

/// Take the strictest usage ceiling. A Scope-dependent extension can only
/// narrow `ExecuteAllowed` to `SimulationOnly`; `NoExternalDecode` remains
/// `ExecuteAllowed` only when no extension capability is involved.
pub(crate) fn strictest_usage(
    source_usage: PositionPlanUsage,
    extension_capability: bool,
) -> PositionPlanUsage {
    if extension_capability {
        PositionPlanUsage::SimulationOnly
    } else {
        source_usage
    }
}

/// Historical precedence of target-side Farm configuration rejections. The
/// single rejection table below owns which configured side is rejected; this
/// only selects the order callers historically reported when both sides are
/// configured on an unsupported path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FarmConfigOrder {
    DebtThenCollateral,
    CollateralThenDebt,
}

fn rejected_farm_side(
    config: FarmConfig,
    base_eligible: bool,
    is_target: bool,
    order: FarmConfigOrder,
) -> Option<FarmSide> {
    if base_eligible {
        return (is_target && config.debt).then_some(FarmSide::Debt);
    }
    let sides = match order {
        FarmConfigOrder::DebtThenCollateral => [FarmSide::Debt, FarmSide::Collateral],
        FarmConfigOrder::CollateralThenDebt => [FarmSide::Collateral, FarmSide::Debt],
    };
    sides.into_iter().find(|side| config.configured(*side))
}

fn farm_config_failure(relation: ReserveRelation, side: FarmSide) -> ContractFailure {
    match (relation, side) {
        (ReserveRelation::Target, FarmSide::Debt) => ContractFailure::TargetDebtFarmUnsupported,
        (ReserveRelation::Target, FarmSide::Collateral) => {
            ContractFailure::TargetCollateralFarmUnsupportedPath
        }
        (ReserveRelation::NonTarget, FarmSide::Debt) => {
            ContractFailure::NonTargetDebtFarmUnsupportedPath
        }
        (ReserveRelation::NonTarget, FarmSide::Collateral) => {
            ContractFailure::NonTargetCollateralFarmUnsupportedPath
        }
    }
}

/// Single Farm configuration admission rule. On the supported existing path
/// only target debt Farm configuration is rejected; outside that path target
/// debt/collateral and non-target collateral/debt configurations are rejected
/// with their original named codes.
pub(crate) fn admit_farm_configuration(
    base_eligible: bool,
    target_config: FarmConfig,
    non_target_configs: impl IntoIterator<Item = FarmConfig>,
) -> Result<(), ContractFailure> {
    if let Some(side) = rejected_farm_side(
        target_config,
        base_eligible,
        true,
        FarmConfigOrder::DebtThenCollateral,
    ) {
        return Err(farm_config_failure(ReserveRelation::Target, side));
    }
    for config in non_target_configs {
        if let Some(side) = rejected_farm_side(
            config,
            base_eligible,
            false,
            FarmConfigOrder::CollateralThenDebt,
        ) {
            return Err(farm_config_failure(ReserveRelation::NonTarget, side));
        }
    }
    Ok(())
}

/// Create-new target admission (`base_eligible` is always false for a new
/// position). The order parameter preserves each caller's historical first
/// reported failure when both target sides are configured.
pub(crate) fn admit_target_farm_configuration(
    target_config: FarmConfig,
    order: FarmConfigOrder,
) -> Result<(), ContractFailure> {
    rejected_farm_side(target_config, false, true, order).map_or(Ok(()), |side| {
        Err(farm_config_failure(ReserveRelation::Target, side))
    })
}

/// Legacy per-reserve admission in reserve-loop order (collateral before
/// debt). Callers map the returned side failure to their existing fixed code.
pub(crate) fn admit_reserve_farm_configuration(
    relation: ReserveRelation,
    config: FarmConfig,
) -> Result<(), ContractFailure> {
    rejected_farm_side(
        config,
        false,
        relation == ReserveRelation::Target,
        FarmConfigOrder::CollateralThenDebt,
    )
    .map_or(Ok(()), |side| Err(farm_config_failure(relation, side)))
}

/// The single V2 Farm operation requirement table for an admitted path.
pub(crate) fn farm_operation_requirement(
    side: FarmSide,
    sync_enabled: bool,
) -> FarmOperationRequirement {
    FarmOperationRequirement {
        side,
        sync_enabled,
        sync_roles: if sync_enabled {
            vec![
                FarmAccountRequirement::USER_STATE,
                FarmAccountRequirement::FARM_STATE,
            ]
        } else {
            Vec::new()
        },
        readonly_placeholder_count: if sync_enabled { 0 } else { 2 },
        farms_program: FarmAccountRequirement::FARMS_PROGRAM,
    }
}

/// Derive the single Farm operation requirement from action and configuration
/// after enforcing the admission table.
pub(crate) fn derive_farm_requirement(
    action: PositionAction,
    base_eligible: bool,
    target_config: FarmConfig,
    non_target_configs: impl IntoIterator<Item = FarmConfig>,
) -> Result<FarmOperationRequirement, ContractFailure> {
    admit_farm_configuration(base_eligible, target_config, non_target_configs)?;
    let side = FarmSide::for_action(action);
    let sync_enabled = base_eligible && target_config.configured(side);
    Ok(farm_operation_requirement(side, sync_enabled))
}

/// Single action-side sync answer for callers that already hold their own
/// action-side classification. The admission table still runs first.
pub(crate) fn farm_sync_enabled(
    action: PositionAction,
    base_eligible: bool,
    target_config: FarmConfig,
) -> Result<bool, ContractFailure> {
    admit_farm_configuration(base_eligible, target_config, [])?;
    Ok(base_eligible && target_config.configured(FarmSide::for_action(action)))
}

/// Single stale-admission rule for every KLend path. The obligation stale bit
/// is admitted only on the restricted existing-position path; each stale
/// reserve is admitted individually only when that reserve itself is
/// single-segment Scope on the same restricted path.
pub(crate) fn admit_stale_obligation(
    obligation_stale: bool,
    base_eligible: bool,
) -> Result<(), ContractFailure> {
    if obligation_stale && !base_eligible {
        Err(ContractFailure::ObligationStaleUnsupported)
    } else {
        Ok(())
    }
}

pub(crate) fn admit_stale_reserve(
    stale: bool,
    oracle: ReserveOracle,
    base_eligible: bool,
    relation: ReserveRelation,
) -> Result<(), ContractFailure> {
    if !stale {
        return Ok(());
    }
    if base_eligible && oracle == ReserveOracle::ScopeSingleSegment {
        return Ok(());
    }
    Err(match relation {
        ReserveRelation::Target => ContractFailure::TargetReserveStaleUnsupported,
        ReserveRelation::NonTarget => ContractFailure::NonTargetReserveStaleUnsupported,
    })
}

/// Check the complete warehouse stale admission answer in the preserved error
/// precedence: obligation, then target reserve, then non-target reserves.
pub(crate) fn admit_stale_warehouse(
    obligation_stale: bool,
    base_eligible: bool,
    target: (bool, ReserveOracle),
    non_targets: impl IntoIterator<Item = (bool, ReserveOracle)>,
) -> Result<(), ContractFailure> {
    admit_stale_obligation(obligation_stale, base_eligible)?;
    admit_stale_reserve(target.0, target.1, base_eligible, ReserveRelation::Target)?;
    for (stale, oracle) in non_targets {
        admit_stale_reserve(stale, oracle, base_eligible, ReserveRelation::NonTarget)?;
    }
    Ok(())
}

fn validate_warehouse(warehouse: &Warehouse) -> Result<(), ContractFailure> {
    use std::collections::BTreeSet;

    let (target, non_targets) = match warehouse {
        Warehouse::Existing(existing) => (&existing.target, existing.non_targets.as_slice()),
        Warehouse::CreateNew(created) => (&created.target, &[][..]),
    };
    if target.reserve.is_empty() {
        return Err(ContractFailure::InvalidWarehouse);
    }
    let mut seen = BTreeSet::new();
    seen.insert(target.reserve.as_str());
    for reserve in non_targets {
        if reserve.reserve.is_empty() {
            return Err(ContractFailure::InvalidWarehouse);
        }
        if !seen.insert(reserve.reserve.as_str()) {
            return Err(ContractFailure::InvalidWarehouse);
        }
        if !reserve.deposited && !reserve.borrowed {
            return Err(ContractFailure::InvalidWarehouse);
        }
    }
    Ok(())
}

/// Derive the refresh order: non-target reserves in obligation deposits order,
/// then obligation borrows order, deduplicated once, with the target last.
fn ordered_non_targets(existing: &ExistingWarehouse) -> Vec<&NonTargetReserve> {
    let mut ordered = Vec::with_capacity(existing.non_targets.len());
    for reserve in &existing.non_targets {
        if reserve.deposited {
            ordered.push(reserve);
        }
    }
    for reserve in &existing.non_targets {
        if reserve.borrowed && !reserve.deposited {
            ordered.push(reserve);
        }
    }
    ordered
}

fn has_scope_single_segment(existing: &ExistingWarehouse) -> bool {
    existing.target.oracle == ReserveOracle::ScopeSingleSegment
        || existing
            .non_targets
            .iter()
            .any(|reserve| reserve.oracle == ReserveOracle::ScopeSingleSegment)
}

fn failed_old_path(
    input: &ContractInput,
    existing: &ExistingWarehouse,
    ordered: &[&NonTargetReserve],
    has_scope: bool,
    base_eligible: bool,
) -> ContractFailure {
    // Preserve the old rejection codes for stale inputs when the restricted
    // branch does not admit them: obligation first, then target reserve, then
    // non-target reserves in obligation order.
    if let Err(failure) = admit_stale_warehouse(
        existing.obligation_stale,
        base_eligible,
        (existing.target.stale, existing.target.oracle),
        ordered
            .iter()
            .map(|reserve| (reserve.stale, reserve.oracle)),
    ) {
        return failure;
    }

    // Preserve old Farm rejections on the unsupported path through the single
    // Farm configuration admission table.
    if let Err(failure) = admit_farm_configuration(
        false,
        input.target_config,
        ordered.iter().map(|reserve| reserve.farm_config),
    ) {
        return failure;
    }

    if !input.source.strict_observed {
        ContractFailure::LegacyApiUnsupported
    } else if !has_scope {
        ContractFailure::NonScopeUnsupported
    } else {
        ContractFailure::ScopeDecodeMissing
    }
}

fn derive_existing(
    input: &ContractInput,
    existing: &ExistingWarehouse,
    side: FarmSide,
) -> Result<PositionContract, ContractFailure> {
    let ordered = ordered_non_targets(existing);
    let has_scope = has_scope_single_segment(existing);
    let base_eligible = input.source.strict_observed && input.source.scope_decode && has_scope;

    if !base_eligible {
        return Err(failed_old_path(
            input,
            existing,
            &ordered,
            has_scope,
            base_eligible,
        ));
    }

    // Target debt Farm configuration is explicitly outside this slice even on
    // the supported path, for every action; the single Farm rule also answers
    // the supported side sync requirement.
    let farm = derive_farm_requirement(input.action, true, input.target_config, [])?;

    // Every stale reserve must itself be supported single-segment Scope; a
    // stale Pyth/non-Scope reserve cannot ride on another Scope reserve.
    admit_stale_warehouse(
        existing.obligation_stale,
        base_eligible,
        (existing.target.stale, existing.target.oracle),
        ordered
            .iter()
            .map(|reserve| (reserve.stale, reserve.oracle)),
    )?;

    match input.source.price_supply {
        PriceSupply::FreshSpotAndTwap => {}
        PriceSupply::MissingPrice => return Err(ContractFailure::MissingMandatoryPrice),
        PriceSupply::OldCache => return Err(ContractFailure::OldCachedPriceRejected),
        PriceSupply::SameSlotNone => return Err(ContractFailure::SameSlotNoPriceRejected),
        PriceSupply::MissingTwap => return Err(ContractFailure::MissingTwapRejected),
    }

    let mut reserve_refresh_order = Vec::with_capacity(ordered.len() + 1);
    for reserve in &ordered {
        reserve_refresh_order.push(reserve.reserve.clone());
    }
    reserve_refresh_order.push(existing.target.reserve.clone());

    let obligation_refresh = ObligationRefreshRequirement {
        stale_pending: StaleRefreshValue::from_stale(existing.obligation_stale),
        refresh_required: true,
    };
    let target_refresh = ReserveRefreshRequirement {
        reserve: existing.target.reserve.clone(),
        relation: ReserveRelation::Target,
        oracle: existing.target.oracle,
        stale_pending: StaleRefreshValue::from_stale(existing.target.stale),
        refresh_required: true,
        explicit_current_price_required: true,
    };
    let mut non_target_refreshes = Vec::with_capacity(ordered.len());
    let mut mandatory_fresh_prices = Vec::with_capacity(ordered.len() + 1);
    for reserve in &ordered {
        let stale_pending = StaleRefreshValue::from_stale(reserve.stale);
        non_target_refreshes.push(ReserveRefreshRequirement {
            reserve: reserve.reserve.clone(),
            relation: ReserveRelation::NonTarget,
            oracle: reserve.oracle,
            stale_pending,
            refresh_required: true,
            explicit_current_price_required: true,
        });
        mandatory_fresh_prices.push(MandatoryFreshPrice {
            reserve: reserve.reserve.clone(),
            relation: ReserveRelation::NonTarget,
            oracle: reserve.oracle,
            stale_pending,
            must_use_current_round_price: true,
            must_not_use_old_cache: true,
            must_not_accept_same_slot_none: true,
            spot_and_twap_required: true,
        });
    }
    mandatory_fresh_prices.push(MandatoryFreshPrice {
        reserve: existing.target.reserve.clone(),
        relation: ReserveRelation::Target,
        oracle: existing.target.oracle,
        stale_pending: target_refresh.stale_pending,
        must_use_current_round_price: true,
        must_not_use_old_cache: true,
        must_not_accept_same_slot_none: true,
        spot_and_twap_required: true,
    });

    let mut checked_pairs = Vec::with_capacity(2 + ordered.len() * 2);
    for pair_side in FarmSide::ALL {
        let configured = input.target_config.configured(pair_side);
        let disposition = if pair_side == side {
            if configured {
                PairDisposition::TargetSync
            } else {
                PairDisposition::TargetPlaceholder
            }
        } else {
            PairDisposition::TargetOppositeSideNotInOperation
        };
        checked_pairs.push(CheckedPair {
            reserve: existing.target.reserve.clone(),
            relation: ReserveRelation::Target,
            side: pair_side,
            configured,
            disposition,
        });
    }
    for reserve in &ordered {
        for pair_side in FarmSide::ALL {
            checked_pairs.push(CheckedPair {
                reserve: reserve.reserve.clone(),
                relation: ReserveRelation::NonTarget,
                side: pair_side,
                configured: reserve.farm_config.configured(pair_side),
                disposition: PairDisposition::NonTargetNotInOperation,
            });
        }
    }

    Ok(PositionContract {
        action: input.action,
        side,
        requirements: ContractRequirements {
            obligation_refresh_required: true,
            reserve_refresh_order,
            farm,
        },
        obligation_refresh,
        target_refresh,
        non_target_refreshes,
        mandatory_fresh_prices,
        checked_pairs,
        usage_ceiling: strictest_usage(input.source.base_usage, true),
        scope_decode_required: true,
    })
}

fn derive_create_new(
    input: &ContractInput,
    created: &CreateNewWarehouse,
    _side: FarmSide,
) -> Result<PositionContract, ContractFailure> {
    admit_stale_warehouse(
        false,
        false,
        (created.target.stale, created.target.oracle),
        [],
    )?;
    admit_target_farm_configuration(input.target_config, FarmConfigOrder::DebtThenCollateral)?;
    Err(ContractFailure::NewPositionUnsupported)
}

/// Derive the private stale/Farm contract from action, complete warehouse,
/// target configuration and source facts.
pub(crate) fn derive_contract(input: &ContractInput) -> Result<PositionContract, ContractFailure> {
    validate_warehouse(&input.warehouse)?;
    if !input.source.batch_complete {
        return Err(ContractFailure::IncompleteBatch);
    }
    let side = FarmSide::for_action(input.action);
    match &input.warehouse {
        Warehouse::Existing(existing) => derive_existing(input, existing, side),
        Warehouse::CreateNew(created) => derive_create_new(input, created, side),
    }
}
