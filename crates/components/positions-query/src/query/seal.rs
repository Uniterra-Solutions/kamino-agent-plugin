//! Evidence reduction and single emission of the query report.
//!
//! The reduction is a pure function of the frozen target, the collected
//! evidence and the recorded gaps. It applies the coverage decision table from
//! the architecture: only a complete, proven-empty scope with zero records may
//! say "no positions"; facts with an unproven necessary item are partial; no
//! usable fact at all is an error.

use std::collections::{BTreeMap, BTreeSet};

use uniclaviger_data::contracts::{EvidenceOutcome, ExternalEvidence, StopReason};
use uniclaviger_data::positions::{
    FieldCatalog, FieldContract, JSON_SCHEMA_VERSION, PendingVerification,
};
use uniclaviger_data::shapes::*;

/// Summary of the coverage decision for one dataset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CoverageAssessment {
    /// At least one attributable valid detail or independently proven empty
    /// sub-scope exists.
    pub(crate) usable_facts: bool,
    /// All necessary scopes and fields are proven and the wallet has no
    /// positions.
    pub(crate) proven_empty_scope: bool,
    pub(crate) completeness: Completeness,
}

/// Decide the report status from a dataset without consuming the caller's
/// evidence. The returned report is deterministic for equal input.
pub(crate) fn seal_dataset(binding: &Binding, dataset: &Dataset, catalog: &FieldCatalog) -> Report {
    reduce(binding, dataset, catalog).report
}

/// Return only the coverage decision for a dataset.
pub(crate) fn assess_dataset(dataset: &Dataset, catalog: &FieldCatalog) -> CoverageAssessment {
    let reduction = reduce(&Binding::unbound(Revision::INITIAL), dataset, catalog);
    CoverageAssessment {
        usable_facts: reduction.usable_facts,
        proven_empty_scope: reduction.proven_empty_scope,
        completeness: reduction.report.status,
    }
}

/// Only a complete report with zero records and no unresolved gaps may say
/// the wallet has no positions.
#[cfg(test)]
pub(crate) fn may_claim_no_positions(report: &Report) -> bool {
    report.status == Completeness::Complete
        && report.positions.is_empty()
        && report.groups.is_empty()
        && report.issues.is_empty()
        && report.coverage.conflicts.is_empty()
}

/// Whether the report carries at least one retryable gap.
#[cfg(test)]
pub(crate) fn requires_retry(report: &Report) -> bool {
    report.issues.iter().any(|issue| issue.retryable)
}

/// Build a gap for a terminal external evidence outcome when the source did
/// not already provide a more specific issue.
pub(crate) fn issue_for_evidence_outcome(
    evidence: &ExternalEvidence,
    subject_key: Option<&PositionKey>,
) -> Option<Issue> {
    let mut affected: Vec<AffectedItem> = evidence
        .unexamined
        .iter()
        .filter_map(|scope| scope.section.map(AffectedItem::Section))
        .collect();
    affected.sort_by_key(issue_affected_sort_key);
    affected.dedup();
    if affected.is_empty() {
        affected.push(match subject_key {
            Some(key) => AffectedItem::Position(key.clone()),
            None => AffectedItem::All,
        });
    }

    if evidence.outcome == EvidenceOutcome::Complete && evidence.unexamined.is_empty() {
        return None;
    }

    let (code, retryable, label) = match evidence.outcome {
        EvidenceOutcome::Complete => (
            IssueCode::PaginationInterrupted,
            true,
            "source declared completion while leaving part of the scope unexamined",
        ),
        EvidenceOutcome::Partial(stop) => match stop {
            StopReason::PaginationInterrupted => (
                IssueCode::PaginationInterrupted,
                true,
                "pagination interrupted before the source scope was exhausted",
            ),
            StopReason::Timeout => (
                IssueCode::Timeout,
                true,
                "source read timed out before the scope was exhausted",
            ),
            StopReason::Rejected => (IssueCode::SourceRejected, false, "source rejected the read"),
            StopReason::LimitReached => (
                IssueCode::LimitReached,
                true,
                "source read reached its limit before the scope was exhausted",
            ),
            StopReason::DuplicateCursor => (
                IssueCode::DuplicateCursor,
                true,
                "source returned a duplicate pagination cursor",
            ),
            StopReason::SourceFailed => (
                IssueCode::SourceFailed,
                true,
                "source failed before the scope was exhausted",
            ),
            StopReason::Unsupported => (
                IssueCode::UnsupportedNetwork,
                false,
                "source does not support this target",
            ),
        },
        EvidenceOutcome::Unsupported => (
            IssueCode::UnsupportedNetwork,
            false,
            "source does not support this target",
        ),
        EvidenceOutcome::Rejected => (IssueCode::SourceRejected, false, "source rejected the read"),
        EvidenceOutcome::TimedOut => (
            IssueCode::Timeout,
            true,
            "source read timed out before the scope was exhausted",
        ),
        EvidenceOutcome::LimitReached => (
            IssueCode::LimitReached,
            true,
            "source read reached its limit before the scope was exhausted",
        ),
        EvidenceOutcome::DuplicateCursor => (
            IssueCode::DuplicateCursor,
            true,
            "source returned a duplicate pagination cursor",
        ),
        EvidenceOutcome::Failed => (
            IssueCode::SourceFailed,
            true,
            "source failed before the scope was exhausted",
        ),
    };

    let unexamined_note = if evidence.unexamined.is_empty() {
        String::new()
    } else {
        let scopes: BTreeSet<&str> = evidence
            .unexamined
            .iter()
            .map(|scope| scope.description.as_str())
            .collect();
        format!(
            "; unexamined scope: {}",
            scopes.into_iter().collect::<Vec<_>>().join(", ")
        )
    };

    Some(Issue {
        code,
        affected,
        reason: format!("{label}{unexamined_note}"),
        next_step: if retryable {
            "retry the query".to_string()
        } else {
            "verify the source mapping and wallet address".to_string()
        },
        retryable,
    })
}

