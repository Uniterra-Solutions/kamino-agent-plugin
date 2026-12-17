//! Component-position tests for the binding task state machine.
//!
//! The declared `binding_flow` machine is walked exhaustively within a finite
//! depth, then driven through scripted test-double machines that hand out read
//! and confirmation answers in arbitrary order, including success,
//! failure/refusal, undecidable (non-committing) and delayed answers. Tests
//! assert only on outward answers (`BindingDecision`) and their declared
//! answer class, never on lower-layer internal fields.

mod support;

use std::collections::VecDeque;

use kamino_agent_component_wallet_binding::binding::{
    BindingDecision, BindingIntent, PendingRebind, answer_confirmation, binding_flow,
    decide_binding, parse_public_address,
};
use kamino_agent_data::contracts::{BindingChange, ConfirmationOutcome, ProcessResult};
use kamino_agent_data::shapes::*;
use kamino_agent_kernel::{MachineSpec, validate_machine};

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

fn state_from_spec(name: &str) -> binding_flow::State {
    binding_flow::State::ALL
        .iter()
        .copied()
        .find(|state| state.name() == name)
        .unwrap_or_else(|| panic!("unknown binding state {name}"))
}

fn event_from_spec(name: &str) -> binding_flow::Event {
    binding_flow::Event::ALL
        .iter()
        .copied()
        .find(|event| event.name() == name)
        .unwrap_or_else(|| panic!("unknown binding event {name}"))
}

fn walk_binding_machine() -> support::WalkReport {
    let spec: &MachineSpec = &binding_flow::SPEC;
    let declared: Vec<(
        binding_flow::State,
        binding_flow::Event,
        binding_flow::State,
    )> = spec
        .transitions
        .iter()
        .map(|transition| {
            (
                state_from_spec(transition.from),
                event_from_spec(transition.event),
                state_from_spec(transition.target),
            )
        })
        .collect();
    support::walk_machine(
        state_from_spec(spec.initial),
        binding_flow::State::ALL,
        spec.terminal,
        binding_flow::Event::ALL,
        &declared,
        |state| state.name(),
        |event| event.name(),
        |state, event| state.step(event),
        16,
    )
}

#[test]
fn binding_flow_is_bounded_exhaustively_reachable() {
    assert_eq!(validate_machine(&binding_flow::SPEC), Ok(()));
    let report = walk_binding_machine();

    let expected_states: std::collections::BTreeSet<String> = binding_flow::State::ALL
        .iter()
        .map(|state| state.name().to_string())
        .collect();
    assert_eq!(report.reachable_states, expected_states);

    let declared_edges: std::collections::BTreeSet<(String, String, String)> = binding_flow::SPEC
        .transitions
        .iter()
        .map(|transition| {
            (
                transition.from.to_string(),
                transition.event.to_string(),
                transition.target.to_string(),
            )
        })
        .collect();
    assert_eq!(report.reachable_edges, declared_edges);
    assert!(report.paths > 0);

    // Every non-terminal state accepts at least one declared event; every
    // terminal state has no outgoing edge. The walker already checked the
    // latter at every step, this checks the former for all reachable states.
    for state in binding_flow::State::ALL {
        let has_outgoing = binding_flow::Event::ALL
            .iter()
            .any(|event| state.step(*event).is_some());
        let is_terminal = binding_flow::SPEC.terminal.contains(&state.name());
        assert_eq!(
            has_outgoing,
            !is_terminal,
            "state {} terminal={is_terminal} outgoing={has_outgoing}",
            state.name()
        );
    }
}

