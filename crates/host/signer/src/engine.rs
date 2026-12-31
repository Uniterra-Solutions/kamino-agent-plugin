//! Signer Host unlock cache and request policy.
//!
//! The engine is independent of sockets and wall-clock APIs: callers inject
//! one monotonic elapsed millisecond timestamp per runtime event so idle
//! timeout, cooldown, event expiry and key-change behavior can be tested
//! deterministically without sleeping. The elapsed time base is process-local
//! and never mixed with the CLI Host wall-clock timestamp base.
//!
//! The legacy single-key startup is represented as one Solana Ed25519 slot.
//! An optional EVM ECDSA slot has its own key file, unlock state, idle
//! timeout, failure counter, cooldown and audit events. Unlocking one slot
//! never authorizes the other slot.

use std::collections::BTreeMap;
use std::path::PathBuf;

use sha2::{Digest, Sha256};
use uniclaviger_data::bridge::{BridgeTransferId, BridgeWriteStep};
use uniclaviger_data::shapes::{Network, RequestId};
use uniclaviger_component_write_transaction::{
    AuthorizeEventUseInput, AuthorizeEventUseOutcome, AuthorizeEventUseTask,
    AuthorizeSignatureInput, AuthorizeSignatureOutcome, AuthorizeSignatureTask,
    EventAccountPublicBinding, EventAccountUseState, MatchIdentityInput, MatchIdentityOutcome,
    MatchIdentityTask,
};
use uniclaviger_data::signer::{
    EvmAddress, EvmPublicKey, SIGNER_EVENT_ACCOUNT_CAPABILITY_TTL_MS, SIGNER_PROTOCOL_VERSION,
    SIGNER_PROTOCOL_VERSION_V2, SignMessageRequest, SignMessageRequestV2, SignatureScheme,
    SignedMessage, SignedMessageV2, SignerAllocateEventAccountRequest, SignerCapability,
    SignerChain, SignerEventAccountAllocation, SignerEventAccountCapability,
    SignerEventAccountHandle, SignerEventAccountRetirement, SignerEventAccountSignature,
    SignerGetIdentityRequestV2, SignerIdentity, SignerIdentityV2, SignerKeySlot,
    SignerProtocolError, SignerProvider,
    SignerRetireEventAccountRequest, SignerSignEventAccountRequest, SignerSignature,
    SignerSlotIdentity, SignerSlotPublicIdentity, SignerState,
};
use uniclaviger_data::write::{
    MAX_TRANSACTION_BYTES, MessageDigest, SignerPublicKey, SignerSocketPath, WriteErrorCode,
};
use uniclaviger_kernel::machine;
use uniclaviger_openssl_signer::{
    DestroyKeyInput, DestroyKeyTask, EphemeralEventKey, GenerateEventKeyOutcome,
    GenerateEventKeyTask, InspectKeyTask, KeyFileSnapshot, OpenSslCapabilities, PassphraseBytes,
    ProbeInput, ProbeTask, SignDigestOutcome, SignDigestTask, SignEventOutcome as OpenSslSignEventOutcome,
    SignEventTask as OpenSslSignEventTask, SignMessageOutcome, SignMessageTask,
    UnlockPrimaryOutcome, UnlockPrimaryTask, UnlockSecondaryOutcome, UnlockSecondaryTask,
    UnlockedEvmKey, UnlockedKey, verify_message,
};

use crate::host_internal::RuntimeHandles;
use crate::signer_unlock_flow;

pub const DEFAULT_IDLE_TIMEOUT_SECS: u64 = 300;
pub const MIN_IDLE_TIMEOUT_SECS: u64 = 1;
pub const MAX_IDLE_TIMEOUT_SECS: u64 = 86_400;
pub const DEFAULT_MAX_FRAME_BYTES: u32 = 65_536;
pub const MIN_MAX_FRAME_BYTES: u32 = 128;
pub const MAX_MAX_FRAME_BYTES: u32 = 1_048_576;
pub const DEFAULT_MAX_UNLOCK_ATTEMPTS: u32 = 5;
pub const MIN_MAX_UNLOCK_ATTEMPTS: u32 = 1;
pub const MAX_MAX_UNLOCK_ATTEMPTS: u32 = 100;
pub const DEFAULT_COOLDOWN_SECS: u64 = 30;
pub const MIN_COOLDOWN_SECS: u64 = 1;
pub const MAX_COOLDOWN_SECS: u64 = 3_600;
pub const DEFAULT_SOCKET_TIMEOUT_SECS: u64 = 5;
pub const MIN_SOCKET_TIMEOUT_SECS: u64 = 1;
pub const MAX_SOCKET_TIMEOUT_SECS: u64 = 60;

/// Reason recorded when the cached key is cleared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LockReason {
    Explicit,
    IdleTimeout,
    ProcessEnd,
    KeyFileChanged,
}

impl LockReason {
    pub const fn as_str(self) -> &'static str {
        match self {
            LockReason::Explicit => "explicit",
            LockReason::IdleTimeout => "idle_timeout",
            LockReason::ProcessEnd => "process_end",
            LockReason::KeyFileChanged => "key_file_changed",
        }
    }
}

/// Audit record that never carries a passphrase, private key or key bytes.
/// Every event names the slot it belongs to so Solana and EVM audit trails
/// stay distinct.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditEvent {
    time_ms: u64,
    slot: SignerKeySlot,
    event_account: bool,
    event: &'static str,
    detail: String,
}

impl AuditEvent {
    fn new(
        time_ms: u64,
        slot: SignerKeySlot,
        event: &'static str,
        detail: impl Into<String>,
    ) -> Self {
        Self {
            time_ms,
            slot,
            event_account: false,
            event,
            detail: detail.into(),
        }
    }

    fn new_event_account(time_ms: u64, event: &'static str, detail: impl Into<String>) -> Self {
        Self {
            time_ms,
            slot: SignerKeySlot::SolanaEd25519,
            event_account: true,
            event,
            detail: detail.into(),
        }
    }

    pub fn time_ms(&self) -> u64 {
        self.time_ms
    }

    pub fn slot(&self) -> SignerKeySlot {
        self.slot
    }

    /// True when this audit record belongs to a controlled one-time event
    /// account capability rather than either unlockable key slot.
    pub fn is_event_account(&self) -> bool {
        self.event_account
    }

    pub fn event(&self) -> &'static str {
        self.event
    }

    pub fn detail(&self) -> &str {
        &self.detail
    }
}

/// Complete Signer Host configuration held by `uniclaviger-signer serve`.
#[derive(Debug, Clone)]
pub struct SignerHostConfig {
    sign_socket: SignerSocketPath,
    control_socket: SignerSocketPath,
    key_path: PathBuf,
    public_key: SignerPublicKey,
    evm_key_path: Option<PathBuf>,
    evm_public_key: Option<EvmPublicKey>,
    evm_address: Option<EvmAddress>,
    idle_timeout_secs: u64,
    provider: SignerProvider,
    openssl_path: Option<PathBuf>,
    max_frame_bytes: u32,
    max_unlock_attempts: u32,
    cooldown_secs: u64,
    socket_timeout_secs: u64,
}

impl SignerHostConfig {
    pub fn new(
        sign_socket: SignerSocketPath,
        control_socket: SignerSocketPath,
        key_path: PathBuf,
        public_key: SignerPublicKey,
    ) -> Self {
        Self {
            sign_socket,
            control_socket,
            key_path,
            public_key,
            evm_key_path: None,
            evm_public_key: None,
            evm_address: None,
            idle_timeout_secs: DEFAULT_IDLE_TIMEOUT_SECS,
            provider: SignerProvider::OpenSsl,
            openssl_path: None,
            max_frame_bytes: DEFAULT_MAX_FRAME_BYTES,
            max_unlock_attempts: DEFAULT_MAX_UNLOCK_ATTEMPTS,
            cooldown_secs: DEFAULT_COOLDOWN_SECS,
            socket_timeout_secs: DEFAULT_SOCKET_TIMEOUT_SECS,
        }
    }

    /// Add the independent EVM ECDSA slot. The key file must be a separate,
    /// absolute path distinct from the Solana slot's key file.
    pub fn with_evm_slot(
        mut self,
        key_path: PathBuf,
        public_key: EvmPublicKey,
        address: EvmAddress,
    ) -> Result<Self, WriteErrorCode> {
        if key_path.as_os_str().is_empty()
            || !key_path.is_absolute()
            || key_path.to_string_lossy().contains('\0')
            || key_path == self.key_path
        {
            return Err(WriteErrorCode::ContractViolation);
        }
        self.evm_key_path = Some(key_path);
        self.evm_public_key = Some(public_key);
        self.evm_address = Some(address);
        Ok(self)
    }

    pub fn with_idle_timeout_secs(mut self, seconds: u64) -> Result<Self, WriteErrorCode> {
        if !(MIN_IDLE_TIMEOUT_SECS..=MAX_IDLE_TIMEOUT_SECS).contains(&seconds) {
            return Err(WriteErrorCode::ContractViolation);
        }
        self.idle_timeout_secs = seconds;
        Ok(self)
    }

    pub fn with_provider(mut self, provider: SignerProvider) -> Result<Self, WriteErrorCode> {
        if provider != SignerProvider::OpenSsl {
            return Err(WriteErrorCode::HardwareSignerUnavailable);
        }
        self.provider = provider;
        Ok(self)
    }

    pub fn with_openssl_path(mut self, path: Option<PathBuf>) -> Result<Self, WriteErrorCode> {
        if let Some(value) = &path
            && value.as_os_str().is_empty()
        {
            return Err(WriteErrorCode::ContractViolation);
        }
        self.openssl_path = path;
        Ok(self)
    }

    pub fn with_max_frame_bytes(mut self, bytes: u32) -> Result<Self, WriteErrorCode> {
        if !(MIN_MAX_FRAME_BYTES..=MAX_MAX_FRAME_BYTES).contains(&bytes) {
            return Err(WriteErrorCode::ContractViolation);
        }
        self.max_frame_bytes = bytes;
        Ok(self)
    }

    pub fn with_max_unlock_attempts(mut self, attempts: u32) -> Result<Self, WriteErrorCode> {
        if !(MIN_MAX_UNLOCK_ATTEMPTS..=MAX_MAX_UNLOCK_ATTEMPTS).contains(&attempts) {
            return Err(WriteErrorCode::ContractViolation);
        }
        self.max_unlock_attempts = attempts;
        Ok(self)
    }

    pub fn with_cooldown_secs(mut self, seconds: u64) -> Result<Self, WriteErrorCode> {
        if !(MIN_COOLDOWN_SECS..=MAX_COOLDOWN_SECS).contains(&seconds) {
            return Err(WriteErrorCode::ContractViolation);
        }
        self.cooldown_secs = seconds;
        Ok(self)
    }

    pub fn with_socket_timeout_secs(mut self, seconds: u64) -> Result<Self, WriteErrorCode> {
        if !(MIN_SOCKET_TIMEOUT_SECS..=MAX_SOCKET_TIMEOUT_SECS).contains(&seconds) {
            return Err(WriteErrorCode::ContractViolation);
        }
        self.socket_timeout_secs = seconds;
        Ok(self)
    }

    pub fn validate(&self) -> Result<(), WriteErrorCode> {
        if self.sign_socket.as_str() == self.control_socket.as_str() {
            return Err(WriteErrorCode::ContractViolation);
        }
        if !self.key_path.is_absolute() || self.key_path.to_string_lossy().contains('\0') {
            return Err(WriteErrorCode::ContractViolation);
        }
        match (&self.evm_key_path, &self.evm_public_key, &self.evm_address) {
            (Some(key_path), Some(_), Some(_)) => {
                if !key_path.is_absolute()
                    || key_path.to_string_lossy().contains('\0')
                    || key_path == &self.key_path
                {
                    return Err(WriteErrorCode::ContractViolation);
                }
            }
            (None, None, None) => {}
            _ => return Err(WriteErrorCode::ContractViolation),
        }
        if self.provider != SignerProvider::OpenSsl {
            return Err(WriteErrorCode::HardwareSignerUnavailable);
        }
        if !(MIN_IDLE_TIMEOUT_SECS..=MAX_IDLE_TIMEOUT_SECS).contains(&self.idle_timeout_secs)
            || !(MIN_MAX_FRAME_BYTES..=MAX_MAX_FRAME_BYTES).contains(&self.max_frame_bytes)
            || !(MIN_MAX_UNLOCK_ATTEMPTS..=MAX_MAX_UNLOCK_ATTEMPTS)
                .contains(&self.max_unlock_attempts)
            || !(MIN_COOLDOWN_SECS..=MAX_COOLDOWN_SECS).contains(&self.cooldown_secs)
            || !(MIN_SOCKET_TIMEOUT_SECS..=MAX_SOCKET_TIMEOUT_SECS)
                .contains(&self.socket_timeout_secs)
        {
            return Err(WriteErrorCode::ContractViolation);
        }
        Ok(())
    }

    pub fn sign_socket(&self) -> &SignerSocketPath {
        &self.sign_socket
    }

    pub fn control_socket(&self) -> &SignerSocketPath {
        &self.control_socket
    }

    pub fn key_path(&self) -> &PathBuf {
        &self.key_path
    }

    pub fn public_key(&self) -> &SignerPublicKey {
        &self.public_key
    }

    pub fn evm_key_path(&self) -> Option<&PathBuf> {
        self.evm_key_path.as_ref()
    }

    pub fn evm_public_key(&self) -> Option<&EvmPublicKey> {
        self.evm_public_key.as_ref()
    }

    pub fn evm_address(&self) -> Option<&EvmAddress> {
        self.evm_address.as_ref()
    }

    pub fn idle_timeout_secs(&self) -> u64 {
        self.idle_timeout_secs
    }

    pub fn idle_timeout_ms(&self) -> u64 {
        self.idle_timeout_secs.saturating_mul(1_000)
    }

    pub fn provider(&self) -> SignerProvider {
        self.provider
    }

    pub fn openssl_path(&self) -> Option<&PathBuf> {
        self.openssl_path.as_ref()
    }

    pub fn max_frame_bytes(&self) -> u32 {
        self.max_frame_bytes
    }

