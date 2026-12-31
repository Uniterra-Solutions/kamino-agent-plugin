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
use uniclaviger_data::signer::{
    EvmAddress, EvmPublicKey, SIGNER_EVENT_ACCOUNT_CAPABILITY_TTL_MS, SIGNER_PROTOCOL_VERSION,
    SIGNER_PROTOCOL_VERSION_V2, SignMessageRequest, SignMessageRequestV2, SignatureScheme,
    SignedMessage, SignedMessageV2, SignerAllocateEventAccountRequest, SignerCapability,
    SignerChain, SignerEventAccountAllocation, SignerEventAccountCapability,
    SignerEventAccountHandle, SignerEventAccountRetirement, SignerEventAccountSignature,
    SignerIdentity, SignerIdentityV2, SignerKeySlot, SignerProtocolError, SignerProvider,
    SignerResponse, SignerResponseV2, SignerRetireEventAccountRequest,
    SignerSignEventAccountRequest, SignerSignature, SignerSlotIdentity, SignerSlotPublicIdentity,
    SignerState,
};
use uniclaviger_data::write::{
    MAX_TRANSACTION_BYTES, MessageDigest, SignerPublicKey, SignerSocketPath, WriteErrorCode,
};
use uniclaviger_kernel::machine;
use uniclaviger_openssl_signer::{
    DestroyKeyInput, DestroyKeyTask, EphemeralEventKey, InspectKeyTask, KeyFileSnapshot,
    OpenSslCapabilities, PassphraseBytes, ProbeInput, ProbeTask, UnlockPrimaryOutcome,
    UnlockPrimaryTask, UnlockSecondaryOutcome, UnlockSecondaryTask, UnlockedEvmKey, UnlockedKey,
    generate_event_account_key, sign_event_account_message, sign_evm_digest, sign_message,
    verify_message,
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
                engine.wipe_event_accounts_for_process_end(now_ms);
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
        match engine.slot_identity(slot) {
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

    /// Public v1 Solana-only identity response available in both `Locked` and
    /// `Unlocked`.
    pub fn identity(&self) -> Result<SignerIdentity, WriteErrorCode> {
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

    /// Complete v2 identity for every configured slot. Legacy single-key
    /// startup yields exactly one Solana Ed25519 slot.
    pub fn identity_v2(&self) -> Result<SignerIdentityV2, SignerProtocolError> {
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

    /// Public identity/status of one explicit slot. A slot that is not
    /// configured is rejected and never guessed.
    pub fn slot_identity(
        &self,
        slot: SignerKeySlot,
    ) -> Result<SignerSlotIdentity, SignerProtocolError> {
        let state = self
            .slot_state(slot)
            .ok_or(SignerProtocolError::UnsupportedCapability)?;
        configured_public_identity(&self.config, slot, signer_state(state))
    }

    pub fn identity_for_request(
        &self,
        request: &SignMessageRequestV2,
    ) -> Result<SignerSlotIdentity, SignerProtocolError> {
        self.slot_identity(request.slot())
    }

    fn wipe_event_accounts_for_process_end(&mut self, now_ms: u64) {
        let mut audits = Vec::new();
        for entry in self.event_accounts.values_mut() {
            if let Some(key) = entry.key.take() {
                key.wipe();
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
        self.audit.extend(audits);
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
        self.tick_event_accounts(now_ms);
        locked
    }

    fn tick_event_accounts(&mut self, now_ms: u64) {
        let mut audits = Vec::new();
        for entry in self.event_accounts.values_mut() {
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
        self.audit.extend(audits);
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

    /// Validate and sign one exact unsigned v1 message with the Solana slot.
    /// Only successful signing refreshes the Solana idle deadline.
    pub fn sign(&mut self, request: &SignMessageRequest, now_ms: u64) -> SignerResponse {
        let request_id = request.request_id();
        let digest_hex = request.message_digest().to_hex();
        self.tick(now_ms);
        if !self.solana.is_unlocked() {
            self.audit_sign_failed(
                now_ms,
                SignerKeySlot::SolanaEd25519,
                request_id,
                &digest_hex,
                WriteErrorCode::SignerLocked.as_str(),
            );
            return SignerResponse::Error(WriteErrorCode::SignerLocked);
        }
        if self.config.provider != SignerProvider::OpenSsl {
            let code = unsupported_provider_error(self.config.provider);
            self.audit_sign_failed(
                now_ms,
                SignerKeySlot::SolanaEd25519,
                request_id,
                &digest_hex,
                code.as_str(),
            );
            return SignerResponse::Error(code);
        }
        if request.network() != Network::MainnetBeta {
            self.audit_sign_failed(
                now_ms,
                SignerKeySlot::SolanaEd25519,
                request_id,
                &digest_hex,
                WriteErrorCode::UnsupportedNetwork.as_str(),
            );
            return SignerResponse::Error(WriteErrorCode::UnsupportedNetwork);
        }
        if request.message_bytes().is_empty()
            || request.message_bytes().len() > MAX_TRANSACTION_BYTES
            || request_id.0.is_empty()
            || request.context().is_empty()
        {
            self.audit_sign_failed(
                now_ms,
                SignerKeySlot::SolanaEd25519,
                request_id,
                &digest_hex,
                WriteErrorCode::ContractViolation.as_str(),
            );
            return SignerResponse::Error(WriteErrorCode::ContractViolation);
        }
        let digest = Sha256::digest(request.message_bytes());
        let mut expected = [0u8; 32];
        expected.copy_from_slice(&digest);
        if request.message_digest().bytes() != expected {
            self.audit_sign_failed(
                now_ms,
                SignerKeySlot::SolanaEd25519,
                request_id,
                &digest_hex,
                WriteErrorCode::ContractViolation.as_str(),
            );
            return SignerResponse::Error(WriteErrorCode::ContractViolation);
        }
        let Some(key) = self.solana.unlocked.as_ref() else {
            let _ = LockTask::new().lock(
                self,
                LockInput {
                    target: LockTarget::Slot(SignerKeySlot::SolanaEd25519),
                    now_ms,
                    reason: LockReason::Explicit,
                },
            );
            self.audit_sign_failed(
                now_ms,
                SignerKeySlot::SolanaEd25519,
                request_id,
                &digest_hex,
                WriteErrorCode::SignerLocked.as_str(),
            );
            return SignerResponse::Error(WriteErrorCode::SignerLocked);
        };
        let signature = match sign_message(key, request.message_bytes()) {
            Ok(signature) => signature,
            Err(code) => {
                self.audit_sign_failed(
                    now_ms,
                    SignerKeySlot::SolanaEd25519,
                    request_id,
                    &digest_hex,
                    code.as_str(),
                );
                return SignerResponse::Error(code);
            }
        };
        let signed =
            match SignedMessage::new(request_id.clone(), signature, key.public_key().clone()) {
                Ok(signed) => signed,
                Err(_) => {
                    self.audit_sign_failed(
                        now_ms,
                        SignerKeySlot::SolanaEd25519,
                        request_id,
                        &digest_hex,
                        WriteErrorCode::ContractViolation.as_str(),
                    );
                    return SignerResponse::Error(WriteErrorCode::ContractViolation);
                }
            };
        self.touch_slot_after_sign(SignerKeySlot::SolanaEd25519, now_ms);
        self.audit_sign_ok(
            now_ms,
            SignerKeySlot::SolanaEd25519,
            request_id,
            &digest_hex,
        );
        SignerResponse::Signed(signed)
    }

    /// Validate and sign one exact v2 message bound to scheme, chain, slot,
    /// expected public identity, digest and capability. The requested slot
    /// must itself be unlocked; unlocking the other slot grants no capability.
    pub fn sign_v2(&mut self, request: &SignMessageRequestV2, now_ms: u64) -> SignerResponseV2 {
        let request_id = request.request_id();
        let digest_hex = request.message_digest().to_hex();
        let slot = request.slot();
        self.tick(now_ms);

        let identity = match self.identity_v2() {
            Ok(identity) => identity,
            Err(error) => {
                self.audit_sign_failed(now_ms, slot, request_id, &digest_hex, error.as_str());
                return SignerResponseV2::Error(error);
            }
        };
        if let Err(error) = identity.validate_request(request) {
            self.audit_sign_failed(now_ms, slot, request_id, &digest_hex, error.as_str());
            return SignerResponseV2::Error(error);
        }

        if request.scheme() == SignatureScheme::Ed25519 {
            let digest = Sha256::digest(request.message_bytes());
            let mut expected = [0u8; 32];
            expected.copy_from_slice(&digest);
            if request.message_digest().bytes() != expected {
                let error = SignerProtocolError::InvalidRequest;
                self.audit_sign_failed(now_ms, slot, request_id, &digest_hex, error.as_str());
                return SignerResponseV2::Error(error);
            }
        }

        let signed = match slot {
            SignerKeySlot::SolanaEd25519 => {
                let outcome = match self.solana.unlocked.as_ref() {
                    Some(key) => sign_message(key, request.message_bytes())
                        .map(|signature| (signature, key.public_key().clone())),
                    None => {
                        let _ = LockTask::new().lock(
                            self,
                            LockInput {
                                target: LockTarget::Slot(SignerKeySlot::SolanaEd25519),
                                now_ms,
                                reason: LockReason::Explicit,
                            },
                        );
                        Err(WriteErrorCode::SignerLocked)
                    }
                };
                match outcome {
                    Ok((signature, public_key)) => SignedMessageV2::new(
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
                    .map_err(|_| SignerProtocolError::InvalidRequest),
                    Err(code) if code == WriteErrorCode::SignerLocked => {
                        Err(SignerProtocolError::SignerLocked)
                    }
                    Err(_) => Err(SignerProtocolError::InvalidRequest),
                }
            }
            SignerKeySlot::EvmEcdsa => {
                let outcome = match self
                    .evm
                    .as_ref()
                    .and_then(|runtime| runtime.unlocked.as_ref())
                {
                    Some(key) => sign_evm_digest(key, &request.message_digest()).map(|signature| {
                        (signature, key.public_key().clone(), key.address().clone())
                    }),
                    None => {
                        let _ = LockTask::new().lock(
                            self,
                            LockInput {
                                target: LockTarget::Slot(SignerKeySlot::EvmEcdsa),
                                now_ms,
                                reason: LockReason::Explicit,
                            },
                        );
                        Err(WriteErrorCode::SignerLocked)
                    }
                };
                match outcome {
                    Ok((signature, public_key, address)) => SignedMessageV2::new(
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
                    .map_err(|_| SignerProtocolError::InvalidRequest),
                    Err(code) if code == WriteErrorCode::SignerLocked => {
                        Err(SignerProtocolError::SignerLocked)
                    }
                    Err(_) => Err(SignerProtocolError::InvalidRequest),
                }
            }
        };

        match signed {
            Ok(signed) => {
                self.touch_slot_after_sign(slot, now_ms);
                self.audit_sign_ok(now_ms, slot, request_id, &digest_hex);
                SignerResponseV2::Signed(signed)
            }
            Err(error) => {
                self.audit_sign_failed(now_ms, slot, request_id, &digest_hex, error.as_str());
                SignerResponseV2::Error(error)
            }
        }
    }

    /// Allocate one controlled one-time Solana burn event-account capability.
    /// The key pair is generated in Signer Host memory and only the public
    /// key, handle and capability expiry leave the signer. Neither main key
    /// slot unlock state authorizes this capability nor vice versa.
    pub fn allocate_event_account(
        &mut self,
        request: &SignerAllocateEventAccountRequest,
        now_ms: u64,
    ) -> SignerResponseV2 {
        self.tick(now_ms);
        if request.protocol_version() != SIGNER_PROTOCOL_VERSION_V2 {
            self.audit.push(AuditEvent::new_event_account(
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
            return SignerResponseV2::Error(SignerProtocolError::UnsupportedProtocolVersion);
        }
        let key = match generate_event_account_key() {
            Ok(key) => key,
            Err(_) => {
                self.audit.push(AuditEvent::new_event_account(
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
                return SignerResponseV2::Error(SignerProtocolError::EventAccountUnavailable);
            }
        };
        let handle = match RuntimeHandles::allocate_event_account_handle(|candidate| {
            self.event_accounts.contains_key(candidate)
        }) {
            Ok(handle) => handle,
            Err(_) => {
                let public_key = key.public_key().clone();
                key.wipe();
                self.audit.push(AuditEvent::new_event_account(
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
                return SignerResponseV2::Error(SignerProtocolError::EventAccountUnavailable);
            }
        };
        let public_key = key.public_key().clone();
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
                key.wipe();
                return SignerResponseV2::Error(error);
            }
        };
        self.event_accounts.insert(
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
        self.audit.push(AuditEvent::new_event_account(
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
        SignerResponseV2::EventAccountAllocated(allocation)
    }

    /// Sign exactly one frozen burn transaction with the bound ephemeral event
    /// account capability. The capability is single-use: the key is wiped
    /// immediately after signing, and any wrong binding, digest, retired,
    /// expired or already-used handle fails closed with no fallback.
    pub fn sign_event_account(
        &mut self,
        request: &SignerSignEventAccountRequest,
        now_ms: u64,
    ) -> SignerResponseV2 {
        self.tick(now_ms);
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
        if request.protocol_version() != SIGNER_PROTOCOL_VERSION_V2 {
            fail(self, "unsupported_protocol_version", None);
            return SignerResponseV2::Error(SignerProtocolError::UnsupportedProtocolVersion);
        }
        let computed = Sha256::digest(request.message_bytes());
        let mut expected_digest = [0u8; 32];
        expected_digest.copy_from_slice(&computed);
        if expected_digest != request.message_digest().bytes() {
            fail(self, "digest_mismatch", Some(request.message_digest()));
            return SignerResponseV2::Error(SignerProtocolError::InvalidRequest);
        }
        let Some(entry) = self.event_accounts.get(request.handle()) else {
            fail(self, "unavailable", Some(request.message_digest()));
            return SignerResponseV2::Error(SignerProtocolError::EventAccountUnavailable);
        };
        if entry.transfer_id != *request.transfer_id()
            || entry.step != request.step()
            || entry.chain != request.chain()
            || entry.capability != request.capability()
            || entry.public_key != *request.event_public_key()
        {
            let entry_public = entry.public_key.clone();
            fail(self, "binding_mismatch", Some(request.message_digest()));
            let _ = entry_public;
            return SignerResponseV2::Error(SignerProtocolError::EventAccountBindingMismatch);
        }
        match entry.state {
            EventAccountState::Active => {}
            EventAccountState::Signed => {
                fail(self, "already_used", Some(request.message_digest()));
                return SignerResponseV2::Error(SignerProtocolError::EventAccountUnavailable);
            }
            EventAccountState::Retired => {
                fail(self, "retired", Some(request.message_digest()));
                return SignerResponseV2::Error(SignerProtocolError::EventAccountUnavailable);
            }
            EventAccountState::Expired => {
                fail(self, "expired", Some(request.message_digest()));
                return SignerResponseV2::Error(SignerProtocolError::EventAccountUnavailable);
            }
        }
        if elapsed_deadline_reached(now_ms, entry.expires_at_ms) {
            fail(self, "expired", Some(request.message_digest()));
            return SignerResponseV2::Error(SignerProtocolError::EventAccountUnavailable);
        }
        if let Some(bound) = entry.bound_digest
            && bound != request.message_digest()
        {
            fail(
                self,
                "digest_binding_mismatch",
                Some(request.message_digest()),
            );
            return SignerResponseV2::Error(SignerProtocolError::EventAccountBindingMismatch);
        }
        let public_key = entry.public_key.clone();
        let expires_at_ms = entry.expires_at_ms;
        let signature = {
            let entry = self
                .event_accounts
                .get_mut(request.handle())
                .expect("event account entry exists");
            entry.bound_digest = Some(request.message_digest());
            let Some(key) = entry.key.as_ref() else {
                fail(self, "unavailable", Some(request.message_digest()));
                return SignerResponseV2::Error(SignerProtocolError::EventAccountUnavailable);
            };
            match sign_event_account_message(key, request.message_bytes()) {
                Ok(signature) => signature,
                Err(_) => {
                    fail(self, "sign_failed", Some(request.message_digest()));
                    return SignerResponseV2::Error(SignerProtocolError::EventAccountUnavailable);
                }
            }
        };
        if verify_message(&public_key, request.message_bytes(), &signature).is_err() {
            fail(self, "local_verify_failed", Some(request.message_digest()));
            return SignerResponseV2::Error(SignerProtocolError::EventAccountUnavailable);
        }
        if let Some(entry) = self.event_accounts.get_mut(request.handle()) {
            entry.state = EventAccountState::Signed;
            if let Some(key) = entry.key.take() {
                key.wipe();
            }
        }
        self.audit.push(AuditEvent::new_event_account(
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
        self.audit.push(AuditEvent::new_event_account(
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
            Ok(signed) => SignerResponseV2::EventAccountSigned(signed),
            Err(error) => SignerResponseV2::Error(error),
        }
    }

    /// Retire one controlled event-account capability. Any remaining in-memory
    /// key is wiped and later signing with the same handle is refused.
    pub fn retire_event_account(
        &mut self,
        request: &SignerRetireEventAccountRequest,
        now_ms: u64,
    ) -> SignerResponseV2 {
        self.tick(now_ms);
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
            fail(self, "unsupported_protocol_version");
            return SignerResponseV2::Error(SignerProtocolError::UnsupportedProtocolVersion);
        }
        let Some(entry) = self.event_accounts.get(request.handle()) else {
            fail(self, "unavailable");
            return SignerResponseV2::Error(SignerProtocolError::EventAccountUnavailable);
        };
        if entry.transfer_id != *request.transfer_id()
            || entry.step != request.step()
            || entry.chain != request.chain()
            || entry.capability != request.capability()
            || entry.public_key != *request.event_public_key()
        {
            fail(self, "binding_mismatch");
            return SignerResponseV2::Error(SignerProtocolError::EventAccountBindingMismatch);
        }
        let state = entry.state;
        let public_key = entry.public_key.clone();
        let bound_digest = entry.bound_digest;
        match state {
            EventAccountState::Expired => {
                fail(self, "expired");
                return SignerResponseV2::Error(SignerProtocolError::EventAccountUnavailable);
            }
            EventAccountState::Retired => {
                // Idempotent retirement of the same bound capability.
            }
            EventAccountState::Active | EventAccountState::Signed => {
                let key = self
                    .event_accounts
                    .get_mut(request.handle())
                    .and_then(|entry| {
                        entry.state = EventAccountState::Retired;
                        entry.key.take()
                    });
                if let Some(key) = key {
                    key.wipe();
                    self.audit.push(AuditEvent::new_event_account(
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
            }
        }
        self.audit.push(AuditEvent::new_event_account(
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
            Ok(retired) => SignerResponseV2::EventAccountRetired(retired),
            Err(error) => SignerResponseV2::Error(error),
        }
    }
}
