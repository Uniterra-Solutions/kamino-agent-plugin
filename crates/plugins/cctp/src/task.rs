//! CCTP V2 plugin task machines and declared public input/answer types.
//!
//! The plugin exposes four small task handles: protocol/route precheck, quote
//! computation, burn-message binding/proof checks and Iris attestation queries
//! over an injected HTTP transport. It never builds or signs transactions,
//! never broadcasts, never reads a clock directly and never depends on another
//! plugin.

use std::fmt;

use uniclaviger_data::bridge::{
    BridgeChain, BridgeFieldReason, BridgeMode, BridgeRoute, CctpDomain, Fact, IrisAttestation,
    MessageId, NativeUsdcAsset, UnknownReason, UsdcAmount, UsdcFee,
};
use uniclaviger_data::shapes::{SafeError, SafeErrorCode, Timestamp};
use uniclaviger_kernel::machine;

use crate::constants;
use crate::iris;
use crate::message;
use crate::quote;

machine! {
    /// Standard/Fast quote state machine: route check, fee resolution,
    /// allowance gate, bound computation and terminal quote class.
    pub cctp_quote_flow {
        initial: Accepted;
        states { Accepted, CheckingRoute, ResolvingFee, ComputingBounds, CheckingAllowance, Finalizing }
        terminal {
            Quoted, Refused, FeeUnknown, FastAllowanceInsufficient, ReQuoteRequired
        }
        events {
            Begin, RouteAllowed,
            StandardFee, FastFeeKnown, FastFeeUnknown,
            StandardBoundsValid, BoundsValid, BoundsInvalid, FeeBoundInvalid,
            NetNotPositive, AllowanceSufficient, AllowanceInsufficient,
            AllowanceUnknown, Finalize, ReachQuoted, ReachRefused,
            ReachFeeUnknown, ReachFastAllowanceInsufficient, ReachReQuoteRequired
        }
        open { Accepted, CheckingRoute, ResolvingFee, ComputingBounds, CheckingAllowance, Finalizing }
        transitions {
            Accepted {
                Begin => CheckingRoute,
            }
            CheckingRoute {
                RouteAllowed => ResolvingFee,
            }
            ResolvingFee {
                StandardFee => ComputingBounds,
                FastFeeKnown => ComputingBounds,
                FastFeeUnknown => Finalizing,
            }
            ComputingBounds {
                StandardBoundsValid => Finalizing,
                BoundsValid => CheckingAllowance,
                BoundsInvalid => Finalizing,
                FeeBoundInvalid => Finalizing,
                NetNotPositive => Finalizing,
            }
            CheckingAllowance {
                AllowanceSufficient => Finalizing,
                AllowanceInsufficient => Finalizing,
                AllowanceUnknown => Finalizing,
            }
            Finalizing {
                Finalize => Finalizing,
                ReachQuoted => Quoted,
                ReachRefused => Refused,
                ReachFeeUnknown => FeeUnknown,
                ReachFastAllowanceInsufficient => FastAllowanceInsufficient,
                ReachReQuoteRequired => ReQuoteRequired,
            }
        }
    }
}

machine! {
    /// Burn message decode and binding state machine.
    pub cctp_message_flow {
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
        open { Accepted, Decoding, CheckingHeader, CheckingBody, Binding, Finalizing }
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
    }
}

machine! {
    /// Iris attestation query and classification state machine.
    pub iris_attestation_flow {
        initial: Accepted;
        states { Accepted, Requesting, DecodingResponse, Classifying, Finalizing }
        terminal {
            Pending, Ready, Expired, FastExpired, RateLimited, Unavailable, Refused
        }
        events {
            Begin, RequestInvalid, RequestSent, ResponseReceived, Classified,
            Finalize, ReachPending, ReachReady, ReachExpired, ReachFastExpired,
            ReachRateLimited, ReachUnavailable, ReachRefused
        }
        open { Accepted, Requesting, DecodingResponse, Classifying, Finalizing }
        transitions {
            Accepted {
                Begin => Requesting,
                RequestInvalid => Finalizing,
            }
            Requesting {
                RequestSent => DecodingResponse,
            }
            DecodingResponse {
                ResponseReceived => Classifying,
            }
            Classifying {
                Classified => Finalizing,
            }
            Finalizing {
                Finalize => Finalizing,
                ReachPending => Pending,
                ReachReady => Ready,
                ReachExpired => Expired,
                ReachFastExpired => FastExpired,
                ReachRateLimited => RateLimited,
                ReachUnavailable => Unavailable,
                ReachRefused => Refused,
            }
        }
    }
}