    pub fn max_unlock_attempts(&self) -> u32 {
        self.max_unlock_attempts
    }

    pub fn cooldown_secs(&self) -> u64 {
        self.cooldown_secs
    }

    pub fn cooldown_ms(&self) -> u64 {
        self.cooldown_secs.saturating_mul(1_000)
    }

    pub fn socket_timeout_secs(&self) -> u64 {
        self.socket_timeout_secs
    }
}

/// Per-slot cached unlock state. Generic over the opaque unlocked key type so
/// Solana and EVM keys cannot be interchanged.
struct SlotRuntime<K> {
    key_snapshot: KeyFileSnapshot,
    state: signer_unlock_flow::State,
    unlocked: Option<K>,
    unlocked_at_ms: Option<u64>,
    last_successful_sign_ms: Option<u64>,
    idle_deadline_ms: Option<u64>,
    failed_unlock_attempts: u32,
    cooldown_until_ms: Option<u64>,
}

impl<K> SlotRuntime<K> {
    fn new(key_snapshot: KeyFileSnapshot) -> Self {
        Self {
            key_snapshot,
            state: signer_unlock_flow::State::Locked,
            unlocked: None,
            unlocked_at_ms: None,
            last_successful_sign_ms: None,
            idle_deadline_ms: None,
            failed_unlock_attempts: 0,
            cooldown_until_ms: None,
        }
    }

    fn is_unlocked(&self) -> bool {
        self.state == signer_unlock_flow::State::Unlocked
    }

    fn is_locked(&self) -> bool {
        self.state == signer_unlock_flow::State::Locked
    }

    fn apply_event(&mut self, event: signer_unlock_flow::Event) {
        self.state = self
            .state
            .step(event)
            .expect("signer_unlock_flow declares every cell");
    }

    fn cooldown_effective(&self, now_ms: u64) -> bool {
        self.cooldown_until_ms
            .is_some_and(|deadline| before_elapsed_deadline(now_ms, deadline))
    }

    fn expire_cooldown(&mut self, now_ms: u64) {
        if let Some(deadline) = self.cooldown_until_ms {
            if before_elapsed_deadline(now_ms, deadline) {
                return;
            }
            self.cooldown_until_ms = None;
            self.failed_unlock_attempts = 0;
        }
    }

    fn record_unlock_failure(&mut self, now_ms: u64, max_attempts: u32, cooldown_ms: u64) {
        self.failed_unlock_attempts = self.failed_unlock_attempts.saturating_add(1);
        if self.failed_unlock_attempts >= max_attempts {
            self.cooldown_until_ms = Some(elapsed_deadline(now_ms, cooldown_ms));
        }
    }

    fn record_unlock_success(&mut self, key: K, snapshot: KeyFileSnapshot, now_ms: u64, idle_ms: u64) {
        self.key_snapshot = snapshot;
        self.unlocked = Some(key);
        self.apply_event(signer_unlock_flow::Event::UnlockOk);
        self.unlocked_at_ms = Some(now_ms);
        self.last_successful_sign_ms = None;
        self.idle_deadline_ms = Some(elapsed_deadline(now_ms, idle_ms));
        self.failed_unlock_attempts = 0;
        self.cooldown_until_ms = None;
    }

    fn due_lock_reason(
        &self,
        key_path: &std::path::Path,
        now_ms: u64,
    ) -> Option<LockReason> {
        if !self.is_unlocked() {
            return None;
        }
        match InspectKeyTask::new().inspect(key_path).into_result() {
            Ok(current) if current == self.key_snapshot => {}
            _ => return Some(LockReason::KeyFileChanged),
        }
        if self
            .idle_deadline_ms
            .is_some_and(|deadline| elapsed_deadline_reached(now_ms, deadline))
        {
            return Some(LockReason::IdleTimeout);
        }
        None
    }
}

fn signer_state(state: signer_unlock_flow::State) -> SignerState {
    if state == signer_unlock_flow::State::Unlocked {
        SignerState::Unlocked
    } else {
        SignerState::Locked
    }
}

fn configured_public_identity(
    config: &SignerHostConfig,
    slot: SignerKeySlot,
    state: SignerState,
) -> Result<SignerSlotIdentity, SignerProtocolError> {
    match slot {
        SignerKeySlot::SolanaEd25519 => {
            Ok(SignerSlotIdentity::solana_ed25519(config.public_key.clone(), state))
        }
        SignerKeySlot::EvmEcdsa => {
            let public_key = config
                .evm_public_key()
                .ok_or(SignerProtocolError::UnsupportedCapability)?;
            let address = config
                .evm_address()
                .ok_or(SignerProtocolError::UnsupportedCapability)?;
            Ok(SignerSlotIdentity::evm_ecdsa(
                public_key.clone(),
                address.clone(),
                state,
            ))
        }
    }
}

fn unsupported_provider_error(provider: SignerProvider) -> WriteErrorCode {
    if provider == SignerProvider::Hardware {
        WriteErrorCode::HardwareSignerUnavailable
    } else {
        WriteErrorCode::SignerProviderUnsupported
    }
}

/// Single monotonic elapsed deadline calculation for the Signer Host.
fn elapsed_deadline(now_ms: u64, duration_ms: u64) -> u64 {
    now_ms.saturating_add(duration_ms)
}

/// Single monotonic elapsed deadline comparison: reached at `now >= deadline`.
fn elapsed_deadline_reached(now_ms: u64, deadline_ms: u64) -> bool {
    now_ms >= deadline_ms
}

/// True while still before a monotonic elapsed deadline: `now < deadline`.
fn before_elapsed_deadline(now_ms: u64, deadline_ms: u64) -> bool {
    now_ms < deadline_ms
}

fn lock_state_event(reason: LockReason) -> signer_unlock_flow::Event {
    match reason {
        LockReason::Explicit => signer_unlock_flow::Event::Lock,
        LockReason::IdleTimeout => signer_unlock_flow::Event::IdleTimeout,
        LockReason::ProcessEnd => signer_unlock_flow::Event::ProcessEnd,
        LockReason::KeyFileChanged => signer_unlock_flow::Event::KeyFileChanged,
    }
}

fn clear_slot_runtime<K>(runtime: &mut SlotRuntime<K>, destroy: impl FnOnce(K)) -> bool {
    let was_unlocked = runtime.is_unlocked();
    if let Some(key) = runtime.unlocked.take() {
        destroy(key);
    }
    runtime.unlocked_at_ms = None;
    runtime.last_successful_sign_ms = None;
    runtime.idle_deadline_ms = None;
    was_unlocked
}

fn apply_locked_state<K>(
    runtime: &mut SlotRuntime<K>,
    now_ms: u64,
    reason: LockReason,
    slot: SignerKeySlot,
    audit: &mut Vec<AuditEvent>,
    was_unlocked: bool,
) {
    runtime.apply_event(lock_state_event(reason));
    if was_unlocked || reason == LockReason::Explicit {
        audit.push(AuditEvent::new(now_ms, slot, "locked", reason.as_str()));
    }
}

machine! {
    /// Unlock operation: select the slot, honor the runtime cooldown-effective
    /// event, verify key file and identity, then install or reject the key.
    /// Every other cell is an explicit reject returning `None`.
    pub unlock_flow {
        initial: Requested;
        states { Requested, VerifyingKey, Installing }
        terminal { Unlocked, Rejected, Unavailable }
        events {
            Start, CooldownEffective, AlreadyUnlocked, SlotUnavailable,
            KeyVerified, KeyRejected, Installed
        }
        open {}
        transitions {
            Requested {
                Start => VerifyingKey,
                CooldownEffective => Rejected,
                AlreadyUnlocked => Unlocked,
                SlotUnavailable => Unavailable,
            }
            VerifyingKey {
                KeyVerified => Installing,
                KeyRejected => Rejected,
            }
            Installing { Installed => Unlocked }
        }
        reject {
            Requested { KeyVerified, KeyRejected, Installed }
            VerifyingKey {
                Start, CooldownEffective, AlreadyUnlocked, SlotUnavailable, Installed,
            }
            Installing {
                Start, CooldownEffective, AlreadyUnlocked, SlotUnavailable,
                KeyVerified, KeyRejected,
            }
        }
    }
}

/// Input to the single `Unlock` operation.
#[derive(Debug)]
pub struct UnlockInput {
    pub slot: SignerKeySlot,
    pub passphrase: PassphraseBytes,
    pub now_ms: u64,
}

/// Typed answer of the single `Unlock` operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnlockOutcome {
    Unlocked(SignerSlotIdentity),
    Rejected(WriteErrorCode),
    Unavailable,
}

impl UnlockOutcome {
    pub fn terminal_state(&self) -> unlock_flow::State {
        match self {
            Self::Unlocked(_) => unlock_flow::State::Unlocked,
            Self::Rejected(_) => unlock_flow::State::Rejected,
            Self::Unavailable => unlock_flow::State::Unavailable,
        }
    }
}

enum VerifiedUnlockedKey {
    Primary(UnlockedKey),
    Secondary(UnlockedEvmKey),
}

/// The single public `Unlock` operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct UnlockTask;

impl UnlockTask {
    pub fn new() -> Self {
        Self
    }

    pub fn unlock(&self, engine: &mut SignerEngine, input: UnlockInput) -> UnlockOutcome {
        let UnlockInput {
            slot,
            mut passphrase,
            now_ms,
        } = input;
        let mut state = unlock_flow::State::Requested;
        if slot == SignerKeySlot::EvmEcdsa && engine.evm.is_none() {
            passphrase.zeroize_now();
            let terminal = state
                .step(unlock_flow::Event::SlotUnavailable)
                .expect("unlock_flow declares SlotUnavailable");
            debug_assert_eq!(terminal, unlock_flow::State::Unavailable);
            return UnlockOutcome::Unavailable;
        }
        let cooldown_effective = match slot {
            SignerKeySlot::SolanaEd25519 => engine.solana.cooldown_effective(now_ms),
            SignerKeySlot::EvmEcdsa => engine
                .evm
                .as_ref()
                .expect("configured EVM slot")
                .cooldown_effective(now_ms),
        };
        if cooldown_effective {
            passphrase.zeroize_now();
            engine.audit.push(AuditEvent::new(
                now_ms,
                slot,
                "unlock_failed",
                WriteErrorCode::TooManyUnlockAttempts.as_str(),
            ));
            let terminal = state
                .step(unlock_flow::Event::CooldownEffective)
                .expect("unlock_flow declares CooldownEffective");
            debug_assert_eq!(terminal, unlock_flow::State::Rejected);
            return UnlockOutcome::Rejected(WriteErrorCode::TooManyUnlockAttempts);
        }
        match slot {
            SignerKeySlot::SolanaEd25519 => engine.solana.expire_cooldown(now_ms),
            SignerKeySlot::EvmEcdsa => {
                if let Some(runtime) = engine.evm.as_mut() {
                    runtime.expire_cooldown(now_ms);
                }
            }
        }
        let already_unlocked = match slot {
            SignerKeySlot::SolanaEd25519 => engine.solana.is_unlocked(),
            SignerKeySlot::EvmEcdsa => engine
                .evm
                .as_ref()
                .is_some_and(SlotRuntime::is_unlocked),
        };
        if already_unlocked {
            passphrase.zeroize_now();
            let identity = match configured_public_identity(&engine.config, slot, SignerState::Unlocked)
            {
                Ok(identity) => identity,
                Err(_) => {
                    let terminal = state
                        .step(unlock_flow::Event::SlotUnavailable)
                        .expect("unlock_flow declares SlotUnavailable");
                    debug_assert_eq!(terminal, unlock_flow::State::Unavailable);
                    return UnlockOutcome::Unavailable;
                }
            };
            let terminal = state
                .step(unlock_flow::Event::AlreadyUnlocked)
                .expect("unlock_flow declares AlreadyUnlocked");
            debug_assert_eq!(terminal, unlock_flow::State::Unlocked);
            return UnlockOutcome::Unlocked(identity);
        }
        state = state
            .step(unlock_flow::Event::Start)
            .expect("unlock_flow accepts Start from Requested");
        let verified = match slot {
            SignerKeySlot::SolanaEd25519 => {
                let key_path = engine.config.key_path().clone();
                let public_key = engine.config.public_key().clone();
                match UnlockPrimaryTask::new().unlock(&key_path, &public_key, &mut passphrase) {
                    UnlockPrimaryOutcome::Unlocked(key) => {
                        Ok(VerifiedUnlockedKey::Primary(key))
                    }
                    UnlockPrimaryOutcome::Rejected(code) => Err(code),
                }
            }
            SignerKeySlot::EvmEcdsa => {
                let key_path = engine
                    .config
                    .evm_key_path()
                    .expect("validated EVM key path")
                    .clone();
                let public_key = engine
                    .config
                    .evm_public_key()
                    .expect("validated EVM public key")
                    .clone();
                let address = engine
                    .config
                    .evm_address()
                    .expect("validated EVM address")
                    .clone();
                match UnlockSecondaryTask::new().unlock(
                    &key_path,
                    &public_key,
                    &address,
                    &mut passphrase,
                ) {
                    UnlockSecondaryOutcome::Unlocked(key) => {
                        Ok(VerifiedUnlockedKey::Secondary(key))
                    }
                    UnlockSecondaryOutcome::Rejected(code) => Err(code),
                }
            }
        };
        let idle_timeout_ms = engine.config.idle_timeout_ms();
        match verified {
            Ok(VerifiedUnlockedKey::Primary(key)) => {
                let snapshot = key.snapshot().clone();
                state = state
                    .step(unlock_flow::Event::KeyVerified)
                    .expect("unlock_flow accepts KeyVerified");
                engine
                    .solana
                    .record_unlock_success(key, snapshot, now_ms, idle_timeout_ms);
                engine.audit.push(AuditEvent::new(
                    now_ms,
                    SignerKeySlot::SolanaEd25519,
                    "unlocked",
                    "openssl",
                ));
                let terminal = state
                    .step(unlock_flow::Event::Installed)
                    .expect("unlock_flow declares Installed");
                debug_assert_eq!(terminal, unlock_flow::State::Unlocked);
                let identity =
                    configured_public_identity(&engine.config, slot, SignerState::Unlocked)
                        .expect("configured slot identity");
                UnlockOutcome::Unlocked(identity)
            }
            Ok(VerifiedUnlockedKey::Secondary(key)) => {
                let snapshot = key.snapshot().clone();
                state = state
                    .step(unlock_flow::Event::KeyVerified)
                    .expect("unlock_flow accepts KeyVerified");
                if let Some(runtime) = engine.evm.as_mut() {
                    runtime.record_unlock_success(key, snapshot, now_ms, idle_timeout_ms);
                }
                engine.audit.push(AuditEvent::new(
                    now_ms,
                    SignerKeySlot::EvmEcdsa,
                    "unlocked",
                    "openssl",
                ));
                let terminal = state
                    .step(unlock_flow::Event::Installed)
                    .expect("unlock_flow declares Installed");
                debug_assert_eq!(terminal, unlock_flow::State::Unlocked);
                let identity =
                    configured_public_identity(&engine.config, slot, SignerState::Unlocked)
                        .expect("configured slot identity");
                UnlockOutcome::Unlocked(identity)
            }
            Err(code) => {
                let terminal = state
                    .step(unlock_flow::Event::KeyRejected)
                    .expect("unlock_flow accepts KeyRejected");
                debug_assert_eq!(terminal, unlock_flow::State::Rejected);
                let max_attempts = engine.config.max_unlock_attempts();
                let cooldown_ms = engine.config.cooldown_ms();
                match slot {
                    SignerKeySlot::SolanaEd25519 => engine.solana.record_unlock_failure(
                        now_ms,
                        max_attempts,
                        cooldown_ms,
                    ),
                    SignerKeySlot::EvmEcdsa => {
                        if let Some(runtime) = engine.evm.as_mut() {
                            runtime.record_unlock_failure(now_ms, max_attempts, cooldown_ms);
                        }
                    }
                }
                passphrase.zeroize_now();
                engine.audit.push(AuditEvent::new(
                    now_ms,
                    slot,
                    "unlock_failed",
                    code.as_str(),
                ));
                UnlockOutcome::Rejected(code)
            }
        }
    }
}

