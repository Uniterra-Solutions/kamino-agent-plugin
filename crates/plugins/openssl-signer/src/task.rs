//! Signer plugin task helpers: OpenSSL capability probe, process hardening and
//! passphrase-consuming unlock/sign orchestration.

use std::path::Path;

use uniclaviger_data::signer::{EvmAddress, EvmPublicKey, EvmSignature, SignerProvider};
use uniclaviger_data::write::{MessageDigest, SignatureBytes, SignerPublicKey, WriteErrorCode};
use uniclaviger_kernel::machine;

use crate::control::PassphraseBytes;
use crate::key_store::{
    EphemeralEventKey, KeyFileSnapshot, UnlockedEvmKey, UnlockedKey, decrypt_ed25519_key,
    decrypt_evm_key, generate_ephemeral_event_key, generate_event_account_handle_token,
    inspect_key_file, install_unlocked_evm_key, install_unlocked_key, probe_secp256k1,
    read_key_file, sign_ed25519_bytes, sign_ephemeral_event_bytes, sign_evm_digest_bytes,
    verify_evm_digest_bytes, verify_message_bytes,
};

machine! {
    /// Probe operation: answer OpenSSL version and algorithm capability
    /// support for the actual linked library or an injected capability probe.
    /// Every other cell is an explicit reject returning `None`.
    pub probe_flow {
        initial: Requested;
        states { Requested, Probing }
        terminal { Capabilities, Unavailable }
        events { Start, Probed, Unsupported }
        open {}
        transitions {
            Requested { Start => Probing }
            Probing {
                Probed => Capabilities,
                Unsupported => Unavailable,
            }
        }
        reject {
            Requested { Probed, Unsupported }
            Probing { Start }
        }
    }
}

machine! {
    /// Harden operation: lower the process core-dump limit before any secret
    /// operation. Every other cell is an explicit reject returning `None`.
    pub harden_flow {
        initial: Requested;
        states { Requested, Hardening }
        terminal { Hardened, Failed }
        events { Start, Hardened, Failed }
        open {}
        transitions {
            Requested { Start => Hardening }
            Hardening {
                Hardened => Hardened,
                Failed => Failed,
            }
        }
        reject {
            Requested { Hardened, Failed }
            Hardening { Start }
        }
    }
}

machine! {
    /// InspectKey operation: inspect encrypted key-file metadata without
    /// reading key bytes. Every other cell is an explicit reject returning
    /// `None`.
    pub inspect_key_flow {
        initial: Requested;
        states { Requested, Inspecting }
        terminal { Inspected, Rejected }
        events { Start, Inspected, Rejected }
        open {}
        transitions {
            Requested { Start => Inspecting }
            Inspecting {
                Inspected => Inspected,
                Rejected => Rejected,
            }
        }
        reject {
            Requested { Inspected, Rejected }
            Inspecting { Start }
        }
    }
}

machine! {
    /// UnlockPrimary operation: unlock the encrypted Ed25519/Solana key slot
    /// through key-file inspection, decryption and identity verification.
    /// Every other cell is an explicit reject returning `None`.
    pub unlock_primary_flow {
        initial: Requested;
        states { Requested, Reading, Decrypting, VerifyingIdentity, Installing }
        terminal { Unlocked, Rejected }
        events {
            Start, Read, ReadRejected, Decrypted, DecryptRejected,
            IdentityMatched, IdentityRejected, Installed
        }
        open {}
        transitions {
            Requested { Start => Reading }
            Reading {
                Read => Decrypting,
                ReadRejected => Rejected,
            }
            Decrypting {
                Decrypted => VerifyingIdentity,
                DecryptRejected => Rejected,
            }
            VerifyingIdentity {
                IdentityMatched => Installing,
                IdentityRejected => Rejected,
            }
            Installing { Installed => Unlocked }
        }
        reject {
            Requested {
                Read, ReadRejected, Decrypted, DecryptRejected,
                IdentityMatched, IdentityRejected, Installed,
            }
            Reading {
                Start, Decrypted, DecryptRejected,
                IdentityMatched, IdentityRejected, Installed,
            }
            Decrypting {
                Start, Read, ReadRejected,
                IdentityMatched, IdentityRejected, Installed,
            }
            VerifyingIdentity {
                Start, Read, ReadRejected,
                Decrypted, DecryptRejected, Installed,
            }
            Installing {
                Start, Read, ReadRejected, Decrypted, DecryptRejected,
                IdentityMatched, IdentityRejected,
            }
        }
    }
}