#[test]
fn binding_flow_golden_paths_cover_every_answer_class() {
    use binding_flow::{Event, State};

    fn assert_steps(steps: &[(State, Event, State)]) {
        for (from, event, to) in steps {
            assert_eq!(
                from.step(*event),
                Some(*to),
                "golden step {} --{}--> {}",
                from.name(),
                event.name(),
                to.name()
            );
        }
    }

    assert_steps(&[
        (State::CheckInput, Event::InputRejected, State::Rejected),
        (State::CheckInput, Event::InputValid, State::ReadBinding),
        (
            State::ReadBinding,
            Event::BindingUnreadable,
            State::SettingError,
        ),
        (State::ReadBinding, Event::BindingCurrent, State::Current),
        (
            State::ReadBinding,
            Event::BindingClearedOrAbsent,
            State::SubmitProposal,
        ),
        (
            State::ReadBinding,
            Event::BindingDifferent,
            State::AwaitConfirmation,
        ),
        (State::ViewReadBinding, Event::BindingViewed, State::Current),
        (
            State::UnbindReadBinding,
            Event::UnbindBound,
            State::SubmitProposal,
        ),
        (
            State::UnbindReadBinding,
            Event::UnbindAlreadyUnbound,
            State::Current,
        ),
        (
            State::AwaitConfirmation,
            Event::Confirmed,
            State::SubmitProposal,
        ),
        (State::AwaitConfirmation, Event::Cancelled, State::Current),
        (State::AwaitConfirmation, Event::Unconfirmed, State::Current),
        (
            State::AwaitConfirmation,
            Event::ConfirmationRefused,
            State::Current,
        ),
        (
            State::AwaitConfirmation,
            Event::ConfirmationUnavailable,
            State::Current,
        ),
        (
            State::AwaitConfirmation,
            Event::ConfirmationFailed,
            State::Current,
        ),
    ]);

    // Invalid input is refused through the public validation entry point and
    // never produces a binding answer.
    let refused = parse_public_address("[1,2,3,4]".to_string());
    assert!(matches!(refused, ProcessResult::Refused(_)));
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

            // View always lands on Current for a completed read and SettingError
            // for any non-completed answer class.
            let view = decide_binding(scope.clone(), BindingIntent::View, answer.clone());
            match (&completed_binding, expected_code) {
                (Some(binding), _) => {
                    assert_eq!(view, BindingDecision::Current(binding.clone()));
                    assert_eq!(view.machine_state(), binding_flow::State::Current);
                }
                (None, Some(code)) => match view {
                    BindingDecision::SettingError(err) => assert_eq!(err.code, code),
                    other => panic!("non-completed read must be SettingError, got {other:?}"),
                },
                _ => unreachable!(),
            }

            // Unbind proposes Clear only for a bound binding; unbound, cleared
            // and failed reads never propose a write.
            let unbind = decide_binding(scope.clone(), BindingIntent::Unbind, answer.clone());
            match (&completed_binding, expected_code) {
                (Some(binding), _) if binding.wallet().is_some() => match unbind {
                    BindingDecision::SubmitProposal(proposal) => {
                        assert_eq!(proposal.change, BindingChange::Clear);
                        assert_eq!(proposal.expected_revision, binding.revision);
                        assert_eq!(proposal.scope, scope);
                    }
                    other => panic!("unbind of bound binding must propose Clear, got {other:?}"),
                },
                (Some(binding), _) => {
                    assert_eq!(unbind, BindingDecision::Current(binding.clone()));
                }
                (None, Some(code)) => match unbind {
                    BindingDecision::SettingError(err) => assert_eq!(err.code, code),
                    other => panic!("non-completed read must be SettingError, got {other:?}"),
                },
                _ => unreachable!(),
            }

            // Bind of wallet A: same address -> Current; different/absent ->
            // proposal or confirmation; non-completed -> SettingError.
            let bind_a = decide_binding(
                scope.clone(),
                BindingIntent::Bind(wallet(WALLET_A)),
                answer.clone(),
            );
            match (&completed_binding, expected_code) {
                (Some(binding), _) if binding.wallet() == Some(&wallet(WALLET_A)) => {
                    assert_eq!(bind_a, BindingDecision::Current(binding.clone()));
                }
                (Some(binding), _) if binding.wallet().is_none() => match bind_a {
                    BindingDecision::SubmitProposal(proposal) => {
                        assert_eq!(proposal.change, BindingChange::Set(wallet(WALLET_A)));
                        assert_eq!(proposal.expected_revision, binding.revision);
                    }
                    other => panic!("bind of unbound/cleared must propose Set, got {other:?}"),
                },
                (Some(binding), _) => match bind_a {
                    BindingDecision::AwaitConfirmation(pending) => {
                        assert_eq!(
                            pending.confirmation.current,
                            binding.wallet().unwrap().clone()
                        );
                        assert_eq!(pending.confirmation.proposed, wallet(WALLET_A));
                        assert_eq!(pending.expected_revision, binding.revision);
                    }
                    other => {
                        panic!("bind of different address must await confirmation, got {other:?}")
                    }
                },
                (None, Some(code)) => match bind_a {
                    BindingDecision::SettingError(err) => assert_eq!(err.code, code),
                    other => panic!("non-completed read must be SettingError, got {other:?}"),
                },
                _ => unreachable!(),
            }
        }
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
    let pending_for = |proposed: &str| -> PendingRebind {
        let decision = decide_binding(
            scope.clone(),
            BindingIntent::Bind(wallet(proposed)),
            ProcessResult::Completed(old.clone()),
        );
        match decision {
            BindingDecision::AwaitConfirmation(pending) => pending,
            other => panic!("expected pending confirmation, got {other:?}"),
        }
    };
    let pending_b = pending_for(WALLET_B);
    let pending_c = pending_for(WALLET_C);
    let pending_d = pending_for(WALLET_D);
    assert_eq!(
        decide_binding(
            scope.clone(),
            BindingIntent::Bind(wallet(WALLET_B)),
            ProcessResult::Completed(old.clone()),
        )
        .machine_state(),
        binding_flow::State::AwaitConfirmation
    );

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
        let decision = answer_confirmation(&pending_b, answer);
        match expected_new_wallet {
            Some(new_wallet) => match decision {
                BindingDecision::SubmitProposal(proposal) => {
                    assert_eq!(proposal.expected_revision, Revision(7));
                    assert_eq!(proposal.scope, scope);
                    assert_eq!(proposal.change, BindingChange::Set(new_wallet));
                }
                other => panic!("confirmed answer must propose, got {other:?}"),
            },
            None => {
                assert_eq!(decision, BindingDecision::Current(old.clone()));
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
    let mut awaiting: VecDeque<&PendingRebind> =
        VecDeque::from(vec![&pending_b, &pending_c, &pending_d]);
    let mut delivered: Vec<(usize, BindingDecision)> = Vec::new();
    let mut expected_count = 0usize;
    for tick in 0..double.queue.len() {
        match double.queue.pop_front().expect("queue length fixed") {
            None => {
                // Delayed tick: no answer arrived, so no decision advanced.
                assert_eq!(delivered.len(), expected_count);
            }
            Some(answer) => {
                let pending = awaiting
                    .pop_front()
                    .expect("one pending rebind per delivered answer");
                expected_count += 1;
                delivered.push((tick, answer_confirmation(pending, answer)));
            }
        }
    }
    assert!(awaiting.is_empty());
    assert_eq!(delivered.len(), 3);
    for (tick, decision) in delivered {
        match tick {
            1 => assert_eq!(decision, BindingDecision::Current(old.clone())),
            3 => assert_eq!(decision, BindingDecision::Current(old.clone())),
            4 => match decision {
                BindingDecision::SubmitProposal(proposal) => {
                    assert_eq!(proposal.expected_revision, Revision(7));
                    assert_eq!(proposal.change, BindingChange::Set(wallet(WALLET_D)));
                }
                other => panic!("late confirmed answer must propose old revision, got {other:?}"),
            },
            other => panic!("unexpected delivered tick {other}"),
        }
    }

    // PendingRebind::answer follows the same table for the direct outcomes.
    assert_eq!(
        pending_b.answer(ConfirmationOutcome::Cancelled),
        BindingDecision::Current(old.clone())
    );
    assert_eq!(
        pending_b.answer(ConfirmationOutcome::Unconfirmed),
        BindingDecision::Current(old.clone())
    );
    let confirmed = pending_b.answer(ConfirmationOutcome::Confirmed);
    assert!(matches!(confirmed, BindingDecision::SubmitProposal(_)));
}
