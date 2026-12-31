//! Sign-socket wire framing and the single v1/v2 sign codec operations.
//!
//! Every frame is a 4-byte big-endian payload length followed by a payload
//! containing a 2-byte big-endian protocol version, a 1-byte message kind and
//! the body bytes. The version is negotiated per request/response pair: v1
//! carries the frozen Ed25519/Solana-only `GetIdentity` and `SignMessage`
//! bodies, while v2 carries the versioned `SignerRequestV2`/`SignerResponseV2`
//! JSON envelopes under frame version 2. The sign socket carries only
//! `GetIdentity` and `SignMessage`; no unlock, lock, passphrase or key-path
//! message exists here.
//!
//! The four v1 codec/binding operations and the four v2 codec/binding
//! operations own request preparation/encoding, request decoding, reply
//! encoding and reply validation (including slot/expected identity/capability
//! binding). Every other transition cell is an explicit reject and there are
//! no open states.

use std::io::{Read, Write};

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uniclaviger_data::bridge::{BridgeTransferId, BridgeWriteStep};
use uniclaviger_data::contracts::ProcessResult;
use uniclaviger_data::shapes::{Network, RequestId, SafeError, SafeErrorCode};
use uniclaviger_data::signer::{
    MAX_SIGNER_V2_MESSAGE_BYTES, SIGNER_PROTOCOL_VERSION, SIGNER_PROTOCOL_VERSION_V2,
    SignMessageRequest, SignMessageRequestV2, SignatureScheme, SignedMessage,
    SignerAllocateEventAccountRequest, SignerCapability, SignerChain,
    SignerEventAccountAllocation, SignerEventAccountHandle, SignerEventAccountRetirement,
    SignerGetIdentityRequestV2, SignerIdentity, SignerKeySlot,
    SignerProtocolError, SignerRequestV2, SignerResponseV2, SignerRetireEventAccountRequest,
    SignerSignEventAccountRequest, SignerSlotIdentity, SignerSlotPublicIdentity,
};
use uniclaviger_data::write::{
    MAX_TRANSACTION_BYTES, MessageDigest, SignatureBytes, SignerPublicKey, WriteErrorCode,
};
use uniclaviger_kernel::machine;

/// Frame version of the frozen v1 Ed25519/Solana-only sign wire contract.
pub const SIGN_FRAME_VERSION: u16 = 1;
/// Frame version of the explicit-slot/event-account v2 sign envelope protocol.
pub const SIGN_FRAME_VERSION_V2: u16 = 2;
/// Sign-socket request kind for v1/v2 `GetIdentity`.
pub const SIGN_KIND_GET_IDENTITY: u8 = 1;
/// Sign-socket request kind for v1/v2 `SignMessage`.
pub const SIGN_KIND_SIGN_MESSAGE: u8 = 2;
pub(crate) const FRAME_VERSION: u16 = SIGN_FRAME_VERSION;
pub(crate) const FRAME_VERSION_V2: u16 = SIGN_FRAME_VERSION_V2;
pub(crate) const KIND_GET_IDENTITY: u8 = SIGN_KIND_GET_IDENTITY;
pub(crate) const KIND_SIGN_MESSAGE: u8 = SIGN_KIND_SIGN_MESSAGE;
pub(crate) const KIND_ALLOCATE_EVENT_ACCOUNT: u8 = 3;
pub(crate) const KIND_SIGN_EVENT_ACCOUNT: u8 = 4;
pub(crate) const KIND_RETIRE_EVENT_ACCOUNT: u8 = 5;
pub(crate) const KIND_IDENTITY: u8 = 1;
pub(crate) const KIND_SIGNED: u8 = 2;
pub(crate) const KIND_ERROR: u8 = 3;
pub(crate) const KIND_EVENT_ACCOUNT_ALLOCATED: u8 = 4;
pub(crate) const KIND_EVENT_ACCOUNT_SIGNED: u8 = 5;
pub(crate) const KIND_EVENT_ACCOUNT_RETIRED: u8 = 6;

/// One decoded sign-socket frame header and body. `EncodeReply` answers the
/// encoded v1 reply frame and `PrepareRequest` binds the outgoing v1 request
/// frame; the length-prefixed wire form is produced only by this module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub(crate) version: u16,
    pub(crate) kind: u8,
    pub(crate) body: Vec<u8>,
}

impl Frame {
    fn new(version: u16, kind: u8, body: Vec<u8>) -> Self {
        Self {
            version,
            kind,
            body,
        }
    }

    pub fn version(&self) -> u16 {
        self.version
    }

    pub fn kind(&self) -> u8 {
        self.kind
    }

    pub fn body(&self) -> &[u8] {
        &self.body
    }