machine! {
    /// UnlockSecondary operation: unlock the encrypted secp256k1/EVM key slot
    /// through key-file inspection, decryption and identity verification.
    /// Every other cell is an explicit reject returning `None`.
    pub unlock_secondary_flow {
        initial: Requested;
        states { Requested, Reading, Decrypting, VerifyingIdentity, Installing }
        terminal { Unlocked, Rejected }
        events {
            Start, Read, ReadRejected, Decrypted, DecryptRejected,
            IdentityMatched, IdentityRejected, Installed
        }
        open {}
        transitions {
            Requested { Start => Reading }
            Reading {
                Read => Decrypting,
                ReadRejected => Rejected,
            }
            Decrypting {
                Decrypted => VerifyingIdentity,
                DecryptRejected => Rejected,
            }
            VerifyingIdentity {
                IdentityMatched => Installing,
                IdentityRejected => Rejected,
            }
            Installing { Installed => Unlocked }
        }
        reject {
            Requested {
                Read, ReadRejected, Decrypted, DecryptRejected,
                IdentityMatched, IdentityRejected, Installed,
            }
            Reading {
                Start, Decrypted, DecryptRejected,
                IdentityMatched, IdentityRejected, Installed,
            }
            Decrypting {
                Start, Read, ReadRejected,
                IdentityMatched, IdentityRejected, Installed,
            }
            VerifyingIdentity {
                Start, Read, ReadRejected,
                Decrypted, DecryptRejected, Installed,
            }
            Installing {
                Start, Read, ReadRejected, Decrypted, DecryptRejected,
                IdentityMatched, IdentityRejected,
            }
        }
    }
}

machine! {
    /// DestroyKey operation: consume one cached unlocked slot key so OpenSSL
    /// frees its private material. Every other cell is an explicit reject
    /// returning `None`.
    pub destroy_key_flow {
        initial: Requested;
        states { Requested, Destroying }
        terminal { Destroyed }
        events { Start, KeyDestroyed }
        open {}
        transitions {
            Requested { Start => Destroying }
            Destroying { KeyDestroyed => Destroyed }
        }
        reject {
            Requested { KeyDestroyed }
            Destroying { Start }
        }
    }
}

/// Typed input of the single `DestroyKey` operation. The two slot key types
/// stay distinct so one slot's key cannot be destroyed as the other.
#[derive(Debug)]
pub enum DestroyKeyInput {
    Primary(UnlockedKey),
    Secondary(UnlockedEvmKey),
}

/// Typed answer of the single `DestroyKey` operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DestroyKeyOutcome {
    Destroyed,
}

impl DestroyKeyOutcome {
    pub fn terminal_state(self) -> destroy_key_flow::State {
        match self {
            Self::Destroyed => destroy_key_flow::State::Destroyed,
        }
    }
}

/// The single public `DestroyKey` operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct DestroyKeyTask;

impl DestroyKeyTask {
    pub fn new() -> Self {
        Self
    }

    pub fn destroy(&self, input: DestroyKeyInput) -> DestroyKeyOutcome {
        let mut state = destroy_key_flow::State::Requested;
        state = state
            .step(destroy_key_flow::Event::Start)
            .expect("destroy_key_flow accepts Start from Requested");
        match input {
            DestroyKeyInput::Primary(key) => key.wipe(),
            DestroyKeyInput::Secondary(key) => key.wipe(),
        }
        let terminal = state
            .step(destroy_key_flow::Event::KeyDestroyed)
            .expect("destroy_key_flow declares Destroyed");
        debug_assert_eq!(terminal, destroy_key_flow::State::Destroyed);
        DestroyKeyOutcome::Destroyed
    }
}

machine! {
    /// GenerateEventKey operation: generate one one-time in-memory Ed25519 key
    /// pair and answer only its public key and opaque key object for Signer
    /// Host memory. Every other cell is an explicit reject returning `None`.
    pub generate_event_key_flow {
        initial: Requested;
        states { Requested, Generating }
        terminal { Generated, Unavailable }
        events { Start, Generated, Unavailable }
        open {}
        transitions {
            Requested { Start => Generating }
            Generating {
                Generated => Generated,
                Unavailable => Unavailable,
            }
        }
        reject {
            Requested { Generated, Unavailable }
            Generating { Start }
        }
    }
}

/// Typed answer of the single `GenerateEventKey` provider operation.
#[derive(Debug)]
pub enum GenerateEventKeyOutcome {
    Generated {
        key: EphemeralEventKey,
        public_key: SignerPublicKey,
    },
    Unavailable(WriteErrorCode),
}

impl GenerateEventKeyOutcome {
    pub fn terminal_state(&self) -> generate_event_key_flow::State {
        match self {
            Self::Generated { .. } => generate_event_key_flow::State::Generated,
            Self::Unavailable(_) => generate_event_key_flow::State::Unavailable,
        }
    }

