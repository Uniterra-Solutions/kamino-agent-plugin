//! CCTP V2 plugin task machines and declared public input/answer types.
//!
//! The plugin exposes small task handles: protocol constants, protocol fee
//! terms calculation, burn-message binding/proof checks and the closed Iris
//! ResolveEndpoint/ReadFees/ReadFastAllowance/ReadAttestation operations over
//! an injected HTTP transport. Amount/fee-bound policy
//! belongs to the bridge-transfer CheckProtocolAmount operation and quote mode,
//! Fast capacity, bounds and unknown-cost policy to QuoteTransfer. It never
//! builds or signs transactions, never broadcasts, never reads a clock directly
//! and never depends on another plugin.

use std::fmt;

use uniclaviger_data::bridge::{
    BridgeChain, BridgeMode, BridgeRoute, BridgeSimulationDiagnostics, CctpDomain, Fact,
    IrisAttestation, MessageId, NativeUsdcAsset, UnknownReason, UsdcAmount, UsdcFee,
};
use uniclaviger_data::shapes::{SafeError, SafeErrorCode, Timestamp};
use uniclaviger_kernel::machine;

use crate::constants;
use crate::iris;
use crate::message;
use crate::quote;

machine! {
    /// Protocol fee terms state machine: accepted fee-rate fact and amount
    /// resolve the protocol fee fact (known fee, explicit unknown reason or
    /// invalid fee arithmetic). Standard/Fast mode, Fast allowance capacity,
    /// bounds and unknown-cost outcomes live in the bridge-transfer
    /// QuoteTransfer operation; product route permission lives in ListRoutes.
    pub cctp_quote_flow {
        initial: Accepted;
        states { Accepted, Calculating, Finalizing }
        terminal { Terms, FeeUnknown, InvalidFee }
        events {
            Begin, FeeKnown, FeeAbsent, FeeInvalid,
            Finalize, ReachTerms, ReachFeeUnknown, ReachInvalidFee
        }
        open {}
        transitions {
            Accepted {
                Begin => Calculating,
            }
            Calculating {
                FeeKnown => Finalizing,
                FeeAbsent => Finalizing,
                FeeInvalid => Finalizing,
            }
            Finalizing {
                Finalize => Finalizing,
                ReachTerms => Terms,
                ReachFeeUnknown => FeeUnknown,
                ReachInvalidFee => InvalidFee,
            }
        }
        reject {
            Accepted { FeeKnown, FeeAbsent, FeeInvalid, Finalize, ReachTerms, ReachFeeUnknown, ReachInvalidFee }
            Calculating { Begin, Finalize, ReachTerms, ReachFeeUnknown, ReachInvalidFee }
            Finalizing { Begin, FeeKnown, FeeAbsent, FeeInvalid }
        }
    }
}

machine! {
    /// BindMessage operation: decode one raw CCTP V2 message (or observed
    /// source message template), check the optional source event template and
    /// bind every protocol field to the declared expectation. Every other cell
    /// is an explicit reject returning `None` with no self-loop.
    pub bind_message_flow {
        initial: Accepted;
        states { Accepted, Decoding, CheckingHeader, CheckingBody, Binding, Finalizing }
        terminal {
            Decoded, Rejected
        }
        events {
            Begin, DecodeOk, DecodeFailed, HeaderOk, HeaderFailed, BodyOk,
            BodyFailed, BindingOk, BindingFailed, Finalize, ReachDecoded,
            ReachRejected
        }
        open {}
        transitions {
            Accepted {
                Begin => Decoding,
            }
            Decoding {
                DecodeOk => CheckingHeader,
                DecodeFailed => Finalizing,
            }
            CheckingHeader {
                HeaderOk => CheckingBody,
                HeaderFailed => Finalizing,
            }
            CheckingBody {
                BodyOk => Binding,
                BodyFailed => Finalizing,
            }
            Binding {
                BindingOk => Finalizing,
                BindingFailed => Finalizing,
            }
            Finalizing {
                Finalize => Finalizing,
                ReachDecoded => Decoded,
                ReachRejected => Rejected,
            }
        }
        reject {
            Accepted {
                DecodeOk, DecodeFailed, HeaderOk, HeaderFailed, BodyOk, BodyFailed,
                BindingOk, BindingFailed, Finalize, ReachDecoded, ReachRejected
            }
            Decoding {
                Begin, HeaderOk, HeaderFailed, BodyOk, BodyFailed, BindingOk,
                BindingFailed, Finalize, ReachDecoded, ReachRejected
            }
            CheckingHeader {
                Begin, DecodeOk, DecodeFailed, BodyOk, BodyFailed, BindingOk,
                BindingFailed, Finalize, ReachDecoded, ReachRejected
            }
            CheckingBody {
                Begin, DecodeOk, DecodeFailed, HeaderOk, HeaderFailed, BindingOk,
                BindingFailed, Finalize, ReachDecoded, ReachRejected
            }
            Binding {
                Begin, DecodeOk, DecodeFailed, HeaderOk, HeaderFailed, BodyOk,
                BodyFailed, Finalize, ReachDecoded, ReachRejected
            }
            Finalizing {
                Begin, DecodeOk, DecodeFailed, HeaderOk, HeaderFailed, BodyOk,
                BodyFailed, BindingOk, BindingFailed
            }
        }
    }
}

machine! {
    /// VerifyProof operation: bind raw message bytes and expected message
    /// identity and validate the non-empty 65-byte-multiple attestation.
    /// Every other cell is an explicit reject returning `None` with no
    /// self-loop.
    pub verify_proof_flow {
        initial: Requested;
        states { Requested, Verifying, Finalizing }
        terminal { Verified, Rejected }
        events { Begin, Valid, Invalid, Finalize, ReachVerified, ReachRejected }
        open {}
        transitions {
            Requested { Begin => Verifying }
            Verifying {
                Valid => Finalizing,
                Invalid => Finalizing,
            }
            Finalizing {
                Finalize => Finalizing,
                ReachVerified => Verified,
                ReachRejected => Rejected,
            }
        }
        reject {
            Requested { Valid, Invalid, Finalize, ReachVerified, ReachRejected }
            Verifying { Begin, Finalize, ReachVerified, ReachRejected }
            Finalizing { Begin, Valid, Invalid }
        }
    }
}

