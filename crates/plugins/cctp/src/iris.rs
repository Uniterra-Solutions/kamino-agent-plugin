//! Public Iris attestation query and classification over an injected HTTP
//! transport. This module never opens a socket or reads a clock directly; the
//! Host supplies the transport, base URL, observation timestamp and block.

use serde_json::Value;
use uniclaviger_data::bridge::{
    BRIDGE_DIAGNOSTIC_MAX_MESSAGE_CHARS, BridgeMode, BridgeRoute,
    BridgeSimulationDiagnosticCategory, BridgeSimulationDiagnostics, IrisAttestation,
    IrisAttestationStatus, MAX_BRIDGE_ATTESTATION_BYTES, MessageId, UnknownReason,
    UnknownReasonCode,
};
use uniclaviger_data::shapes::{SafeError, SafeErrorCode, Timestamp};

use crate::message;
use crate::task::{
    CctpErrorCode, CctpFeeBps, CctpUsdcAllowance, IrisAttestationRequest,
    IrisAttestationResultClass, IrisConfig, IrisDiagnostic, IrisFailureCategory, IrisFeeSchedule,
    IrisHttpRequest, IrisHttpResponse, IrisHttpTransport, IrisTransportError,
};

fn reason(code: UnknownReasonCode, message: &str) -> UnknownReason {
    UnknownReason::new(code, message).expect("static unknown reason text is valid")
}

/// Single owner of Iris base-endpoint format validation. The CLI grammar
/// selects `--iris-url`, then the environment value, then the public default;
/// this adapter validates the one received endpoint and stores its normalized
/// base URL without any fallback or alternate source.
pub(crate) fn normalize_base_url(base_url: String) -> Result<String, SafeError> {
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
    Ok(trimmed.to_string())
}