    pub fn into_result(self) -> Result<(EphemeralEventKey, SignerPublicKey), WriteErrorCode> {
        match self {
            Self::Generated { key, public_key } => Ok((key, public_key)),
            Self::Unavailable(code) => Err(code),
        }
    }
}

/// The single public `GenerateEventKey` provider operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct GenerateEventKeyTask;

impl GenerateEventKeyTask {
    pub fn new() -> Self {
        Self
    }

    pub fn generate(&self) -> GenerateEventKeyOutcome {
        let mut state = generate_event_key_flow::State::Requested;
        state = state
            .step(generate_event_key_flow::Event::Start)
            .expect("generate_event_key_flow accepts Start from Requested");
        match generate_ephemeral_event_key() {
            Ok(key) => {
                let public_key = key.public_key().clone();
                let terminal = state
                    .step(generate_event_key_flow::Event::Generated)
                    .expect("generate_event_key_flow declares Generated");
                debug_assert_eq!(terminal, generate_event_key_flow::State::Generated);
                GenerateEventKeyOutcome::Generated { key, public_key }
            }
            Err(code) => {
                let terminal = state
                    .step(generate_event_key_flow::Event::Unavailable)
                    .expect("generate_event_key_flow declares Unavailable");
                debug_assert_eq!(terminal, generate_event_key_flow::State::Unavailable);
                GenerateEventKeyOutcome::Unavailable(code)
            }
        }
    }
}

machine! {
    /// GenerateHandle operation: generate one opaque CSPRNG-backed one-time
    /// event-account handle token. Every other cell is an explicit reject
    /// returning `None`.
    pub generate_handle_flow {
        initial: Requested;
        states { Requested, Generating }
        terminal { Issued, Unavailable }
        events { Start, Issued, Unavailable }
        open {}
        transitions {
            Requested { Start => Generating }
            Generating {
                Issued => Issued,
                Unavailable => Unavailable,
            }
        }
        reject {
            Requested { Issued, Unavailable }
            Generating { Start }
        }
    }
}

/// Typed answer of the single `GenerateHandle` provider operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GenerateHandleOutcome {
    Issued(String),
    Unavailable(WriteErrorCode),
}

impl GenerateHandleOutcome {
    pub fn terminal_state(&self) -> generate_handle_flow::State {
        match self {
            Self::Issued(_) => generate_handle_flow::State::Issued,
            Self::Unavailable(_) => generate_handle_flow::State::Unavailable,
        }
    }

    pub fn into_result(self) -> Result<String, WriteErrorCode> {
        match self {
            Self::Issued(handle) => Ok(handle),
            Self::Unavailable(code) => Err(code),
        }
    }
}

/// The single public `GenerateHandle` provider operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct GenerateHandleTask;

impl GenerateHandleTask {
    pub fn new() -> Self {
        Self
    }

    pub fn generate(&self) -> GenerateHandleOutcome {
        let mut state = generate_handle_flow::State::Requested;
        state = state
            .step(generate_handle_flow::Event::Start)
            .expect("generate_handle_flow accepts Start from Requested");
        match generate_event_account_handle_token() {
            Ok(handle) => {
                let terminal = state
                    .step(generate_handle_flow::Event::Issued)
                    .expect("generate_handle_flow declares Issued");
                debug_assert_eq!(terminal, generate_handle_flow::State::Issued);
                GenerateHandleOutcome::Issued(handle)
            }
            Err(code) => {
                let terminal = state
                    .step(generate_handle_flow::Event::Unavailable)
                    .expect("generate_handle_flow declares Unavailable");
                debug_assert_eq!(terminal, generate_handle_flow::State::Unavailable);
                GenerateHandleOutcome::Unavailable(code)
            }
        }
    }
}

machine! {
    /// SignMessage operation: sign one complete unsigned Ed25519 message with
    /// the cached primary slot key through one provider call. Every other cell
    /// is an explicit reject returning `None`.
    pub sign_message_flow {
        initial: Requested;
        states { Requested, Signing }
        terminal { Signed, Rejected }
        events { Start, Signed, Rejected }
        open {}
        transitions {
            Requested { Start => Signing }
            Signing {
                Signed => Signed,
                Rejected => Rejected,
            }
        }
        reject {
            Requested { Signed, Rejected }
            Signing { Start }
        }
    }
}

/// Typed answer of the single `SignMessage` operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignMessageOutcome {
    Signed(SignatureBytes),
    Rejected(WriteErrorCode),
}

impl SignMessageOutcome {
    pub fn terminal_state(self) -> sign_message_flow::State {
        match self {
            Self::Signed(_) => sign_message_flow::State::Signed,
            Self::Rejected(_) => sign_message_flow::State::Rejected,
        }
    }