machine! {
    /// Iris ResolveEndpoint operation: validate one Host-selected Iris base
    /// endpoint and normalize its trailing slash without any fallback or
    /// alternate source. Every other cell is an explicit reject returning
    /// `None` with no self-loop.
    pub resolve_endpoint_flow {
        initial: Requested;
        states { Requested, Validating, Finalizing }
        terminal { Endpoint, Rejected }
        events { Begin, Valid, Invalid, ReachEndpoint, ReachRejected }
        open {}
        transitions {
            Requested { Begin => Validating }
            Validating {
                Valid => Finalizing,
                Invalid => Finalizing,
            }
            Finalizing {
                ReachEndpoint => Endpoint,
                ReachRejected => Rejected,
            }
        }
        reject {
            Requested { Valid, Invalid, ReachEndpoint, ReachRejected }
            Validating { Begin, ReachEndpoint, ReachRejected }
            Finalizing { Begin, Valid, Invalid }
        }
    }
}

machine! {
    /// Iris ReadFees operation: one fee-schedule GET and held classification of
    /// the response into Schedule, RateLimited, HttpError, NonJson,
    /// ShapeMismatch or TransportError. Every other cell is an explicit reject
    /// returning `None` with no self-loop.
    pub read_fees_flow {
        initial: Requested;
        states { Requested, Reading, Finalizing }
        terminal { Schedule, RateLimited, HttpError, NonJson, ShapeMismatch, TransportError }
        events {
            Begin, ReadDone, ReachSchedule, ReachRateLimited, ReachHttpError,
            ReachNonJson, ReachShapeMismatch, ReachTransportError
        }
        open {}
        transitions {
            Requested { Begin => Reading }
            Reading { ReadDone => Finalizing }
            Finalizing {
                ReachSchedule => Schedule,
                ReachRateLimited => RateLimited,
                ReachHttpError => HttpError,
                ReachNonJson => NonJson,
                ReachShapeMismatch => ShapeMismatch,
                ReachTransportError => TransportError,
            }
        }
        reject {
            Requested {
                ReadDone, ReachSchedule, ReachRateLimited, ReachHttpError,
                ReachNonJson, ReachShapeMismatch, ReachTransportError
            }
            Reading {
                Begin, ReachSchedule, ReachRateLimited, ReachHttpError,
                ReachNonJson, ReachShapeMismatch, ReachTransportError
            }
            Finalizing {
                Begin, ReadDone
            }
        }
    }
}

machine! {
    /// Iris ReadFastAllowance operation: one Fast-allowance GET and held
    /// classification of the response into Allowance, RateLimited, HttpError,
    /// NonJson, ShapeMismatch or TransportError. Every other cell is an explicit
    /// reject returning `None` with no self-loop.
    pub read_fast_allowance_flow {
        initial: Requested;
        states { Requested, Reading, Finalizing }
        terminal { Allowance, RateLimited, HttpError, NonJson, ShapeMismatch, TransportError }
        events {
            Begin, ReadDone, ReachAllowance, ReachRateLimited, ReachHttpError,
            ReachNonJson, ReachShapeMismatch, ReachTransportError
        }
        open {}
        transitions {
            Requested { Begin => Reading }
            Reading { ReadDone => Finalizing }
            Finalizing {
                ReachAllowance => Allowance,
                ReachRateLimited => RateLimited,
                ReachHttpError => HttpError,
                ReachNonJson => NonJson,
                ReachShapeMismatch => ShapeMismatch,
                ReachTransportError => TransportError,
            }
        }
        reject {
            Requested {
                ReadDone, ReachAllowance, ReachRateLimited, ReachHttpError,
                ReachNonJson, ReachShapeMismatch, ReachTransportError
            }
            Reading {
                Begin, ReachAllowance, ReachRateLimited, ReachHttpError,
                ReachNonJson, ReachShapeMismatch, ReachTransportError
            }
            Finalizing {
                Begin, ReadDone
            }
        }
    }
}

machine! {
    /// Iris ReadAttestation operation: one attestation GET and held
    /// classification of pending, ready evidence, expired, fast-expired,
    /// rate-limited, HTTP/non-JSON/shape/transport failure or refusal. Every
    /// other cell is an explicit reject returning `None` with no self-loop.
    pub read_attestation_flow {
        initial: Requested;
        states { Requested, Reading, Finalizing }
        terminal {
            Evidence, Pending, Expired, FastExpired, RateLimited, HttpError,
            NonJson, ShapeMismatch, TransportError, Unavailable, Refused
        }
        events {
            Begin, ReadDone, ReachEvidence, ReachPending, ReachExpired,
            ReachFastExpired, ReachRateLimited, ReachHttpError, ReachNonJson,
            ReachShapeMismatch, ReachTransportError, ReachUnavailable, ReachRefused
        }
        open {}
        transitions {
            Requested { Begin => Reading }
            Reading { ReadDone => Finalizing }
            Finalizing {
                ReachEvidence => Evidence,
                ReachPending => Pending,
                ReachExpired => Expired,
                ReachFastExpired => FastExpired,
                ReachRateLimited => RateLimited,
                ReachHttpError => HttpError,
                ReachNonJson => NonJson,
                ReachShapeMismatch => ShapeMismatch,
                ReachTransportError => TransportError,
                ReachUnavailable => Unavailable,
                ReachRefused => Refused,
            }
        }
        reject {
            Requested {
                ReadDone, ReachEvidence, ReachPending, ReachExpired, ReachFastExpired,
                ReachRateLimited, ReachHttpError, ReachNonJson, ReachShapeMismatch,
                ReachTransportError, ReachUnavailable, ReachRefused
            }
            Reading {
                Begin, ReachEvidence, ReachPending, ReachExpired, ReachFastExpired,
                ReachRateLimited, ReachHttpError, ReachNonJson, ReachShapeMismatch,
                ReachTransportError, ReachUnavailable, ReachRefused
            }
            Finalizing {
                Begin, ReadDone
            }
        }
    }
}

