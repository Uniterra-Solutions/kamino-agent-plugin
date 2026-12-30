//! Contract tests for the store plugin task machines.

use std::collections::{BTreeSet, VecDeque};
use std::fmt::Debug;
use std::sync::atomic::{AtomicU64, Ordering};

use uniclaviger_data::contracts::*;
use uniclaviger_data::positions::{
    CONFIG_VERSION, CONTRACT_VERSION, ContractVersions, FieldCatalog, FieldContract,
    JSON_SCHEMA_VERSION, MintDecimalsCatalog, MintDecimalsEntry, PAGE_VERSION, PendingVerification,
    REFERENCE_DATE, SourceMap, ValueSemantics,
};
use uniclaviger_data::shapes::*;
use uniclaviger_kernel::{MachineSpec, validate_machine};
use uniclaviger_store::{
    CommitBindingOutcome, LoadDecimalsOutcome, LoadDecimalsTask, LoadFieldCatalogOutcome,
    LoadFieldCatalogTask, LoadSemanticsOutcome, LoadSemanticsTask, LoadSourcesOutcome,
    LoadSourcesTask, LoadVersionsOutcome, LoadVersionsTask, LocalStore, ReadBindingOutcome,
    StoreReadTask, StoreWriteTask, commit_binding_flow, load_decimals_flow,
    load_field_catalog_flow, load_semantics_flow, load_sources_flow, load_versions_flow,
    read_binding_flow,
};

const WALLET_A: &str = "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a";
const WALLET_B: &str = "8qbVKHS3o5A7Lgxowd2qQ4ZCiCaueRW8wxnaxH4DXMH";

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn wallet(text: &str) -> WalletAddress {
    WalletAddress::parse(text).unwrap()
}

fn scope() -> Scope {
    Scope::new("config-contract", Network::MainnetBeta)
}

fn assert_machine(name: &str, spec: &MachineSpec, path: &[&str], expected: &[&str]) {
    assert_eq!(spec.name, name);
    validate_machine(spec).unwrap_or_else(|error| panic!("{name} invalid: {error}"));
    let mut state = spec.initial;
    let mut visited = vec![state];
    for event in path {
        let transition = spec
            .transitions
            .iter()
            .find(|transition| transition.from == state && transition.event == *event)
            .unwrap_or_else(|| {
                panic!("{name}: no declared transition from {state} on event {event}")
            });
        state = transition.target;
        visited.push(state);
    }
    assert_eq!(visited, expected, "{name}: transition path mismatch");
}

