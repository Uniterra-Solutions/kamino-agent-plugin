//! Component-position tests for the host-facing query task session.
//!
//! These tests own query business rules moved out of the Host: target freeze
//! reports, dispatch ordering, reply correlation/source checks, sealing,
//! cancellation, intruder classification and error report construction.

use kamino_agent_component_positions_query::query::{
    QueryDispatch, QueryPlan, QueryReply, QueryStart, QueryTerminal,
};
use kamino_agent_component_positions_query::query_task::{
    QueryTaskInput, QueryTaskOutcome, QueryTaskSession,
};
use kamino_agent_component_task_contract::contracts::TaskKind;
use kamino_agent_data::contracts::*;
use kamino_agent_data::positions::PAGE_VERSION;
use kamino_agent_data::shapes::*;

const WALLET_A: &str = "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a";
const WALLET_B: &str = "8qbVKHS3o5A7Lgxowd2qQ4ZCiCaueRW8wxnaxH4DXMH";
const NOW: i64 = 1_700_000_000_000;
const PROGRAM: &str = "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD";

fn wallet(text: &str) -> WalletAddress {
    WalletAddress::parse(text).unwrap()
}

fn scope() -> Scope {
    Scope::new("config-default", Network::MainnetBeta)
}

fn plan(required: Vec<FieldId>, period: ObservationPeriod) -> QueryPlan {
    QueryPlan {
        portfolio_sections: PortfolioSection::ALL.to_vec(),
        klend_program_id: AccountId::new(PROGRAM),
        required_metrics_fields: required,
        pricing: PricingBasis {
            currency: Currency::Usd,
            period,
        },
    }
}

fn start_input(binding_result: ProcessResult<Binding>, plan: QueryPlan) -> QueryTaskInput {
    QueryTaskInput::Start {
        start: QueryStart {
            scope: scope(),
            request_id: RequestId("req-query-task".to_string()),
            page_version: PageVersion::new(PAGE_VERSION),
            read_started_at: Timestamp::from_millis(NOW),
            binding_result,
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
) -> kamino_agent_component_positions_query::query_task::QueryTaskReport {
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
fn required_metrics_fields_dispatch_per_key_and_cancel_and_intruders_are_safe() {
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
    // Terminal query enum still names cancelled explicitly for component users.
    assert_eq!(QueryTerminal::Cancelled.report(), None);
}