/// Fixed CCTP plugin error/reason codes. Strings match the frozen fixture
/// reason codes where one exists; every negative path is fail-closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CctpErrorCode {
    InvalidInput,
    UnsupportedNetwork,
    WrongDomain,
    WrongAsset,
    WrongRecipient,
    AmountMismatch,
    InvalidFee,
    NetNotPositive,
    UnsupportedHookData,
    UnsupportedMessageVersion,
    UnexpectedSender,
    InvalidLength,
    InvalidHex,
    MessageMismatch,
    QuoteUnavailable,
    RequestedFastActualStandard,
    ProofForDifferentTransfer,
    InvalidAttestationLength,
    AttestationExpired,
    FastAttestationExpired,
    RateLimited,
    SourceUnavailable,
    TimedOut,
    MultipleCandidates,
    ProtocolVersionUnsupported,
    InvalidAttestation,
    UnsupportedFormat,
}

impl CctpErrorCode {
    pub const fn as_str(self) -> &'static str {
        match self {
            CctpErrorCode::InvalidInput => "InvalidInput",
            CctpErrorCode::UnsupportedNetwork => "UnsupportedNetwork",
            CctpErrorCode::WrongDomain => "WrongDomain",
            CctpErrorCode::WrongAsset => "WrongAsset",
            CctpErrorCode::WrongRecipient => "WrongRecipient",
            CctpErrorCode::AmountMismatch => "AmountMismatch",
            CctpErrorCode::InvalidFee => "InvalidFee",
            CctpErrorCode::NetNotPositive => "NetNotPositive",
            CctpErrorCode::UnsupportedHookData => "UnsupportedHookData",
            CctpErrorCode::UnsupportedMessageVersion => "UnsupportedMessageVersion",
            CctpErrorCode::UnexpectedSender => "UnexpectedSender",
            CctpErrorCode::InvalidLength => "InvalidLength",
            CctpErrorCode::InvalidHex => "InvalidHex",
            CctpErrorCode::MessageMismatch => "MessageMismatch",
            CctpErrorCode::QuoteUnavailable => "QuoteUnavailable",
            CctpErrorCode::RequestedFastActualStandard => "RequestedFastActualStandard",
            CctpErrorCode::ProofForDifferentTransfer => "ProofForDifferentTransfer",
            CctpErrorCode::InvalidAttestationLength => "InvalidAttestationLength",
            CctpErrorCode::AttestationExpired => "AttestationExpired",
            CctpErrorCode::FastAttestationExpired => "FastAttestationExpired",
            CctpErrorCode::RateLimited => "RateLimited",
            CctpErrorCode::SourceUnavailable => "SourceUnavailable",
            CctpErrorCode::TimedOut => "TimedOut",
            CctpErrorCode::MultipleCandidates => "MultipleCandidates",
            CctpErrorCode::ProtocolVersionUnsupported => "ProtocolVersionUnsupported",
            CctpErrorCode::InvalidAttestation => "InvalidAttestation",
            CctpErrorCode::UnsupportedFormat => "UnsupportedFormat",
        }
    }
}

impl fmt::Display for CctpErrorCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl std::error::Error for CctpErrorCode {}

/// Exact fee percentage in basis points (decimal string such as `1` or `1.4`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CctpFeeBps(String, u64);

impl CctpFeeBps {
    pub fn parse(text: &str) -> Result<Self, SafeError> {
        if text.is_empty()
            || text.starts_with('-')
            || text.starts_with('+')
            || text.chars().any(char::is_whitespace)
        {
            return Err(SafeError::new(
                SafeErrorCode::InvalidInput,
                "invalid fee bps decimal",
            ));
        }
        let mut parts = text.split('.');
        let integer = parts.next().unwrap_or("");
        let fraction = parts.next();
        if parts.next().is_some()
            || integer.is_empty()
            || !integer.bytes().all(|byte| byte.is_ascii_digit())
            || (integer.len() > 1 && integer.starts_with('0'))
        {
            return Err(SafeError::new(
                SafeErrorCode::InvalidInput,
                "invalid fee bps decimal",
            ));
        }
        let fraction_text = match fraction {
            None => "",
            Some(value) => {
                if value.is_empty()
                    || value.len() > 6
                    || !value.bytes().all(|byte| byte.is_ascii_digit())
                {
                    return Err(SafeError::new(
                        SafeErrorCode::InvalidInput,
                        "invalid fee bps decimal",
                    ));
                }
                value
            }
        };
        let whole: u128 = integer
            .parse()
            .map_err(|_| SafeError::new(SafeErrorCode::InvalidInput, "invalid fee bps decimal"))?;
        let mut micro: u128 = 0;
        for byte in fraction_text.bytes() {
            micro = micro * 10 + u128::from(byte - b'0');
        }
        for _ in fraction_text.len()..6 {
            micro *= 10;
        }
        let scaled = whole
            .checked_mul(1_000_000)
            .and_then(|value| value.checked_add(micro))
            .ok_or_else(|| {
                SafeError::new(SafeErrorCode::InvalidInput, "invalid fee bps decimal")
            })?;
        if scaled > 100_000_000_000 {
            return Err(SafeError::new(
                SafeErrorCode::InvalidInput,
                "fee bps is out of range",
            ));
        }
        Ok(Self(text.to_string(), scaled as u64))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub(crate) fn fee_for_units(&self, amount_base_units: u64) -> Result<u64, SafeError> {
        let numerator = u128::from(amount_base_units)
            .checked_mul(u128::from(self.1))
            .ok_or_else(|| SafeError::new(SafeErrorCode::InvalidInput, "fee overflows"))?;
        let units = numerator / 10_000_000_000u128;
        u64::try_from(units)
            .map_err(|_| SafeError::new(SafeErrorCode::InvalidInput, "fee overflows"))
    }
}

/// Exact Fast allowance amount in USDC base units (six decimals, no transfer
/// cap because the global Fast allowance can exceed one transfer limit).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CctpUsdcAllowance(u64);

impl CctpUsdcAllowance {
    pub const fn from_base_units(units: u64) -> Self {
        Self(units)
    }