#[test]
fn store_task_machine_has_declared_transition_paths() {
    assert_machine(
        "commit_binding_flow",
        &commit_binding_flow::SPEC,
        &[
            "Start",
            "LockAcquired",
            "RevisionCurrent",
            "Encoded",
            "TempWritten",
            "Replaced",
            "Verified",
        ],
        &[
            "Requested",
            "Locking",
            "LockedCompareWrite",
            "Encoding",
            "WritingTemp",
            "Replacing",
            "Verifying",
            "Committed",
        ],
    );
    assert_machine(
        "commit_binding_flow",
        &commit_binding_flow::SPEC,
        &[
            "Start",
            "LockAcquired",
            "RevisionCurrent",
            "Encoded",
            "TempWritten",
            "ClearedMarkerWritten",
            "Verified",
        ],
        &[
            "Requested",
            "Locking",
            "LockedCompareWrite",
            "Encoding",
            "WritingTemp",
            "Replacing",
            "Verifying",
            "Committed",
        ],
    );
    assert_machine(
        "commit_binding_flow",
        &commit_binding_flow::SPEC,
        &["Start", "LockFailed"],
        &["Requested", "Locking", "NotSubmitted"],
    );
    assert_machine(
        "commit_binding_flow",
        &commit_binding_flow::SPEC,
        &["Start", "LockAcquired", "RevisionConflict"],
        &[
            "Requested",
            "Locking",
            "LockedCompareWrite",
            "RevisionConflict",
        ],
    );
    assert_machine(
        "commit_binding_flow",
        &commit_binding_flow::SPEC,
        &["Start", "LockAcquired", "UnchangedNoop"],
        &["Requested", "Locking", "LockedCompareWrite", "Committed"],
    );
    assert_machine(
        "commit_binding_flow",
        &commit_binding_flow::SPEC,
        &["Start", "LockAcquired", "SettingCorrupt"],
        &["Requested", "Locking", "LockedCompareWrite", "Corrupt"],
    );
    assert_machine(
        "commit_binding_flow",
        &commit_binding_flow::SPEC,
        &["Start", "LockAcquired", "SettingInvalidVersion"],
        &["Requested", "Locking", "LockedCompareWrite", "Corrupt"],
    );
    assert_machine(
        "commit_binding_flow",
        &commit_binding_flow::SPEC,
        &["Start", "LockAcquired", "SettingInsecure"],
        &["Requested", "Locking", "LockedCompareWrite", "Insecure"],
    );
    assert_machine(
        "commit_binding_flow",
        &commit_binding_flow::SPEC,
        &[
            "Start",
            "LockAcquired",
            "RevisionCurrent",
            "Encoded",
            "TempWritten",
            "Replaced",
            "VerifyFailed",
        ],
        &[
            "Requested",
            "Locking",
            "LockedCompareWrite",
            "Encoding",
            "WritingTemp",
            "Replacing",
            "Verifying",
            "Uncertain",
        ],
    );
    assert!(commit_binding_flow::SPEC.open.is_empty());
    assert!(
        commit_binding_flow::State::Requested
            .step(commit_binding_flow::Event::LockAcquired)
            .is_none()
    );
    assert_machine(
        "read_binding_flow",
        &read_binding_flow::SPEC,
        &["Start", "LockSkipped", "ReadAbsent"],
        &["Requested", "Locking", "Reading", "Completed"],
    );
    assert_machine(
        "read_binding_flow",
        &read_binding_flow::SPEC,
        &["Start", "LockAcquired", "ReadPresent", "ContentValid"],
        &["Requested", "Locking", "Reading", "Validating", "Completed"],
    );
    assert_machine(
        "read_binding_flow",
        &read_binding_flow::SPEC,
        &["Start", "LockFailed"],
        &["Requested", "Locking", "Unavailable"],
    );
    assert_machine(
        "read_binding_flow",
        &read_binding_flow::SPEC,
        &["Start", "LockSkipped", "ReadFailed"],
        &["Requested", "Locking", "Reading", "Unavailable"],
    );
    assert_machine(
        "read_binding_flow",
        &read_binding_flow::SPEC,
        &["Start", "LockSkipped", "ReadPresent", "ContentCorrupt"],
        &["Requested", "Locking", "Reading", "Validating", "Corrupt"],
    );
    assert_machine(
        "read_binding_flow",
        &read_binding_flow::SPEC,
        &["Start", "LockSkipped", "ReadPresent", "VersionInvalid"],
        &[
            "Requested",
            "Locking",
            "Reading",
            "Validating",
            "InvalidVersion",
        ],
    );
    assert_machine(
        "read_binding_flow",
        &read_binding_flow::SPEC,
        &["Start", "LockSkipped", "ReadPresent", "IntegrityFailed"],
        &["Requested", "Locking", "Reading", "Validating", "Insecure"],
    );
    for (name, spec, ok_event) in [
        ("load_versions_flow", &load_versions_flow::SPEC, "Decoded"),
        (
            "load_field_catalog_flow",
            &load_field_catalog_flow::SPEC,
            "Decoded",
        ),
        ("load_decimals_flow", &load_decimals_flow::SPEC, "Decoded"),
        ("load_sources_flow", &load_sources_flow::SPEC, "Decoded"),
        ("load_semantics_flow", &load_semantics_flow::SPEC, "Decoded"),
    ] {
        assert_machine(
            name,
            spec,
            &["Start", ok_event],
            &["Requested", "Decoding", "Loaded"],
        );
        assert_machine(
            name,
            spec,
            &["Start", "DecodeFailed"],
            &["Requested", "Decoding", "InvalidCatalog"],
        );
        assert_machine(
            name,
            spec,
            &["Start", "VersionMismatchFound"],
            &["Requested", "Decoding", "VersionMismatch"],
        );
        assert!(spec.open.is_empty());
    }
    assert!(
        load_versions_flow::State::Requested
            .step(load_versions_flow::Event::Decoded)
            .is_none()
    );
    assert!(
        load_field_catalog_flow::State::Decoding
            .step(load_field_catalog_flow::Event::Start)
            .is_none()
    );
    assert!(
        load_decimals_flow::State::Requested
            .step(load_decimals_flow::Event::DecodeFailed)
            .is_none()
    );
    assert!(
        load_sources_flow::State::Requested
            .step(load_sources_flow::Event::VersionMismatchFound)
            .is_none()
    );
    assert!(
        load_semantics_flow::State::Requested
            .step(load_semantics_flow::Event::VersionMismatchFound)
            .is_none()
    );
}

