//! Crate-internal tests for the pure binding decisions and the Bind/View/Unbind
//! machines.
//!
//! These scripted test doubles hand out read and confirmation answers in
//! arbitrary order, including success, failure/refusal, undecidable
//! (non-committing) and delayed answers, and drive the public session plus the
//! private pure decision helpers. Tests assert only on outward answers and the
//! declared answer class, never on lower-layer internal fields.

use std::collections::VecDeque;

use crate::address::{ValidateAddressInput, ValidateAddressOutcome, ValidateAddressSession};
use crate::binding::{
    BindReadClass, ExplicitWalletChoice, ResolveWalletReadClass, UnbindReadClass, ViewReadClass,
    classify_bind_read, classify_resolve_wallet_read, classify_unbind_read, classify_view_read,
    judge_explicit_wallet,
};
use crate::binding_task::{
    BindingTaskInput, BindingTaskOutcome, BindingTaskSession, BindingTaskStart, ResolveWalletInput,
    ResolveWalletOutcome, ResolveWalletSession, ResolveWalletStart, UnbindBindingInput,
    UnbindBindingOutcome, UnbindBindingSession, UnbindBindingStart, ViewBindingInput,
    ViewBindingOutcome, ViewBindingSession, ViewBindingStart,
};
use uniclaviger_data::contracts::{
    AddressCandidate, BindingChange, ConfirmationOutcome, ProcessResult,
};
use uniclaviger_data::positions::PAGE_VERSION;
use uniclaviger_data::shapes::*;

const WALLET_A: &str = "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a";
const WALLET_B: &str = "8qbVKHS3o5A7Lgxowd2qQ4ZCiCaueRW8wxnaxH4DXMH";
const WALLET_C: &str = "CktdckSe6NPFRwUFEwx8GqKSsQnai7KhMdSeLKexrfz";
const WALLET_D: &str = "skJQSS6csSHJzZfcZToe3gyN8M2BMKnbH1YYY2wNTbV";

fn wallet(text: &str) -> WalletAddress {
    WalletAddress::parse(text).unwrap()
}

fn scope() -> Scope {
    Scope::new("config-default", Network::MainnetBeta)
}

fn started_bind(proposed: &str) -> BindingTaskSession {
    let mut session = BindingTaskSession::new();
    assert!(matches!(
        session.advance(BindingTaskInput::Start(BindingTaskStart {
            scope: scope(),
            observed_at: Timestamp::from_millis(0),
            page_version: PageVersion::new(PAGE_VERSION),
        })),
        BindingTaskOutcome::AddressInputRequired
    ));
    let candidate = match session.advance(BindingTaskInput::AddressInput(ProcessResult::Completed(
        AddressCandidate::from_input(proposed.to_string()),
    ))) {
        BindingTaskOutcome::AddressValidationRequired(candidate) => candidate,
        other => panic!("expected validation, got {other:?}"),
    };
    let validated = ValidateAddressSession::new().advance(ValidateAddressInput::Start(candidate));
    assert!(matches!(validated, ValidateAddressOutcome::Succeeded(_)));
    assert!(matches!(
        session.advance(BindingTaskInput::Validation(validated)),
        BindingTaskOutcome::BindingReadRequired
    ));
    session
}

fn report(outcome: BindingTaskOutcome) -> crate::binding_task::BindingTaskReport {
    match outcome {
        BindingTaskOutcome::ReportReady(report) => report,
        other => panic!("expected report ready, got {other:?}"),
    }
}

fn proposal(outcome: BindingTaskOutcome) -> uniclaviger_data::contracts::ConditionalWriteProposal {
    match outcome {
        BindingTaskOutcome::StoreRequired(proposal) => proposal,
        other => panic!("expected store required, got {other:?}"),
    }
}

