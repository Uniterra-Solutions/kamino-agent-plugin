//! Unix sign-socket client for `GetIdentity` and `SignMessage`.
//!
//! The client only sends the complete unsigned message bytes, their SHA-256
//! digest, `network=mainnet-beta`, request id and public context. It never
//! handles key paths, passphrases or control-socket messages and never links
//! OpenSSL.

use std::fmt;
use std::io::Write;
use std::os::unix::net::UnixStream;
use std::time::Duration;

use sha2::{Digest, Sha256};
use uniclaviger_component_task_contract::contracts::{
    PrepareSignRequestTask as PrepareSignRequestContract, TaskContract, TaskDescriptor,
};
use uniclaviger_data::contracts::ProcessResult;
use uniclaviger_data::shapes::{Network, RequestId, SafeError, SafeErrorCode};
use uniclaviger_data::signer::{
    MAX_SIGNER_V2_MESSAGE_BYTES, SIGNER_PROTOCOL_VERSION, SIGNER_PROTOCOL_VERSION_V2,
    SignMessageRequest, SignMessageRequestV2, SignatureScheme, SignedMessage, SignedMessageV2,
    SignerAllocateEventAccountRequest, SignerConnectionConfig, SignerEventAccountAllocation,
    SignerEventAccountRetirement, SignerEventAccountSignature, SignerGetIdentityRequestV2,
    SignerIdentity, SignerKeySlot, SignerProtocolError, SignerResponseV2,
    SignerRetireEventAccountRequest, SignerSignEventAccountRequest, SignerSlotIdentity,
};
use uniclaviger_data::write::{
    MAX_TRANSACTION_BYTES, MessageDigest, SignatureBytes, SignerPublicKey, UnsignedMessage,
    WriteErrorCode,
};

use crate::protocol::{
    ClientFailure, FRAME_VERSION, FRAME_VERSION_V2, Frame, KIND_ALLOCATE_EVENT_ACCOUNT, KIND_ERROR,
    KIND_GET_IDENTITY, KIND_IDENTITY, KIND_RETIRE_EVENT_ACCOUNT, KIND_SIGN_EVENT_ACCOUNT,
    KIND_SIGN_MESSAGE, KIND_SIGNED, decode_response_v2, encode_allocate_event_account_request,
    encode_get_identity_request_v2, encode_retire_event_account_request,
    encode_sign_event_account_request, encode_sign_request, encode_sign_request_v2, read_frame,
    response_v2_kind, write_frame,
};

/// Default socket read/write timeout when none is supplied.
pub const DEFAULT_IO_TIMEOUT: Duration = Duration::from_secs(10);

fn map_failure(failure: ClientFailure) -> WriteErrorCode {
    match failure {
        ClientFailure::Transport => WriteErrorCode::SignerUnavailable,
        ClientFailure::Protocol => WriteErrorCode::ContractViolation,
    }
}

/// Failure of a v2 sign-socket operation. Protocol refusals keep the fixed
/// structured signer protocol error so version, capability, scheme, chain,
/// slot, identity and lock refusals stay distinguishable; transport and
/// malformed-wire failures reuse the frozen write/signer error codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignerClientError {
    Protocol(SignerProtocolError),
    Write(WriteErrorCode),
}

impl SignerClientError {
    /// Structured signer protocol refusal when the failure came from the v2
    /// protocol layer.
    pub fn protocol(self) -> Option<SignerProtocolError> {
        match self {
            SignerClientError::Protocol(error) => Some(error),
            SignerClientError::Write(_) => None,
        }
    }

    /// Frozen write/signer error code when the failure came from transport or
    /// malformed wire data.
    pub fn write_code(self) -> Option<WriteErrorCode> {
        match self {
            SignerClientError::Protocol(_) => None,
            SignerClientError::Write(code) => Some(code),
        }
    }
}

impl From<SignerProtocolError> for SignerClientError {
    fn from(error: SignerProtocolError) -> Self {
        SignerClientError::Protocol(error)
    }
}

impl From<WriteErrorCode> for SignerClientError {
    fn from(code: WriteErrorCode) -> Self {
        SignerClientError::Write(code)
    }
}