fn assert_bounded_exhaustive<S, E>(
    spec: &MachineSpec,
    initial: S,
    states: &[S],
    events: &[E],
    state_name: impl Fn(S) -> &'static str,
    event_name: impl Fn(E) -> &'static str,
    step: impl Fn(S, E) -> Option<S>,
) where
    S: Copy + Debug,
    E: Copy,
{
    const MAX_DEPTH: usize = 12;

    validate_machine(spec).unwrap_or_else(|error| panic!("{} invalid: {error}", spec.name));
    let declared_states: BTreeSet<&'static str> = spec.states.iter().copied().collect();
    let declared_events: BTreeSet<&'static str> = spec.events.iter().copied().collect();
    let actual_states: BTreeSet<&'static str> =
        states.iter().map(|state| state_name(*state)).collect();
    let actual_events: BTreeSet<&'static str> =
        events.iter().map(|event| event_name(*event)).collect();
    assert_eq!(actual_states, declared_states);
    assert_eq!(actual_events, declared_events);
    assert_eq!(state_name(initial), spec.initial);

    let mut queue = VecDeque::from([(initial, 0usize)]);
    let mut visited: BTreeSet<&'static str> = BTreeSet::new();
    let mut traversed: BTreeSet<(&'static str, &'static str)> = BTreeSet::new();
    while let Some((state, depth)) = queue.pop_front() {
        let from = state_name(state);
        assert!(declared_states.contains(from));
        if !visited.insert(from) {
            continue;
        }
        let is_terminal = spec.terminal.contains(&from);
        for &event in events {
            let on = event_name(event);
            let declared = spec
                .transitions
                .iter()
                .find(|transition| transition.from == from && transition.event == on);
            let expected = declared.and_then(|transition| {
                if transition.target == uniclaviger_kernel::REJECT_TARGET {
                    None
                } else {
                    Some(transition.target)
                }
            });
            match (step(state, event), expected) {
                (Some(next), Some(target)) => {
                    assert!(
                        !is_terminal,
                        "{}: terminal state {from} must not advance on {on}",
                        spec.name
                    );
                    assert_eq!(state_name(next), target, "{}: {from} on {on}", spec.name);
                    assert!(declared_states.contains(target));
                    traversed.insert((from, on));
                    if depth + 1 < MAX_DEPTH {
                        queue.push_back((next, depth + 1));
                    }
                }
                (None, None) => {
                    if let Some(transition) = declared {
                        assert_eq!(
                            transition.target,
                            uniclaviger_kernel::REJECT_TARGET,
                            "{}: declared transition {from} on {on} -> {} was rejected",
                            spec.name,
                            transition.target
                        );
                    }
                }
                (Some(next), None) => panic!(
                    "{}: undeclared transition {from} on {on} -> {}",
                    spec.name,
                    state_name(next)
                ),
                (None, Some(target)) => panic!(
                    "{}: declared transition {from} on {on} -> {target} was rejected",
                    spec.name
                ),
            }
        }
    }

    assert_eq!(
        visited, declared_states,
        "{}: every state must be reachable within depth {MAX_DEPTH}",
        spec.name
    );
    let declared_edges: BTreeSet<(&'static str, &'static str)> = spec
        .transitions
        .iter()
        .filter(|transition| transition.target != uniclaviger_kernel::REJECT_TARGET)
        .map(|transition| (transition.from, transition.event))
        .collect();
    assert_eq!(
        traversed, declared_edges,
        "{}: every declared transition must be traversable",
        spec.name
    );
    for terminal in spec.terminal {
        assert!(
            visited.contains(terminal),
            "{}: terminal state {terminal} must be reachable",
            spec.name
        );
    }
}