    pub fn parse_decimal(text: &str) -> Result<Self, SafeError> {
        if text.is_empty()
            || text.starts_with('-')
            || text.starts_with('+')
            || text.chars().any(char::is_whitespace)
        {
            return Err(SafeError::new(
                SafeErrorCode::InvalidInput,
                "invalid USDC allowance decimal",
            ));
        }
        let mut parts = text.split('.');
        let integer = parts.next().unwrap_or("");
        let fraction = parts.next();
        if parts.next().is_some()
            || integer.is_empty()
            || !integer.bytes().all(|byte| byte.is_ascii_digit())
            || (integer.len() > 1 && integer.starts_with('0'))
        {
            return Err(SafeError::new(
                SafeErrorCode::InvalidInput,
                "invalid USDC allowance decimal",
            ));
        }
        let fraction_text = match fraction {
            None => "",
            Some(value) => {
                if value.is_empty()
                    || value.len() > 6
                    || !value.bytes().all(|byte| byte.is_ascii_digit())
                {
                    return Err(SafeError::new(
                        SafeErrorCode::InvalidInput,
                        "invalid USDC allowance decimal",
                    ));
                }
                value
            }
        };
        let whole: u128 = integer.parse().map_err(|_| {
            SafeError::new(
                SafeErrorCode::InvalidInput,
                "invalid USDC allowance decimal",
            )
        })?;
        let mut fraction_units: u128 = 0;
        for byte in fraction_text.bytes() {
            fraction_units = fraction_units * 10 + u128::from(byte - b'0');
        }
        for _ in fraction_text.len()..6 {
            fraction_units *= 10;
        }
        let units = whole
            .checked_mul(1_000_000)
            .and_then(|value| value.checked_add(fraction_units))
            .ok_or_else(|| {
                SafeError::new(SafeErrorCode::InvalidInput, "USDC allowance overflows")
            })?;
        u64::try_from(units)
            .map(Self)
            .map_err(|_| SafeError::new(SafeErrorCode::InvalidInput, "USDC allowance overflows"))
    }

    pub const fn base_units(self) -> u64 {
        self.0
    }
}

/// Input for one CCTP protocol fee terms calculation from injected fee-rate
/// facts and the exact checked transfer amount.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CctpQuoteInput {
    pub amount: UsdcAmount,
    pub fee_bps: Fact<CctpFeeBps>,
}

/// Protocol fee terms outcome: known fee, explicit unknown reason passthrough
/// or invalid fee arithmetic. Missing values are never filled with zero.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CctpQuoteOutcome {
    pub terminal: cctp_quote_flow::State,
    pub protocol_fee: Fact<UsdcFee>,
    pub fee_bps: Option<CctpFeeBps>,
    pub protocol_fee_base_units: Option<u64>,
}

/// Input for classifying a submitted message's requested versus actual mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CctpModeInput {
    pub requested_mode: BridgeMode,
    pub requested_finality_threshold: u32,
    pub actual_finality_threshold_executed: u32,
    pub amount: UsdcAmount,
    pub fee_executed: UsdcFee,
    pub protocol_fee: UsdcFee,
}

/// Mode result after submit: reports both requested and actual mode and never
/// permits a re-burn or an extra fee.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CctpModeResult {
    pub requested_mode: BridgeMode,
    pub actual_mode: BridgeMode,
    pub requested_finality_threshold: u32,
    pub actual_finality_threshold_executed: u32,
    pub amount: UsdcAmount,
    pub fee_executed: UsdcFee,
    pub protocol_fee: UsdcFee,
    pub min_received: UsdcAmount,
    pub mode_mismatch: bool,
    pub mismatch_code: Option<CctpErrorCode>,
    pub re_burn_allowed: bool,
    pub extra_fee_charged: bool,
    pub must_report_both_modes: bool,
}

/// Mode classification outcome.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CctpModeOutcome {
    pub mode_result: Option<CctpModeResult>,
    pub error_code: Option<CctpErrorCode>,
}

/// Expected transfer facts used to bind a decoded burn message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BurnMessageExpectation {
    pub route: BridgeRoute,
    pub asset: NativeUsdcAsset,
    pub amount: UsdcAmount,
    pub recipient: uniclaviger_data::bridge::BridgeRecipient,
    pub expected_message_id: Option<MessageId>,
    pub expected_payer: Option<uniclaviger_data::bridge::ChainAccountAddress>,
}

/// Fully decoded and bound CCTP V2 burn message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedBurnMessage {
    pub route: BridgeRoute,
    pub asset: NativeUsdcAsset,
    pub amount: UsdcAmount,
    pub recipient: uniclaviger_data::bridge::BridgeRecipient,
    pub payer: uniclaviger_data::bridge::ChainAccountAddress,
    pub mint_recipient: [u8; 32],
    pub message_id: MessageId,
    pub expiration_block: u64,
    pub max_fee: UsdcFee,
    pub fee_executed: UsdcFee,
    pub requested_mode: BridgeMode,
    pub actual_mode: BridgeMode,
    pub mode_result: CctpModeResult,
}

/// Observed protocol message facts from one source message or event template.
/// Binding these product facts to a durable transfer record belongs to the
/// bridge-transfer ResolveEvidence operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObservedMessage {
    pub message_id: MessageId,
    pub source_domain: CctpDomain,
    pub destination_domain: CctpDomain,
    pub asset: NativeUsdcAsset,
    pub amount: UsdcAmount,
    pub payer: uniclaviger_data::bridge::ChainAccountAddress,
    pub mint_recipient: [u8; 32],
    pub max_fee: UsdcFee,
    pub fee_executed: UsdcFee,
    pub requested_mode: BridgeMode,
    pub expiration_block: u64,
}

/// Declared input for the BindMessage operation. `Bound` decodes a canonical
/// message and binds it to an explicit expectation, optionally checking the
/// source event template placeholder relation; `Observed` decodes a source
/// message or event template without product association.
#[derive(Debug, Clone)]
pub enum BindMessageInput<'a> {
    Bound {
        raw_message: &'a [u8],
        expectation: &'a BurnMessageExpectation,
        source_template: Option<&'a [u8]>,
    },
    Observed {
        raw_message: &'a [u8],
    },
}