    /// Complete length-prefixed wire bytes for this already-bounded frame.
    pub fn to_bytes(&self) -> Vec<u8> {
        let payload_len = 3usize
            .checked_add(self.body.len())
            .and_then(|length| u32::try_from(length).ok())
            .expect("bounded sign frame fits u32");
        let mut out = Vec::with_capacity(4 + payload_len as usize);
        out.extend_from_slice(&payload_len.to_be_bytes());
        out.extend_from_slice(&self.version.to_be_bytes());
        out.push(self.kind);
        out.extend_from_slice(&self.body);
        out
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ClientFailure {
    Transport,
    Protocol,
}

#[derive(Serialize, Deserialize)]
struct WireSignMessageRequest {
    request_id: RequestId,
    message_bytes: String,
    message_digest: MessageDigest,
    network: Network,
    context: String,
}

fn encode_sign_request_wire(request: &SignMessageRequest) -> Result<Vec<u8>, WriteErrorCode> {
    let wire = WireSignMessageRequest {
        request_id: request.request_id().clone(),
        message_bytes: base64::engine::general_purpose::STANDARD.encode(request.message_bytes()),
        message_digest: request.message_digest(),
        network: request.network(),
        context: request.context().to_string(),
    };
    serde_json::to_vec(&wire).map_err(|_| WriteErrorCode::ContractViolation)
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

/// Validate the complete v1 request binding: mainnet-only network, non-empty
/// request id/message/context within the frozen limits and the exact SHA-256
/// message digest.
fn validate_v1_request(request: &SignMessageRequest) -> Result<(), WriteErrorCode> {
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

fn build_v1_request(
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

machine! {
    /// PrepareRequest operation: bind exactly one v1 request from the final
    /// unsigned message bytes, request id and public context, or validate and
    /// re-encode an already constructed request. It answers BoundRequest or a
    /// fixed rejection code. Every other cell is an explicit reject returning
    /// `None`.
    pub prepare_request_flow {
        initial: Requested;
        states { Requested, Binding }
        terminal { BoundRequest, Rejected }
        events { Start, Bound, Rejected }
        open {}
        transitions {
            Requested { Start => Binding }
            Binding {
                Bound => BoundRequest,
                Rejected => Rejected,
            }
        }
        reject {
            Requested { Bound, Rejected }
            Binding { Start }
        }
    }
}

/// Input to the single PrepareRequest operation. `Message` computes the digest
/// and binds a fresh mainnet-beta request; `Validate` rechecks the complete
/// binding of a request built elsewhere without contacting the signer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrepareRequestInput {
    Message {
        request_id: RequestId,
        message_bytes: Vec<u8>,
        context: String,
    },
    Validate(SignMessageRequest),
}

/// The bound v1 request together with its exact encoded request frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoundRequest {
    request: SignMessageRequest,
    frame: Frame,
}

impl BoundRequest {
    pub fn request(&self) -> &SignMessageRequest {
        &self.request
    }

    pub fn frame(&self) -> &Frame {
        &self.frame
    }

    pub fn into_request(self) -> SignMessageRequest {
        self.request
    }
}

/// Typed answer of the single PrepareRequest operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrepareRequestOutcome {
    BoundRequest(BoundRequest),
    Rejected(WriteErrorCode),
}

impl PrepareRequestOutcome {
    pub fn terminal_state(&self) -> prepare_request_flow::State {
        match self {
            Self::BoundRequest(_) => prepare_request_flow::State::BoundRequest,
            Self::Rejected(_) => prepare_request_flow::State::Rejected,
        }
    }

    pub fn into_process_result(self) -> ProcessResult<SignMessageRequest> {
        match self {
            Self::BoundRequest(bound) => ProcessResult::Completed(bound.into_request()),
            Self::Rejected(code) => ProcessResult::Refused(prepare_sign_request_error(code)),
        }
    }
}

/// The single v1 request preparation/binding operation entry.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PrepareRequestTask;

impl PrepareRequestTask {
    pub fn new() -> Self {
        Self
    }

    pub fn prepare(&self, input: PrepareRequestInput) -> PrepareRequestOutcome {
        use prepare_request_flow::{Event, State};
        let outcome = match input {
            PrepareRequestInput::Message {
                request_id,
                message_bytes,
                context,
            } => match build_v1_request(request_id, &message_bytes, &context)
                .and_then(|request| {
                    let body = encode_sign_request_wire(&request)?;
                    Ok(BoundRequest {
                        request,
                        frame: Frame::new(FRAME_VERSION, KIND_SIGN_MESSAGE, body),
                    })
                }) {
                Ok(bound) => PrepareRequestOutcome::BoundRequest(bound),
                Err(code) => PrepareRequestOutcome::Rejected(code),
            },
            PrepareRequestInput::Validate(request) => match validate_v1_request(&request)
                .and_then(|()| encode_sign_request_wire(&request))
            {
                Ok(body) => PrepareRequestOutcome::BoundRequest(BoundRequest {
                    request,
                    frame: Frame::new(FRAME_VERSION, KIND_SIGN_MESSAGE, body),
                }),
                Err(code) => PrepareRequestOutcome::Rejected(code),
            },
        };
        let terminal = outcome.terminal_state();
        let binding = State::Requested
            .step(Event::Start)
            .expect("declared prepare request start cell");
        let reached = match terminal {
            State::BoundRequest => binding.step(Event::Bound),
            State::Rejected => binding.step(Event::Rejected),
            _ => unreachable!("prepare request must reach a terminal state"),
        }
        .expect("declared prepare request terminal cell");
        debug_assert_eq!(reached, terminal);
        outcome
    }
}

machine! {
    /// DecodeRequest operation: validate the v1 frame version/kind, decode the
    /// exact sign request wire body and recheck its request binding. It answers
    /// Request or BadVersion/BadFrame/BindingMismatch. Every other cell is an
    /// explicit reject returning `None`.
    pub decode_request_flow {
        initial: Requested;
        states { Requested, Decoding, Binding }
        terminal { Request, BadVersion, BadFrame, BindingMismatch }
        events {
            Start, Decoded, BadVersion, BadFrame, Bound, BindingMismatch
        }
        open {}
        transitions {
            Requested { Start => Decoding }
            Decoding {
                Decoded => Binding,
                BadVersion => BadVersion,
                BadFrame => BadFrame,
            }
            Binding {
                Bound => Request,
                BindingMismatch => BindingMismatch,
            }
        }
        reject {
            Requested { Decoded, BadVersion, BadFrame, Bound, BindingMismatch }
            Decoding { Start, Bound, BindingMismatch }
            Binding { Start, Decoded, BadVersion, BadFrame }
        }
    }
}

/// Typed answer of the single DecodeRequest operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodeRequestOutcome {
    Request(SignMessageRequest),
    BadVersion,
    BadFrame(WriteErrorCode),
    BindingMismatch(WriteErrorCode),
}

impl DecodeRequestOutcome {
    pub fn terminal_state(&self) -> decode_request_flow::State {
        match self {
            Self::Request(_) => decode_request_flow::State::Request,
            Self::BadVersion => decode_request_flow::State::BadVersion,
            Self::BadFrame(_) => decode_request_flow::State::BadFrame,
            Self::BindingMismatch(_) => decode_request_flow::State::BindingMismatch,
        }
    }

    pub fn error_code(&self) -> Option<WriteErrorCode> {
        match self {
            Self::BadVersion => Some(WriteErrorCode::ContractViolation),
            Self::BadFrame(code) | Self::BindingMismatch(code) => Some(*code),
            Self::Request(_) => None,
        }
    }
}

/// The single v1 request frame decoding/binding operation entry.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DecodeRequestTask;

impl DecodeRequestTask {
    pub fn new() -> Self {
        Self
    }

