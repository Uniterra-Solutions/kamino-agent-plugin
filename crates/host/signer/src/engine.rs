//! Signer Host unlock cache and request policy.
//!
//! The engine is independent of sockets and wall-clock APIs: callers inject a
//! monotonic millisecond timestamp so idle timeout, cooldown and key-change
//! behavior can be tested deterministically without sleeping.

use std::path::PathBuf;

use kamino_agent_data::shapes::Network;
use kamino_agent_data::signer::{
    SIGNER_PROTOCOL_VERSION, SignMessageRequest, SignatureScheme, SignedMessage, SignerIdentity,
    SignerProvider, SignerResponse, SignerState,
};
use kamino_agent_data::write::{
    MAX_TRANSACTION_BYTES, SignerPublicKey, SignerSocketPath, WriteErrorCode,
};
use kamino_agent_plugin_openssl_signer::{
    ControlResponse, KeyFileSnapshot, OpenSslCapabilities, PassphraseBytes, UnlockedKey,
    key_file_snapshot, probe_openssl, sign_message, unlock_key,
};
use sha2::{Digest, Sha256};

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
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditEvent {
    time_ms: u64,
    event: &'static str,
    detail: String,
}

impl AuditEvent {
    fn new(time_ms: u64, event: &'static str, detail: impl Into<String>) -> Self {
        Self {
            time_ms,
            event,
            detail: detail.into(),
        }
    }

    pub fn time_ms(&self) -> u64 {
        self.time_ms
    }

    pub fn event(&self) -> &'static str {
        self.event
    }

    pub fn detail(&self) -> &str {
        &self.detail
    }
}

/// Complete Signer Host configuration held by `kamino-signer serve`.
#[derive(Debug, Clone)]
pub struct SignerHostConfig {
    sign_socket: SignerSocketPath,
    control_socket: SignerSocketPath,
    key_path: PathBuf,
    public_key: SignerPublicKey,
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
            idle_timeout_secs: DEFAULT_IDLE_TIMEOUT_SECS,
            provider: SignerProvider::OpenSsl,
            openssl_path: None,
            max_frame_bytes: DEFAULT_MAX_FRAME_BYTES,
            max_unlock_attempts: DEFAULT_MAX_UNLOCK_ATTEMPTS,
            cooldown_secs: DEFAULT_COOLDOWN_SECS,
            socket_timeout_secs: DEFAULT_SOCKET_TIMEOUT_SECS,
        }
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

/// Signer Host state machine, cached unlocked key and policy enforcement.
pub struct SignerEngine {
    config: SignerHostConfig,
    capabilities: OpenSslCapabilities,
    state: signer_unlock_flow::State,
    unlocked: Option<UnlockedKey>,
    unlocked_at_ms: Option<u64>,
    last_successful_sign_ms: Option<u64>,
    idle_deadline_ms: Option<u64>,
    key_snapshot: KeyFileSnapshot,
    failed_unlock_attempts: u32,
    cooldown_until_ms: Option<u64>,
    audit: Vec<AuditEvent>,
}

impl SignerEngine {
    /// Create a locked engine after probing OpenSSL and validating key file
    /// permissions (the key file contents are not read or decrypted).
    pub fn new(config: SignerHostConfig, now_ms: u64) -> Result<Self, WriteErrorCode> {
        config.validate()?;
        let capabilities = probe_openssl()?;
        Self::new_with_capabilities(config, now_ms, capabilities)
    }