/// Map a missing observation reason to a gap. `NotApplicable` is not a gap:
/// it is the proven statement that the source does not define the field.
pub(crate) fn issue_for_missing_value(
    key: &PositionKey,
    field: &FieldId,
    value: &ObservationValue,
) -> Option<Issue> {
    let affected = vec![
        AffectedItem::Position(key.clone()),
        AffectedItem::Field(field.clone()),
    ];
    match value {
        ObservationValue::Decimal(_) | ObservationValue::Boolean(_) | ObservationValue::Text(_) => {
            None
        }
        ObservationValue::Null => Some(Issue {
            code: IssueCode::UnmappedField,
            affected,
            reason: format!("source returned null for required field {}", field.as_str()),
            next_step: "retry the source read or confirm the field mapping".to_string(),
            retryable: true,
        }),
        ObservationValue::Missing(reason) => {
            let (code, retryable, description) = match reason {
                MissingReason::SourceNull => {
                    (IssueCode::UnmappedField, true, "source field is null")
                }
                MissingReason::FieldAbsent => (
                    IssueCode::UnmappedField,
                    true,
                    "source omitted the expected field",
                ),
                MissingReason::NotApplicable => return None,
                MissingReason::Unavailable => (
                    IssueCode::UnmappedField,
                    true,
                    "source field is unavailable",
                ),
                MissingReason::PendingVerification => (
                    IssueCode::PendingVerification,
                    false,
                    "frontend definition is pending verification",
                ),
                MissingReason::Stale => (
                    IssueCode::StaleData,
                    true,
                    "source data is known to be stale",
                ),
                MissingReason::PriceUnavailable => (
                    IssueCode::PriceUnavailable,
                    true,
                    "price conversion is unavailable",
                ),
                MissingReason::RateUnavailable => (
                    IssueCode::RateUnavailable,
                    true,
                    "rate or exchange conversion is unavailable",
                ),
                MissingReason::StreamHeld => (
                    IssueCode::StreamHeld,
                    true,
                    "withdraw-ticket stream is held",
                ),
                MissingReason::Unsupported => (
                    IssueCode::UnmappedField,
                    false,
                    "source does not support the field",
                ),
                MissingReason::UnknownPeriod => (
                    IssueCode::PeriodUnknown,
                    true,
                    "observation period is unknown",
                ),
                MissingReason::NotComputed => (
                    IssueCode::UnmappedField,
                    true,
                    "source did not compute the field",
                ),
                MissingReason::TruncatedHistory => (
                    IssueCode::PnlTruncated,
                    true,
                    "history is truncated and cannot be reported as full period",
                ),
            };
            Some(Issue {
                code,
                affected,
                reason: format!("{description} (field {})", field.as_str()),
                next_step: if retryable {
                    "retry the query or supplement the missing field".to_string()
                } else {
                    "resolve the pending verification or source support".to_string()
                },
                retryable,
            })
        }
    }
}

pub(crate) fn push_issue(issues: &mut Vec<Issue>, mut candidate: Issue) {
    candidate.affected.sort_by_key(issue_affected_sort_key);
    candidate.affected.dedup();
    if let Some(existing) = issues.iter_mut().find(|issue| {
        issue.code == candidate.code
            && issue.reason == candidate.reason
            && issue.next_step == candidate.next_step
            && issue.retryable == candidate.retryable
    }) {
        if existing.affected.contains(&AffectedItem::All) {
            return;
        }
        if candidate.affected.contains(&AffectedItem::All) {
            existing.affected = vec![AffectedItem::All];
            return;
        }
        for item in candidate.affected {
            if !existing.affected.contains(&item) {
                existing.affected.push(item);
            }
        }
        existing.affected.sort_by_key(issue_affected_sort_key);
        existing.affected.dedup();
        return;
    }
    issues.push(candidate);
}

fn issue_affected_sort_key(item: &AffectedItem) -> (u8, String) {
    match item {
        AffectedItem::All => (0, String::new()),
        AffectedItem::Section(section) => (1, section.as_str().to_string()),
        AffectedItem::Account(account) => (2, account.0.clone()),
        AffectedItem::Field(field) => (3, field.0.clone()),
        AffectedItem::Position(key) => (
            4,
            format!(
                "{}:{:?}:{}",
                key.wallet.as_str(),
                key.kind,
                position_subject_sort_key(&key.subject)
            ),
        ),
    }
}

fn position_subject_sort_key(subject: &PositionSubject) -> String {
    format!("{subject:?}")
}

