//! Component-position tests for the reconciliation task state machine.
//!
//! The declared `reconcile_flow` machine is walked exhaustively within a
//! finite depth, then the session owner is driven over scripted datasets that
//! hand out clean results, conflicts and gaps in arbitrary observation order.
//! Tests assert on terminal result classes and the reconciled positions answer,
//! never on lower-layer internal fields.

mod support;

use uniclaviger_component_position_reconcile::reconcile::{
    ReconcileSession, ReconcileTask, ReconcileTerminal, reconcile_flow,
};
use uniclaviger_data::contracts::{ProcessResult, ReconciledPositions};
use uniclaviger_data::positions::{FieldCatalog, PAGE_VERSION, SourceMap};
use uniclaviger_data::shapes::*;
use uniclaviger_kernel::{MachineSpec, validate_machine};

const WALLET_A: &str = "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a";
const OBSERVED_AT: i64 = 1_700_000_000_000;

fn catalogs() -> (FieldCatalog, SourceMap) {
    let root =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../contracts/positions");
    let catalog: FieldCatalog = serde_json::from_str(
        &std::fs::read_to_string(root.join("field-catalog.json")).expect("read field catalog"),
    )
    .expect("parse field catalog");
    let map: SourceMap = serde_json::from_str(
        &std::fs::read_to_string(root.join("source-map.json")).expect("read source map"),
    )
    .expect("parse source map");
    (catalog, map)
}

fn reconcile_positions(data: &Dataset) -> ReconciledPositions {
    let (catalog, map) = catalogs();
    match ReconcileTask::run(data.clone(), catalog, map) {
        ProcessResult::Completed(positions) => positions,
        other => panic!("reconciliation must complete, got {other:?}"),
    }
}

fn wallet(text: &str) -> WalletAddress {
    WalletAddress::parse(text).unwrap()
}

fn target() -> QueryTarget {
    QueryTarget {
        request_id: RequestId("req-reconcile-flow".to_string()),
        scope: Scope::new("config-default", Network::MainnetBeta),
        wallet: wallet(WALLET_A),
        binding_revision: Revision(1),
        read_started_at: Timestamp::from_millis(OBSERVED_AT),
        page_version: PageVersion::new(PAGE_VERSION),
    }
}

fn dataset(observations: Vec<Observation>) -> Dataset {
    Dataset {
        target: target(),
        observations,
        conflicts: vec![],
        sections: vec![],
        accounts: vec![],
        issues: vec![],
        slot_range: None,
        observed_at: Timestamp::from_millis(OBSERVED_AT),
    }
}

fn key() -> PositionKey {
    PositionKey::obligation(
        Network::MainnetBeta,
        wallet(WALLET_A),
        EquityKind::Lending,
        "GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq",
        "g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT",
    )
}

fn observation(field: &str, value: &str, locator: &str) -> Observation {
    Observation {
        key: key(),
        line: Some(AssetLine {
            direction: Direction::Deposit,
            reserve: Some(AccountId::new(
                "2M63RiFcaBhnuEY26tPQJUw7ALwr67d3etXXd5wWSctG",
            )),
            mint: MintId("2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK".to_string()),
        }),
        field: FieldId::new(field),
        value: ObservationValue::Decimal(ExactDecimal::parse(value).unwrap()),
        unit: Unit::TokenAmount(9),
        source: SourceRef {
            origin: SourceOrigin::PortfolioApi,
            locator: locator.to_string(),
        },
        observed_at: Timestamp::from_millis(OBSERVED_AT),
        data_time: Some(Timestamp::from_millis(OBSERVED_AT)),
        slot: Some(Slot(100)),
        corroborating_sources: Vec::new(),
    }
}

fn state_from_spec(name: &str) -> reconcile_flow::State {
    reconcile_flow::State::ALL
        .iter()
        .copied()
        .find(|state| state.name() == name)
        .unwrap_or_else(|| panic!("unknown reconcile state {name}"))
}

fn event_from_spec(name: &str) -> reconcile_flow::Event {
    reconcile_flow::Event::ALL
        .iter()
        .copied()
        .find(|event| event.name() == name)
        .unwrap_or_else(|| panic!("unknown reconcile event {name}"))
}