/// BindMessage result classes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BindMessageResultClass {
    Accepted,
    Rejected,
}

impl BindMessageResultClass {
    pub fn terminal_state(self) -> bind_message_flow::State {
        match self {
            Self::Accepted => bind_message_flow::State::Decoded,
            Self::Rejected => bind_message_flow::State::Rejected,
        }
    }

    pub fn from_terminal(state: bind_message_flow::State) -> Option<Self> {
        match state {
            bind_message_flow::State::Decoded => Some(Self::Accepted),
            bind_message_flow::State::Rejected => Some(Self::Rejected),
            _ => None,
        }
    }
}

/// BindMessage outcome: the bound decoded message or observed protocol facts,
/// plus the typed refusal code on rejection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BindMessageOutcome {
    pub terminal: bind_message_flow::State,
    pub result_class: BindMessageResultClass,
    pub message: Option<DecodedBurnMessage>,
    pub observed: Option<ObservedMessage>,
    pub error_code: Option<CctpErrorCode>,
    pub reason: Option<String>,
}

/// Declared input for the VerifyProof operation.
#[derive(Debug, Clone)]
pub struct VerifyProofInput<'a> {
    pub raw_message: &'a [u8],
    pub expected_message_id: MessageId,
    pub attestation: &'a [u8],
}

/// Proof binding outcome for one proof against the claimed message id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProofOutcome {
    pub terminal: verify_proof_flow::State,
    pub accepted: bool,
    pub message_id: MessageId,
    pub proof: Option<Vec<u8>>,
    pub error_code: Option<CctpErrorCode>,
}

pub const IRIS_USER_AGENT: &str = concat!("uniclaviger/", env!("CARGO_PKG_VERSION"));
pub const IRIS_ACCEPT_HEADER: &str = "application/json";

/// One outbound Iris HTTP GET request. Every request built by this crate
/// carries the explicit User-Agent and JSON Accept headers required by the
/// public Iris endpoint and Cloudflare; the production transport applies the
/// request headers instead of relying on client defaults.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IrisHttpRequest {
    pub url: String,
    pub headers: Vec<(String, String)>,
}

impl IrisHttpRequest {
    pub fn get(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            headers: vec![
                ("User-Agent".to_string(), IRIS_USER_AGENT.to_string()),
                ("Accept".to_string(), IRIS_ACCEPT_HEADER.to_string()),
            ],
        }
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

/// One raw Iris HTTP response returned by the injected transport.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IrisHttpResponse {
    pub status: u16,
    pub body: String,
    pub retry_after_seconds: Option<u64>,
    pub content_type: Option<String>,
}

impl IrisHttpResponse {
    pub fn new(status: u16, body: impl Into<String>) -> Self {
        Self {
            status,
            body: body.into(),
            retry_after_seconds: None,
            content_type: None,
        }
    }

    pub fn with_retry_after(mut self, seconds: u64) -> Self {
        self.retry_after_seconds = Some(seconds);
        self
    }

    pub fn with_content_type(mut self, content_type: impl Into<String>) -> Self {
        self.content_type = Some(content_type.into());
        self
    }
}

/// Structured failure class for one Iris transport/HTTP/response failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IrisFailureCategory {
    TransportTimeout,
    TransportUnavailable,
    HttpError,
    NonJsonResponse,
    ShapeMismatch,
}

impl IrisFailureCategory {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TransportTimeout => "iris_transport_timeout",
            Self::TransportUnavailable => "iris_transport_unavailable",
            Self::HttpError => "iris_http_error",
            Self::NonJsonResponse => "iris_non_json_response",
            Self::ShapeMismatch => "iris_shape_mismatch",
        }
    }
}

/// Fail-closed diagnostic attached to an Iris outcome. The message is bounded
/// and contains no URL, credentials, or raw arbitrary response body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IrisDiagnostic {
    pub category: IrisFailureCategory,
    pub http_status: Option<u16>,
    pub message: Option<String>,
}

impl IrisDiagnostic {
    /// Project this Iris diagnostic into the bounded bridge-output diagnostic
    /// contract without rewriting its classification in the Host.
    pub fn bridge_diagnostics(&self) -> Option<BridgeSimulationDiagnostics> {
        iris::diagnostic_to_bridge(self)
    }
}

/// Transport-level Iris failure classes without third-party client types.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IrisTransportError {
    Timeout,
    ConnectionFailed,
    ConnectionReset,
}

/// Injected Iris HTTP transport; production Host wiring supplies the client.
pub trait IrisHttpTransport {
    fn get(&self, request: &IrisHttpRequest) -> Result<IrisHttpResponse, IrisTransportError>;
}

impl<T: IrisHttpTransport + ?Sized> IrisHttpTransport for &T {
    fn get(&self, request: &IrisHttpRequest) -> Result<IrisHttpResponse, IrisTransportError> {
        (**self).get(request)
    }
}

/// Iris endpoint configuration; endpoint precedence is resolved by the Host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IrisConfig {
    base_url: String,
}

impl IrisConfig {
    pub fn base_url(&self) -> &str {
        &self.base_url
    }
}

/// Request for one Iris attestation lookup by source domain and transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IrisAttestationRequest {
    pub source_domain: CctpDomain,
    pub transaction_hash: String,
    pub expected_message_id: Option<MessageId>,
}

/// Parsed Iris fee schedule entries needed for Standard and Fast quotes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IrisFeeSchedule {
    pub fast_fee_bps: CctpFeeBps,
    pub standard_fee_bps: CctpFeeBps,
}

/// Iris fee query outcome.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IrisFeeOutcome {
    pub terminal: read_fees_flow::State,
    pub schedule: Option<IrisFeeSchedule>,
    pub error_code: Option<CctpErrorCode>,
    pub reason: Option<UnknownReason>,
    pub retry_after_seconds: Option<u64>,
    pub diagnostic: Option<IrisDiagnostic>,
}

/// Iris Fast allowance query outcome.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IrisAllowanceOutcome {
    pub terminal: read_fast_allowance_flow::State,
    pub allowance: Option<CctpUsdcAllowance>,
    pub error_code: Option<CctpErrorCode>,
    pub reason: Option<UnknownReason>,
    pub retry_after_seconds: Option<u64>,
    pub diagnostic: Option<IrisDiagnostic>,
}