/// Fixed CCTP plugin error/reason codes. Strings match the frozen fixture
/// reason codes where one exists; every negative path is fail-closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CctpErrorCode {
    InvalidInput,
    UnsupportedRoute,
    UnsupportedNetwork,
    WrongDomain,
    WrongAsset,
    WrongRecipient,
    AmountMismatch,
    InvalidAmount,
    AmountZero,
    AmountNegative,
    AmountOverPrecision,
    AmountAboveLimit,
    InvalidFee,
    NetNotPositive,
    UnsupportedHookData,
    UnsupportedMessageVersion,
    UnexpectedSender,
    InvalidLength,
    InvalidHex,
    MessageMismatch,
    ProtocolFeeUnknown,
    FeeBoundBelowQuotedFee,
    FastAllowanceInsufficient,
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
            CctpErrorCode::UnsupportedRoute => "UnsupportedRoute",
            CctpErrorCode::UnsupportedNetwork => "UnsupportedNetwork",
            CctpErrorCode::WrongDomain => "WrongDomain",
            CctpErrorCode::WrongAsset => "WrongAsset",
            CctpErrorCode::WrongRecipient => "WrongRecipient",
            CctpErrorCode::AmountMismatch => "AmountMismatch",
            CctpErrorCode::InvalidAmount => "InvalidAmount",
            CctpErrorCode::AmountZero => "AmountZero",
            CctpErrorCode::AmountNegative => "AmountNegative",
            CctpErrorCode::AmountOverPrecision => "AmountOverPrecision",
            CctpErrorCode::AmountAboveLimit => "AmountAboveLimit",
            CctpErrorCode::InvalidFee => "InvalidFee",
            CctpErrorCode::NetNotPositive => "NetNotPositive",
            CctpErrorCode::UnsupportedHookData => "UnsupportedHookData",
            CctpErrorCode::UnsupportedMessageVersion => "UnsupportedMessageVersion",
            CctpErrorCode::UnexpectedSender => "UnexpectedSender",
            CctpErrorCode::InvalidLength => "InvalidLength",
            CctpErrorCode::InvalidHex => "InvalidHex",
            CctpErrorCode::MessageMismatch => "MessageMismatch",
            CctpErrorCode::ProtocolFeeUnknown => "ProtocolFeeUnknown",
            CctpErrorCode::FeeBoundBelowQuotedFee => "FeeBoundBelowQuotedFee",
            CctpErrorCode::FastAllowanceInsufficient => "FastAllowanceInsufficient",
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

/// Route/domain allowlist answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CctpRouteOutcome {
    pub accepted: bool,
    pub route: Option<BridgeRoute>,
    pub source_domain: Option<CctpDomain>,
    pub destination_domain: Option<CctpDomain>,
    pub error_code: Option<CctpErrorCode>,
}

/// Checked textual USDC amount answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CctpAmountOutcome {
    pub amount: Option<UsdcAmount>,
    pub base_units: Option<u64>,
    pub error_code: Option<CctpErrorCode>,
    pub missing_reason: Option<String>,
}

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

/// Input for one Standard/Fast CCTP protocol quote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CctpQuoteInput {
    pub route: BridgeRoute,
    pub amount: UsdcAmount,
    pub mode: BridgeMode,
    pub fee_bps: Fact<CctpFeeBps>,
    pub fast_allowance: Fact<CctpUsdcAllowance>,
    pub fee_cap: Option<UsdcFee>,
    pub quoted_at: Timestamp,
}

/// Terminal quote result classes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CctpQuoteResultClass {
    Quoted,
    Refused,
    FeeUnknown,
    FastAllowanceInsufficient,
    ReQuoteRequired,
}

