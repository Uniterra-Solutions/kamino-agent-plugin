//! Binding component: pure predicates, validation, binding decisions,
//! confirmation and frozen query targets.
//!
//! The component never reads or writes files. It consumes validated inputs and
//! the Host-injected result of the shared-setting read task, then either
//! returns the current single binding or hands back a revision-guarded
//! [`ConditionalWriteProposal`] for the Host to pass to the exclusive store
//! task. Unknown, corrupt or unreadable settings never become "unbound".
//!
//! Every binding decision advances through the declared [`binding_flow`] table
//! and no destination state is computed outside that table.

use crate::address::validate_address_candidate;
use kamino_agent_data::contracts::{
    AddressCandidate, BindingChange, ConditionalWriteProposal, ConfirmationOutcome, ProcessResult,
    RebindConfirmation,
};
use kamino_agent_data::shapes::*;

/// Whether the binding currently holds a verified public address.
pub(crate) fn binding_is_bound(binding: &Binding) -> bool {
    matches!(binding.state, BindingState::Bound(_))
}

/// Whether the binding is unbound or explicitly cleared.
#[cfg(test)]
fn binding_is_unbound(binding: &Binding) -> bool {
    !binding_is_bound(binding)
}

kamino_agent_kernel::machine! {
    /// Binding task stages shared with the Host table.
    ///
    /// Intent reaches the read stage explicitly: binding input validation uses
    /// `CheckInput`, viewing binds to `ViewReadBinding`, unbinding binds to
    /// `UnbindReadBinding`, and binding/rebinding uses `ReadBinding`. Every
    /// answer class, including failed or refused confirmation answers, has a
    /// declared cell instead of a branch outside the table.
    pub binding_flow {
        initial: CheckInput;
        states {
            CheckInput, ReadBinding, ViewReadBinding, UnbindReadBinding,
            AwaitConfirmation
        }
        terminal { Rejected, SettingError, Current, SubmitProposal }
        events {
            InputRejected, InputValid, ViewRequested, UnbindRequested,
            BindingUnreadable, BindingCurrent, BindingClearedOrAbsent,
            BindingDifferent, BindingViewed, UnbindBound, UnbindAlreadyUnbound,
            Confirmed, Cancelled, Unconfirmed, ConfirmationRefused,
            ConfirmationUnavailable, ConfirmationFailed
        }
        open {
            CheckInput, ReadBinding, ViewReadBinding, UnbindReadBinding,
            AwaitConfirmation
        }
        transitions {
            CheckInput {
                InputRejected => Rejected,
                InputValid => ReadBinding,
                ViewRequested => ViewReadBinding,
                UnbindRequested => UnbindReadBinding,
            }
            ReadBinding {
                BindingUnreadable => SettingError,
                BindingCurrent => Current,
                BindingClearedOrAbsent => SubmitProposal,
                BindingDifferent => AwaitConfirmation,
            }
            ViewReadBinding {
                BindingUnreadable => SettingError,
                BindingViewed => Current,
            }
            UnbindReadBinding {
                BindingUnreadable => SettingError,
                UnbindBound => SubmitProposal,
                UnbindAlreadyUnbound => Current,
            }
            AwaitConfirmation {
                Confirmed => SubmitProposal,
                Cancelled => Current,
                Unconfirmed => Current,
                ConfirmationRefused => Current,
                ConfirmationUnavailable => Current,
                ConfirmationFailed => Current,
            }
        }
    }
}

fn advance(state: binding_flow::State, event: binding_flow::Event) -> binding_flow::State {
    state
        .step(event)
        .expect("binding_flow declares every used transition cell")
}

enum DecisionPayload {
    Error(SafeError),
    Binding(Binding),
    Proposal(ConditionalWriteProposal),
    Pending(PendingRebind),
}

fn finish_binding(state: binding_flow::State, payload: DecisionPayload) -> BindingDecision {
    match (state, payload) {
        (binding_flow::State::Rejected, DecisionPayload::Error(error)) => {
            BindingDecision::Rejected(error)
        }
        (binding_flow::State::SettingError, DecisionPayload::Error(error)) => {
            BindingDecision::SettingError(error)
        }
        (binding_flow::State::Current, DecisionPayload::Binding(binding)) => {
            BindingDecision::Current(binding)
        }
        (binding_flow::State::SubmitProposal, DecisionPayload::Proposal(proposal)) => {
            BindingDecision::SubmitProposal(proposal)
        }
        (binding_flow::State::AwaitConfirmation, DecisionPayload::Pending(pending)) => {
            BindingDecision::AwaitConfirmation(pending)
        }
        (state, _) => {
            unreachable!("binding_flow state {state:?} does not match its answer payload")
        }
    }
}

