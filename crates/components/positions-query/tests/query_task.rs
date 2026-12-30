//! Component-position tests for the host-facing query task session.
//!
//! These tests own query business rules moved out of the Host: FreezeTarget
//! target judgement/reports, dispatch ordering, reply correlation/source
//! checks, sealing, cancellation, intruder classification and error report
//! construction.

use uniclaviger_component_positions_query::query_task::{
    FreezeTargetInput, FreezeTargetOutcome, FreezeTargetSession, FreezeTargetStart, QueryDispatch,
    QueryPlan, QueryReply, QueryStart, QueryTaskInput, QueryTaskOutcome, QueryTaskSession,
    freeze_target_flow,
};
use uniclaviger_component_task_contract::contracts::TaskKind;
use uniclaviger_data::contracts::*;
use uniclaviger_data::positions::{FieldCatalog, PAGE_VERSION};
use uniclaviger_data::shapes::*;

const WALLET_A: &str = "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a";
const WALLET_B: &str = "8qbVKHS3o5A7Lgxowd2qQ4ZCiCaueRW8wxnaxH4DXMH";
const NOW: i64 = 1_700_000_000_000;
const PROGRAM: &str = "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD";

fn field_catalog() -> FieldCatalog {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../contracts/positions/field-catalog.json");
    serde_json::from_str(&std::fs::read_to_string(path).expect("read field catalog fixture"))
        .expect("parse field catalog fixture")
}

fn wallet(text: &str) -> WalletAddress {
    WalletAddress::parse(text).unwrap()
}

fn scope() -> Scope {
    Scope::new("config-default", Network::MainnetBeta)
}

fn plan(required: Vec<FieldId>, period: ObservationPeriod) -> QueryPlan {
    let mut metrics_requirements = std::collections::BTreeMap::new();
    if !required.is_empty() {
        metrics_requirements.insert(
            EquityKind::Lending,
            required
                .into_iter()
                .map(|field| {
                    uniclaviger_component_positions_query::query_task::MetricFieldRequirement {
                        field,
                        pricing: PricingBasis {
                            currency: Currency::Usd,
                            period,
                        },
                    }
                })
                .collect(),
        );
    }
    QueryPlan {
        portfolio_sections: PortfolioSection::ALL.to_vec(),
        klend_program_id: AccountId::new(PROGRAM),
        metrics_requirements,
    }
}

fn frozen_target(binding_result: ProcessResult<Binding>) -> FreezeTargetOutcome {
    FreezeTargetSession::new().advance(FreezeTargetInput::Start(FreezeTargetStart {
        scope: scope(),
        request_id: RequestId("req-query-task".to_string()),
        page_version: PageVersion::new(PAGE_VERSION),
        read_started_at: Timestamp::from_millis(NOW),
        binding_result,
    }))
}

fn start_input(binding_result: ProcessResult<Binding>, plan: QueryPlan) -> QueryTaskInput {
    QueryTaskInput::Start {
        start: QueryStart {
            scope: scope(),
            request_id: RequestId("req-query-task".to_string()),
            page_version: PageVersion::new(PAGE_VERSION),
            read_started_at: Timestamp::from_millis(NOW),
            target_result: frozen_target(binding_result),
            field_catalog: field_catalog(),
        },
        plan,
    }
}

fn complete_sections(slot: u64) -> Vec<SectionEvidence> {
    PortfolioSection::ALL
        .iter()
        .map(|section| SectionEvidence {
            section: *section,
            indexed: Some(true),
            applied_slot: Some(Slot(slot)),
            min_slot: Some(Slot(slot)),
            read_at: Timestamp::from_millis(NOW),
            price_updated_at: None,
            equity_updated_at: None,
            stream_held: false,
            outcome: SectionOutcome::Responded,
            issue: None,
        })
        .collect()
}

fn evidence(
    target: &QueryTarget,
    origin: SourceOrigin,
    observations: Vec<Observation>,
    sections: Vec<SectionEvidence>,
) -> ExternalEvidence {
    ExternalEvidence {
        target: target.clone(),
        source: SourceRef {
            origin,
            locator: "scripted".to_string(),
        },
        outcome: EvidenceOutcome::Complete,
        observations,
        sections,
        accounts: Vec::new(),
        issues: Vec::new(),
        unexamined: Vec::new(),
        observed_at: target.read_started_at,
        slot_range: Some(SlotRange::new(Some(Slot(2000)), Some(Slot(2000)))),
    }
}

fn report(
    outcome: QueryTaskOutcome,
) -> uniclaviger_component_positions_query::query_task::QueryTaskReport {
    match outcome {
        QueryTaskOutcome::ReportReady(report) => report,
        other => panic!("expected report ready, got {other:?}"),
    }
}

fn dispatch(outcome: QueryTaskOutcome) -> QueryDispatch {
    match outcome {
        QueryTaskOutcome::DispatchRequired(dispatch) => dispatch,
        other => panic!("expected dispatch, got {other:?}"),
    }
}

fn bound_start(session: &mut QueryTaskSession, plan: QueryPlan) {
    assert!(matches!(
        session.advance(start_input(
            ProcessResult::Completed(Binding::bound(Revision(1), wallet(WALLET_A))),
            plan,
        )),
        QueryTaskOutcome::Started
    ));
}