impl CctpQuoteResultClass {
    pub fn terminal_state(self) -> cctp_quote_flow::State {
        match self {
            Self::Quoted => cctp_quote_flow::State::Quoted,
            Self::Refused => cctp_quote_flow::State::Refused,
            Self::FeeUnknown => cctp_quote_flow::State::FeeUnknown,
            Self::FastAllowanceInsufficient => cctp_quote_flow::State::FastAllowanceInsufficient,
            Self::ReQuoteRequired => cctp_quote_flow::State::ReQuoteRequired,
        }
    }

    pub fn from_terminal(state: cctp_quote_flow::State) -> Option<Self> {
        match state {
            cctp_quote_flow::State::Quoted => Some(Self::Quoted),
            cctp_quote_flow::State::Refused => Some(Self::Refused),
            cctp_quote_flow::State::FeeUnknown => Some(Self::FeeUnknown),
            cctp_quote_flow::State::FastAllowanceInsufficient => {
                Some(Self::FastAllowanceInsufficient)
            }
            cctp_quote_flow::State::ReQuoteRequired => Some(Self::ReQuoteRequired),
            _ => None,
        }
    }
}

/// Internal transfer shape from quote computation to the public outcome.
pub(crate) struct CctpQuoteOutcomeFields {
    pub(crate) result_class: CctpQuoteResultClass,
    pub(crate) route: BridgeRoute,
    pub(crate) amount: UsdcAmount,
    pub(crate) mode: BridgeMode,
    pub(crate) requested_mode: BridgeMode,
    pub(crate) protocol_fee: Fact<UsdcFee>,
    pub(crate) fee_bps: Option<CctpFeeBps>,
    pub(crate) fee_bound: Option<UsdcFee>,
    pub(crate) protocol_fee_base_units: Option<u64>,
    pub(crate) fee_bound_base_units: Option<u64>,
    pub(crate) max_debit_base_units: Option<u64>,
    pub(crate) min_received_base_units: Option<u64>,
    pub(crate) net_received_base_units: Option<u64>,
    pub(crate) quoted_at: Timestamp,
    pub(crate) error_code: Option<CctpErrorCode>,
    pub(crate) missing_reasons: Vec<BridgeFieldReason>,
    pub(crate) alternatives: Vec<String>,
    pub(crate) re_quote_allowed: bool,
    pub(crate) mode_result: Option<CctpModeResult>,
}

/// Complete Standard/Fast quote outcome with every numeric field separated
/// from unknown facts; missing values are never filled with zero.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CctpQuoteOutcome {
    pub terminal: cctp_quote_flow::State,
    pub result_class: CctpQuoteResultClass,
    pub route: BridgeRoute,
    pub amount: UsdcAmount,
    pub mode: BridgeMode,
    pub requested_mode: BridgeMode,
    pub protocol_fee: Fact<UsdcFee>,
    pub fee_bps: Option<CctpFeeBps>,
    pub fee_bound: Option<UsdcFee>,
    pub protocol_fee_base_units: Option<u64>,
    pub fee_bound_base_units: Option<u64>,
    pub max_debit_base_units: Option<u64>,
    pub min_received_base_units: Option<u64>,
    pub net_received_base_units: Option<u64>,
    pub quoted_at: Timestamp,
    pub error_code: Option<CctpErrorCode>,
    pub missing_reasons: Vec<BridgeFieldReason>,
    pub alternatives: Vec<String>,
    pub re_quote_allowed: bool,
    pub mode_result: Option<CctpModeResult>,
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
    pub message_id: MessageId,
    pub expiration_block: u64,
    pub max_fee: UsdcFee,
    pub fee_executed: UsdcFee,
    pub requested_mode: BridgeMode,
    pub actual_mode: BridgeMode,
    pub mode_result: CctpModeResult,
}

/// Burn message decode/binding result classes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CctpMessageResultClass {
    Accepted,
    Rejected,
}

impl CctpMessageResultClass {
    pub fn terminal_state(self) -> cctp_message_flow::State {
        match self {
            Self::Accepted => cctp_message_flow::State::Decoded,
            Self::Rejected => cctp_message_flow::State::Rejected,
        }
    }