    pub fn decode_request(&self, version: u16, kind: u8, body: &[u8]) -> DecodeRequestOutcome {
        use decode_request_flow::{Event, State};
        let outcome = if version != FRAME_VERSION {
            DecodeRequestOutcome::BadVersion
        } else if kind != KIND_SIGN_MESSAGE {
            DecodeRequestOutcome::BadFrame(WriteErrorCode::ContractViolation)
        } else {
            match serde_json::from_slice::<WireSignMessageRequest>(body) {
                Err(_) => DecodeRequestOutcome::BadFrame(WriteErrorCode::ContractViolation),
                Ok(wire) => match base64::engine::general_purpose::STANDARD
                    .decode(wire.message_bytes.as_bytes())
                {
                    Err(_) => DecodeRequestOutcome::BadFrame(WriteErrorCode::ContractViolation),
                    Ok(bytes) => {
                        match SignMessageRequest::new(
                            wire.request_id,
                            bytes,
                            wire.message_digest,
                            wire.network,
                            wire.context,
                        ) {
                            Err(error) if error.code == SafeErrorCode::UnsupportedSource => {
                                DecodeRequestOutcome::BindingMismatch(
                                    WriteErrorCode::UnsupportedNetwork,
                                )
                            }
                            Err(_) => {
                                DecodeRequestOutcome::BadFrame(WriteErrorCode::ContractViolation)
                            }
                            Ok(request) => match validate_v1_request(&request) {
                                Ok(()) => DecodeRequestOutcome::Request(request),
                                Err(code) => DecodeRequestOutcome::BindingMismatch(code),
                            },
                        }
                    }
                },
            }
        };
        let terminal = outcome.terminal_state();
        let decoding = State::Requested
            .step(Event::Start)
            .expect("declared decode request start cell");
        let reached = match terminal {
            State::BadVersion => decoding.step(Event::BadVersion),
            State::BadFrame => decoding.step(Event::BadFrame),
            State::BindingMismatch => decoding
                .step(Event::Decoded)
                .and_then(|state| state.step(Event::BindingMismatch)),
            State::Request => decoding
                .step(Event::Decoded)
                .and_then(|state| state.step(Event::Bound)),
            _ => unreachable!("decode request must reach a terminal state"),
        }
        .expect("declared decode request terminal cell");
        debug_assert_eq!(reached, terminal);
        outcome
    }
}

machine! {
    /// EncodeReply operation: encode one v1 identity, signed or error reply
    /// into its exact frame under the caller's frame bound. It answers Frame or
    /// BadFrame. Every other cell is an explicit reject returning `None`.
    pub encode_reply_flow {
        initial: Requested;
        states { Requested, Encoding }
        terminal { Frame, BadFrame }
        events { Start, Encoded, BadFrame }
        open {}
        transitions {
            Requested { Start => Encoding }
            Encoding {
                Encoded => Frame,
                BadFrame => BadFrame,
            }
        }
        reject {
            Requested { Encoded, BadFrame }
            Encoding { Start }
        }
    }
}

/// One v1 sign-socket reply payload before frame encoding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignReply {
    Identity(SignerIdentity),
    Signed(SignedMessage),
    Error(WriteErrorCode),
}

/// Typed answer of the single EncodeReply operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EncodeReplyOutcome {
    Frame(Frame),
    BadFrame(WriteErrorCode),
}

impl EncodeReplyOutcome {
    pub fn terminal_state(&self) -> encode_reply_flow::State {
        match self {
            Self::Frame(_) => encode_reply_flow::State::Frame,
            Self::BadFrame(_) => encode_reply_flow::State::BadFrame,
        }
    }

    pub fn error_code(&self) -> Option<WriteErrorCode> {
        match self {
            Self::Frame(_) => None,
            Self::BadFrame(code) => Some(*code),
        }
    }
}

/// The single v1 reply frame encoding operation entry.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EncodeReplyTask;

impl EncodeReplyTask {
    pub fn new() -> Self {
        Self
    }

    pub fn encode_reply(&self, reply: &SignReply, max_frame_bytes: u32) -> EncodeReplyOutcome {
        use encode_reply_flow::{Event, State};
        let (kind, body) = match reply {
            SignReply::Identity(identity) => (KIND_IDENTITY, serde_json::to_vec(identity)),
            SignReply::Signed(signed) => (KIND_SIGNED, serde_json::to_vec(signed)),
            SignReply::Error(error) => (KIND_ERROR, serde_json::to_vec(error)),
        };
        let outcome = match body {
            Err(_) => EncodeReplyOutcome::BadFrame(WriteErrorCode::ContractViolation),
            Ok(body) => {
                let payload_len = 3usize.checked_add(body.len());
                let exceeds = payload_len.is_none_or(|length| {
                    length > max_frame_bytes as usize || length > u32::MAX as usize
                });
                if exceeds {
                    EncodeReplyOutcome::BadFrame(WriteErrorCode::ContractViolation)
                } else {
                    EncodeReplyOutcome::Frame(Frame::new(FRAME_VERSION, kind, body))
                }
            }
        };
        let terminal = outcome.terminal_state();
        let encoding = State::Requested
            .step(Event::Start)
            .expect("declared encode reply start cell");
        let reached = match terminal {
            State::Frame => encoding.step(Event::Encoded),
            State::BadFrame => encoding.step(Event::BadFrame),
            _ => unreachable!("encode reply must reach a terminal state"),
        }
        .expect("declared encode reply terminal cell");
        debug_assert_eq!(reached, terminal);
        outcome
    }
}