machine! {
    /// Lock operation: clear the selected slot keys through the openssl-signer
    /// DestroyKey operation, update the declared slot lock state and audit,
    /// and wipe event-account keys on process end. A missing slot rejects as
    /// Unavailable. Every other cell is an explicit reject returning `None`.
    pub lock_flow {
        initial: Requested;
        states { Requested, Clearing, Updating }
        terminal { Locked, Unavailable }
        events { Start, SlotUnavailable, KeysDestroyed, StatesUpdated }
        open {}
        transitions {
            Requested {
                Start => Clearing,
                SlotUnavailable => Unavailable,
            }
            Clearing { KeysDestroyed => Updating }
            Updating { StatesUpdated => Locked }
        }
        reject {
            Requested { KeysDestroyed, StatesUpdated }
            Clearing { Start, SlotUnavailable, StatesUpdated }
            Updating { Start, SlotUnavailable, KeysDestroyed }
        }
    }
}

/// Target of the single `Lock` operation: one explicit slot or every
/// configured slot at process end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LockTarget {
    Slot(SignerKeySlot),
    AllConfigured,
}

/// Input to the single `Lock` operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LockInput {
    pub target: LockTarget,
    pub now_ms: u64,
    pub reason: LockReason,
}

/// Typed answer of the single `Lock` operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LockOutcome {
    Locked(SignerSlotIdentity),
    AllLocked,
    Unavailable,
}

impl LockOutcome {
    pub fn terminal_state(&self) -> lock_flow::State {
        match self {
            Self::Locked(_) | Self::AllLocked => lock_flow::State::Locked,
            Self::Unavailable => lock_flow::State::Unavailable,
        }
    }
}

/// The single public `Lock` operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct LockTask;

impl LockTask {
    pub fn new() -> Self {
        Self
    }

    pub fn lock(&self, engine: &mut SignerEngine, input: LockInput) -> LockOutcome {
        let LockInput {
            target,
            now_ms,
            reason,
        } = input;
        let mut state = lock_flow::State::Requested;
        if target == LockTarget::Slot(SignerKeySlot::EvmEcdsa) && engine.evm.is_none() {
            let terminal = state
                .step(lock_flow::Event::SlotUnavailable)
                .expect("lock_flow declares SlotUnavailable");
            debug_assert_eq!(terminal, lock_flow::State::Unavailable);
            return LockOutcome::Unavailable;
        }
        state = state
            .step(lock_flow::Event::Start)
            .expect("lock_flow accepts Start from Requested");
        let (solana_was_unlocked, evm_was_unlocked) = match target {
            LockTarget::Slot(SignerKeySlot::SolanaEd25519) => (
                clear_slot_runtime(&mut engine.solana, |key| {
                    let _ = DestroyKeyTask::new().destroy(DestroyKeyInput::Primary(key));
                }),
                false,
            ),
            LockTarget::Slot(SignerKeySlot::EvmEcdsa) => {
                let runtime = engine.evm.as_mut().expect("checked EVM slot");
                (
                    false,
                    clear_slot_runtime(runtime, |key| {
                        let _ = DestroyKeyTask::new().destroy(DestroyKeyInput::Secondary(key));
                    }),
                )
            }
            LockTarget::AllConfigured => {
                let solana = clear_slot_runtime(&mut engine.solana, |key| {
                    let _ = DestroyKeyTask::new().destroy(DestroyKeyInput::Primary(key));
                });
                let evm = engine.evm.as_mut().is_some_and(|runtime| {
                    clear_slot_runtime(runtime, |key| {
                        let _ = DestroyKeyTask::new().destroy(DestroyKeyInput::Secondary(key));
                    })
                });
                (solana, evm)
            }
        };
        state = state
            .step(lock_flow::Event::KeysDestroyed)
            .expect("lock_flow accepts KeysDestroyed");
        match target {
            LockTarget::Slot(SignerKeySlot::SolanaEd25519) => {
                apply_locked_state(
                    &mut engine.solana,
                    now_ms,
                    reason,
                    SignerKeySlot::SolanaEd25519,
                    &mut engine.audit,
                    solana_was_unlocked,
                );
            }
            LockTarget::Slot(SignerKeySlot::EvmEcdsa) => {
                let runtime = engine.evm.as_mut().expect("checked EVM slot");
                apply_locked_state(
                    runtime,
                    now_ms,
                    reason,
                    SignerKeySlot::EvmEcdsa,
                    &mut engine.audit,
                    evm_was_unlocked,
                );
            }
            LockTarget::AllConfigured => {
                apply_locked_state(
                    &mut engine.solana,
                    now_ms,
                    reason,
                    SignerKeySlot::SolanaEd25519,
                    &mut engine.audit,
                    solana_was_unlocked,
                );
                if let Some(runtime) = engine.evm.as_mut() {
                    apply_locked_state(
                        runtime,
                        now_ms,
                        reason,
                        SignerKeySlot::EvmEcdsa,
                        &mut engine.audit,
                        evm_was_unlocked,
                    );
                }
                let _ = RetireEventTask::new().retire(
                    engine,
                    RetireEventInput::ServiceEnd { now_ms },
                );
            }
        }
        let terminal = state
            .step(lock_flow::Event::StatesUpdated)
            .expect("lock_flow declares Locked");
        debug_assert_eq!(terminal, lock_flow::State::Locked);
        match target {
            LockTarget::Slot(slot) => LockOutcome::Locked(
                configured_public_identity(&engine.config, slot, SignerState::Locked)
                    .expect("configured slot identity"),
            ),
            LockTarget::AllConfigured => LockOutcome::AllLocked,
        }
    }
}

machine! {
    /// Status operation: answer only public identity and locked/unlocked
    /// status for the selected slot without reading keys, decrypting or
    /// signing. Legacy v1 selects the default single Solana slot; v2 carries an
    /// explicit slot. A missing slot or unsupported provider stops. Every other
    /// cell is an explicit reject returning `None`.
    pub status_flow {
        initial: Requested;
        states { Requested, Resolving }
        terminal { Status, Unavailable, Rejected }
        events { Start, ProviderUnsupported, Resolved, SlotUnavailable }
        open {}
        transitions {
            Requested {
                Start => Resolving,
                ProviderUnsupported => Rejected,
            }
            Resolving {
                Resolved => Status,
                SlotUnavailable => Unavailable,
            }
        }
        reject {
            Requested { Resolved, SlotUnavailable }
            Resolving { Start, ProviderUnsupported }
        }
    }
}

/// Target of the single `Status` operation: legacy v1 defaults to the single
/// Solana slot; v2 names one explicit slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusTarget {
    Legacy,
    Slot(SignerKeySlot),
}

/// Input to the single `Status` operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StatusInput {
    pub target: StatusTarget,
}

/// Typed answer of the single `Status` operation: public identity and state,
/// or a named refusal. It never carries key material or a signature.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StatusOutcome {
    Status(SignerSlotIdentity),
    Unavailable,
    Rejected(WriteErrorCode),
}

impl StatusOutcome {
    pub fn terminal_state(&self) -> status_flow::State {
        match self {
            Self::Status(_) => status_flow::State::Status,
            Self::Unavailable => status_flow::State::Unavailable,
            Self::Rejected(_) => status_flow::State::Rejected,
        }
    }
}

/// The single public `Status` operation handle. It borrows the engine
/// immutably so status can neither sign nor mutate unlocked key state.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct StatusTask;

impl StatusTask {
    pub fn new() -> Self {
        Self
    }

    pub fn status(&self, engine: &SignerEngine, input: StatusInput) -> StatusOutcome {
        let slot = match input.target {
            StatusTarget::Legacy => SignerKeySlot::SolanaEd25519,
            StatusTarget::Slot(slot) => slot,
        };
        let mut state = status_flow::State::Requested;
        let provider = if engine.config.provider != SignerProvider::OpenSsl {
            engine.config.provider
        } else {
            engine.capabilities().provider()
        };
        if provider != SignerProvider::OpenSsl {
            let terminal = state
                .step(status_flow::Event::ProviderUnsupported)
                .expect("status_flow declares ProviderUnsupported");
            debug_assert_eq!(terminal, status_flow::State::Rejected);
            return StatusOutcome::Rejected(unsupported_provider_error(provider));
        }
        state = state
            .step(status_flow::Event::Start)
            .expect("status_flow accepts Start from Requested");
        match engine.configured_slot_identity(slot) {
            Ok(identity) => {
                let terminal = state
                    .step(status_flow::Event::Resolved)
                    .expect("status_flow declares Resolved");
                debug_assert_eq!(terminal, status_flow::State::Status);
                StatusOutcome::Status(identity)
            }
            Err(_) => {
                let terminal = state
                    .step(status_flow::Event::SlotUnavailable)
                    .expect("status_flow declares SlotUnavailable");
                debug_assert_eq!(terminal, status_flow::State::Unavailable);
                StatusOutcome::Unavailable
            }
        }
    }
}

/// Channel on which a sign request arrived. The sign socket carries only
/// signature operations; control frames never enter these operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignChannel {
    SignSocket,
    ControlSocket,
}

machine! {
    /// GetIdentityV1 operation: validate the sign channel and frozen v1 frame
    /// version, then answer only the public Solana Ed25519 identity. Every
    /// other cell is an explicit reject returning `None`.
    pub get_identity_v1_flow {
        initial: Requested;
        states { Requested, Resolving }
        terminal { Identity, Rejected }
        events { Start, InvalidChannel, InvalidVersion, Resolved, Unavailable }
        open {}
        transitions {
            Requested {
                Start => Resolving,
                InvalidChannel => Rejected,
                InvalidVersion => Rejected,
            }
            Resolving {
                Resolved => Identity,
                Unavailable => Rejected,
            }
        }
        reject {
            Requested { Resolved, Unavailable }
            Resolving { Start, InvalidChannel, InvalidVersion }
        }
    }
}

/// Input to the single v1 `GetIdentity` operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GetIdentityV1Input {
    pub channel: SignChannel,
    pub frame_version: u16,
}

/// Typed answer of the single v1 `GetIdentity` operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GetIdentityV1Outcome {
    Identity(SignerIdentity),
    Rejected(WriteErrorCode),
}

impl GetIdentityV1Outcome {
    pub fn terminal_state(&self) -> get_identity_v1_flow::State {
        match self {
            Self::Identity(_) => get_identity_v1_flow::State::Identity,
            Self::Rejected(_) => get_identity_v1_flow::State::Rejected,
        }
    }
}

/// The single public v1 `GetIdentity` operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct GetIdentityV1Task;

impl GetIdentityV1Task {
    pub fn new() -> Self {
        Self
    }

    pub fn get_identity(
        &self,
        engine: &SignerEngine,
        input: GetIdentityV1Input,
    ) -> GetIdentityV1Outcome {
        let mut state = get_identity_v1_flow::State::Requested;
        if input.channel != SignChannel::SignSocket {
            let terminal = state
                .step(get_identity_v1_flow::Event::InvalidChannel)
                .expect("get_identity_v1_flow declares InvalidChannel");
            debug_assert_eq!(terminal, get_identity_v1_flow::State::Rejected);
            return GetIdentityV1Outcome::Rejected(WriteErrorCode::ContractViolation);
        }
        if input.frame_version != SIGNER_PROTOCOL_VERSION {
            let terminal = state
                .step(get_identity_v1_flow::Event::InvalidVersion)
                .expect("get_identity_v1_flow declares InvalidVersion");
            debug_assert_eq!(terminal, get_identity_v1_flow::State::Rejected);
            return GetIdentityV1Outcome::Rejected(WriteErrorCode::ContractViolation);
        }
        state = state
            .step(get_identity_v1_flow::Event::Start)
            .expect("get_identity_v1_flow accepts Start from Requested");
        match engine.v1_identity() {
            Ok(identity) => {
                let terminal = state
                    .step(get_identity_v1_flow::Event::Resolved)
                    .expect("get_identity_v1_flow declares Resolved");
                debug_assert_eq!(terminal, get_identity_v1_flow::State::Identity);
                GetIdentityV1Outcome::Identity(identity)
            }
            Err(code) => {
                let terminal = state
                    .step(get_identity_v1_flow::Event::Unavailable)
                    .expect("get_identity_v1_flow declares Unavailable");
                debug_assert_eq!(terminal, get_identity_v1_flow::State::Rejected);
                GetIdentityV1Outcome::Rejected(code)
            }
        }
    }
}