/// Iris attestation classification result classes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IrisAttestationResultClass {
    Pending,
    Ready,
    Expired,
    FastExpired,
    RateLimited,
    Unavailable,
    Refused,
}

/// Iris attestation query outcome preserving last-known progress.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IrisAttestationOutcome {
    pub terminal: read_attestation_flow::State,
    pub result_class: IrisAttestationResultClass,
    pub attestation: Option<IrisAttestation>,
    pub error_code: Option<CctpErrorCode>,
    pub reason: Option<UnknownReason>,
    pub retry_after_seconds: Option<u64>,
    pub message_id: Option<MessageId>,
    pub raw_message: Option<Vec<u8>>,
    pub reattest_allowed: bool,
    pub no_reburn: bool,
    pub preserve_progress: bool,
    pub next_action: Option<String>,
    pub diagnostic: Option<IrisDiagnostic>,
}

/// Protocol constants task. Product route permission lives only in the
/// bridge-transfer ListRoutes operation and amount/fee-bound policy lives only
/// in the bridge-transfer CheckProtocolAmount operation.
#[derive(Debug, Clone, Copy, Default)]
pub struct CctpProtocolTask;

impl CctpProtocolTask {
    pub fn new() -> Self {
        Self
    }

    pub fn native_usdc(&self, chain: BridgeChain) -> NativeUsdcAsset {
        constants::native_usdc(chain)
    }
}

/// Protocol fee terms calculation and post-submit mode result task.
#[derive(Debug, Clone, Copy, Default)]
pub struct CctpQuoteTask;

impl CctpQuoteTask {
    pub fn new() -> Self {
        Self
    }

    pub fn quote(&self, input: &CctpQuoteInput) -> CctpQuoteOutcome {
        let draft = quote::compute_quote(input);
        let terminal = drive_quote_flow(draft.result_class);
        CctpQuoteOutcome {
            terminal,
            protocol_fee: draft.protocol_fee,
            fee_bps: draft.fee_bps,
            protocol_fee_base_units: draft.protocol_fee_base_units,
        }
    }

    pub fn mode_result(&self, input: &CctpModeInput) -> CctpModeOutcome {
        quote::compute_mode_result(input)
    }
}

/// BindMessage operation task handle: protocol message decode, optional source
/// event template check and declared protocol expectation binding.
#[derive(Debug, Clone, Copy, Default)]
pub struct BindMessageTask;

impl BindMessageTask {
    pub fn new() -> Self {
        Self
    }

    pub fn run(&self, input: BindMessageInput<'_>) -> BindMessageOutcome {
        let mut state = bind_message_flow::State::Accepted;
        state = advance_message(state, bind_message_flow::Event::Begin);
        let decoded: Result<(Option<DecodedBurnMessage>, Option<ObservedMessage>), CctpErrorCode> =
            match input {
                BindMessageInput::Bound {
                    raw_message,
                    expectation,
                    source_template,
                } => {
                    if let Some(template) = source_template
                        && !message::message_matches_template(raw_message, template)
                    {
                        Err(CctpErrorCode::MessageMismatch)
                    } else {
                        message::decode_and_bind(raw_message, expectation)
                            .map(|decoded| (Some(decoded), None))
                    }
                }
                BindMessageInput::Observed { raw_message } => message::decode_observed(raw_message)
                    .map(|parsed| {
                        (
                            None,
                            Some(ObservedMessage {
                                message_id: parsed.message_id,
                                source_domain: parsed.source_domain,
                                destination_domain: parsed.destination_domain,
                                asset: parsed.asset,
                                amount: parsed.amount,
                                payer: parsed.payer,
                                mint_recipient: parsed.mint_recipient,
                                max_fee: parsed.max_fee,
                                fee_executed: parsed.fee_executed,
                                requested_mode: parsed.requested_mode,
                                expiration_block: parsed.expiration_block,
                            }),
                        )
                    }),
            };
        match decoded {
            Ok((decoded_message, observed)) => {
                state = advance_message(state, bind_message_flow::Event::DecodeOk);
                state = advance_message(state, bind_message_flow::Event::HeaderOk);
                state = advance_message(state, bind_message_flow::Event::BodyOk);
                state = advance_message(state, bind_message_flow::Event::BindingOk);
                state = advance_message(state, bind_message_flow::Event::Finalize);
                state = advance_message(state, bind_message_flow::Event::ReachDecoded);
                BindMessageOutcome {
                    terminal: state,
                    result_class: BindMessageResultClass::Accepted,
                    message: decoded_message,
                    observed,
                    error_code: None,
                    reason: None,
                }
            }
            Err(code) => {
                match code {
                    CctpErrorCode::InvalidLength
                    | CctpErrorCode::UnsupportedMessageVersion
                    | CctpErrorCode::UnsupportedHookData
                    | CctpErrorCode::InvalidHex
                    | CctpErrorCode::InvalidInput => {
                        state = advance_message(state, bind_message_flow::Event::DecodeFailed);
                    }
                    CctpErrorCode::WrongDomain
                    | CctpErrorCode::UnexpectedSender
                    | CctpErrorCode::WrongAsset => {
                        state = advance_message(state, bind_message_flow::Event::DecodeOk);
                        state = advance_message(state, bind_message_flow::Event::HeaderFailed);
                    }
                    CctpErrorCode::WrongRecipient
                    | CctpErrorCode::AmountMismatch
                    | CctpErrorCode::InvalidFee
                    | CctpErrorCode::NetNotPositive => {
                        state = advance_message(state, bind_message_flow::Event::DecodeOk);
                        state = advance_message(state, bind_message_flow::Event::HeaderOk);
                        state = advance_message(state, bind_message_flow::Event::BodyFailed);
                    }
                    _ => {
                        state = advance_message(state, bind_message_flow::Event::DecodeOk);
                        state = advance_message(state, bind_message_flow::Event::HeaderOk);
                        state = advance_message(state, bind_message_flow::Event::BodyOk);
                        state = advance_message(state, bind_message_flow::Event::BindingFailed);
                    }
                }
                state = advance_message(state, bind_message_flow::Event::Finalize);
                state = advance_message(state, bind_message_flow::Event::ReachRejected);
                BindMessageOutcome {
                    terminal: state,
                    result_class: BindMessageResultClass::Rejected,
                    message: None,
                    observed: None,
                    error_code: Some(code),
                    reason: Some(code.as_str().to_string()),
                }
            }
        }
    }
}