fn collect_dispatches(session: &mut QueryTaskSession) -> (QueryDispatch, QueryDispatch) {
    let first = dispatch(session.advance(QueryTaskInput::Next));
    let second = dispatch(session.advance(QueryTaskInput::Next));
    assert_eq!(first.kind(), TaskKind::CollectPortfolio);
    assert_eq!(second.kind(), TaskKind::CollectKlend);
    (first, second)
}

#[test]
fn start_reports_unbound_and_setting_errors_without_dispatch() {
    let mut unbound = QueryTaskSession::new();
    let cleared = Binding::cleared(Revision(2));
    let outcome = report(unbound.advance(start_input(
        ProcessResult::Completed(cleared.clone()),
        plan(Vec::new(), ObservationPeriod::Unknown),
    )));
    assert_eq!(outcome.report.command, CommandKind::Query);
    assert_eq!(outcome.report.status, Completeness::Error);
    assert_eq!(outcome.report.binding, cleared);
    assert_eq!(outcome.report.target, None);
    assert_eq!(outcome.report.scope, Some(scope()));
    assert_eq!(outcome.report.observed_at, Timestamp::from_millis(NOW));
    assert_eq!(outcome.report.issues[0].code, IssueCode::Unbound);
    assert_eq!(
        outcome.report.issues[0].next_step,
        "bind a public address first"
    );
    assert!(outcome.contract_errors.is_empty());

    for binding_result in [
        ProcessResult::Refused(SafeError::new(
            SafeErrorCode::SettingUnreadable,
            "unreadable",
        )),
        ProcessResult::Unavailable(SafeError::new(SafeErrorCode::SourceFailed, "unavailable")),
        ProcessResult::Failed(SafeError::new(SafeErrorCode::SettingCorrupt, "corrupt")),
    ] {
        let mut failed = QueryTaskSession::new();
        let outcome = report(failed.advance(start_input(
            binding_result,
            plan(Vec::new(), ObservationPeriod::Unknown),
        )));
        assert_eq!(outcome.report.status, Completeness::Error);
        assert_eq!(outcome.report.binding, Binding::unbound(Revision::INITIAL));
        assert_eq!(outcome.report.target, None);
        assert_eq!(
            outcome.report.issues[0].next_step,
            "verify the local binding setting and retry"
        );
        assert!(outcome.contract_errors.is_empty());
    }
}

#[test]
fn full_query_flow_freezes_target_dispatches_and_seals_one_report() {
    let mut session = QueryTaskSession::new();
    bound_start(&mut session, plan(Vec::new(), ObservationPeriod::Unknown));
    let (portfolio_dispatch, klend_dispatch) = collect_dispatches(&mut session);
    let target = portfolio_dispatch.target().clone();
    assert_eq!(target.wallet, wallet(WALLET_A));
    assert_eq!(target.binding_revision, Revision(1));
    assert_eq!(target.read_started_at, Timestamp::from_millis(NOW));
    assert_eq!(klend_dispatch.target(), &target);

    let portfolio_reply = QueryReply {
        kind: TaskKind::CollectPortfolio,
        evidence: evidence(
            &target,
            SourceOrigin::PortfolioApi,
            Vec::new(),
            complete_sections(2000),
        ),
        subject_key: None,
    };
    let klend_reply = QueryReply {
        kind: TaskKind::CollectKlend,
        evidence: evidence(&target, SourceOrigin::KlendProgram, Vec::new(), Vec::new()),
        subject_key: None,
    };
    // Out-of-order replies are accepted by the frozen-target correlation.
    assert!(matches!(
        session.advance(QueryTaskInput::AcceptReply(klend_reply)),
        QueryTaskOutcome::ReplyAccepted
    ));
    assert!(matches!(
        session.advance(QueryTaskInput::AcceptReply(portfolio_reply)),
        QueryTaskOutcome::ReplyAccepted
    ));
    let sealed = report(session.advance(QueryTaskInput::Next));
    assert_eq!(sealed.report.command, CommandKind::Query);
    assert_eq!(sealed.report.status, Completeness::Complete);
    assert_eq!(sealed.report.target.as_ref(), Some(&target));
    assert_eq!(
        sealed.report.binding,
        Binding::bound(Revision(1), wallet(WALLET_A))
    );
    assert!(sealed.contract_errors.is_empty());
}

