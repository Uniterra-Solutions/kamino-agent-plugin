//! Crate-internal unit tests for the Host's private wiring helpers.

use super::*;
use uniclaviger_component_wallet_binding::binding_task::BindingTaskSession;

const WALLET_A: &str = "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a";
const WALLET_B: &str = "8qbVKHS3o5A7Lgxowd2qQ4ZCiCaueRW8wxnaxH4DXMH";
const NOW: i64 = 1_700_000_000_000;

fn wallet(text: &str) -> WalletAddress {
    WalletAddress::parse(text).unwrap()
}

fn scope() -> Scope {
    Scope::new("config-unit", Network::MainnetBeta)
}

fn binding_start(request: BindingTaskRequest) -> BindingTaskStart {
    BindingTaskStart {
        scope: scope(),
        request,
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
    let mut session = BindingTaskSession::new();
    let start = session.advance(BindingTaskInput::Start(binding_start(
        BindingTaskRequest::View,
    )));
    assert!(matches!(start, BindingTaskOutcome::BindingReadRequired));
    let read = session.advance(BindingTaskInput::Read(ProcessResult::Completed(Binding {
        revision: Revision::INITIAL,
        state: BindingState::Unbound,
    })));
    match read {
        BindingTaskOutcome::ReportReady(report) => report.report,
        other => panic!("view binding session did not report: {other:?}"),
    }
}

fn proposal_from_bind() -> ConditionalWriteProposal {
    let mut session = BindingTaskSession::new();
    let start = session.advance(BindingTaskInput::Start(binding_start(
        BindingTaskRequest::Bind,
    )));
    assert!(matches!(start, BindingTaskOutcome::AddressInputRequired));
    let input = session.advance(BindingTaskInput::AddressInput(ProcessResult::Completed(
        AddressCandidate::from_input(WALLET_A.to_string()),
    )));
    assert!(matches!(
        input,
        BindingTaskOutcome::AddressValidationRequired(_)
    ));
    let validation = session.advance(BindingTaskInput::Validation(
        ValidateAddressOutcome::Succeeded(wallet(WALLET_A)),
    ));
    assert!(matches!(
        validation,
        BindingTaskOutcome::BindingReadRequired
    ));
    let read = session.advance(BindingTaskInput::Read(ProcessResult::Completed(Binding {
        revision: Revision::INITIAL,
        state: BindingState::Unbound,
    })));
    match read {
        BindingTaskOutcome::StoreRequired(proposal) => proposal,
        other => panic!("unbound bind session did not propose a store: {other:?}"),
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

#[test]
fn binding_outcome_event_maps_every_outcome_class_and_captures_payloads() {
    let confirmation = RebindConfirmation {
        scope: scope(),
        current: wallet(WALLET_A),
        proposed: wallet(WALLET_B),
    };
    let proposal = proposal_from_bind();
    let expected_proposal = proposal.clone();
    let report = report_from_view();
    let expected_report = report.clone();
    let outcomes = [
        (
            BindingTaskOutcome::AddressInputRequired,
            host_binding_flow::Event::AddressInputRequired,
        ),
        (
            BindingTaskOutcome::AddressValidationRequired(AddressCandidate::from_input(
                WALLET_A.to_string(),
            )),
            host_binding_flow::Event::AddressValidationRequired,
        ),
        (
            BindingTaskOutcome::BindingReadRequired,
            host_binding_flow::Event::BindingReadRequired,
        ),
        (
            BindingTaskOutcome::ConfirmationRequired(confirmation.clone()),
            host_binding_flow::Event::ConfirmationRequired,
        ),
        (
            BindingTaskOutcome::StoreRequired(proposal),
            host_binding_flow::Event::StoreRequired,
        ),
        (
            BindingTaskOutcome::BindingRereadRequired,
            host_binding_flow::Event::BindingRereadRequired,
        ),
        (
            BindingTaskOutcome::ReportReady(BindingTaskReport {
                report: report.clone(),
                contract_errors: Vec::new(),
                store_write: None,
            }),
            host_binding_flow::Event::ReportReady,
        ),
    ];

    let mut seen = std::collections::BTreeSet::new();
    for (outcome, expected_event) in outcomes {
        let mut pending = BindingPending::default();
        let event = binding_outcome_event(outcome, &mut pending);
        assert_eq!(event, expected_event);
        assert!(seen.insert(event.name()));
        match expected_event {
            host_binding_flow::Event::AddressValidationRequired => {
                assert_eq!(
                    pending.candidate.as_ref().map(AddressCandidate::raw_input),
                    Some(WALLET_A)
                );
            }
            host_binding_flow::Event::ConfirmationRequired => {
                assert_eq!(pending.confirmation, Some(confirmation.clone()));
            }
            host_binding_flow::Event::StoreRequired => {
                assert_eq!(pending.proposal, Some(expected_proposal.clone()));
            }
            host_binding_flow::Event::ReportReady => {
                assert_eq!(
                    pending.report.as_ref().map(|report| &report.report),
                    Some(&expected_report)
                );
            }
            _ => {
                assert!(pending.candidate.is_none());
                assert!(pending.confirmation.is_none());
                assert!(pending.proposal.is_none());
                assert!(pending.report.is_none());
            }
        }
    }
    assert_eq!(
        seen.len(),
        host_binding_flow::Event::ALL.len(),
        "every declared binding flow event must be reachable from one outcome class"
    );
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
        !seen.contains("BindingReadSettled"),
        "binding read settlement is a host step event, not an outcome event"
    );
}
