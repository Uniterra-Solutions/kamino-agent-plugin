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
//! or commit permit. The Unbind operation advances only through its own closed
//! [`unbind_flow`] table (`Read` -> `(Commit)` -> `(Reread)`) with terminals
//! `Cleared`, `Unbound`, `Conflict` and `WriteFailed`. ResolveWallet advances
//! through its own closed [`resolve_wallet_flow`] table: an explicit wallet is
//! a pure `Select` with no read permit, otherwise the scope binding is read
//! once and classified into `Selected`, `Unbound` or `SettingUnreadable`. The
//! [`binding_flow`] table keeps only the frozen generic sequence stages used
//! by the fixture and has no open states.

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
    /// Frozen generic read-decision stages retained for the fixture sequence.
    /// Every operation machine (Bind, View, Unbind) is independent; every cell
    /// here is declared or explicitly rejected and there are no open states.
    pub binding_flow {
        initial: CheckInput;
        states {
            CheckInput, ReadBinding, AwaitConfirmation
        }
        terminal { Rejected, SettingError, Current, SubmitProposal }
        events {
            InputRejected, InputValid,
            BindingUnreadable, BindingCurrent, BindingClearedOrAbsent,
            BindingDifferent,
            Confirmed, Cancelled, Unconfirmed, ConfirmationRefused,
            ConfirmationUnavailable, ConfirmationFailed
        }
        open {}
        transitions {
            CheckInput {
                InputRejected => Rejected,
                InputValid => ReadBinding,
            }
            ReadBinding {
                BindingUnreadable => SettingError,
                BindingCurrent => Current,
                BindingClearedOrAbsent => SubmitProposal,
                BindingDifferent => AwaitConfirmation,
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
            CheckInput { BindingUnreadable, BindingCurrent, BindingClearedOrAbsent, BindingDifferent, Confirmed, Cancelled, Unconfirmed, ConfirmationRefused, ConfirmationUnavailable, ConfirmationFailed }
            ReadBinding { InputRejected, InputValid, Confirmed, Cancelled, Unconfirmed, ConfirmationRefused, ConfirmationUnavailable, ConfirmationFailed }
            AwaitConfirmation { InputRejected, InputValid, BindingUnreadable, BindingCurrent, BindingClearedOrAbsent, BindingDifferent }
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

uniclaviger_kernel::machine! {
    /// Unbind operation machine:
    /// Requested -> Read -> (Commit) -> (Reread).
    ///
    /// Every non-terminal state answers every event with either a declared
    /// transition or an explicit reject returning `None`; the typed terminals
    /// are `Cleared`, `Unbound`, `Conflict` and `WriteFailed` and have no
    /// outgoing cell. Only the current scope is cleared.
    pub unbind_flow {
        initial: Requested;
        states { Requested, Read, Commit, Reread }
        terminal { Cleared, Unbound, Conflict, WriteFailed }
        events {
            Start, ReadBound, ReadUnbound, ReadFailed,
            StoreApplied, StoreConflict, StoreUncertain, StoreNotSubmitted,
            ConflictRereadSettled, UncertainRereadSettled
        }
        open {}
        transitions {
            Requested {
                Start => Read,
            }
            Read {
                ReadBound => Commit,
                ReadUnbound => Unbound,
                ReadFailed => WriteFailed,
            }
            Commit {
                StoreApplied => Cleared,
                StoreConflict => Reread,
                StoreUncertain => Reread,
                StoreNotSubmitted => WriteFailed,
            }
            Reread {
                ConflictRereadSettled => Conflict,
                UncertainRereadSettled => WriteFailed,
            }
        }
        reject {
            Requested { ReadBound, ReadUnbound, ReadFailed, StoreApplied, StoreConflict, StoreUncertain, StoreNotSubmitted, ConflictRereadSettled, UncertainRereadSettled }
            Read { Start, StoreApplied, StoreConflict, StoreUncertain, StoreNotSubmitted, ConflictRereadSettled, UncertainRereadSettled }
            Commit { Start, ReadBound, ReadUnbound, ReadFailed, ConflictRereadSettled, UncertainRereadSettled }
            Reread { Start, ReadBound, ReadUnbound, ReadFailed, StoreApplied, StoreConflict, StoreUncertain, StoreNotSubmitted }
        }
    }
}

uniclaviger_kernel::machine! {
    /// ResolveWallet operation machine:
    /// Requested -> Classifying -> pure Select (explicit wallet, no read) or
    /// Read (scope binding read permit) -> Selected / Unbound /
    /// SettingUnreadable.
    ///
    /// Every non-terminal cell is either a declared transition or an explicit
    /// reject returning `None`; the terminals have no outgoing cell. An
    /// explicit wallet is selected without a read and is never written back.
    pub resolve_wallet_flow {
        initial: Requested;
        states { Requested, Classifying, Select, Read }
        terminal { Selected, Unbound, SettingUnreadable }
        events {
            Start, ExplicitProvided, ExplicitAbsent,
            SelectExplicit, ReadSelected, ReadUnbound, ReadFailed
        }
        open {}
        transitions {
            Requested {
                Start => Classifying,
            }
            Classifying {
                ExplicitProvided => Select,
                ExplicitAbsent => Read,
            }
            Select {
                SelectExplicit => Selected,
            }
            Read {
                ReadSelected => Selected,
                ReadUnbound => Unbound,
                ReadFailed => SettingUnreadable,
            }
        }
        reject {
            Requested { ExplicitProvided, ExplicitAbsent, SelectExplicit, ReadSelected, ReadUnbound, ReadFailed }
            Classifying { Start, SelectExplicit, ReadSelected, ReadUnbound, ReadFailed }
            Select { Start, ExplicitProvided, ExplicitAbsent, ReadSelected, ReadUnbound, ReadFailed }
            Read { Start, ExplicitProvided, ExplicitAbsent, SelectExplicit }
        }
    }
}

/// Declared next action of the private explicit-wallet judgement: an explicit
/// public wallet is selected as-is (no read, no write-back), otherwise the
/// current scope binding must be read once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ExplicitWalletChoice {
    Selected(WalletAddress),
    ReadRequired,
}

/// Private pure explicit-wallet priority judgement. The session only maps this
/// answer to the declared `resolve_wallet_flow` event; it never writes back.
pub(crate) fn judge_explicit_wallet(explicit: Option<&WalletAddress>) -> ExplicitWalletChoice {
    match explicit {
        Some(wallet) => ExplicitWalletChoice::Selected(wallet.clone()),
        None => ExplicitWalletChoice::ReadRequired,
    }
}

/// Pure read judgement of the ResolveWallet operation. A completed bound
/// binding selects its wallet together with the original binding facts; an
/// unbound or cleared binding is Unbound; any non-completed read is
/// SettingUnreadable and never becomes an unbound selection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ResolveWalletReadClass {
    Selected {
        wallet: WalletAddress,
        binding: Binding,
    },
    Unbound(Binding),
    SettingUnreadable(SafeError),
}

/// Private pure ResolveWallet read judgement. The session only maps the
/// returned class to the declared [`resolve_wallet_flow`] event.
pub(crate) fn classify_resolve_wallet_read(
    result: ProcessResult<Binding>,
) -> ResolveWalletReadClass {
    match result {
        ProcessResult::Completed(binding) => match &binding.state {
            BindingState::Bound(wallet) => ResolveWalletReadClass::Selected {
                wallet: wallet.clone(),
                binding,
            },
            BindingState::Unbound | BindingState::Cleared => {
                ResolveWalletReadClass::Unbound(binding)
            }
        },
        ProcessResult::Refused(error)
        | ProcessResult::Unavailable(error)
        | ProcessResult::Failed(error) => ResolveWalletReadClass::SettingUnreadable(error),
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

/// Pure read judgement of the Unbind operation. A completed read of a bound
/// binding yields only the revision-guarded Clear proposal for the current
/// scope; an unbound or already-cleared scope reports that binding without a
/// write; any non-completed read is a setting failure and never clears.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum UnbindReadClass {
    Clear {
        binding: Binding,
        proposal: ConditionalWriteProposal,
    },
    Unbound(Binding),
    SettingUnreadable(SafeError),
}

/// Private pure Unbind read judgement. The session only maps the returned
/// class to the declared [`unbind_flow`] event.
pub(crate) fn classify_unbind_read(
    scope: &Scope,
    result: ProcessResult<Binding>,
) -> UnbindReadClass {
    match result {
        ProcessResult::Completed(binding) if binding_is_bound(&binding) => {
            let proposal = ConditionalWriteProposal {
                scope: scope.clone(),
                expected_revision: binding.revision,
                change: BindingChange::Clear,
            };
            UnbindReadClass::Clear { binding, proposal }
        }
        ProcessResult::Completed(binding) => UnbindReadClass::Unbound(binding),
        ProcessResult::Refused(error)
        | ProcessResult::Unavailable(error)
        | ProcessResult::Failed(error) => UnbindReadClass::SettingUnreadable(error),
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
