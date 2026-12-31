//! State-machine session that drives the reconciliation stage pipeline.
//!
//! The session owns only business progress through the declared
//! [`super::reconcile_flow`] table. Each stage invokes one pure operation and
//! consumes its answer class as an event; the next stage is always obtained
//! from `State::step` rather than a branch outside the table.

use std::collections::{BTreeMap, BTreeSet};

use super::*;
use uniclaviger_data::contracts::{AttributedDataset, ProcessResult, ReconciledPositions};
use uniclaviger_data::positions::{FieldCatalog, SourceMap};

/// One declared edge traversed by the reconciliation flow machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ReconcileEdge {
    pub from: super::reconcile_flow::State,
    pub event: super::reconcile_flow::Event,
    pub to: super::reconcile_flow::State,
}

/// Terminal answer of one reconciliation invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReconcileTerminal {
    /// Reconciled with no conflicts and no recorded gaps.
    Reconciled(ReconciledPositions),
    /// Reconciled with explicit conflicts or gaps preserved in the answer.
    ReconciledWithGaps(ReconciledPositions),
}

impl ReconcileTerminal {
    /// Declared terminal state name for this result class.
    pub fn state_name(&self) -> &'static str {
        match self {
            ReconcileTerminal::Reconciled(_) => "Reconciled",
            ReconcileTerminal::ReconciledWithGaps(_) => "ReconciledWithGaps",
        }
    }

    /// The reconciled positions carried by either terminal class.
    pub fn positions(&self) -> &ReconciledPositions {
        match self {
            ReconcileTerminal::Reconciled(positions)
            | ReconcileTerminal::ReconciledWithGaps(positions) => positions,
        }
    }

    /// Consume the terminal answer into the outward reconciled positions.
    pub fn into_positions(self) -> ReconciledPositions {
        match self {
            ReconcileTerminal::Reconciled(positions)
            | ReconcileTerminal::ReconciledWithGaps(positions) => positions,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Attributed {
    issues: Vec<Issue>,
    grouped: BTreeMap<PositionKey, Vec<Observation>>,
    raw_missing_keys: BTreeSet<PositionKey>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Deduplicated {
    issues: Vec<Issue>,
    raw_missing_keys: BTreeSet<PositionKey>,
    by_key: BTreeMap<PositionKey, Vec<Observation>>,
    detected_conflicts: Vec<ConflictingObservation>,
    obligation_kinds: BTreeMap<ObligationIdentity, EquityKind>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Mapped {
    issues: Vec<Issue>,
    record_of_key: BTreeMap<PositionKey, (PageGroup, Vec<Observation>)>,
    conflicts: Vec<ConflictingObservation>,
}

/// One running reconciliation session driven by pure stage operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReconcileSession {
    stage: super::reconcile_flow::State,
    dataset: Dataset,
    field_catalog: FieldCatalog,
    source_map: SourceMap,
    attributed: Option<Attributed>,
    deduplicated: Option<Deduplicated>,
    mapped: Option<Mapped>,
    terminal: Option<ReconcileTerminal>,
    trace: Vec<ReconcileEdge>,
}

/// Reconciliation task handle invoked by the Host by value. The dataset is
/// the declared input and the completed result carries the reconciled
/// positions answer.
pub struct ReconcileTask;

impl ReconcileTask {
    #[rustfmt::skip]
    pub fn run(dataset: Dataset, field_catalog: FieldCatalog, source_map: SourceMap) -> ProcessResult<ReconciledPositions> {
        let mut session = ReconcileSession::new(dataset, field_catalog, source_map);
        session.run_to_terminal();
        session.into_result()
    }

    /// Attribute one frozen query dataset to its target and resolve
    /// same-account cross-source identity through the named closed machine.
    pub fn attribute_dataset(dataset: Dataset) -> AttributedDataset {
        let mut session = AttributionSession::new();
        session.run(dataset)
    }
}

struct AttributionSession {
    stage: super::reconcile_attribution_flow::State,
}

impl AttributionSession {
    fn new() -> Self {
        Self {
            stage: super::reconcile_attribution_flow::State::Requested,
        }
    }

    fn run(&mut self, dataset: Dataset) -> AttributedDataset {
        use super::reconcile_attribution_flow::Event;
        let attributing = self
            .stage
            .step(Event::Start)
            .expect("reconcile_attribution_flow declares Start from Requested");
        self.stage = attributing;
        let attributed = attribute_query_dataset(&dataset);
        self.stage = self
            .stage
            .step(Event::AttributedAnswer)
            .expect("reconcile_attribution_flow declares AttributedAnswer from Attributing");
        attributed
    }
}

/// Start a reconciliation session for one frozen dataset.
fn start_reconcile(
    dataset: Dataset,
    field_catalog: FieldCatalog,
    source_map: SourceMap,
) -> ReconcileSession {
    ReconcileSession {
        stage: super::reconcile_flow::State::Receive,
        dataset,
        field_catalog,
        source_map,
        attributed: None,
        deduplicated: None,
        mapped: None,
        terminal: None,
        trace: Vec::new(),
    }
}

impl ReconcileSession {
    /// Create a reconciliation session for one frozen dataset with decoded
    /// catalog values injected by the Host.
    pub fn new(dataset: Dataset, field_catalog: FieldCatalog, source_map: SourceMap) -> Self {
        start_reconcile(dataset, field_catalog, source_map)
    }

    pub fn stage(&self) -> super::reconcile_flow::State {
        self.stage
    }

    pub fn terminal(&self) -> Option<&ReconcileTerminal> {
        self.terminal.as_ref()
    }

    pub fn trace(&self) -> &[ReconcileEdge] {
        &self.trace
    }

    /// Drive every remaining stage until a terminal result class is reached.
    pub fn run_to_terminal(&mut self) -> &ReconcileTerminal {
        while self.terminal.is_none() {
            self.advance_stage();
        }
        self.terminal
            .as_ref()
            .expect("terminal result was recorded before loop exit")
    }

    /// Consume the session into its outward task result.
    pub fn into_result(self) -> ProcessResult<ReconciledPositions> {
        match self.terminal {
            Some(terminal) => ProcessResult::Completed(terminal.into_positions()),
            None => unreachable!("reconcile session did not reach a terminal state"),
        }
    }

    fn advance(&mut self, event: super::reconcile_flow::Event) {
        let from = self.stage;
        let Some(to) = from.step(event) else {
            unreachable!("reconcile_flow is missing declared cell {from:?} --{event:?}-->")
        };
        self.stage = to;
        self.trace.push(ReconcileEdge { from, event, to });
    }

    fn advance_stage(&mut self) {
        use super::reconcile_flow::Event;
        use super::reconcile_flow::State;
        match self.stage {
            State::Receive => self.advance(Event::Received),
            State::Attribute => {
                self.attribute();
                self.advance(Event::Attributed);
            }
            State::Deduplicate => {
                self.deduplicate();
                self.advance(Event::Deduplicated);
            }
            State::MapFields => {
                self.map_fields();
                self.advance(Event::Mapped);
            }
            State::Seal => self.seal(),
            State::Reconciled | State::ReconciledWithGaps => {}
        }
    }

    fn attribute(&mut self) {
        let dataset = &self.dataset;
        let mut issues = attributed_issues(dataset);
        let mut raw_missing_keys = BTreeSet::new();

        let candidates = attributed_observations(dataset);
        let mut observations = Vec::with_capacity(candidates.len());
        for (index, mut observation) in candidates.into_iter() {
            if !has_unique_key(&observation.key) {
                let synthetic = raw_key_for(&observation, index);
                issues.push(Issue {
                    code: IssueCode::MissingUniqueKey,
                    affected: vec![AffectedItem::Position(synthetic.clone())],
                    reason: format!(
                        "observation from {}:{} at raw row {} lacks a unique key; preserved by source and row position without matching by name or amount",
                        origin_label(observation.source.origin),
                        observation.source.locator,
                        index
                    ),
                    next_step: "retry with a source row that carries its unique account/product identifier".to_string(),
                    retryable: true,
                });
                raw_missing_keys.insert(synthetic.clone());
                observation.key = synthetic;
            }
            // Underlying protocol borrows inside a vault or strategy are not
            // the wallet's direct liability and must never become a user
            // position.
            if is_underlying_borrow(&observation) {
                continue;
            }
            observations.push(observation);
        }

        let mut grouped: BTreeMap<PositionKey, Vec<Observation>> = BTreeMap::new();
        for observation in observations {
            grouped
                .entry(observation.key.clone())
                .or_default()
                .push(observation);
        }

        self.attributed = Some(Attributed {
            issues,
            grouped,
            raw_missing_keys,
        });
    }

    fn deduplicate(&mut self) {
        let attributed = self
            .attributed
            .take()
            .expect("attribute stage ran before deduplicate");
        let mut detected_conflicts = Vec::new();
        let mut by_key = BTreeMap::new();

        let obligation_kinds = collect_obligation_kinds(
            attributed
                .grouped
                .values()
                .flat_map(|observations| observations.iter().cloned()),
        );
        let issues: Vec<Issue> = attributed
            .issues
            .iter()
            .map(|issue| rekey_issue(issue, &obligation_kinds))
            .collect();

        let mut grouped: BTreeMap<PositionKey, Vec<Observation>> = BTreeMap::new();
        for (_, observations) in attributed.grouped {
            for mut observation in observations {
                observation.key = canonical_key(&observation.key, &obligation_kinds);
                grouped
                    .entry(observation.key.clone())
                    .or_default()
                    .push(observation);
            }
        }

        for (key, record_observations) in grouped {
            let (canonical, conflicts) =
                canonicalize_record_observations(&key, record_observations, &self.field_catalog);
            detected_conflicts.extend(conflicts);
            by_key.insert(key, canonical);
        }

        self.deduplicated = Some(Deduplicated {
            issues,
            raw_missing_keys: attributed.raw_missing_keys,
            by_key,
            detected_conflicts,
            obligation_kinds,
        });
    }

    fn map_fields(&mut self) {
        let deduplicated = self
            .deduplicated
            .take()
            .expect("deduplicate stage ran before map_fields");
        let catalog = &self.field_catalog;
        let mut all_issues = deduplicated.issues;
        let mut record_of_key: BTreeMap<PositionKey, (PageGroup, Vec<Observation>)> =
            BTreeMap::new();

        for (key, record_observations) in deduplicated.by_key {
            // Map every observation field against the page contract.
            for observation in &record_observations {
                all_issues.extend(validate_observation_against_catalog(observation, catalog));
            }

            // Kind/identity gaps that always stay visible.
            if !deduplicated.raw_missing_keys.contains(&key)
                && (matches!(key.subject, PositionSubject::UnknownProduct(_))
                    || key.kind == EquityKind::Unknown)
            {
                all_issues.push(Issue {
                    code: IssueCode::UnknownProduct,
                    affected: vec![AffectedItem::Position(key.clone())],
                    reason: format!(
                        "unrecognized product equity {}, {} is preserved in supplemental data",
                        product_name(&key),
                        product_id(&key)
                    ),
                    next_step: "keep the safe name and identifier; verify its frontend grouping and source mapping".to_string(),
                    retryable: true,
                });
            }

            if let PositionSubject::WithdrawTicket(ticket) = &key.subject {
                let unlinked_marker = ticket.reserve.is_none() && ticket.vault.is_none();
                let mut unlinked = unlinked_marker;
                let mut expired = false;
                for observation in &record_observations {
                    if observation.field == FieldId::new("withdraw_ticket.vault_or_unlinked")
                        && matches!(&observation.value, ObservationValue::Text(text) if text.eq_ignore_ascii_case("unlinked"))
                    {
                        unlinked = true;
                    }
                    if observation.field == FieldId::new("withdraw_ticket.invalid_flag")
                        && matches!(&observation.value, ObservationValue::Boolean(true))
                    {
                        expired = true;
                    }
                }
                if unlinked {
                    all_issues.push(Issue {
                        code: IssueCode::WithdrawTicketUnlinked,
                        affected: vec![AffectedItem::Position(key.clone())],
                        reason: "withdraw ticket has no linked reserve or vault in the source data"
                            .to_string(),
                        next_step: "keep the ticket visible with an explicit unlinked marker; do not treat it as absent".to_string(),
                        retryable: true,
                    });
                }
                if expired {
                    all_issues.push(Issue {
                        code: IssueCode::WithdrawTicketExpired,
                        affected: vec![AffectedItem::Position(key.clone())],
                        reason: "source flags the withdraw ticket invalid or expired".to_string(),
                        next_step: "keep the ticket visible with its invalid/expired flag"
                            .to_string(),
                        retryable: false,
                    });
                }
            }

            let group = group_for_key(&key);
            record_of_key.insert(key, (group, record_observations));
        }

        // Preserve existing conflicts for this target and merge with detected
        // ones.
        let target = &self.dataset.target;
        let mut conflicts: Vec<ConflictingObservation> = self
            .dataset
            .conflicts
            .iter()
            .filter(|conflict| attributed(&conflict.key, target))
            .map(|conflict| rekey_conflict(conflict, &deduplicated.obligation_kinds))
            .map(canonical_conflict)
            .collect();
        conflicts.extend(deduplicated.detected_conflicts);
        conflicts.sort_by(|a, b| {
            conflict_identity(a)
                .cmp(&conflict_identity(b))
                .then_with(|| a.reason.cmp(&b.reason))
        });
        conflicts.dedup_by(|a, b| conflict_identity(a) == conflict_identity(b));

        for conflict in &conflicts {
            let already_reported = all_issues.iter().any(|issue| {
                issue.code == IssueCode::ConflictingObservation
                    && issue
                        .affected
                        .contains(&AffectedItem::Position(conflict.key.clone()))
                    && issue
                        .affected
                        .contains(&AffectedItem::Field(conflict.field.clone()))
            });
            if !already_reported {
                all_issues.push(Issue {
                    code: IssueCode::ConflictingObservation,
                    affected: vec![
                        AffectedItem::Position(conflict.key.clone()),
                        AffectedItem::Field(conflict.field.clone()),
                    ],
                    reason: conflict.reason.clone(),
                    next_step: "compare both sources and source times; both observations are preserved for review".to_string(),
                    retryable: false,
                });
            }
        }

        self.mapped = Some(Mapped {
            issues: all_issues,
            record_of_key,
            conflicts,
        });
    }

    fn seal(&mut self) {
        use super::reconcile_flow::Event;
        let mapped = self
            .mapped
            .take()
            .expect("map_fields stage ran before seal");
        let all_issues = sort_dedup_issues(mapped.issues);
        let conflicts = mapped.conflicts;

        let mut records = Vec::with_capacity(mapped.record_of_key.len());
        for (key, (group, observations)) in mapped.record_of_key {
            let issues: Vec<Issue> = all_issues
                .iter()
                .filter(|issue| issue_applies_to_key(issue, &key, &observations, &self.source_map))
                .cloned()
                .collect();
            records.push(PositionRecord {
                key,
                group,
                observations,
                issues,
            });
        }

        let mut by_group: BTreeMap<PageGroup, Vec<PositionRecord>> = BTreeMap::new();
        for record in records {
            by_group.entry(record.group).or_default().push(record);
        }
        let mut groups = Vec::with_capacity(by_group.len());
        for (group, group_records) in &by_group {
            let complete = group_is_complete(*group, &self.dataset, &all_issues, &self.source_map);
            groups.push(PositionGroup {
                group: *group,
                label: group_label(*group).to_string(),
                position_count: complete.then_some(group_records.len() as u64),
                records: group_records.clone(),
            });
        }

        let positions: Vec<PositionRecord> = by_group.into_values().flatten().collect();
        let result = ReconciledPositions {
            records: positions,
            groups,
            conflicts,
            issues: all_issues,
        };
        let clean = result.issues.is_empty() && result.conflicts.is_empty();
        if clean {
            self.advance(Event::SealedClean);
            self.terminal = Some(ReconcileTerminal::Reconciled(result));
        } else {
            self.advance(Event::SealedWithGaps);
            self.terminal = Some(ReconcileTerminal::ReconciledWithGaps(result));
        }
    }
}