machine! {
    /// GetIdentityV2 operation: validate the sign channel, v2 frame/request
    /// version and explicit slot/capability, then answer only that slot's
    /// public identity and unlock state. Every other cell is an explicit reject
    /// returning `None`.
    pub get_identity_v2_flow {
        initial: Requested;
        states { Requested, Resolving }
        terminal { Identity, Rejected }
        events {
            Start, InvalidChannel, InvalidVersion, InvalidCapability, Resolved, Unavailable
        }
        open {}
        transitions {
            Requested {
                Start => Resolving,
                InvalidChannel => Rejected,
                InvalidVersion => Rejected,
                InvalidCapability => Rejected,
            }
            Resolving {
                Resolved => Identity,
                Unavailable => Rejected,
            }
        }
        reject {
            Requested { Resolved, Unavailable }
            Resolving { Start, InvalidChannel, InvalidVersion, InvalidCapability }
        }
    }
}

/// Input to the single v2 per-slot `GetIdentity` operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GetIdentityV2Input {
    pub channel: SignChannel,
    pub frame_version: u16,
    pub request: SignerGetIdentityRequestV2,
}

/// Typed answer of the single v2 per-slot `GetIdentity` operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GetIdentityV2Outcome {
    Identity(SignerSlotIdentity),
    Rejected(SignerProtocolError),
}

impl GetIdentityV2Outcome {
    pub fn terminal_state(&self) -> get_identity_v2_flow::State {
        match self {
            Self::Identity(_) => get_identity_v2_flow::State::Identity,
            Self::Rejected(_) => get_identity_v2_flow::State::Rejected,
        }
    }
}

/// The single public v2 per-slot `GetIdentity` operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct GetIdentityV2Task;

impl GetIdentityV2Task {
    pub fn new() -> Self {
        Self
    }

    pub fn get_identity(
        &self,
        engine: &SignerEngine,
        input: GetIdentityV2Input,
    ) -> GetIdentityV2Outcome {
        let mut state = get_identity_v2_flow::State::Requested;
        if input.channel != SignChannel::SignSocket {
            let terminal = state
                .step(get_identity_v2_flow::Event::InvalidChannel)
                .expect("get_identity_v2_flow declares InvalidChannel");
            debug_assert_eq!(terminal, get_identity_v2_flow::State::Rejected);
            return GetIdentityV2Outcome::Rejected(SignerProtocolError::InvalidRequest);
        }
        if input.frame_version != SIGNER_PROTOCOL_VERSION_V2
            || input.request.protocol_version() != SIGNER_PROTOCOL_VERSION_V2
        {
            let terminal = state
                .step(get_identity_v2_flow::Event::InvalidVersion)
                .expect("get_identity_v2_flow declares InvalidVersion");
            debug_assert_eq!(terminal, get_identity_v2_flow::State::Rejected);
            return GetIdentityV2Outcome::Rejected(
                SignerProtocolError::UnsupportedProtocolVersion,
            );
        }
        if input.request.capability() != input.request.slot().capability() {
            let terminal = state
                .step(get_identity_v2_flow::Event::InvalidCapability)
                .expect("get_identity_v2_flow declares InvalidCapability from Requested");
            debug_assert_eq!(terminal, get_identity_v2_flow::State::Rejected);
            return GetIdentityV2Outcome::Rejected(SignerProtocolError::UnsupportedCapability);
        }
        state = state
            .step(get_identity_v2_flow::Event::Start)
            .expect("get_identity_v2_flow accepts Start from Requested");
        match engine.configured_slot_identity(input.request.slot()) {
            Ok(identity) => {
                let terminal = state
                    .step(get_identity_v2_flow::Event::Resolved)
                    .expect("get_identity_v2_flow declares Resolved");
                debug_assert_eq!(terminal, get_identity_v2_flow::State::Identity);
                GetIdentityV2Outcome::Identity(identity)
            }
            Err(error) => {
                let terminal = state
                    .step(get_identity_v2_flow::Event::Unavailable)
                    .expect("get_identity_v2_flow declares Unavailable");
                debug_assert_eq!(terminal, get_identity_v2_flow::State::Rejected);
                GetIdentityV2Outcome::Rejected(error)
            }
        }
    }
}

machine! {
    /// SignMessageV1 operation: validate channel/frame version, exact mainnet
    /// v1 content, identity/purpose/digest authorization, slot availability
    /// and cached key presence, then make exactly one provider signing call and
    /// answer the signed message or rejection with audit. Every other cell is
    /// an explicit reject returning `None`.
    pub sign_message_v1_flow {
        initial: Requested;
        states { Requested, Validating, Authorizing, Signing }
        terminal { Signed, Rejected }
        events {
            Start, InvalidChannel, InvalidVersion, Validated, Rejected, Authorized, Signed
        }
        open {}
        transitions {
            Requested {
                Start => Validating,
                InvalidChannel => Rejected,
                InvalidVersion => Rejected,
            }
            Validating {
                Validated => Authorizing,
                Rejected => Rejected,
            }
            Authorizing {
                Authorized => Signing,
                Rejected => Rejected,
            }
            Signing {
                Signed => Signed,
                Rejected => Rejected,
            }
        }
        reject {
            Requested { Rejected, Validated, Authorized, Signed }
            Validating { Start, InvalidChannel, InvalidVersion, Authorized, Signed }
            Authorizing { Start, InvalidChannel, InvalidVersion, Validated, Signed }
            Signing { Start, InvalidChannel, InvalidVersion, Validated, Authorized }
        }
    }
}

/// Input to the single v1 `SignMessage` operation.
#[derive(Debug, Clone)]
pub struct SignMessageV1Input {
    pub channel: SignChannel,
    pub frame_version: u16,
    pub request: SignMessageRequest,
    pub now_ms: u64,
}

/// Typed answer of the single v1 `SignMessage` operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignMessageV1Outcome {
    Signed(SignedMessage),
    Rejected(WriteErrorCode),
}

impl SignMessageV1Outcome {
    pub fn terminal_state(&self) -> sign_message_v1_flow::State {
        match self {
            Self::Signed(_) => sign_message_v1_flow::State::Signed,
            Self::Rejected(_) => sign_message_v1_flow::State::Rejected,
        }
    }
}

/// The single public v1 `SignMessage` operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct SignMessageV1Task;

enum PreparedSignatureV1 {
    Signed(uniclaviger_data::write::SignatureBytes, SignerPublicKey),
    Failed(WriteErrorCode),
    Missing,
}

impl SignMessageV1Task {
    pub fn new() -> Self {
        Self
    }

    pub fn sign(
        &self,
        engine: &mut SignerEngine,
        input: SignMessageV1Input,
    ) -> SignMessageV1Outcome {
        let SignMessageV1Input {
            channel,
            frame_version,
            request,
            now_ms,
        } = input;
        let mut state = sign_message_v1_flow::State::Requested;
        if channel != SignChannel::SignSocket {
            let terminal = state
                .step(sign_message_v1_flow::Event::InvalidChannel)
                .expect("sign_message_v1_flow declares InvalidChannel");
            debug_assert_eq!(terminal, sign_message_v1_flow::State::Rejected);
            return SignMessageV1Outcome::Rejected(WriteErrorCode::ContractViolation);
        }
        if frame_version != SIGNER_PROTOCOL_VERSION {
            let terminal = state
                .step(sign_message_v1_flow::Event::InvalidVersion)
                .expect("sign_message_v1_flow declares InvalidVersion");
            debug_assert_eq!(terminal, sign_message_v1_flow::State::Rejected);
            return SignMessageV1Outcome::Rejected(WriteErrorCode::ContractViolation);
        }
        state = state
            .step(sign_message_v1_flow::Event::Start)
            .expect("sign_message_v1_flow accepts Start from Requested");
        let request_id = request.request_id();
        let digest_hex = request.message_digest().to_hex();
        engine.tick(now_ms);
        let reject = |engine: &mut SignerEngine,
                      state: sign_message_v1_flow::State,
                      code: WriteErrorCode|
         -> SignMessageV1Outcome {
            debug_assert_eq!(state, sign_message_v1_flow::State::Rejected);
            engine.audit_sign_failed(
                now_ms,
                SignerKeySlot::SolanaEd25519,
                request_id,
                &digest_hex,
                code.as_str(),
            );
            SignMessageV1Outcome::Rejected(code)
        };
        if !engine.solana.is_unlocked() {
            let terminal = state
                .step(sign_message_v1_flow::Event::Rejected)
                .expect("sign_message_v1_flow declares Rejected");
            return reject(engine, terminal, WriteErrorCode::SignerLocked);
        }
        if engine.config.provider != SignerProvider::OpenSsl {
            let code = unsupported_provider_error(engine.config.provider);
            let terminal = state
                .step(sign_message_v1_flow::Event::Rejected)
                .expect("sign_message_v1_flow declares Rejected");
            return reject(engine, terminal, code);
        }
        if request.network() != Network::MainnetBeta {
            let terminal = state
                .step(sign_message_v1_flow::Event::Rejected)
                .expect("sign_message_v1_flow declares Rejected");
            return reject(engine, terminal, WriteErrorCode::UnsupportedNetwork);
        }
        if request.message_bytes().is_empty()
            || request.message_bytes().len() > MAX_TRANSACTION_BYTES
            || request_id.0.is_empty()
            || request.context().is_empty()
        {
            let terminal = state
                .step(sign_message_v1_flow::Event::Rejected)
                .expect("sign_message_v1_flow declares Rejected");
            return reject(engine, terminal, WriteErrorCode::ContractViolation);
        }
        let digest = Sha256::digest(request.message_bytes());
        let mut expected_bytes = [0u8; 32];
        expected_bytes.copy_from_slice(&digest);
        let expected_digest = MessageDigest::from_bytes(expected_bytes);
        let solana_identity = SignerSlotPublicIdentity::solana_ed25519(
            engine.config.public_key.clone(),
        );
        let authorization = AuthorizeSignatureTask::new().authorize_signature(
            &AuthorizeSignatureInput {
                identity: MatchIdentityInput {
                    slot: SignerKeySlot::SolanaEd25519,
                    scheme: SignatureScheme::Ed25519,
                    capability: SignerCapability::SolanaEd25519,
                    chain: SignerChain::SolanaMainnetBeta,
                    offered_capability: SignerCapability::SolanaEd25519,
                    expected_public_identity: solana_identity.clone(),
                    offered_public_identity: solana_identity,
                },
                purpose: request.context().to_string(),
                expected_purpose: request.context().to_string(),
                request_digest: request.message_digest(),
                expected_digest,
            },
        );
        let authorization_error = match authorization {
            AuthorizeSignatureOutcome::Permitted => None,
            AuthorizeSignatureOutcome::WrongDigest
            | AuthorizeSignatureOutcome::WrongPurpose
            | AuthorizeSignatureOutcome::SlotMismatch => Some(WriteErrorCode::ContractViolation),
            AuthorizeSignatureOutcome::WrongIdentity => {
                Some(WriteErrorCode::SignerIdentityMismatch)
            }
        };
        if let Some(code) = authorization_error {
            let terminal = state
                .step(sign_message_v1_flow::Event::Rejected)
                .expect("sign_message_v1_flow declares Rejected");
            return reject(engine, terminal, code);
        }
        state = state
            .step(sign_message_v1_flow::Event::Validated)
            .expect("sign_message_v1_flow accepts Validated");
        let prepared = match engine.solana.unlocked.as_ref() {
            Some(key) => match SignMessageTask::new().sign(key, request.message_bytes()) {
                SignMessageOutcome::Signed(signature) => {
                    PreparedSignatureV1::Signed(signature, key.public_key().clone())
                }
                SignMessageOutcome::Rejected(code) => PreparedSignatureV1::Failed(code),
            },
            None => PreparedSignatureV1::Missing,
        };
        let (signature, public_key) = match prepared {
            PreparedSignatureV1::Signed(signature, public_key) => {
                state = state
                    .step(sign_message_v1_flow::Event::Authorized)
                    .expect("sign_message_v1_flow accepts Authorized");
                (signature, public_key)
            }
            PreparedSignatureV1::Failed(code) => {
                let terminal = state
                    .step(sign_message_v1_flow::Event::Rejected)
                    .expect("sign_message_v1_flow declares Rejected");
                return reject(engine, terminal, code);
            }
            PreparedSignatureV1::Missing => {
                let _ = LockTask::new().lock(
                    engine,
                    LockInput {
                        target: LockTarget::Slot(SignerKeySlot::SolanaEd25519),
                        now_ms,
                        reason: LockReason::Explicit,
                    },
                );
                let terminal = state
                    .step(sign_message_v1_flow::Event::Rejected)
                    .expect("sign_message_v1_flow declares Rejected");
                return reject(engine, terminal, WriteErrorCode::SignerLocked);
            }
        };
        let signed = match SignedMessage::new(request_id.clone(), signature, public_key) {
            Ok(signed) => signed,
            Err(_) => {
                let terminal = state
                    .step(sign_message_v1_flow::Event::Rejected)
                    .expect("sign_message_v1_flow declares Rejected");
                return reject(engine, terminal, WriteErrorCode::ContractViolation);
            }
        };
        engine.touch_slot_after_sign(SignerKeySlot::SolanaEd25519, now_ms);
        engine.audit_sign_ok(
            now_ms,
            SignerKeySlot::SolanaEd25519,
            request_id,
            &digest_hex,
        );
        let terminal = state
            .step(sign_message_v1_flow::Event::Signed)
            .expect("sign_message_v1_flow declares Signed");
        debug_assert_eq!(terminal, sign_message_v1_flow::State::Signed);
        SignMessageV1Outcome::Signed(signed)
    }
}