    pub fn from_terminal(state: cctp_message_flow::State) -> Option<Self> {
        match state {
            cctp_message_flow::State::Decoded => Some(Self::Accepted),
            cctp_message_flow::State::Rejected => Some(Self::Rejected),
            _ => None,
        }
    }
}

/// Burn message decode/binding outcome.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BurnMessageOutcome {
    pub terminal: cctp_message_flow::State,
    pub result_class: CctpMessageResultClass,
    pub message: Option<DecodedBurnMessage>,
    pub error_code: Option<CctpErrorCode>,
    pub reason: Option<String>,
}

/// Proof binding outcome for one proof against the claimed message id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProofOutcome {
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
    pub fn new(base_url: impl Into<String>) -> Result<Self, SafeError> {
        let base_url = base_url.into();
        let trimmed = base_url.trim_end_matches('/');
        if trimmed.is_empty()
            || trimmed.len() > 2048
            || trimmed.chars().any(char::is_whitespace)
            || !(trimmed.starts_with("http://") || trimmed.starts_with("https://"))
        {
            return Err(SafeError::new(
                SafeErrorCode::InvalidInput,
                "invalid Iris endpoint",
            ));
        }
        Ok(Self {
            base_url: trimmed.to_string(),
        })
    }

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
    pub schedule: Option<IrisFeeSchedule>,
    pub error_code: Option<CctpErrorCode>,
    pub reason: Option<UnknownReason>,
    pub retry_after_seconds: Option<u64>,
    pub diagnostic: Option<IrisDiagnostic>,
}

/// Iris Fast allowance query outcome.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IrisAllowanceOutcome {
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

impl IrisAttestationResultClass {
    pub fn terminal_state(self) -> iris_attestation_flow::State {
        match self {
            Self::Pending => iris_attestation_flow::State::Pending,
            Self::Ready => iris_attestation_flow::State::Ready,
            Self::Expired => iris_attestation_flow::State::Expired,
            Self::FastExpired => iris_attestation_flow::State::FastExpired,
            Self::RateLimited => iris_attestation_flow::State::RateLimited,
            Self::Unavailable => iris_attestation_flow::State::Unavailable,
            Self::Refused => iris_attestation_flow::State::Refused,
        }
    }

    pub fn from_terminal(state: iris_attestation_flow::State) -> Option<Self> {
        match state {
            iris_attestation_flow::State::Pending => Some(Self::Pending),
            iris_attestation_flow::State::Ready => Some(Self::Ready),
            iris_attestation_flow::State::Expired => Some(Self::Expired),
            iris_attestation_flow::State::FastExpired => Some(Self::FastExpired),
            iris_attestation_flow::State::RateLimited => Some(Self::RateLimited),
            iris_attestation_flow::State::Unavailable => Some(Self::Unavailable),
            iris_attestation_flow::State::Refused => Some(Self::Refused),
            _ => None,
        }
    }
}

/// Internal transfer shape from Iris query to public outcome.
pub(crate) struct IrisAttestationOutcomeFields {
    pub(crate) result_class: IrisAttestationResultClass,
    pub(crate) attestation: Option<IrisAttestation>,
    pub(crate) error_code: Option<CctpErrorCode>,
    pub(crate) reason: Option<UnknownReason>,
    pub(crate) retry_after_seconds: Option<u64>,
    pub(crate) message_id: Option<MessageId>,
    pub(crate) raw_message: Option<Vec<u8>>,
    pub(crate) reattest_allowed: bool,
    pub(crate) no_reburn: bool,
    pub(crate) preserve_progress: bool,
    pub(crate) next_action: Option<String>,
    pub(crate) request_invalid: bool,
    pub(crate) diagnostic: Option<IrisDiagnostic>,
}

/// Iris attestation query outcome preserving last-known progress.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IrisAttestationOutcome {
    pub terminal: iris_attestation_flow::State,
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

/// Protocol constants, route/domain allowlist and burn-amount precheck task.
#[derive(Debug, Clone, Copy, Default)]
pub struct CctpProtocolTask;