fn confirmation(outcome: BindingTaskOutcome) -> uniclaviger_data::contracts::RebindConfirmation {
    match outcome {
        BindingTaskOutcome::ConfirmationRequired(confirmation) => confirmation,
        other => panic!("expected confirmation required, got {other:?}"),
    }
}

struct ScriptedReadMachine {
    answers: VecDeque<ProcessResult<Binding>>,
}

impl ScriptedReadMachine {
    fn next(&mut self) -> ProcessResult<Binding> {
        self.answers
            .pop_front()
            .expect("scripted read machine ran out of answers")
    }
}

fn expected_error_code(result: &ProcessResult<Binding>) -> Option<SafeErrorCode> {
    match result {
        ProcessResult::Completed(_) => None,
        ProcessResult::Refused(error)
        | ProcessResult::Unavailable(error)
        | ProcessResult::Failed(error) => Some(error.code),
    }
}

#[test]
fn scripted_read_answers_advance_in_arbitrary_order_without_losing_outcomes() {
    let scope = scope();
    let a = Binding::bound(Revision(4), wallet(WALLET_A));
    let cleared = Binding::cleared(Revision(5));
    let unbound = Binding::unbound(Revision::INITIAL);
    let error = |code| SafeError::new(code, "scripted read answer");
    let base_answers = vec![
        ProcessResult::Completed(unbound.clone()),
        ProcessResult::Completed(a.clone()),
        ProcessResult::Refused(error(SafeErrorCode::SettingCorrupt)),
        ProcessResult::Completed(cleared.clone()),
        ProcessResult::Unavailable(error(SafeErrorCode::SettingUnreadable)),
        ProcessResult::Completed(a.clone()),
        ProcessResult::Failed(error(SafeErrorCode::SettingUnreadable)),
    ];

    // Forward, reversed and rotated delivery orders simulate arbitrary answer
    // order from the lower binding-read machine.
    let mut orders = Vec::new();
    orders.push(base_answers.clone());
    let mut reversed = base_answers.clone();
    reversed.reverse();
    orders.push(reversed);
    for rotation in 1..base_answers.len() {
        let mut rotated = base_answers.clone();
        rotated.rotate_left(rotation);
        orders.push(rotated);
    }

    for order in orders {
        assert_eq!(order.len(), base_answers.len());
        let mut double = ScriptedReadMachine {
            answers: order.iter().cloned().collect(),
        };
        for _ in 0..order.len() {
            let answer = double.next();
            let expected_code = expected_error_code(&answer);
            let completed_binding = match &answer {
                ProcessResult::Completed(binding) => Some(binding.clone()),
                _ => None,
            };

            // View always lands on Found for a bound completed read, Unbound
            // for an unbound/cleared completed read and SettingUnreadable for
            // any non-completed answer class.
            let class = classify_view_read(answer.clone());
            let mut view = ViewBindingSession::new();
            assert!(matches!(
                view.advance(ViewBindingInput::Start(ViewBindingStart {
                    scope: scope.clone(),
                    observed_at: Timestamp::from_millis(0),
                    page_version: PageVersion::new(PAGE_VERSION),
                })),
                ViewBindingOutcome::ReadRequired
            ));
            let view = view.advance(ViewBindingInput::Read(answer.clone()));
            match (&completed_binding, expected_code) {
                (Some(binding), _) if binding.wallet().is_some() => {
                    assert_eq!(class, ViewReadClass::Found(binding.clone()));
                    match view {
                        ViewBindingOutcome::Found(report) => {
                            assert_eq!(report.report.status, Completeness::Complete);
                            assert_eq!(report.report.binding, binding.clone());
                            assert_eq!(report.store_write, None);
                        }
                        other => panic!("bound view must be Found, got {other:?}"),
                    }
                }
                (Some(binding), _) => {
                    assert_eq!(class, ViewReadClass::Unbound(binding.clone()));
                    match view {
                        ViewBindingOutcome::Unbound(report) => {
                            assert_eq!(report.report.status, Completeness::Complete);
                            assert_eq!(report.report.binding, binding.clone());
                            assert_eq!(report.store_write, None);
                        }
                        other => panic!("unbound/cleared view must be Unbound, got {other:?}"),
                    }
                }
                (None, Some(code)) => {
                    assert!(matches!(
                        class,
                        ViewReadClass::SettingUnreadable(error) if error.code == code
                    ));
                    match view {
                        ViewBindingOutcome::SettingUnreadable(report) => {
                            assert_eq!(report.report.status, Completeness::Error);
                            assert_eq!(report.report.binding, Binding::unbound(Revision::INITIAL));
                            assert_eq!(report.report.issues[0].code, issue_code(code));
                        }
                        other => {
                            panic!("non-completed view must be SettingUnreadable, got {other:?}")
                        }
                    }
                }
                _ => unreachable!(),
            }

            // Unbind proposes Clear only for a bound binding; unbound, cleared
            // and failed reads never propose a write.
            let unbind_class = classify_unbind_read(&scope, answer.clone());
            let mut unbind = UnbindBindingSession::new();
            assert!(matches!(
                unbind.advance(UnbindBindingInput::Start(UnbindBindingStart {
                    scope: scope.clone(),
                    observed_at: Timestamp::from_millis(0),
                    page_version: PageVersion::new(PAGE_VERSION),
                })),
                UnbindBindingOutcome::ReadRequired
            ));
            let unbind_outcome = unbind.advance(UnbindBindingInput::Read(answer.clone()));
            match (&completed_binding, expected_code) {
                (Some(binding), _) if binding.wallet().is_some() => match unbind_outcome {
                    UnbindBindingOutcome::StoreRequired(proposal) => {
                        assert!(matches!(unbind_class, UnbindReadClass::Clear { .. }));
                        assert_eq!(proposal.change, BindingChange::Clear);
                        assert_eq!(proposal.expected_revision, binding.revision);
                        assert_eq!(proposal.scope, scope);
                    }
                    other => panic!("unbind of bound binding must propose Clear, got {other:?}"),
                },
                (Some(binding), _) => {
                    assert_eq!(unbind_class, UnbindReadClass::Unbound(binding.clone()));
                    match unbind_outcome {
                        UnbindBindingOutcome::Unbound(report) => {
                            assert_eq!(report.report.binding, binding.clone());
                            assert_eq!(report.report.status, Completeness::Complete);
                        }
                        other => panic!("unbound unbind must report Unbound, got {other:?}"),
                    }
                }
                (None, Some(code)) => {
                    assert!(matches!(
                        unbind_class,
                        UnbindReadClass::SettingUnreadable(err) if err.code == code
                    ));
                    match unbind_outcome {
                        UnbindBindingOutcome::WriteFailed(report) => {
                            assert_eq!(report.report.status, Completeness::Error);
                            assert_eq!(report.report.binding, Binding::unbound(Revision::INITIAL));
                            assert_eq!(report.report.issues[0].code, issue_code(code));
                        }
                        other => panic!("non-completed unbind must WriteFailed, got {other:?}"),
                    }
                }
                _ => unreachable!(),
            }

            // Bind of wallet A: same address -> Unchanged; different/absent ->
            // commit proposal or confirmation; non-completed -> failure report.
            if let ProcessResult::Completed(binding) = &answer {
                assert_eq!(
                    classify_bind_read(binding, &wallet(WALLET_A)),
                    match binding.wallet() {
                        Some(current) if current == &wallet(WALLET_A) => BindReadClass::SameAddress,
                        Some(current) => BindReadClass::DifferentAddress(current.clone()),
                        None => BindReadClass::UnboundOrCleared,
                    }
                );
            }
            let mut session = started_bind(WALLET_A);
            let outcome = session.advance(BindingTaskInput::Read(answer.clone()));
            match (&completed_binding, expected_code) {
                (Some(binding), _) if binding.wallet() == Some(&wallet(WALLET_A)) => {
                    let done = report(outcome);
                    assert_eq!(done.report.status, Completeness::Complete);
                    assert_eq!(done.report.binding, binding.clone());
                    assert_eq!(done.report.command, CommandKind::Bind);
                }
                (Some(binding), _) if binding.wallet().is_none() => {
                    let proposal = proposal(outcome);
                    assert_eq!(proposal.change, BindingChange::Set(wallet(WALLET_A)));
                    assert_eq!(proposal.expected_revision, binding.revision);
                    assert_eq!(proposal.scope, scope);
                }
                (Some(binding), _) => {
                    let pending = confirmation(outcome);
                    assert_eq!(pending.current, binding.wallet().unwrap().clone());
                    assert_eq!(pending.proposed, wallet(WALLET_A));
                    assert_eq!(pending.scope, scope);
                    let mut session = started_bind(WALLET_A);
                    let outcome = session.advance(BindingTaskInput::Read(answer.clone()));
                    assert!(matches!(
                        outcome,
                        BindingTaskOutcome::ConfirmationRequired(_)
                    ));
                    let proposal = proposal(session.advance(BindingTaskInput::Confirmation(
                        ProcessResult::Completed(ConfirmationOutcome::Confirmed),
                    )));
                    assert_eq!(proposal.expected_revision, binding.revision);
                    assert_eq!(proposal.change, BindingChange::Set(wallet(WALLET_A)));
                }
                (None, Some(code)) => {
                    let failed = report(outcome);
                    assert_eq!(failed.report.status, Completeness::Error);
                    assert_eq!(failed.report.binding, Binding::unbound(Revision::INITIAL));
                    assert_eq!(failed.report.issues[0].code, issue_code(code));
                }
                _ => unreachable!(),
            }
        }
    }
}