machine! {
    /// SignMessageV2 operation: validate channel/frame/request version, explicit
    /// slot/expected identity/capability/chain binding, slot availability,
    /// exact content digest and purpose authorization, then make exactly one
    /// provider signing call for the requested slot and answer with audit.
    /// Every other cell is an explicit reject returning `None`.
    pub sign_message_v2_flow {
        initial: Requested;
        states { Requested, Validating, Authorizing, Signing }
        terminal { Signed, Rejected }
        events {
            Start, InvalidChannel, InvalidVersion, Validated, Rejected, Authorized, Signed
        }
        open {}
        transitions {
            Requested {
                Start => Validating,
                InvalidChannel => Rejected,
                InvalidVersion => Rejected,
            }
            Validating {
                Validated => Authorizing,
                Rejected => Rejected,
            }
            Authorizing {
                Authorized => Signing,
                Rejected => Rejected,
            }
            Signing {
                Signed => Signed,
                Rejected => Rejected,
            }
        }
        reject {
            Requested { Rejected, Validated, Authorized, Signed }
            Validating { Start, InvalidChannel, InvalidVersion, Authorized, Signed }
            Authorizing { Start, InvalidChannel, InvalidVersion, Validated, Signed }
            Signing { Start, InvalidChannel, InvalidVersion, Validated, Authorized }
        }
    }
}

/// Input to the single v2 per-slot `SignMessage` operation.
#[derive(Debug, Clone)]
pub struct SignMessageV2Input {
    pub channel: SignChannel,
    pub frame_version: u16,
    pub request: SignMessageRequestV2,
    pub now_ms: u64,
}

/// Typed answer of the single v2 per-slot `SignMessage` operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignMessageV2Outcome {
    Signed(SignedMessageV2),
    Rejected(SignerProtocolError),
}

impl SignMessageV2Outcome {
    pub fn terminal_state(&self) -> sign_message_v2_flow::State {
        match self {
            Self::Signed(_) => sign_message_v2_flow::State::Signed,
            Self::Rejected(_) => sign_message_v2_flow::State::Rejected,
        }
    }
}

/// The single public v2 per-slot `SignMessage` operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct SignMessageV2Task;

enum PreparedSignatureV2 {
    Solana {
        signature: uniclaviger_data::write::SignatureBytes,
        public_key: SignerPublicKey,
    },
    Evm {
        signature: uniclaviger_data::signer::EvmSignature,
        public_key: EvmPublicKey,
        address: EvmAddress,
    },
    Failed,
    Missing,
}

impl SignMessageV2Task {
    pub fn new() -> Self {
        Self
    }

    pub fn sign(
        &self,
        engine: &mut SignerEngine,
        input: SignMessageV2Input,
    ) -> SignMessageV2Outcome {
        let SignMessageV2Input {
            channel,
            frame_version,
            request,
            now_ms,
        } = input;
        let mut state = sign_message_v2_flow::State::Requested;
        if channel != SignChannel::SignSocket {
            let terminal = state
                .step(sign_message_v2_flow::Event::InvalidChannel)
                .expect("sign_message_v2_flow declares InvalidChannel");
            debug_assert_eq!(terminal, sign_message_v2_flow::State::Rejected);
            return SignMessageV2Outcome::Rejected(SignerProtocolError::InvalidRequest);
        }
        if frame_version != SIGNER_PROTOCOL_VERSION_V2 {
            let terminal = state
                .step(sign_message_v2_flow::Event::InvalidVersion)
                .expect("sign_message_v2_flow declares InvalidVersion");
            debug_assert_eq!(terminal, sign_message_v2_flow::State::Rejected);
            return SignMessageV2Outcome::Rejected(
                SignerProtocolError::UnsupportedProtocolVersion,
            );
        }
        state = state
            .step(sign_message_v2_flow::Event::Start)
            .expect("sign_message_v2_flow accepts Start from Requested");
        let request_id = request.request_id();
        let digest_hex = request.message_digest().to_hex();
        let slot = request.slot();
        engine.tick(now_ms);
        let reject = |engine: &mut SignerEngine,
                      state: sign_message_v2_flow::State,
                      error: SignerProtocolError|
         -> SignMessageV2Outcome {
            debug_assert_eq!(state, sign_message_v2_flow::State::Rejected);
            engine.audit_sign_failed(now_ms, slot, request_id, &digest_hex, error.as_str());
            SignMessageV2Outcome::Rejected(error)
        };
        let identity = match engine.configured_identity_v2() {
            Ok(identity) => identity,
            Err(error) => {
                let terminal = state
                    .step(sign_message_v2_flow::Event::Rejected)
                    .expect("sign_message_v2_flow declares Rejected");
                return reject(engine, terminal, error);
            }
        };
        if identity.protocol_version() != request.protocol_version() {
            let terminal = state
                .step(sign_message_v2_flow::Event::Rejected)
                .expect("sign_message_v2_flow declares Rejected");
            return reject(
                engine,
                terminal,
                SignerProtocolError::UnsupportedProtocolVersion,
            );
        }
        let Some(slot_identity) = identity.slot(slot) else {
            let terminal = state
                .step(sign_message_v2_flow::Event::Rejected)
                .expect("sign_message_v2_flow declares Rejected");
            return reject(
                engine,
                terminal,
                SignerProtocolError::UnsupportedCapability,
            );
        };
        let match_input = MatchIdentityInput {
            slot,
            scheme: request.scheme(),
            capability: request.capability(),
            chain: request.chain(),
            offered_capability: slot_identity.capability(),
            expected_public_identity: request.expected_public_identity().clone(),
            offered_public_identity: slot_identity.public_identity().clone(),
        };
        let identity_error = match MatchIdentityTask::new().match_identity(&match_input) {
            MatchIdentityOutcome::Matched => None,
            MatchIdentityOutcome::SlotMismatch => Some(SignerProtocolError::UnsupportedCapability),
            MatchIdentityOutcome::WrongIdentity => {
                Some(SignerProtocolError::ExpectedIdentityMismatch)
            }
        };
        if let Some(error) = identity_error {
            let terminal = state
                .step(sign_message_v2_flow::Event::Rejected)
                .expect("sign_message_v2_flow declares Rejected");
            return reject(engine, terminal, error);
        }
        if slot_identity.unlock_state() != SignerState::Unlocked {
            let terminal = state
                .step(sign_message_v2_flow::Event::Rejected)
                .expect("sign_message_v2_flow declares Rejected");
            return reject(engine, terminal, SignerProtocolError::SignerLocked);
        }
        let expected_digest = if request.scheme() == SignatureScheme::Ed25519 {
            let digest = Sha256::digest(request.message_bytes());
            let mut expected = [0u8; 32];
            expected.copy_from_slice(&digest);
            MessageDigest::from_bytes(expected)
        } else {
            request.message_digest()
        };
        let authorization = AuthorizeSignatureTask::new().authorize_signature(
            &AuthorizeSignatureInput {
                identity: match_input,
                purpose: request.context().to_string(),
                expected_purpose: request.context().to_string(),
                request_digest: request.message_digest(),
                expected_digest,
            },
        );
        let authorization_error = match authorization {
            AuthorizeSignatureOutcome::Permitted => None,
            AuthorizeSignatureOutcome::WrongDigest
            | AuthorizeSignatureOutcome::WrongPurpose
            | AuthorizeSignatureOutcome::WrongIdentity
            | AuthorizeSignatureOutcome::SlotMismatch => {
                Some(SignerProtocolError::InvalidRequest)
            }
        };
        if let Some(error) = authorization_error {
            let terminal = state
                .step(sign_message_v2_flow::Event::Rejected)
                .expect("sign_message_v2_flow declares Rejected");
            return reject(engine, terminal, error);
        }
        state = state
            .step(sign_message_v2_flow::Event::Validated)
            .expect("sign_message_v2_flow accepts Validated");
        let prepared = match slot {
            SignerKeySlot::SolanaEd25519 => match engine.solana.unlocked.as_ref() {
                Some(key) => match SignMessageTask::new().sign(key, request.message_bytes()) {
                    SignMessageOutcome::Signed(signature) => PreparedSignatureV2::Solana {
                        signature,
                        public_key: key.public_key().clone(),
                    },
                    SignMessageOutcome::Rejected(_) => PreparedSignatureV2::Failed,
                },
                None => PreparedSignatureV2::Missing,
            },
            SignerKeySlot::EvmEcdsa => match engine
                .evm
                .as_ref()
                .and_then(|runtime| runtime.unlocked.as_ref())
            {
                Some(key) => match SignDigestTask::new().sign(key, &request.message_digest()) {
                    SignDigestOutcome::Signed(signature) => PreparedSignatureV2::Evm {
                        signature,
                        public_key: key.public_key().clone(),
                        address: key.address().clone(),
                    },
                    SignDigestOutcome::Rejected(_) => PreparedSignatureV2::Failed,
                },
                None => PreparedSignatureV2::Missing,
            },
        };
        let signed = match prepared {
            PreparedSignatureV2::Solana {
                signature,
                public_key,
            } => {
                state = state
                    .step(sign_message_v2_flow::Event::Authorized)
                    .expect("sign_message_v2_flow accepts Authorized");
                SignedMessageV2::new(
                    SIGNER_PROTOCOL_VERSION_V2,
                    request_id.clone(),
                    request.message_digest(),
                    SignatureScheme::Ed25519,
                    SignerChain::SolanaMainnetBeta,
                    SignerKeySlot::SolanaEd25519,
                    SignerCapability::SolanaEd25519,
                    SignerSlotPublicIdentity::solana_ed25519(public_key),
                    SignerSignature::Ed25519(signature),
                )
                .map_err(|_| SignerProtocolError::InvalidRequest)
            }
            PreparedSignatureV2::Evm {
                signature,
                public_key,
                address,
            } => {
                state = state
                    .step(sign_message_v2_flow::Event::Authorized)
                    .expect("sign_message_v2_flow accepts Authorized");
                SignedMessageV2::new(
                    SIGNER_PROTOCOL_VERSION_V2,
                    request_id.clone(),
                    request.message_digest(),
                    SignatureScheme::EvmEcdsa,
                    request.chain(),
                    SignerKeySlot::EvmEcdsa,
                    SignerCapability::EvmEcdsa,
                    SignerSlotPublicIdentity::evm_ecdsa(public_key, address),
                    SignerSignature::EvmEcdsa(signature),
                )
                .map_err(|_| SignerProtocolError::InvalidRequest)
            }
            PreparedSignatureV2::Failed => Err(SignerProtocolError::InvalidRequest),
            PreparedSignatureV2::Missing => {
                let _ = LockTask::new().lock(
                    engine,
                    LockInput {
                        target: LockTarget::Slot(slot),
                        now_ms,
                        reason: LockReason::Explicit,
                    },
                );
                let terminal = state
                    .step(sign_message_v2_flow::Event::Rejected)
                    .expect("sign_message_v2_flow declares Rejected");
                return reject(engine, terminal, SignerProtocolError::SignerLocked);
            }
        };
        match signed {
            Ok(signed) => {
                state = state
                    .step(sign_message_v2_flow::Event::Signed)
                    .expect("sign_message_v2_flow declares Signed");
                debug_assert_eq!(state, sign_message_v2_flow::State::Signed);
                engine.touch_slot_after_sign(slot, now_ms);
                engine.audit_sign_ok(now_ms, slot, request_id, &digest_hex);
                SignMessageV2Outcome::Signed(signed)
            }
            Err(error) => {
                let terminal = state
                    .step(sign_message_v2_flow::Event::Rejected)
                    .expect("sign_message_v2_flow declares Rejected");
                reject(engine, terminal, error)
            }
        }
    }
}

machine! {
    /// AllocateEvent operation: validate the sign channel, v2 frame/request
    /// version, Solana burn purpose and Solana main slot configuration, then
    /// generate one one-time in-memory Ed25519 event key and runtime-issued
    /// handle and register the bounded capability in Signer Host memory. It
    /// never signs and never unlocks or authorizes the main key slot. Every
    /// other cell is an explicit reject returning `None`.
    pub allocate_event_flow {
        initial: Requested;
        states { Requested, Validating, Allocating, IssuingHandle, Registering }
        terminal { Allocated, Rejected }
        events {
            Start, InvalidChannel, InvalidVersion, InvalidPurpose, SlotUnavailable,
            Validated, Rejected, KeyGenerated, KeyUnavailable, HandleIssued,
            HandleUnavailable, Registered
        }
        open {}
        transitions {
            Requested {
                Start => Validating,
                InvalidChannel => Rejected,
                InvalidVersion => Rejected,
                InvalidPurpose => Rejected,
                SlotUnavailable => Rejected,
            }
            Validating {
                Validated => Allocating,
                Rejected => Rejected,
            }
            Allocating {
                KeyGenerated => IssuingHandle,
                KeyUnavailable => Rejected,
            }
            IssuingHandle {
                HandleIssued => Registering,
                HandleUnavailable => Rejected,
            }
            Registering {
                Registered => Allocated,
                Rejected => Rejected,
            }
        }
        reject {
            Requested {
                Validated, Rejected, KeyGenerated, KeyUnavailable, HandleIssued,
                HandleUnavailable, Registered,
            }
            Validating {
                Start, InvalidChannel, InvalidVersion, InvalidPurpose, SlotUnavailable,
                KeyGenerated, KeyUnavailable, HandleIssued, HandleUnavailable, Registered,
            }
            Allocating {
                Start, InvalidChannel, InvalidVersion, InvalidPurpose, SlotUnavailable,
                Validated, Rejected, HandleIssued, HandleUnavailable, Registered,
            }
            IssuingHandle {
                Start, InvalidChannel, InvalidVersion, InvalidPurpose, SlotUnavailable,
                Validated, Rejected, KeyGenerated, KeyUnavailable, Registered,
            }
            Registering {
                Start, InvalidChannel, InvalidVersion, InvalidPurpose, SlotUnavailable,
                Validated, KeyGenerated, KeyUnavailable, HandleIssued, HandleUnavailable,
            }
        }
    }
}

/// Input to the single `AllocateEvent` operation.
#[derive(Debug, Clone)]
pub struct AllocateEventInput {
    pub channel: SignChannel,
    pub frame_version: u16,
    pub request: SignerAllocateEventAccountRequest,
    pub now_ms: u64,
}

