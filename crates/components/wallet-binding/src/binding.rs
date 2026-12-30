//! Binding component: pure predicates, validation, binding decisions,
//! confirmation and frozen query targets.
//!
//! The component never reads or writes files. It consumes validated inputs and
//! the Host-injected result of the shared-setting read task, then either
//! returns the current single binding or hands back a revision-guarded
//! [`ConditionalWriteProposal`] for the Host to pass to the exclusive store
//! task. Unknown, corrupt or unreadable settings never become "unbound".
//!
//! The Bind operation advances only through the closed [`bind_flow`] table and
//! collects its typed results in the terminations `Bound`, `Unchanged`,
//! `Declined`, `InvalidInput`, `StaleRevision` and `WriteFailed`. The View
//! operation advances only through the closed read-only [`view_flow`] table
//! with terminals `Found`, `Unbound` and `SettingUnreadable`; it has no write
//! or commit permit. The shared [`binding_flow`] table keeps the Unbind read
//! decision (and the frozen generic read stages) until Unbind moves to its own
//! machine; it has no open states either.

use uniclaviger_data::contracts::{BindingChange, ConditionalWriteProposal, ProcessResult};
use uniclaviger_data::shapes::*;

/// Whether the binding currently holds a verified public address.
pub(crate) fn binding_is_bound(binding: &Binding) -> bool {
    matches!(binding.state, BindingState::Bound(_))
}

/// Whether the binding is unbound or explicitly cleared.
#[cfg(test)]
fn binding_is_unbound(binding: &Binding) -> bool {
    !binding_is_bound(binding)
}