/// Validate external address text through the single public-address
/// constructor. Rejection text is fixed and never repeats the candidate.
pub(crate) fn validate_public_address(candidate: AddressCandidate) -> ProcessResult<WalletAddress> {
    match validate_address_candidate(&candidate) {
        Ok(wallet) => match advance(
            binding_flow::State::CheckInput,
            binding_flow::Event::InputValid,
        ) {
            binding_flow::State::ReadBinding => ProcessResult::Completed(wallet),
            other => unreachable!("input validation transition landed in {other:?}"),
        },
        Err(error) => match advance(
            binding_flow::State::CheckInput,
            binding_flow::Event::InputRejected,
        ) {
            binding_flow::State::Rejected => ProcessResult::Refused(SafeError::new(
                SafeErrorCode::InvalidInput,
                error.to_string(),
            )),
            other => unreachable!("input rejection transition landed in {other:?}"),
        },
    }
}

/// Single entry point for raw external address input.
#[cfg(test)]
pub(crate) fn parse_public_address(raw: String) -> ProcessResult<WalletAddress> {
    validate_public_address(AddressCandidate::from_input(raw))
}

/// What the caller asked the binding task to do after input validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum BindingIntent {
    View,
    Bind(WalletAddress),
    Unbind,
}

/// A verified rebind waiting for explicit confirmation. The old revision is
/// retained so a stale confirmation can only produce a proposal that the store
/// will reject as a conflict if a newer write landed in the meantime.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PendingRebind {
    pub(crate) confirmation: RebindConfirmation,
    pub(crate) expected_revision: Revision,
}

impl PendingRebind {
    /// Proposal produced only after explicit confirmation.
    fn proposal(&self) -> ConditionalWriteProposal {
        ConditionalWriteProposal {
            scope: self.confirmation.scope.clone(),
            expected_revision: self.expected_revision,
            change: BindingChange::Set(self.confirmation.proposed.clone()),
        }
    }

    /// Cancellation, no answer and non-interactive unconfirmed all keep the
    /// current value and produce no write proposal.
    #[cfg(test)]
    pub(crate) fn answer(&self, outcome: ConfirmationOutcome) -> BindingDecision {
        let event = match outcome {
            ConfirmationOutcome::Confirmed => binding_flow::Event::Confirmed,
            ConfirmationOutcome::Cancelled => binding_flow::Event::Cancelled,
            ConfirmationOutcome::Unconfirmed => binding_flow::Event::Unconfirmed,
        };
        confirmation_decision(self, event)
    }
}

/// Terminal answer of the binding component for one invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum BindingDecision {
    Rejected(SafeError),
    SettingError(SafeError),
    Current(Binding),
    AwaitConfirmation(PendingRebind),
    SubmitProposal(ConditionalWriteProposal),
}

impl BindingDecision {
    /// Declared stage/terminal state corresponding to this answer.
    #[cfg(test)]
    pub(crate) fn machine_state(&self) -> binding_flow::State {
        match self {
            BindingDecision::Rejected(_) => binding_flow::State::Rejected,
            BindingDecision::SettingError(_) => binding_flow::State::SettingError,
            BindingDecision::Current(_) => binding_flow::State::Current,
            BindingDecision::AwaitConfirmation(_) => binding_flow::State::AwaitConfirmation,
            BindingDecision::SubmitProposal(_) => binding_flow::State::SubmitProposal,
        }
    }
}

/// Decide the next step from the injected read result. A failed read is a
/// setting error, never an unbound setting.
pub(crate) fn decide_binding(
    scope: Scope,
    intent: BindingIntent,
    read_result: ProcessResult<Binding>,
) -> BindingDecision {
    let read_state = match &intent {
        BindingIntent::View => advance(
            binding_flow::State::CheckInput,
            binding_flow::Event::ViewRequested,
        ),
        BindingIntent::Unbind => advance(
            binding_flow::State::CheckInput,
            binding_flow::Event::UnbindRequested,
        ),
        BindingIntent::Bind(_) => advance(
            binding_flow::State::CheckInput,
            binding_flow::Event::InputValid,
        ),
    };
    let binding = match read_result {
        ProcessResult::Completed(binding) => binding,
        ProcessResult::Refused(error)
        | ProcessResult::Unavailable(error)
        | ProcessResult::Failed(error) => {
            let state = advance(read_state, binding_flow::Event::BindingUnreadable);
            return finish_binding(state, DecisionPayload::Error(error));
        }
    };

    match intent {
        BindingIntent::View => {
            let state = advance(read_state, binding_flow::Event::BindingViewed);
            finish_binding(state, DecisionPayload::Binding(binding))
        }
        BindingIntent::Unbind => {
            if binding_is_bound(&binding) {
                let proposal = ConditionalWriteProposal {
                    scope,
                    expected_revision: binding.revision,
                    change: BindingChange::Clear,
                };
                let state = advance(read_state, binding_flow::Event::UnbindBound);
                finish_binding(state, DecisionPayload::Proposal(proposal))
            } else {
                let state = advance(read_state, binding_flow::Event::UnbindAlreadyUnbound);
                finish_binding(state, DecisionPayload::Binding(binding))
            }
        }
        BindingIntent::Bind(proposed) => match binding.wallet() {
            Some(current) if *current == proposed => {
                let state = advance(read_state, binding_flow::Event::BindingCurrent);
                finish_binding(state, DecisionPayload::Binding(binding))
            }
            Some(current) => {
                let pending = PendingRebind {
                    confirmation: RebindConfirmation {
                        scope,
                        current: current.clone(),
                        proposed,
                    },
                    expected_revision: binding.revision,
                };
                let state = advance(read_state, binding_flow::Event::BindingDifferent);
                finish_binding(state, DecisionPayload::Pending(pending))
            }
            None => {
                let proposal = ConditionalWriteProposal {
                    scope,
                    expected_revision: binding.revision,
                    change: BindingChange::Set(proposed),
                };
                let state = advance(read_state, binding_flow::Event::BindingClearedOrAbsent);
                finish_binding(state, DecisionPayload::Proposal(proposal))
            }
        },
    }
}