/// Typed answer of the single `AllocateEvent` operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AllocateEventOutcome {
    Allocated(SignerEventAccountAllocation),
    Rejected(SignerProtocolError),
}

impl AllocateEventOutcome {
    pub fn terminal_state(&self) -> allocate_event_flow::State {
        match self {
            Self::Allocated(_) => allocate_event_flow::State::Allocated,
            Self::Rejected(_) => allocate_event_flow::State::Rejected,
        }
    }
}

/// The single public `AllocateEvent` operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct AllocateEventTask;

impl AllocateEventTask {
    pub fn new() -> Self {
        Self
    }

    pub fn allocate(
        &self,
        engine: &mut SignerEngine,
        input: AllocateEventInput,
    ) -> AllocateEventOutcome {
        let AllocateEventInput {
            channel,
            frame_version,
            request,
            now_ms,
        } = input;
        let mut state = allocate_event_flow::State::Requested;
        if channel != SignChannel::SignSocket {
            let terminal = state
                .step(allocate_event_flow::Event::InvalidChannel)
                .expect("allocate_event_flow declares InvalidChannel");
            debug_assert_eq!(terminal, allocate_event_flow::State::Rejected);
            return AllocateEventOutcome::Rejected(SignerProtocolError::InvalidRequest);
        }
        if frame_version != SIGNER_PROTOCOL_VERSION_V2 {
            let terminal = state
                .step(allocate_event_flow::Event::InvalidVersion)
                .expect("allocate_event_flow declares InvalidVersion");
            debug_assert_eq!(terminal, allocate_event_flow::State::Rejected);
            return AllocateEventOutcome::Rejected(
                SignerProtocolError::UnsupportedProtocolVersion,
            );
        }
        if request.protocol_version() != SIGNER_PROTOCOL_VERSION_V2 {
            engine.audit.push(AuditEvent::new_event_account(
                now_ms,
                "event_account_allocate",
                event_account_audit_detail(
                    request.transfer_id(),
                    request.step(),
                    None,
                    None,
                    "unsupported_protocol_version",
                ),
            ));
            let terminal = state
                .step(allocate_event_flow::Event::InvalidVersion)
                .expect("allocate_event_flow declares InvalidVersion");
            debug_assert_eq!(terminal, allocate_event_flow::State::Rejected);
            return AllocateEventOutcome::Rejected(
                SignerProtocolError::UnsupportedProtocolVersion,
            );
        }
        if request.step() != BridgeWriteStep::Burn
            || request.chain() != SignerChain::SolanaMainnetBeta
            || request.capability() != SignerEventAccountCapability::SolanaBurnEventEd25519
        {
            let terminal = state
                .step(allocate_event_flow::Event::InvalidPurpose)
                .expect("allocate_event_flow declares InvalidPurpose");
            debug_assert_eq!(terminal, allocate_event_flow::State::Rejected);
            return AllocateEventOutcome::Rejected(SignerProtocolError::ChainMismatch);
        }
        if request.chain().key_slot() != SignerKeySlot::SolanaEd25519
            || !engine.has_slot(SignerKeySlot::SolanaEd25519)
        {
            let terminal = state
                .step(allocate_event_flow::Event::SlotUnavailable)
                .expect("allocate_event_flow declares SlotUnavailable");
            debug_assert_eq!(terminal, allocate_event_flow::State::Rejected);
            return AllocateEventOutcome::Rejected(SignerProtocolError::UnsupportedCapability);
        }
        state = state
            .step(allocate_event_flow::Event::Start)
            .expect("allocate_event_flow accepts Start from Requested");
        engine.tick(now_ms);
        state = state
            .step(allocate_event_flow::Event::Validated)
            .expect("allocate_event_flow accepts Validated from Validating");
        let (key, public_key) = match GenerateEventKeyTask::new().generate() {
            GenerateEventKeyOutcome::Generated { key, public_key } => {
                state = state
                    .step(allocate_event_flow::Event::KeyGenerated)
                    .expect("allocate_event_flow accepts KeyGenerated from Allocating");
                (key, public_key)
            }
            GenerateEventKeyOutcome::Unavailable(_) => {
                engine.audit.push(AuditEvent::new_event_account(
                    now_ms,
                    "event_account_allocate",
                    event_account_audit_detail(
                        request.transfer_id(),
                        request.step(),
                        None,
                        None,
                        "key_generation_unavailable",
                    ),
                ));
                let terminal = state
                    .step(allocate_event_flow::Event::KeyUnavailable)
                    .expect("allocate_event_flow declares KeyUnavailable");
                debug_assert_eq!(terminal, allocate_event_flow::State::Rejected);
                return AllocateEventOutcome::Rejected(
                    SignerProtocolError::EventAccountUnavailable,
                );
            }
        };
        let handle = match RuntimeHandles::allocate_event_account_handle(|candidate| {
            engine.event_accounts.contains_key(candidate)
        }) {
            Ok(handle) => {
                state = state
                    .step(allocate_event_flow::Event::HandleIssued)
                    .expect("allocate_event_flow accepts HandleIssued from IssuingHandle");
                handle
            }
            Err(_) => {
                drop(key);
                engine.audit.push(AuditEvent::new_event_account(
                    now_ms,
                    "event_account_allocate",
                    event_account_audit_detail(
                        request.transfer_id(),
                        request.step(),
                        Some(&public_key),
                        None,
                        "handle_generation_unavailable",
                    ),
                ));
                let terminal = state
                    .step(allocate_event_flow::Event::HandleUnavailable)
                    .expect("allocate_event_flow declares HandleUnavailable");
                debug_assert_eq!(terminal, allocate_event_flow::State::Rejected);
                return AllocateEventOutcome::Rejected(
                    SignerProtocolError::EventAccountUnavailable,
                );
            }
        };
        let expires_at_ms = elapsed_deadline(now_ms, SIGNER_EVENT_ACCOUNT_CAPABILITY_TTL_MS);
        let allocation = match SignerEventAccountAllocation::new(
            SIGNER_PROTOCOL_VERSION_V2,
            handle.clone(),
            request.transfer_id().clone(),
            request.step(),
            request.chain(),
            request.capability(),
            public_key.clone(),
            expires_at_ms,
        ) {
            Ok(allocation) => allocation,
            Err(error) => {
                drop(key);
                let terminal = state
                    .step(allocate_event_flow::Event::Rejected)
                    .expect("allocate_event_flow declares Rejected from Registering");
                debug_assert_eq!(terminal, allocate_event_flow::State::Rejected);
                return AllocateEventOutcome::Rejected(error);
            }
        };
        engine.event_accounts.insert(
            handle,
            EventAccountEntry {
                key: Some(key),
                transfer_id: request.transfer_id().clone(),
                step: request.step(),
                chain: request.chain(),
                capability: request.capability(),
                public_key: public_key.clone(),
                expires_at_ms,
                bound_digest: None,
                state: EventAccountState::Active,
            },
        );
        engine.audit.push(AuditEvent::new_event_account(
            now_ms,
            "event_account_allocate",
            event_account_audit_detail(
                request.transfer_id(),
                request.step(),
                Some(&public_key),
                None,
                "allocated",
            ),
        ));
        let terminal = state
            .step(allocate_event_flow::Event::Registered)
            .expect("allocate_event_flow declares Registered from Registering");
        debug_assert_eq!(terminal, allocate_event_flow::State::Allocated);
        AllocateEventOutcome::Allocated(allocation)
    }
}

machine! {
    /// SignEvent operation: validate the sign channel, v2 frame/request
    /// version, exact message digest, handle existence, complete public
    /// binding, lifecycle state, expiry and one-time bound digest through the
    /// pure `AuthorizeEventUse` operation, then make exactly one provider
    /// signing call, verify locally, wipe the key and audit. It never changes
    /// or authorizes any unlockable key slot. Every other cell is an explicit
    /// reject returning `None`.
    pub sign_event_flow {
        initial: Requested;
        states { Requested, Validating, Authorizing, Signing }
        terminal { Signed, Rejected }
        events {
            Start, InvalidChannel, InvalidVersion, Validated, Rejected, Authorized, Signed
        }
        open {}
        transitions {
            Requested {
                Start => Validating,
                InvalidChannel => Rejected,
                InvalidVersion => Rejected,
            }
            Validating {
                Validated => Authorizing,
                Rejected => Rejected,
            }
            Authorizing {
                Authorized => Signing,
                Rejected => Rejected,
            }
            Signing {
                Signed => Signed,
                Rejected => Rejected,
            }
        }
        reject {
            Requested { Rejected, Validated, Authorized, Signed }
            Validating { Start, InvalidChannel, InvalidVersion, Authorized, Signed }
            Authorizing { Start, InvalidChannel, InvalidVersion, Validated, Signed }
            Signing { Start, InvalidChannel, InvalidVersion, Validated, Authorized }
        }
    }
}

/// Input to the single `SignEvent` operation.
#[derive(Debug, Clone)]
pub struct SignEventInput {
    pub channel: SignChannel,
    pub frame_version: u16,
    pub request: SignerSignEventAccountRequest,
    pub now_ms: u64,
}

/// Typed answer of the single `SignEvent` operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignEventOutcome {
    Signed(SignerEventAccountSignature),
    Rejected(SignerProtocolError),
}

impl SignEventOutcome {
    pub fn terminal_state(&self) -> sign_event_flow::State {
        match self {
            Self::Signed(_) => sign_event_flow::State::Signed,
            Self::Rejected(_) => sign_event_flow::State::Rejected,
        }
    }
}

/// The single public `SignEvent` operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct SignEventTask;

impl SignEventTask {
    pub fn new() -> Self {
        Self
    }

