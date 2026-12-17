//! Component-position tests for the host-facing binding task session.
//!
//! These tests own the binding business rules moved out of the Host:
//! proposal/revision checks, confirmation answers, store outcome reporting
//! (applied/conflict/not submitted/uncertain), error issue mapping and report
//! construction. The Host tests only script the outcome classes below.

use kamino_agent_component_task_contract::results::issue_from_safe_error;
use kamino_agent_component_wallet_binding::binding_task::{
    BindingTaskInput, BindingTaskOutcome, BindingTaskRequest, BindingTaskSession, BindingTaskStart,
};
use kamino_agent_data::contracts::*;
use kamino_agent_data::positions::{JSON_SCHEMA_VERSION, PAGE_VERSION};
use kamino_agent_data::shapes::*;

const WALLET_A: &str = "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a";
const WALLET_B: &str = "8qbVKHS3o5A7Lgxowd2qQ4ZCiCaueRW8wxnaxH4DXMH";
const WALLET_C: &str = "CktdckSe6NPFRwUFEwx8GqKSsQnai7KhMdSeLKexrfz";
const NOW: i64 = 1_700_000_000_000;

fn wallet(text: &str) -> WalletAddress {
    WalletAddress::parse(text).unwrap()
}

fn scope() -> Scope {
    Scope::new("config-default", Network::MainnetBeta)
}

fn start(request: BindingTaskRequest) -> BindingTaskInput {
    BindingTaskInput::Start(BindingTaskStart {
        scope: scope(),
        request,
        observed_at: Timestamp::from_millis(NOW),
        page_version: PageVersion::new(PAGE_VERSION),
    })
}

fn candidate(raw: &str) -> ProcessResult<AddressCandidate> {
    ProcessResult::Completed(AddressCandidate::from_input(raw.to_string()))
}

fn report(
    outcome: BindingTaskOutcome,
) -> kamino_agent_component_wallet_binding::binding_task::BindingTaskReport {
    match outcome {
        BindingTaskOutcome::ReportReady(report) => report,
        other => panic!("expected report ready, got {other:?}"),
    }
}

fn proposal(outcome: BindingTaskOutcome) -> ConditionalWriteProposal {
    match outcome {
        BindingTaskOutcome::StoreRequired(proposal) => proposal,
        other => panic!("expected store required, got {other:?}"),
    }
}

fn confirmation(outcome: BindingTaskOutcome) -> RebindConfirmation {
    match outcome {
        BindingTaskOutcome::ConfirmationRequired(confirmation) => confirmation,
        other => panic!("expected confirmation required, got {other:?}"),
    }
}

