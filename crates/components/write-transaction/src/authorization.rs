//! Pure signature authorization operations.
//!
//! These operation machines answer only whether public identity, purpose and
//! exact request digest agree for a requested signature or one-time event
//! capability use. They never see private material, never open a socket and
//! perform no I/O. Signer Host and CLI Host each verify their own trust
//! boundary through this single owner. Every non-terminal cell is declared or
//! explicitly rejected; there are no open states.

use uniclaviger_data::bridge::{BridgeTransferId, BridgeWriteStep};
use uniclaviger_data::signer::{
    SignatureScheme, SignerCapability, SignerChain, SignerEventAccountCapability,
    SignerEventAccountHandle, SignerKeySlot, SignerSlotPublicIdentity,
};
use uniclaviger_data::write::{MessageDigest, SignerPublicKey};
use uniclaviger_kernel::machine;

machine! {
    /// MatchIdentity operation: compare one requested public identity binding
    /// (slot, scheme, capability, chain and expected public identity) with the
    /// public identity offered at the trust boundary. Every other cell is an
    /// explicit reject returning `None`.
    pub match_identity_flow {
        initial: Requested;
        states { Requested, Matching }
        terminal { Matched, SlotMismatch, WrongIdentity }
        events { Start, Matched, SlotMismatch, WrongIdentity }
        open {}
        transitions {
            Requested { Start => Matching }
            Matching {
                Matched => Matched,
                SlotMismatch => SlotMismatch,
                WrongIdentity => WrongIdentity,
            }
        }
        reject {
            Requested { Matched, SlotMismatch, WrongIdentity }
            Matching { Start }
        }
    }
}

machine! {
    /// AuthorizeSignature operation: answer whether a signature request's
    /// public identity, declared purpose and exact request digest match the
    /// authorized binding. Every other cell is an explicit reject returning
    /// `None`.
    pub authorize_signature_flow {
        initial: Requested;
        states { Requested, Authorizing }
        terminal { Permitted, SlotMismatch, WrongIdentity, WrongDigest, WrongPurpose }
        events { Start, Permitted, SlotMismatch, WrongIdentity, WrongDigest, WrongPurpose }
        open {}
        transitions {
            Requested { Start => Authorizing }
            Authorizing {
                Permitted => Permitted,
                SlotMismatch => SlotMismatch,
                WrongIdentity => WrongIdentity,
                WrongDigest => WrongDigest,
                WrongPurpose => WrongPurpose,
            }
        }
        reject {
            Requested { Permitted, SlotMismatch, WrongIdentity, WrongDigest, WrongPurpose }
            Authorizing { Start }
        }
    }
}

machine! {
    /// AuthorizeEventUse operation: answer whether one public one-time event
    /// capability binding, exact digest and lifecycle state permit a single
    /// use at the observed time. Every other cell is an explicit reject
    /// returning `None`.
    pub authorize_event_use_flow {
        initial: Requested;
        states { Requested, Authorizing }
        terminal {
            PermittedOnce, SlotMismatch, WrongIdentity, WrongDigest, WrongPurpose,
            Consumed, Expired
        }
        events {
            Start, PermittedOnce, SlotMismatch, WrongIdentity, WrongDigest,
            WrongPurpose, Consumed, Expired
        }
        open {}
        transitions {
            Requested { Start => Authorizing }
            Authorizing {
                PermittedOnce => PermittedOnce,
                SlotMismatch => SlotMismatch,
                WrongIdentity => WrongIdentity,
                WrongDigest => WrongDigest,
                WrongPurpose => WrongPurpose,
                Consumed => Consumed,
                Expired => Expired,
            }
        }
        reject {
            Requested {
                PermittedOnce, SlotMismatch, WrongIdentity, WrongDigest,
                WrongPurpose, Consumed, Expired
            }
            Authorizing { Start }
        }
    }
}

/// Public identity binding facts checked by `MatchIdentity` and
/// `AuthorizeSignature`. Only public values are present.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchIdentityInput {
    pub slot: SignerKeySlot,
    pub scheme: SignatureScheme,
    pub capability: SignerCapability,
    pub chain: SignerChain,
    pub offered_capability: SignerCapability,
    pub expected_public_identity: SignerSlotPublicIdentity,
    pub offered_public_identity: SignerSlotPublicIdentity,
}

/// Typed answer of the single `MatchIdentity` operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchIdentityOutcome {
    Matched,
    SlotMismatch,
    WrongIdentity,
}

impl MatchIdentityOutcome {
    pub fn terminal_state(self) -> match_identity_flow::State {
        match self {
            Self::Matched => match_identity_flow::State::Matched,
            Self::SlotMismatch => match_identity_flow::State::SlotMismatch,
            Self::WrongIdentity => match_identity_flow::State::WrongIdentity,
        }
    }
}

/// Input to the single `AuthorizeSignature` operation. Only the public
/// identity binding, declared purpose and exact request digests are visible.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthorizeSignatureInput {
    pub identity: MatchIdentityInput,
    pub purpose: String,
    pub expected_purpose: String,
    pub request_digest: MessageDigest,
    pub expected_digest: MessageDigest,
}