#[test]
fn store_task_machines_match_declared_form_under_bounded_exhaustion() {
    assert_bounded_exhaustive(
        &commit_binding_flow::SPEC,
        commit_binding_flow::State::Requested,
        commit_binding_flow::State::ALL,
        commit_binding_flow::Event::ALL,
        |state| state.name(),
        |event| event.name(),
        |state, event| state.step(event),
    );
    assert_bounded_exhaustive(
        &read_binding_flow::SPEC,
        read_binding_flow::State::Requested,
        read_binding_flow::State::ALL,
        read_binding_flow::Event::ALL,
        |state| state.name(),
        |event| event.name(),
        |state, event| state.step(event),
    );
    assert_bounded_exhaustive(
        &load_versions_flow::SPEC,
        load_versions_flow::State::Requested,
        load_versions_flow::State::ALL,
        load_versions_flow::Event::ALL,
        |state| state.name(),
        |event| event.name(),
        |state, event| state.step(event),
    );
    assert_bounded_exhaustive(
        &load_field_catalog_flow::SPEC,
        load_field_catalog_flow::State::Requested,
        load_field_catalog_flow::State::ALL,
        load_field_catalog_flow::Event::ALL,
        |state| state.name(),
        |event| event.name(),
        |state, event| state.step(event),
    );
    assert_bounded_exhaustive(
        &load_decimals_flow::SPEC,
        load_decimals_flow::State::Requested,
        load_decimals_flow::State::ALL,
        load_decimals_flow::Event::ALL,
        |state| state.name(),
        |event| event.name(),
        |state, event| state.step(event),
    );
    assert_bounded_exhaustive(
        &load_sources_flow::SPEC,
        load_sources_flow::State::Requested,
        load_sources_flow::State::ALL,
        load_sources_flow::Event::ALL,
        |state| state.name(),
        |event| event.name(),
        |state, event| state.step(event),
    );
    assert_bounded_exhaustive(
        &load_semantics_flow::SPEC,
        load_semantics_flow::State::Requested,
        load_semantics_flow::State::ALL,
        load_semantics_flow::Event::ALL,
        |state| state.name(),
        |event| event.name(),
        |state, event| state.step(event),
    );
}

fn loaded_versions() -> ContractVersions {
    match LoadVersionsTask::load() {
        LoadVersionsOutcome::Versions(versions) => versions,
        other => panic!("versions catalog must load, got {other:?}"),
    }
}

fn loaded_field_catalog() -> FieldCatalog {
    match LoadFieldCatalogTask::load() {
        LoadFieldCatalogOutcome::Fields(fields) => fields,
        other => panic!("field catalog must load, got {other:?}"),
    }
}

fn loaded_decimals() -> MintDecimalsCatalog {
    match LoadDecimalsTask::load() {
        LoadDecimalsOutcome::Decimals(decimals) => decimals,
        other => panic!("decimals catalog must load, got {other:?}"),
    }
}

fn loaded_sources() -> SourceMap {
    match LoadSourcesTask::load() {
        LoadSourcesOutcome::Sources(sources) => sources,
        other => panic!("source map must load, got {other:?}"),
    }
}

fn loaded_semantics() -> ValueSemantics {
    match LoadSemanticsTask::load() {
        LoadSemanticsOutcome::Units(semantics) => semantics,
        other => panic!("value semantics must load, got {other:?}"),
    }
}