    pub fn into_result(self) -> Result<SignatureBytes, WriteErrorCode> {
        match self {
            Self::Signed(signature) => Ok(signature),
            Self::Rejected(code) => Err(code),
        }
    }
}

/// The single public `SignMessage` operation handle: one Ed25519 provider
/// call over the exact unsigned message bytes.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct SignMessageTask;

impl SignMessageTask {
    pub fn new() -> Self {
        Self
    }

    pub fn sign(&self, key: &UnlockedKey, message: &[u8]) -> SignMessageOutcome {
        let mut state = sign_message_flow::State::Requested;
        state = state
            .step(sign_message_flow::Event::Start)
            .expect("sign_message_flow accepts Start from Requested");
        let outcome = match sign_ed25519_bytes(key, message) {
            Ok(signature) => {
                let terminal = state
                    .step(sign_message_flow::Event::Signed)
                    .expect("sign_message_flow declares Signed");
                debug_assert_eq!(terminal, sign_message_flow::State::Signed);
                SignMessageOutcome::Signed(signature)
            }
            Err(code) => {
                let terminal = state
                    .step(sign_message_flow::Event::Rejected)
                    .expect("sign_message_flow declares Rejected");
                debug_assert_eq!(terminal, sign_message_flow::State::Rejected);
                SignMessageOutcome::Rejected(code)
            }
        };
        outcome
    }
}

machine! {
    /// SignDigest operation: sign one 32-byte digest with the cached EVM slot
    /// key through one provider call. Every other cell is an explicit reject
    /// returning `None`.
    pub sign_digest_flow {
        initial: Requested;
        states { Requested, Signing }
        terminal { Signed, Rejected }
        events { Start, Signed, Rejected }
        open {}
        transitions {
            Requested { Start => Signing }
            Signing {
                Signed => Signed,
                Rejected => Rejected,
            }
        }
        reject {
            Requested { Signed, Rejected }
            Signing { Start }
        }
    }
}

/// Typed answer of the single `SignDigest` operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignDigestOutcome {
    Signed(EvmSignature),
    Rejected(WriteErrorCode),
}

impl SignDigestOutcome {
    pub fn terminal_state(self) -> sign_digest_flow::State {
        match self {
            Self::Signed(_) => sign_digest_flow::State::Signed,
            Self::Rejected(_) => sign_digest_flow::State::Rejected,
        }
    }

    pub fn into_result(self) -> Result<EvmSignature, WriteErrorCode> {
        match self {
            Self::Signed(signature) => Ok(signature),
            Self::Rejected(code) => Err(code),
        }
    }
}

/// The single public `SignDigest` operation handle: one secp256k1 provider
/// call over the exact digest.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct SignDigestTask;

impl SignDigestTask {
    pub fn new() -> Self {
        Self
    }

    pub fn sign(&self, key: &UnlockedEvmKey, digest: &MessageDigest) -> SignDigestOutcome {
        let mut state = sign_digest_flow::State::Requested;
        state = state
            .step(sign_digest_flow::Event::Start)
            .expect("sign_digest_flow accepts Start from Requested");
        match sign_evm_digest_bytes(key, digest) {
            Ok(signature) => {
                let terminal = state
                    .step(sign_digest_flow::Event::Signed)
                    .expect("sign_digest_flow declares Signed");
                debug_assert_eq!(terminal, sign_digest_flow::State::Signed);
                SignDigestOutcome::Signed(signature)
            }
            Err(code) => {
                let terminal = state
                    .step(sign_digest_flow::Event::Rejected)
                    .expect("sign_digest_flow declares Rejected");
                debug_assert_eq!(terminal, sign_digest_flow::State::Rejected);
                SignDigestOutcome::Rejected(code)
            }
        }
    }
}

machine! {
    /// SignEvent operation: sign one complete unsigned Solana transaction
    /// message with one one-time ephemeral event-account key through one
    /// provider call. Every other cell is an explicit reject returning `None`.
    pub sign_event_flow {
        initial: Requested;
        states { Requested, Signing }
        terminal { Signed, Rejected }
        events { Start, Signed, Rejected }
        open {}
        transitions {
            Requested { Start => Signing }
            Signing {
                Signed => Signed,
                Rejected => Rejected,
            }
        }
        reject {
            Requested { Signed, Rejected }
            Signing { Start }
        }
    }
}

/// Typed answer of the single `SignEvent` operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignEventOutcome {
    Signed(SignatureBytes),
    Rejected(WriteErrorCode),
}

impl SignEventOutcome {
    pub fn terminal_state(self) -> sign_event_flow::State {
        match self {
            Self::Signed(_) => sign_event_flow::State::Signed,
            Self::Rejected(_) => sign_event_flow::State::Rejected,
        }
    }

