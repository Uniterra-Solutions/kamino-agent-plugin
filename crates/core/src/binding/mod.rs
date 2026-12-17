//! Binding component: pure validation, binding decisions, confirmation and
//! frozen query targets.
//!
//! The component never reads or writes files. It consumes validated inputs and
//! the Host-injected result of the shared-setting read task, then either
//! returns the current single binding or hands back a revision-guarded
//! [`ConditionalWriteProposal`] for the Host to pass to the exclusive store
//! task. Unknown, corrupt or unreadable settings never become "unbound".

use serde::{Deserialize, Serialize};

use kamino_agent_components::address::validate_address_candidate;
use kamino_agent_components::binding::binding_is_bound;
use kamino_agent_data::contracts::{
    AddressCandidate, BindingChange, ConditionalWriteProposal, ConfirmationOutcome, ProcessResult,
    QueryTargetRequest, RebindConfirmation,
};
use kamino_agent_data::positions::CONFIG_VERSION;
use kamino_agent_data::shapes::*;

/// Read-only purpose notice attached to every binding view. Binding stores a
/// public query target only: it proves neither ownership nor signing authority.
pub const READ_ONLY_PURPOSE: &str = "read-only: this public address is used only as a query target; binding does not prove ownership or grant signing authority";

kamino_agent_kernel::machine! {
    /// Binding task stages shared with the Host table.
    pub binding_flow {
        initial: CheckInput;
        states { CheckInput, ReadBinding, AwaitConfirmation }
        terminal { Rejected, SettingError, Current, SubmitProposal }
        events {
            InputRejected, InputValid, BindingUnreadable, BindingCurrent,
            BindingClearedOrAbsent, BindingDifferent, Confirmed, Cancelled, Unconfirmed
        }
        open { CheckInput, ReadBinding, AwaitConfirmation }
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
            }
        }
    }
}

/// Validate external address text through the single public-address
/// constructor. Rejection text is fixed and never repeats the candidate.
pub fn validate_public_address(candidate: AddressCandidate) -> ProcessResult<WalletAddress> {
    match validate_address_candidate(&candidate) {
        Ok(wallet) => ProcessResult::Completed(wallet),
        Err(error) => ProcessResult::Refused(SafeError::new(
            SafeErrorCode::InvalidInput,
            error.to_string(),
        )),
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
        match outcome {
            ConfirmationOutcome::Confirmed => BindingDecision::SubmitProposal(self.proposal()),
            ConfirmationOutcome::Cancelled | ConfirmationOutcome::Unconfirmed => {
                BindingDecision::Current(Binding::bound(
                    self.expected_revision,
                    self.confirmation.current.clone(),
                ))
            }
        }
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
    let binding = match read_result {
        ProcessResult::Completed(binding) => binding,
        ProcessResult::Refused(error)
        | ProcessResult::Unavailable(error)
        | ProcessResult::Failed(error) => return BindingDecision::SettingError(error),
    };

    match intent {
        BindingIntent::View => BindingDecision::Current(binding),
        BindingIntent::Unbind => {
            if binding_is_bound(&binding) {
                BindingDecision::SubmitProposal(ConditionalWriteProposal {
                    scope,
                    expected_revision: binding.revision,
                    change: BindingChange::Clear,
                })
            } else {
                BindingDecision::Current(binding)
            }
        }
        BindingIntent::Bind(proposed) => match binding.wallet() {
            Some(current) if *current == proposed => BindingDecision::Current(binding),
            Some(current) => BindingDecision::AwaitConfirmation(PendingRebind {
                confirmation: RebindConfirmation {
                    scope,
                    current: current.clone(),
                    proposed,
                },
                expected_revision: binding.revision,
            }),
            None => BindingDecision::SubmitProposal(ConditionalWriteProposal {
                scope,
                expected_revision: binding.revision,
                change: BindingChange::Set(proposed),
            }),
        },
    }
}

/// Consume the confirmation task result. Only a completed explicit
/// `Confirmed` answer yields a proposal; every other answer keeps the old
/// value.
pub fn answer_confirmation(
    pending: &PendingRebind,
    result: ProcessResult<ConfirmationOutcome>,
) -> BindingDecision {
    match result {
        ProcessResult::Completed(outcome) => pending.answer(outcome),
        ProcessResult::Refused(_) | ProcessResult::Unavailable(_) | ProcessResult::Failed(_) => {
            BindingDecision::Current(Binding::bound(
                pending.expected_revision,
                pending.confirmation.current.clone(),
            ))
        }
    }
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