/// Typed answer of the single `AuthorizeSignature` operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthorizeSignatureOutcome {
    Permitted,
    SlotMismatch,
    WrongIdentity,
    WrongDigest,
    WrongPurpose,
}

impl AuthorizeSignatureOutcome {
    pub fn terminal_state(self) -> authorize_signature_flow::State {
        match self {
            Self::Permitted => authorize_signature_flow::State::Permitted,
            Self::SlotMismatch => authorize_signature_flow::State::SlotMismatch,
            Self::WrongIdentity => authorize_signature_flow::State::WrongIdentity,
            Self::WrongDigest => authorize_signature_flow::State::WrongDigest,
            Self::WrongPurpose => authorize_signature_flow::State::WrongPurpose,
        }
    }
}

/// Public binding of one one-time event capability. No private material,
/// passphrase or file location is present.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventAccountPublicBinding {
    pub handle: SignerEventAccountHandle,
    pub transfer_id: BridgeTransferId,
    pub step: BridgeWriteStep,
    pub chain: SignerChain,
    pub capability: SignerEventAccountCapability,
    pub public_key: SignerPublicKey,
    pub expires_at_ms: u64,
}

/// Public lifecycle fact of one event capability observed at the trust
/// boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventAccountUseState {
    Active,
    Signed,
    Retired,
    Expired,
}

/// Input to the single `AuthorizeEventUse` operation. Only public binding,
/// digest, lifecycle and observed time facts are visible.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthorizeEventUseInput {
    pub expected: EventAccountPublicBinding,
    pub offered: EventAccountPublicBinding,
    pub state: EventAccountUseState,
    pub bound_digest: Option<MessageDigest>,
    pub request_digest: MessageDigest,
    pub now_ms: u64,
}

/// Typed answer of the single `AuthorizeEventUse` operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthorizeEventUseOutcome {
    PermittedOnce,
    SlotMismatch,
    WrongIdentity,
    WrongDigest,
    WrongPurpose,
    Consumed,
    Expired,
}

impl AuthorizeEventUseOutcome {
    pub fn terminal_state(self) -> authorize_event_use_flow::State {
        match self {
            Self::PermittedOnce => authorize_event_use_flow::State::PermittedOnce,
            Self::SlotMismatch => authorize_event_use_flow::State::SlotMismatch,
            Self::WrongIdentity => authorize_event_use_flow::State::WrongIdentity,
            Self::WrongDigest => authorize_event_use_flow::State::WrongDigest,
            Self::WrongPurpose => authorize_event_use_flow::State::WrongPurpose,
            Self::Consumed => authorize_event_use_flow::State::Consumed,
            Self::Expired => authorize_event_use_flow::State::Expired,
        }
    }
}

/// The single public `MatchIdentity` operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct MatchIdentityTask;

impl MatchIdentityTask {
    pub fn new() -> Self {
        Self
    }

    pub fn match_identity(&self, input: &MatchIdentityInput) -> MatchIdentityOutcome {
        let mut state = match_identity_flow::State::Requested;
        state = state
            .step(match_identity_flow::Event::Start)
            .expect("match_identity_flow accepts Start from Requested");
        let outcome = judge_match_identity(input);
        let event = match outcome {
            MatchIdentityOutcome::Matched => match_identity_flow::Event::Matched,
            MatchIdentityOutcome::SlotMismatch => match_identity_flow::Event::SlotMismatch,
            MatchIdentityOutcome::WrongIdentity => match_identity_flow::Event::WrongIdentity,
        };
        let terminal = state
            .step(event)
            .expect("match_identity_flow declares the judged terminal");
        debug_assert_eq!(terminal, outcome.terminal_state());
        outcome
    }
}

/// The single public `AuthorizeSignature` operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct AuthorizeSignatureTask;

impl AuthorizeSignatureTask {
    pub fn new() -> Self {
        Self
    }

    pub fn authorize_signature(
        &self,
        input: &AuthorizeSignatureInput,
    ) -> AuthorizeSignatureOutcome {
        let mut state = authorize_signature_flow::State::Requested;
        state = state
            .step(authorize_signature_flow::Event::Start)
            .expect("authorize_signature_flow accepts Start from Requested");
        let outcome = judge_authorize_signature(input);
        let event = match outcome {
            AuthorizeSignatureOutcome::Permitted => authorize_signature_flow::Event::Permitted,
            AuthorizeSignatureOutcome::SlotMismatch => {
                authorize_signature_flow::Event::SlotMismatch
            }
            AuthorizeSignatureOutcome::WrongIdentity => {
                authorize_signature_flow::Event::WrongIdentity
            }
            AuthorizeSignatureOutcome::WrongDigest => authorize_signature_flow::Event::WrongDigest,
            AuthorizeSignatureOutcome::WrongPurpose => {
                authorize_signature_flow::Event::WrongPurpose
            }
        };
        let terminal = state
            .step(event)
            .expect("authorize_signature_flow declares the judged terminal");
        debug_assert_eq!(terminal, outcome.terminal_state());
        outcome
    }
}