impl fmt::Display for SignerClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SignerClientError::Protocol(error) => error.fmt(f),
            SignerClientError::Write(code) => code.fmt(f),
        }
    }
}

impl std::error::Error for SignerClientError {}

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

    fn exchange_v2(&self, kind: u8, body: &[u8]) -> Result<Frame, SignerClientError> {
        let mut stream = self.connect().map_err(SignerClientError::Write)?;
        write_frame(
            &mut stream,
            self.config.max_frame_bytes(),
            FRAME_VERSION_V2,
            kind,
            body,
        )
        .map_err(|failure| SignerClientError::Write(map_failure(failure)))?;
        let _ = stream.flush();
        let frame = read_frame(&mut stream, self.config.max_frame_bytes())
            .map_err(|failure| SignerClientError::Write(map_failure(failure)))?;
        if frame.version != FRAME_VERSION_V2 {
            // A v1-only signer answers a v2 frame with a v1 frame (or another
            // unsupported version); return an explicit protocol-version error
            // and never retry or downgrade to the v1 wire contract.
            return Err(SignerClientError::Protocol(
                SignerProtocolError::UnsupportedProtocolVersion,
            ));
        }
        Ok(frame)
    }

    fn decode_v2_response(frame: &Frame) -> Result<SignerResponseV2, SignerClientError> {
        let response = decode_response_v2(&frame.body)
            .map_err(|failure| SignerClientError::Write(map_failure(failure)))?;
        if frame.kind != response_v2_kind(&response) {
            return Err(SignerClientError::Write(WriteErrorCode::ContractViolation));
        }
        Ok(response)
    }

    fn validate_get_identity_v2(
        request: &SignerGetIdentityRequestV2,
    ) -> Result<(), SignerProtocolError> {
        if request.protocol_version() != SIGNER_PROTOCOL_VERSION_V2 {
            return Err(SignerProtocolError::UnsupportedProtocolVersion);
        }
        if request.capability().slot() != request.slot() {
            return Err(SignerProtocolError::UnsupportedCapability);
        }
        Ok(())
    }

    fn validate_slot_identity_v2(
        request: &SignerGetIdentityRequestV2,
        identity: &SignerSlotIdentity,
    ) -> Result<(), SignerProtocolError> {
        if identity.slot() != request.slot() {
            return Err(SignerProtocolError::SlotMismatch);
        }
        if identity.scheme() != request.slot().scheme() {
            return Err(SignerProtocolError::SchemeMismatch);
        }
        if identity.capability() != request.capability() {
            return Err(SignerProtocolError::UnsupportedCapability);
        }
        if !identity
            .chains()
            .iter()
            .all(|chain| request.capability().supports_chain(*chain))
        {
            return Err(SignerProtocolError::ChainMismatch);
        }
        Ok(())
    }

    fn validate_request_v2(request: &SignMessageRequestV2) -> Result<(), SignerProtocolError> {
        if request.protocol_version() != SIGNER_PROTOCOL_VERSION_V2 {
            return Err(SignerProtocolError::UnsupportedProtocolVersion);
        }
        if request.request_id().0.is_empty()
            || request.message_bytes().is_empty()
            || request.message_bytes().len() > MAX_SIGNER_V2_MESSAGE_BYTES
            || request.context().is_empty()
            || request.context().len() > 256
        {
            return Err(SignerProtocolError::InvalidRequest);
        }
        let slot = request.slot();
        let scheme = request.scheme();
        if slot.scheme() != scheme || request.expected_public_identity().scheme() != scheme {
            return Err(SignerProtocolError::SchemeMismatch);
        }
        if request.capability().slot() != slot || request.capability().scheme() != scheme {
            return Err(SignerProtocolError::UnsupportedCapability);
        }
        if request.chain().key_slot() != slot
            || request.chain().scheme() != scheme
            || !request.capability().supports_chain(request.chain())
        {
            return Err(SignerProtocolError::ChainMismatch);
        }
        if request.expected_public_identity().slot() != slot {
            return Err(SignerProtocolError::ExpectedIdentityMismatch);
        }
        Ok(())
    }

    /// Query the explicit v2 slot identity and capability. The request names
    /// its slot and capability; a missing slot is never guessed and the reply
    /// must match the requested slot, scheme and capability.
    pub fn get_identity_v2(
        &self,
        request: &SignerGetIdentityRequestV2,
    ) -> Result<SignerSlotIdentity, SignerClientError> {
        Self::validate_get_identity_v2(request).map_err(SignerClientError::Protocol)?;
        let body = encode_get_identity_request_v2(request)
            .map_err(|failure| SignerClientError::Write(map_failure(failure)))?;
        let frame = self.exchange_v2(KIND_GET_IDENTITY, &body)?;
        match Self::decode_v2_response(&frame)? {
            SignerResponseV2::Identity(identity) => {
                Self::validate_slot_identity_v2(request, &identity)
                    .map_err(SignerClientError::Protocol)?;
                Ok(identity)
            }
            SignerResponseV2::Error(error) => Err(SignerClientError::Protocol(error)),
            _ => Err(SignerClientError::Write(WriteErrorCode::ContractViolation)),
        }
    }

    /// Query the v2 public identity and unlock state of one explicit slot
    /// using that slot's own capability.
    pub fn get_slot_identity(
        &self,
        slot: SignerKeySlot,
    ) -> Result<SignerSlotIdentity, SignerClientError> {
        let request =
            SignerGetIdentityRequestV2::new(SIGNER_PROTOCOL_VERSION_V2, slot, slot.capability())
                .map_err(SignerClientError::Protocol)?;
        self.get_identity_v2(&request)
    }

    /// Send one exact-message v2 sign request bound to scheme, chain, slot,
    /// expected public identity, digest and capability. The reply must match
    /// every binding field and the signer's own public identity; a wrong
    /// scheme, chain, slot, identity, digest or locked slot is refused.
    pub fn sign_message_v2(
        &self,
        request: &SignMessageRequestV2,
    ) -> Result<SignedMessageV2, SignerClientError> {
        Self::validate_request_v2(request).map_err(SignerClientError::Protocol)?;
        let body = encode_sign_request_v2(request)
            .map_err(|failure| SignerClientError::Write(map_failure(failure)))?;
        let frame = self.exchange_v2(KIND_SIGN_MESSAGE, &body)?;
        match Self::decode_v2_response(&frame)? {
            SignerResponseV2::Signed(signed) => {
                signed
                    .validate_against_request(request)
                    .map_err(SignerClientError::Protocol)?;
                Ok(signed)
            }
            SignerResponseV2::Error(error) => Err(SignerClientError::Protocol(error)),
            _ => Err(SignerClientError::Write(WriteErrorCode::ContractViolation)),
        }
    }

    fn validate_event_allocation(
        request: &SignerAllocateEventAccountRequest,
        allocation: &SignerEventAccountAllocation,
    ) -> Result<(), SignerProtocolError> {
        if allocation.protocol_version() != SIGNER_PROTOCOL_VERSION_V2
            || allocation.protocol_version() != request.protocol_version()
        {
            return Err(SignerProtocolError::UnsupportedProtocolVersion);
        }
        if allocation.transfer_id() != request.transfer_id()
            || allocation.step() != request.step()
            || allocation.chain() != request.chain()
            || allocation.capability() != request.capability()
        {
            return Err(SignerProtocolError::EventAccountBindingMismatch);
        }
        if allocation
            .event_public_key()
            .bytes()
            .iter()
            .all(|b| *b == 0)
            || allocation.capability_expires_at_ms() == 0
        {
            return Err(SignerProtocolError::InvalidRequest);
        }
        Ok(())
    }

    fn validate_event_sign_request(
        request: &SignerSignEventAccountRequest,
    ) -> Result<(), SignerProtocolError> {
        if request.protocol_version() != SIGNER_PROTOCOL_VERSION_V2 {
            return Err(SignerProtocolError::UnsupportedProtocolVersion);
        }
        let digest = Sha256::digest(request.message_bytes());
        let mut expected = [0u8; 32];
        expected.copy_from_slice(&digest);
        if request.message_digest().bytes() != expected {
            return Err(SignerProtocolError::InvalidRequest);
        }
        Ok(())
    }

    /// Allocate one controlled one-time Solana burn event-account capability.
    /// The reply carries only public key, handle and capability expiry, and is
    /// strictly bound to the requested transfer, burn step and chain.
    pub fn allocate_event_account(
        &self,
        request: &SignerAllocateEventAccountRequest,
    ) -> Result<SignerEventAccountAllocation, SignerClientError> {
        if request.protocol_version() != SIGNER_PROTOCOL_VERSION_V2 {
            return Err(SignerClientError::Protocol(
                SignerProtocolError::UnsupportedProtocolVersion,
            ));
        }
        let body = encode_allocate_event_account_request(request)
            .map_err(|failure| SignerClientError::Write(map_failure(failure)))?;
        let frame = self.exchange_v2(KIND_ALLOCATE_EVENT_ACCOUNT, &body)?;
        match Self::decode_v2_response(&frame)? {
            SignerResponseV2::EventAccountAllocated(allocation) => {
                Self::validate_event_allocation(request, &allocation)
                    .map_err(SignerClientError::Protocol)?;
                Ok(allocation)
            }
            SignerResponseV2::Error(error) => Err(SignerClientError::Protocol(error)),
            _ => Err(SignerClientError::Write(WriteErrorCode::ContractViolation)),
        }
    }

    /// Request one signature over the exact frozen burn transaction bytes from
    /// the one-time event-account capability. Wrong transfer, step, chain,
    /// public key, digest, retired/used handle or locked/unavailable capability
    /// is refused; there is no fallback to the main key slot.
    pub fn sign_event_account_digest(
        &self,
        request: &SignerSignEventAccountRequest,
    ) -> Result<SignerEventAccountSignature, SignerClientError> {
        Self::validate_event_sign_request(request).map_err(SignerClientError::Protocol)?;
        let body = encode_sign_event_account_request(request)
            .map_err(|failure| SignerClientError::Write(map_failure(failure)))?;
        let frame = self.exchange_v2(KIND_SIGN_EVENT_ACCOUNT, &body)?;
        match Self::decode_v2_response(&frame)? {
            SignerResponseV2::EventAccountSigned(signed) => {
                signed
                    .validate_against_request(request)
                    .map_err(SignerClientError::Protocol)?;
                Ok(signed)
            }
            SignerResponseV2::Error(error) => Err(SignerClientError::Protocol(error)),
            _ => Err(SignerClientError::Write(WriteErrorCode::ContractViolation)),
        }
    }

    /// Retire one controlled event-account capability after a confirmed source
    /// failure proven not broadcast. Retired handles never sign again.
    pub fn retire_event_account(
        &self,
        request: &SignerRetireEventAccountRequest,
    ) -> Result<SignerEventAccountRetirement, SignerClientError> {
        if request.protocol_version() != SIGNER_PROTOCOL_VERSION_V2 {
            return Err(SignerClientError::Protocol(
                SignerProtocolError::UnsupportedProtocolVersion,
            ));
        }
        let body = encode_retire_event_account_request(request)
            .map_err(|failure| SignerClientError::Write(map_failure(failure)))?;
        let frame = self.exchange_v2(KIND_RETIRE_EVENT_ACCOUNT, &body)?;
        match Self::decode_v2_response(&frame)? {
            SignerResponseV2::EventAccountRetired(retired) => {
                if retired.protocol_version() != SIGNER_PROTOCOL_VERSION_V2
                    || retired.handle() != request.handle()
                    || retired.transfer_id() != request.transfer_id()
                    || retired.step() != request.step()
                    || retired.chain() != request.chain()
                    || retired.capability() != request.capability()
                    || retired.event_public_key() != request.event_public_key()
                    || !retired.retired()
                {
                    return Err(SignerClientError::Protocol(
                        SignerProtocolError::EventAccountBindingMismatch,
                    ));
                }
                Ok(retired)
            }
            SignerResponseV2::Error(error) => Err(SignerClientError::Protocol(error)),
            _ => Err(SignerClientError::Write(WriteErrorCode::ContractViolation)),
        }
    }
}