/// VerifyProof operation task handle: bind raw message bytes and expected
/// message identity and validate the attestation byte length.
#[derive(Debug, Clone, Copy, Default)]
pub struct VerifyProofTask;

impl VerifyProofTask {
    pub fn new() -> Self {
        Self
    }

    pub fn run(&self, input: VerifyProofInput<'_>) -> ProofOutcome {
        let mut state = verify_proof_flow::State::Requested
            .step(verify_proof_flow::Event::Begin)
            .expect("verify_proof_flow accepts Begin from Requested");
        let outcome = message::verify_proof(
            input.raw_message,
            input.expected_message_id,
            input.attestation,
        );
        let event = if outcome.accepted {
            verify_proof_flow::Event::Valid
        } else {
            verify_proof_flow::Event::Invalid
        };
        state = state
            .step(event)
            .expect("verify_proof_flow declares verified or rejected");
        state = state
            .step(verify_proof_flow::Event::Finalize)
            .expect("verify_proof_flow accepts Finalize from Finalizing");
        let reach = if outcome.accepted {
            verify_proof_flow::Event::ReachVerified
        } else {
            verify_proof_flow::Event::ReachRejected
        };
        let terminal = state
            .step(reach)
            .expect("verify_proof_flow reaches its terminal state");
        debug_assert_eq!(
            terminal,
            if outcome.accepted {
                verify_proof_flow::State::Verified
            } else {
                verify_proof_flow::State::Rejected
            }
        );
        ProofOutcome {
            terminal,
            ..outcome
        }
    }
}

/// Declared input for the Iris ResolveEndpoint operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolveEndpointInput {
    pub base_url: String,
}

/// Iris ResolveEndpoint answer: the validated normalized base config or the
/// original safe invalid-input refusal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolveEndpointOutcome {
    Endpoint(IrisConfig),
    Rejected(SafeError),
}

impl ResolveEndpointOutcome {
    pub fn terminal_state(&self) -> resolve_endpoint_flow::State {
        match self {
            Self::Endpoint(_) => resolve_endpoint_flow::State::Endpoint,
            Self::Rejected(_) => resolve_endpoint_flow::State::Rejected,
        }
    }
}

/// The single public Iris ResolveEndpoint operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ResolveEndpointTask;

impl ResolveEndpointTask {
    pub fn new() -> Self {
        Self
    }

    pub fn run(&self, input: ResolveEndpointInput) -> ResolveEndpointOutcome {
        let mut state = advance_resolve(
            resolve_endpoint_flow::State::Requested,
            resolve_endpoint_flow::Event::Begin,
        );
        match iris::normalize_base_url(input.base_url) {
            Ok(base_url) => {
                state = advance_resolve(state, resolve_endpoint_flow::Event::Valid);
                let terminal = advance_resolve(state, resolve_endpoint_flow::Event::ReachEndpoint);
                debug_assert_eq!(terminal, resolve_endpoint_flow::State::Endpoint);
                ResolveEndpointOutcome::Endpoint(IrisConfig { base_url })
            }
            Err(error) => {
                state = advance_resolve(state, resolve_endpoint_flow::Event::Invalid);
                let terminal = advance_resolve(state, resolve_endpoint_flow::Event::ReachRejected);
                debug_assert_eq!(terminal, resolve_endpoint_flow::State::Rejected);
                ResolveEndpointOutcome::Rejected(error)
            }
        }
    }
}

/// The single public Iris ReadFees operation handle.
pub struct ReadFeesTask<'a> {
    transport: &'a dyn IrisHttpTransport,
    config: IrisConfig,
}

impl<'a> ReadFeesTask<'a> {
    pub fn new(transport: &'a dyn IrisHttpTransport, config: IrisConfig) -> Self {
        Self { transport, config }
    }

    pub fn run(&self, route: BridgeRoute) -> IrisFeeOutcome {
        let draft = iris::query_fees(self.transport, &self.config, route);
        let terminal = drive_read_fees(draft.class);
        IrisFeeOutcome {
            terminal,
            schedule: draft.schedule,
            error_code: draft.error_code,
            reason: draft.reason,
            retry_after_seconds: draft.retry_after_seconds,
            diagnostic: draft.diagnostic,
        }
    }
}

/// The single public Iris ReadFastAllowance operation handle.
pub struct ReadFastAllowanceTask<'a> {
    transport: &'a dyn IrisHttpTransport,
    config: IrisConfig,
}

impl<'a> ReadFastAllowanceTask<'a> {
    pub fn new(transport: &'a dyn IrisHttpTransport, config: IrisConfig) -> Self {
        Self { transport, config }
    }

    pub fn run(&self) -> IrisAllowanceOutcome {
        let draft = iris::query_fast_allowance(self.transport, &self.config);
        let terminal = drive_read_fast_allowance(draft.class);
        IrisAllowanceOutcome {
            terminal,
            allowance: draft.allowance,
            error_code: draft.error_code,
            reason: draft.reason,
            retry_after_seconds: draft.retry_after_seconds,
            diagnostic: draft.diagnostic,
        }
    }
}

/// The single public Iris ReadAttestation operation handle.
pub struct ReadAttestationTask<'a> {
    transport: &'a dyn IrisHttpTransport,
    config: IrisConfig,
}

impl<'a> ReadAttestationTask<'a> {
    pub fn new(transport: &'a dyn IrisHttpTransport, config: IrisConfig) -> Self {
        Self { transport, config }
    }

