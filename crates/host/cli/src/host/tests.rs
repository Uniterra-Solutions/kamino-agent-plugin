//! Crate-internal unit tests for the Host's private wiring helpers.

use super::*;
use uniclaviger_component_wallet_binding::binding_task::{
    BindingTaskSession, UnbindBindingInput, UnbindBindingOutcome, UnbindBindingSession,
    UnbindBindingStart, ViewBindingInput, ViewBindingOutcome, ViewBindingSession, ViewBindingStart,
};
use uniclaviger_data::positions::PAGE_VERSION;

const WALLET_A: &str = "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a";
const WALLET_B: &str = "8qbVKHS3o5A7Lgxowd2qQ4ZCiCaueRW8wxnaxH4DXMH";
const NOW: i64 = 1_700_000_000_000;

fn wallet(text: &str) -> WalletAddress {
    WalletAddress::parse(text).unwrap()
}

fn scope() -> Scope {
    Scope::new("config-unit", Network::MainnetBeta)
}

fn binding_start() -> BindingTaskStart {
    BindingTaskStart {
        scope: scope(),
        observed_at: Timestamp::from_millis(NOW),
        page_version: PageVersion::new(PAGE_VERSION),
    }
}

fn target(query_scope: Scope, query_wallet: WalletAddress) -> QueryTarget {
    QueryTarget {
        request_id: RequestId("req-unit".to_string()),
        scope: query_scope,
        wallet: query_wallet,
        binding_revision: Revision(1),
        read_started_at: Timestamp::from_millis(NOW),
        page_version: PageVersion::new(PAGE_VERSION),
    }
}

fn report_from_view() -> Report {
    let mut session = ViewBindingSession::new();
    let start = session.advance(ViewBindingInput::Start(ViewBindingStart {
        scope: scope(),
        observed_at: Timestamp::from_millis(NOW),
        page_version: PageVersion::new(PAGE_VERSION),
    }));
    assert!(matches!(start, ViewBindingOutcome::ReadRequired));
    let read = session.advance(ViewBindingInput::Read(ProcessResult::Completed(Binding {
        revision: Revision::INITIAL,
        state: BindingState::Unbound,
    })));
    match read {
        ViewBindingOutcome::Unbound(report) => report.report,
        other => panic!("view binding session did not report: {other:?}"),
    }
}

#[test]
fn route_command_maps_every_declared_command_exhaustively() {
    let cases = [
        (HostCommand::Bind, host_command_flow::State::BindRoute),
        (HostCommand::View, host_command_flow::State::ViewRoute),
        (HostCommand::Unbind, host_command_flow::State::UnbindRoute),
        (HostCommand::Query, host_command_flow::State::QueryRoute),
    ];
    let mut reached = std::collections::BTreeSet::new();
    for (command, expected) in cases {
        let route = route_command(command);
        assert_eq!(route, expected);
        assert!(reached.insert(route.name()));
    }
    assert_eq!(
        reached.len(),
        host_command_flow::State::ALL
            .iter()
            .filter(|state| state.name() != "Received")
            .count(),
        "every non-initial command route must be reached exactly once"
    );
}

fn outcome_class(outcome: &BindingTaskOutcome) -> &'static str {
    match outcome {
        BindingTaskOutcome::AddressInputRequired => "AddressInputRequired",
        BindingTaskOutcome::AddressValidationRequired(_) => "AddressValidationRequired",
        BindingTaskOutcome::BindingReadRequired => "BindingReadRequired",
        BindingTaskOutcome::ConfirmationRequired(_) => "ConfirmationRequired",
        BindingTaskOutcome::StoreRequired(_) => "StoreRequired",
        BindingTaskOutcome::BindingRereadRequired => "BindingRereadRequired",
        BindingTaskOutcome::ReportReady(_) => "ReportReady",
    }
}

