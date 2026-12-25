//! Unix sign-socket client for `GetIdentity` and `SignMessage`.
//!
//! The client only sends the complete unsigned message bytes, their SHA-256
//! digest, `network=mainnet-beta`, request id and public context. It never
//! handles key paths, passphrases or control-socket messages and never links
//! OpenSSL.

use std::io::Write;
use std::os::unix::net::UnixStream;
use std::time::Duration;

use kamino_agent_component_task_contract::contracts::{
    PrepareSignRequestTask as PrepareSignRequestContract, TaskContract, TaskDescriptor,
};
use kamino_agent_data::contracts::ProcessResult;
use kamino_agent_data::shapes::{Network, RequestId, SafeError, SafeErrorCode};
use kamino_agent_data::signer::{
    SIGNER_PROTOCOL_VERSION, SignMessageRequest, SignatureScheme, SignedMessage,
    SignerConnectionConfig, SignerIdentity,
};
use kamino_agent_data::write::{
    MAX_TRANSACTION_BYTES, MessageDigest, SignatureBytes, SignerPublicKey, UnsignedMessage,
    WriteErrorCode,
};
use sha2::{Digest, Sha256};

use crate::protocol::{
    ClientFailure, FRAME_VERSION, Frame, KIND_ERROR, KIND_GET_IDENTITY, KIND_IDENTITY,
    KIND_SIGN_MESSAGE, KIND_SIGNED, encode_sign_request, read_frame, write_frame,
};

/// Default socket read/write timeout when none is supplied.
pub const DEFAULT_IO_TIMEOUT: Duration = Duration::from_secs(10);

fn map_failure(failure: ClientFailure) -> WriteErrorCode {
    match failure {
        ClientFailure::Transport => WriteErrorCode::SignerUnavailable,
        ClientFailure::Protocol => WriteErrorCode::ContractViolation,
    }
}

fn build_sign_request(
    request_id: RequestId,
    message_bytes: &[u8],
    context: &str,
) -> Result<SignMessageRequest, WriteErrorCode> {
    let digest = Sha256::digest(message_bytes);
    let mut bytes = [0u8; 32];
    bytes.copy_from_slice(&digest);
    SignMessageRequest::new(
        request_id,
        message_bytes.to_vec(),
        MessageDigest::from_bytes(bytes),
        Network::MainnetBeta,
        context,
    )
    .map_err(|error: SafeError| match error.code {
        SafeErrorCode::UnsupportedSource => WriteErrorCode::UnsupportedNetwork,
        _ => WriteErrorCode::ContractViolation,
    })
}

/// Compute the SHA-256 message digest and construct a mainnet-beta sign
/// request with only public fields.
pub fn prepare_sign_request(
    request_id: RequestId,
    message_bytes: &[u8],
    context: &str,
) -> Result<SignMessageRequest, WriteErrorCode> {
    build_sign_request(request_id, message_bytes, context)
}

fn prepare_sign_request_error(error: WriteErrorCode) -> SafeError {
    match error {
        WriteErrorCode::UnsupportedNetwork => SafeError::new(
            SafeErrorCode::UnsupportedSource,
            "only mainnet-beta is supported",
        ),
        WriteErrorCode::InvalidAmount
        | WriteErrorCode::AmountOutOfBounds
        | WriteErrorCode::UnsupportedOperation => SafeError::new(
            SafeErrorCode::InvalidInput,
            "signer request input is invalid",
        ),
        _ => SafeError::new(
            SafeErrorCode::ContractViolation,
            "signer request could not be prepared",
        ),
    }
}

/// Task-encapsulated sign-request preparation matching the declared
/// `PrepareSignRequestTask` contract. It never contacts the signer or signs;
/// the Host passes the declared task descriptor and the final simulated
/// unsigned message by value.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PrepareSignRequestTask;

impl PrepareSignRequestTask {
    pub fn new() -> Self {
        Self
    }

    pub fn prepare_sign_request(
        &self,
        task: TaskDescriptor,
        input: (UnsignedMessage, RequestId, String),
    ) -> ProcessResult<SignMessageRequest> {
        if task != PrepareSignRequestContract::descriptor() {
            return ProcessResult::Refused(SafeError::new(
                SafeErrorCode::ContractViolation,
                "unexpected prepare sign request task descriptor",
            ));
        }
        let (message, request_id, context) = input;
        match build_sign_request(request_id, message.bytes(), &context) {
            Ok(request) => ProcessResult::Completed(request),
            Err(error) => ProcessResult::Refused(prepare_sign_request_error(error)),
        }
    }
}

/// Sign-socket client bound to one `SignerConnectionConfig`.
#[derive(Debug, Clone)]
pub struct SignerClient {
    config: SignerConnectionConfig,
    timeout: Duration,
}

impl SignerClient {
    /// Create a client using the default socket I/O timeout.
    pub fn new(config: SignerConnectionConfig) -> Self {
        Self {
            config,
            timeout: DEFAULT_IO_TIMEOUT,
        }
    }

