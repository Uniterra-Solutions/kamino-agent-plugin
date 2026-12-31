//! Evidence reduction and single emission of the query report.
//!
//! The reduction is a pure function of the frozen target, the collected
//! evidence, the recorded gaps and the reconcile-owned field/group
//! applicability answer. It applies the coverage decision table from the
//! architecture: only a complete, proven-empty scope with zero records may
//! say "no positions"; facts with an unproven necessary item are partial; no
//! usable fact at all is an error.

use std::collections::{BTreeMap, BTreeSet};

use uniclaviger_data::contracts::{
    AttributedDataset, EvidenceOutcome, ExternalEvidence, FieldApplicabilityStatus,
    PageGroupApplicability, PositionFieldApplicability, StopReason,
};
use uniclaviger_data::positions::JSON_SCHEMA_VERSION;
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
pub(crate) fn seal_dataset(binding: &Binding, dataset: &AttributedDataset) -> Report {
    reduce(binding, dataset).report
}

/// Return only the coverage decision for a dataset.
pub(crate) fn assess_dataset(dataset: &AttributedDataset) -> CoverageAssessment {
    let reduction = reduce(&Binding::unbound(Revision::INITIAL), dataset);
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

// I12 pending owner: issue affected/position subject key normalization and
// seal-generated issue normalization remain with the sealing/report owner
// until I12; reconcile owns merge, key normalization and field applicability.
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

struct Reduction {
    report: Report,
    usable_facts: bool,
    proven_empty_scope: bool,
}

fn reduce(binding: &Binding, dataset: &AttributedDataset) -> Reduction {
    let target = &dataset.target;
    // I12 pending owner: incoming issue affected-key/order normalization is
    // still applied here because the issue key normalization stays with the
    // sealing/issue owner until I12; reconcile only rekeys incoming issue
    // positions and answers field/group applicability.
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

    // ---- attributed observations, conflicts and missing values ----------
    for issue in &dataset.foreign_issues {
        push_issue(&mut issues, issue.clone());
    }

    let attributed_observations: Vec<Observation> = dataset.observations.clone();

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
        // Consume the reconcile-owned field catalog applicability answer and
        // project it into the existing query gap classes without re-judging
        // the catalog mapping here.
        let field_status = dataset
            .field_applicability
            .observation_fields
            .iter()
            .find(|fact| fact.key == observation.key && fact.field == observation.field)
            .map(|fact| &fact.status)
            .expect("reconcile answers field applicability for every attributed observation field");
        match field_status {
            FieldApplicabilityStatus::Unmapped => push_issue(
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
            FieldApplicabilityStatus::Pending { reason } => push_issue(
                &mut issues,
                Issue {
                    code: IssueCode::PendingVerification,
                    affected: vec![
                        AffectedItem::Position(observation.key.clone()),
                        AffectedItem::Field(observation.field.clone()),
                    ],
                    reason: reason.clone(),
                    next_step:
                        "verify the field definition against a dated de-identified frontend sample"
                            .to_string(),
                    retryable: false,
                },
            ),
            FieldApplicabilityStatus::Mapped => {}
        }
        let position_fact = dataset
            .field_applicability
            .positions
            .iter()
            .find(|fact| fact.key == observation.key)
            .expect("reconcile answers product applicability for every attributed position key");
        if position_fact.unknown_product {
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

    let conflicts: Vec<ConflictingObservation> = dataset.conflicts.clone();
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
                matches!(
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

/// Evaluate group-count coverage using the reconcile-owned display-group
/// applicability facts (member sections, obligation flag, per-key group and
/// group-breaking issue codes). The coverage/gap decision stays with sealing.
fn group_is_complete(
    group: &PageGroupApplicability,
    dataset: &AttributedDataset,
    issues: &[Issue],
) -> bool {
    if group.sections.is_empty() {
        return false;
    }
    for section in &group.sections {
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
        if !dataset
            .field_applicability
            .group_breaking_issue_codes
            .contains(&issue.code)
        {
            continue;
        }
        for affected in &issue.affected {
            match affected {
                AffectedItem::All => return false,
                AffectedItem::Section(section) if group.sections.contains(section) => return false,
                AffectedItem::Account(_) if group.obligation => return false,
                AffectedItem::Position(key) => {
                    let position_group = dataset
                        .field_applicability
                        .positions
                        .iter()
                        .find(|fact| fact.key == *key)
                        .map(|fact| fact.group)
                        .expect("reconcile answers display-group applicability for every affected position key");
                    if position_group == group.group {
                        return false;
                    }
                }
                _ => {}
            }
        }
    }
    true
}

fn build_positions(
    dataset: &AttributedDataset,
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
    for (key, observations) in by_key {
        let applicability = dataset
            .field_applicability
            .positions
            .iter()
            .find(|fact| fact.key == key)
            .expect("reconcile answers field applicability for every attributed position key");
        let record_issues = issues
            .iter()
            .filter(|issue| issue_applies_to_position(issue, &key, applicability))
            .cloned()
            .collect();
        let record = PositionRecord {
            key: key.clone(),
            group: applicability.group,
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
            let applicability = dataset
                .field_applicability
                .groups
                .iter()
                .find(|fact| fact.group == group)
                .expect("reconcile answers applicability for every display group");
            let complete = group_is_complete(applicability, dataset, issues);
            PositionGroup {
                group,
                label: applicability.label.clone(),
                position_count: complete.then_some(records.len() as u64),
                records,
            }
        })
        .collect();

    (records, groups)
}

/// Project one issue's affected items through the reconcile-owned per-position
/// field/account applicability answer. No field/account mapping rule is
/// re-judged here.
fn issue_applies_to_position(
    issue: &Issue,
    key: &PositionKey,
    applicability: &PositionFieldApplicability,
) -> bool {
    issue.affected.iter().any(|item| match item {
        AffectedItem::Position(affected_key) => affected_key == key,
        AffectedItem::Account(account) => applicability.accounts.contains(account),
        AffectedItem::Field(field) => applicability.fields.contains(field),
        AffectedItem::All | AffectedItem::Section(_) => false,
    })
}