#[test]
fn bind_view_unbind_proposals_and_reports_preserve_rules() {
    // Initial bind from unbound: validate -> read -> conditional set proposal
    // -> applied revision report.
    let mut session = BindingTaskSession::new();
    assert!(matches!(
        session.advance(start(BindingTaskRequest::Bind)),
        BindingTaskOutcome::AddressInputRequired
    ));
    let validated = match session.advance(BindingTaskInput::AddressInput(candidate(WALLET_A))) {
        BindingTaskOutcome::AddressValidationRequired(candidate) => candidate,
        other => panic!("expected validation, got {other:?}"),
    };
    assert_eq!(format!("{validated:?}"), "AddressCandidate(<redacted>)");
    assert!(matches!(
        session.advance(BindingTaskInput::Validation(ProcessResult::Completed(
            wallet(WALLET_A)
        ))),
        BindingTaskOutcome::BindingReadRequired
    ));
    let set_proposal = proposal(
        session.advance(BindingTaskInput::Read(ProcessResult::Completed(
            Binding::unbound(Revision::INITIAL),
        ))),
    );
    assert_eq!(
        set_proposal,
        ConditionalWriteProposal {
            scope: scope(),
            expected_revision: Revision::INITIAL,
            change: BindingChange::Set(wallet(WALLET_A)),
        }
    );
    let applied = report(
        session.advance(BindingTaskInput::Store(StoreWriteResult::Applied(
            Revision(1),
        ))),
    );
    assert_eq!(applied.report.command, CommandKind::Bind);
    assert_eq!(applied.report.status, Completeness::Complete);
    assert_eq!(
        applied.report.binding,
        Binding::bound(Revision(1), wallet(WALLET_A))
    );
    assert_eq!(applied.report.scope, Some(scope()));
    assert_eq!(applied.report.observed_at, Timestamp::from_millis(NOW));
    assert_eq!(
        applied.report.schema_version,
        FormatVersion::new(JSON_SCHEMA_VERSION)
    );
    assert_eq!(applied.report.scope_version, PageVersion::new(PAGE_VERSION));
    assert_eq!(applied.report.issues, Vec::new());
    assert_eq!(
        applied.store_write,
        Some(StoreWriteResult::Applied(Revision(1)))
    );

    // View returns current binding or setting error; never writes.
    let mut view = BindingTaskSession::new();
    assert!(matches!(
        view.advance(start(BindingTaskRequest::View)),
        BindingTaskOutcome::BindingReadRequired
    ));
    let view_report = report(
        view.advance(BindingTaskInput::Read(ProcessResult::Completed(
            Binding::bound(Revision(1), wallet(WALLET_A)),
        ))),
    );
    assert_eq!(view_report.report.command, CommandKind::ViewBinding);
    assert_eq!(view_report.report.status, Completeness::Complete);
    assert_eq!(
        view_report.report.binding,
        Binding::bound(Revision(1), wallet(WALLET_A))
    );
    assert_eq!(view_report.store_write, None);

    let mut view_failed = BindingTaskSession::new();
    view_failed.advance(start(BindingTaskRequest::View));
    let failed = report(
        view_failed.advance(BindingTaskInput::Read(ProcessResult::Failed(
            SafeError::new(SafeErrorCode::SettingUnreadable, "unreadable"),
        ))),
    );
    assert_eq!(failed.report.command, CommandKind::ViewBinding);
    assert_eq!(failed.report.status, Completeness::Error);
    assert_eq!(failed.report.binding, Binding::unbound(Revision::INITIAL));
    assert_eq!(failed.report.issues[0].code, IssueCode::SettingUnreadable);
    assert_eq!(
        failed.report.issues[0].next_step,
        "verify the local binding setting file and permissions"
    );

    // Unbind bound proposes Clear; unbound/cleared is a current no-op.
    let mut unbind = BindingTaskSession::new();
    unbind.advance(start(BindingTaskRequest::Unbind));
    let clear = proposal(
        unbind.advance(BindingTaskInput::Read(ProcessResult::Completed(
            Binding::bound(Revision(1), wallet(WALLET_A)),
        ))),
    );
    assert_eq!(
        clear,
        ConditionalWriteProposal {
            scope: scope(),
            expected_revision: Revision(1),
            change: BindingChange::Clear,
        }
    );
    let cleared = report(
        unbind.advance(BindingTaskInput::Store(StoreWriteResult::Applied(
            Revision(2),
        ))),
    );
    assert_eq!(cleared.report.command, CommandKind::Unbind);
    assert_eq!(cleared.report.binding, Binding::cleared(Revision(2)));
    assert_eq!(cleared.report.status, Completeness::Complete);

    for binding in [
        Binding::unbound(Revision::INITIAL),
        Binding::cleared(Revision(2)),
    ] {
        let mut noop = BindingTaskSession::new();
        noop.advance(start(BindingTaskRequest::Unbind));
        let outcome = report(
            noop.advance(BindingTaskInput::Read(ProcessResult::Completed(
                binding.clone(),
            ))),
        );
        assert_eq!(outcome.report.status, Completeness::Complete);
        assert_eq!(outcome.report.binding, binding);
        assert_eq!(outcome.report.command, CommandKind::Unbind);
    }
}