pub(crate) fn combine_slot_ranges(
    current: Option<SlotRange>,
    slots: impl IntoIterator<Item = Option<Slot>>,
) -> Option<SlotRange> {
    let mut min = current.and_then(|range| range.min);
    let mut max = current.and_then(|range| range.max);
    for slot in slots {
        let Some(slot) = slot else { continue };
        min = Some(match min {
            Some(existing) => existing.min(slot),
            None => slot,
        });
        max = Some(match max {
            Some(existing) => existing.max(slot),
            None => slot,
        });
    }
    match (min, max) {
        (None, None) => None,
        (min, max) => Some(SlotRange::new(min, max)),
    }
}

pub(crate) fn combine_slot_range_with_range(
    current: Option<SlotRange>,
    other: Option<SlotRange>,
) -> Option<SlotRange> {
    combine_slot_ranges(
        current,
        [other.and_then(|r| r.min), other.and_then(|r| r.max)],
    )
}

type ObligationIdentity = (Network, WalletAddress, String, String);

fn source_origin_key(origin: SourceOrigin) -> &'static str {
    match origin {
        SourceOrigin::PortfolioApi => "portfolio_api",
        SourceOrigin::KlendProgram => "klend_program",
        SourceOrigin::MetricsApi => "metrics_api",
        SourceOrigin::LocalSettings => "local_settings",
        SourceOrigin::HostClock => "host_clock",
        SourceOrigin::EvidenceReduction => "evidence_reduction",
        SourceOrigin::Contract => "contract",
    }
}

fn source_sort_key(source: &SourceRef) -> (String, String) {
    (
        source_origin_key(source.origin).to_string(),
        source.locator.clone(),
    )
}

fn observation_meta_sort_key(observation: &Observation) -> String {
    format!(
        "{}|{}|{}|{}|{}",
        source_origin_key(observation.source.origin),
        observation.source.locator,
        observation.observed_at.as_millis(),
        observation
            .data_time
            .map(Timestamp::as_millis)
            .map(|value| value.to_string())
            .unwrap_or_default(),
        observation
            .slot
            .map(|slot| slot.get().to_string())
            .unwrap_or_default()
    )
}

fn merge_equal_observations(mut observations: Vec<Observation>) -> Observation {
    let mut sources: Vec<SourceRef> = Vec::new();
    for observation in &observations {
        sources.push(observation.source.clone());
        sources.extend(observation.corroborating_sources.iter().cloned());
    }
    sources.sort_by_key(source_sort_key);
    sources.dedup();
    observations.sort_by_key(observation_meta_sort_key);
    let mut merged = observations
        .into_iter()
        .next()
        .expect("merge_equal_observations requires at least one observation");
    if let Some((primary, rest)) = sources.split_first() {
        merged.source = primary.clone();
        merged.corroborating_sources = rest.to_vec();
    } else {
        merged.corroborating_sources = Vec::new();
    }
    merged
}

fn obligation_identity(key: &PositionKey) -> Option<ObligationIdentity> {
    match &key.subject {
        PositionSubject::Obligation(locator) => Some((
            key.network,
            key.wallet.clone(),
            locator.market.0.clone(),
            locator.obligation.0.clone(),
        )),
        _ => None,
    }
}

fn obligation_kind_rank(kind: EquityKind) -> u8 {
    match kind {
        EquityKind::Multiply => 3,
        EquityKind::Leverage => 2,
        EquityKind::Lending => 1,
        _ => 0,
    }
}

fn collect_obligation_kinds(
    observations: impl Iterator<Item = Observation>,
) -> BTreeMap<ObligationIdentity, EquityKind> {
    let mut kinds = BTreeMap::new();
    for observation in observations {
        let Some(identity) = obligation_identity(&observation.key) else {
            continue;
        };
        let kind = observation.key.kind;
        kinds
            .entry(identity)
            .and_modify(|current| {
                if obligation_kind_rank(kind) > obligation_kind_rank(*current) {
                    *current = kind;
                }
            })
            .or_insert(kind);
    }
    kinds
}

fn canonical_key(
    key: &PositionKey,
    obligation_kinds: &BTreeMap<ObligationIdentity, EquityKind>,
) -> PositionKey {
    let Some(identity) = obligation_identity(key) else {
        return key.clone();
    };
    let Some(kind) = obligation_kinds.get(&identity) else {
        return key.clone();
    };
    PositionKey {
        network: key.network,
        wallet: key.wallet.clone(),
        kind: *kind,
        subject: key.subject.clone(),
    }
}

fn rekey_issue(
    issue: &Issue,
    obligation_kinds: &BTreeMap<ObligationIdentity, EquityKind>,
) -> Issue {
    let mut rekeyed = issue.clone();
    for affected in &mut rekeyed.affected {
        if let AffectedItem::Position(key) = affected {
            *key = canonical_key(key, obligation_kinds);
        }
    }
    rekeyed
}