uniclaviger_kernel::machine! {
    /// Shared read-decision stages retained for Unbind and the frozen generic
    /// sequence fixture. View has its own closed [`view_flow`] machine and
    /// never enters this table. Every cell is declared or explicitly rejected;
    /// there are no open states.
    pub binding_flow {
        initial: CheckInput;
        states {
            CheckInput, ReadBinding, UnbindReadBinding, AwaitConfirmation
        }
        terminal { Rejected, SettingError, Current, SubmitProposal }
        events {
            InputRejected, InputValid, UnbindRequested,
            BindingUnreadable, BindingCurrent, BindingClearedOrAbsent,
            BindingDifferent, UnbindBound, UnbindAlreadyUnbound,
            Confirmed, Cancelled, Unconfirmed, ConfirmationRefused,
            ConfirmationUnavailable, ConfirmationFailed
        }
        open {}
        transitions {
            CheckInput {
                InputRejected => Rejected,
                InputValid => ReadBinding,
                UnbindRequested => UnbindReadBinding,
            }
            ReadBinding {
                BindingUnreadable => SettingError,
                BindingCurrent => Current,
                BindingClearedOrAbsent => SubmitProposal,
                BindingDifferent => AwaitConfirmation,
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
        reject {
            CheckInput { BindingUnreadable, BindingCurrent, BindingClearedOrAbsent, BindingDifferent, UnbindBound, UnbindAlreadyUnbound, Confirmed, Cancelled, Unconfirmed, ConfirmationRefused, ConfirmationUnavailable, ConfirmationFailed }
            ReadBinding { InputRejected, InputValid, UnbindRequested, UnbindBound, UnbindAlreadyUnbound, Confirmed, Cancelled, Unconfirmed, ConfirmationRefused, ConfirmationUnavailable, ConfirmationFailed }
            UnbindReadBinding { InputRejected, InputValid, UnbindRequested, BindingCurrent, BindingClearedOrAbsent, BindingDifferent, Confirmed, Cancelled, Unconfirmed, ConfirmationRefused, ConfirmationUnavailable, ConfirmationFailed }
            AwaitConfirmation { InputRejected, InputValid, UnbindRequested, BindingUnreadable, BindingCurrent, BindingClearedOrAbsent, BindingDifferent, UnbindBound, UnbindAlreadyUnbound }
        }
    }
}

uniclaviger_kernel::machine! {
    /// Bind operation machine:
    /// Input -> Validate -> Read -> (Confirm) -> Commit -> (Reread).
    ///
    /// Every non-terminal state answers every event with either a declared
    /// transition or an explicit reject returning `None`; the terminals are
    /// the typed results `Bound`, `Unchanged`, `Declined`, `InvalidInput`,
    /// `StaleRevision` and `WriteFailed` and have no outgoing cell.
    pub bind_flow {
        initial: Input;
        states { Input, Validate, Read, Confirm, Commit, Reread }
        terminal { Bound, Unchanged, Declined, InvalidInput, StaleRevision, WriteFailed }
        events {
            Start, AddressInputCompleted, AddressInputFailed,
            ValidationSucceeded, ValidationRefused, ValidationFailed,
            ReadSameAddress, ReadUnboundOrCleared, ReadDifferentAddress,
            ReadFailed, Confirmed, Declined, StoreApplied, StoreConflict,
            StoreUncertain, StoreNotSubmitted, StaleRereadSettled,
            UncertainRereadSettled
        }
        open {}
        transitions {
            Input {
                Start => Input,
                AddressInputCompleted => Validate,
                AddressInputFailed => InvalidInput,
            }
            Validate {
                ValidationSucceeded => Read,
                ValidationRefused => InvalidInput,
                ValidationFailed => WriteFailed,
            }
            Read {
                ReadSameAddress => Unchanged,
                ReadUnboundOrCleared => Commit,
                ReadDifferentAddress => Confirm,
                ReadFailed => WriteFailed,
            }
            Confirm {
                Confirmed => Commit,
                Declined => Declined,
            }
            Commit {
                StoreApplied => Bound,
                StoreConflict => Reread,
                StoreUncertain => Reread,
                StoreNotSubmitted => WriteFailed,
            }
            Reread {
                StaleRereadSettled => StaleRevision,
                UncertainRereadSettled => WriteFailed,
            }
        }
        reject {
            Input { ValidationSucceeded, ValidationRefused, ValidationFailed, ReadSameAddress, ReadUnboundOrCleared, ReadDifferentAddress, ReadFailed, Confirmed, Declined, StoreApplied, StoreConflict, StoreUncertain, StoreNotSubmitted, StaleRereadSettled, UncertainRereadSettled }
            Validate { Start, AddressInputCompleted, AddressInputFailed, ReadSameAddress, ReadUnboundOrCleared, ReadDifferentAddress, ReadFailed, Confirmed, Declined, StoreApplied, StoreConflict, StoreUncertain, StoreNotSubmitted, StaleRereadSettled, UncertainRereadSettled }
            Read { Start, AddressInputCompleted, AddressInputFailed, ValidationSucceeded, ValidationRefused, ValidationFailed, Confirmed, Declined, StoreApplied, StoreConflict, StoreUncertain, StoreNotSubmitted, StaleRereadSettled, UncertainRereadSettled }
            Confirm { Start, AddressInputCompleted, AddressInputFailed, ValidationSucceeded, ValidationRefused, ValidationFailed, ReadSameAddress, ReadUnboundOrCleared, ReadDifferentAddress, ReadFailed, StoreApplied, StoreConflict, StoreUncertain, StoreNotSubmitted, StaleRereadSettled, UncertainRereadSettled }
            Commit { Start, AddressInputCompleted, AddressInputFailed, ValidationSucceeded, ValidationRefused, ValidationFailed, ReadSameAddress, ReadUnboundOrCleared, ReadDifferentAddress, ReadFailed, Confirmed, Declined, StaleRereadSettled, UncertainRereadSettled }
            Reread { Start, AddressInputCompleted, AddressInputFailed, ValidationSucceeded, ValidationRefused, ValidationFailed, ReadSameAddress, ReadUnboundOrCleared, ReadDifferentAddress, ReadFailed, Confirmed, Declined, StoreApplied, StoreConflict, StoreUncertain, StoreNotSubmitted }
        }
    }
}

uniclaviger_kernel::machine! {
    /// View operation machine: Requested -> Read -> Found / Unbound /
    /// SettingUnreadable.
    ///
    /// View has one Read permit and no write or commit permit. Every cell of
    /// the only non-terminal state is either a declared transition or an
    /// explicit reject; the terminals have no outgoing cell.
    pub view_flow {
        initial: Requested;
        states { Requested, Read }
        terminal { Found, Unbound, SettingUnreadable }
        events { Start, ReadFound, ReadUnbound, ReadFailed }
        open {}
        transitions {
            Requested {
                Start => Read,
            }
            Read {
                ReadFound => Found,
                ReadUnbound => Unbound,
                ReadFailed => SettingUnreadable,
            }
        }
        reject {
            Requested { ReadFound, ReadUnbound, ReadFailed }
            Read { Start }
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
        (state, _) => {
            unreachable!("binding_flow state {state:?} does not match its answer payload")
        }
    }
}

/// What the caller asked the shared binding read decision to do. Bind and
/// View are owned by their closed [`bind_flow`] and [`view_flow`] machines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum BindingIntent {
    Unbind,
}

/// Terminal answer of the shared binding decision for View/Unbind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum BindingDecision {
    Rejected(SafeError),
    SettingError(SafeError),
    Current(Binding),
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
            BindingDecision::SubmitProposal(_) => binding_flow::State::SubmitProposal,
        }
    }
}