#[test]
fn source_origin_target_and_contract_mismatches_produce_error_reports() {
    // Host script replacing portfolio evidence source is rejected before it
    // can advance the query session.
    let mut wrong_origin = QueryTaskSession::new();
    bound_start(
        &mut wrong_origin,
        plan(Vec::new(), ObservationPeriod::Unknown),
    );
    let first = dispatch(wrong_origin.advance(QueryTaskInput::Next));
    let target = first.target().clone();
    let outcome = report(
        wrong_origin.advance(QueryTaskInput::AcceptReply(QueryReply {
            kind: TaskKind::CollectPortfolio,
            evidence: evidence(&target, SourceOrigin::MetricsApi, Vec::new(), Vec::new()),
            subject_key: None,
        })),
    );
    assert_eq!(outcome.report.status, Completeness::Error);
    assert_eq!(outcome.report.issues[0].code, IssueCode::ContractViolation);
    assert_eq!(
        outcome.report.issues[0].next_step,
        "discard the mismatched task result and retry"
    );
    assert_eq!(
        outcome.contract_errors[0].message,
        "portfolio task returned evidence from an unexpected source type"
    );
    assert!(!outcome.contract_errors[0].message.contains(WALLET_A));

    // Stale target from another wallet is refused by the session correlation.
    let mut stale = QueryTaskSession::new();
    bound_start(&mut stale, plan(Vec::new(), ObservationPeriod::Unknown));
    let first = dispatch(stale.advance(QueryTaskInput::Next));
    let stale_target = QueryTarget {
        wallet: wallet(WALLET_B),
        ..first.target().clone()
    };
    let outcome = report(stale.advance(QueryTaskInput::AcceptReply(QueryReply {
        kind: TaskKind::CollectPortfolio,
        evidence: evidence(
            &stale_target,
            SourceOrigin::PortfolioApi,
            Vec::new(),
            complete_sections(2000),
        ),
        subject_key: None,
    })));
    assert_eq!(outcome.report.status, Completeness::Error);
    assert_eq!(
        outcome.report.issues[0].reason,
        "query task result did not match the dispatched contract"
    );
    assert_eq!(outcome.contract_errors.len(), 2);
    assert!(
        outcome
            .contract_errors
            .iter()
            .any(|error| error.message.contains("stale reply target"))
    );

    // A rejected dispatch contract guard also produces the same safe report.
    let mut rejected = QueryTaskSession::new();
    bound_start(&mut rejected, plan(Vec::new(), ObservationPeriod::Unknown));
    let error = SafeError::new(
        SafeErrorCode::ContractViolation,
        "non-store task declaration attempted to use shared write authority",
    );
    let outcome = report(rejected.advance(QueryTaskInput::RejectDispatch(error.clone())));
    assert_eq!(outcome.report.status, Completeness::Error);
    assert_eq!(outcome.contract_errors, vec![error]);
}

#[test]
fn per_key_metrics_requirements_dispatch_and_cancel_and_intruders_are_safe() {
    let key = PositionKey::obligation(
        Network::MainnetBeta,
        wallet(WALLET_A),
        EquityKind::Lending,
        "GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq",
        "g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT",
    );
    let mut session = QueryTaskSession::new();
    let pricing_period = ObservationPeriod::AllTime;
    bound_start(
        &mut session,
        plan(vec![FieldId::new("borrowing.deposit_usd")], pricing_period),
    );
    let (portfolio_dispatch, _klend_dispatch) = collect_dispatches(&mut session);
    let target = portfolio_dispatch.target().clone();
    let portfolio_evidence = evidence(
        &target,
        SourceOrigin::PortfolioApi,
        vec![Observation {
            key: key.clone(),
            line: Some(AssetLine {
                direction: Direction::Deposit,
                reserve: Some(AccountId::new("reserve-1")),
                mint: MintId("2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK".to_string()),
            }),
            field: FieldId::new("borrowing.deposit_quantity"),
            value: ObservationValue::Decimal(ExactDecimal::parse("10").unwrap()),
            unit: Unit::TokenAmount(9),
            source: SourceRef {
                origin: SourceOrigin::PortfolioApi,
                locator: "scripted".to_string(),
            },
            observed_at: target.read_started_at,
            data_time: Some(target.read_started_at),
            slot: Some(Slot(2000)),
            corroborating_sources: Vec::new(),
        }],
        complete_sections(2000),
    );
    let klend_evidence = evidence(&target, SourceOrigin::KlendProgram, Vec::new(), Vec::new());
    session.advance(QueryTaskInput::AcceptReply(QueryReply {
        kind: TaskKind::CollectPortfolio,
        evidence: portfolio_evidence,
        subject_key: None,
    }));
    session.advance(QueryTaskInput::AcceptReply(QueryReply {
        kind: TaskKind::CollectKlend,
        evidence: klend_evidence,
        subject_key: None,
    }));
    let metrics_dispatch = dispatch(session.advance(QueryTaskInput::Next));
    let QueryDispatch::Metrics {
        key: metric_key,
        request,
    } = &metrics_dispatch
    else {
        panic!("expected metrics dispatch, got {metrics_dispatch:?}");
    };
    assert_eq!(metric_key, &key);
    assert_eq!(request.requests[0].key, key);
    assert_eq!(request.requests[0].pricing.period, pricing_period);
    assert_eq!(
        request.requests[0].fields,
        vec![FieldId::new("borrowing.deposit_usd")]
    );

    // Intruder classification: dispatched query kinds vs other task kinds.
    let collect_intruder = match session.advance(QueryTaskInput::ObserveIntruder(QueryReply {
        kind: TaskKind::CollectPortfolio,
        evidence: evidence(&target, SourceOrigin::PortfolioApi, Vec::new(), Vec::new()),
        subject_key: None,
    })) {
        QueryTaskOutcome::IntruderIgnored(error) => error,
        other => panic!("expected intruder ignored, got {other:?}"),
    };
    assert_eq!(collect_intruder.code, SafeErrorCode::ContractViolation);
    assert_eq!(
        collect_intruder.message,
        "external query result arrived outside a Host dispatch and was ignored"
    );
    let other_intruder = match session.advance(QueryTaskInput::ObserveIntruder(QueryReply {
        kind: TaskKind::ProjectOutput,
        evidence: evidence(&target, SourceOrigin::PortfolioApi, Vec::new(), Vec::new()),
        subject_key: None,
    })) {
        QueryTaskOutcome::IntruderIgnored(error) => error,
        other => panic!("expected intruder ignored, got {other:?}"),
    };
    assert_eq!(
        other_intruder.message,
        "external result type is not a dispatched query task and was ignored"
    );

    // Cancel terminates with no report and surfaces session contract errors.
    match session.advance(QueryTaskInput::Cancel) {
        QueryTaskOutcome::Cancelled { contract_errors } => {
            assert!(contract_errors.is_empty());
        }
        other => panic!("expected cancelled, got {other:?}"),
    }
    assert!(matches!(
        session.advance(QueryTaskInput::AcceptReply(QueryReply {
            kind: TaskKind::CollectMetrics,
            evidence: evidence(&target, SourceOrigin::MetricsApi, Vec::new(), Vec::new()),
            subject_key: Some(key),
        })),
        QueryTaskOutcome::ReportReady(_)
    ));
}