    pub fn sign(&self, engine: &mut SignerEngine, input: SignEventInput) -> SignEventOutcome {
        let SignEventInput {
            channel,
            frame_version,
            request,
            now_ms,
        } = input;
        let mut state = sign_event_flow::State::Requested;
        if channel != SignChannel::SignSocket {
            let terminal = state
                .step(sign_event_flow::Event::InvalidChannel)
                .expect("sign_event_flow declares InvalidChannel");
            debug_assert_eq!(terminal, sign_event_flow::State::Rejected);
            return SignEventOutcome::Rejected(SignerProtocolError::InvalidRequest);
        }
        if frame_version != SIGNER_PROTOCOL_VERSION_V2 {
            let terminal = state
                .step(sign_event_flow::Event::InvalidVersion)
                .expect("sign_event_flow declares InvalidVersion");
            debug_assert_eq!(terminal, sign_event_flow::State::Rejected);
            return SignEventOutcome::Rejected(
                SignerProtocolError::UnsupportedProtocolVersion,
            );
        }
        state = state
            .step(sign_event_flow::Event::Start)
            .expect("sign_event_flow accepts Start from Requested");
        let fail = |engine: &mut SignerEngine, result: &str, digest: Option<MessageDigest>| {
            engine.audit.push(AuditEvent::new_event_account(
                now_ms,
                "event_account_sign",
                event_account_audit_detail(
                    request.transfer_id(),
                    request.step(),
                    Some(request.event_public_key()),
                    digest,
                    result,
                ),
            ));
        };
        engine.tick(now_ms);
        if request.protocol_version() != SIGNER_PROTOCOL_VERSION_V2 {
            fail(engine, "unsupported_protocol_version", None);
            let terminal = state
                .step(sign_event_flow::Event::Rejected)
                .expect("sign_event_flow declares Rejected");
            debug_assert_eq!(terminal, sign_event_flow::State::Rejected);
            return SignEventOutcome::Rejected(SignerProtocolError::UnsupportedProtocolVersion);
        }
        let computed = Sha256::digest(request.message_bytes());
        let mut expected_digest = [0u8; 32];
        expected_digest.copy_from_slice(&computed);
        if expected_digest != request.message_digest().bytes() {
            fail(engine, "digest_mismatch", Some(request.message_digest()));
            let terminal = state
                .step(sign_event_flow::Event::Rejected)
                .expect("sign_event_flow declares Rejected");
            debug_assert_eq!(terminal, sign_event_flow::State::Rejected);
            return SignEventOutcome::Rejected(SignerProtocolError::InvalidRequest);
        }
        let Some(entry) = engine.event_accounts.get(request.handle()) else {
            fail(engine, "unavailable", Some(request.message_digest()));
            let terminal = state
                .step(sign_event_flow::Event::Rejected)
                .expect("sign_event_flow declares Rejected");
            debug_assert_eq!(terminal, sign_event_flow::State::Rejected);
            return SignEventOutcome::Rejected(SignerProtocolError::EventAccountUnavailable);
        };
        let expected_binding = EventAccountPublicBinding {
            handle: request.handle().clone(),
            transfer_id: entry.transfer_id.clone(),
            step: entry.step,
            chain: entry.chain,
            capability: entry.capability,
            public_key: entry.public_key.clone(),
            expires_at_ms: entry.expires_at_ms,
        };
        let offered_binding = EventAccountPublicBinding {
            handle: request.handle().clone(),
            transfer_id: request.transfer_id().clone(),
            step: request.step(),
            chain: request.chain(),
            capability: request.capability(),
            public_key: request.event_public_key().clone(),
            expires_at_ms: entry.expires_at_ms,
        };
        let use_state = match entry.state {
            EventAccountState::Active => EventAccountUseState::Active,
            EventAccountState::Signed => EventAccountUseState::Signed,
            EventAccountState::Retired => EventAccountUseState::Retired,
            EventAccountState::Expired => EventAccountUseState::Expired,
        };
        let bound_digest = if entry.state == EventAccountState::Active
            && !elapsed_deadline_reached(now_ms, entry.expires_at_ms)
        {
            entry.bound_digest
        } else {
            None
        };
        let entry_state = entry.state;
        let public_key = entry.public_key.clone();
        let expires_at_ms = entry.expires_at_ms;
        let authorization = AuthorizeEventUseTask::new().authorize_event_use(
            &AuthorizeEventUseInput {
                expected: expected_binding,
                offered: offered_binding,
                state: use_state,
                bound_digest,
                request_digest: request.message_digest(),
                now_ms,
            },
        );
        match authorization {
            AuthorizeEventUseOutcome::PermittedOnce => {}
            AuthorizeEventUseOutcome::WrongPurpose
            | AuthorizeEventUseOutcome::WrongIdentity
            | AuthorizeEventUseOutcome::SlotMismatch => {
                fail(engine, "binding_mismatch", Some(request.message_digest()));
                let terminal = state
                    .step(sign_event_flow::Event::Rejected)
                    .expect("sign_event_flow declares Rejected");
                debug_assert_eq!(terminal, sign_event_flow::State::Rejected);
                return SignEventOutcome::Rejected(
                    SignerProtocolError::EventAccountBindingMismatch,
                );
            }
            AuthorizeEventUseOutcome::WrongDigest => {
                fail(
                    engine,
                    "digest_binding_mismatch",
                    Some(request.message_digest()),
                );
                let terminal = state
                    .step(sign_event_flow::Event::Rejected)
                    .expect("sign_event_flow declares Rejected");
                debug_assert_eq!(terminal, sign_event_flow::State::Rejected);
                return SignEventOutcome::Rejected(
                    SignerProtocolError::EventAccountBindingMismatch,
                );
            }
            AuthorizeEventUseOutcome::Consumed => {
                let result = match entry_state {
                    EventAccountState::Signed => "already_used",
                    EventAccountState::Retired => "retired",
                    _ => "already_used",
                };
                fail(engine, result, Some(request.message_digest()));
                let terminal = state
                    .step(sign_event_flow::Event::Rejected)
                    .expect("sign_event_flow declares Rejected");
                debug_assert_eq!(terminal, sign_event_flow::State::Rejected);
                return SignEventOutcome::Rejected(SignerProtocolError::EventAccountUnavailable);
            }
            AuthorizeEventUseOutcome::Expired => {
                fail(engine, "expired", Some(request.message_digest()));
                let terminal = state
                    .step(sign_event_flow::Event::Rejected)
                    .expect("sign_event_flow declares Rejected");
                debug_assert_eq!(terminal, sign_event_flow::State::Rejected);
                return SignEventOutcome::Rejected(SignerProtocolError::EventAccountUnavailable);
            }
        }
        state = state
            .step(sign_event_flow::Event::Validated)
            .expect("sign_event_flow accepts Validated from Validating");
        let signature_result = {
            let entry = engine
                .event_accounts
                .get_mut(request.handle())
                .expect("event account entry exists");
            entry.bound_digest = Some(request.message_digest());
            match entry.key.as_ref() {
                Some(key) => match OpenSslSignEventTask::new().sign(key, request.message_bytes()) {
                    OpenSslSignEventOutcome::Signed(signature) => Ok(signature),
                    OpenSslSignEventOutcome::Rejected(_) => Err("sign_failed"),
                },
                None => Err("unavailable"),
            }
        };
        let signature = match signature_result {
            Ok(signature) => signature,
            Err(result) => {
                fail(engine, result, Some(request.message_digest()));
                let terminal = state
                    .step(sign_event_flow::Event::Rejected)
                    .expect("sign_event_flow declares Rejected");
                debug_assert_eq!(terminal, sign_event_flow::State::Rejected);
                return SignEventOutcome::Rejected(SignerProtocolError::EventAccountUnavailable);
            }
        };
        if verify_message(&public_key, request.message_bytes(), &signature).is_err() {
            fail(engine, "local_verify_failed", Some(request.message_digest()));
            let terminal = state
                .step(sign_event_flow::Event::Rejected)
                .expect("sign_event_flow declares Rejected");
            debug_assert_eq!(terminal, sign_event_flow::State::Rejected);
            return SignEventOutcome::Rejected(SignerProtocolError::EventAccountUnavailable);
        }
        state = state
            .step(sign_event_flow::Event::Authorized)
            .expect("sign_event_flow accepts Authorized from Authorizing");
        if let Some(entry) = engine.event_accounts.get_mut(request.handle()) {
            entry.state = EventAccountState::Signed;
            if let Some(key) = entry.key.take() {
                drop(key);
            }
        }
        engine.audit.push(AuditEvent::new_event_account(
            now_ms,
            "event_account_sign",
            event_account_audit_detail(
                request.transfer_id(),
                request.step(),
                Some(&public_key),
                Some(request.message_digest()),
                "signed",
            ),
        ));
        engine.audit.push(AuditEvent::new_event_account(
            now_ms,
            "event_account_wipe",
            event_account_audit_detail(
                request.transfer_id(),
                request.step(),
                Some(&public_key),
                Some(request.message_digest()),
                "wiped_after_sign",
            ),
        ));
        match SignerEventAccountSignature::new(
            SIGNER_PROTOCOL_VERSION_V2,
            request.request_id().clone(),
            request.handle().clone(),
            request.transfer_id().clone(),
            request.step(),
            request.chain(),
            request.capability(),
            public_key,
            request.message_digest(),
            signature,
            expires_at_ms,
        ) {
            Ok(signed) => {
                let terminal = state
                    .step(sign_event_flow::Event::Signed)
                    .expect("sign_event_flow declares Signed");
                debug_assert_eq!(terminal, sign_event_flow::State::Signed);
                SignEventOutcome::Signed(signed)
            }
            Err(error) => {
                let terminal = state
                    .step(sign_event_flow::Event::Rejected)
                    .expect("sign_event_flow declares Rejected");
                debug_assert_eq!(terminal, sign_event_flow::State::Rejected);
                SignEventOutcome::Rejected(error)
            }
        }
    }
}

machine! {
    /// RetireEvent operation: explicit protocol retirement, fixed-TTL expiry
    /// cleanup and service-end wipe of controlled event-account capabilities.
    /// Each remaining in-memory key is wiped under the original ordering and
    /// later signing with the same handle is refused. Every other cell is an
    /// explicit reject returning `None`.
    pub retire_event_flow {
        initial: Requested;
        states { Requested, Validating, Retiring, Expiring, Sweeping }
        terminal { Retired, Expired, ServiceEnded, Rejected }
        events {
            Start, Expire, ServiceEnd, InvalidChannel, InvalidVersion,
            InvalidProtocolVersion, Missing, BindingMismatch, EntryExpired,
            AlreadyRetired, Validated, Retired, Cleaned, Rejected
        }
        open {}
        transitions {
            Requested {
                Start => Validating,
                Expire => Expiring,
                ServiceEnd => Sweeping,
                InvalidChannel => Rejected,
                InvalidVersion => Rejected,
            }
            Validating {
                InvalidProtocolVersion => Rejected,
                Missing => Rejected,
                BindingMismatch => Rejected,
                EntryExpired => Rejected,
                AlreadyRetired => Retired,
                Validated => Retiring,
                Rejected => Rejected,
            }
            Retiring {
                Retired => Retired,
                Rejected => Rejected,
            }
            Expiring {
                Cleaned => Expired,
            }
            Sweeping {
                Cleaned => ServiceEnded,
            }
        }
        reject {
            Requested {
                InvalidProtocolVersion, Missing, BindingMismatch, EntryExpired,
                AlreadyRetired, Validated, Retired, Cleaned, Rejected,
            }
            Validating {
                Start, Expire, ServiceEnd, InvalidChannel, InvalidVersion,
                Retired, Cleaned,
            }
            Retiring {
                Start, Expire, ServiceEnd, InvalidChannel, InvalidVersion,
                InvalidProtocolVersion, Missing, BindingMismatch, EntryExpired,
                AlreadyRetired, Validated, Cleaned,
            }
            Expiring {
                Start, Expire, ServiceEnd, InvalidChannel, InvalidVersion,
                InvalidProtocolVersion, Missing, BindingMismatch, EntryExpired,
                AlreadyRetired, Validated, Retired, Rejected,
            }
            Sweeping {
                Start, Expire, ServiceEnd, InvalidChannel, InvalidVersion,
                InvalidProtocolVersion, Missing, BindingMismatch, EntryExpired,
                AlreadyRetired, Validated, Retired, Rejected,
            }
        }
    }
}

/// Input to the single `RetireEvent` operation: explicit protocol retirement,
/// fixed 300000 ms expiry cleanup or service-end cleanup.
#[derive(Debug, Clone)]
pub enum RetireEventInput {
    Request {
        channel: SignChannel,
        frame_version: u16,
        request: SignerRetireEventAccountRequest,
        now_ms: u64,
    },
    Expire {
        now_ms: u64,
    },
    ServiceEnd {
        now_ms: u64,
    },
}

/// Typed answer of the single `RetireEvent` operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RetireEventOutcome {
    Retired(SignerEventAccountRetirement),
    Expired,
    ServiceEnded,
    Rejected(SignerProtocolError),
}

impl RetireEventOutcome {
    pub fn terminal_state(&self) -> retire_event_flow::State {
        match self {
            Self::Retired(_) => retire_event_flow::State::Retired,
            Self::Expired => retire_event_flow::State::Expired,
            Self::ServiceEnded => retire_event_flow::State::ServiceEnded,
            Self::Rejected(_) => retire_event_flow::State::Rejected,
        }
    }
}

/// The single public `RetireEvent` operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct RetireEventTask;

impl RetireEventTask {
    pub fn new() -> Self {
        Self
    }