fn advance_bind_to_read(proposed: &str) -> BindingTaskSession {
    let mut session = BindingTaskSession::new();
    assert!(matches!(
        session.advance(BindingTaskInput::Start(binding_start())),
        BindingTaskOutcome::AddressInputRequired
    ));
    assert!(matches!(
        session.advance(BindingTaskInput::AddressInput(ProcessResult::Completed(
            AddressCandidate::from_input(proposed.to_string())
        ))),
        BindingTaskOutcome::AddressValidationRequired(_)
    ));
    assert!(matches!(
        session.advance(BindingTaskInput::Validation(
            ValidateAddressOutcome::Succeeded(wallet(proposed))
        )),
        BindingTaskOutcome::BindingReadRequired
    ));
    session
}

#[test]
fn binding_task_session_covers_direct_outcome_classes() {
    let mut seen = std::collections::BTreeSet::new();

    let mut started = BindingTaskSession::new();
    seen.insert(outcome_class(
        &started.advance(BindingTaskInput::Start(binding_start())),
    ));

    let mut input = BindingTaskSession::new();
    input.advance(BindingTaskInput::Start(binding_start()));
    seen.insert(outcome_class(&input.advance(
        BindingTaskInput::AddressInput(ProcessResult::Completed(AddressCandidate::from_input(
            WALLET_A.to_string(),
        ))),
    )));

    let mut confirming = advance_bind_to_read(WALLET_B);
    seen.insert("BindingReadRequired");
    seen.insert(outcome_class(&confirming.advance(BindingTaskInput::Read(
        ProcessResult::Completed(Binding {
            revision: Revision(1),
            state: BindingState::Bound(wallet(WALLET_A)),
        }),
    ))));

    let mut unbound = advance_bind_to_read(WALLET_A);
    let written = match unbound.advance(BindingTaskInput::Read(ProcessResult::Completed(Binding {
        revision: Revision::INITIAL,
        state: BindingState::Unbound,
    }))) {
        BindingTaskOutcome::StoreRequired(written) => written,
        other => panic!("unbound bind must report StoreRequired, got {other:?}"),
    };
    assert_eq!(written.scope, scope());
    assert_eq!(written.expected_revision, Revision::INITIAL);
    assert!(format!("{:?}", written.change).starts_with("Set("));
    seen.insert("StoreRequired");

    let mut report = BindingTaskSession::new();
    report.advance(BindingTaskInput::Start(binding_start()));
    seen.insert(outcome_class(&report.advance(
        BindingTaskInput::AddressInput(ProcessResult::Refused(SafeError::new(
            SafeErrorCode::InvalidInput,
            "no public address was provided",
        ))),
    )));

    assert_eq!(
        seen.len(),
        6,
        "all six directly reachable binding outcome classes must appear: {seen:?}"
    );

    // Unbind is its own closed session: read blocked/unbound/clear proposal,
    // store conflict reread and all four typed terminals are exercised.
    let unbind_start = || {
        UnbindBindingInput::Start(UnbindBindingStart {
            scope: scope(),
            observed_at: Timestamp::from_millis(NOW),
            page_version: PageVersion::new(PAGE_VERSION),
        })
    };
    let mut unbind = UnbindBindingSession::new();
    assert!(matches!(
        unbind.advance(unbind_start()),
        UnbindBindingOutcome::ReadRequired
    ));
    assert!(matches!(
        unbind.advance(UnbindBindingInput::Read(ProcessResult::Completed(
            Binding {
                revision: Revision::INITIAL,
                state: BindingState::Unbound,
            },
        ))),
        UnbindBindingOutcome::Unbound(_)
    ));
    let mut unbind_clear = UnbindBindingSession::new();
    unbind_clear.advance(unbind_start());
    assert!(matches!(
        unbind_clear.advance(UnbindBindingInput::Read(ProcessResult::Completed(
            Binding {
                revision: Revision(1),
                state: BindingState::Bound(wallet(WALLET_A)),
            },
        ))),
        UnbindBindingOutcome::StoreRequired(_)
    ));
    let mut unbind_failed = UnbindBindingSession::new();
    unbind_failed.advance(unbind_start());
    assert!(matches!(
        unbind_failed.advance(UnbindBindingInput::Read(ProcessResult::Failed(
            SafeError::new(SafeErrorCode::SettingUnreadable, "unreadable"),
        ))),
        UnbindBindingOutcome::WriteFailed(_)
    ));
}