    pub fn into_result(self) -> Result<SignatureBytes, WriteErrorCode> {
        match self {
            Self::Signed(signature) => Ok(signature),
            Self::Rejected(code) => Err(code),
        }
    }
}

/// The single public `SignEvent` operation handle: one Ed25519 provider call
/// over the exact complete unsigned Solana burn transaction message bytes.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct SignEventTask;

impl SignEventTask {
    pub fn new() -> Self {
        Self
    }

    pub fn sign(&self, key: &EphemeralEventKey, message: &[u8]) -> SignEventOutcome {
        let mut state = sign_event_flow::State::Requested;
        state = state
            .step(sign_event_flow::Event::Start)
            .expect("sign_event_flow accepts Start from Requested");
        match sign_ephemeral_event_bytes(key, message) {
            Ok(signature) => {
                let terminal = state
                    .step(sign_event_flow::Event::Signed)
                    .expect("sign_event_flow declares Signed");
                debug_assert_eq!(terminal, sign_event_flow::State::Signed);
                SignEventOutcome::Signed(signature)
            }
            Err(code) => {
                let terminal = state
                    .step(sign_event_flow::Event::Rejected)
                    .expect("sign_event_flow declares Rejected");
                debug_assert_eq!(terminal, sign_event_flow::State::Rejected);
                SignEventOutcome::Rejected(code)
            }
        }
    }
}

/// Typed answer of the single `UnlockPrimary` operation.
pub enum UnlockPrimaryOutcome {
    Unlocked(UnlockedKey),
    Rejected(WriteErrorCode),
}

impl UnlockPrimaryOutcome {
    pub fn terminal_state(&self) -> unlock_primary_flow::State {
        match self {
            Self::Unlocked(_) => unlock_primary_flow::State::Unlocked,
            Self::Rejected(_) => unlock_primary_flow::State::Rejected,
        }
    }

    pub fn into_result(self) -> Result<UnlockedKey, WriteErrorCode> {
        match self {
            Self::Unlocked(key) => Ok(key),
            Self::Rejected(code) => Err(code),
        }
    }
}

/// The single public `UnlockPrimary` operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct UnlockPrimaryTask;

impl UnlockPrimaryTask {
    pub fn new() -> Self {
        Self
    }

    pub fn unlock(
        &self,
        path: &Path,
        expected_public_key: &SignerPublicKey,
        passphrase: &mut PassphraseBytes,
    ) -> UnlockPrimaryOutcome {
        let mut state = unlock_primary_flow::State::Requested;
        state = state
            .step(unlock_primary_flow::Event::Start)
            .expect("unlock_primary_flow accepts Start from Requested");
        let (pem, snapshot) = match read_key_file(path) {
            Ok(value) => {
                state = state
                    .step(unlock_primary_flow::Event::Read)
                    .expect("unlock_primary_flow accepts Read from Reading");
                value
            }
            Err(code) => {
                passphrase.zeroize_now();
                let terminal = state
                    .step(unlock_primary_flow::Event::ReadRejected)
                    .expect("unlock_primary_flow declares ReadRejected");
                debug_assert_eq!(terminal, unlock_primary_flow::State::Rejected);
                return UnlockPrimaryOutcome::Rejected(code);
            }
        };
        let decrypted = decrypt_ed25519_key(&pem, passphrase.as_bytes());
        // The passphrase is zeroized on every path immediately after OpenSSL decryption.
        passphrase.zeroize_now();
        let (key, public_key) = match decrypted {
            Ok(value) => {
                state = state
                    .step(unlock_primary_flow::Event::Decrypted)
                    .expect("unlock_primary_flow accepts Decrypted from Decrypting");
                value
            }
            Err(code) => {
                let terminal = state
                    .step(unlock_primary_flow::Event::DecryptRejected)
                    .expect("unlock_primary_flow declares DecryptRejected");
                debug_assert_eq!(terminal, unlock_primary_flow::State::Rejected);
                return UnlockPrimaryOutcome::Rejected(code);
            }
        };
        if public_key != *expected_public_key {
            // Drop the decrypted key immediately and stay locked.
            drop(key);
            let terminal = state
                .step(unlock_primary_flow::Event::IdentityRejected)
                .expect("unlock_primary_flow declares IdentityRejected");
            debug_assert_eq!(terminal, unlock_primary_flow::State::Rejected);
            return UnlockPrimaryOutcome::Rejected(WriteErrorCode::SignerIdentityMismatch);
        }
        state = state
            .step(unlock_primary_flow::Event::IdentityMatched)
            .expect("unlock_primary_flow accepts IdentityMatched");
        let unlocked = install_unlocked_key(key, public_key, snapshot);
        let terminal = state
            .step(unlock_primary_flow::Event::Installed)
            .expect("unlock_primary_flow declares Installed");
        debug_assert_eq!(terminal, unlock_primary_flow::State::Unlocked);
        UnlockPrimaryOutcome::Unlocked(unlocked)
    }
}