#[test]
fn rebind_confirmation_and_stale_confirmation_rules_are_exhaustive() {
    // Same address keeps current without confirmation/write.
    let mut same = BindingTaskSession::new();
    same.advance(start(BindingTaskRequest::Bind));
    same.advance(BindingTaskInput::AddressInput(candidate(WALLET_A)));
    same.advance(BindingTaskInput::Validation(ProcessResult::Completed(
        wallet(WALLET_A),
    )));
    let outcome = report(
        same.advance(BindingTaskInput::Read(ProcessResult::Completed(
            Binding::bound(Revision(1), wallet(WALLET_A)),
        ))),
    );
    assert_eq!(outcome.report.status, Completeness::Complete);
    assert_eq!(outcome.report.command, CommandKind::Bind);
    assert_eq!(
        outcome.report.binding,
        Binding::bound(Revision(1), wallet(WALLET_A))
    );

    // Cancel and every non-confirmed/failed confirmation answer keep the old
    // value and report a Rebind command without a proposal.
    for answer in [
        ProcessResult::Completed(ConfirmationOutcome::Cancelled),
        ProcessResult::Completed(ConfirmationOutcome::Unconfirmed),
        ProcessResult::Refused(SafeError::new(
            SafeErrorCode::NotConfirmed,
            "confirmation unavailable",
        )),
        ProcessResult::Unavailable(SafeError::new(
            SafeErrorCode::SourceFailed,
            "confirmation unavailable",
        )),
        ProcessResult::Failed(SafeError::new(
            SafeErrorCode::InvalidInput,
            "confirmation input failed",
        )),
    ] {
        let mut session = BindingTaskSession::new();
        session.advance(start(BindingTaskRequest::Bind));
        session.advance(BindingTaskInput::AddressInput(candidate(WALLET_B)));
        session.advance(BindingTaskInput::Validation(ProcessResult::Completed(
            wallet(WALLET_B),
        )));
        let pending = confirmation(session.advance(BindingTaskInput::Read(
            ProcessResult::Completed(Binding::bound(Revision(1), wallet(WALLET_A))),
        )));
        assert_eq!(
            pending,
            RebindConfirmation {
                scope: scope(),
                current: wallet(WALLET_A),
                proposed: wallet(WALLET_B),
            }
        );
        let reported = report(session.advance(BindingTaskInput::Confirmation(answer)));
        assert_eq!(reported.report.command, CommandKind::Rebind);
        assert_eq!(reported.report.status, Completeness::Complete);
        assert_eq!(
            reported.report.binding,
            Binding::bound(Revision(1), wallet(WALLET_A))
        );
        assert_eq!(reported.store_write, None);
        assert_eq!(reported.contract_errors, Vec::new());
    }

    // Explicit confirmation proposes the new wallet guarded by the old revision.
    let mut session = BindingTaskSession::new();
    session.advance(start(BindingTaskRequest::Bind));
    session.advance(BindingTaskInput::AddressInput(candidate(WALLET_B)));
    session.advance(BindingTaskInput::Validation(ProcessResult::Completed(
        wallet(WALLET_B),
    )));
    confirmation(
        session.advance(BindingTaskInput::Read(ProcessResult::Completed(
            Binding::bound(Revision(1), wallet(WALLET_A)),
        ))),
    );
    let rebind_proposal = proposal(session.advance(BindingTaskInput::Confirmation(
        ProcessResult::Completed(ConfirmationOutcome::Confirmed),
    )));
    assert_eq!(
        rebind_proposal,
        ConditionalWriteProposal {
            scope: scope(),
            expected_revision: Revision(1),
            change: BindingChange::Set(wallet(WALLET_B)),
        }
    );
    let applied = report(
        session.advance(BindingTaskInput::Store(StoreWriteResult::Applied(
            Revision(2),
        ))),
    );
    assert_eq!(applied.report.command, CommandKind::Rebind);
    assert_eq!(
        applied.report.binding,
        Binding::bound(Revision(2), wallet(WALLET_B))
    );

    // Conflict rereads the actual binding C and keeps a safe conflict issue.
    let mut stale = BindingTaskSession::new();
    stale.advance(start(BindingTaskRequest::Bind));
    stale.advance(BindingTaskInput::AddressInput(candidate(WALLET_B)));
    stale.advance(BindingTaskInput::Validation(ProcessResult::Completed(
        wallet(WALLET_B),
    )));
    confirmation(
        stale.advance(BindingTaskInput::Read(ProcessResult::Completed(
            Binding::bound(Revision(1), wallet(WALLET_A)),
        ))),
    );
    stale.advance(BindingTaskInput::Confirmation(ProcessResult::Completed(
        ConfirmationOutcome::Confirmed,
    )));
    let conflict = StoreWriteResult::Conflict(WriteConflict {
        expected: Revision(1),
        actual: Revision(2),
    });
    assert!(matches!(
        stale.advance(BindingTaskInput::Store(conflict.clone())),
        BindingTaskOutcome::BindingRereadRequired
    ));
    let reread = report(
        stale.advance(BindingTaskInput::Reread(ProcessResult::Completed(
            Binding::bound(Revision(2), wallet(WALLET_C)),
        ))),
    );
    assert_eq!(reread.report.command, CommandKind::Rebind);
    assert_eq!(reread.report.status, Completeness::Error);
    assert_eq!(
        reread.report.binding,
        Binding::bound(Revision(2), wallet(WALLET_C))
    );
    assert_eq!(reread.report.issues[0].code, IssueCode::WriteConflict);
    assert_eq!(
        reread.report.issues[0].reason,
        "local binding setting revision changed from 1 to 2 before the write"
    );
    assert!(reread.report.issues[0].retryable);
    assert_eq!(reread.store_write, Some(conflict));

    // Conflict reread failure keeps the known previous binding.
    let mut stale_failed = BindingTaskSession::new();
    stale_failed.advance(start(BindingTaskRequest::Bind));
    stale_failed.advance(BindingTaskInput::AddressInput(candidate(WALLET_B)));
    stale_failed.advance(BindingTaskInput::Validation(ProcessResult::Completed(
        wallet(WALLET_B),
    )));
    confirmation(
        stale_failed.advance(BindingTaskInput::Read(ProcessResult::Completed(
            Binding::bound(Revision(1), wallet(WALLET_A)),
        ))),
    );
    stale_failed.advance(BindingTaskInput::Confirmation(ProcessResult::Completed(
        ConfirmationOutcome::Confirmed,
    )));
    stale_failed.advance(BindingTaskInput::Store(StoreWriteResult::Conflict(
        WriteConflict {
            expected: Revision(1),
            actual: Revision(2),
        },
    )));
    let kept = report(
        stale_failed.advance(BindingTaskInput::Reread(ProcessResult::Failed(
            SafeError::new(SafeErrorCode::SettingUnreadable, "unreadable"),
        ))),
    );
    assert_eq!(
        kept.report.binding,
        Binding::bound(Revision(1), wallet(WALLET_A))
    );
    assert_eq!(kept.report.status, Completeness::Error);
    assert_eq!(kept.report.issues[0].code, IssueCode::WriteConflict);
}