machine! {
    /// ValidateReply operation: validate the v1 reply frame version/kind,
    /// decode the identity, signed or error reply and bind it to the caller's
    /// expected identity/request/public key. It answers Matched or
    /// BadVersion/BadFrame/BindingMismatch. Every other cell is an explicit
    /// reject returning `None`.
    pub validate_reply_flow {
        initial: Requested;
        states { Requested, Decoding, Validating }
        terminal { Matched, BadVersion, BadFrame, BindingMismatch }
        events {
            Start, Decoded, BadVersion, BadFrame, Matched, BindingMismatch
        }
        open {}
        transitions {
            Requested { Start => Decoding }
            Decoding {
                Decoded => Validating,
                BadVersion => BadVersion,
                BadFrame => BadFrame,
            }
            Validating {
                Matched => Matched,
                BindingMismatch => BindingMismatch,
            }
        }
        reject {
            Requested { Decoded, BadVersion, BadFrame, Matched, BindingMismatch }
            Decoding { Start, Matched, BindingMismatch }
            Validating { Start, Decoded, BadVersion, BadFrame }
        }
    }
}

/// What the caller expects to receive on the v1 sign socket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValidateReplyExpectation {
    Identity,
    Signed {
        request: SignMessageRequest,
        expected_public_key: Option<SignerPublicKey>,
    },
}

/// Typed answer of the single ValidateReply operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValidateReplyOutcome {
    Matched(SignReply),
    BadVersion,
    BadFrame(WriteErrorCode),
    BindingMismatch(WriteErrorCode),
}

impl ValidateReplyOutcome {
    pub fn terminal_state(&self) -> validate_reply_flow::State {
        match self {
            Self::Matched(_) => validate_reply_flow::State::Matched,
            Self::BadVersion => validate_reply_flow::State::BadVersion,
            Self::BadFrame(_) => validate_reply_flow::State::BadFrame,
            Self::BindingMismatch(_) => validate_reply_flow::State::BindingMismatch,
        }
    }

    pub fn error_code(&self) -> Option<WriteErrorCode> {
        match self {
            Self::BadVersion => Some(WriteErrorCode::ContractViolation),
            Self::BadFrame(code) | Self::BindingMismatch(code) => Some(*code),
            Self::Matched(_) => None,
        }
    }
}

/// The single v1 reply decoding/binding operation entry.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ValidateReplyTask;

impl ValidateReplyTask {
    pub fn new() -> Self {
        Self
    }