/// The single public `AuthorizeEventUse` operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct AuthorizeEventUseTask;

impl AuthorizeEventUseTask {
    pub fn new() -> Self {
        Self
    }

    pub fn authorize_event_use(&self, input: &AuthorizeEventUseInput) -> AuthorizeEventUseOutcome {
        let mut state = authorize_event_use_flow::State::Requested;
        state = state
            .step(authorize_event_use_flow::Event::Start)
            .expect("authorize_event_use_flow accepts Start from Requested");
        let outcome = judge_authorize_event_use(input);
        let event = match outcome {
            AuthorizeEventUseOutcome::PermittedOnce => {
                authorize_event_use_flow::Event::PermittedOnce
            }
            AuthorizeEventUseOutcome::SlotMismatch => authorize_event_use_flow::Event::SlotMismatch,
            AuthorizeEventUseOutcome::WrongIdentity => {
                authorize_event_use_flow::Event::WrongIdentity
            }
            AuthorizeEventUseOutcome::WrongDigest => authorize_event_use_flow::Event::WrongDigest,
            AuthorizeEventUseOutcome::WrongPurpose => authorize_event_use_flow::Event::WrongPurpose,
            AuthorizeEventUseOutcome::Consumed => authorize_event_use_flow::Event::Consumed,
            AuthorizeEventUseOutcome::Expired => authorize_event_use_flow::Event::Expired,
        };
        let terminal = state
            .step(event)
            .expect("authorize_event_use_flow declares the judged terminal");
        debug_assert_eq!(terminal, outcome.terminal_state());
        outcome
    }
}

fn judge_match_identity(input: &MatchIdentityInput) -> MatchIdentityOutcome {
    let slot = input.slot;
    let scheme = input.scheme;
    if slot.scheme() != scheme
        || input.capability.slot() != slot
        || input.capability.scheme() != scheme
        || input.chain.key_slot() != slot
        || input.chain.scheme() != scheme
        || !input.capability.supports_chain(input.chain)
        || input.expected_public_identity.slot() != slot
        || input.expected_public_identity.scheme() != scheme
        || input.offered_public_identity.slot() != slot
        || input.offered_public_identity.scheme() != scheme
        || input.offered_capability.slot() != slot
        || input.offered_capability.scheme() != scheme
        || input.offered_capability != input.capability
    {
        return MatchIdentityOutcome::SlotMismatch;
    }
    if input.expected_public_identity != input.offered_public_identity {
        return MatchIdentityOutcome::WrongIdentity;
    }
    MatchIdentityOutcome::Matched
}

fn judge_authorize_signature(input: &AuthorizeSignatureInput) -> AuthorizeSignatureOutcome {
    match judge_match_identity(&input.identity) {
        MatchIdentityOutcome::Matched => {}
        MatchIdentityOutcome::SlotMismatch => return AuthorizeSignatureOutcome::SlotMismatch,
        MatchIdentityOutcome::WrongIdentity => return AuthorizeSignatureOutcome::WrongIdentity,
    }
    if input.purpose.is_empty()
        || input.expected_purpose.is_empty()
        || input.purpose != input.expected_purpose
    {
        return AuthorizeSignatureOutcome::WrongPurpose;
    }
    if input.request_digest != input.expected_digest {
        return AuthorizeSignatureOutcome::WrongDigest;
    }
    AuthorizeSignatureOutcome::Permitted
}

fn judge_authorize_event_use(input: &AuthorizeEventUseInput) -> AuthorizeEventUseOutcome {
    let expected = &input.expected;
    let offered = &input.offered;
    if expected.step != BridgeWriteStep::Burn
        || expected.chain != SignerChain::SolanaMainnetBeta
        || offered.step != expected.step
        || offered.chain != expected.chain
        || offered.capability != expected.capability
    {
        return AuthorizeEventUseOutcome::WrongPurpose;
    }
    if expected.handle != offered.handle
        || expected.transfer_id != offered.transfer_id
        || expected.public_key != offered.public_key
        || expected.expires_at_ms != offered.expires_at_ms
    {
        return AuthorizeEventUseOutcome::WrongIdentity;
    }
    if input
        .bound_digest
        .is_some_and(|bound| bound != input.request_digest)
    {
        return AuthorizeEventUseOutcome::WrongDigest;
    }
    match input.state {
        EventAccountUseState::Signed | EventAccountUseState::Retired => {
            return AuthorizeEventUseOutcome::Consumed;
        }
        EventAccountUseState::Expired => return AuthorizeEventUseOutcome::Expired,
        EventAccountUseState::Active => {}
    }
    if offered.expires_at_ms == 0 || input.now_ms >= offered.expires_at_ms {
        return AuthorizeEventUseOutcome::Expired;
    }
    AuthorizeEventUseOutcome::PermittedOnce
}