fn rekey_conflict(
    conflict: &ConflictingObservation,
    obligation_kinds: &BTreeMap<ObligationIdentity, EquityKind>,
) -> ConflictingObservation {
    let mut rekeyed = conflict.clone();
    rekeyed.key = canonical_key(&conflict.key, obligation_kinds);
    rekeyed.first.key = canonical_key(&conflict.first.key, obligation_kinds);
    rekeyed.second.key = canonical_key(&conflict.second.key, obligation_kinds);
    rekeyed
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

fn field_is_pending(field: &FieldId, catalog: &FieldCatalog) -> bool {
    match catalog_field(catalog, field.as_str()) {
        None => true,
        Some(contract) => {
            contract.verification.status == "pending"
                || catalog_pending(catalog, field.as_str()).is_some()
        }
    }
}

fn values_conflict(first: &Observation, second: &Observation) -> bool {
    if matches!(first.value, ObservationValue::Missing(_))
        || matches!(second.value, ObservationValue::Missing(_))
    {
        return false;
    }
    first.value != second.value || first.unit != second.unit
}

fn canonicalize_record_observations(
    key: &PositionKey,
    observations: Vec<Observation>,
    catalog: &FieldCatalog,
) -> (Vec<Observation>, Vec<ConflictingObservation>) {
    let mut by_line_field: BTreeMap<(Option<AssetLine>, FieldId), Vec<Observation>> =
        BTreeMap::new();
    for observation in observations {
        by_line_field
            .entry((observation.line.clone(), observation.field.clone()))
            .or_default()
            .push(observation);
    }
    let mut canonical = Vec::new();
    let mut conflicts = Vec::new();
    for ((_, field), group) in by_line_field {
        let mut partitions: Vec<Vec<Observation>> = Vec::new();
        for observation in group {
            if let Some(partition) = partitions.iter_mut().find(|partition| {
                partition[0].value == observation.value && partition[0].unit == observation.unit
            }) {
                partition.push(observation);
            } else {
                partitions.push(vec![observation]);
            }
        }
        let mut merged: Vec<Observation> = partitions
            .into_iter()
            .map(merge_equal_observations)
            .collect();
        merged.sort_by_key(observation_sort_key);
        if !field_is_pending(&field, catalog) {
            for i in 0..merged.len() {
                for j in (i + 1)..merged.len() {
                    if values_conflict(&merged[i], &merged[j]) {
                        conflicts.push(canonical_conflict(ConflictingObservation {
                            key: key.clone(),
                            field: field.clone(),
                            first: merged[i].clone(),
                            second: merged[j].clone(),
                            reason: format!(
                                "sources {}:{} and {}:{} disagree for the same key and line/field",
                                source_origin_key(merged[i].source.origin),
                                merged[i].source.locator,
                                source_origin_key(merged[j].source.origin),
                                merged[j].source.locator
                            ),
                        }));
                    }
                }
            }
        }
        canonical.extend(merged);
    }
    canonical.sort_by_key(observation_sort_key);
    (canonical, conflicts)
}

fn canonical_conflict(mut conflict: ConflictingObservation) -> ConflictingObservation {
    if observation_sort_key(&conflict.first) > observation_sort_key(&conflict.second) {
        std::mem::swap(&mut conflict.first, &mut conflict.second);
    }
    conflict
}

fn conflict_sort_key(conflict: &ConflictingObservation) -> String {
    format!(
        "{:?}|{:?}|{:?}|{:?}",
        conflict.key,
        conflict.field,
        observation_sort_key(&conflict.first),
        observation_sort_key(&conflict.second)
    )
}

struct Reduction {
    report: Report,
    usable_facts: bool,
    proven_empty_scope: bool,
}

fn reduce(binding: &Binding, dataset: &Dataset, catalog: &FieldCatalog) -> Reduction {
    let target = &dataset.target;
    let mut issues: Vec<Issue> = Vec::new();
    for issue in &dataset.issues {
        push_issue(&mut issues, issue.clone());
    }

    let global_outage = dataset.issues.iter().any(|issue| {
        issue.affected.contains(&AffectedItem::All)
            && matches!(
                issue.code,
                IssueCode::Timeout
                    | IssueCode::SourceFailed
                    | IssueCode::UnsupportedNetwork
                    | IssueCode::SourceRejected
            )
    });

    // ---- section coverage ------------------------------------------------
    let mut sections_by_kind: BTreeMap<PortfolioSection, Vec<&SectionEvidence>> = BTreeMap::new();
    for section in &dataset.sections {
        sections_by_kind
            .entry(section.section)
            .or_default()
            .push(section);
    }

    let mut decided_sections = 0usize;
    let mut section_conflict = false;
    for section_kind in PortfolioSection::ALL {
        let entries = sections_by_kind
            .get(section_kind)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let section = match entries {
            [] => {
                if !global_outage {
                    push_issue(
                        &mut issues,
                        Issue {
                            code: IssueCode::MissingSection,
                            affected: vec![AffectedItem::Section(*section_kind)],
                            reason: format!(
                                "required section {} has no evidence",
                                section_kind.as_str()
                            ),
                            next_step: "retry the query for this section".to_string(),
                            retryable: true,
                        },
                    );
                }
                continue;
            }
            [single] => *single,
            [first, rest @ ..] => {
                if rest.iter().any(|other| *other != *first) {
                    section_conflict = true;
                    push_issue(
                        &mut issues,
                        Issue {
                            code: IssueCode::ConflictingObservation,
                            affected: vec![AffectedItem::Section(*section_kind)],
                            reason: format!(
                                "conflicting evidence records for section {}",
                                section_kind.as_str()
                            ),
                            next_step: "re-read this section from a single source time".to_string(),
                            retryable: false,
                        },
                    );
                }
                *first
            }
        };

        if let Some(issue) = &section.issue {
            push_issue(&mut issues, issue.clone());
        }

        let mut decided = false;
        match section.outcome {
            SectionOutcome::Responded => {
                let applied = section.applied_slot;
                let lag = match (applied, section.min_slot) {
                    (Some(applied), Some(min_slot)) => applied < min_slot,
                    _ => false,
                };
                if section.stream_held {
                    push_issue(
                        &mut issues,
                        Issue {
                            code: IssueCode::StreamHeld,
                            affected: vec![AffectedItem::Section(*section_kind)],
                            reason: format!(
                                "section {} stream is held; coverage cannot be proven",
                                section_kind.as_str()
                            ),
                            next_step: "retry after the stream resumes".to_string(),
                            retryable: true,
                        },
                    );
                }
                if lag {
                    push_issue(
                        &mut issues,
                        Issue {
                            code: IssueCode::SyncLag,
                            affected: vec![AffectedItem::Section(*section_kind)],
                            reason: format!(
                                "section {} applied slot is behind its lower bound",
                                section_kind.as_str()
                            ),
                            next_step: "retry until the section catches up".to_string(),
                            retryable: true,
                        },
                    );
                }
                match section.indexed {
                    Some(false) => {
                        if applied.is_none() || lag {
                            push_issue(
                                &mut issues,
                                Issue {
                                    code: IssueCode::IndexedFalseUnproven,
                                    affected: vec![AffectedItem::Section(*section_kind)],
                                    reason: format!(
                                        "section {} is unindexed without sufficient scope/time evidence",
                                        section_kind.as_str()
                                    ),
                                    next_step: "retry with full scope and applied-slot evidence"
                                        .to_string(),
                                    retryable: true,
                                },
                            );
                        }
                    }
                    Some(true) => {
                        if applied.is_none() {
                            push_issue(
                                &mut issues,
                                Issue {
                                    code: IssueCode::AppliedSlotUnknown,
                                    affected: vec![AffectedItem::Section(*section_kind)],
                                    reason: format!(
                                        "section {} does not report its applied slot",
                                        section_kind.as_str()
                                    ),
                                    next_step: "retry with applied-slot evidence".to_string(),
                                    retryable: true,
                                },
                            );
                        }
                    }
                    None => {
                        push_issue(
                            &mut issues,
                            Issue {
                                code: IssueCode::IndexedFalseUnproven,
                                affected: vec![AffectedItem::Section(*section_kind)],
                                reason: format!(
                                    "section {} does not prove whether it is indexed",
                                    section_kind.as_str()
                                ),
                                next_step: "retry with indexing evidence".to_string(),
                                retryable: true,
                            },
                        );
                    }
                }

                let has_own_gap = section.issue.is_some()
                    || section.stream_held
                    || lag
                    || applied.is_none()
                    || section.indexed.is_none()
                    || (section.indexed == Some(false) && (applied.is_none() || lag));
                if !has_own_gap {
                    decided = true;
                }
            }
            SectionOutcome::Failed => {
                push_issue(
                    &mut issues,
                    Issue {
                        code: IssueCode::SourceFailed,
                        affected: vec![AffectedItem::Section(*section_kind)],
                        reason: format!("section {} read failed", section_kind.as_str()),
                        next_step: "retry the query".to_string(),
                        retryable: true,
                    },
                );
            }
            SectionOutcome::Missing => {
                if !global_outage {
                    push_issue(
                        &mut issues,
                        Issue {
                            code: IssueCode::MissingSection,
                            affected: vec![AffectedItem::Section(*section_kind)],
                            reason: format!(
                                "section {} is missing from the response",
                                section_kind.as_str()
                            ),
                            next_step: "retry the query for this section".to_string(),
                            retryable: true,
                        },
                    );
                }
            }
            SectionOutcome::Unsupported => {
                push_issue(
                    &mut issues,
                    Issue {
                        code: IssueCode::UnsupportedNetwork,
                        affected: vec![AffectedItem::Section(*section_kind)],
                        reason: format!(
                            "section {} is unsupported for this target",
                            section_kind.as_str()
                        ),
                        next_step: "verify the network/source mapping".to_string(),
                        retryable: false,
                    },
                );
            }
        }
        if decided {
            decided_sections += 1;
        }
    }

    // ---- account verification -------------------------------------------
    let mut accounts_proven = true;
    for account in &dataset.accounts {
        let mut account_ok = true;
        if !account.program_owner_verified
            || !account.wallet_owner_verified
            || !account.market_verified
            || account.wallet_owner.0 != target.wallet.as_str()
        {
            account_ok = false;
            push_issue(
                &mut issues,
                Issue {
                    code: IssueCode::OwnerMismatch,
                    affected: vec![AffectedItem::Account(account.obligation.clone())],
                    reason: "account ownership or market association could not be verified"
                        .to_string(),
                    next_step: "re-read the account from the expected program owner".to_string(),
                    retryable: true,
                },
            );
        }
        if !account.layout_supported {
            account_ok = false;
            push_issue(
                &mut issues,
                Issue {
                    code: IssueCode::LayoutUnsupported,
                    affected: vec![AffectedItem::Account(account.obligation.clone())],
                    reason: "account layout is not supported by the decoder".to_string(),
                    next_step: "retry with a supported decoder layout".to_string(),
                    retryable: true,
                },
            );
        }
        if account.slot.is_none() {
            account_ok = false;
            push_issue(
                &mut issues,
                Issue {
                    code: IssueCode::AppliedSlotUnknown,
                    affected: vec![AffectedItem::Account(account.obligation.clone())],
                    reason: "account evidence has no data slot".to_string(),
                    next_step: "retry with slot evidence".to_string(),
                    retryable: true,
                },
            );
        }
        if !account_ok {
            accounts_proven = false;
        }
    }

    // ---- observations, conflicts and missing values ---------------------
    let mut candidate_observations: Vec<Observation> = Vec::new();
    for observation in &dataset.observations {
        if observation.key.network != target.scope.network
            || observation.key.wallet != target.wallet
        {
            push_issue(
                &mut issues,
                Issue {
                    code: IssueCode::OwnerMismatch,
                    affected: vec![AffectedItem::Position(observation.key.clone())],
                    reason: "observation belongs to a different network or wallet than the frozen target"
                        .to_string(),
                    next_step: "discard the unrelated observation and re-query the frozen target"
                        .to_string(),
                    retryable: false,
                },
            );
            continue;
        }
        candidate_observations.push(observation.clone());
    }
    for conflict in &dataset.conflicts {
        for observation in [&conflict.first, &conflict.second] {
            if observation.key.network == target.scope.network
                && observation.key.wallet == target.wallet
                && !candidate_observations.contains(observation)
            {
                candidate_observations.push(observation.clone());
            }
        }
    }
    let obligation_kinds = collect_obligation_kinds(candidate_observations.iter().cloned());
    let mut issues: Vec<Issue> = issues
        .into_iter()
        .map(|issue| rekey_issue(&issue, &obligation_kinds))
        .collect();

    let mut grouped_raw: BTreeMap<PositionKey, Vec<Observation>> = BTreeMap::new();
    for mut observation in candidate_observations {
        observation.key = canonical_key(&observation.key, &obligation_kinds);
        grouped_raw
            .entry(observation.key.clone())
            .or_default()
            .push(observation);
    }

    let mut attributed_observations: Vec<Observation> = Vec::new();
    let mut detected_conflicts: Vec<ConflictingObservation> = Vec::new();
    for (key, observations) in grouped_raw {
        let (canonical, conflicts) = canonicalize_record_observations(&key, observations, catalog);
        attributed_observations.extend(canonical);
        detected_conflicts.extend(conflicts);
    }
    attributed_observations.sort_by_key(observation_sort_key);

    let mut known_observations = 0usize;
    for observation in &attributed_observations {
        if matches!(
            observation.value,
            ObservationValue::Decimal(_) | ObservationValue::Boolean(_) | ObservationValue::Text(_)
        ) {
            known_observations += 1;
        }
        if let Some(issue) =
            issue_for_missing_value(&observation.key, &observation.field, &observation.value)
        {
            push_issue(&mut issues, issue);
        }
        match catalog_field(catalog, observation.field.as_str()) {
            None => push_issue(
                &mut issues,
                Issue {
                    code: IssueCode::UnmappedField,
                    affected: vec![
                        AffectedItem::Position(observation.key.clone()),
                        AffectedItem::Field(observation.field.clone()),
                    ],
                    reason: format!(
                        "observation field {} is not mapped in the page field catalog",
                        observation.field.as_str()
                    ),
                    next_step: "verify the page field mapping before accepting the value"
                        .to_string(),
                    retryable: false,
                },
            ),
            Some(contract)
                if contract.verification.status == "pending"
                    || catalog_pending(catalog, contract.id.as_str()).is_some() =>
            {
                let reason = catalog_pending(catalog, contract.id.as_str())
                    .map(|pending| pending.reason.clone())
                    .unwrap_or_else(|| contract.verification.note.clone());
                push_issue(
                    &mut issues,
                    Issue {
                        code: IssueCode::PendingVerification,
                        affected: vec![
                            AffectedItem::Position(observation.key.clone()),
                            AffectedItem::Field(observation.field.clone()),
                        ],
                        reason,
                        next_step:
                            "verify the field definition against a dated de-identified frontend sample"
                                .to_string(),
                        retryable: false,
                    },
                );
            }
            Some(_) => {}
        }
        if observation.key.kind == EquityKind::Unknown
            || matches!(observation.key.subject, PositionSubject::UnknownProduct(_))
        {
            push_issue(
                &mut issues,
                Issue {
                    code: IssueCode::UnknownProduct,
                    affected: vec![AffectedItem::Position(observation.key.clone())],
                    reason: "source returned an unrecognized product".to_string(),
                    next_step: "keep the safe product identifier and map the product".to_string(),
                    retryable: true,
                },
            );
        }
    }

    let mut conflicts: Vec<ConflictingObservation> = dataset
        .conflicts
        .iter()
        .filter(|conflict| {
            conflict.key.network == target.scope.network && conflict.key.wallet == target.wallet
        })
        .map(|conflict| canonical_conflict(rekey_conflict(conflict, &obligation_kinds)))
        .collect();
    conflicts.extend(detected_conflicts);
    conflicts.sort_by_key(conflict_sort_key);
    conflicts.dedup_by(|a, b| conflict_sort_key(a) == conflict_sort_key(b));
    for conflict in &conflicts {
        push_issue(
            &mut issues,
            Issue {
                code: IssueCode::ConflictingObservation,
                affected: vec![
                    AffectedItem::Position(conflict.key.clone()),
                    AffectedItem::Field(conflict.field.clone()),
                ],
                reason: "two sources disagree for the same key and field; both are preserved"
                    .to_string(),
                next_step: "review the conflicting observations".to_string(),
                retryable: false,
            },
        );
    }

    let conflict_known = conflicts.iter().any(|conflict| {
        [&conflict.first, &conflict.second]
            .iter()
            .any(|observation| {
                observation.key.network == target.scope.network
                    && observation.key.wallet == target.wallet
                    && matches!(
                        observation.value,
                        ObservationValue::Decimal(_)
                            | ObservationValue::Boolean(_)
                            | ObservationValue::Text(_)
                    )
            })
    });

    let usable_facts = known_observations > 0 || decided_sections > 0 || conflict_known;
    let all_sections_proven = decided_sections == PortfolioSection::ALL.len() && !section_conflict;
    let coverage_proven =
        all_sections_proven && accounts_proven && issues.is_empty() && conflicts.is_empty();
    let proven_empty_scope = all_sections_proven
        && accounts_proven
        && issues.is_empty()
        && conflicts.is_empty()
        && attributed_observations.is_empty();

    let completeness = if !usable_facts {
        Completeness::Error
    } else if !coverage_proven {
        Completeness::Partial
    } else {
        Completeness::Complete
    };

    // ---- assemble report -------------------------------------------------
    let report_binding = if binding.wallet() == Some(&target.wallet)
        && binding.revision == target.binding_revision
    {
        binding.clone()
    } else {
        // The frozen target owns query identity; a concurrent binding change
        // must never attribute these results to another wallet.
        Binding::bound(target.binding_revision, target.wallet.clone())
    };

    let mut slot_range = combine_slot_range_with_range(dataset.slot_range, None);
    slot_range = combine_slot_ranges(
        slot_range,
        dataset
            .sections
            .iter()
            .map(|section| section.applied_slot)
            .chain(dataset.observations.iter().map(|obs| obs.slot))
            .chain(dataset.accounts.iter().map(|account| account.slot)),
    );

    let coverage = Coverage {
        sections: dataset.sections.clone(),
        accounts: dataset.accounts.clone(),
        conflicts: conflicts.clone(),
        slot_range,
    };

    let (positions, groups) = if completeness == Completeness::Error {
        (Vec::new(), Vec::new())
    } else {
        build_positions(dataset, &attributed_observations, &issues)
    };

    let report = Report {
        schema_version: FormatVersion::new(JSON_SCHEMA_VERSION),
        command: CommandKind::Query,
        binding: report_binding,
        scope: Some(dataset.target.scope.clone()),
        target: Some(dataset.target.clone()),
        observed_at: dataset.observed_at,
        slot_range,
        scope_version: dataset.target.page_version.clone(),
        status: completeness,
        coverage,
        groups,
        positions,
        issues,
    };

    Reduction {
        report,
        usable_facts,
        proven_empty_scope,
    }
}

fn group_for_key(key: &PositionKey) -> PageGroup {
    if matches!(key.subject, PositionSubject::UnknownProduct(_)) {
        return PageGroup::Supplemental;
    }
    match key.kind {
        EquityKind::Lending => PageGroup::Borrowing,
        EquityKind::Multiply => PageGroup::Multiply,
        EquityKind::Leverage => PageGroup::Leverage,
        EquityKind::Earn => PageGroup::Earn,
        EquityKind::PrivateCredit => PageGroup::PrivateCredit,
        EquityKind::Liquidity => PageGroup::Liquidity,
        EquityKind::Staking => PageGroup::Staking,
        EquityKind::WithdrawTicket => PageGroup::WithdrawTickets,
        EquityKind::Unknown => PageGroup::Supplemental,
    }
}

fn group_label(group: PageGroup) -> &'static str {
    match group {
        PageGroup::Borrowing => "Borrowing",
        PageGroup::Multiply => "Multiply",
        PageGroup::Leverage => "Leverage",
        PageGroup::Earn => "Earn",
        PageGroup::PrivateCredit => "PrivateCredit",
        PageGroup::Liquidity => "Liquidity",
        PageGroup::Staking => "Staking",
        PageGroup::WithdrawTickets => "WithdrawTickets",
        PageGroup::Supplemental => "Supplemental",
    }
}