    pub fn validate_reply(
        &self,
        version: u16,
        kind: u8,
        body: &[u8],
        expectation: &ValidateReplyExpectation,
    ) -> ValidateReplyOutcome {
        use validate_reply_flow::{Event, State};
        let outcome = if version != FRAME_VERSION {
            ValidateReplyOutcome::BadVersion
        } else if kind == KIND_ERROR {
            match serde_json::from_slice::<WriteErrorCode>(body) {
                Ok(code) => ValidateReplyOutcome::Matched(SignReply::Error(code)),
                Err(_) => ValidateReplyOutcome::BadFrame(WriteErrorCode::ContractViolation),
            }
        } else {
            match expectation {
                ValidateReplyExpectation::Identity => {
                    if kind != KIND_IDENTITY {
                        ValidateReplyOutcome::BadFrame(WriteErrorCode::ContractViolation)
                    } else {
                        match serde_json::from_slice::<SignerIdentity>(body) {
                            Err(_) => {
                                ValidateReplyOutcome::BadFrame(WriteErrorCode::ContractViolation)
                            }
                            Ok(identity) => {
                                if identity.protocol_version() != SIGNER_PROTOCOL_VERSION
                                    || identity.scheme() != SignatureScheme::Ed25519
                                    || !identity.network_supported().contains(&Network::MainnetBeta)
                                {
                                    ValidateReplyOutcome::BindingMismatch(
                                        WriteErrorCode::ContractViolation,
                                    )
                                } else {
                                    ValidateReplyOutcome::Matched(SignReply::Identity(identity))
                                }
                            }
                        }
                    }
                }
                ValidateReplyExpectation::Signed {
                    request,
                    expected_public_key,
                } => {
                    if kind != KIND_SIGNED {
                        ValidateReplyOutcome::BadFrame(WriteErrorCode::ContractViolation)
                    } else {
                        match serde_json::from_slice::<SignedMessage>(body) {
                            Err(_) => {
                                ValidateReplyOutcome::BadFrame(WriteErrorCode::ContractViolation)
                            }
                            Ok(signed) => {
                                if signed.request_id() != request.request_id() {
                                    return ValidateReplyOutcome::BindingMismatch(
                                        WriteErrorCode::ContractViolation,
                                    );
                                }
                                let _: SignatureBytes = signed.signature();
                                if let Some(expected) = expected_public_key
                                    && signed.signer_public_key() != expected
                                {
                                    return ValidateReplyOutcome::BindingMismatch(
                                        WriteErrorCode::SignerIdentityMismatch,
                                    );
                                }
                                ValidateReplyOutcome::Matched(SignReply::Signed(signed))
                            }
                        }
                    }
                }
            }
        };
        let terminal = outcome.terminal_state();
        let decoding = State::Requested
            .step(Event::Start)
            .expect("declared validate reply start cell");
        let reached = match terminal {
            State::BadVersion => decoding.step(Event::BadVersion),
            State::BadFrame => decoding.step(Event::BadFrame),
            State::BindingMismatch => decoding
                .step(Event::Decoded)
                .and_then(|validating| validating.step(Event::BindingMismatch)),
            State::Matched => decoding
                .step(Event::Decoded)
                .and_then(|validating| validating.step(Event::Matched)),
            _ => unreachable!("validate reply must reach a terminal state"),
        }
        .expect("declared validate reply terminal cell");
        debug_assert_eq!(reached, terminal);
        outcome
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum SignerRequestV2Wire {
    GetIdentity(SignerGetIdentityRequestV2Wire),
    SignMessage(SignMessageRequestV2Wire),
    AllocateEventAccount(SignerAllocateEventAccountRequestWire),
    SignEventAccountDigest(SignerSignEventAccountRequestWire),
    RetireEventAccount(SignerRetireEventAccountRequestWire),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SignerGetIdentityRequestV2Wire {
    protocol_version: u16,
    slot: SignerKeySlot,
    capability: SignerCapability,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SignMessageRequestV2Wire {
    protocol_version: u16,
    request_id: RequestId,
    message_bytes: Vec<u8>,
    message_digest: MessageDigest,
    chain: SignerChain,
    slot: SignerKeySlot,
    scheme: SignatureScheme,
    capability: SignerCapability,
    expected_public_identity: SignerSlotPublicIdentity,
    context: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SignerAllocateEventAccountRequestWire {
    protocol_version: u16,
    transfer_id: BridgeTransferId,
    step: BridgeWriteStep,
    chain: SignerChain,
    capability: uniclaviger_data::signer::SignerEventAccountCapability,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SignerSignEventAccountRequestWire {
    protocol_version: u16,
    request_id: RequestId,
    handle: SignerEventAccountHandle,
    transfer_id: BridgeTransferId,
    step: BridgeWriteStep,
    chain: SignerChain,
    capability: uniclaviger_data::signer::SignerEventAccountCapability,
    event_public_key: SignerPublicKey,
    message_bytes: Vec<u8>,
    message_digest: MessageDigest,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SignerRetireEventAccountRequestWire {
    protocol_version: u16,
    handle: SignerEventAccountHandle,
    transfer_id: BridgeTransferId,
    step: BridgeWriteStep,
    chain: SignerChain,
    capability: uniclaviger_data::signer::SignerEventAccountCapability,
    event_public_key: SignerPublicKey,
}

fn request_v2_kind(request: &SignerRequestV2) -> u8 {
    match request {
        SignerRequestV2::GetIdentity(_) => KIND_GET_IDENTITY,
        SignerRequestV2::SignMessage(_) => KIND_SIGN_MESSAGE,
        SignerRequestV2::AllocateEventAccount(_) => KIND_ALLOCATE_EVENT_ACCOUNT,
        SignerRequestV2::SignEventAccountDigest(_) => KIND_SIGN_EVENT_ACCOUNT,
        SignerRequestV2::RetireEventAccount(_) => KIND_RETIRE_EVENT_ACCOUNT,
    }
}

fn response_v2_kind(response: &SignerResponseV2) -> u8 {
    match response {
        SignerResponseV2::Identity(_) => KIND_IDENTITY,
        SignerResponseV2::Signed(_) => KIND_SIGNED,
        SignerResponseV2::Error(_) => KIND_ERROR,
        SignerResponseV2::EventAccountAllocated(_) => KIND_EVENT_ACCOUNT_ALLOCATED,
        SignerResponseV2::EventAccountSigned(_) => KIND_EVENT_ACCOUNT_SIGNED,
        SignerResponseV2::EventAccountRetired(_) => KIND_EVENT_ACCOUNT_RETIRED,
    }
}

fn decode_response_v2(body: &[u8]) -> Result<SignerResponseV2, ClientFailure> {
    serde_json::from_slice(body).map_err(|_| ClientFailure::Protocol)
}

/// Validate the complete v2 request binding (protocol version, lengths, slot,
/// scheme, chain, capability and expected public identity) in one owner place.
fn validate_request_v2(request: &SignerRequestV2) -> Result<(), SignerProtocolError> {
    match request {
        SignerRequestV2::GetIdentity(request) => {
            if request.protocol_version() != SIGNER_PROTOCOL_VERSION_V2 {
                return Err(SignerProtocolError::UnsupportedProtocolVersion);
            }
            if request.capability().slot() != request.slot() {
                return Err(SignerProtocolError::UnsupportedCapability);
            }
            Ok(())
        }
        SignerRequestV2::SignMessage(request) => {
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
        SignerRequestV2::AllocateEventAccount(request) => {
            if request.protocol_version() != SIGNER_PROTOCOL_VERSION_V2 {
                return Err(SignerProtocolError::UnsupportedProtocolVersion);
            }
            Ok(())
        }
        SignerRequestV2::SignEventAccountDigest(request) => {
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
        SignerRequestV2::RetireEventAccount(request) => {
            if request.protocol_version() != SIGNER_PROTOCOL_VERSION_V2 {
                return Err(SignerProtocolError::UnsupportedProtocolVersion);
            }
            Ok(())
        }
    }
}

fn decode_request_v2_wire(
    kind: u8,
    wire: SignerRequestV2Wire,
) -> Result<SignerRequestV2, SignerProtocolError> {
    match (kind, wire) {
        (KIND_GET_IDENTITY, SignerRequestV2Wire::GetIdentity(wire)) => {
            SignerGetIdentityRequestV2::new(wire.protocol_version, wire.slot, wire.capability)
                .map(SignerRequestV2::GetIdentity)
        }
        (KIND_SIGN_MESSAGE, SignerRequestV2Wire::SignMessage(wire)) => {
            SignMessageRequestV2::new(
                wire.protocol_version,
                wire.request_id,
                wire.message_bytes,
                wire.message_digest,
                wire.chain,
                wire.slot,
                wire.scheme,
                wire.capability,
                wire.expected_public_identity,
                wire.context,
            )
            .map(SignerRequestV2::SignMessage)
        }
        (KIND_ALLOCATE_EVENT_ACCOUNT, SignerRequestV2Wire::AllocateEventAccount(wire)) => {
            SignerAllocateEventAccountRequest::new(
                wire.protocol_version,
                wire.transfer_id,
                wire.step,
                wire.chain,
                wire.capability,
            )
            .map(SignerRequestV2::AllocateEventAccount)
        }
        (KIND_SIGN_EVENT_ACCOUNT, SignerRequestV2Wire::SignEventAccountDigest(wire)) => {
            SignerSignEventAccountRequest::new(
                wire.protocol_version,
                wire.request_id,
                wire.handle,
                wire.transfer_id,
                wire.step,
                wire.chain,
                wire.capability,
                wire.event_public_key,
                wire.message_bytes,
                wire.message_digest,
            )
            .map(SignerRequestV2::SignEventAccountDigest)
        }
        (KIND_RETIRE_EVENT_ACCOUNT, SignerRequestV2Wire::RetireEventAccount(wire)) => {
            SignerRetireEventAccountRequest::new(
                wire.protocol_version,
                wire.handle,
                wire.transfer_id,
                wire.step,
                wire.chain,
                wire.capability,
                wire.event_public_key,
            )
            .map(SignerRequestV2::RetireEventAccount)
        }
        _ => Err(SignerProtocolError::InvalidRequest),
    }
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
        .all(|byte| *byte == 0)
        || allocation.capability_expires_at_ms() == 0
    {
        return Err(SignerProtocolError::InvalidRequest);
    }
    Ok(())
}

fn validate_event_retirement(
    request: &SignerRetireEventAccountRequest,
    retired: &SignerEventAccountRetirement,
) -> Result<(), SignerProtocolError> {
    if retired.protocol_version() != SIGNER_PROTOCOL_VERSION_V2
        || retired.handle() != request.handle()
        || retired.transfer_id() != request.transfer_id()
        || retired.step() != request.step()
        || retired.chain() != request.chain()
        || retired.capability() != request.capability()
        || retired.event_public_key() != request.event_public_key()
        || !retired.retired()
    {
        return Err(SignerProtocolError::EventAccountBindingMismatch);
    }
    Ok(())
}

machine! {
    /// EncodeRequestV2 operation: validate one v2 sign request's protocol
    /// version and slot/expected-identity/capability binding, then encode its
    /// exact version-2 frame under the caller's frame bound. It answers Frame,
    /// BadFrame or Rejected. Every other cell is an explicit reject returning
    /// `None`.
    pub encode_request_v2_flow {
        initial: Requested;
        states { Requested, Binding }
        terminal { Frame, BadFrame, Rejected }
        events { Start, Encoded, BadFrame, Rejected }
        open {}
        transitions {
            Requested { Start => Binding }
            Binding {
                Encoded => Frame,
                BadFrame => BadFrame,
                Rejected => Rejected,
            }
        }
        reject {
            Requested { Encoded, BadFrame, Rejected }
            Binding { Start }
        }
    }
}

/// Typed answer of the single v2 request encoding operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EncodeRequestV2Outcome {
    Frame(Frame),
    BadFrame(WriteErrorCode),
    Rejected(SignerProtocolError),
}

impl EncodeRequestV2Outcome {
    pub fn terminal_state(&self) -> encode_request_v2_flow::State {
        match self {
            Self::Frame(_) => encode_request_v2_flow::State::Frame,
            Self::BadFrame(_) => encode_request_v2_flow::State::BadFrame,
            Self::Rejected(_) => encode_request_v2_flow::State::Rejected,
        }
    }
}

/// The single v2 request binding and frame encoding operation entry.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EncodeRequestV2Task;

impl EncodeRequestV2Task {
    pub fn new() -> Self {
        Self
    }

    pub fn encode_request(
        &self,
        request: &SignerRequestV2,
        max_frame_bytes: u32,
    ) -> EncodeRequestV2Outcome {
        use encode_request_v2_flow::{Event, State};
        let outcome = match validate_request_v2(request) {
            Err(error) => EncodeRequestV2Outcome::Rejected(error),
            Ok(()) => match serde_json::to_vec(request) {
                Err(_) => EncodeRequestV2Outcome::BadFrame(WriteErrorCode::ContractViolation),
                Ok(body) => {
                    let payload_len = 3usize.checked_add(body.len());
                    let exceeds = payload_len.is_none_or(|length| {
                        length > max_frame_bytes as usize || length > u32::MAX as usize
                    });
                    if exceeds {
                        EncodeRequestV2Outcome::BadFrame(WriteErrorCode::ContractViolation)
                    } else {
                        EncodeRequestV2Outcome::Frame(Frame::new(
                            FRAME_VERSION_V2,
                            request_v2_kind(request),
                            body,
                        ))
                    }
                }
            },
        };
        let terminal = outcome.terminal_state();
        let binding = State::Requested
            .step(Event::Start)
            .expect("declared encode v2 request start cell");
        let reached = match terminal {
            State::Frame => binding.step(Event::Encoded),
            State::BadFrame => binding.step(Event::BadFrame),
            State::Rejected => binding.step(Event::Rejected),
            _ => unreachable!("encode v2 request must reach a terminal state"),
        }
        .expect("declared encode v2 request terminal cell");
        debug_assert_eq!(reached, terminal);
        outcome
    }
}

machine! {
    /// DecodeRequestV2 operation: validate and decode one v2 sign request
    /// frame kind/body and reconstruct the typed request (reporting protocol,
    /// scheme, chain, slot, expected identity and capability binding errors
    /// without losing their fixed codes). Every other cell is an explicit
    /// reject returning `None`.
    pub decode_request_v2_flow {
        initial: Requested;
        states { Requested, Decoding, Binding }
        terminal { Request, BadVersion, Rejected }
        events { Start, Decoded, BadVersion, Rejected, Bound }
        open {}
        transitions {
            Requested { Start => Decoding }
            Decoding {
                Decoded => Binding,
                BadVersion => BadVersion,
                Rejected => Rejected,
            }
            Binding {
                Bound => Request,
                Rejected => Rejected,
            }
        }
        reject {
            Requested { Decoded, BadVersion, Rejected, Bound }
            Decoding { Start, Bound }
            Binding { Start, Decoded, BadVersion }
        }
    }
}

/// Typed answer of the single v2 request decoding operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodeRequestV2Outcome {
    Request(SignerRequestV2),
    BadVersion,
    Rejected(SignerProtocolError),
}

impl DecodeRequestV2Outcome {
    pub fn terminal_state(&self) -> decode_request_v2_flow::State {
        match self {
            Self::Request(_) => decode_request_v2_flow::State::Request,
            Self::BadVersion => decode_request_v2_flow::State::BadVersion,
            Self::Rejected(_) => decode_request_v2_flow::State::Rejected,
        }
    }
}

/// The single v2 request frame decoding/binding operation entry.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DecodeRequestV2Task;

impl DecodeRequestV2Task {
    pub fn new() -> Self {
        Self
    }

    pub fn decode_request(
        &self,
        version: u16,
        kind: u8,
        body: &[u8],
    ) -> DecodeRequestV2Outcome {
        use decode_request_v2_flow::{Event, State};
        let (outcome, parsed) = if version != FRAME_VERSION_V2 {
            (DecodeRequestV2Outcome::BadVersion, false)
        } else {
            match serde_json::from_slice::<SignerRequestV2Wire>(body) {
                Err(_) => (
                    DecodeRequestV2Outcome::Rejected(SignerProtocolError::InvalidRequest),
                    false,
                ),
                Ok(wire) => match decode_request_v2_wire(kind, wire) {
                    Ok(request) => (DecodeRequestV2Outcome::Request(request), true),
                    Err(error) => (DecodeRequestV2Outcome::Rejected(error), true),
                },
            }
        };
        let terminal = outcome.terminal_state();
        let decoding = State::Requested
            .step(Event::Start)
            .expect("declared decode v2 request start cell");
        let reached = match terminal {
            State::BadVersion => decoding.step(Event::BadVersion),
            State::Rejected if !parsed => decoding.step(Event::Rejected),
            State::Rejected => decoding
                .step(Event::Decoded)
                .and_then(|binding| binding.step(Event::Rejected)),
            State::Request => decoding
                .step(Event::Decoded)
                .and_then(|binding| binding.step(Event::Bound)),
            _ => unreachable!("decode v2 request must reach a terminal state"),
        }
        .expect("declared decode v2 request terminal cell");
        debug_assert_eq!(reached, terminal);
        outcome
    }
}

machine! {
    /// EncodeReplyV2 operation: encode one v2 identity, signed, event-account
    /// or error reply into its exact version-2 frame under the caller's frame
    /// bound. It answers Frame or BadFrame. Every other cell is an explicit
    /// reject returning `None`.
    pub encode_reply_v2_flow {
        initial: Requested;
        states { Requested, Encoding }
        terminal { Frame, BadFrame }
        events { Start, Encoded, BadFrame }
        open {}
        transitions {
            Requested { Start => Encoding }
            Encoding {
                Encoded => Frame,
                BadFrame => BadFrame,
            }
        }
        reject {
            Requested { Encoded, BadFrame }
            Encoding { Start }
        }
    }
}

/// Typed answer of the single v2 reply frame encoding operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EncodeReplyV2Outcome {
    Frame(Frame),
    BadFrame(WriteErrorCode),
}

impl EncodeReplyV2Outcome {
    pub fn terminal_state(&self) -> encode_reply_v2_flow::State {
        match self {
            Self::Frame(_) => encode_reply_v2_flow::State::Frame,
            Self::BadFrame(_) => encode_reply_v2_flow::State::BadFrame,
        }
    }
}

/// The single v2 reply frame encoding operation entry.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EncodeReplyV2Task;

impl EncodeReplyV2Task {
    pub fn new() -> Self {
        Self
    }

    pub fn encode_reply(
        &self,
        response: &SignerResponseV2,
        max_frame_bytes: u32,
    ) -> EncodeReplyV2Outcome {
        use encode_reply_v2_flow::{Event, State};
        let outcome = match serde_json::to_vec(response) {
            Err(_) => EncodeReplyV2Outcome::BadFrame(WriteErrorCode::ContractViolation),
            Ok(body) => {
                let payload_len = 3usize.checked_add(body.len());
                let exceeds = payload_len.is_none_or(|length| {
                    length > max_frame_bytes as usize || length > u32::MAX as usize
                });
                if exceeds {
                    EncodeReplyV2Outcome::BadFrame(WriteErrorCode::ContractViolation)
                } else {
                    EncodeReplyV2Outcome::Frame(Frame::new(
                        FRAME_VERSION_V2,
                        response_v2_kind(response),
                        body,
                    ))
                }
            }
        };
        let terminal = outcome.terminal_state();
        let encoding = State::Requested
            .step(Event::Start)
            .expect("declared encode v2 reply start cell");
        let reached = match terminal {
            State::Frame => encoding.step(Event::Encoded),
            State::BadFrame => encoding.step(Event::BadFrame),
            _ => unreachable!("encode v2 reply must reach a terminal state"),
        }
        .expect("declared encode v2 reply terminal cell");
        debug_assert_eq!(reached, terminal);
        outcome
    }
}

machine! {
    /// ValidateReplyV2 operation: validate the v2 reply frame version/kind,
    /// decode the identity, signed, event-account or error reply and bind it
    /// to the originating request's slot, expected public identity, capability,
    /// chain, digest and event-account fields. Every other cell is an explicit
    /// reject returning `None`.
    pub validate_reply_v2_flow {
        initial: Requested;
        states { Requested, Decoding, Validating }
        terminal { Matched, BadVersion, BadFrame, Rejected }
        events { Start, Decoded, BadVersion, BadFrame, Matched, Rejected }
        open {}
        transitions {
            Requested { Start => Decoding }
            Decoding {
                Decoded => Validating,
                BadVersion => BadVersion,
                BadFrame => BadFrame,
            }
            Validating {
                Matched => Matched,
                BadFrame => BadFrame,
                Rejected => Rejected,
            }
        }
        reject {
            Requested { Decoded, BadVersion, BadFrame, Matched, Rejected }
            Decoding { Start, Matched, Rejected }
            Validating { Start, Decoded, BadVersion }
        }
    }
}

/// What the caller expects to receive on the v2 sign socket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValidateReplyV2Expectation {
    GetIdentity(SignerGetIdentityRequestV2),
    SignMessage(SignMessageRequestV2),
    AllocateEventAccount(SignerAllocateEventAccountRequest),
    SignEventAccount(SignerSignEventAccountRequest),
    RetireEventAccount(SignerRetireEventAccountRequest),
}

/// Typed answer of the single v2 reply validation operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValidateReplyV2Outcome {
    Matched(SignerResponseV2),
    BadVersion,
    BadFrame(WriteErrorCode),
    Rejected(SignerProtocolError),
}

impl ValidateReplyV2Outcome {
    pub fn terminal_state(&self) -> validate_reply_v2_flow::State {
        match self {
            Self::Matched(_) => validate_reply_v2_flow::State::Matched,
            Self::BadVersion => validate_reply_v2_flow::State::BadVersion,
            Self::BadFrame(_) => validate_reply_v2_flow::State::BadFrame,
            Self::Rejected(_) => validate_reply_v2_flow::State::Rejected,
        }
    }
}

enum ReplyV2Check {
    Matched,
    BadFrame,
    Rejected(SignerProtocolError),
}

fn check_reply_v2(
    response: &SignerResponseV2,
    expectation: &ValidateReplyV2Expectation,
) -> ReplyV2Check {
    if let SignerResponseV2::Error(error) = response {
        return ReplyV2Check::Rejected(*error);
    }
    match expectation {
        ValidateReplyV2Expectation::GetIdentity(request) => match response {
            SignerResponseV2::Identity(identity) => {
                match validate_slot_identity_v2(request, identity) {
                    Ok(()) => ReplyV2Check::Matched,
                    Err(error) => ReplyV2Check::Rejected(error),
                }
            }
            _ => ReplyV2Check::BadFrame,
        },
        ValidateReplyV2Expectation::SignMessage(request) => match response {
            SignerResponseV2::Signed(signed) => match signed.validate_against_request(request) {
                Ok(()) => ReplyV2Check::Matched,
                Err(error) => ReplyV2Check::Rejected(error),
            },
            _ => ReplyV2Check::BadFrame,
        },
        ValidateReplyV2Expectation::AllocateEventAccount(request) => match response {
            SignerResponseV2::EventAccountAllocated(allocation) => {
                match validate_event_allocation(request, allocation) {
                    Ok(()) => ReplyV2Check::Matched,
                    Err(error) => ReplyV2Check::Rejected(error),
                }
            }
            _ => ReplyV2Check::BadFrame,
        },
        ValidateReplyV2Expectation::SignEventAccount(request) => match response {
            SignerResponseV2::EventAccountSigned(signed) => {
                match signed.validate_against_request(request) {
                    Ok(()) => ReplyV2Check::Matched,
                    Err(error) => ReplyV2Check::Rejected(error),
                }
            }
            _ => ReplyV2Check::BadFrame,
        },
        ValidateReplyV2Expectation::RetireEventAccount(request) => match response {
            SignerResponseV2::EventAccountRetired(retired) => {
                match validate_event_retirement(request, retired) {
                    Ok(()) => ReplyV2Check::Matched,
                    Err(error) => ReplyV2Check::Rejected(error),
                }
            }
            _ => ReplyV2Check::BadFrame,
        },
    }
}

/// The single v2 reply decoding/binding operation entry.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ValidateReplyV2Task;

impl ValidateReplyV2Task {
    pub fn new() -> Self {
        Self
    }

    pub fn validate_reply(
        &self,
        version: u16,
        kind: u8,
        body: &[u8],
        expectation: &ValidateReplyV2Expectation,
    ) -> ValidateReplyV2Outcome {
        use validate_reply_v2_flow::{Event, State};
        let (outcome, parsed) = if version != FRAME_VERSION_V2 {
            (ValidateReplyV2Outcome::BadVersion, false)
        } else {
            match decode_response_v2(body) {
                Err(_) => (
                    ValidateReplyV2Outcome::BadFrame(WriteErrorCode::ContractViolation),
                    false,
                ),
                Ok(response) => {
                    let check = if kind != response_v2_kind(&response) {
                        ReplyV2Check::BadFrame
                    } else {
                        check_reply_v2(&response, expectation)
                    };
                    let outcome = match check {
                        ReplyV2Check::Matched => ValidateReplyV2Outcome::Matched(response),
                        ReplyV2Check::BadFrame => {
                            ValidateReplyV2Outcome::BadFrame(WriteErrorCode::ContractViolation)
                        }
                        ReplyV2Check::Rejected(error) => ValidateReplyV2Outcome::Rejected(error),
                    };
                    (outcome, true)
                }
            }
        };
        let terminal = outcome.terminal_state();
        let decoding = State::Requested
            .step(Event::Start)
            .expect("declared validate v2 reply start cell");
        let reached = match terminal {
            State::BadVersion => decoding.step(Event::BadVersion),
            State::BadFrame if !parsed => decoding.step(Event::BadFrame),
            State::BadFrame => decoding
                .step(Event::Decoded)
                .and_then(|validating| validating.step(Event::BadFrame)),
            State::Rejected => decoding
                .step(Event::Decoded)
                .and_then(|validating| validating.step(Event::Rejected)),
            State::Matched => decoding
                .step(Event::Decoded)
                .and_then(|validating| validating.step(Event::Matched)),
            _ => unreachable!("validate v2 reply must reach a terminal state"),
        }
        .expect("declared validate v2 reply terminal cell");
        debug_assert_eq!(reached, terminal);
        outcome
    }
}

pub(crate) fn write_frame<W: Write>(
    writer: &mut W,
    max_frame_bytes: u32,
    version: u16,
    kind: u8,
    body: &[u8],
) -> Result<(), ClientFailure> {
    let payload_len = 3usize
        .checked_add(body.len())
        .ok_or(ClientFailure::Protocol)?;
    if payload_len > max_frame_bytes as usize || payload_len > u32::MAX as usize {
        return Err(ClientFailure::Protocol);
    }
    writer
        .write_all(&(payload_len as u32).to_be_bytes())
        .map_err(|_| ClientFailure::Transport)?;
    writer
        .write_all(&version.to_be_bytes())
        .and_then(|_| writer.write_all(&[kind]))
        .and_then(|_| writer.write_all(body))
        .and_then(|_| writer.flush())
        .map_err(|_| ClientFailure::Transport)
}

pub(crate) fn read_frame<R: Read>(
    reader: &mut R,
    max_frame_bytes: u32,
) -> Result<Frame, ClientFailure> {
    let mut length_bytes = [0u8; 4];
    reader
        .read_exact(&mut length_bytes)
        .map_err(|_| ClientFailure::Transport)?;
    let payload_len = u32::from_be_bytes(length_bytes);
    if payload_len < 3 || payload_len > max_frame_bytes {
        return Err(ClientFailure::Protocol);
    }
    let mut payload = vec![0u8; payload_len as usize];
    reader
        .read_exact(&mut payload)
        .map_err(|_| ClientFailure::Transport)?;
    let version = u16::from_be_bytes([payload[0], payload[1]]);
    let kind = payload[2];
    let body = payload[3..].to_vec();
    Ok(Frame::new(version, kind, body))
}