/// Typed answer of the single `UnlockSecondary` operation.
pub enum UnlockSecondaryOutcome {
    Unlocked(UnlockedEvmKey),
    Rejected(WriteErrorCode),
}

impl UnlockSecondaryOutcome {
    pub fn terminal_state(&self) -> unlock_secondary_flow::State {
        match self {
            Self::Unlocked(_) => unlock_secondary_flow::State::Unlocked,
            Self::Rejected(_) => unlock_secondary_flow::State::Rejected,
        }
    }

    pub fn into_result(self) -> Result<UnlockedEvmKey, WriteErrorCode> {
        match self {
            Self::Unlocked(key) => Ok(key),
            Self::Rejected(code) => Err(code),
        }
    }
}

/// The single public `UnlockSecondary` operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct UnlockSecondaryTask;

impl UnlockSecondaryTask {
    pub fn new() -> Self {
        Self
    }

    pub fn unlock(
        &self,
        path: &Path,
        expected_public_key: &EvmPublicKey,
        expected_address: &EvmAddress,
        passphrase: &mut PassphraseBytes,
    ) -> UnlockSecondaryOutcome {
        let mut state = unlock_secondary_flow::State::Requested;
        state = state
            .step(unlock_secondary_flow::Event::Start)
            .expect("unlock_secondary_flow accepts Start from Requested");
        let (pem, snapshot) = match read_key_file(path) {
            Ok(value) => {
                state = state
                    .step(unlock_secondary_flow::Event::Read)
                    .expect("unlock_secondary_flow accepts Read from Reading");
                value
            }
            Err(code) => {
                passphrase.zeroize_now();
                let terminal = state
                    .step(unlock_secondary_flow::Event::ReadRejected)
                    .expect("unlock_secondary_flow declares ReadRejected");
                debug_assert_eq!(terminal, unlock_secondary_flow::State::Rejected);
                return UnlockSecondaryOutcome::Rejected(code);
            }
        };
        let decrypted = decrypt_evm_key(&pem, passphrase.as_bytes());
        // The passphrase is zeroized on every path immediately after OpenSSL decryption.
        passphrase.zeroize_now();
        let (key, public_key, address) = match decrypted {
            Ok(value) => {
                state = state
                    .step(unlock_secondary_flow::Event::Decrypted)
                    .expect("unlock_secondary_flow accepts Decrypted from Decrypting");
                value
            }
            Err(code) => {
                let terminal = state
                    .step(unlock_secondary_flow::Event::DecryptRejected)
                    .expect("unlock_secondary_flow declares DecryptRejected");
                debug_assert_eq!(terminal, unlock_secondary_flow::State::Rejected);
                return UnlockSecondaryOutcome::Rejected(code);
            }
        };
        if public_key != *expected_public_key || address != *expected_address {
            drop(key);
            let terminal = state
                .step(unlock_secondary_flow::Event::IdentityRejected)
                .expect("unlock_secondary_flow declares IdentityRejected");
            debug_assert_eq!(terminal, unlock_secondary_flow::State::Rejected);
            return UnlockSecondaryOutcome::Rejected(WriteErrorCode::SignerIdentityMismatch);
        }
        state = state
            .step(unlock_secondary_flow::Event::IdentityMatched)
            .expect("unlock_secondary_flow accepts IdentityMatched");
        let unlocked = install_unlocked_evm_key(key, public_key, address, snapshot);
        let terminal = state
            .step(unlock_secondary_flow::Event::Installed)
            .expect("unlock_secondary_flow declares Installed");
        debug_assert_eq!(terminal, unlock_secondary_flow::State::Unlocked);
        UnlockSecondaryOutcome::Unlocked(unlocked)
    }
}

/// Input to the single `Probe` operation. `Actual` probes the linked OpenSSL
/// library; the injected variants keep the legacy Ed25519-only and additive
/// secp256k1 capability injection entry points.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeInput {
    Actual,
    With {
        version_number: i64,
        ed25519_generation_ok: bool,
    },
    WithAlgorithms {
        version_number: i64,
        ed25519_generation_ok: bool,
        secp256k1_generation_ok: bool,
    },
}

impl ProbeInput {
    pub const fn with_ed25519(version_number: i64, ed25519_generation_ok: bool) -> Self {
        Self::With {
            version_number,
            ed25519_generation_ok,
        }
    }