fn sanitize_diagnostic_text(raw: &str, max_chars: usize) -> Option<String> {
    let mut out = String::new();
    let mut pending_space = false;
    for token in raw.split_whitespace() {
        let lower = token.to_ascii_lowercase();
        let sensitive = token.contains("://")
            || token.contains('@')
            || token.contains('?')
            || token.contains('&')
            || token.contains('=')
            || lower.contains("authorization")
            || lower.contains("bearer");
        let token = if sensitive { "[redacted]" } else { token };
        if pending_space && !out.is_empty() {
            out.push(' ');
        }
        pending_space = false;
        if out.chars().count() >= max_chars {
            break;
        }
        let remaining = max_chars - out.chars().count();
        let piece: String = token
            .chars()
            .filter(|ch| !ch.is_control())
            .take(remaining)
            .collect();
        if !piece.is_empty() {
            out.push_str(&piece);
            pending_space = true;
        }
    }
    let trimmed = out.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// Project one Iris diagnostic into the bounded `bridge-output/v1` diagnostic
/// contract. Classification and bounding stay here in the Iris adapter; Host
/// carries the projected value without rewriting categories or messages.
pub(crate) fn diagnostic_to_bridge(
    diagnostic: &IrisDiagnostic,
) -> Option<BridgeSimulationDiagnostics> {
    use BridgeSimulationDiagnosticCategory as C;
    let category = match diagnostic.category {
        IrisFailureCategory::TransportTimeout | IrisFailureCategory::TransportUnavailable => {
            C::IrisTransportError
        }
        IrisFailureCategory::HttpError => C::IrisHttpError,
        IrisFailureCategory::NonJsonResponse => C::IrisNonJsonResponse,
        IrisFailureCategory::ShapeMismatch => C::IrisShapeMismatch,
    };
    let message = diagnostic
        .message
        .as_deref()
        .and_then(|text| sanitize_diagnostic_text(text, BRIDGE_DIAGNOSTIC_MAX_MESSAGE_CHARS));
    let diagnostics =
        BridgeSimulationDiagnostics::new(category, None, message, Vec::new(), None).ok()?;
    Some(match diagnostic.http_status {
        Some(status) => diagnostics.with_http_status(status),
        None => diagnostics,
    })
}

enum ParsedBody<T> {
    Valid(T),
    NonJson,
    ShapeMismatch,
}

/// Private answer classes for the four Iris adapter operations. The task
/// machines in `task.rs` map these to their declared terminal states.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FeesClass {
    Schedule,
    RateLimited,
    HttpError,
    NonJson,
    ShapeMismatch,
    TransportError,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AllowanceClass {
    Allowance,
    RateLimited,
    HttpError,
    NonJson,
    ShapeMismatch,
    TransportError,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AttestationClass {
    Evidence,
    Pending,
    Expired,
    FastExpired,
    RateLimited,
    HttpError,
    NonJson,
    ShapeMismatch,
    TransportError,
    Unavailable,
    Refused,
}

pub(crate) struct FeesDraft {
    pub(crate) class: FeesClass,
    pub(crate) schedule: Option<IrisFeeSchedule>,
    pub(crate) error_code: Option<CctpErrorCode>,
    pub(crate) reason: Option<UnknownReason>,
    pub(crate) retry_after_seconds: Option<u64>,
    pub(crate) diagnostic: Option<IrisDiagnostic>,
}

pub(crate) struct AllowanceDraft {
    pub(crate) class: AllowanceClass,
    pub(crate) allowance: Option<CctpUsdcAllowance>,
    pub(crate) error_code: Option<CctpErrorCode>,
    pub(crate) reason: Option<UnknownReason>,
    pub(crate) retry_after_seconds: Option<u64>,
    pub(crate) diagnostic: Option<IrisDiagnostic>,
}

fn transport_diagnostic(error: IrisTransportError) -> IrisDiagnostic {
    match error {
        IrisTransportError::Timeout => IrisDiagnostic {
            category: IrisFailureCategory::TransportTimeout,
            http_status: None,
            message: Some("Iris transport request timed out".to_string()),
        },
        IrisTransportError::ConnectionFailed | IrisTransportError::ConnectionReset => {
            IrisDiagnostic {
                category: IrisFailureCategory::TransportUnavailable,
                http_status: None,
                message: Some("Iris transport connection failed".to_string()),
            }
        }
    }
}

fn http_error_message(status: u16, body: &str) -> String {
    let trimmed = body.trim();
    let detail = if let Some(rest) = trimmed.strip_prefix("error code:") {
        let code = rest.trim();
        if !code.is_empty() && code.len() <= 8 && code.bytes().all(|byte| byte.is_ascii_digit()) {
            Some(format!("error code: {code}"))
        } else {
            None
        }
    } else if trimmed.starts_with('<') {
        Some("HTML body".to_string())
    } else {
        None
    };
    match detail {
        Some(detail) => format!("Iris HTTP {status} {detail}"),
        None => format!("Iris HTTP {status} response"),
    }
}

fn http_error_diagnostic(status: u16, body: &str) -> IrisDiagnostic {
    IrisDiagnostic {
        category: IrisFailureCategory::HttpError,
        http_status: Some(status),
        message: Some(http_error_message(status, body)),
    }
}

fn non_json_diagnostic(status: u16, response: &IrisHttpResponse) -> IrisDiagnostic {
    let kind = response
        .content_type
        .as_deref()
        .and_then(|value| value.split(';').next())
        .map(|value| value.trim().to_ascii_lowercase())
        .filter(|value| value == "text/html" || value == "application/xhtml+xml")
        .map(|_| "HTML")
        .unwrap_or("non-JSON");
    IrisDiagnostic {
        category: IrisFailureCategory::NonJsonResponse,
        http_status: Some(status),
        message: Some(format!("Iris HTTP {status} {kind} response")),
    }
}

fn shape_diagnostic(status: u16) -> IrisDiagnostic {
    IrisDiagnostic {
        category: IrisFailureCategory::ShapeMismatch,
        http_status: Some(status),
        message: Some(format!("Iris HTTP {status} JSON shape mismatch")),
    }
}

fn valid_transaction_reference(text: &str) -> bool {
    if text.is_empty()
        || text.len() > 200
        || text.chars().any(char::is_whitespace)
        || text.chars().any(char::is_control)
    {
        return false;
    }
    if let Some(hex) = text.strip_prefix("0x") {
        return hex.len() == 64 && hex.bytes().all(|byte| byte.is_ascii_hexdigit());
    }
    text.len() >= 32 && text.len() <= 100 && text.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

fn get(
    transport: &dyn IrisHttpTransport,
    url: String,
) -> Result<IrisHttpResponse, IrisTransportError> {
    transport.get(&IrisHttpRequest::get(url))
}

fn fee_url(config: &IrisConfig, route: BridgeRoute) -> String {
    format!(
        "{}/v2/burn/USDC/fees/{}/{}",
        config.base_url().trim_end_matches('/'),
        route.source_domain().get(),
        route.destination_domain().get()
    )
}

fn allowance_url(config: &IrisConfig) -> String {
    format!(
        "{}/v2/fastBurn/USDC/allowance",
        config.base_url().trim_end_matches('/')
    )
}

fn messages_url(config: &IrisConfig, request: &IrisAttestationRequest) -> String {
    format!(
        "{}/v2/messages/{}?transactionHash={}",
        config.base_url().trim_end_matches('/'),
        request.source_domain.get(),
        request.transaction_hash
    )
}

fn parse_fee_schedule_value(value: &Value) -> Option<IrisFeeSchedule> {
    let entries = value.as_array()?;
    let mut fast = None;
    let mut standard = None;
    for entry in entries {
        let threshold = entry.get("finalityThreshold")?.as_u64()? as u32;
        let minimum_fee = entry.get("minimumFee")?;
        let text = match minimum_fee {
            Value::String(text) => text.clone(),
            Value::Number(number) => number.to_string(),
            _ => return None,
        };
        let bps = CctpFeeBps::parse(&text).ok()?;
        match threshold {
            1000 => fast = Some(bps),
            2000 => standard = Some(bps),
            _ => return None,
        }
    }
    Some(IrisFeeSchedule {
        fast_fee_bps: fast?,
        standard_fee_bps: standard?,
    })
}

fn parse_fee_schedule(body: &str) -> ParsedBody<IrisFeeSchedule> {
    let Ok(value) = serde_json::from_str::<Value>(body) else {
        return ParsedBody::NonJson;
    };
    match parse_fee_schedule_value(&value) {
        Some(schedule) => ParsedBody::Valid(schedule),
        None => ParsedBody::ShapeMismatch,
    }
}

fn parse_allowance_value(value: &Value) -> Option<CctpUsdcAllowance> {
    let allowance = value.get("allowance")?;
    let text = match allowance {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        _ => return None,
    };
    CctpUsdcAllowance::parse_decimal(&text).ok()
}

fn parse_allowance(body: &str) -> ParsedBody<CctpUsdcAllowance> {
    let Ok(value) = serde_json::from_str::<Value>(body) else {
        return ParsedBody::NonJson;
    };
    match parse_allowance_value(&value) {
        Some(allowance) => ParsedBody::Valid(allowance),
        None => ParsedBody::ShapeMismatch,
    }
}

/// Query the public Iris fee endpoint for one approved route.
pub(crate) fn query_fees(
    transport: &dyn IrisHttpTransport,
    config: &IrisConfig,
    route: BridgeRoute,
) -> FeesDraft {
    let response = match get(transport, fee_url(config, route)) {
        Ok(response) => response,
        Err(error) => {
            let diagnostic = transport_diagnostic(error);
            return FeesDraft {
                class: FeesClass::TransportError,
                schedule: None,
                error_code: Some(CctpErrorCode::QuoteUnavailable),
                reason: Some(if error == IrisTransportError::Timeout {
                    reason(UnknownReasonCode::TimedOut, "Iris fee request timed out")
                } else {
                    reason(
                        UnknownReasonCode::SourceUnavailable,
                        "Iris fee endpoint unavailable",
                    )
                }),
                retry_after_seconds: None,
                diagnostic: Some(diagnostic),
            };
        }
    };
    if response.status == 429 {
        return FeesDraft {
            class: FeesClass::RateLimited,
            schedule: None,
            error_code: Some(CctpErrorCode::QuoteUnavailable),
            reason: Some(reason(
                UnknownReasonCode::RateLimited,
                "HTTP 429 rate limited; retry after documented block",
            )),
            retry_after_seconds: response.retry_after_seconds,
            diagnostic: None,
        };
    }
    if !(200..=299).contains(&response.status) {
        let message = http_error_message(response.status, &response.body);
        return FeesDraft {
            class: FeesClass::HttpError,
            schedule: None,
            error_code: Some(CctpErrorCode::QuoteUnavailable),
            reason: Some(reason(UnknownReasonCode::SourceUnavailable, &message)),
            retry_after_seconds: response.retry_after_seconds,
            diagnostic: Some(http_error_diagnostic(response.status, &response.body)),
        };
    }
    match parse_fee_schedule(&response.body) {
        ParsedBody::Valid(schedule) => FeesDraft {
            class: FeesClass::Schedule,
            schedule: Some(schedule),
            error_code: None,
            reason: None,
            retry_after_seconds: None,
            diagnostic: None,
        },
        ParsedBody::NonJson => FeesDraft {
            class: FeesClass::NonJson,
            schedule: None,
            error_code: Some(CctpErrorCode::QuoteUnavailable),
            reason: Some(reason(
                UnknownReasonCode::UnsupportedFormat,
                "Iris fee response is not JSON",
            )),
            retry_after_seconds: None,
            diagnostic: Some(non_json_diagnostic(response.status, &response)),
        },
        ParsedBody::ShapeMismatch => FeesDraft {
            class: FeesClass::ShapeMismatch,
            schedule: None,
            error_code: Some(CctpErrorCode::QuoteUnavailable),
            reason: Some(reason(
                UnknownReasonCode::InsufficientData,
                "Iris fee response JSON shape is invalid",
            )),
            retry_after_seconds: None,
            diagnostic: Some(shape_diagnostic(response.status)),
        },
    }
}

/// Query the public Iris Fast allowance endpoint.
pub(crate) fn query_fast_allowance(
    transport: &dyn IrisHttpTransport,
    config: &IrisConfig,
) -> AllowanceDraft {
    let response = match get(transport, allowance_url(config)) {
        Ok(response) => response,
        Err(error) => {
            let diagnostic = transport_diagnostic(error);
            return AllowanceDraft {
                class: AllowanceClass::TransportError,
                allowance: None,
                error_code: Some(CctpErrorCode::QuoteUnavailable),
                reason: Some(if error == IrisTransportError::Timeout {
                    reason(
                        UnknownReasonCode::TimedOut,
                        "Iris Fast allowance request timed out",
                    )
                } else {
                    reason(
                        UnknownReasonCode::SourceUnavailable,
                        "Iris Fast allowance endpoint unavailable",
                    )
                }),
                retry_after_seconds: None,
                diagnostic: Some(diagnostic),
            };
        }
    };
    if response.status == 429 {
        return AllowanceDraft {
            class: AllowanceClass::RateLimited,
            allowance: None,
            error_code: Some(CctpErrorCode::QuoteUnavailable),
            reason: Some(reason(
                UnknownReasonCode::RateLimited,
                "HTTP 429 rate limited; retry after documented block",
            )),
            retry_after_seconds: response.retry_after_seconds,
            diagnostic: None,
        };
    }
    if !(200..=299).contains(&response.status) {
        let message = http_error_message(response.status, &response.body);
        return AllowanceDraft {
            class: AllowanceClass::HttpError,
            allowance: None,
            error_code: Some(CctpErrorCode::QuoteUnavailable),
            reason: Some(reason(UnknownReasonCode::SourceUnavailable, &message)),
            retry_after_seconds: response.retry_after_seconds,
            diagnostic: Some(http_error_diagnostic(response.status, &response.body)),
        };
    }
    match parse_allowance(&response.body) {
        ParsedBody::Valid(allowance) => AllowanceDraft {
            class: AllowanceClass::Allowance,
            allowance: Some(allowance),
            error_code: None,
            reason: None,
            retry_after_seconds: None,
            diagnostic: None,
        },
        ParsedBody::NonJson => AllowanceDraft {
            class: AllowanceClass::NonJson,
            allowance: None,
            error_code: Some(CctpErrorCode::QuoteUnavailable),
            reason: Some(reason(
                UnknownReasonCode::UnsupportedFormat,
                "Iris Fast allowance response is not JSON",
            )),
            retry_after_seconds: None,
            diagnostic: Some(non_json_diagnostic(response.status, &response)),
        },
        ParsedBody::ShapeMismatch => AllowanceDraft {
            class: AllowanceClass::ShapeMismatch,
            allowance: None,
            error_code: Some(CctpErrorCode::QuoteUnavailable),
            reason: Some(reason(
                UnknownReasonCode::InsufficientData,
                "Iris Fast allowance response JSON shape is invalid",
            )),
            retry_after_seconds: None,
            diagnostic: Some(shape_diagnostic(response.status)),
        },
    }
}

/// Draft of an attestation query response before the task flow assigns a
/// terminal state.
pub(crate) struct AttestationDraft {
    pub(crate) class: AttestationClass,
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
    pub(crate) diagnostic: Option<IrisDiagnostic>,
}

impl AttestationDraft {
    fn refused(error_code: CctpErrorCode) -> Self {
        Self {
            class: AttestationClass::Refused,
            result_class: IrisAttestationResultClass::Refused,
            attestation: None,
            error_code: Some(error_code),
            reason: None,
            retry_after_seconds: None,
            message_id: None,
            raw_message: None,
            reattest_allowed: false,
            no_reburn: false,
            preserve_progress: true,
            next_action: Some("fix_input".to_string()),
            diagnostic: None,
        }
    }

    fn with_diagnostic(mut self, diagnostic: Option<IrisDiagnostic>) -> Self {
        self.diagnostic = diagnostic;
        self
    }

    fn unavailable(
        class: AttestationClass,
        message_id: Option<MessageId>,
        reason: UnknownReason,
        error_code: CctpErrorCode,
        observed_at: Timestamp,
        retry_after_seconds: Option<u64>,
    ) -> Self {
        let attestation = message_id.and_then(|id| {
            IrisAttestation::new(
                id,
                IrisAttestationStatus::Unavailable,
                None,
                observed_at,
                Some(reason.clone()),
            )
            .ok()
        });
        Self {
            class,
            result_class: IrisAttestationResultClass::Unavailable,
            attestation,
            error_code: Some(error_code),
            reason: Some(reason),
            retry_after_seconds,
            message_id,
            raw_message: None,
            reattest_allowed: false,
            no_reburn: false,
            preserve_progress: true,
            next_action: Some("wait_and_retry".to_string()),
            diagnostic: None,
        }
    }
}

fn parse_proof_hex(input: &str) -> Option<Vec<u8>> {
    let hex = input.strip_prefix("0x")?;
    if hex.is_empty() || hex.len() % 2 != 0 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut output = Vec::with_capacity(hex.len() / 2);
    let bytes = hex.as_bytes();
    for index in (0..bytes.len()).step_by(2) {
        let nibble = |byte: u8| -> Option<u8> {
            match byte {
                b'0'..=b'9' => Some(byte - b'0'),
                b'a'..=b'f' => Some(byte - b'a' + 10),
                b'A'..=b'F' => Some(byte - b'A' + 10),
                _ => None,
            }
        };
        let high = nibble(bytes[index])?;
        let low = nibble(bytes[index + 1])?;
        output.push((high << 4) | low);
    }
    Some(output)
}

struct MessageEntry {
    message_bytes: Option<Vec<u8>>,
    summary: Option<message::MessageSummary>,
    status: String,
    attestation_hex: Option<String>,
}

fn parse_messages_value(value: &Value) -> Option<Vec<MessageEntry>> {
    let entries = value.get("messages")?.as_array()?;
    let mut output = Vec::with_capacity(entries.len());
    for entry in entries {
        let version = entry.get("cctpVersion").and_then(Value::as_u64);
        if let Some(version) = version {
            if version != 2 {
                return None;
            }
        }
        let status = entry.get("status")?.as_str()?.to_string();
        let pending = matches!(status.as_str(), "pending" | "pending_confirmations");
        let (message_bytes, summary) = match entry.get("message") {
            None | Some(Value::Null) => (None, None),
            Some(Value::String(text)) => {
                let bytes = message::parse_hex_message(text).ok()?;
                let summary = message::summarize(&bytes).ok()?;
                (Some(bytes), Some(summary))
            }
            Some(_) => return None,
        };
        if !pending && summary.is_none() {
            return None;
        }
        let attestation_hex = match entry.get("attestation") {
            None | Some(Value::Null) => None,
            Some(Value::String(text)) => {
                if text == "PENDING" || text == "pending" {
                    None
                } else {
                    Some(text.clone())
                }
            }
            Some(_) => return None,
        };
        output.push(MessageEntry {
            message_bytes,
            summary,
            status,
            attestation_hex,
        });
    }
    Some(output)
}

fn parse_messages(body: &str) -> ParsedBody<Vec<MessageEntry>> {
    let Ok(value) = serde_json::from_str::<Value>(body) else {
        return ParsedBody::NonJson;
    };
    match parse_messages_value(&value) {
        Some(entries) => ParsedBody::Valid(entries),
        None => ParsedBody::ShapeMismatch,
    }
}

/// Query one Iris attestation response and classify pending/ready/expired/fast
/// expired/rate-limited/unavailable with fail-closed binding checks.
pub(crate) fn query_attestation(
    transport: &dyn IrisHttpTransport,
    config: &IrisConfig,
    request: &IrisAttestationRequest,
    observed_at: Timestamp,
    observed_block: Option<u64>,
) -> AttestationDraft {
    if observed_at.as_millis() <= 0 || !valid_transaction_reference(&request.transaction_hash) {
        return AttestationDraft::refused(CctpErrorCode::InvalidInput);
    }
    let expected_id = request.expected_message_id;
    let response = match get(transport, messages_url(config, request)) {
        Ok(response) => response,
        Err(IrisTransportError::Timeout) => {
            let unknown = reason(
                UnknownReasonCode::TimedOut,
                "Iris attestation request timed out",
            );
            return AttestationDraft::unavailable(
                AttestationClass::TransportError,
                expected_id,
                unknown,
                CctpErrorCode::TimedOut,
                observed_at,
                None,
            )
            .with_diagnostic(Some(transport_diagnostic(IrisTransportError::Timeout)));
        }
        Err(error) => {
            let unknown = reason(
                UnknownReasonCode::SourceUnavailable,
                "Iris attestation endpoint unavailable",
            );
            return AttestationDraft::unavailable(
                AttestationClass::TransportError,
                expected_id,
                unknown,
                CctpErrorCode::SourceUnavailable,
                observed_at,
                None,
            )
            .with_diagnostic(Some(transport_diagnostic(error)));
        }
    };
    if response.status == 404 {
        let unknown = reason(
            UnknownReasonCode::PendingAttestation,
            "404 means not yet observed, not failure",
        );
        let attestation = expected_id.and_then(|id| {
            IrisAttestation::new(
                id,
                IrisAttestationStatus::Pending,
                None,
                observed_at,
                Some(unknown.clone()),
            )
            .ok()
        });
        return AttestationDraft {
            class: AttestationClass::Pending,
            result_class: IrisAttestationResultClass::Pending,
            attestation,
            error_code: None,
            reason: Some(unknown),
            retry_after_seconds: response.retry_after_seconds,
            message_id: expected_id,
            raw_message: None,
            reattest_allowed: false,
            no_reburn: false,
            preserve_progress: true,
            next_action: Some("wait_and_poll".to_string()),
            diagnostic: None,
        };
    }
    if response.status == 429 {
        let unknown = reason(
            UnknownReasonCode::RateLimited,
            "HTTP 429 rate limited; retry after documented block",
        );
        let attestation = expected_id.and_then(|id| {
            IrisAttestation::new(
                id,
                IrisAttestationStatus::RateLimited,
                None,
                observed_at,
                Some(unknown.clone()),
            )
            .ok()
        });
        return AttestationDraft {
            class: AttestationClass::RateLimited,
            result_class: IrisAttestationResultClass::RateLimited,
            attestation,
            error_code: Some(CctpErrorCode::RateLimited),
            reason: Some(unknown),
            retry_after_seconds: response.retry_after_seconds,
            message_id: expected_id,
            raw_message: None,
            reattest_allowed: false,
            no_reburn: false,
            preserve_progress: true,
            next_action: Some("wait_and_retry".to_string()),
            diagnostic: None,
        };
    }
    if !(200..=299).contains(&response.status) {
        let message = http_error_message(response.status, &response.body);
        let unknown = reason(UnknownReasonCode::SourceUnavailable, &message);
        return AttestationDraft::unavailable(
            AttestationClass::HttpError,
            expected_id,
            unknown,
            CctpErrorCode::SourceUnavailable,
            observed_at,
            response.retry_after_seconds,
        )
        .with_diagnostic(Some(http_error_diagnostic(response.status, &response.body)));
    }
    let mut entries = match parse_messages(&response.body) {
        ParsedBody::Valid(entries) => entries,
        ParsedBody::NonJson => {
            let unknown = reason(
                UnknownReasonCode::UnsupportedFormat,
                "Iris returned a non-JSON response",
            );
            return AttestationDraft::unavailable(
                AttestationClass::NonJson,
                expected_id,
                unknown,
                CctpErrorCode::InvalidAttestation,
                observed_at,
                None,
            )
            .with_diagnostic(Some(non_json_diagnostic(response.status, &response)));
        }
        ParsedBody::ShapeMismatch => {
            let unknown = reason(
                UnknownReasonCode::InsufficientData,
                "Iris response JSON shape is invalid",
            );
            return AttestationDraft::unavailable(
                AttestationClass::ShapeMismatch,
                expected_id,
                unknown,
                CctpErrorCode::InvalidAttestation,
                observed_at,
                None,
            )
            .with_diagnostic(Some(shape_diagnostic(response.status)));
        }
    };
    if entries.is_empty() {
        let unknown = reason(
            UnknownReasonCode::PendingAttestation,
            "Iris returned no messages for the transaction",
        );
        let attestation = expected_id.and_then(|id| {
            IrisAttestation::new(
                id,
                IrisAttestationStatus::Pending,
                None,
                observed_at,
                Some(unknown.clone()),
            )
            .ok()
        });
        return AttestationDraft {
            class: AttestationClass::Pending,
            result_class: IrisAttestationResultClass::Pending,
            attestation,
            error_code: None,
            reason: Some(unknown),
            retry_after_seconds: None,
            message_id: expected_id,
            raw_message: None,
            reattest_allowed: false,
            no_reburn: false,
            preserve_progress: true,
            next_action: Some("wait_and_poll".to_string()),
            diagnostic: None,
        };
    }
    let selected = match expected_id {
        Some(expected) => {
            let matches: Vec<usize> = entries
                .iter()
                .enumerate()
                .filter(|(_, entry)| {
                    entry
                        .summary
                        .as_ref()
                        .is_some_and(|summary| summary.message_id == expected)
                })
                .map(|(index, _)| index)
                .collect();
            match matches.len() {
                0 if expected_id.is_some()
                    && entries.len() == 1
                    && entries[0].summary.is_none()
                    && matches!(
                        entries[0].status.as_str(),
                        "pending" | "pending_confirmations"
                    ) =>
                {
                    0
                }
                0 => {
                    return AttestationDraft {
                        class: AttestationClass::Refused,
                        result_class: IrisAttestationResultClass::Refused,
                        attestation: None,
                        error_code: Some(CctpErrorCode::MessageMismatch),
                        reason: None,
                        retry_after_seconds: None,
                        message_id: Some(expected),
                        raw_message: None,
                        reattest_allowed: false,
                        no_reburn: false,
                        preserve_progress: true,
                        next_action: Some("refetch_proof_for_claimed_message".to_string()),
                        diagnostic: None,
                    };
                }
                1 => matches[0],
                _ => return AttestationDraft::refused(CctpErrorCode::MultipleCandidates),
            }
        }
        None => {
            if entries.len() > 1 {
                return AttestationDraft::refused(CctpErrorCode::MultipleCandidates);
            }
            0
        }
    };
    let entry = entries.swap_remove(selected);
    let message_id = entry
        .summary
        .as_ref()
        .map(|summary| summary.message_id)
        .or(expected_id);
    let requested_mode = entry
        .summary
        .as_ref()
        .map(|summary| summary.requested_mode)
        .unwrap_or(BridgeMode::Standard);
    let expiration_block = entry
        .summary
        .as_ref()
        .map(|summary| summary.expiration_block)
        .unwrap_or(0);
    match entry.status.as_str() {
        "pending" | "pending_confirmations" => {
            let unknown = reason(UnknownReasonCode::PendingAttestation, "Iris status pending");
            let attestation = message_id.and_then(|id| {
                IrisAttestation::new(
                    id,
                    IrisAttestationStatus::Pending,
                    None,
                    observed_at,
                    Some(unknown.clone()),
                )
                .ok()
            });
            AttestationDraft {
                class: AttestationClass::Pending,
                result_class: IrisAttestationResultClass::Pending,
                attestation,
                error_code: None,
                reason: Some(unknown),
                retry_after_seconds: None,
                message_id,
                raw_message: entry.message_bytes,
                reattest_allowed: false,
                no_reburn: false,
                preserve_progress: true,
                next_action: Some("wait_and_poll".to_string()),
                diagnostic: None,
            }
        }
        "complete" => {
            let Some(message_id) = message_id else {
                return AttestationDraft::refused(CctpErrorCode::InvalidAttestation);
            };
            let Some(proof_hex) = entry.attestation_hex else {
                return AttestationDraft {
                    class: AttestationClass::Refused,
                    result_class: IrisAttestationResultClass::Refused,
                    attestation: None,
                    error_code: Some(CctpErrorCode::InvalidAttestation),
                    reason: None,
                    retry_after_seconds: None,
                    message_id: Some(message_id),
                    raw_message: entry.message_bytes.clone(),
                    reattest_allowed: false,
                    no_reburn: false,
                    preserve_progress: true,
                    next_action: Some("refetch_proof".to_string()),
                    diagnostic: None,
                };
            };
            let Some(proof) = parse_proof_hex(&proof_hex) else {
                return AttestationDraft {
                    class: AttestationClass::Refused,
                    result_class: IrisAttestationResultClass::Refused,
                    attestation: None,
                    error_code: Some(CctpErrorCode::InvalidAttestationLength),
                    reason: None,
                    retry_after_seconds: None,
                    message_id: Some(message_id),
                    raw_message: entry.message_bytes.clone(),
                    reattest_allowed: false,
                    no_reburn: false,
                    preserve_progress: true,
                    next_action: Some("refetch_proof".to_string()),
                    diagnostic: None,
                };
            };
            if proof.is_empty()
                || proof.len() > MAX_BRIDGE_ATTESTATION_BYTES
                || proof.len() % 65 != 0
            {
                return AttestationDraft {
                    class: AttestationClass::Refused,
                    result_class: IrisAttestationResultClass::Refused,
                    attestation: None,
                    error_code: Some(CctpErrorCode::InvalidAttestationLength),
                    reason: None,
                    retry_after_seconds: None,
                    message_id: Some(message_id),
                    raw_message: entry.message_bytes.clone(),
                    reattest_allowed: false,
                    no_reburn: false,
                    preserve_progress: true,
                    next_action: Some("refetch_proof".to_string()),
                    diagnostic: None,
                };
            }
            let Some(block) = observed_block else {
                let unknown = reason(
                    UnknownReasonCode::MissingEvidence,
                    "observed block unavailable; cannot verify expiration",
                );
                return AttestationDraft::unavailable(
                    AttestationClass::Unavailable,
                    Some(message_id),
                    unknown,
                    CctpErrorCode::InvalidAttestation,
                    observed_at,
                    None,
                );
            };
            if expiration_block != 0 && block >= expiration_block {
                let fast = requested_mode == BridgeMode::Fast;
                let (status, code, unknown) = if fast {
                    (
                        IrisAttestationStatus::FastExpired,
                        CctpErrorCode::FastAttestationExpired,
                        reason(
                            UnknownReasonCode::MissingEvidence,
                            "fast transfer expirationBlock passed; reattest via Iris only",
                        ),
                    )
                } else {
                    (
                        IrisAttestationStatus::Expired,
                        CctpErrorCode::AttestationExpired,
                        reason(UnknownReasonCode::MissingEvidence, "expirationBlock passed"),
                    )
                };
                let attestation = IrisAttestation::new(
                    message_id,
                    status,
                    None,
                    observed_at,
                    Some(unknown.clone()),
                )
                .ok();
                AttestationDraft {
                    class: if fast {
                        AttestationClass::FastExpired
                    } else {
                        AttestationClass::Expired
                    },
                    result_class: if fast {
                        IrisAttestationResultClass::FastExpired
                    } else {
                        IrisAttestationResultClass::Expired
                    },
                    attestation,
                    error_code: Some(code),
                    reason: Some(unknown),
                    retry_after_seconds: None,
                    message_id: Some(message_id),
                    raw_message: entry.message_bytes.clone(),
                    reattest_allowed: true,
                    no_reburn: true,
                    preserve_progress: true,
                    next_action: Some("reattest".to_string()),
                    diagnostic: None,
                }
            } else {
                match IrisAttestation::new(
                    message_id,
                    IrisAttestationStatus::Ready,
                    Some(proof),
                    observed_at,
                    None,
                ) {
                    Ok(attestation) => AttestationDraft {
                        class: AttestationClass::Evidence,
                        result_class: IrisAttestationResultClass::Ready,
                        attestation: Some(attestation),
                        error_code: None,
                        reason: None,
                        retry_after_seconds: None,
                        message_id: Some(message_id),
                        raw_message: entry.message_bytes.clone(),
                        reattest_allowed: false,
                        no_reburn: false,
                        preserve_progress: true,
                        next_action: Some("simulate_receive".to_string()),
                        diagnostic: None,
                    },
                    Err(_) => {
                        AttestationDraft::refused(CctpErrorCode::InvalidAttestationLength)
                    }
                }
            }
        }
        _ => AttestationDraft::refused(CctpErrorCode::InvalidAttestation),
    }
}