    fn new_with_capabilities(
        config: SignerHostConfig,
        _now_ms: u64,
        capabilities: OpenSslCapabilities,
    ) -> Result<Self, WriteErrorCode> {
        config.validate()?;
        if capabilities.provider() != SignerProvider::OpenSsl {
            return Err(WriteErrorCode::SignerProviderUnsupported);
        }
        let key_snapshot = key_file_snapshot(config.key_path())?;
        Ok(Self {
            config,
            capabilities,
            state: signer_unlock_flow::State::Locked,
            unlocked: None,
            unlocked_at_ms: None,
            last_successful_sign_ms: None,
            idle_deadline_ms: None,
            key_snapshot,
            failed_unlock_attempts: 0,
            cooldown_until_ms: None,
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
        self.state
    }

    pub fn is_locked(&self) -> bool {
        self.state == signer_unlock_flow::State::Locked
    }

    pub fn unlocked_at_ms(&self) -> Option<u64> {
        self.unlocked_at_ms
    }

    pub fn last_successful_sign_ms(&self) -> Option<u64> {
        self.last_successful_sign_ms
    }

    pub fn idle_deadline_ms(&self) -> Option<u64> {
        self.idle_deadline_ms
    }

    pub fn failed_unlock_attempts(&self) -> u32 {
        self.failed_unlock_attempts
    }

    pub fn cooldown_until_ms(&self) -> Option<u64> {
        self.cooldown_until_ms
    }

    pub fn audit_events(&self) -> &[AuditEvent] {
        &self.audit
    }

    /// Public identity response available in both `Locked` and `Unlocked`.
    pub fn identity(&self) -> Result<SignerIdentity, WriteErrorCode> {
        let state = if self.state == signer_unlock_flow::State::Unlocked {
            SignerState::Unlocked
        } else {
            SignerState::Locked
        };
        SignerIdentity::new(
            SIGNER_PROTOCOL_VERSION,
            SignatureScheme::Ed25519,
            self.config.public_key.clone(),
            vec![Network::MainnetBeta],
            self.config.provider,
            state,
        )
        .map_err(|_| WriteErrorCode::ContractViolation)
    }

    fn audit(&mut self, time_ms: u64, event: &'static str, detail: impl Into<String>) {
        self.audit.push(AuditEvent::new(time_ms, event, detail));
    }

    fn lock_internal(&mut self, now_ms: u64, reason: LockReason) {
        let was_unlocked = self.state == signer_unlock_flow::State::Unlocked;
        // Dropping the cached key calls EVP_PKEY_free and clears all references.
        self.unlocked = None;
        self.unlocked_at_ms = None;
        self.last_successful_sign_ms = None;
        self.idle_deadline_ms = None;
        self.state = signer_unlock_flow::State::Locked;
        if was_unlocked || reason == LockReason::Explicit {
            self.audit(now_ms, "locked", reason.as_str());
        }
    }

    /// Explicit lock request; always clears the cache and returns `Locked`.
    pub fn lock(&mut self, now_ms: u64, reason: LockReason) -> ControlResponse {
        self.lock_internal(now_ms, reason);
        ControlResponse::Locked
    }

    /// External timer and key-file watcher tick. Returns true if this tick
    /// locked an unlocked cache.
    pub fn tick(&mut self, now_ms: u64) -> bool {
        if self.state != signer_unlock_flow::State::Unlocked {
            return false;
        }
        match key_file_snapshot(self.config.key_path()) {
            Ok(current) if current == self.key_snapshot => {}
            _ => {
                self.lock_internal(now_ms, LockReason::KeyFileChanged);
                return true;
            }
        }
        if self
            .idle_deadline_ms
            .is_some_and(|deadline| now_ms >= deadline)
        {
            self.lock_internal(now_ms, LockReason::IdleTimeout);
            return true;
        }
        false
    }

    /// Attempt to decrypt the key and cache the unlocked `EVP_PKEY`.
    pub fn unlock(&mut self, mut passphrase: PassphraseBytes, now_ms: u64) -> ControlResponse {
        if let Some(cooldown_until) = self.cooldown_until_ms {
            if now_ms < cooldown_until {
                passphrase.zeroize_now();
                self.audit(
                    now_ms,
                    "unlock_failed",
                    WriteErrorCode::TooManyUnlockAttempts.as_str(),
                );
                return ControlResponse::Error(WriteErrorCode::TooManyUnlockAttempts);
            }
            self.cooldown_until_ms = None;
            self.failed_unlock_attempts = 0;
        }
        if self.state == signer_unlock_flow::State::Unlocked {
            // No re-unlock or key replacement bypass while already unlocked.
            passphrase.zeroize_now();
            return ControlResponse::Unlocked;
        }
        // Tick while locked still refreshes nothing; unlock always inspects the
        // key file through unlock_key's permission checks.
        match unlock_key(
            self.config.key_path(),
            &self.config.public_key,
            &mut passphrase,
        ) {
            Ok(key) => {
                self.key_snapshot = key.snapshot().clone();
                self.unlocked = Some(key);
                self.state = signer_unlock_flow::State::Unlocked;
                self.unlocked_at_ms = Some(now_ms);
                self.last_successful_sign_ms = None;
                self.idle_deadline_ms = Some(now_ms.saturating_add(self.config.idle_timeout_ms()));
                self.failed_unlock_attempts = 0;
                self.cooldown_until_ms = None;
                self.audit(now_ms, "unlocked", "openssl");
                ControlResponse::Unlocked
            }
            Err(code) => {
                passphrase.zeroize_now();
                self.failed_unlock_attempts = self.failed_unlock_attempts.saturating_add(1);
                self.audit(now_ms, "unlock_failed", code.as_str());
                if self.failed_unlock_attempts >= self.config.max_unlock_attempts {
                    self.cooldown_until_ms = Some(now_ms.saturating_add(self.config.cooldown_ms()));
                }
                ControlResponse::Error(code)
            }
        }
    }

    /// Validate and sign one exact unsigned message. Only successful signing
    /// refreshes the idle deadline.
    pub fn sign(&mut self, request: &SignMessageRequest, now_ms: u64) -> SignerResponse {
        let request_id = request.request_id().0.clone();
        let digest_hex = request.message_digest().to_hex();
        self.tick(now_ms);
        if self.state != signer_unlock_flow::State::Unlocked {
            self.audit(
                now_ms,
                "sign_failed",
                format!("request_id={request_id} digest={digest_hex} result=SignerLocked"),
            );
            return SignerResponse::Error(WriteErrorCode::SignerLocked);
        }
        if self.config.provider != SignerProvider::OpenSsl {
            let code = if self.config.provider == SignerProvider::Hardware {
                WriteErrorCode::HardwareSignerUnavailable
            } else {
                WriteErrorCode::SignerProviderUnsupported
            };
            self.audit(
                now_ms,
                "sign_failed",
                format!(
                    "request_id={request_id} digest={digest_hex} result={}",
                    code.as_str()
                ),
            );
            return SignerResponse::Error(code);
        }
        if request.network() != Network::MainnetBeta {
            self.audit(
                now_ms,
                "sign_failed",
                format!("request_id={request_id} digest={digest_hex} result=UnsupportedNetwork"),
            );
            return SignerResponse::Error(WriteErrorCode::UnsupportedNetwork);
        }
        if request.message_bytes().is_empty()
            || request.message_bytes().len() > MAX_TRANSACTION_BYTES
            || request.request_id().0.is_empty()
            || request.context().is_empty()
        {
            self.audit(
                now_ms,
                "sign_failed",
                format!("request_id={request_id} digest={digest_hex} result=ContractViolation"),
            );
            return SignerResponse::Error(WriteErrorCode::ContractViolation);
        }
        let digest = Sha256::digest(request.message_bytes());
        let mut expected = [0u8; 32];
        expected.copy_from_slice(&digest);
        if request.message_digest().bytes() != expected {
            self.audit(
                now_ms,
                "sign_failed",
                format!("request_id={request_id} digest={digest_hex} result=ContractViolation"),
            );
            return SignerResponse::Error(WriteErrorCode::ContractViolation);
        }
        let Some(key) = self.unlocked.as_ref() else {
            self.state = signer_unlock_flow::State::Locked;
            self.audit(
                now_ms,
                "sign_failed",
                format!("request_id={request_id} digest={digest_hex} result=SignerLocked"),
            );
            return SignerResponse::Error(WriteErrorCode::SignerLocked);
        };
        let signature = match sign_message(key, request.message_bytes()) {
            Ok(signature) => signature,
            Err(code) => {
                self.audit(
                    now_ms,
                    "sign_failed",
                    format!(
                        "request_id={request_id} digest={digest_hex} result={}",
                        code.as_str()
                    ),
                );
                return SignerResponse::Error(code);
            }
        };
        let signed = match SignedMessage::new(
            request.request_id().clone(),
            signature,
            key.public_key().clone(),
        ) {
            Ok(signed) => signed,
            Err(_) => {
                self.audit(
                    now_ms,
                    "sign_failed",
                    format!("request_id={request_id} digest={digest_hex} result=ContractViolation"),
                );
                return SignerResponse::Error(WriteErrorCode::ContractViolation);
            }
        };
        self.last_successful_sign_ms = Some(now_ms);
        self.idle_deadline_ms = Some(now_ms.saturating_add(self.config.idle_timeout_ms()));
        self.audit(
            now_ms,
            "sign_ok",
            format!("request_id={request_id} digest={digest_hex} result=signed"),
        );
        SignerResponse::Signed(signed)
    }
}