fn catalog_field<'a>(catalog: &'a FieldCatalog, id: &str) -> Option<&'a FieldContract> {
    catalog.fields.iter().find(|field| field.id == id)
}

fn catalog_pending<'a>(catalog: &'a FieldCatalog, id: &str) -> Option<&'a PendingVerification> {
    catalog
        .pending_verification
        .iter()
        .find(|pending| pending.field_id == id)
}

fn decimals_for(catalog: &MintDecimalsCatalog, mint: &str) -> Option<u8> {
    catalog
        .mints
        .iter()
        .find(|entry| entry.mint == mint)
        .map(|entry| entry.decimals)
}

#[test]
fn load_versions_catalog_matches_frozen_versions_and_compatibility() {
    let loaded = loaded_versions();
    assert_eq!(loaded.contract_version, CONTRACT_VERSION);
    assert_eq!(loaded.page_version, PAGE_VERSION);
    assert_eq!(loaded.config_version, CONFIG_VERSION);
    assert_eq!(loaded.json_schema_version, JSON_SCHEMA_VERSION);
    assert_eq!(loaded.reference_date, REFERENCE_DATE);
    assert!(
        loaded
            .compatibility
            .config_unknown_version
            .contains("must not")
    );
    assert!(loaded.compatibility.json_breaking_change.contains("major"));
}

