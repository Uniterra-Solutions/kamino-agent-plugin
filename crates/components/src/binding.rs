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

use serde::{Deserialize, Serialize};

use crate::address::validate_address_candidate;
use kamino_agent_data::contracts::{
    AddressCandidate, BindingChange, ConditionalWriteProposal, ConfirmationOutcome, ProcessResult,
    QueryTargetRequest, RebindConfirmation,
};
use kamino_agent_data::positions::CONFIG_VERSION;
use kamino_agent_data::shapes::*;

/// Whether the binding currently holds a verified public address.
pub fn binding_is_bound(binding: &Binding) -> bool {
    matches!(binding.state, BindingState::Bound(_))
}

/// Whether the binding is unbound or explicitly cleared.
pub fn binding_is_unbound(binding: &Binding) -> bool {
    !binding_is_bound(binding)
}

/// Read-only purpose notice attached to every binding view. Binding stores a
/// public query target only: it proves neither ownership nor signing authority.
pub const READ_ONLY_PURPOSE: &str = "read-only: this public address is used only as a query target; binding does not prove ownership or grant signing authority";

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
pub fn validate_public_address(candidate: AddressCandidate) -> ProcessResult<WalletAddress> {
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
pub fn parse_public_address(raw: String) -> ProcessResult<WalletAddress> {
    validate_public_address(AddressCandidate::from_input(raw))
}

/// What the caller asked the binding task to do after input validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BindingIntent {
    View,
    Bind(WalletAddress),
    Unbind,
}

/// A verified rebind waiting for explicit confirmation. The old revision is
/// retained so a stale confirmation can only produce a proposal that the store
/// will reject as a conflict if a newer write landed in the meantime.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingRebind {
    pub confirmation: RebindConfirmation,
    pub expected_revision: Revision,
}

impl PendingRebind {
    /// Proposal produced only after explicit confirmation.
    pub fn proposal(&self) -> ConditionalWriteProposal {
        ConditionalWriteProposal {
            scope: self.confirmation.scope.clone(),
            expected_revision: self.expected_revision,
            change: BindingChange::Set(self.confirmation.proposed.clone()),
        }
    }

    /// Cancellation, no answer and non-interactive unconfirmed all keep the
    /// current value and produce no write proposal.
    pub fn answer(&self, outcome: ConfirmationOutcome) -> BindingDecision {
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
pub enum BindingDecision {
    Rejected(SafeError),
    SettingError(SafeError),
    Current(Binding),
    AwaitConfirmation(PendingRebind),
    SubmitProposal(ConditionalWriteProposal),
}

impl BindingDecision {
    /// Declared stage/terminal state corresponding to this answer.
    pub fn machine_state(&self) -> binding_flow::State {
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
pub fn decide_binding(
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
pub fn answer_confirmation(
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

/// Freeze a verified binding into an immutable query target. An unbound or
/// cleared binding yields no target and no query request.
pub fn create_query_target(request: QueryTargetRequest) -> ProcessResult<QueryTarget> {
    let Some(wallet) = request.binding.wallet() else {
        return ProcessResult::Refused(SafeError::new(
            SafeErrorCode::Unbound,
            "bind a public address first",
        ));
    };
    ProcessResult::Completed(QueryTarget {
        request_id: request.request_id,
        scope: request.scope,
        wallet: wallet.clone(),
        binding_revision: request.binding.revision,
        read_started_at: request.read_started_at,
        page_version: request.page_version,
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct StoredBindingSetting {
    config_version: String,
    scope: Scope,
    binding: Binding,
}

/// Why stored binding bytes could not be adopted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigDecodeError {
    /// A version other than the supported config version was present.
    InvalidVersion,
    /// Bytes were not a valid setting for this scope.
    Corrupt,
}

/// Decode a versioned local setting for one scope. Unknown versions and corrupt
/// content are reported explicitly and never fall back to unbound.
pub fn decode_binding_config(scope: &Scope, bytes: &[u8]) -> Result<Binding, ConfigDecodeError> {
    let value: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|_| ConfigDecodeError::Corrupt)?;
    let version = value
        .get("config_version")
        .and_then(|value| value.as_str())
        .ok_or(ConfigDecodeError::Corrupt)?;
    if version != CONFIG_VERSION {
        return Err(ConfigDecodeError::InvalidVersion);
    }
    let stored: StoredBindingSetting =
        serde_json::from_value(value).map_err(|_| ConfigDecodeError::Corrupt)?;
    if stored.config_version != CONFIG_VERSION {
        return Err(ConfigDecodeError::InvalidVersion);
    }
    if stored.scope != *scope {
        return Err(ConfigDecodeError::Corrupt);
    }
    Ok(stored.binding)
}

/// Encode a versioned local setting for one scope. Only validated boundary
/// values are serialized; raw address input never reaches this function.
pub fn encode_binding_config(scope: &Scope, binding: &Binding) -> Result<Vec<u8>, SafeError> {
    let stored = StoredBindingSetting {
        config_version: CONFIG_VERSION.to_string(),
        scope: scope.clone(),
        binding: binding.clone(),
    };
    let mut bytes = serde_json::to_vec_pretty(&stored).map_err(|_| {
        SafeError::new(
            SafeErrorCode::ContractViolation,
            "local binding setting could not be encoded",
        )
    })?;
    bytes.push(b'\n');
    Ok(bytes)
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
}