    /// Create a client with an explicit positive socket I/O timeout.
    pub fn with_timeout(
        config: SignerConnectionConfig,
        timeout: Duration,
    ) -> Result<Self, WriteErrorCode> {
        if timeout.is_zero() {
            return Err(WriteErrorCode::ContractViolation);
        }
        Ok(Self { config, timeout })
    }

    pub fn config(&self) -> &SignerConnectionConfig {
        &self.config
    }

    fn connect(&self) -> Result<UnixStream, WriteErrorCode> {
        let stream = UnixStream::connect(self.config.socket_path().as_str())
            .map_err(|_| WriteErrorCode::SignerUnavailable)?;
        stream
            .set_read_timeout(Some(self.timeout))
            .and_then(|_| stream.set_write_timeout(Some(self.timeout)))
            .map_err(|_| WriteErrorCode::SignerUnavailable)?;
        Ok(stream)
    }

    fn exchange(&self, kind: u8, body: &[u8]) -> Result<Frame, WriteErrorCode> {
        let mut stream = self.connect()?;
        write_frame(
            &mut stream,
            self.config.max_frame_bytes(),
            FRAME_VERSION,
            kind,
            body,
        )
        .map_err(map_failure)?;
        let _ = stream.flush();
        let frame = read_frame(&mut stream, self.config.max_frame_bytes()).map_err(map_failure)?;
        if frame.version != FRAME_VERSION {
            return Err(WriteErrorCode::ContractViolation);
        }
        Ok(frame)
    }

    fn decode_error(body: &[u8]) -> Result<WriteErrorCode, WriteErrorCode> {
        serde_json::from_slice::<WriteErrorCode>(body)
            .map_err(|_| WriteErrorCode::ContractViolation)
    }

    /// Request the signer identity; works while the signer is locked.
    pub fn get_identity(&self) -> Result<SignerIdentity, WriteErrorCode> {
        let frame = self.exchange(KIND_GET_IDENTITY, &[])?;
        match frame.kind {
            KIND_IDENTITY => {
                let identity: SignerIdentity = serde_json::from_slice(&frame.body)
                    .map_err(|_| WriteErrorCode::ContractViolation)?;
                if identity.protocol_version() != SIGNER_PROTOCOL_VERSION
                    || identity.scheme() != SignatureScheme::Ed25519
                    || !identity.network_supported().contains(&Network::MainnetBeta)
                {
                    return Err(WriteErrorCode::ContractViolation);
                }
                Ok(identity)
            }
            KIND_ERROR => Err(Self::decode_error(&frame.body)?),
            _ => Err(WriteErrorCode::ContractViolation),
        }
    }

    fn validate_request(request: &SignMessageRequest) -> Result<(), WriteErrorCode> {
        if request.network() != Network::MainnetBeta {
            return Err(WriteErrorCode::UnsupportedNetwork);
        }
        if request.request_id().0.is_empty()
            || request.message_bytes().is_empty()
            || request.message_bytes().len() > MAX_TRANSACTION_BYTES
            || request.context().is_empty()
            || request.context().len() > 256
        {
            return Err(WriteErrorCode::ContractViolation);
        }
        let digest = Sha256::digest(request.message_bytes());
        let mut expected = [0u8; 32];
        expected.copy_from_slice(&digest);
        if request.message_digest().bytes() != expected {
            return Err(WriteErrorCode::ContractViolation);
        }
        Ok(())
    }

    /// Send one exact-message sign request and return the signer response.
    pub fn sign_message(
        &self,
        request: &SignMessageRequest,
    ) -> Result<SignedMessage, WriteErrorCode> {
        self.sign_message_inner(request, None)
    }

    /// Like [`Self::sign_message`], additionally requiring the returned signer
    /// public key to equal `expected_public_key` (the confirmed wallet).
    pub fn sign_message_expecting(
        &self,
        expected_public_key: &SignerPublicKey,
        request: &SignMessageRequest,
    ) -> Result<SignedMessage, WriteErrorCode> {
        self.sign_message_inner(request, Some(expected_public_key))
    }

    fn sign_message_inner(
        &self,
        request: &SignMessageRequest,
        expected_public_key: Option<&SignerPublicKey>,
    ) -> Result<SignedMessage, WriteErrorCode> {
        Self::validate_request(request)?;
        let body = encode_sign_request(request).map_err(map_failure)?;
        let frame = self.exchange(KIND_SIGN_MESSAGE, &body)?;
        match frame.kind {
            KIND_SIGNED => {
                let signed: SignedMessage = serde_json::from_slice(&frame.body)
                    .map_err(|_| WriteErrorCode::ContractViolation)?;
                if signed.request_id() != request.request_id() {
                    return Err(WriteErrorCode::ContractViolation);
                }
                // SignatureBytes already guarantees exactly 64 bytes on decode.
                let _: SignatureBytes = signed.signature();
                if let Some(expected) = expected_public_key
                    && signed.signer_public_key() != expected
                {
                    return Err(WriteErrorCode::SignerIdentityMismatch);
                }
                Ok(signed)
            }
            KIND_ERROR => Err(Self::decode_error(&frame.body)?),
            _ => Err(WriteErrorCode::ContractViolation),
        }
    }
}