/// Declared next-state answer for one completed Bind read in the owner's pure
/// judgement: same address is unchanged, absent/cleared commits a set
/// proposal, a different address waits for explicit consent, and any
/// non-completed read fails without writing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum BindReadClass {
    SameAddress,
    UnboundOrCleared,
    DifferentAddress(WalletAddress),
}

/// Private pure Bind read judgement. The session only maps the returned class
/// to the declared [`bind_flow`] event.
pub(crate) fn classify_bind_read(binding: &Binding, proposed: &WalletAddress) -> BindReadClass {
    match binding.wallet() {
        Some(current) if current == proposed => BindReadClass::SameAddress,
        Some(current) => BindReadClass::DifferentAddress(current.clone()),
        None => BindReadClass::UnboundOrCleared,
    }
}

/// Pure read judgement of the View operation. A completed read is Found when
/// it carries a bound public address and Unbound when the scope has no bound
/// address (including an explicitly cleared scope); any non-completed read is
/// SettingUnreadable and never becomes an unbound setting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ViewReadClass {
    Found(Binding),
    Unbound(Binding),
    SettingUnreadable(SafeError),
}

/// Private pure View read judgement. The session only maps the returned class
/// to the declared [`view_flow`] event and displayable report facts.
pub(crate) fn classify_view_read(result: ProcessResult<Binding>) -> ViewReadClass {
    match result {
        ProcessResult::Completed(binding) if binding_is_bound(&binding) => {
            ViewReadClass::Found(binding)
        }
        ProcessResult::Completed(binding) => ViewReadClass::Unbound(binding),
        ProcessResult::Refused(error)
        | ProcessResult::Unavailable(error)
        | ProcessResult::Failed(error) => ViewReadClass::SettingUnreadable(error),
    }
}

/// Decide the next step from the injected read result for Unbind. A failed
/// read is a setting error, never an unbound setting.
pub(crate) fn decide_binding(
    scope: Scope,
    intent: BindingIntent,
    read_result: ProcessResult<Binding>,
) -> BindingDecision {
    let read_state = match intent {
        BindingIntent::Unbind => advance(
            binding_flow::State::CheckInput,
            binding_flow::Event::UnbindRequested,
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
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::address::{
        ValidateAddressInput, ValidateAddressOutcome, ValidateAddressRefusal,
        ValidateAddressSession,
    };
    use uniclaviger_data::contracts::AddressCandidate;
    use uniclaviger_data::shapes::{Revision, WalletAddress};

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
        fn validate(raw: &str) -> ValidateAddressOutcome {
            ValidateAddressSession::new().advance(ValidateAddressInput::Start(
                AddressCandidate::from_input(raw.to_string()),
            ))
        }
        match validate(WALLET_A) {
            ValidateAddressOutcome::Succeeded(wallet) => assert_eq!(wallet.as_str(), WALLET_A),
            other => panic!("valid candidate must succeed, got {other:?}"),
        }

        for raw in ["", " ", "0OIl", "[1,2,3,4]"] {
            match validate(raw) {
                ValidateAddressOutcome::Refused(
                    ValidateAddressRefusal::InvalidAddress(error)
                    | ValidateAddressRefusal::SensitiveInput(error),
                ) => {
                    assert_eq!(
                        error.code,
                        uniclaviger_data::shapes::SafeErrorCode::InvalidInput
                    );
                }
                other => panic!("invalid candidate must be refused, got {other:?}"),
            }
        }
    }
}