fn walk_reconcile_machine() -> support::WalkReport {
    let spec: &MachineSpec = &reconcile_flow::SPEC;
    let declared: Vec<(
        reconcile_flow::State,
        reconcile_flow::Event,
        reconcile_flow::State,
    )> = spec
        .transitions
        .iter()
        .filter(|transition| transition.target != uniclaviger_kernel::REJECT_TARGET)
        .map(|transition| {
            (
                state_from_spec(transition.from),
                event_from_spec(transition.event),
                state_from_spec(transition.target),
            )
        })
        .collect();
    support::walk_machine(
        state_from_spec(spec.initial),
        reconcile_flow::State::ALL,
        spec.terminal,
        reconcile_flow::Event::ALL,
        &declared,
        |state| state.name(),
        |event| event.name(),
        |state, event| state.step(event),
        16,
    )
}

#[test]
fn reconcile_flow_is_bounded_exhaustively_reachable() {
    assert_eq!(validate_machine(&reconcile_flow::SPEC), Ok(()));
    assert!(reconcile_flow::SPEC.open.is_empty());
    let report = walk_reconcile_machine();

    let expected_states: std::collections::BTreeSet<String> = reconcile_flow::State::ALL
        .iter()
        .map(|state| state.name().to_string())
        .collect();
    assert_eq!(report.reachable_states, expected_states);

    let declared_edges: std::collections::BTreeSet<(String, String, String)> = reconcile_flow::SPEC
        .transitions
        .iter()
        .filter(|transition| transition.target != uniclaviger_kernel::REJECT_TARGET)
        .map(|transition| {
            (
                transition.from.to_string(),
                transition.event.to_string(),
                transition.target.to_string(),
            )
        })
        .collect();
    assert_eq!(report.reachable_edges, declared_edges);

    for state in reconcile_flow::State::ALL {
        let has_outgoing = reconcile_flow::Event::ALL
            .iter()
            .any(|event| state.step(*event).is_some());
        let is_terminal = reconcile_flow::SPEC.terminal.contains(&state.name());
        assert_eq!(
            has_outgoing,
            !is_terminal,
            "state {} terminal={is_terminal} outgoing={has_outgoing}",
            state.name()
        );
    }
}

#[test]
fn reconcile_flow_golden_paths_reach_both_terminal_classes() {
    use reconcile_flow::{Event, State};
    let golden_clean = [
        (State::Receive, Event::Received, State::Attribute),
        (State::Attribute, Event::Attributed, State::Deduplicate),
        (State::Deduplicate, Event::Deduplicated, State::MapFields),
        (State::MapFields, Event::Mapped, State::Seal),
        (State::Seal, Event::SealedClean, State::Reconciled),
    ];
    let golden_gaps = [
        (State::Receive, Event::Received, State::Attribute),
        (State::Attribute, Event::Attributed, State::Deduplicate),
        (State::Deduplicate, Event::Deduplicated, State::MapFields),
        (State::MapFields, Event::Mapped, State::Seal),
        (
            State::Seal,
            Event::SealedWithGaps,
            State::ReconciledWithGaps,
        ),
    ];
    for (from, event, to) in golden_clean.into_iter().chain(golden_gaps) {
        assert_eq!(from.step(event), Some(to));
    }
}

fn trace_names(
    session: &uniclaviger_component_position_reconcile::reconcile::ReconcileSession,
) -> Vec<(String, String, String)> {
    session
        .trace()
        .iter()
        .map(|edge| {
            (
                edge.from.name().to_string(),
                edge.event.name().to_string(),
                edge.to.name().to_string(),
            )
        })
        .collect()
}

