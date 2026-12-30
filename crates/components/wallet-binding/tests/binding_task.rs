//! Component-position tests for the host-facing binding task session.
//!
//! These tests own the binding business rules moved out of the Host:
//! proposal/revision checks, confirmation answers, store outcome reporting
//! (applied/conflict/not submitted/uncertain), error issue mapping and report
//! construction. The Host tests only script the outcome classes below.

use uniclaviger_component_wallet_binding::binding_task::{
    BindingTaskInput, BindingTaskOutcome, BindingTaskSession, BindingTaskStart, ResolveWalletInput,
    ResolveWalletOutcome, ResolveWalletSession, ResolveWalletStart, UnbindBindingInput,
    UnbindBindingOutcome, UnbindBindingSession, UnbindBindingStart, ViewBindingInput,
    ViewBindingOutcome, ViewBindingSession, ViewBindingStart,
};
use uniclaviger_component_wallet_binding::{
    ValidateAddressInput, ValidateAddressOutcome, ValidateAddressRefusal, ValidateAddressSession,
    resolve_wallet_flow, unbind_flow, validate_address_flow,
};
use uniclaviger_data::contracts::*;
use uniclaviger_data::positions::{JSON_SCHEMA_VERSION, PAGE_VERSION};
use uniclaviger_data::shapes::*;
use uniclaviger_kernel::validate_machine;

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

fn start() -> BindingTaskInput {
    BindingTaskInput::Start(BindingTaskStart {
        scope: scope(),
        observed_at: Timestamp::from_millis(NOW),
        page_version: PageVersion::new(PAGE_VERSION),
    })
}

fn unbind_start() -> UnbindBindingInput {
    UnbindBindingInput::Start(UnbindBindingStart {
        scope: scope(),
        observed_at: Timestamp::from_millis(NOW),
        page_version: PageVersion::new(PAGE_VERSION),
    })
}

fn candidate(raw: &str) -> ProcessResult<AddressCandidate> {
    ProcessResult::Completed(AddressCandidate::from_input(raw.to_string()))
}