    pub const fn with_algorithms(
        version_number: i64,
        ed25519_generation_ok: bool,
        secp256k1_generation_ok: bool,
    ) -> Self {
        Self::WithAlgorithms {
            version_number,
            ed25519_generation_ok,
            secp256k1_generation_ok,
        }
    }
}

/// Typed answer of the single `Probe` operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeOutcome {
    Capabilities(OpenSslCapabilities),
    Unavailable(WriteErrorCode),
}

impl ProbeOutcome {
    pub fn terminal_state(self) -> probe_flow::State {
        match self {
            Self::Capabilities(_) => probe_flow::State::Capabilities,
            Self::Unavailable(_) => probe_flow::State::Unavailable,
        }
    }

    pub fn into_result(self) -> Result<OpenSslCapabilities, WriteErrorCode> {
        match self {
            Self::Capabilities(capabilities) => Ok(capabilities),
            Self::Unavailable(code) => Err(code),
        }
    }
}

/// The single public `Probe` operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ProbeTask;

impl ProbeTask {
    pub fn new() -> Self {
        Self
    }

    pub fn probe(&self, input: ProbeInput) -> ProbeOutcome {
        let mut state = probe_flow::State::Requested;
        state = state
            .step(probe_flow::Event::Start)
            .expect("probe_flow accepts Start from Requested");
        let result = match input {
            ProbeInput::Actual => probe_actual(),
            ProbeInput::With {
                version_number,
                ed25519_generation_ok,
            } => probe_with_algorithms(version_number, ed25519_generation_ok, false),
            ProbeInput::WithAlgorithms {
                version_number,
                ed25519_generation_ok,
                secp256k1_generation_ok,
            } => probe_with_algorithms(
                version_number,
                ed25519_generation_ok,
                secp256k1_generation_ok,
            ),
        };
        match result {
            Ok(capabilities) => {
                let terminal = state
                    .step(probe_flow::Event::Probed)
                    .expect("probe_flow declares Capabilities");
                debug_assert_eq!(terminal, probe_flow::State::Capabilities);
                ProbeOutcome::Capabilities(capabilities)
            }
            Err(code) => {
                let terminal = state
                    .step(probe_flow::Event::Unsupported)
                    .expect("probe_flow declares Unavailable");
                debug_assert_eq!(terminal, probe_flow::State::Unavailable);
                ProbeOutcome::Unavailable(code)
            }
        }
    }
}

/// Typed answer of the single `Harden` operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HardenOutcome {
    Hardened,
    Failed(WriteErrorCode),
}

impl HardenOutcome {
    pub fn terminal_state(self) -> harden_flow::State {
        match self {
            Self::Hardened => harden_flow::State::Hardened,
            Self::Failed(_) => harden_flow::State::Failed,
        }
    }

    pub fn into_result(self) -> Result<(), WriteErrorCode> {
        match self {
            Self::Hardened => Ok(()),
            Self::Failed(code) => Err(code),
        }
    }
}

/// The single public `Harden` operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct HardenTask;

impl HardenTask {
    pub fn new() -> Self {
        Self
    }

    pub fn harden(&self) -> HardenOutcome {
        let mut state = harden_flow::State::Requested;
        state = state
            .step(harden_flow::Event::Start)
            .expect("harden_flow accepts Start from Requested");
        match harden_process_actual() {
            Ok(()) => {
                let terminal = state
                    .step(harden_flow::Event::Hardened)
                    .expect("harden_flow declares Hardened");
                debug_assert_eq!(terminal, harden_flow::State::Hardened);
                HardenOutcome::Hardened
            }
            Err(code) => {
                let terminal = state
                    .step(harden_flow::Event::Failed)
                    .expect("harden_flow declares Failed");
                debug_assert_eq!(terminal, harden_flow::State::Failed);
                HardenOutcome::Failed(code)
            }
        }
    }
}

/// Typed answer of the single `InspectKey` operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InspectKeyOutcome {
    Snapshot(KeyFileSnapshot),
    Rejected(WriteErrorCode),
}

impl InspectKeyOutcome {
    pub fn terminal_state(&self) -> inspect_key_flow::State {
        match self {
            Self::Snapshot(_) => inspect_key_flow::State::Inspected,
            Self::Rejected(_) => inspect_key_flow::State::Rejected,
        }
    }

    pub fn into_result(self) -> Result<KeyFileSnapshot, WriteErrorCode> {
        match self {
            Self::Snapshot(snapshot) => Ok(snapshot),
            Self::Rejected(code) => Err(code),
        }
    }
}

/// The single public `InspectKey` operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct InspectKeyTask;

impl InspectKeyTask {
    pub fn new() -> Self {
        Self
    }