#[test]
fn store_not_submitted_uncertain_and_input_failure_report_mapping() {
    // Not submitted preserves the previous binding and never asks for reread.
    let mut not_submitted = BindingTaskSession::new();
    not_submitted.advance(start(BindingTaskRequest::Bind));
    not_submitted.advance(BindingTaskInput::AddressInput(candidate(WALLET_B)));
    not_submitted.advance(BindingTaskInput::Validation(ProcessResult::Completed(
        wallet(WALLET_B),
    )));
    confirmation(
        not_submitted.advance(BindingTaskInput::Read(ProcessResult::Completed(
            Binding::bound(Revision(1), wallet(WALLET_A)),
        ))),
    );
    not_submitted.advance(BindingTaskInput::Confirmation(ProcessResult::Completed(
        ConfirmationOutcome::Confirmed,
    )));
    let error = SafeError::new(
        SafeErrorCode::WriteNotSubmitted,
        "local binding write was not submitted; existing setting preserved",
    );
    let outcome = report(not_submitted.advance(BindingTaskInput::Store(
        StoreWriteResult::NotSubmitted(error.clone()),
    )));
    assert_eq!(outcome.report.command, CommandKind::Rebind);
    assert_eq!(outcome.report.status, Completeness::Error);
    assert_eq!(
        outcome.report.binding,
        Binding::bound(Revision(1), wallet(WALLET_A))
    );
    assert_eq!(outcome.report.issues[0].code, IssueCode::WriteNotSubmitted);
    assert_eq!(
        outcome.store_write,
        Some(StoreWriteResult::NotSubmitted(error))
    );

    // Uncertain rereads actual B and keeps the uncertainty visible.
    let mut uncertain = BindingTaskSession::new();
    uncertain.advance(start(BindingTaskRequest::Bind));
    uncertain.advance(BindingTaskInput::AddressInput(candidate(WALLET_B)));
    uncertain.advance(BindingTaskInput::Validation(ProcessResult::Completed(
        wallet(WALLET_B),
    )));
    confirmation(
        uncertain.advance(BindingTaskInput::Read(ProcessResult::Completed(
            Binding::bound(Revision(1), wallet(WALLET_A)),
        ))),
    );
    uncertain.advance(BindingTaskInput::Confirmation(ProcessResult::Completed(
        ConfirmationOutcome::Confirmed,
    )));
    uncertain.advance(BindingTaskInput::Store(StoreWriteResult::Uncertain(
        SafeError::new(
            SafeErrorCode::WriteUncertain,
            "local binding write result could not be verified",
        ),
    )));
    let reread = report(
        uncertain.advance(BindingTaskInput::Reread(ProcessResult::Completed(
            Binding::bound(Revision(2), wallet(WALLET_B)),
        ))),
    );
    assert_eq!(reread.report.status, Completeness::Error);
    assert_eq!(
        reread.report.binding,
        Binding::bound(Revision(2), wallet(WALLET_B))
    );
    assert_eq!(reread.report.issues[0].code, IssueCode::WriteUncertain);
    assert!(!reread.report.issues[0].retryable);

    // Input read failure and validation failure map to fixed safe reports; no
    // raw input is ever embedded in the report.
    let secret = "[11,22,33,44,55,66,77,88]";
    let mut input_fail = BindingTaskSession::new();
    input_fail.advance(start(BindingTaskRequest::Bind));
    let refused = report(input_fail.advance(BindingTaskInput::AddressInput(
        ProcessResult::Refused(SafeError::new(
            SafeErrorCode::InvalidInput,
            "no public address was provided",
        )),
    )));
    assert_eq!(refused.report.command, CommandKind::Bind);
    assert_eq!(refused.report.status, Completeness::Error);
    assert_eq!(refused.report.issues[0].code, IssueCode::InvalidInput);
    assert!(!format!("{refused:?}").contains(secret));

    let mut validation_fail = BindingTaskSession::new();
    validation_fail.advance(start(BindingTaskRequest::Bind));
    let raw = match validation_fail.advance(BindingTaskInput::AddressInput(candidate(secret))) {
        BindingTaskOutcome::AddressValidationRequired(candidate) => candidate,
        other => panic!("expected validation, got {other:?}"),
    };
    assert!(!format!("{raw:?}").contains(secret));
    let rejected = report(validation_fail.advance(BindingTaskInput::Validation(
        ProcessResult::Refused(SafeError::new(
            SafeErrorCode::InvalidInput,
            "invalid public address",
        )),
    )));
    assert_eq!(rejected.report.status, Completeness::Error);
    assert_eq!(rejected.report.issues[0].code, IssueCode::InvalidInput);
    assert!(!format!("{rejected:?}").contains(secret));
}