fn confirmation_decision(pending: &PendingRebind, event: binding_flow::Event) -> BindingDecision {
    let state = advance(binding_flow::State::AwaitConfirmation, event);
    match state {
        binding_flow::State::SubmitProposal => BindingDecision::SubmitProposal(pending.proposal()),
        binding_flow::State::Current => BindingDecision::Current(Binding::bound(
            pending.expected_revision,
            pending.confirmation.current.clone(),
        )),
        other => {
            unreachable!("confirmation transition landed in undeclared answer state {other:?}")
        }
    }
}

/// Consume the confirmation task result. Only a completed explicit
/// `Confirmed` answer yields a proposal; every other answer keeps the old
/// value.
pub(crate) fn answer_confirmation(
    pending: &PendingRebind,
    result: ProcessResult<ConfirmationOutcome>,
) -> BindingDecision {
    let event = match result {
        ProcessResult::Completed(ConfirmationOutcome::Confirmed) => binding_flow::Event::Confirmed,
        ProcessResult::Completed(ConfirmationOutcome::Cancelled) => binding_flow::Event::Cancelled,
        ProcessResult::Completed(ConfirmationOutcome::Unconfirmed) => {
            binding_flow::Event::Unconfirmed
        }
        ProcessResult::Refused(_) => binding_flow::Event::ConfirmationRefused,
        ProcessResult::Unavailable(_) => binding_flow::Event::ConfirmationUnavailable,
        ProcessResult::Failed(_) => binding_flow::Event::ConfirmationFailed,
    };
    confirmation_decision(pending, event)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kamino_agent_data::shapes::{Revision, WalletAddress};

    const WALLET_A: &str = "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a";

    #[test]
    fn bound_unbound_and_cleared_are_distinguished() {
        let wallet = WalletAddress::parse(WALLET_A).unwrap();
        let bound = Binding::bound(Revision(1), wallet);
        let unbound = Binding::unbound(Revision(0));
        let cleared = Binding::cleared(Revision(2));
        assert!(binding_is_bound(&bound));
        assert!(!binding_is_unbound(&bound));
        assert!(binding_is_unbound(&unbound));
        assert!(!binding_is_bound(&unbound));
        assert!(binding_is_unbound(&cleared));
        assert!(!binding_is_bound(&cleared));
    }

    #[test]
    fn public_address_validation_maps_success_and_rejection_classes() {
        let valid = AddressCandidate::from_input(WALLET_A.to_string());
        match validate_public_address(valid) {
            ProcessResult::Completed(wallet) => assert_eq!(wallet.as_str(), WALLET_A),
            other => panic!("valid candidate must complete, got {other:?}"),
        }

        for raw in ["", " ", "0OIl", "[1,2,3,4]"] {
            let candidate = AddressCandidate::from_input(raw.to_string());
            match validate_public_address(candidate) {
                ProcessResult::Refused(error) => {
                    assert_eq!(
                        error.code,
                        kamino_agent_data::shapes::SafeErrorCode::InvalidInput
                    );
                }
                other => panic!("invalid candidate must be refused, got {other:?}"),
            }
            match parse_public_address(raw.to_string()) {
                ProcessResult::Refused(error) => {
                    assert_eq!(
                        error.code,
                        kamino_agent_data::shapes::SafeErrorCode::InvalidInput
                    );
                }
                other => panic!("invalid raw input must be refused, got {other:?}"),
            }
        }
    }
}