fn group_for_section(section: PortfolioSection) -> PageGroup {
    match section {
        PortfolioSection::Lending => PageGroup::Borrowing,
        PortfolioSection::Multiply => PageGroup::Multiply,
        PortfolioSection::Leverage => PageGroup::Leverage,
        PortfolioSection::Earn => PageGroup::Earn,
        PortfolioSection::PrivateCredit => PageGroup::PrivateCredit,
        PortfolioSection::Liquidity => PageGroup::Liquidity,
        PortfolioSection::Staking => PageGroup::Staking,
        PortfolioSection::WithdrawTickets => PageGroup::WithdrawTickets,
    }
}

fn sections_for_group(group: PageGroup) -> Vec<PortfolioSection> {
    PortfolioSection::ALL
        .iter()
        .copied()
        .filter(|section| group_for_section(*section) == group)
        .collect()
}

fn obligation_group(group: PageGroup) -> bool {
    matches!(
        group,
        PageGroup::Borrowing | PageGroup::Multiply | PageGroup::Leverage
    )
}

fn breaks_group_count(code: IssueCode) -> bool {
    matches!(
        code,
        IssueCode::MissingSection
            | IssueCode::IndexedFalseUnproven
            | IssueCode::AppliedSlotUnknown
            | IssueCode::SyncLag
            | IssueCode::StreamHeld
            | IssueCode::PaginationInterrupted
            | IssueCode::DecodeFailure
            | IssueCode::OwnerMismatch
            | IssueCode::LayoutUnsupported
            | IssueCode::MissingConverter
            | IssueCode::InterestRegression
            | IssueCode::Overflow
            | IssueCode::MissingUniqueKey
            | IssueCode::UnsupportedNetwork
            | IssueCode::Timeout
            | IssueCode::LimitReached
            | IssueCode::DuplicateCursor
            | IssueCode::SourceRejected
            | IssueCode::SourceFailed
    )
}