#[test]
fn every_safe_error_code_maps_to_a_stable_issue_row() {
    use SafeErrorCode::*;
    let cases = [
        (InvalidInput, IssueCode::InvalidInput, false),
        (SensitiveInput, IssueCode::InvalidInput, false),
        (NotConfirmed, IssueCode::InvalidInput, false),
        (SettingUnreadable, IssueCode::SettingUnreadable, false),
        (
            SettingInvalidVersion,
            IssueCode::SettingInvalidVersion,
            false,
        ),
        (SettingCorrupt, IssueCode::SettingCorrupt, false),
        (Unbound, IssueCode::Unbound, false),
        (WriteConflict, IssueCode::WriteConflict, true),
        (WriteNotSubmitted, IssueCode::WriteNotSubmitted, true),
        (WriteUncertain, IssueCode::WriteUncertain, false),
        (UnsupportedSource, IssueCode::UnsupportedNetwork, false),
        (SourceFailed, IssueCode::SourceFailed, true),
        (TimedOut, IssueCode::Timeout, true),
        (PendingVerification, IssueCode::PendingVerification, false),
        (ContractViolation, IssueCode::ContractViolation, false),
        (OutputFailed, IssueCode::ContractViolation, false),
    ];
    for (code, issue_code, retryable) in cases {
        let issue = issue_from_safe_error(&SafeError::new(code, "safe message"));
        assert_eq!(issue.code, issue_code);
        assert_eq!(issue.retryable, retryable);
        assert_eq!(issue.reason, "safe message");
        assert!(!issue.next_step.is_empty());
        assert_eq!(issue.affected, vec![AffectedItem::All]);
    }
}