#[test]
fn load_field_catalog_has_applicability_units_sources_and_explicit_pending() {
    let catalog = loaded_field_catalog();
    assert_eq!(catalog.page_version, PAGE_VERSION);
    assert_eq!(catalog.contract_version, CONTRACT_VERSION);
    assert_eq!(catalog.reference_date, REFERENCE_DATE);
    assert!(catalog_field(&catalog, "common.wallet").is_some());
    assert!(catalog_pending(&catalog, "earn.total_earned").is_some());
    assert!(catalog_pending(&catalog, "earn.apy").is_none());
    assert_eq!(
        catalog_field(&catalog, "earn.apy")
            .unwrap()
            .verification
            .status,
        "verified"
    );
    assert!(
        catalog.fields.len() >= 40,
        "page field list must be populated"
    );

    let mut ids = BTreeSet::new();
    for field in &catalog.fields {
        assert!(
            ids.insert(field.id.clone()),
            "duplicate field id {}",
            field.id
        );
        assert_eq!(field.page_version, PAGE_VERSION);
        assert!(!field.id.trim().is_empty());
        assert!(!field.group.trim().is_empty(), "{} missing group", field.id);
        assert!(
            !field.display_name.trim().is_empty(),
            "{} missing display name",
            field.id
        );
        assert!(
            !field.applies_when.trim().is_empty(),
            "{} missing applicability condition",
            field.id
        );
        assert!(
            !field.definition.trim().is_empty(),
            "{} missing definition",
            field.id
        );
        assert!(!field.unit.trim().is_empty(), "{} missing unit", field.id);
        assert!(
            !field.source.kind.trim().is_empty()
                && !field.source.endpoint.trim().is_empty()
                && !field.source.locator.trim().is_empty(),
            "{} missing source mapping",
            field.id
        );
        assert!(
            !field.source_time.trim().is_empty(),
            "{} missing source time",
            field.id
        );
        assert!(
            !field.display_precision.trim().is_empty(),
            "{} missing display precision",
            field.id
        );
        assert!(
            !field.missing_semantics.trim().is_empty(),
            "{} missing missing-value semantics",
            field.id
        );
        assert!(
            !field.fixed_samples.is_empty(),
            "{} missing fixed sample reference",
            field.id
        );
        assert!(
            !field.verification.source.trim().is_empty(),
            "{} missing verification source",
            field.id
        );
        assert!(
            matches!(field.verification.status.as_str(), "verified" | "pending"),
            "{} has unknown verification status {}",
            field.id,
            field.verification.status
        );
        if field.verification.status == "pending" {
            let pending = catalog_pending(&catalog, &field.id).unwrap_or_else(|| {
                panic!(
                    "pending field {} lacks pending_verification entry",
                    field.id
                )
            });
            assert!(!pending.reason.trim().is_empty());
            assert!(!pending.impact.trim().is_empty());
        }
    }

    for required in [
        "common.wallet",
        "common.network",
        "common.observed_at",
        "common.slot_range",
        "common.completeness",
        "earn.asset",
        "earn.position_count",
        "earn.balance_token",
        "earn.balance_usd",
        "earn.total_earned",
        "earn.apy",
        "multiply.position",
        "multiply.net_value",
        "multiply.pnl",
        "multiply.ltv",
        "multiply.net_apy",
        "borrowing.market",
        "borrowing.account",
        "borrowing.deposit_quantity",
        "borrowing.deposit_usd",
        "borrowing.borrow_quantity",
        "borrowing.borrow_usd",
        "borrowing.net_value",
        "borrowing.ltv",
        "borrowing.applicable_yield",
        "liquidity.strategy",
        "liquidity.share_mint",
        "liquidity.share_quantity",
        "liquidity.token_a",
        "liquidity.token_b",
        "liquidity.net_value",
        "liquidity.strategy_pnl",
        "liquidity.yield_rate",
        "withdraw_ticket.ticket_id",
        "withdraw_ticket.remaining_shares",
        "withdraw_ticket.underlying_quantity",
        "withdraw_ticket.invalid_flag",
    ] {
        assert!(
            catalog_field(&catalog, required).is_some(),
            "missing field row {required}"
        );
    }

    assert!(
        !catalog.pending_verification.is_empty(),
        "unverified UI fields must be explicitly listed, not an empty list"
    );
    let pending_ids: BTreeSet<&str> = catalog
        .pending_verification
        .iter()
        .map(|p| p.field_id.as_str())
        .collect();
    for expected_pending in [
        "borrowing.full_header",
        "liquidity.full_header",
        "metrics.yield_period",
        "metrics.pnl_basis",
        "grouping.special_products",
        "frontend.logged_in_parity",
        "borrowing.extra_columns",
        "borrowing.apr_apy_rewards",
        "liquidity.extra_columns",
        "earn.total_earned",
        "omni.eligibility",
        "frontend.logged_in_parity",
    ] {
        assert!(
            pending_ids.contains(expected_pending),
            "pending verification list must name {expected_pending}"
        );
    }
    for pending in &catalog.pending_verification {
        assert!(!pending.field_id.trim().is_empty());
        assert!(!pending.area.trim().is_empty());
        assert!(!pending.reason.trim().is_empty());
        assert!(!pending.impact.trim().is_empty());
    }

    assert!(
        catalog
            .fields
            .iter()
            .any(|field| field.verification.status == "pending"),
        "pending fields must remain explicit"
    );
    assert!(
        catalog
            .fields
            .iter()
            .any(|field| field.verification.status == "verified"),
        "verified fields must remain explicit"
    );
}