    pub fn inspect(&self, path: &Path) -> InspectKeyOutcome {
        let mut state = inspect_key_flow::State::Requested;
        state = state
            .step(inspect_key_flow::Event::Start)
            .expect("inspect_key_flow accepts Start from Requested");
        match inspect_key_file(path) {
            Ok(snapshot) => {
                let terminal = state
                    .step(inspect_key_flow::Event::Inspected)
                    .expect("inspect_key_flow declares Inspected");
                debug_assert_eq!(terminal, inspect_key_flow::State::Inspected);
                InspectKeyOutcome::Snapshot(snapshot)
            }
            Err(code) => {
                let terminal = state
                    .step(inspect_key_flow::Event::Rejected)
                    .expect("inspect_key_flow declares Rejected");
                debug_assert_eq!(terminal, inspect_key_flow::State::Rejected);
                InspectKeyOutcome::Rejected(code)
            }
        }
    }
}

/// Minimum OpenSSL version number accepted for EVP Ed25519 one-shot signing
/// (OpenSSL 1.1.1).
pub const MIN_OPENSSL_NUMBER: i64 = 0x1010_1000;

/// OpenSSL capability report returned by the startup probe. Contains no key
/// material or environment details beyond the public library version.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpenSslCapabilities {
    pub version_number: i64,
    pub provider: SignerProvider,
    secp256k1_supported: bool,
}

impl OpenSslCapabilities {
    pub fn version_number(&self) -> i64 {
        self.version_number
    }

    pub fn provider(&self) -> SignerProvider {
        self.provider
    }

    /// Whether OpenSSL secp256k1 key generation and ECDSA sign/verify passed
    /// the startup probe. A false value fails the EVM slot closed without
    /// changing the legacy Ed25519 slot behaviour.
    pub fn secp256k1_supported(&self) -> bool {
        self.secp256k1_supported
    }
}

fn evaluate_version(version_number: i64) -> Result<(), WriteErrorCode> {
    if version_number < MIN_OPENSSL_NUMBER {
        return Err(WriteErrorCode::OpenSslUnsupported);
    }
    Ok(())
}

fn probe_with_algorithms(
    version_number: i64,
    ed25519_generation_ok: bool,
    secp256k1_ok: bool,
) -> Result<OpenSslCapabilities, WriteErrorCode> {
    evaluate_version(version_number)?;
    if !ed25519_generation_ok {
        return Err(WriteErrorCode::OpenSslUnsupported);
    }
    Ok(OpenSslCapabilities {
        version_number,
        provider: SignerProvider::OpenSsl,
        secp256k1_supported: secp256k1_ok,
    })
}

fn probe_actual() -> Result<OpenSslCapabilities, WriteErrorCode> {
    let version_number = openssl::version::number();
    let ed25519_ok = match openssl::pkey::PKey::generate_ed25519() {
        Ok(key) => {
            key.id() == openssl::pkey::Id::ED25519
                && key
                    .raw_public_key()
                    .map(|raw| raw.len() == 32)
                    .unwrap_or(false)
        }
        Err(_) => false,
    };
    let secp256k1_ok = ed25519_ok && probe_secp256k1();
    probe_with_algorithms(version_number, ed25519_ok, secp256k1_ok)
}

#[cfg(unix)]
unsafe extern "C" {
    fn setrlimit(resource: i32, rlim: *const Rlimit) -> i32;
}

#[cfg(unix)]
#[repr(C)]
struct Rlimit {
    rlim_cur: u64,
    rlim_max: u64,
}

#[cfg(unix)]
fn harden_process_actual() -> Result<(), WriteErrorCode> {
    // RLIMIT_CORE is 4 on both Linux and macOS. Lowering both the soft and
    // hard limit to zero prevents core dumps from capturing the unlocked key.
    const RLIMIT_CORE: i32 = 4;
    let limit = Rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    let result = unsafe { setrlimit(RLIMIT_CORE, &limit) };
    if result == 0 {
        Ok(())
    } else {
        Err(WriteErrorCode::SignerUnavailable)
    }
}

#[cfg(not(unix))]
fn harden_process_actual() -> Result<(), WriteErrorCode> {
    Err(WriteErrorCode::SignerUnavailable)
}

pub(crate) fn verify_message_task(
    public_key: &SignerPublicKey,
    message: &[u8],
    signature: &SignatureBytes,
) -> Result<(), WriteErrorCode> {
    verify_message_bytes(public_key, message, signature)
}

pub(crate) fn verify_evm_digest_task(
    public_key: &EvmPublicKey,
    address: &EvmAddress,
    digest: &MessageDigest,
    signature: &EvmSignature,
) -> Result<(), WriteErrorCode> {
    verify_evm_digest_bytes(public_key, address, digest, signature)
}