    pub fn retire(
        &self,
        engine: &mut SignerEngine,
        input: RetireEventInput,
    ) -> RetireEventOutcome {
        let mut state = retire_event_flow::State::Requested;
        match input {
            RetireEventInput::Expire { now_ms } => {
                state = state
                    .step(retire_event_flow::Event::Expire)
                    .expect("retire_event_flow accepts Expire from Requested");
                let mut audits = Vec::new();
                for entry in engine.event_accounts.values_mut() {
                    if matches!(
                        entry.state,
                        EventAccountState::Active | EventAccountState::Signed
                    ) && elapsed_deadline_reached(now_ms, entry.expires_at_ms)
                    {
                        let had_key = entry.key.take().is_some();
                        entry.state = EventAccountState::Expired;
                        if had_key {
                            audits.push(AuditEvent::new_event_account(
                                now_ms,
                                "event_account_wipe",
                                event_account_audit_detail(
                                    &entry.transfer_id,
                                    entry.step,
                                    Some(&entry.public_key),
                                    entry.bound_digest,
                                    "expired",
                                ),
                            ));
                        }
                    }
                }
                engine.audit.extend(audits);
                let terminal = state
                    .step(retire_event_flow::Event::Cleaned)
                    .expect("retire_event_flow declares Cleaned from Expiring");
                debug_assert_eq!(terminal, retire_event_flow::State::Expired);
                RetireEventOutcome::Expired
            }
            RetireEventInput::ServiceEnd { now_ms } => {
                state = state
                    .step(retire_event_flow::Event::ServiceEnd)
                    .expect("retire_event_flow accepts ServiceEnd from Requested");
                let mut audits = Vec::new();
                for entry in engine.event_accounts.values_mut() {
                    if let Some(key) = entry.key.take() {
                        drop(key);
                        if entry.state == EventAccountState::Active {
                            entry.state = EventAccountState::Expired;
                        }
                        audits.push(AuditEvent::new_event_account(
                            now_ms,
                            "event_account_wipe",
                            event_account_audit_detail(
                                &entry.transfer_id,
                                entry.step,
                                Some(&entry.public_key),
                                entry.bound_digest,
                                "process_end",
                            ),
                        ));
                    }
                }
                engine.audit.extend(audits);
                let terminal = state
                    .step(retire_event_flow::Event::Cleaned)
                    .expect("retire_event_flow declares Cleaned from Sweeping");
                debug_assert_eq!(terminal, retire_event_flow::State::ServiceEnded);
                RetireEventOutcome::ServiceEnded
            }
            RetireEventInput::Request {
                channel,
                frame_version,
                request,
                now_ms,
            } => {
                if channel != SignChannel::SignSocket {
                    let terminal = state
                        .step(retire_event_flow::Event::InvalidChannel)
                        .expect("retire_event_flow declares InvalidChannel");
                    debug_assert_eq!(terminal, retire_event_flow::State::Rejected);
                    return RetireEventOutcome::Rejected(SignerProtocolError::InvalidRequest);
                }
                if frame_version != SIGNER_PROTOCOL_VERSION_V2 {
                    let terminal = state
                        .step(retire_event_flow::Event::InvalidVersion)
                        .expect("retire_event_flow declares InvalidVersion");
                    debug_assert_eq!(terminal, retire_event_flow::State::Rejected);
                    return RetireEventOutcome::Rejected(
                        SignerProtocolError::UnsupportedProtocolVersion,
                    );
                }
                state = state
                    .step(retire_event_flow::Event::Start)
                    .expect("retire_event_flow accepts Start from Requested");
                engine.tick(now_ms);
                let fail = |engine: &mut SignerEngine, result: &str| {
                    engine.audit.push(AuditEvent::new_event_account(
                        now_ms,
                        "event_account_retire",
                        event_account_audit_detail(
                            request.transfer_id(),
                            request.step(),
                            Some(request.event_public_key()),
                            None,
                            result,
                        ),
                    ));
                };
                if request.protocol_version() != SIGNER_PROTOCOL_VERSION_V2 {
                    fail(engine, "unsupported_protocol_version");
                    let terminal = state
                        .step(retire_event_flow::Event::InvalidProtocolVersion)
                        .expect("retire_event_flow declares InvalidProtocolVersion");
                    debug_assert_eq!(terminal, retire_event_flow::State::Rejected);
                    return RetireEventOutcome::Rejected(
                        SignerProtocolError::UnsupportedProtocolVersion,
                    );
                }
                let Some(entry) = engine.event_accounts.get(request.handle()) else {
                    fail(engine, "unavailable");
                    let terminal = state
                        .step(retire_event_flow::Event::Missing)
                        .expect("retire_event_flow declares Missing");
                    debug_assert_eq!(terminal, retire_event_flow::State::Rejected);
                    return RetireEventOutcome::Rejected(
                        SignerProtocolError::EventAccountUnavailable,
                    );
                };
                if entry.transfer_id != *request.transfer_id()
                    || entry.step != request.step()
                    || entry.chain != request.chain()
                    || entry.capability != request.capability()
                    || entry.public_key != *request.event_public_key()
                {
                    fail(engine, "binding_mismatch");
                    let terminal = state
                        .step(retire_event_flow::Event::BindingMismatch)
                        .expect("retire_event_flow declares BindingMismatch");
                    debug_assert_eq!(terminal, retire_event_flow::State::Rejected);
                    return RetireEventOutcome::Rejected(
                        SignerProtocolError::EventAccountBindingMismatch,
                    );
                }
                let entry_state = entry.state;
                let public_key = entry.public_key.clone();
                let bound_digest = entry.bound_digest;
                let already_retired = match entry_state {
                    EventAccountState::Expired => {
                        fail(engine, "expired");
                        let terminal = state
                            .step(retire_event_flow::Event::EntryExpired)
                            .expect("retire_event_flow declares EntryExpired");
                        debug_assert_eq!(terminal, retire_event_flow::State::Rejected);
                        return RetireEventOutcome::Rejected(
                            SignerProtocolError::EventAccountUnavailable,
                        );
                    }
                    EventAccountState::Retired => true,
                    EventAccountState::Active | EventAccountState::Signed => {
                        state = state
                            .step(retire_event_flow::Event::Validated)
                            .expect("retire_event_flow declares Validated");
                        let key = engine
                            .event_accounts
                            .get_mut(request.handle())
                            .and_then(|entry| {
                                entry.state = EventAccountState::Retired;
                                entry.key.take()
                            });
                        if let Some(key) = key {
                            drop(key);
                            engine.audit.push(AuditEvent::new_event_account(
                                now_ms,
                                "event_account_wipe",
                                event_account_audit_detail(
                                    request.transfer_id(),
                                    request.step(),
                                    Some(&public_key),
                                    bound_digest,
                                    "wiped_on_retire",
                                ),
                            ));
                        }
                        false
                    }
                };
                engine.audit.push(AuditEvent::new_event_account(
                    now_ms,
                    "event_account_retire",
                    event_account_audit_detail(
                        request.transfer_id(),
                        request.step(),
                        Some(&public_key),
                        bound_digest,
                        "retired",
                    ),
                ));
                match SignerEventAccountRetirement::new(
                    SIGNER_PROTOCOL_VERSION_V2,
                    request.handle().clone(),
                    request.transfer_id().clone(),
                    request.step(),
                    request.chain(),
                    request.capability(),
                    public_key,
                    true,
                ) {
                    Ok(retired) => {
                        if already_retired {
                            let terminal = state
                                .step(retire_event_flow::Event::AlreadyRetired)
                                .expect("retire_event_flow declares AlreadyRetired");
                            debug_assert_eq!(terminal, retire_event_flow::State::Retired);
                        } else {
                            let terminal = state
                                .step(retire_event_flow::Event::Retired)
                                .expect("retire_event_flow declares Retired");
                            debug_assert_eq!(terminal, retire_event_flow::State::Retired);
                        }
                        RetireEventOutcome::Retired(retired)
                    }
                    Err(error) => {
                        let terminal = state
                            .step(retire_event_flow::Event::Rejected)
                            .expect("retire_event_flow declares Rejected");
                        debug_assert_eq!(terminal, retire_event_flow::State::Rejected);
                        RetireEventOutcome::Rejected(error)
                    }
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EventAccountState {
    Active,
    Signed,
    Retired,
    Expired,
}

struct EventAccountEntry {
    key: Option<EphemeralEventKey>,
    transfer_id: BridgeTransferId,
    step: BridgeWriteStep,
    chain: SignerChain,
    capability: SignerEventAccountCapability,
    public_key: SignerPublicKey,
    expires_at_ms: u64,
    bound_digest: Option<MessageDigest>,
    state: EventAccountState,
}

fn event_account_audit_detail(
    transfer_id: &BridgeTransferId,
    step: BridgeWriteStep,
    public_key: Option<&SignerPublicKey>,
    digest: Option<MessageDigest>,
    result: &str,
) -> String {
    format!(
        "transfer_id={} step={} public_key={} digest={} result={}",
        transfer_id.as_str(),
        step.as_str(),
        public_key.map(SignerPublicKey::as_str).unwrap_or("-"),
        digest
            .map(|value| value.to_hex())
            .unwrap_or_else(|| "-".to_string()),
        result
    )
}

/// Signer Host state machine, cached unlocked keys and policy enforcement.
pub struct SignerEngine {
    config: SignerHostConfig,
    capabilities: OpenSslCapabilities,
    solana: SlotRuntime<UnlockedKey>,
    evm: Option<SlotRuntime<UnlockedEvmKey>>,
    event_accounts: BTreeMap<SignerEventAccountHandle, EventAccountEntry>,
    audit: Vec<AuditEvent>,
}

impl SignerEngine {
    /// Create a locked engine after probing OpenSSL and inspecting key file
    /// metadata (the key file contents are not read or decrypted).
    pub fn new(config: SignerHostConfig, now_ms: u64) -> Result<Self, WriteErrorCode> {
        config.validate()?;
        Self::new_validated(config, now_ms)
    }

    /// Create a locked engine from an already validated configuration. The
    /// startup operation machine owns config validation before this entry;
    /// Probe and InspectKey still run through their single operation handles.
    pub(crate) fn new_validated(
        config: SignerHostConfig,
        now_ms: u64,
    ) -> Result<Self, WriteErrorCode> {
        let capabilities = ProbeTask::new().probe(ProbeInput::Actual).into_result()?;
        Self::new_with_capabilities(config, now_ms, capabilities)
    }

    fn new_with_capabilities(
        config: SignerHostConfig,
        _now_ms: u64,
        capabilities: OpenSslCapabilities,
    ) -> Result<Self, WriteErrorCode> {
        if capabilities.provider() != SignerProvider::OpenSsl {
            return Err(WriteErrorCode::SignerProviderUnsupported);
        }
        if config.evm_key_path().is_some() && !capabilities.secp256k1_supported() {
            return Err(WriteErrorCode::OpenSslUnsupported);
        }
        let key_snapshot = InspectKeyTask::new()
            .inspect(config.key_path())
            .into_result()?;
        let evm = match (
            config.evm_key_path(),
            config.evm_public_key(),
            config.evm_address(),
        ) {
            (Some(key_path), Some(_), Some(_)) => Some(SlotRuntime::new(
                InspectKeyTask::new().inspect(key_path).into_result()?,
            )),
            _ => None,
        };
        Ok(Self {
            config,
            capabilities,
            solana: SlotRuntime::new(key_snapshot),
            evm,
            event_accounts: BTreeMap::new(),
            audit: Vec::new(),
        })
    }

    pub fn config(&self) -> &SignerHostConfig {
        &self.config
    }

    pub fn capabilities(&self) -> OpenSslCapabilities {
        self.capabilities
    }

    pub fn state(&self) -> signer_unlock_flow::State {
        self.solana.state
    }

    pub fn unlocked_at_ms(&self) -> Option<u64> {
        self.solana.unlocked_at_ms
    }

    pub fn last_successful_sign_ms(&self) -> Option<u64> {
        self.solana.last_successful_sign_ms
    }

    pub fn idle_deadline_ms(&self) -> Option<u64> {
        self.solana.idle_deadline_ms
    }

    pub fn failed_unlock_attempts(&self) -> u32 {
        self.solana.failed_unlock_attempts
    }

    pub fn cooldown_until_ms(&self) -> Option<u64> {
        self.solana.cooldown_until_ms
    }

    pub fn has_slot(&self, slot: SignerKeySlot) -> bool {
        match slot {
            SignerKeySlot::SolanaEd25519 => true,
            SignerKeySlot::EvmEcdsa => self.evm.is_some(),
        }
    }

    fn slot_state(&self, slot: SignerKeySlot) -> Option<signer_unlock_flow::State> {
        match slot {
            SignerKeySlot::SolanaEd25519 => Some(self.solana.state),
            SignerKeySlot::EvmEcdsa => self.evm.as_ref().map(|runtime| runtime.state),
        }
    }

    pub fn slot_unlocked_at_ms(&self, slot: SignerKeySlot) -> Option<u64> {
        match slot {
            SignerKeySlot::SolanaEd25519 => self.solana.unlocked_at_ms,
            SignerKeySlot::EvmEcdsa => self.evm.as_ref().and_then(|runtime| runtime.unlocked_at_ms),
        }
    }

    pub fn slot_last_successful_sign_ms(&self, slot: SignerKeySlot) -> Option<u64> {
        match slot {
            SignerKeySlot::SolanaEd25519 => self.solana.last_successful_sign_ms,
            SignerKeySlot::EvmEcdsa => self
                .evm
                .as_ref()
                .and_then(|runtime| runtime.last_successful_sign_ms),
        }
    }

    pub fn slot_idle_deadline_ms(&self, slot: SignerKeySlot) -> Option<u64> {
        match slot {
            SignerKeySlot::SolanaEd25519 => self.solana.idle_deadline_ms,
            SignerKeySlot::EvmEcdsa => self
                .evm
                .as_ref()
                .and_then(|runtime| runtime.idle_deadline_ms),
        }
    }

    pub fn slot_failed_unlock_attempts(&self, slot: SignerKeySlot) -> Option<u32> {
        match slot {
            SignerKeySlot::SolanaEd25519 => Some(self.solana.failed_unlock_attempts),
            SignerKeySlot::EvmEcdsa => self
                .evm
                .as_ref()
                .map(|runtime| runtime.failed_unlock_attempts),
        }
    }

    pub fn slot_cooldown_until_ms(&self, slot: SignerKeySlot) -> Option<u64> {
        match slot {
            SignerKeySlot::SolanaEd25519 => self.solana.cooldown_until_ms,
            SignerKeySlot::EvmEcdsa => self
                .evm
                .as_ref()
                .and_then(|runtime| runtime.cooldown_until_ms),
        }
    }

    pub fn all_locked(&self) -> bool {
        self.solana.is_locked()
            && self
                .evm
                .as_ref()
                .is_none_or(SlotRuntime::is_locked)
    }

    pub fn any_unlocked(&self) -> bool {
        !self.all_locked()
    }

    pub fn earliest_idle_deadline_ms(&self) -> Option<u64> {
        let solana = self.solana.idle_deadline_ms;
        let evm = self
            .evm
            .as_ref()
            .and_then(|runtime| runtime.idle_deadline_ms);
        match (solana, evm) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        }
    }

    pub fn audit_events(&self) -> &[AuditEvent] {
        &self.audit
    }

    fn v1_identity(&self) -> Result<SignerIdentity, WriteErrorCode> {
        SignerIdentity::new(
            SIGNER_PROTOCOL_VERSION,
            SignatureScheme::Ed25519,
            self.config.public_key.clone(),
            vec![Network::MainnetBeta],
            self.config.provider,
            signer_state(self.solana.state),
        )
        .map_err(|_| WriteErrorCode::ContractViolation)
    }

    fn configured_identity_v2(&self) -> Result<SignerIdentityV2, SignerProtocolError> {
        let mut slots = vec![configured_public_identity(
            &self.config,
            SignerKeySlot::SolanaEd25519,
            signer_state(self.solana.state),
        )?];
        if let Some(runtime) = self.evm.as_ref() {
            slots.push(configured_public_identity(
                &self.config,
                SignerKeySlot::EvmEcdsa,
                signer_state(runtime.state),
            )?);
        }
        SignerIdentityV2::new(SIGNER_PROTOCOL_VERSION_V2, self.config.provider, slots)
    }

    fn configured_slot_identity(
        &self,
        slot: SignerKeySlot,
    ) -> Result<SignerSlotIdentity, SignerProtocolError> {
        let state = self
            .slot_state(slot)
            .ok_or(SignerProtocolError::UnsupportedCapability)?;
        configured_public_identity(&self.config, slot, signer_state(state))
    }

    /// External timer and key-file watcher tick. Each slot is ticked
    /// independently. Returns true if this tick locked any unlocked cache.
    pub fn tick(&mut self, now_ms: u64) -> bool {
        let solana_path = self.config.key_path().clone();
        let solana_lock = self.solana.due_lock_reason(&solana_path, now_ms);
        let mut locked = false;
        if let Some(reason) = solana_lock {
            let _ = LockTask::new().lock(
                self,
                LockInput {
                    target: LockTarget::Slot(SignerKeySlot::SolanaEd25519),
                    now_ms,
                    reason,
                },
            );
            locked = true;
        }
        let evm_lock = match self.config.evm_key_path() {
            Some(evm_path) => self
                .evm
                .as_ref()
                .and_then(|runtime| runtime.due_lock_reason(evm_path, now_ms)),
            None => None,
        };
        if let Some(reason) = evm_lock {
            let _ = LockTask::new().lock(
                self,
                LockInput {
                    target: LockTarget::Slot(SignerKeySlot::EvmEcdsa),
                    now_ms,
                    reason,
                },
            );
            locked = true;
        }
        let _ = RetireEventTask::new().retire(
            self,
            RetireEventInput::Expire { now_ms },
        );
        locked
    }

    fn audit_sign_failed(
        &mut self,
        now_ms: u64,
        slot: SignerKeySlot,
        request_id: &RequestId,
        digest_hex: &str,
        result: &str,
    ) {
        self.audit.push(AuditEvent::new(
            now_ms,
            slot,
            "sign_failed",
            format!(
                "request_id={} digest={digest_hex} result={result}",
                request_id.0
            ),
        ));
    }

    fn audit_sign_ok(
        &mut self,
        now_ms: u64,
        slot: SignerKeySlot,
        request_id: &RequestId,
        digest_hex: &str,
    ) {
        self.audit.push(AuditEvent::new(
            now_ms,
            slot,
            "sign_ok",
            format!(
                "request_id={} digest={digest_hex} result=signed",
                request_id.0
            ),
        ));
    }

    fn touch_slot_after_sign(&mut self, slot: SignerKeySlot, now_ms: u64) {
        let deadline = elapsed_deadline(now_ms, self.config.idle_timeout_ms());
        match slot {
            SignerKeySlot::SolanaEd25519 => {
                self.solana.last_successful_sign_ms = Some(now_ms);
                self.solana.idle_deadline_ms = Some(deadline);
            }
            SignerKeySlot::EvmEcdsa => {
                if let Some(runtime) = self.evm.as_mut() {
                    runtime.last_successful_sign_ms = Some(now_ms);
                    runtime.idle_deadline_ms = Some(deadline);
                }
            }
        }
    }
}