fn group_is_complete(group: PageGroup, dataset: &Dataset, issues: &[Issue]) -> bool {
    let sections = sections_for_group(group);
    if sections.is_empty() {
        return false;
    }
    for section in &sections {
        let mut found = false;
        for evidence in dataset
            .sections
            .iter()
            .filter(|evidence| evidence.section == *section)
        {
            found = true;
            if evidence.outcome != SectionOutcome::Responded
                || evidence.indexed == Some(false)
                || evidence.stream_held
                || evidence.applied_slot.is_none()
                || evidence.issue.is_some()
            {
                return false;
            }
        }
        if !found {
            return false;
        }
    }
    for issue in issues {
        if !breaks_group_count(issue.code) {
            continue;
        }
        for affected in &issue.affected {
            match affected {
                AffectedItem::All => return false,
                AffectedItem::Section(section) if sections.contains(section) => return false,
                AffectedItem::Account(_) if obligation_group(group) => return false,
                AffectedItem::Position(key) if group_for_key(key) == group => return false,
                _ => {}
            }
        }
    }
    true
}

fn build_positions(
    dataset: &Dataset,
    observations: &[Observation],
    issues: &[Issue],
) -> (Vec<PositionRecord>, Vec<PositionGroup>) {
    let mut by_key: BTreeMap<PositionKey, Vec<Observation>> = BTreeMap::new();
    for observation in observations {
        by_key
            .entry(observation.key.clone())
            .or_default()
            .push(observation.clone());
    }

    let mut records = Vec::with_capacity(by_key.len());
    for (key, mut observations) in by_key {
        observations.sort_by_key(observation_sort_key);
        let record_issues = issues
            .iter()
            .filter(|issue| issue_applies_to_key(issue, &key, &observations))
            .cloned()
            .collect();
        let record = PositionRecord {
            key: key.clone(),
            group: group_for_key(&key),
            observations,
            issues: record_issues,
        };
        records.push(record);
    }

    let mut by_group: BTreeMap<PageGroup, Vec<PositionRecord>> = BTreeMap::new();
    for record in &records {
        by_group
            .entry(record.group)
            .or_default()
            .push(record.clone());
    }
    let groups = by_group
        .into_iter()
        .map(|(group, records)| {
            let complete = group_is_complete(group, dataset, issues);
            PositionGroup {
                group,
                label: group_label(group).to_string(),
                position_count: complete.then_some(records.len() as u64),
                records,
            }
        })
        .collect();

    (records, groups)
}