#[test]
fn load_sources_and_semantics_cover_sections_and_units() {
    let map = loaded_sources();
    assert_eq!(map.page_version, PAGE_VERSION);
    assert_eq!(map.reference_date, REFERENCE_DATE);
    assert_eq!(map.sections.len(), PortfolioSection::ALL.len());
    let section_names: BTreeSet<&str> = map
        .sections
        .iter()
        .map(|section| section.portfolio_section.as_str())
        .collect();
    for section in PortfolioSection::ALL {
        assert!(
            section_names.contains(section.as_str()),
            "source map missing section {}",
            section.as_str()
        );
    }
    for section in &map.sections {
        assert!(!section.page_group.trim().is_empty());
        assert!(!section.primary_source.trim().is_empty());
        assert!(!section.display_rule.trim().is_empty());
        assert!(!section.dedup_rule.trim().is_empty());
        assert!(!section.verification_status.trim().is_empty());
    }
    assert!(map.supplemental.len() >= 5);
    for supplemental in &map.supplemental {
        assert!(!supplemental.endpoint.trim().is_empty());
        assert!(!supplemental.granularity.trim().is_empty());
        assert!(!supplemental.returns.is_empty());
        assert!(!supplemental.quality_rules.is_empty());
    }
    assert!(map.read_budget.formula.contains("1 + O + 2V + 2L"));
    assert!(!map.pending_sources.is_empty());

    let semantics = loaded_semantics();
    assert_eq!(semantics.page_version, PAGE_VERSION);
    assert_eq!(semantics.reference_date, REFERENCE_DATE);
    assert_eq!(semantics.contract_version, CONTRACT_VERSION);
    assert_eq!(semantics.rate_display.example_input, "-0.0446");
    assert_eq!(semantics.rate_display.example_output, "-4.46%");
    assert!(semantics.rate_display.never_derive_earned_amount_from_apy);
    assert!(semantics.value_kinds.len() >= 6);
    for kind in &semantics.value_kinds {
        assert!(!kind.kind.trim().is_empty());
        assert!(!kind.rule.trim().is_empty());
    }
    for expected_unit in [
        "TokenAmount",
        "Usd",
        "Ratio",
        "Percent",
        "Count",
        "Boolean",
        "Text",
        "Identifier",
        "Slot",
        "Timestamp",
        "UnixMilliseconds",
    ] {
        assert!(
            semantics
                .unit_definitions
                .iter()
                .any(|unit| unit.unit.starts_with(expected_unit)),
            "unit definition missing {expected_unit}"
        );
    }
    for rule in &semantics.missing_rules {
        assert!(rule.not_zero, "missing rule {} must not be zero", rule.code);
        assert!(!rule.storage.trim().is_empty());
    }
    assert!(
        semantics
            .precision_rules
            .iter()
            .any(|rule| rule.contains("0.000000001"))
    );
}

#[test]
fn load_decimals_catalog_maps_common_kamino_tokens() {
    let catalog = loaded_decimals();
    assert_eq!(catalog.page_version, PAGE_VERSION);
    assert_eq!(catalog.contract_version, CONTRACT_VERSION);
    assert_eq!(catalog.reference_date, REFERENCE_DATE);
    assert!(!catalog.source.trim().is_empty());
    assert!(!catalog.notes.trim().is_empty());
    let usdc = [
        "EPjFWdd5", "AufqSSqe", "M2qN1xzy", "bapC8G4w", "EGGkZwyT", "Dt1v",
    ]
    .concat();
    let cbbtc = [
        "cbbtcf3a", "a214zXHb", "iAZQwf41", "22FBYbra", "NdFqgw4i", "Mij",
    ]
    .concat();
    let wsol = [
        "So111111", "11111111", "11111111", "11111111", "11111111", "112",
    ]
    .concat();
    let kmno = [
        "KMNo3nJs", "BXfcpJTV", "hZcXLW7R", "mTwTt4GV", "FE7suUBo", "9sS",
    ]
    .concat();
    assert_eq!(decimals_for(&catalog, &usdc), Some(6));
    assert_eq!(decimals_for(&catalog, &cbbtc), Some(8));
    assert_eq!(decimals_for(&catalog, &wsol), Some(9));
    assert_eq!(decimals_for(&catalog, &kmno), Some(6));
    let usdt = [
        "Es9vMFrz", "aCERmJfr", "F4H2FYD4", "KCoNkY11", "McCe8Ben", "wNYB",
    ]
    .concat();
    assert_eq!(decimals_for(&catalog, &usdt), Some(6));
    assert_eq!(
        decimals_for(&catalog, "11111111111111111111111111111111"),
        None
    );

    let mut mints: BTreeSet<&str> = BTreeSet::new();
    for entry in &catalog.mints {
        assert!(
            mints.insert(entry.mint.as_str()),
            "duplicate mint entry {}",
            entry.mint
        );
        assert!(!entry.symbol.trim().is_empty());
        assert!(
            WalletAddress::parse(&entry.mint).is_ok(),
            "catalog mint must be a canonical 32-byte public address: {}",
            entry.mint
        );
    }
}

