//! Signer plugin task helpers: OpenSSL capability probe, process hardening and
//! passphrase-consuming unlock/sign orchestration.

use std::path::Path;

use uniclaviger_data::signer::{EvmAddress, EvmPublicKey, EvmSignature, SignerProvider};
use uniclaviger_data::write::{MessageDigest, SignatureBytes, SignerPublicKey, WriteErrorCode};
use uniclaviger_kernel::machine;

use crate::control::PassphraseBytes;
use crate::key_store::{
    EphemeralEventKey, KeyFileSnapshot, UnlockedEvmKey, UnlockedKey, generate_ephemeral_event_key,
    inspect_key_file, probe_secp256k1, random_event_account_handle, unlock_evm_key_file,
    unlock_key_file, verify_evm_digest_bytes, verify_message_bytes,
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

pub(crate) fn unlock_key_task(
    path: &Path,
    expected_public_key: &SignerPublicKey,
    passphrase: &mut PassphraseBytes,
) -> Result<UnlockedKey, WriteErrorCode> {
    let result = unlock_key_file(path, expected_public_key, passphrase.as_bytes());
    // The passphrase is zeroized on every path immediately after OpenSSL decryption.
    passphrase.zeroize_now();
    result
}

pub(crate) fn sign_message_task(
    key: &UnlockedKey,
    message: &[u8],
) -> Result<SignatureBytes, WriteErrorCode> {
    key.sign_message(message)
}

pub(crate) fn verify_message_task(
    public_key: &SignerPublicKey,
    message: &[u8],
    signature: &SignatureBytes,
) -> Result<(), WriteErrorCode> {
    verify_message_bytes(public_key, message, signature)
}

pub(crate) fn unlock_evm_key_task(
    path: &Path,
    expected_public_key: &EvmPublicKey,
    expected_address: &EvmAddress,
    passphrase: &mut PassphraseBytes,
) -> Result<UnlockedEvmKey, WriteErrorCode> {
    let result = unlock_evm_key_file(
        path,
        expected_public_key,
        expected_address,
        passphrase.as_bytes(),
    );
    // The passphrase is zeroized on every path immediately after OpenSSL decryption.
    passphrase.zeroize_now();
    result
}

pub(crate) fn sign_evm_digest_task(
    key: &UnlockedEvmKey,
    digest: &MessageDigest,
) -> Result<EvmSignature, WriteErrorCode> {
    key.sign_digest(digest)
}

pub(crate) fn verify_evm_digest_task(
    public_key: &EvmPublicKey,
    address: &EvmAddress,
    digest: &MessageDigest,
    signature: &EvmSignature,
) -> Result<(), WriteErrorCode> {
    verify_evm_digest_bytes(public_key, address, digest, signature)
}

pub(crate) fn generate_ephemeral_event_key_task() -> Result<EphemeralEventKey, WriteErrorCode> {
    generate_ephemeral_event_key()
}

pub(crate) fn sign_ephemeral_event_message_task(
    key: &EphemeralEventKey,
    message: &[u8],
) -> Result<SignatureBytes, WriteErrorCode> {
    key.sign_message(message)
}

pub(crate) fn random_event_account_handle_task() -> Result<String, WriteErrorCode> {
    random_event_account_handle()
}
