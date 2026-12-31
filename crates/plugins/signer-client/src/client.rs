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

use uniclaviger_data::signer::{
    SIGNER_PROTOCOL_VERSION_V2, SignMessageRequest, SignMessageRequestV2, SignedMessage,
    SignedMessageV2, SignerAllocateEventAccountRequest, SignerConnectionConfig,
    SignerEventAccountAllocation, SignerEventAccountRetirement, SignerEventAccountSignature,
    SignerGetIdentityRequestV2, SignerIdentity, SignerKeySlot, SignerProtocolError,
    SignerRequestV2, SignerResponseV2, SignerRetireEventAccountRequest,
    SignerSignEventAccountRequest, SignerSlotIdentity,
};
use uniclaviger_data::write::{SignerPublicKey, WriteErrorCode};

use crate::protocol::{
    ClientFailure, FRAME_VERSION, Frame, KIND_GET_IDENTITY, PrepareRequestInput,
    PrepareRequestOutcome, PrepareRequestTask, SignReply, ValidateReplyExpectation,
    ValidateReplyOutcome, ValidateReplyTask, ValidateReplyV2Expectation, ValidateReplyV2Outcome,
    ValidateReplyV2Task, EncodeRequestV2Outcome, EncodeRequestV2Task, read_frame, write_frame,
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
        read_frame(&mut stream, self.config.max_frame_bytes()).map_err(map_failure)
    }

    /// Request the signer identity; works while the signer is locked.
    pub fn get_identity(&self) -> Result<SignerIdentity, WriteErrorCode> {
        let frame = self.exchange(KIND_GET_IDENTITY, &[])?;
        let outcome = ValidateReplyTask::new().validate_reply(
            frame.version,
            frame.kind,
            &frame.body,
            &ValidateReplyExpectation::Identity,
        );
        match outcome {
            ValidateReplyOutcome::Matched(SignReply::Identity(identity)) => Ok(identity),
            ValidateReplyOutcome::Matched(SignReply::Error(code)) => Err(code),
            ValidateReplyOutcome::Matched(_) => Err(WriteErrorCode::ContractViolation),
            other => Err(other.error_code().unwrap_or(WriteErrorCode::ContractViolation)),
        }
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
        let bound = match PrepareRequestTask::new()
            .prepare(PrepareRequestInput::Validate(request.clone()))
        {
            PrepareRequestOutcome::BoundRequest(bound) => bound,
            PrepareRequestOutcome::Rejected(code) => return Err(code),
        };
        let frame = self.exchange(bound.frame().kind(), bound.frame().body())?;
        let expectation = ValidateReplyExpectation::Signed {
            request: bound.into_request(),
            expected_public_key: expected_public_key.cloned(),
        };
        let outcome = ValidateReplyTask::new().validate_reply(
            frame.version,
            frame.kind,
            &frame.body,
            &expectation,
        );
        match outcome {
            ValidateReplyOutcome::Matched(SignReply::Signed(signed)) => Ok(signed),
            ValidateReplyOutcome::Matched(SignReply::Error(code)) => Err(code),
            ValidateReplyOutcome::Matched(_) => Err(WriteErrorCode::ContractViolation),
            other => Err(other.error_code().unwrap_or(WriteErrorCode::ContractViolation)),
        }
    }

    fn exchange_v2(&self, frame: &Frame) -> Result<Frame, SignerClientError> {
        let mut stream = self.connect().map_err(SignerClientError::Write)?;
        write_frame(
            &mut stream,
            self.config.max_frame_bytes(),
            frame.version(),
            frame.kind(),
            frame.body(),
        )
        .map_err(|failure| SignerClientError::Write(map_failure(failure)))?;
        let _ = stream.flush();
        read_frame(&mut stream, self.config.max_frame_bytes())
            .map_err(|failure| SignerClientError::Write(map_failure(failure)))
    }

    fn validate_reply_v2(
        outcome: ValidateReplyV2Outcome,
    ) -> Result<SignerResponseV2, SignerClientError> {
        match outcome {
            ValidateReplyV2Outcome::Matched(response) => Ok(response),
            ValidateReplyV2Outcome::BadVersion => {
                Err(SignerClientError::Protocol(
                    SignerProtocolError::UnsupportedProtocolVersion,
                ))
            }
            ValidateReplyV2Outcome::BadFrame(code) => Err(SignerClientError::Write(code)),
            ValidateReplyV2Outcome::Rejected(error) => Err(SignerClientError::Protocol(error)),
        }
    }

    fn exchange_v2_operation(
        &self,
        request: &SignerRequestV2,
        expectation: &ValidateReplyV2Expectation,
    ) -> Result<SignerResponseV2, SignerClientError> {
        let frame = match EncodeRequestV2Task::new()
            .encode_request(request, self.config.max_frame_bytes())
        {
            EncodeRequestV2Outcome::Frame(frame) => frame,
            EncodeRequestV2Outcome::Rejected(error) => {
                return Err(SignerClientError::Protocol(error));
            }
            EncodeRequestV2Outcome::BadFrame(_) => {
                let _stream = self.connect().map_err(SignerClientError::Write)?;
                return Err(SignerClientError::Write(WriteErrorCode::ContractViolation));
            }
        };
        let response = self.exchange_v2(&frame)?;
        let outcome = ValidateReplyV2Task::new().validate_reply(
            response.version(),
            response.kind(),
            response.body(),
            expectation,
        );
        Self::validate_reply_v2(outcome)
    }

    /// Query the explicit v2 slot identity and capability. The request names
    /// its slot and capability; a missing slot is never guessed and the reply
    /// must match the requested slot, scheme and capability.
    pub fn get_identity_v2(
        &self,
        request: &SignerGetIdentityRequestV2,
    ) -> Result<SignerSlotIdentity, SignerClientError> {
        let expectation = ValidateReplyV2Expectation::GetIdentity(request.clone());
        let response = self.exchange_v2_operation(
            &SignerRequestV2::GetIdentity(request.clone()),
            &expectation,
        )?;
        match response {
            SignerResponseV2::Identity(identity) => Ok(identity),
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
        let expectation = ValidateReplyV2Expectation::SignMessage(request.clone());
        let response = self.exchange_v2_operation(
            &SignerRequestV2::SignMessage(request.clone()),
            &expectation,
        )?;
        match response {
            SignerResponseV2::Signed(signed) => Ok(signed),
            _ => Err(SignerClientError::Write(WriteErrorCode::ContractViolation)),
        }
    }

    /// Allocate one controlled one-time Solana burn event-account capability.
    /// The reply carries only public key, handle and capability expiry, and is
    /// strictly bound to the requested transfer, burn step and chain.
    pub fn allocate_event_account(
        &self,
        request: &SignerAllocateEventAccountRequest,
    ) -> Result<SignerEventAccountAllocation, SignerClientError> {
        let expectation = ValidateReplyV2Expectation::AllocateEventAccount(request.clone());
        let response = self.exchange_v2_operation(
            &SignerRequestV2::AllocateEventAccount(request.clone()),
            &expectation,
        )?;
        match response {
            SignerResponseV2::EventAccountAllocated(allocation) => Ok(allocation),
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
        let expectation = ValidateReplyV2Expectation::SignEventAccount(request.clone());
        let response = self.exchange_v2_operation(
            &SignerRequestV2::SignEventAccountDigest(request.clone()),
            &expectation,
        )?;
        match response {
            SignerResponseV2::EventAccountSigned(signed) => Ok(signed),
            _ => Err(SignerClientError::Write(WriteErrorCode::ContractViolation)),
        }
    }

    /// Retire one controlled event-account capability after a confirmed source
    /// failure proven not broadcast. Retired handles never sign again.
    pub fn retire_event_account(
        &self,
        request: &SignerRetireEventAccountRequest,
    ) -> Result<SignerEventAccountRetirement, SignerClientError> {
        let expectation = ValidateReplyV2Expectation::RetireEventAccount(request.clone());
        let response = self.exchange_v2_operation(
            &SignerRequestV2::RetireEventAccount(request.clone()),
            &expectation,
        )?;
        match response {
            SignerResponseV2::EventAccountRetired(retired) => Ok(retired),
            _ => Err(SignerClientError::Write(WriteErrorCode::ContractViolation)),
        }
    }
}