fn issue_code(code: SafeErrorCode) -> IssueCode {
    match code {
        SafeErrorCode::SettingCorrupt => IssueCode::SettingCorrupt,
        SafeErrorCode::SettingUnreadable => IssueCode::SettingUnreadable,
        _ => panic!("unexpected scripted read code {code:?}"),
    }
}

struct ScriptedConfirmationMachine {
    /// One slot per delivery tick; `None` models a delayed answer that has not
    /// arrived yet.
    queue: VecDeque<Option<ProcessResult<ConfirmationOutcome>>>,
}

#[test]
fn scripted_confirmation_answers_in_arbitrary_order_including_delayed() {
    let scope = scope();
    let old = Binding::bound(Revision(7), wallet(WALLET_A));
    let pending_for = |proposed: &str| -> BindingTaskSession {
        let mut session = started_bind(proposed);
        let pending = confirmation(session.advance(BindingTaskInput::Read(
            ProcessResult::Completed(old.clone()),
        )));
        assert_eq!(pending.scope, scope);
        assert_eq!(pending.current, wallet(WALLET_A));
        assert_eq!(pending.proposed, wallet(proposed));
        session
    };

    // Every confirmation answer class, including failure/refusal/undecidable
    // and cancellation, keeps the old binding; only explicit Confirmed yields
    // a revision-guarded proposal.
    let cases: Vec<(ProcessResult<ConfirmationOutcome>, Option<WalletAddress>)> = vec![
        (
            ProcessResult::Completed(ConfirmationOutcome::Confirmed),
            Some(wallet(WALLET_B)),
        ),
        (
            ProcessResult::Completed(ConfirmationOutcome::Cancelled),
            None,
        ),
        (
            ProcessResult::Completed(ConfirmationOutcome::Unconfirmed),
            None,
        ),
        (
            ProcessResult::Refused(SafeError::new(SafeErrorCode::NotConfirmed, "refused")),
            None,
        ),
        (
            ProcessResult::Unavailable(SafeError::new(
                SafeErrorCode::ContractViolation,
                "unavailable",
            )),
            None,
        ),
        (
            ProcessResult::Failed(SafeError::new(SafeErrorCode::TimedOut, "failed")),
            None,
        ),
    ];
    for (answer, expected_new_wallet) in cases {
        let mut session = pending_for(WALLET_B);
        let outcome = session.advance(BindingTaskInput::Confirmation(answer));
        match expected_new_wallet {
            Some(new_wallet) => {
                let proposal = proposal(outcome);
                assert_eq!(proposal.expected_revision, Revision(7));
                assert_eq!(proposal.scope, scope);
                assert_eq!(proposal.change, BindingChange::Set(new_wallet));
            }
            None => {
                let done = report(outcome);
                assert_eq!(done.report.status, Completeness::Complete);
                assert_eq!(done.report.command, CommandKind::Rebind);
                assert_eq!(done.report.binding, old.clone());
                assert_eq!(done.store_write, None);
            }
        }
    }

    // Out-of-order answers for several pending rebinds: a delayed answer slot
    // leaves no decision, a later answer still carries the original revision,
    // and A's binding is never overwritten or attributed to B.
    let mut double = ScriptedConfirmationMachine {
        queue: VecDeque::from(vec![
            None,
            Some(ProcessResult::Completed(ConfirmationOutcome::Cancelled)),
            None,
            Some(ProcessResult::Failed(SafeError::new(
                SafeErrorCode::TimedOut,
                "delayed confirmation failed",
            ))),
            Some(ProcessResult::Completed(ConfirmationOutcome::Confirmed)),
        ]),
    };
    let mut awaiting: VecDeque<BindingTaskSession> = VecDeque::from(vec![
        pending_for(WALLET_B),
        pending_for(WALLET_C),
        pending_for(WALLET_D),
    ]);
    let mut delivered: Vec<(usize, BindingTaskOutcome)> = Vec::new();
    let mut expected_count = 0usize;
    for tick in 0..double.queue.len() {
        match double.queue.pop_front().expect("queue length fixed") {
            None => {
                // Delayed tick: no answer arrived, so no decision advanced.
                assert_eq!(delivered.len(), expected_count);
            }
            Some(answer) => {
                let mut session = awaiting
                    .pop_front()
                    .expect("one pending rebind per delivered answer");
                expected_count += 1;
                delivered.push((
                    tick,
                    session.advance(BindingTaskInput::Confirmation(answer)),
                ));
            }
        }
    }
    assert!(awaiting.is_empty());
    assert_eq!(delivered.len(), 3);
    for (tick, outcome) in delivered {
        match tick {
            1 => {
                let done = report(outcome);
                assert_eq!(done.report.binding, old.clone());
            }
            3 => {
                let done = report(outcome);
                assert_eq!(done.report.binding, old.clone());
            }
            4 => {
                let proposal = proposal(outcome);
                assert_eq!(proposal.expected_revision, Revision(7));
                assert_eq!(proposal.change, BindingChange::Set(wallet(WALLET_D)));
            }
            other => panic!("unexpected delivered tick {other}"),
        }
    }
}