fn observation_sort_key(
    observation: &Observation,
) -> (String, String, String, String, String, i64) {
    (
        observation.field.0.clone(),
        observation
            .line
            .as_ref()
            .map(|line| line.direction.as_str().to_string())
            .unwrap_or_default(),
        observation
            .line
            .as_ref()
            .map(|line| line.mint.0.clone())
            .unwrap_or_default(),
        observation
            .line
            .as_ref()
            .and_then(|line| line.reserve.as_ref())
            .map(|reserve| reserve.0.clone())
            .unwrap_or_default(),
        observation.source.locator.clone(),
        observation.observed_at.as_millis(),
    )
}

fn issue_applies_to_key(issue: &Issue, key: &PositionKey, observations: &[Observation]) -> bool {
    issue.affected.iter().any(|item| match item {
        AffectedItem::Position(affected_key) => affected_key == key,
        AffectedItem::Account(account) => match &key.subject {
            PositionSubject::Obligation(locator) => locator.obligation == *account,
            PositionSubject::Vault(locator) => locator.vault == *account,
            PositionSubject::Strategy(locator) => locator.strategy == *account,
            PositionSubject::Stake(locator) => locator.farm == *account,
            PositionSubject::WithdrawTicket(locator) => locator.ticket == *account,
            PositionSubject::UnknownProduct(locator) => locator.product_id == *account,
        },
        AffectedItem::Field(field) => observations
            .iter()
            .any(|observation| observation.field == *field),
        AffectedItem::All | AffectedItem::Section(_) => false,
    })
}