#[test]
fn query_outcome_event_maps_every_outcome_class_and_records_contract_errors() {
    let report = report_from_view();
    let query_target = target(scope(), wallet(WALLET_A));
    let key = PositionKey::obligation(
        Network::MainnetBeta,
        wallet(WALLET_A),
        EquityKind::Lending,
        "market-unit",
        "obligation-unit",
    );
    let dispatches = [
        QueryDispatch::Portfolio(PortfolioReadRequest {
            target: query_target.clone(),
            sections: vec![PortfolioSection::Lending],
        }),
        QueryDispatch::Klend(KlendReadRequest {
            target: query_target.clone(),
            program_id: AccountId::new(KLEND_PROGRAM_ID),
        }),
        QueryDispatch::Metrics {
            key: key.clone(),
            request: MetricsReadRequest {
                target: query_target.clone(),
                requests: vec![FieldRequest {
                    target: query_target.clone(),
                    key,
                    fields: vec![FieldId::new("borrowing.deposit_usd")],
                    pricing: PricingBasis {
                        currency: Currency::Usd,
                        period: ObservationPeriod::Unknown,
                    },
                }],
            },
        },
    ];

    let mut run = HostRun::new(Timestamp::from_millis(NOW));
    let mut outcomes = vec![
        (
            QueryTaskOutcome::Started,
            host_query_flow::Event::TargetFrozen,
        ),
        (
            QueryTaskOutcome::ReplyAccepted,
            host_query_flow::Event::ReplyAccepted,
        ),
        (
            QueryTaskOutcome::ReportReady(QueryTaskReport {
                report: report.clone(),
                contract_errors: Vec::new(),
            }),
            host_query_flow::Event::ReportReady,
        ),
        (
            QueryTaskOutcome::Cancelled {
                contract_errors: vec![SafeError::new(
                    SafeErrorCode::ContractViolation,
                    "unit cancel contract error",
                )],
            },
            host_query_flow::Event::Cancelled,
        ),
        (
            QueryTaskOutcome::IntruderIgnored(SafeError::new(
                SafeErrorCode::ContractViolation,
                "unit intruder contract error",
            )),
            host_query_flow::Event::IntruderIgnored,
        ),
    ];
    for dispatch in dispatches {
        outcomes.push((
            QueryTaskOutcome::DispatchRequired(dispatch),
            host_query_flow::Event::DispatchRequired,
        ));
    }

    let mut seen = std::collections::BTreeSet::new();
    let mut dispatched = 0usize;
    for (outcome, expected_event) in outcomes {
        let mut pending = QueryPending {
            binding_result: None,
            dispatch: None,
            report: None,
        };
        let event = query_outcome_event(outcome, &mut pending, &mut run);
        assert_eq!(event, expected_event);
        seen.insert(event.name());
        match expected_event {
            host_query_flow::Event::DispatchRequired => {
                assert!(pending.dispatch.is_some());
                dispatched += 1;
            }
            host_query_flow::Event::ReportReady => {
                assert_eq!(
                    pending.report.as_ref().map(|report| &report.report),
                    Some(&report)
                );
            }
            _ => {
                assert!(pending.dispatch.is_none());
                assert!(pending.report.is_none());
            }
        }
    }
    assert_eq!(dispatched, 3, "all three dispatch kinds must be mapped");
    assert_eq!(
        run.contract_errors.len(),
        2,
        "cancelled and ignored-intruder contract errors must be recorded"
    );
    assert_eq!(
        seen.len(),
        host_query_flow::Event::ALL.len() - 1,
        "every outcome-derived query event must be reachable"
    );
    assert!(
        !seen.contains("WalletResolved"),
        "wallet resolution is a host step event, not an outcome event"
    );
}