fn assert_session(clean: bool, data: &Dataset, expected_terminal: &ReconcileTerminal) {
    let (catalog, map) = catalogs();
    let mut session = ReconcileSession::new(data.clone(), catalog, map);
    assert_eq!(session.stage(), reconcile_flow::State::Receive);
    assert!(session.terminal().is_none());
    assert!(session.trace().is_empty());

    let terminal = session.run_to_terminal().clone();
    assert_eq!(&terminal, expected_terminal);
    assert_eq!(session.stage().name(), terminal.state_name());
    assert_eq!(
        terminal.state_name(),
        if clean {
            "Reconciled"
        } else {
            "ReconciledWithGaps"
        }
    );

    let seal_event = if clean {
        "SealedClean"
    } else {
        "SealedWithGaps"
    };
    assert_eq!(
        trace_names(&session),
        vec![
            (
                "Receive".to_string(),
                "Received".to_string(),
                "Attribute".to_string()
            ),
            (
                "Attribute".to_string(),
                "Attributed".to_string(),
                "Deduplicate".to_string()
            ),
            (
                "Deduplicate".to_string(),
                "Deduplicated".to_string(),
                "MapFields".to_string()
            ),
            (
                "MapFields".to_string(),
                "Mapped".to_string(),
                "Seal".to_string()
            ),
            (
                "Seal".to_string(),
                seal_event.to_string(),
                terminal.state_name().to_string()
            ),
        ]
    );

    let positions = terminal.positions();
    assert_eq!(&reconcile_positions(data), positions);
    assert_eq!(
        {
            let (catalog, map) = catalogs();
            ReconcileTask::run(data.clone(), catalog, map)
        },
        ProcessResult::Completed(positions.clone())
    );

    let (catalog, map) = catalogs();
    let mut fresh = ReconcileSession::new(data.clone(), catalog, map);
    fresh.run_to_terminal();
    let result: ProcessResult<ReconciledPositions> = fresh.into_result();
    assert_eq!(result, ProcessResult::Completed(positions.clone()));
}

#[test]
fn scripted_datasets_drive_reconcile_session_answers_and_terminal_classes() {
    // Clean dataset: no records and no gaps -> clean terminal class.
    let clean = dataset(vec![]);
    let clean_result = reconcile_positions(&clean);
    assert!(clean_result.records.is_empty());
    assert!(clean_result.issues.is_empty());
    assert!(clean_result.conflicts.is_empty());
    assert_session(true, &clean, &ReconcileTerminal::Reconciled(clean_result));

    // Gap dataset: an unmapped field is kept and reported, never dropped.
    let gap = dataset(vec![observation(
        "borrowing.unmapped_column",
        "1",
        "portfolio:gap",
    )]);
    let gap_result = reconcile_positions(&gap);
    assert_eq!(gap_result.records.len(), 1);
    assert_eq!(gap_result.records[0].observations.len(), 1);
    assert!(
        gap_result
            .issues
            .iter()
            .any(|issue| issue.code == IssueCode::UnmappedField)
    );
    assert_session(
        false,
        &gap,
        &ReconcileTerminal::ReconciledWithGaps(gap_result.clone()),
    );

    // Conflict dataset: conflicting observations for the same key/line/field
    // are both preserved and produce a gap. Observation order is scripted in
    // forward, reversed and rotated deliveries and must yield the same answer.
    let first = observation("borrowing.deposit_quantity", "10", "portfolio:a");
    let second = observation("borrowing.deposit_quantity", "11", "klend:b");
    let mut orders = vec![
        vec![first.clone(), second.clone()],
        vec![second.clone(), first.clone()],
    ];
    for round in 1..=3 {
        let mut order = vec![first.clone(), second.clone()];
        order.rotate_left(round % 2);
        orders.push(order);
    }
    let mut first_conflict_result: Option<ReconciledPositions> = None;
    for order in orders {
        let conflicted = dataset(order);
        let result = reconcile_positions(&conflicted);
        assert_eq!(result.records.len(), 1);
        assert_eq!(
            result.records[0].observations.len(),
            2,
            "both conflicting observations are kept"
        );
        assert!(!result.conflicts.is_empty());
        assert!(
            result
                .issues
                .iter()
                .any(|issue| issue.code == IssueCode::ConflictingObservation)
        );
        match &first_conflict_result {
            Some(expected) => assert_eq!(&result, expected),
            None => first_conflict_result = Some(result.clone()),
        }
        assert_session(
            false,
            &conflicted,
            &ReconcileTerminal::ReconciledWithGaps(result),
        );
    }
}