impl CctpProtocolTask {
    pub fn new() -> Self {
        Self
    }

    pub fn route(&self, source: BridgeChain, destination: BridgeChain) -> CctpRouteOutcome {
        match constants::route_result(source, destination) {
            Some(route) => CctpRouteOutcome {
                accepted: true,
                route: Some(route),
                source_domain: Some(route.source_domain()),
                destination_domain: Some(route.destination_domain()),
                error_code: None,
            },
            None => CctpRouteOutcome {
                accepted: false,
                route: None,
                source_domain: None,
                destination_domain: None,
                error_code: Some(CctpErrorCode::UnsupportedRoute),
            },
        }
    }

    pub fn native_usdc(&self, chain: BridgeChain) -> NativeUsdcAsset {
        constants::native_usdc(chain)
    }

    pub fn check_amount(&self, text: &str) -> CctpAmountOutcome {
        quote::check_amount_outcome(text)
    }
}

/// Standard/Fast quote and post-submit mode result task.
#[derive(Debug, Clone, Copy, Default)]
pub struct CctpQuoteTask;

impl CctpQuoteTask {
    pub fn new() -> Self {
        Self
    }

    pub fn quote(&self, input: &CctpQuoteInput) -> CctpQuoteOutcome {
        let fields = quote::draft_to_fields(quote::compute_quote(input));
        let terminal = drive_quote_flow(input.mode, fields.result_class, fields.error_code);
        CctpQuoteOutcome {
            terminal,
            result_class: fields.result_class,
            route: fields.route,
            amount: fields.amount,
            mode: fields.mode,
            requested_mode: fields.requested_mode,
            protocol_fee: fields.protocol_fee,
            fee_bps: fields.fee_bps,
            fee_bound: fields.fee_bound,
            protocol_fee_base_units: fields.protocol_fee_base_units,
            fee_bound_base_units: fields.fee_bound_base_units,
            max_debit_base_units: fields.max_debit_base_units,
            min_received_base_units: fields.min_received_base_units,
            net_received_base_units: fields.net_received_base_units,
            quoted_at: fields.quoted_at,
            error_code: fields.error_code,
            missing_reasons: fields.missing_reasons,
            alternatives: fields.alternatives,
            re_quote_allowed: fields.re_quote_allowed,
            mode_result: fields.mode_result,
        }
    }

    pub fn mode_result(&self, input: &CctpModeInput) -> CctpModeOutcome {
        quote::compute_mode_result(input)
    }
}

/// Burn message decode/binding and proof verification task.
#[derive(Debug, Clone, Copy, Default)]
pub struct CctpMessageTask;

impl CctpMessageTask {
    pub fn new() -> Self {
        Self
    }

    pub fn decode_and_bind(
        &self,
        raw_message: &[u8],
        expected: &BurnMessageExpectation,
    ) -> BurnMessageOutcome {
        let mut state = cctp_message_flow::State::Accepted;
        state = advance_message(state, cctp_message_flow::Event::Begin);
        match message::decode_and_bind(raw_message, expected) {
            Ok(decoded) => {
                state = advance_message(state, cctp_message_flow::Event::DecodeOk);
                state = advance_message(state, cctp_message_flow::Event::HeaderOk);
                state = advance_message(state, cctp_message_flow::Event::BodyOk);
                state = advance_message(state, cctp_message_flow::Event::BindingOk);
                state = advance_message(state, cctp_message_flow::Event::Finalize);
                state = advance_message(state, cctp_message_flow::Event::ReachDecoded);
                BurnMessageOutcome {
                    terminal: state,
                    result_class: CctpMessageResultClass::Accepted,
                    message: Some(decoded),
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
                        state = advance_message(state, cctp_message_flow::Event::DecodeFailed);
                    }
                    CctpErrorCode::WrongDomain
                    | CctpErrorCode::UnexpectedSender
                    | CctpErrorCode::WrongAsset => {
                        state = advance_message(state, cctp_message_flow::Event::DecodeOk);
                        state = advance_message(state, cctp_message_flow::Event::HeaderFailed);
                    }
                    CctpErrorCode::WrongRecipient
                    | CctpErrorCode::AmountMismatch
                    | CctpErrorCode::InvalidFee
                    | CctpErrorCode::NetNotPositive => {
                        state = advance_message(state, cctp_message_flow::Event::DecodeOk);
                        state = advance_message(state, cctp_message_flow::Event::HeaderOk);
                        state = advance_message(state, cctp_message_flow::Event::BodyFailed);
                    }
                    _ => {
                        state = advance_message(state, cctp_message_flow::Event::DecodeOk);
                        state = advance_message(state, cctp_message_flow::Event::HeaderOk);
                        state = advance_message(state, cctp_message_flow::Event::BodyOk);
                        state = advance_message(state, cctp_message_flow::Event::BindingFailed);
                    }
                }
                state = advance_message(state, cctp_message_flow::Event::Finalize);
                state = advance_message(state, cctp_message_flow::Event::ReachRejected);
                BurnMessageOutcome {
                    terminal: state,
                    result_class: CctpMessageResultClass::Rejected,
                    message: None,
                    error_code: Some(code),
                    reason: Some(code.as_str().to_string()),
                }
            }
        }
    }

    pub fn verify_proof(
        &self,
        raw_message: &[u8],
        expected_message_id: MessageId,
        attestation: &[u8],
    ) -> ProofOutcome {
        message::verify_proof(raw_message, expected_message_id, attestation)
    }
}