#[test]
fn resolve_wallet_machine_selects_explicit_priority_or_reads_once_without_writeback() {
    let explicit = wallet(WALLET_A);
    assert_eq!(
        judge_explicit_wallet(Some(&explicit)),
        ExplicitWalletChoice::Selected(explicit.clone())
    );
    assert_eq!(
        judge_explicit_wallet(None),
        ExplicitWalletChoice::ReadRequired
    );

    let mut explicit_session = ResolveWalletSession::new();
    let outcome = explicit_session.advance(ResolveWalletInput::Start(ResolveWalletStart {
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
    // Explicit selection never asks for a binding read and rejects a late read.
    match explicit_session.advance(ResolveWalletInput::Read(ProcessResult::Completed(
        Binding::bound(Revision(1), wallet(WALLET_B)),
    ))) {
        ResolveWalletOutcome::Failed(error) => {
            assert_eq!(error.code, SafeErrorCode::ContractViolation)
        }
        other => panic!("late explicit read must fail closed, got {other:?}"),
    }

    let bound = Binding::bound(Revision(4), wallet(WALLET_A));
    assert_eq!(
        classify_resolve_wallet_read(ProcessResult::Completed(bound.clone())),
        ResolveWalletReadClass::Selected {
            wallet: wallet(WALLET_A),
            binding: bound.clone()
        }
    );
    for binding in [
        Binding::unbound(Revision::INITIAL),
        Binding::cleared(Revision(3)),
    ] {
        assert_eq!(
            classify_resolve_wallet_read(ProcessResult::Completed(binding.clone())),
            ResolveWalletReadClass::Unbound(binding)
        );
    }
    for result in [
        ProcessResult::Refused(SafeError::new(SafeErrorCode::SettingCorrupt, "bad setting")),
        ProcessResult::Unavailable(SafeError::new(
            SafeErrorCode::SettingUnreadable,
            "unreadable",
        )),
        ProcessResult::Failed(SafeError::new(SafeErrorCode::SettingUnreadable, "failed")),
    ] {
        let error = expected_error_code(&result);
        assert!(matches!(
            classify_resolve_wallet_read(result),
            ResolveWalletReadClass::SettingUnreadable(err) if Some(err.code) == error
        ));
    }

    let mut read_session = ResolveWalletSession::new();
    assert_eq!(
        read_session.advance(ResolveWalletInput::Start(ResolveWalletStart {
            scope: scope(),
            explicit_wallet: None,
        })),
        ResolveWalletOutcome::ReadRequired
    );
    assert_eq!(
        read_session.advance(ResolveWalletInput::Read(ProcessResult::Completed(
            bound.clone()
        ))),
        ResolveWalletOutcome::Selected {
            wallet: wallet(WALLET_A),
            binding: Some(bound.clone())
        }
    );

    let mut unbound_session = ResolveWalletSession::new();
    unbound_session.advance(ResolveWalletInput::Start(ResolveWalletStart {
        scope: scope(),
        explicit_wallet: None,
    }));
    let cleared = Binding::cleared(Revision(2));
    assert_eq!(
        unbound_session.advance(ResolveWalletInput::Read(ProcessResult::Completed(
            cleared.clone()
        ))),
        ResolveWalletOutcome::Unbound(cleared)
    );

    let mut unreadable_session = ResolveWalletSession::new();
    unreadable_session.advance(ResolveWalletInput::Start(ResolveWalletStart {
        scope: scope(),
        explicit_wallet: None,
    }));
    let error = SafeError::new(SafeErrorCode::SettingCorrupt, "bad setting");
    assert_eq!(
        unreadable_session.advance(ResolveWalletInput::Read(ProcessResult::Refused(
            error.clone()
        ))),
        ResolveWalletOutcome::SettingUnreadable(error)
    );

    // Repeated Start and out-of-order Read reject without a second read or write.
    let mut repeated = ResolveWalletSession::new();
    repeated.advance(ResolveWalletInput::Start(ResolveWalletStart {
        scope: scope(),
        explicit_wallet: Some(explicit),
    }));
    match repeated.advance(ResolveWalletInput::Start(ResolveWalletStart {
        scope: scope(),
        explicit_wallet: None,
    })) {
        ResolveWalletOutcome::Failed(error) => {
            assert_eq!(error.code, SafeErrorCode::ContractViolation)
        }
        other => panic!("repeated resolve Start must fail closed, got {other:?}"),
    }
    let mut premature = ResolveWalletSession::new();
    assert!(matches!(
        premature.advance(ResolveWalletInput::Read(ProcessResult::Completed(bound))),
        ResolveWalletOutcome::Failed(error) if error.code == SafeErrorCode::ContractViolation
    ));
}