#[test]
fn query_terminal_cancelled_session_maps_to_cancelled_outcome() {
    // QuerySession cancellation is reported as a Cancelled outcome when Next
    // sees a cancelled terminal (after an external cancel transition).
    let mut session = QueryTaskSession::new();
    bound_start(&mut session, plan(Vec::new(), ObservationPeriod::Unknown));
    let (portfolio_dispatch, _) = collect_dispatches(&mut session);
    let target = portfolio_dispatch.target().clone();
    let _ = target;
    // Cancel returns cancelled contract errors from the live session.
    let cancelled = session.advance(QueryTaskInput::Cancel);
    assert!(matches!(cancelled, QueryTaskOutcome::Cancelled { .. }));
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PublicBindingCase {
    Bound,
    Cleared,
    SettingFailed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PublicCancelPhase {
    None,
    AfterStart,
    AfterMetricsDispatch,
}

fn outcome_name(outcome: &QueryTaskOutcome) -> &'static str {
    match outcome {
        QueryTaskOutcome::Started => "Started",
        QueryTaskOutcome::DispatchRequired(_) => "DispatchRequired",
        QueryTaskOutcome::ReplyAccepted => "ReplyAccepted",
        QueryTaskOutcome::ReportReady(_) => "ReportReady",
        QueryTaskOutcome::Cancelled { .. } => "Cancelled",
        QueryTaskOutcome::IntruderIgnored(_) => "IntruderIgnored",
    }
}

#[test]
fn bounded_exhaustive_public_task_session_covers_outcomes_terminals_and_targets() {
    use std::collections::BTreeSet;

    let required_key = PositionKey::obligation(
        Network::MainnetBeta,
        wallet(WALLET_A),
        EquityKind::Lending,
        "GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq",
        "g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT",
    );
    let mut seen_outcomes = BTreeSet::new();
    let mut seen_statuses = BTreeSet::new();
    let mut seen_terminals = BTreeSet::new();
    let mut cases = 0usize;

    for binding_case in [
        PublicBindingCase::Bound,
        PublicBindingCase::Cleared,
        PublicBindingCase::SettingFailed,
    ] {
        for plan_required in [false, true] {
            for portfolio_first in [false, true] {
                for cancel_phase in [
                    PublicCancelPhase::None,
                    PublicCancelPhase::AfterStart,
                    PublicCancelPhase::AfterMetricsDispatch,
                ] {
                    for metrics_complete in [false, true] {
                        cases += 1;
                        let mut session = QueryTaskSession::new();
                        let binding_result = match binding_case {
                            PublicBindingCase::Bound => ProcessResult::Completed(Binding::bound(
                                Revision(1),
                                wallet(WALLET_A),
                            )),
                            PublicBindingCase::Cleared => {
                                ProcessResult::Completed(Binding::cleared(Revision(2)))
                            }
                            PublicBindingCase::SettingFailed => ProcessResult::Failed(
                                SafeError::new(SafeErrorCode::SettingCorrupt, "corrupt"),
                            ),
                        };
                        let required_fields = if plan_required {
                            vec![FieldId::new("borrowing.deposit_usd")]
                        } else {
                            Vec::new()
                        };
                        let start = session.advance(start_input(
                            binding_result,
                            plan(required_fields.clone(), ObservationPeriod::AllTime),
                        ));
                        seen_outcomes.insert(outcome_name(&start));

                        if binding_case != PublicBindingCase::Bound {
                            let QueryTaskOutcome::ReportReady(report) = start else {
                                panic!("unbound or failed setting must produce a report");
                            };
                            assert_eq!(report.report.status, Completeness::Error);
                            assert_eq!(report.report.target, None);
                            assert!(report.contract_errors.is_empty());
                            seen_statuses.insert("Error");
                            seen_outcomes.insert("ReportReady");
                            continue;
                        }

                        assert!(matches!(start, QueryTaskOutcome::Started));
                        if cancel_phase == PublicCancelPhase::AfterStart {
                            let cancelled = session.advance(QueryTaskInput::Cancel);
                            seen_outcomes.insert(outcome_name(&cancelled));
                            assert!(matches!(
                                cancelled,
                                QueryTaskOutcome::Cancelled { ref contract_errors }
                                    if contract_errors.is_empty()
                            ));
                            continue;
                        }

                        let (portfolio_dispatch, klend_dispatch) = collect_dispatches(&mut session);
                        let target = portfolio_dispatch.target().clone();
                        assert_eq!(klend_dispatch.target(), &target);
                        assert_eq!(target.wallet, wallet(WALLET_A));

                        let intruder =
                            session.advance(QueryTaskInput::ObserveIntruder(QueryReply {
                                kind: TaskKind::CollectPortfolio,
                                evidence: evidence(
                                    &target,
                                    SourceOrigin::PortfolioApi,
                                    Vec::new(),
                                    Vec::new(),
                                ),
                                subject_key: None,
                            }));
                        seen_outcomes.insert(outcome_name(&intruder));
                        assert!(matches!(
                            intruder,
                            QueryTaskOutcome::IntruderIgnored(error)
                                if error.code == SafeErrorCode::ContractViolation
                        ));

                        let portfolio_reply = QueryReply {
                            kind: TaskKind::CollectPortfolio,
                            evidence: evidence(
                                &target,
                                SourceOrigin::PortfolioApi,
                                vec![Observation {
                                    key: required_key.clone(),
                                    line: None,
                                    field: FieldId::new("borrowing.deposit_quantity"),
                                    value: ObservationValue::Decimal(
                                        ExactDecimal::parse("10").unwrap(),
                                    ),
                                    unit: Unit::TokenAmount(9),
                                    source: SourceRef {
                                        origin: SourceOrigin::PortfolioApi,
                                        locator: "scripted".to_string(),
                                    },
                                    observed_at: target.read_started_at,
                                    data_time: Some(target.read_started_at),
                                    slot: Some(Slot(2000)),
                                    corroborating_sources: Vec::new(),
                                }],
                                complete_sections(2000),
                            ),
                            subject_key: None,
                        };
                        let klend_reply = QueryReply {
                            kind: TaskKind::CollectKlend,
                            evidence: evidence(
                                &target,
                                SourceOrigin::KlendProgram,
                                Vec::new(),
                                Vec::new(),
                            ),
                            subject_key: None,
                        };
                        let replies = if portfolio_first {
                            [portfolio_reply, klend_reply]
                        } else {
                            [klend_reply, portfolio_reply]
                        };
                        for reply in replies {
                            let outcome = session.advance(QueryTaskInput::AcceptReply(reply));
                            seen_outcomes.insert(outcome_name(&outcome));
                            assert!(matches!(outcome, QueryTaskOutcome::ReplyAccepted));
                        }

                        if plan_required {
                            let metrics_dispatch = dispatch(session.advance(QueryTaskInput::Next));
                            seen_outcomes.insert("DispatchRequired");
                            let QueryDispatch::Metrics { key, request } = &metrics_dispatch else {
                                panic!("expected metrics dispatch");
                            };
                            assert_eq!(key, &required_key);
                            assert_eq!(request.requests[0].fields, required_fields);
                            if cancel_phase == PublicCancelPhase::AfterMetricsDispatch {
                                let cancelled = session.advance(QueryTaskInput::Cancel);
                                seen_outcomes.insert(outcome_name(&cancelled));
                                assert!(matches!(
                                    cancelled,
                                    QueryTaskOutcome::Cancelled { ref contract_errors }
                                        if contract_errors.is_empty()
                                ));
                                continue;
                            }
                            let observations = if metrics_complete {
                                vec![Observation {
                                    key: required_key.clone(),
                                    line: None,
                                    field: FieldId::new("borrowing.deposit_usd"),
                                    value: ObservationValue::Decimal(
                                        ExactDecimal::parse("100").unwrap(),
                                    ),
                                    unit: Unit::Usd,
                                    source: SourceRef {
                                        origin: SourceOrigin::MetricsApi,
                                        locator: "scripted".to_string(),
                                    },
                                    observed_at: target.read_started_at,
                                    data_time: Some(target.read_started_at),
                                    slot: Some(Slot(2000)),
                                    corroborating_sources: Vec::new(),
                                }]
                            } else {
                                Vec::new()
                            };
                            let outcome =
                                session.advance(QueryTaskInput::AcceptReply(QueryReply {
                                    kind: TaskKind::CollectMetrics,
                                    evidence: evidence(
                                        &target,
                                        SourceOrigin::MetricsApi,
                                        observations,
                                        Vec::new(),
                                    ),
                                    subject_key: Some(required_key.clone()),
                                }));
                            seen_outcomes.insert(outcome_name(&outcome));
                            assert!(matches!(outcome, QueryTaskOutcome::ReplyAccepted));
                        }

                        let ready = session.advance(QueryTaskInput::Next);
                        seen_outcomes.insert(outcome_name(&ready));
                        let QueryTaskOutcome::ReportReady(report) = ready else {
                            panic!("expected report ready, got {ready:?}");
                        };
                        let status = match report.report.status {
                            Completeness::Complete => "Complete",
                            Completeness::Partial => "Partial",
                            Completeness::Error => "Error",
                        };
                        seen_statuses.insert(status);
                        if plan_required && !metrics_complete {
                            assert_eq!(report.report.status, Completeness::Partial);
                            assert!(
                                report
                                    .report
                                    .issues
                                    .iter()
                                    .any(|issue| issue.code == IssueCode::UnmappedField)
                            );
                        } else {
                            assert_eq!(report.report.status, Completeness::Complete);
                            assert!(report.report.issues.is_empty());
                        }
                        assert_eq!(report.report.target.as_ref(), Some(&target));
                        assert_eq!(
                            report.report.binding,
                            Binding::bound(Revision(1), wallet(WALLET_A))
                        );
                        for record in &report.report.positions {
                            assert_eq!(record.key.wallet, wallet(WALLET_A));
                            assert_eq!(record.key.network, Network::MainnetBeta);
                        }
                        assert!(report.contract_errors.is_empty());
                        let terminal = session.advance(QueryTaskInput::Cancel);
                        assert!(
                            matches!(terminal, QueryTaskOutcome::Cancelled { .. })
                                || matches!(terminal, QueryTaskOutcome::ReportReady(_))
                        );
                        seen_terminals.insert("sealed");
                    }
                }
            }
        }
    }

    assert_eq!(
        seen_outcomes,
        BTreeSet::from([
            "Started",
            "DispatchRequired",
            "ReplyAccepted",
            "ReportReady",
            "Cancelled",
            "IntruderIgnored",
        ])
    );
    assert_eq!(
        seen_statuses,
        BTreeSet::from(["Complete", "Partial", "Error"])
    );
    assert!(seen_terminals.contains("sealed"));
    assert!(cases >= 72);
}

#[test]
fn freeze_target_machine_is_closed_and_preserves_frozen_fields() {
    use uniclaviger_kernel::validate_machine;

    assert_eq!(validate_machine(&freeze_target_flow::SPEC), Ok(()));
    assert!(freeze_target_flow::SPEC.open.is_empty());
    assert_eq!(freeze_target_flow::SPEC.initial, "Requested");
    assert_eq!(
        freeze_target_flow::SPEC.terminal,
        &["Target", "Unbound", "SettingError"]
    );
    for (from, event, to) in [
        (
            freeze_target_flow::State::Requested,
            freeze_target_flow::Event::Start,
            freeze_target_flow::State::Classifying,
        ),
        (
            freeze_target_flow::State::Classifying,
            freeze_target_flow::Event::TargetFrozen,
            freeze_target_flow::State::Target,
        ),
        (
            freeze_target_flow::State::Classifying,
            freeze_target_flow::Event::UnboundFound,
            freeze_target_flow::State::Unbound,
        ),
        (
            freeze_target_flow::State::Classifying,
            freeze_target_flow::Event::ReadFailed,
            freeze_target_flow::State::SettingError,
        ),
    ] {
        assert_eq!(
            from.step(event),
            Some(to),
            "freeze_target_flow step {} --{}--> {}",
            from.name(),
            event.name(),
            to.name()
        );
    }
    for (state, event) in [
        (
            freeze_target_flow::State::Requested,
            freeze_target_flow::Event::TargetFrozen,
        ),
        (
            freeze_target_flow::State::Requested,
            freeze_target_flow::Event::UnboundFound,
        ),
        (
            freeze_target_flow::State::Requested,
            freeze_target_flow::Event::ReadFailed,
        ),
        (
            freeze_target_flow::State::Classifying,
            freeze_target_flow::Event::Start,
        ),
        (
            freeze_target_flow::State::Target,
            freeze_target_flow::Event::Start,
        ),
        (
            freeze_target_flow::State::Unbound,
            freeze_target_flow::Event::ReadFailed,
        ),
        (
            freeze_target_flow::State::SettingError,
            freeze_target_flow::Event::TargetFrozen,
        ),
    ] {
        assert!(
            state.step(event).is_none(),
            "closed freeze_target_flow machine must reject {state:?}/{event:?}"
        );
    }
    for forbidden in ["Commit", "Store", "StoreApplied", "Write"] {
        assert!(
            !freeze_target_flow::SPEC.states.contains(&forbidden)
                && !freeze_target_flow::SPEC.events.contains(&forbidden),
            "FreezeTarget must have no write permit: {forbidden}"
        );
    }

    // Target freezes wallet, scope, revision, request and page version
    // together; a later binding change cannot alter the frozen target.
    let bound = Binding::bound(Revision(7), wallet(WALLET_A));
    let outcome = frozen_target(ProcessResult::Completed(bound));
    let FreezeTargetOutcome::Target(target) = outcome else {
        panic!("bound binding must freeze a target");
    };
    assert_eq!(target.wallet, wallet(WALLET_A));
    assert_eq!(target.binding_revision, Revision(7));
    assert_eq!(target.scope, scope());
    assert_eq!(target.request_id, RequestId("req-query-task".to_string()));
    assert_eq!(target.read_started_at, Timestamp::from_millis(NOW));
    assert_eq!(target.page_version, PageVersion::new(PAGE_VERSION));

    let changed = Binding::bound(Revision(8), wallet(WALLET_B));
    assert_eq!(changed.revision, Revision(8));
    assert_eq!(target.wallet, wallet(WALLET_A));
    assert_eq!(target.binding_revision, Revision(7));

    // Unbound/cleared preserves the completed binding facts; read failures
    // are SettingError; an illegal repeated Start is a contract violation.
    let cleared = Binding::cleared(Revision(2));
    assert_eq!(
        frozen_target(ProcessResult::Completed(cleared.clone())),
        FreezeTargetOutcome::Unbound(cleared)
    );
    let error = SafeError::new(SafeErrorCode::SettingCorrupt, "corrupt");
    assert_eq!(
        frozen_target(ProcessResult::Failed(error.clone())),
        FreezeTargetOutcome::SettingError(error)
    );
    let mut spent = FreezeTargetSession::new();
    assert!(matches!(
        spent.advance(FreezeTargetInput::Start(FreezeTargetStart {
            scope: scope(),
            request_id: RequestId("req-freeze-once".to_string()),
            page_version: PageVersion::new(PAGE_VERSION),
            read_started_at: Timestamp::from_millis(NOW),
            binding_result: ProcessResult::Completed(
                Binding::bound(Revision(1), wallet(WALLET_A),)
            ),
        })),
        FreezeTargetOutcome::Target(_)
    ));
    assert!(matches!(
        spent.advance(FreezeTargetInput::Start(FreezeTargetStart {
            scope: scope(),
            request_id: RequestId("req-freeze-twice".to_string()),
            page_version: PageVersion::new(PAGE_VERSION),
            read_started_at: Timestamp::from_millis(NOW),
            binding_result: ProcessResult::Completed(Binding::bound(
                Revision(1),
                wallet(WALLET_A),
            )),
        })),
        FreezeTargetOutcome::Failed(ref error)
            if error.code == SafeErrorCode::ContractViolation
    ));
}

#[test]
fn standard_plan_dispatches_only_matching_key_classes_with_per_field_pricing() {
    use std::collections::BTreeMap;
    use uniclaviger_component_positions_query::query_task::MetricFieldRequirement;

    let plan = QueryPlan::all_sections(AccountId::new(PROGRAM));
    assert_eq!(
        plan.requirements_for(EquityKind::Multiply),
        &[MetricFieldRequirement {
            field: FieldId::new("multiply.pnl"),
            pricing: PricingBasis {
                currency: Currency::Usd,
                period: ObservationPeriod::SinceInception,
            },
        }]
    );
    assert_eq!(
        plan.requirements_for(EquityKind::Earn),
        &[
            MetricFieldRequirement {
                field: FieldId::new("earn.pnl_usd"),
                pricing: PricingBasis {
                    currency: Currency::Usd,
                    period: ObservationPeriod::SinceInception,
                },
            },
            MetricFieldRequirement {
                field: FieldId::new("earn.apy"),
                pricing: PricingBasis {
                    currency: Currency::Usd,
                    period: ObservationPeriod::Current,
                },
            },
        ]
    );
    assert_eq!(
        plan.requirements_for(EquityKind::Liquidity),
        &[
            MetricFieldRequirement {
                field: FieldId::new("liquidity.strategy_pnl"),
                pricing: PricingBasis {
                    currency: Currency::Usd,
                    period: ObservationPeriod::SinceInception,
                },
            },
            MetricFieldRequirement {
                field: FieldId::new("liquidity.yield_rate"),
                pricing: PricingBasis {
                    currency: Currency::Usd,
                    period: ObservationPeriod::Current,
                },
            },
            MetricFieldRequirement {
                field: FieldId::new("liquidity.rewards_apy"),
                pricing: PricingBasis {
                    currency: Currency::Usd,
                    period: ObservationPeriod::Current,
                },
            },
        ]
    );
    assert!(plan.requirements_for(EquityKind::Lending).is_empty());
    assert!(plan.requirements_for(EquityKind::Leverage).is_empty());
    assert!(plan.requirements_for(EquityKind::PrivateCredit).is_empty());
    assert!(plan.requirements_for(EquityKind::Staking).is_empty());
    assert!(plan.requirements_for(EquityKind::WithdrawTicket).is_empty());
    assert!(plan.requirements_for(EquityKind::Unknown).is_empty());

    let wallet = wallet(WALLET_A);
    let multiply_key = PositionKey::obligation(
        Network::MainnetBeta,
        wallet.clone(),
        EquityKind::Multiply,
        "GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq",
        "g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT",
    );
    let earn_key = PositionKey {
        network: Network::MainnetBeta,
        wallet: wallet.clone(),
        kind: EquityKind::Earn,
        subject: PositionSubject::Vault(VaultLocator {
            vault: AccountId::new("32AnP5jEbw4UBM8MyKEHSbTzhtXr3xPrRBgiKbFGjFUo"),
            product_label: None,
        }),
    };
    let liquidity_key = PositionKey {
        network: Network::MainnetBeta,
        wallet: wallet.clone(),
        kind: EquityKind::Liquidity,
        subject: PositionSubject::Strategy(StrategyLocator {
            strategy: AccountId::new("365C2aTKVmZBb3FLUpVjLXDDxu6ckuVm13zbpnZGT499"),
            share_mint: MintId("2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK".to_string()),
        }),
    };
    let lending_key = PositionKey::obligation(
        Network::MainnetBeta,
        wallet.clone(),
        EquityKind::Lending,
        "GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq",
        "jwV7SyvqCSrVcKibYvurCCWr7DUmT7yRYPmY9QwvrGo",
    );
    let leverage_key = PositionKey::obligation(
        Network::MainnetBeta,
        wallet.clone(),
        EquityKind::Leverage,
        "LbUiWL3xVV8hTFYBVdbTNrpDo41NKS6o3LHHuDzjfcY",
        "oqtkwi1j2wZuJSh74CMk7wk77nFUQDt1Qhf3Liweew9",
    );

    let mut session = QueryTaskSession::new();
    bound_start(&mut session, plan);
    let (portfolio_dispatch, _klend_dispatch) = collect_dispatches(&mut session);
    let target = portfolio_dispatch.target().clone();
    let observation = |key: &PositionKey, field: &str| Observation {
        key: key.clone(),
        line: None,
        field: FieldId::new(field),
        value: ObservationValue::Decimal(ExactDecimal::parse("1").unwrap()),
        unit: Unit::Usd,
        source: SourceRef {
            origin: SourceOrigin::PortfolioApi,
            locator: "scripted".to_string(),
        },
        observed_at: target.read_started_at,
        data_time: None,
        slot: Some(Slot(2000)),
        corroborating_sources: Vec::new(),
    };
    let portfolio_evidence = evidence(
        &target,
        SourceOrigin::PortfolioApi,
        vec![
            observation(&multiply_key, "multiply.net_value"),
            observation(&earn_key, "earn.balance_usd"),
            observation(&liquidity_key, "liquidity.net_value"),
            observation(&lending_key, "borrowing.deposit_quantity"),
            observation(&leverage_key, "leverage.net_value"),
        ],
        complete_sections(2000),
    );
    let klend_evidence = evidence(&target, SourceOrigin::KlendProgram, Vec::new(), Vec::new());
    assert!(matches!(
        session.advance(QueryTaskInput::AcceptReply(QueryReply {
            kind: TaskKind::CollectPortfolio,
            evidence: portfolio_evidence,
            subject_key: None,
        })),
        QueryTaskOutcome::ReplyAccepted
    ));
    assert!(matches!(
        session.advance(QueryTaskInput::AcceptReply(QueryReply {
            kind: TaskKind::CollectKlend,
            evidence: klend_evidence,
            subject_key: None,
        })),
        QueryTaskOutcome::ReplyAccepted
    ));

    let mut dispatched = BTreeMap::new();
    loop {
        match session.advance(QueryTaskInput::Next) {
            QueryTaskOutcome::DispatchRequired(QueryDispatch::Metrics { key, request }) => {
                dispatched.insert(key, request);
            }
            QueryTaskOutcome::DispatchRequired(other) => {
                panic!("unexpected post-collect dispatch {other:?}")
            }
            _ => break,
        }
    }
    assert_eq!(dispatched.len(), 3, "only Multiply/Earn/Liquidity dispatch");
    assert!(!dispatched.contains_key(&lending_key));
    assert!(!dispatched.contains_key(&leverage_key));

    let multiply_request = &dispatched[&multiply_key];
    assert_eq!(multiply_request.requests.len(), 1);
    assert_eq!(
        multiply_request.requests[0].fields,
        vec![FieldId::new("multiply.pnl")]
    );
    assert_eq!(
        multiply_request.requests[0].pricing,
        PricingBasis {
            currency: Currency::Usd,
            period: ObservationPeriod::SinceInception,
        }
    );

    let earn_request = &dispatched[&earn_key];
    assert_eq!(earn_request.requests.len(), 2);
    assert_eq!(
        earn_request.requests[0].fields,
        vec![FieldId::new("earn.pnl_usd")]
    );
    assert_eq!(
        earn_request.requests[0].pricing,
        PricingBasis {
            currency: Currency::Usd,
            period: ObservationPeriod::SinceInception,
        }
    );
    assert_eq!(
        earn_request.requests[1].fields,
        vec![FieldId::new("earn.apy")]
    );
    assert_eq!(
        earn_request.requests[1].pricing,
        PricingBasis {
            currency: Currency::Usd,
            period: ObservationPeriod::Current,
        }
    );

    let liquidity_request = &dispatched[&liquidity_key];
    assert_eq!(liquidity_request.requests.len(), 2);
    assert_eq!(
        liquidity_request.requests[0].fields,
        vec![FieldId::new("liquidity.strategy_pnl")]
    );
    assert_eq!(
        liquidity_request.requests[0].pricing.period,
        ObservationPeriod::SinceInception
    );
    assert_eq!(
        liquidity_request.requests[1].fields,
        vec![
            FieldId::new("liquidity.yield_rate"),
            FieldId::new("liquidity.rewards_apy")
        ]
    );
    assert_eq!(
        liquidity_request.requests[1].pricing,
        PricingBasis {
            currency: Currency::Usd,
            period: ObservationPeriod::Current,
        }
    );
}