fn catalog_entry(symbol: &str, mint: &str, decimals: u8) -> MintDecimalsEntry {
    MintDecimalsEntry {
        symbol: symbol.to_string(),
        mint: mint.to_string(),
        decimals,
    }
}

#[test]
fn load_decimals_entries_keep_symbol_mint_and_decimals_values() {
    let catalog = loaded_decimals();
    assert!(catalog.mints.contains(&catalog_entry(
        "USDC",
        "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v",
        6
    )));
    assert!(catalog.mints.contains(&catalog_entry(
        "cbBTC",
        "cbbtcf3aa214zXHbiAZQwf4122FBYbraNdFqgw4iMij",
        8
    )));
}

struct TempDir {
    path: std::path::PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "uniclavigers-contract-{label}-{}-{}",
            std::process::id(),
            TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&path).unwrap();
        Self { path }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn write_proposal(expected: Revision, wallet_text: &str) -> ConditionalWriteProposal {
    ConditionalWriteProposal {
        scope: scope(),
        expected_revision: expected,
        change: BindingChange::Set(wallet(wallet_text)),
    }
}

#[test]
fn store_task_contract_holds_across_two_independent_stores() {
    let first = TempDir::new("store-a");
    let second = TempDir::new("store-b");
    for dir in [&first, &second] {
        let store = LocalStore::new(&dir.path);
        let initial_read = StoreReadTask::new(&store).run(&scope());
        assert_eq!(initial_read.terminal, read_binding_flow::State::Completed);
        assert_eq!(initial_read.outcome, ReadBindingOutcome::Absent);
        assert_eq!(
            initial_read.result,
            ProcessResult::Completed(Binding::unbound(Revision::INITIAL))
        );
        let applied = StoreWriteTask::new(&store).run(&write_proposal(Revision(0), WALLET_A));
        assert_eq!(applied.terminal, commit_binding_flow::State::Committed);
        assert_eq!(applied.result_class.terminal_state(), applied.terminal);
        assert_eq!(applied.result, StoreWriteResult::Applied(Revision(1)));
        assert_eq!(
            applied.outcome,
            CommitBindingOutcome::Committed(Revision(1))
        );
        let bound_read = StoreReadTask::new(&store).run(&scope());
        assert_eq!(bound_read.terminal, read_binding_flow::State::Completed);
        assert_eq!(
            bound_read.outcome,
            ReadBindingOutcome::Binding(Binding::bound(Revision(1), wallet(WALLET_A)))
        );
        assert_eq!(
            bound_read.result,
            ProcessResult::Completed(Binding::bound(Revision(1), wallet(WALLET_A)))
        );

        let conflict = StoreWriteTask::new(&store).run(&write_proposal(Revision(0), WALLET_B));
        assert_eq!(
            conflict.terminal,
            commit_binding_flow::State::RevisionConflict
        );
        assert_eq!(
            conflict.result,
            StoreWriteResult::Conflict(WriteConflict {
                expected: Revision(0),
                actual: Revision(1)
            })
        );
        assert_eq!(
            conflict.outcome,
            CommitBindingOutcome::RevisionConflict(WriteConflict {
                expected: Revision(0),
                actual: Revision(1)
            })
        );

        let noop = StoreWriteTask::new(&store).run(&write_proposal(Revision(1), WALLET_A));
        assert_eq!(noop.terminal, commit_binding_flow::State::Committed);
        assert_eq!(noop.result, StoreWriteResult::Applied(Revision(1)));
        assert_eq!(noop.outcome, CommitBindingOutcome::Committed(Revision(1)));

        let cleared = StoreWriteTask::new(&store).run(&ConditionalWriteProposal {
            scope: scope(),
            expected_revision: Revision(1),
            change: BindingChange::Clear,
        });
        assert_eq!(cleared.terminal, commit_binding_flow::State::Committed);
        assert_eq!(cleared.result, StoreWriteResult::Applied(Revision(2)));
        assert_eq!(
            cleared.outcome,
            CommitBindingOutcome::Committed(Revision(2))
        );
    }
}