fn report(
    outcome: BindingTaskOutcome,
) -> uniclaviger_component_wallet_binding::binding_task::BindingTaskReport {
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
        session.advance(start()),
        BindingTaskOutcome::AddressInputRequired
    ));
    let validated = match session.advance(BindingTaskInput::AddressInput(candidate(WALLET_A))) {
        BindingTaskOutcome::AddressValidationRequired(candidate) => candidate,
        other => panic!("expected validation, got {other:?}"),
    };
    assert_eq!(format!("{validated:?}"), "AddressCandidate(<redacted>)");
    assert!(matches!(
        session.advance(BindingTaskInput::Validation(
            ValidateAddressOutcome::Succeeded(wallet(WALLET_A))
        )),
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

    // View returns Found for a bound read, Unbound for an unbound/cleared read
    // and SettingUnreadable for a setting error; it never writes.
    let view_start = || ViewBindingStart {
        scope: scope(),
        observed_at: Timestamp::from_millis(NOW),
        page_version: PageVersion::new(PAGE_VERSION),
    };
    let mut view = ViewBindingSession::new();
    assert!(matches!(
        view.advance(ViewBindingInput::Start(view_start())),
        ViewBindingOutcome::ReadRequired
    ));
    let view_report = match view.advance(ViewBindingInput::Read(ProcessResult::Completed(
        Binding::bound(Revision(1), wallet(WALLET_A)),
    ))) {
        ViewBindingOutcome::Found(report) => report,
        other => panic!("bound view must be Found, got {other:?}"),
    };
    assert_eq!(view_report.report.command, CommandKind::ViewBinding);
    assert_eq!(view_report.report.status, Completeness::Complete);
    assert_eq!(
        view_report.report.binding,
        Binding::bound(Revision(1), wallet(WALLET_A))
    );
    assert_eq!(view_report.report.scope, Some(scope()));
    assert_eq!(view_report.report.observed_at, Timestamp::from_millis(NOW));
    assert_eq!(view_report.store_write, None);

    for binding in [
        Binding::unbound(Revision::INITIAL),
        Binding::cleared(Revision(2)),
    ] {
        let mut view_unbound = ViewBindingSession::new();
        view_unbound.advance(ViewBindingInput::Start(view_start()));
        let unbound_report = match view_unbound.advance(ViewBindingInput::Read(
            ProcessResult::Completed(binding.clone()),
        )) {
            ViewBindingOutcome::Unbound(report) => report,
            other => panic!("unbound/cleared view must be Unbound, got {other:?}"),
        };
        assert_eq!(unbound_report.report.command, CommandKind::ViewBinding);
        assert_eq!(unbound_report.report.status, Completeness::Complete);
        assert_eq!(unbound_report.report.binding, binding);
        assert_eq!(unbound_report.store_write, None);
    }

    let mut view_failed = ViewBindingSession::new();
    view_failed.advance(ViewBindingInput::Start(view_start()));
    let failed = match view_failed.advance(ViewBindingInput::Read(ProcessResult::Failed(
        SafeError::new(SafeErrorCode::SettingUnreadable, "unreadable"),
    ))) {
        ViewBindingOutcome::SettingUnreadable(report) => report,
        other => panic!("setting error view must be SettingUnreadable, got {other:?}"),
    };
    assert_eq!(failed.report.command, CommandKind::ViewBinding);
    assert_eq!(failed.report.status, Completeness::Error);
    assert_eq!(failed.report.binding, Binding::unbound(Revision::INITIAL));
    assert_eq!(failed.report.issues[0].code, IssueCode::SettingUnreadable);
    assert_eq!(
        failed.report.issues[0].next_step,
        "verify the local binding setting file and permissions"
    );
    assert_eq!(failed.store_write, None);
    // View rejects out-of-order/duplicate inputs as a contract violation and
    // never supplies a write proposal.
    let mut repeated = ViewBindingSession::new();
    repeated.advance(ViewBindingInput::Start(view_start()));
    repeated.advance(ViewBindingInput::Read(ProcessResult::Completed(
        Binding::unbound(Revision::INITIAL),
    )));
    match repeated.advance(ViewBindingInput::Read(ProcessResult::Completed(
        Binding::unbound(Revision::INITIAL),
    ))) {
        ViewBindingOutcome::Failed(report) => {
            assert_eq!(report.report.status, Completeness::Error);
            assert_eq!(report.report.issues[0].code, IssueCode::ContractViolation);
            assert_eq!(report.store_write, None);
            assert_eq!(report.contract_errors.len(), 1);
        }
        other => panic!("duplicate view read must fail the closed machine, got {other:?}"),
    }

    // Unbind bound proposes Clear; unbound/cleared is a current no-op.
    let mut unbind = UnbindBindingSession::new();
    assert!(matches!(
        unbind.advance(unbind_start()),
        UnbindBindingOutcome::ReadRequired
    ));
    let clear = match unbind.advance(UnbindBindingInput::Read(ProcessResult::Completed(
        Binding::bound(Revision(1), wallet(WALLET_A)),
    ))) {
        UnbindBindingOutcome::StoreRequired(proposal) => proposal,
        other => panic!("expected store required, got {other:?}"),
    };
    assert_eq!(
        clear,
        ConditionalWriteProposal {
            scope: scope(),
            expected_revision: Revision(1),
            change: BindingChange::Clear,
        }
    );
    let cleared = match unbind.advance(UnbindBindingInput::Store(StoreWriteResult::Applied(
        Revision(2),
    ))) {
        UnbindBindingOutcome::Cleared(report) => report,
        other => panic!("expected cleared report, got {other:?}"),
    };
    assert_eq!(cleared.report.command, CommandKind::Unbind);
    assert_eq!(cleared.report.binding, Binding::cleared(Revision(2)));
    assert_eq!(cleared.report.status, Completeness::Complete);
    assert_eq!(
        cleared.store_write,
        Some(StoreWriteResult::Applied(Revision(2)))
    );

    for binding in [
        Binding::unbound(Revision::INITIAL),
        Binding::cleared(Revision(2)),
    ] {
        let mut noop = UnbindBindingSession::new();
        noop.advance(unbind_start());
        let outcome = match noop.advance(UnbindBindingInput::Read(ProcessResult::Completed(
            binding.clone(),
        ))) {
            UnbindBindingOutcome::Unbound(report) => report,
            other => panic!("unbound/cleared unbind must report Unbound, got {other:?}"),
        };
        assert_eq!(outcome.report.status, Completeness::Complete);
        assert_eq!(outcome.report.binding, binding);
        assert_eq!(outcome.report.command, CommandKind::Unbind);
        assert_eq!(outcome.store_write, None);
    }

    // Unbind read failure is WriteFailed and never proposes a clear.
    let mut failed_read = UnbindBindingSession::new();
    failed_read.advance(unbind_start());
    let failed = match failed_read.advance(UnbindBindingInput::Read(ProcessResult::Failed(
        SafeError::new(SafeErrorCode::SettingUnreadable, "unreadable"),
    ))) {
        UnbindBindingOutcome::WriteFailed(report) => report,
        other => panic!("unreadable unbind read must WriteFailed, got {other:?}"),
    };
    assert_eq!(failed.report.status, Completeness::Error);
    assert_eq!(failed.report.binding, Binding::unbound(Revision::INITIAL));
    assert_eq!(failed.report.issues[0].code, IssueCode::SettingUnreadable);
    assert_eq!(failed.store_write, None);

    // Unbind conflict rereads and settles in Conflict; uncertain rereads
    // settle in WriteFailed; NotSubmitted fails without a reread.
    let conflict = WriteConflict {
        expected: Revision(1),
        actual: Revision(2),
    };
    let mut stale = UnbindBindingSession::new();
    stale.advance(unbind_start());
    stale.advance(UnbindBindingInput::Read(ProcessResult::Completed(
        Binding::bound(Revision(1), wallet(WALLET_A)),
    )));
    assert!(matches!(
        stale.advance(UnbindBindingInput::Store(StoreWriteResult::Conflict(
            conflict.clone()
        ))),
        UnbindBindingOutcome::RereadRequired
    ));
    let conflict_report = match stale.advance(UnbindBindingInput::Reread(ProcessResult::Completed(
        Binding::bound(Revision(2), wallet(WALLET_B)),
    ))) {
        UnbindBindingOutcome::Conflict(report) => report,
        other => panic!("conflict reread must settle in Conflict, got {other:?}"),
    };
    assert_eq!(conflict_report.report.command, CommandKind::Unbind);
    assert_eq!(conflict_report.report.status, Completeness::Error);
    assert_eq!(
        conflict_report.report.binding,
        Binding::bound(Revision(2), wallet(WALLET_B))
    );
    assert_eq!(
        conflict_report.report.issues[0].code,
        IssueCode::WriteConflict
    );
    assert_eq!(
        conflict_report.report.issues[0].reason,
        "local binding setting revision changed from 1 to 2 before the write"
    );
    assert_eq!(
        conflict_report.store_write,
        Some(StoreWriteResult::Conflict(conflict))
    );

    let mut uncertain = UnbindBindingSession::new();
    uncertain.advance(unbind_start());
    uncertain.advance(UnbindBindingInput::Read(ProcessResult::Completed(
        Binding::bound(Revision(1), wallet(WALLET_A)),
    )));
    assert!(matches!(
        uncertain.advance(UnbindBindingInput::Store(StoreWriteResult::Uncertain(
            SafeError::new(
                SafeErrorCode::WriteUncertain,
                "local binding write result could not be verified",
            ),
        ))),
        UnbindBindingOutcome::RereadRequired
    ));
    let uncertain_report = match uncertain.advance(UnbindBindingInput::Reread(
        ProcessResult::Completed(Binding::cleared(Revision(2))),
    )) {
        UnbindBindingOutcome::WriteFailed(report) => report,
        other => panic!("uncertain reread must WriteFailed, got {other:?}"),
    };
    assert_eq!(uncertain_report.report.status, Completeness::Error);
    assert_eq!(
        uncertain_report.report.binding,
        Binding::cleared(Revision(2))
    );
    assert_eq!(
        uncertain_report.report.issues[0].code,
        IssueCode::WriteUncertain
    );

    let mut not_submitted = UnbindBindingSession::new();
    not_submitted.advance(unbind_start());
    not_submitted.advance(UnbindBindingInput::Read(ProcessResult::Completed(
        Binding::bound(Revision(1), wallet(WALLET_A)),
    )));
    let error = SafeError::new(
        SafeErrorCode::WriteNotSubmitted,
        "local binding write was not submitted; existing setting preserved",
    );
    let not_submitted_report = match not_submitted.advance(UnbindBindingInput::Store(
        StoreWriteResult::NotSubmitted(error.clone()),
    )) {
        UnbindBindingOutcome::WriteFailed(report) => report,
        other => panic!("not-submitted unbind must WriteFailed, got {other:?}"),
    };
    assert_eq!(
        not_submitted_report.report.binding,
        Binding::bound(Revision(1), wallet(WALLET_A))
    );
    assert_eq!(
        not_submitted_report.report.issues[0].code,
        IssueCode::WriteNotSubmitted
    );
    assert_eq!(
        not_submitted_report.store_write,
        Some(StoreWriteResult::NotSubmitted(error))
    );

    // The closed unbind machine rejects out-of-order input as a contract
    // violation and never supplies a second proposal.
    let mut repeated = UnbindBindingSession::new();
    repeated.advance(unbind_start());
    repeated.advance(UnbindBindingInput::Read(ProcessResult::Completed(
        Binding::cleared(Revision(2)),
    )));
    match repeated.advance(UnbindBindingInput::Read(ProcessResult::Completed(
        Binding::cleared(Revision(2)),
    ))) {
        UnbindBindingOutcome::Failed(report) => {
            assert_eq!(report.report.status, Completeness::Error);
            assert_eq!(report.report.issues[0].code, IssueCode::ContractViolation);
            assert_eq!(report.store_write, None);
            assert_eq!(report.contract_errors.len(), 1);
        }
        other => panic!("duplicate unbind read must fail the closed machine, got {other:?}"),
    }
    assert_eq!(validate_machine(&unbind_flow::SPEC), Ok(()));
    assert!(unbind_flow::SPEC.open.is_empty());
}

#[test]
fn rebind_confirmation_and_stale_confirmation_rules_are_exhaustive() {
    // Same address keeps current without confirmation/write.
    let mut same = BindingTaskSession::new();
    same.advance(start());
    same.advance(BindingTaskInput::AddressInput(candidate(WALLET_A)));
    same.advance(BindingTaskInput::Validation(
        ValidateAddressOutcome::Succeeded(wallet(WALLET_A)),
    ));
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
        session.advance(start());
        session.advance(BindingTaskInput::AddressInput(candidate(WALLET_B)));
        session.advance(BindingTaskInput::Validation(
            ValidateAddressOutcome::Succeeded(wallet(WALLET_B)),
        ));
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
    session.advance(start());
    session.advance(BindingTaskInput::AddressInput(candidate(WALLET_B)));
    session.advance(BindingTaskInput::Validation(
        ValidateAddressOutcome::Succeeded(wallet(WALLET_B)),
    ));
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
    stale.advance(start());
    stale.advance(BindingTaskInput::AddressInput(candidate(WALLET_B)));
    stale.advance(BindingTaskInput::Validation(
        ValidateAddressOutcome::Succeeded(wallet(WALLET_B)),
    ));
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
    stale_failed.advance(start());
    stale_failed.advance(BindingTaskInput::AddressInput(candidate(WALLET_B)));
    stale_failed.advance(BindingTaskInput::Validation(
        ValidateAddressOutcome::Succeeded(wallet(WALLET_B)),
    ));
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
    not_submitted.advance(start());
    not_submitted.advance(BindingTaskInput::AddressInput(candidate(WALLET_B)));
    not_submitted.advance(BindingTaskInput::Validation(
        ValidateAddressOutcome::Succeeded(wallet(WALLET_B)),
    ));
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
    uncertain.advance(start());
    uncertain.advance(BindingTaskInput::AddressInput(candidate(WALLET_B)));
    uncertain.advance(BindingTaskInput::Validation(
        ValidateAddressOutcome::Succeeded(wallet(WALLET_B)),
    ));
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
    input_fail.advance(start());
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
    validation_fail.advance(start());
    let raw = match validation_fail.advance(BindingTaskInput::AddressInput(candidate(secret))) {
        BindingTaskOutcome::AddressValidationRequired(candidate) => candidate,
        other => panic!("expected validation, got {other:?}"),
    };
    assert!(!format!("{raw:?}").contains(secret));
    let rejected = report(validation_fail.advance(BindingTaskInput::Validation(
        ValidateAddressOutcome::Refused(ValidateAddressRefusal::InvalidAddress(SafeError::new(
            SafeErrorCode::InvalidInput,
            "invalid public address",
        ))),
    )));
    assert_eq!(rejected.report.status, Completeness::Error);
    assert_eq!(rejected.report.issues[0].code, IssueCode::InvalidInput);
    assert!(!format!("{rejected:?}").contains(secret));
}

#[test]
fn address_validation_task_accepts_valid_wallet_and_rejects_secret_or_invalid_without_echo() {
    assert_eq!(validate_machine(&validate_address_flow::SPEC), Ok(()));
    assert!(validate_address_flow::SPEC.open.is_empty());
    for (from, event) in [
        (
            validate_address_flow::State::Requested,
            validate_address_flow::Event::AddressAccepted,
        ),
        (
            validate_address_flow::State::Requested,
            validate_address_flow::Event::InvalidAddress,
        ),
        (
            validate_address_flow::State::Requested,
            validate_address_flow::Event::SensitiveInput,
        ),
        (
            validate_address_flow::State::Classifying,
            validate_address_flow::Event::Start,
        ),
    ] {
        assert!(from.step(event).is_none(), "illegal cell must reject");
    }

    let validate = |raw: &str| {
        ValidateAddressSession::new().advance(ValidateAddressInput::Start(
            AddressCandidate::from_input(raw.to_string()),
        ))
    };
    for valid in [WALLET_A, WALLET_B, WALLET_C] {
        match validate(valid) {
            ValidateAddressOutcome::Succeeded(wallet) => assert_eq!(wallet.as_str(), valid),
            other => panic!("expected succeeded validation, got {other:?}"),
        }
    }
    let invalid_samples = [
        "",
        " ",
        "1",
        "1111",
        "0OIl",
        "not base58!",
        "[11,22,33,44,55,66,77,88]",
        "1GMkH3brNXiNNs1tiFZHu4yZSRrzJwxi5wB9bHFtMinfCXNnR1adh8Vo8NTheK4evneedH4qmvjeqcBBNAefgS",
        &format!(" {WALLET_A}"),
        &format!("{WALLET_A} "),
    ];
    for raw in invalid_samples {
        match validate(raw) {
            ValidateAddressOutcome::Refused(
                ValidateAddressRefusal::InvalidAddress(error)
                | ValidateAddressRefusal::SensitiveInput(error),
            ) => {
                assert_eq!(error.code, SafeErrorCode::InvalidInput);
                assert_eq!(
                    error.message,
                    "invalid public address: provide a Solana Base58 public address (32 bytes), never a secret key"
                );
                if !raw.is_empty() && raw != " " {
                    assert!(!error.message.contains(raw));
                }
            }
            other => panic!("expected refused validation for {raw:?}, got {other:?}"),
        }
    }
    match validate("[11,22,33,44,55,66,77,88]") {
        ValidateAddressOutcome::Refused(ValidateAddressRefusal::SensitiveInput(_)) => {}
        other => panic!("secret-like input must be refused as SensitiveInput, got {other:?}"),
    }
    match validate("0OIl") {
        ValidateAddressOutcome::Refused(ValidateAddressRefusal::InvalidAddress(_)) => {}
        other => panic!("malformed address must be refused as InvalidAddress, got {other:?}"),
    }
}

#[test]
fn resolve_wallet_selects_explicit_without_read_and_classifies_read_answers() {
    let explicit = wallet(WALLET_A);
    let mut session = ResolveWalletSession::new();
    let outcome = session.advance(ResolveWalletInput::Start(ResolveWalletStart {
        scope: scope(),
        explicit_wallet: Some(explicit.clone()),
    }));
    assert_eq!(
        outcome,
        ResolveWalletOutcome::Selected {
            wallet: explicit.clone(),
            binding: None
        }
    );
    // The explicit value has priority and is not written back or replaced.
    assert!(matches!(
        session.advance(ResolveWalletInput::Start(ResolveWalletStart {
            scope: scope(),
            explicit_wallet: None,
        })),
        ResolveWalletOutcome::Failed(error) if error.code == SafeErrorCode::ContractViolation
    ));

    let mut selected = ResolveWalletSession::new();
    assert_eq!(
        selected.advance(ResolveWalletInput::Start(ResolveWalletStart {
            scope: scope(),
            explicit_wallet: None,
        })),
        ResolveWalletOutcome::ReadRequired
    );
    let bound = Binding::bound(Revision(5), wallet(WALLET_B));
    assert_eq!(
        selected.advance(ResolveWalletInput::Read(ProcessResult::Completed(
            bound.clone()
        ))),
        ResolveWalletOutcome::Selected {
            wallet: wallet(WALLET_B),
            binding: Some(bound)
        }
    );

    for binding in [
        Binding::unbound(Revision::INITIAL),
        Binding::cleared(Revision(2)),
    ] {
        let mut unbound = ResolveWalletSession::new();
        assert_eq!(
            unbound.advance(ResolveWalletInput::Start(ResolveWalletStart {
                scope: scope(),
                explicit_wallet: None,
            })),
            ResolveWalletOutcome::ReadRequired
        );
        assert_eq!(
            unbound.advance(ResolveWalletInput::Read(ProcessResult::Completed(
                binding.clone()
            ))),
            ResolveWalletOutcome::Unbound(binding)
        );
    }

    for error in [
        SafeError::new(SafeErrorCode::SettingCorrupt, "corrupt"),
        SafeError::new(SafeErrorCode::SettingUnreadable, "unreadable"),
        SafeError::new(SafeErrorCode::SettingInvalidVersion, "bad version"),
    ] {
        let mut unreadable = ResolveWalletSession::new();
        unreadable.advance(ResolveWalletInput::Start(ResolveWalletStart {
            scope: scope(),
            explicit_wallet: None,
        }));
        assert_eq!(
            unreadable.advance(ResolveWalletInput::Read(ProcessResult::Refused(
                error.clone()
            ))),
            ResolveWalletOutcome::SettingUnreadable(error)
        );
    }

    assert_eq!(validate_machine(&resolve_wallet_flow::SPEC), Ok(()));
    assert!(resolve_wallet_flow::SPEC.open.is_empty());
    assert_eq!(
        resolve_wallet_flow::SPEC.terminal,
        &["Selected", "Unbound", "SettingUnreadable"]
    );
}