/// Iris attestation/fee/allowance query task over an injected HTTP transport.
pub struct IrisAttestationTask<'a> {
    transport: &'a dyn IrisHttpTransport,
    config: IrisConfig,
}

impl<'a> IrisAttestationTask<'a> {
    pub fn new(transport: &'a dyn IrisHttpTransport, config: IrisConfig) -> Self {
        Self { transport, config }
    }

    pub fn query_fees(&self, route: BridgeRoute) -> IrisFeeOutcome {
        iris::query_fees(self.transport, &self.config, route)
    }

    pub fn query_fast_allowance(&self) -> IrisAllowanceOutcome {
        iris::query_fast_allowance(self.transport, &self.config)
    }

    pub fn query_attestation(
        &self,
        request: &IrisAttestationRequest,
        observed_at: Timestamp,
        observed_block: Option<u64>,
    ) -> IrisAttestationOutcome {
        let fields = iris::draft_to_fields(iris::query_attestation(
            self.transport,
            &self.config,
            request,
            observed_at,
            observed_block,
        ));
        let terminal = drive_iris_flow(fields.result_class, fields.request_invalid);
        IrisAttestationOutcome {
            terminal,
            result_class: fields.result_class,
            attestation: fields.attestation,
            error_code: fields.error_code,
            reason: fields.reason,
            retry_after_seconds: fields.retry_after_seconds,
            message_id: fields.message_id,
            raw_message: fields.raw_message,
            reattest_allowed: fields.reattest_allowed,
            no_reburn: fields.no_reburn,
            preserve_progress: fields.preserve_progress,
            next_action: fields.next_action,
            diagnostic: fields.diagnostic,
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

fn drive_quote_flow(
    mode: BridgeMode,
    result_class: CctpQuoteResultClass,
    error_code: Option<CctpErrorCode>,
) -> cctp_quote_flow::State {
    let mut state = cctp_quote_flow::State::Accepted;
    state = advance_quote(state, cctp_quote_flow::Event::Begin);
    state = advance_quote(state, cctp_quote_flow::Event::RouteAllowed);
    if mode == BridgeMode::Standard {
        state = advance_quote(state, cctp_quote_flow::Event::StandardFee);
        if result_class == CctpQuoteResultClass::Quoted {
            state = advance_quote(state, cctp_quote_flow::Event::StandardBoundsValid);
        } else {
            state = advance_quote(state, cctp_quote_flow::Event::BoundsInvalid);
        }
    } else if result_class == CctpQuoteResultClass::FeeUnknown {
        state = advance_quote(state, cctp_quote_flow::Event::FastFeeUnknown);
    } else {
        state = advance_quote(state, cctp_quote_flow::Event::FastFeeKnown);
        match result_class {
            CctpQuoteResultClass::Quoted
            | CctpQuoteResultClass::FastAllowanceInsufficient
            | CctpQuoteResultClass::ReQuoteRequired => {
                state = advance_quote(state, cctp_quote_flow::Event::BoundsValid);
                state = match result_class {
                    CctpQuoteResultClass::Quoted => {
                        advance_quote(state, cctp_quote_flow::Event::AllowanceSufficient)
                    }
                    CctpQuoteResultClass::FastAllowanceInsufficient => {
                        advance_quote(state, cctp_quote_flow::Event::AllowanceInsufficient)
                    }
                    _ => advance_quote(state, cctp_quote_flow::Event::AllowanceUnknown),
                };
            }
            CctpQuoteResultClass::Refused => {
                let event = match error_code {
                    Some(CctpErrorCode::NetNotPositive) => cctp_quote_flow::Event::NetNotPositive,
                    Some(CctpErrorCode::FeeBoundBelowQuotedFee) => {
                        cctp_quote_flow::Event::FeeBoundInvalid
                    }
                    _ => cctp_quote_flow::Event::BoundsInvalid,
                };
                state = advance_quote(state, event);
            }
            CctpQuoteResultClass::FeeUnknown => unreachable!(),
        }
    }
    state = advance_quote(state, cctp_quote_flow::Event::Finalize);
    let reach = match result_class {
        CctpQuoteResultClass::Quoted => cctp_quote_flow::Event::ReachQuoted,
        CctpQuoteResultClass::Refused => cctp_quote_flow::Event::ReachRefused,
        CctpQuoteResultClass::FeeUnknown => cctp_quote_flow::Event::ReachFeeUnknown,
        CctpQuoteResultClass::FastAllowanceInsufficient => {
            cctp_quote_flow::Event::ReachFastAllowanceInsufficient
        }
        CctpQuoteResultClass::ReQuoteRequired => cctp_quote_flow::Event::ReachReQuoteRequired,
    };
    let terminal = advance_quote(state, reach);
    debug_assert_eq!(terminal, result_class.terminal_state());
    terminal
}

fn advance_message(
    state: cctp_message_flow::State,
    event: cctp_message_flow::Event,
) -> cctp_message_flow::State {
    state
        .step(event)
        .unwrap_or_else(|| panic!("cctp_message_flow has no cell from {state:?} on {event:?}"))
}

fn drive_iris_flow(
    result_class: IrisAttestationResultClass,
    request_invalid: bool,
) -> iris_attestation_flow::State {
    let advance = |state: iris_attestation_flow::State, event: iris_attestation_flow::Event| {
        state.step(event).unwrap_or_else(|| {
            panic!("iris_attestation_flow has no cell from {state:?} on {event:?}")
        })
    };
    let mut state = iris_attestation_flow::State::Accepted;
    if request_invalid {
        state = advance(state, iris_attestation_flow::Event::RequestInvalid);
    } else {
        state = advance(state, iris_attestation_flow::Event::Begin);
        state = advance(state, iris_attestation_flow::Event::RequestSent);
        state = advance(state, iris_attestation_flow::Event::ResponseReceived);
        state = advance(state, iris_attestation_flow::Event::Classified);
    }
    state = advance(state, iris_attestation_flow::Event::Finalize);
    let reach = match result_class {
        IrisAttestationResultClass::Pending => iris_attestation_flow::Event::ReachPending,
        IrisAttestationResultClass::Ready => iris_attestation_flow::Event::ReachReady,
        IrisAttestationResultClass::Expired => iris_attestation_flow::Event::ReachExpired,
        IrisAttestationResultClass::FastExpired => iris_attestation_flow::Event::ReachFastExpired,
        IrisAttestationResultClass::RateLimited => iris_attestation_flow::Event::ReachRateLimited,
        IrisAttestationResultClass::Unavailable => iris_attestation_flow::Event::ReachUnavailable,
        IrisAttestationResultClass::Refused => iris_attestation_flow::Event::ReachRefused,
    };
    let terminal = advance(state, reach);
    debug_assert_eq!(terminal, result_class.terminal_state());
    terminal
}
