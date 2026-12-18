//! Pure CLI-facing signer protocol data.
//!
//! These shapes describe `GetIdentity` and `SignMessage` requests/responses
//! exchanged with the independent Signer Host over its Unix domain sign socket.
//! They carry only public values and unsigned message bytes. Control-protocol
//! shapes (unlock/lock/status and passphrase frames) are deliberately absent
//! from this CLI-facing crate:
//!
//! ```compile_fail
//! use kamino_agent_data::signer::control::ControlRequest;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_data::signer::UnlockFrame;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_data::signer::SignMessageRequest;
//! let _ = SignMessageRequest {
//!     request_id: unreachable!(),
//!     message_bytes: Vec::new(),
//!     message_digest: unreachable!(),
//!     network: unreachable!(),
//!     context: String::new(),
//! };
//! ```

use kamino_agent_kernel::data;
use serde::{Deserialize, Serialize};

use crate::shapes::{Network, RequestId, SafeError, SafeErrorCode};
use crate::write::{MAX_TRANSACTION_BYTES, MessageDigest, SignatureBytes, WriteErrorCode};

pub use crate::write::{SignerPublicKey, SignerSocketPath};

/// Signer protocol version implemented by P0.
pub const SIGNER_PROTOCOL_VERSION: u16 = 1;

fn invalid(message: &'static str) -> SafeError {
    SafeError::new(SafeErrorCode::InvalidInput, message)
}

data! {
    /// Signature scheme accepted by the signer protocol.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum SignatureScheme {
        Ed25519,
    }
}

impl SignatureScheme {
    pub const fn as_str(self) -> &'static str {
        match self {
            SignatureScheme::Ed25519 => "ed25519",
        }
    }
}

data! {
    /// Signer provider field reserved by the protocol. P0 implements only
    /// OpenSSL; the hardware variant is reserved and must fail closed.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    pub enum SignerProvider {
        #[serde(rename = "openssl")]
        OpenSsl,
        #[serde(rename = "hardware")]
        Hardware,
    }
}

impl SignerProvider {
    pub const fn as_str(self) -> &'static str {
        match self {
            SignerProvider::OpenSsl => "openssl",
            SignerProvider::Hardware => "hardware",
        }
    }
}

data! {
    /// Cached unlock state reported by `GetIdentity`.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum SignerState {
        Locked,
        Unlocked,
    }
}

data! {
    /// Public signer identity returned by `GetIdentity`. Never carries key
    /// bytes, key paths or passphrases.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct SignerIdentity {
        protocol_version: u16,
        scheme: SignatureScheme,
        signer_public_key: SignerPublicKey,
        network_supported: Vec<Network>,
        provider: SignerProvider,
        state: SignerState,
    }
}

impl SignerIdentity {
    pub fn new(
        protocol_version: u16,
        scheme: SignatureScheme,
        signer_public_key: SignerPublicKey,
        network_supported: Vec<Network>,
        provider: SignerProvider,
        state: SignerState,
    ) -> Result<Self, SafeError> {
        if protocol_version == 0 || network_supported.is_empty() {
            return Err(invalid("signer identity is incomplete"));
        }
        Ok(Self {
            protocol_version,
            scheme,
            signer_public_key,
            network_supported,
            provider,
            state,
        })
    }

    pub fn protocol_version(&self) -> u16 {
        self.protocol_version
    }

    pub fn scheme(&self) -> SignatureScheme {
        self.scheme
    }

    pub fn signer_public_key(&self) -> &SignerPublicKey {
        &self.signer_public_key
    }

    pub fn network_supported(&self) -> &[Network] {
        &self.network_supported
    }

    pub fn provider(&self) -> SignerProvider {
        self.provider
    }

    pub fn state(&self) -> SignerState {
        self.state
    }
}

data! {
    /// `SignMessage` request containing only the complete unsigned message
    /// bytes, their digest, network and public context. No transaction parser,
    /// file path or secret field exists here.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct SignMessageRequest {
        request_id: RequestId,
        message_bytes: Vec<u8>,
        message_digest: MessageDigest,
        network: Network,
        context: String,
    }
}

impl SignMessageRequest {
    pub fn new(
        request_id: RequestId,
        message_bytes: Vec<u8>,
        message_digest: MessageDigest,
        network: Network,
        context: impl Into<String>,
    ) -> Result<Self, SafeError> {
        let context = context.into();
        if request_id.0.is_empty()
            || message_bytes.is_empty()
            || message_bytes.len() > MAX_TRANSACTION_BYTES
            || context.is_empty()
            || context.len() > 256
        {
            return Err(invalid("sign message request is incomplete"));
        }
        if network != Network::MainnetBeta {
            return Err(SafeError::new(
                SafeErrorCode::UnsupportedSource,
                "only mainnet-beta is supported",
            ));
        }
        Ok(Self {
            request_id,
            message_bytes,
            message_digest,
            network,
            context,
        })
    }

    pub fn request_id(&self) -> &RequestId {
        &self.request_id
    }

    pub fn message_bytes(&self) -> &[u8] {
        &self.message_bytes
    }

    pub fn message_digest(&self) -> MessageDigest {
        self.message_digest
    }

    pub fn network(&self) -> Network {
        self.network
    }

    pub fn context(&self) -> &str {
        &self.context
    }
}

data! {
    /// Successful `SignMessage` reply: a 64-byte Ed25519 signature and the
    /// signer public key that produced it for local verification.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct SignedMessage {
        request_id: RequestId,
        signature: SignatureBytes,
        signer_public_key: SignerPublicKey,
    }
}

impl SignedMessage {
    pub fn new(
        request_id: RequestId,
        signature: SignatureBytes,
        signer_public_key: SignerPublicKey,
    ) -> Result<Self, SafeError> {
        if request_id.0.is_empty() {
            return Err(invalid("signed message request id is required"));
        }
        Ok(Self {
            request_id,
            signature,
            signer_public_key,
        })
    }

    pub fn request_id(&self) -> &RequestId {
        &self.request_id
    }

    pub fn signature(&self) -> SignatureBytes {
        self.signature
    }

    pub fn signer_public_key(&self) -> &SignerPublicKey {
        &self.signer_public_key
    }
}

data! {
    /// Sign-socket request enum. Only identity discovery and exact-message
    /// signing exist; there is no arbitrary-file or key-export request.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum SignerRequest {
        GetIdentity,
        SignMessage(SignMessageRequest),
    }
}

data! {
    /// Sign-socket response enum with fixed error codes.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum SignerResponse {
        Identity(SignerIdentity),
        Signed(SignedMessage),
        Error(WriteErrorCode),
    }
}

data! {
    /// Request-scoped metadata accepted by the signer transport layer; no
    /// secret or control-channel content.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct SignerConnectionConfig {
        socket_path: SignerSocketPath,
        max_frame_bytes: u32,
    }
}

impl SignerConnectionConfig {
    pub fn new(socket_path: SignerSocketPath, max_frame_bytes: u32) -> Result<Self, SafeError> {
        if max_frame_bytes == 0 {
            return Err(invalid("signer frame limit must be non-zero"));
        }
        Ok(Self {
            socket_path,
            max_frame_bytes,
        })
    }

    pub fn socket_path(&self) -> &SignerSocketPath {
        &self.socket_path
    }

    pub fn max_frame_bytes(&self) -> u32 {
        self.max_frame_bytes
    }
}