    pub fn run(
        &self,
        request: &IrisAttestationRequest,
        observed_at: Timestamp,
        observed_block: Option<u64>,
    ) -> IrisAttestationOutcome {
        let draft = iris::query_attestation(
            self.transport,
            &self.config,
            request,
            observed_at,
            observed_block,
        );
        let terminal = drive_read_attestation(draft.class);
        IrisAttestationOutcome {
            terminal,
            result_class: draft.result_class,
            attestation: draft.attestation,
            error_code: draft.error_code,
            reason: draft.reason,
            retry_after_seconds: draft.retry_after_seconds,
            message_id: draft.message_id,
            raw_message: draft.raw_message,
            reattest_allowed: draft.reattest_allowed,
            no_reburn: draft.no_reburn,
            preserve_progress: draft.preserve_progress,
            next_action: draft.next_action,
            diagnostic: draft.diagnostic,
        }
    }
}

fn advance_quote(
    state: cctp_quote_flow::State,
    event: cctp_quote_flow::Event,
) -> cctp_quote_flow::State {
    state
        .step(event)
        .unwrap_or_else(|| panic!("cctp_quote_flow has no cell from {state:?} on {event:?}"))
}

fn drive_quote_flow(class: quote::QuoteTermsClass) -> cctp_quote_flow::State {
    use quote::QuoteTermsClass as C;
    let mut state = cctp_quote_flow::State::Accepted;
    state = advance_quote(state, cctp_quote_flow::Event::Begin);
    let fee_event = match class {
        C::Terms => cctp_quote_flow::Event::FeeKnown,
        C::FeeUnknown => cctp_quote_flow::Event::FeeAbsent,
        C::InvalidFee => cctp_quote_flow::Event::FeeInvalid,
    };
    state = advance_quote(state, fee_event);
    state = advance_quote(state, cctp_quote_flow::Event::Finalize);
    let reach = match class {
        C::Terms => cctp_quote_flow::Event::ReachTerms,
        C::FeeUnknown => cctp_quote_flow::Event::ReachFeeUnknown,
        C::InvalidFee => cctp_quote_flow::Event::ReachInvalidFee,
    };
    advance_quote(state, reach)
}

fn advance_message(
    state: bind_message_flow::State,
    event: bind_message_flow::Event,
) -> bind_message_flow::State {
    state
        .step(event)
        .unwrap_or_else(|| panic!("bind_message_flow has no cell from {state:?} on {event:?}"))
}

fn advance_resolve(
    state: resolve_endpoint_flow::State,
    event: resolve_endpoint_flow::Event,
) -> resolve_endpoint_flow::State {
    state
        .step(event)
        .unwrap_or_else(|| panic!("resolve_endpoint_flow has no cell from {state:?} on {event:?}"))
}

fn drive_read_fees(class: iris::FeesClass) -> read_fees_flow::State {
    use iris::FeesClass as C;
    use read_fees_flow::{Event, State};
    let state = State::Requested
        .step(Event::Begin)
        .expect("read_fees_flow accepts Begin from Requested");
    let state = state
        .step(Event::ReadDone)
        .expect("read_fees_flow accepts ReadDone while Reading");
    let (reach, expected) = match class {
        C::Schedule => (Event::ReachSchedule, State::Schedule),
        C::RateLimited => (Event::ReachRateLimited, State::RateLimited),
        C::HttpError => (Event::ReachHttpError, State::HttpError),
        C::NonJson => (Event::ReachNonJson, State::NonJson),
        C::ShapeMismatch => (Event::ReachShapeMismatch, State::ShapeMismatch),
        C::TransportError => (Event::ReachTransportError, State::TransportError),
    };
    let terminal = state
        .step(reach)
        .unwrap_or_else(|| panic!("read_fees_flow has no cell from {state:?} on {reach:?}"));
    debug_assert_eq!(terminal, expected);
    terminal
}

fn drive_read_fast_allowance(class: iris::AllowanceClass) -> read_fast_allowance_flow::State {
    use iris::AllowanceClass as C;
    use read_fast_allowance_flow::{Event, State};
    let state = State::Requested
        .step(Event::Begin)
        .expect("read_fast_allowance_flow accepts Begin from Requested");
    let state = state
        .step(Event::ReadDone)
        .expect("read_fast_allowance_flow accepts ReadDone while Reading");
    let (reach, expected) = match class {
        C::Allowance => (Event::ReachAllowance, State::Allowance),
        C::RateLimited => (Event::ReachRateLimited, State::RateLimited),
        C::HttpError => (Event::ReachHttpError, State::HttpError),
        C::NonJson => (Event::ReachNonJson, State::NonJson),
        C::ShapeMismatch => (Event::ReachShapeMismatch, State::ShapeMismatch),
        C::TransportError => (Event::ReachTransportError, State::TransportError),
    };
    let terminal = state.step(reach).unwrap_or_else(|| {
        panic!("read_fast_allowance_flow has no cell from {state:?} on {reach:?}")
    });
    debug_assert_eq!(terminal, expected);
    terminal
}

fn drive_read_attestation(class: iris::AttestationClass) -> read_attestation_flow::State {
    use iris::AttestationClass as C;
    use read_attestation_flow::{Event, State};
    let state = State::Requested
        .step(Event::Begin)
        .expect("read_attestation_flow accepts Begin from Requested");
    let state = state
        .step(Event::ReadDone)
        .expect("read_attestation_flow accepts ReadDone while Reading");
    let (reach, expected) = match class {
        C::Evidence => (Event::ReachEvidence, State::Evidence),
        C::Pending => (Event::ReachPending, State::Pending),
        C::Expired => (Event::ReachExpired, State::Expired),
        C::FastExpired => (Event::ReachFastExpired, State::FastExpired),
        C::RateLimited => (Event::ReachRateLimited, State::RateLimited),
        C::HttpError => (Event::ReachHttpError, State::HttpError),
        C::NonJson => (Event::ReachNonJson, State::NonJson),
        C::ShapeMismatch => (Event::ReachShapeMismatch, State::ShapeMismatch),
        C::TransportError => (Event::ReachTransportError, State::TransportError),
        C::Unavailable => (Event::ReachUnavailable, State::Unavailable),
        C::Refused => (Event::ReachRefused, State::Refused),
    };
    let terminal = state
        .step(reach)
        .unwrap_or_else(|| panic!("read_attestation_flow has no cell from {state:?} on {reach:?}"));
    debug_assert_eq!(terminal, expected);
    terminal
}
