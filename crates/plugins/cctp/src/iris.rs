//! Public Iris attestation query and classification over an injected HTTP
//! transport. This module never opens a socket or reads a clock directly; the
//! Host supplies the transport, base URL, observation timestamp and block.

use serde_json::Value;
use uniclaviger_data::bridge::{
    BridgeMode, BridgeRoute, IrisAttestation, IrisAttestationStatus, MAX_BRIDGE_ATTESTATION_BYTES,
    MessageId, UnknownReason, UnknownReasonCode,
};
use uniclaviger_data::shapes::Timestamp;

use crate::message;
use crate::task::{
    CctpErrorCode, CctpFeeBps, CctpUsdcAllowance, IrisAllowanceOutcome,
    IrisAttestationOutcomeFields, IrisAttestationRequest, IrisAttestationResultClass, IrisConfig,
    IrisFeeOutcome, IrisFeeSchedule, IrisHttpRequest, IrisHttpResponse, IrisHttpTransport,
    IrisTransportError,
};

fn reason(code: UnknownReasonCode, message: &str) -> UnknownReason {
    UnknownReason::new(code, message).expect("static unknown reason text is valid")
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

fn parse_fee_schedule(body: &str) -> Option<IrisFeeSchedule> {
    let value: Value = serde_json::from_str(body).ok()?;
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

fn parse_allowance(body: &str) -> Option<CctpUsdcAllowance> {
    let value: Value = serde_json::from_str(body).ok()?;
    let allowance = value.get("allowance")?;
    let text = match allowance {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        _ => return None,
    };
    CctpUsdcAllowance::parse_decimal(&text).ok()
}

/// Query the public Iris fee endpoint for one approved route.
pub(crate) fn query_fees(
    transport: &dyn IrisHttpTransport,
    config: &IrisConfig,
    route: BridgeRoute,
) -> IrisFeeOutcome {
    let response = match get(transport, fee_url(config, route)) {
        Ok(response) => response,
        Err(IrisTransportError::Timeout) => {
            return IrisFeeOutcome {
                schedule: None,
                error_code: Some(CctpErrorCode::QuoteUnavailable),
                reason: Some(reason(
                    UnknownReasonCode::TimedOut,
                    "Iris fee request timed out",
                )),
                retry_after_seconds: None,
            };
        }
        Err(_) => {
            return IrisFeeOutcome {
                schedule: None,
                error_code: Some(CctpErrorCode::QuoteUnavailable),
                reason: Some(reason(
                    UnknownReasonCode::SourceUnavailable,
                    "Iris fee endpoint unavailable",
                )),
                retry_after_seconds: None,
            };
        }
    };
    if response.status == 429 {
        return IrisFeeOutcome {
            schedule: None,
            error_code: Some(CctpErrorCode::QuoteUnavailable),
            reason: Some(reason(
                UnknownReasonCode::RateLimited,
                "HTTP 429 rate limited; retry after documented block",
            )),
            retry_after_seconds: response.retry_after_seconds,
        };
    }
    if response.status != 200 {
        return IrisFeeOutcome {
            schedule: None,
            error_code: Some(CctpErrorCode::QuoteUnavailable),
            reason: Some(reason(
                UnknownReasonCode::SourceUnavailable,
                "Iris fee endpoint unavailable",
            )),
            retry_after_seconds: response.retry_after_seconds,
        };
    }
    match parse_fee_schedule(&response.body) {
        Some(schedule) => IrisFeeOutcome {
            schedule: Some(schedule),
            error_code: None,
            reason: None,
            retry_after_seconds: None,
        },
        None => IrisFeeOutcome {
            schedule: None,
            error_code: Some(CctpErrorCode::QuoteUnavailable),
            reason: Some(reason(
                UnknownReasonCode::UnsupportedFormat,
                "invalid Iris fee response",
            )),
            retry_after_seconds: None,
        },
    }
}

/// Query the public Iris Fast allowance endpoint.
pub(crate) fn query_fast_allowance(
    transport: &dyn IrisHttpTransport,
    config: &IrisConfig,
) -> IrisAllowanceOutcome {
    let response = match get(transport, allowance_url(config)) {
        Ok(response) => response,
        Err(IrisTransportError::Timeout) => {
            return IrisAllowanceOutcome {
                allowance: None,
                error_code: Some(CctpErrorCode::QuoteUnavailable),
                reason: Some(reason(
                    UnknownReasonCode::TimedOut,
                    "Iris Fast allowance request timed out",
                )),
                retry_after_seconds: None,
            };
        }
        Err(_) => {
            return IrisAllowanceOutcome {
                allowance: None,
                error_code: Some(CctpErrorCode::QuoteUnavailable),
                reason: Some(reason(
                    UnknownReasonCode::SourceUnavailable,
                    "Iris Fast allowance endpoint unavailable",
                )),
                retry_after_seconds: None,
            };
        }
    };
    if response.status == 429 {
        return IrisAllowanceOutcome {
            allowance: None,
            error_code: Some(CctpErrorCode::QuoteUnavailable),
            reason: Some(reason(
                UnknownReasonCode::RateLimited,
                "HTTP 429 rate limited; retry after documented block",
            )),
            retry_after_seconds: response.retry_after_seconds,
        };
    }
    if response.status != 200 {
        return IrisAllowanceOutcome {
            allowance: None,
            error_code: Some(CctpErrorCode::QuoteUnavailable),
            reason: Some(reason(
                UnknownReasonCode::SourceUnavailable,
                "Iris Fast allowance endpoint unavailable",
            )),
            retry_after_seconds: response.retry_after_seconds,
        };
    }
    match parse_allowance(&response.body) {
        Some(allowance) => IrisAllowanceOutcome {
            allowance: Some(allowance),
            error_code: None,
            reason: None,
            retry_after_seconds: None,
        },
        None => IrisAllowanceOutcome {
            allowance: None,
            error_code: Some(CctpErrorCode::QuoteUnavailable),
            reason: Some(reason(
                UnknownReasonCode::UnsupportedFormat,
                "invalid Iris Fast allowance response",
            )),
            retry_after_seconds: None,
        },
    }
}

/// Draft of an attestation query response before the task flow assigns a
/// terminal state.
pub(crate) struct AttestationDraft {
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
}

impl AttestationDraft {
    fn refused(error_code: CctpErrorCode, request_invalid: bool) -> Self {
        Self {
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
            request_invalid,
        }
    }

    fn unavailable(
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
            request_invalid: false,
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
    message_bytes: Vec<u8>,
    summary: message::MessageSummary,
    status: String,
    attestation_hex: Option<String>,
}

fn parse_messages(body: &str) -> Option<Vec<MessageEntry>> {
    let value: Value = serde_json::from_str(body).ok()?;
    let entries = value.get("messages")?.as_array()?;
    let mut output = Vec::with_capacity(entries.len());
    for entry in entries {
        let version = entry.get("cctpVersion").and_then(Value::as_u64);
        if let Some(version) = version {
            if version != 2 {
                return None;
            }
        }
        let message_text = entry.get("message")?.as_str()?;
        let message_bytes = message::parse_hex_message(message_text).ok()?;
        let summary = message::summarize(&message_bytes).ok()?;
        let status = entry.get("status")?.as_str()?.to_string();
        let attestation_hex = match entry.get("attestation") {
            None | Some(Value::Null) => None,
            Some(Value::String(text)) => Some(text.clone()),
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
        return AttestationDraft::refused(CctpErrorCode::InvalidInput, true);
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
                expected_id,
                unknown,
                CctpErrorCode::TimedOut,
                observed_at,
                None,
            );
        }
        Err(_) => {
            let unknown = reason(
                UnknownReasonCode::SourceUnavailable,
                "Iris attestation endpoint unavailable",
            );
            return AttestationDraft::unavailable(
                expected_id,
                unknown,
                CctpErrorCode::SourceUnavailable,
                observed_at,
                None,
            );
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
            request_invalid: false,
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
            request_invalid: false,
        };
    }
    if response.status != 200 {
        let unknown = reason(
            UnknownReasonCode::SourceUnavailable,
            "Iris attestation endpoint unavailable",
        );
        return AttestationDraft::unavailable(
            expected_id,
            unknown,
            CctpErrorCode::SourceUnavailable,
            observed_at,
            response.retry_after_seconds,
        );
    }
    let Some(mut entries) = parse_messages(&response.body) else {
        let unknown = reason(
            UnknownReasonCode::UnsupportedFormat,
            "invalid Iris attestation response",
        );
        return AttestationDraft::unavailable(
            expected_id,
            unknown,
            CctpErrorCode::InvalidAttestation,
            observed_at,
            None,
        );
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
            request_invalid: false,
        };
    }
    let selected = match expected_id {
        Some(expected) => {
            let matches: Vec<usize> = entries
                .iter()
                .enumerate()
                .filter(|(_, entry)| entry.summary.message_id == expected)
                .map(|(index, _)| index)
                .collect();
            match matches.len() {
                0 => {
                    return AttestationDraft {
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
                        request_invalid: false,
                    };
                }
                1 => matches[0],
                _ => return AttestationDraft::refused(CctpErrorCode::MultipleCandidates, false),
            }
        }
        None => {
            if entries.len() > 1 {
                return AttestationDraft::refused(CctpErrorCode::MultipleCandidates, false);
            }
            0
        }
    };
    let entry = entries.swap_remove(selected);
    let message_id = entry.summary.message_id;
    let requested_mode = entry.summary.requested_mode;
    let expiration_block = entry.summary.expiration_block;
    match entry.status.as_str() {
        "pending" => {
            let unknown = reason(UnknownReasonCode::PendingAttestation, "Iris status pending");
            let attestation = IrisAttestation::new(
                message_id,
                IrisAttestationStatus::Pending,
                None,
                observed_at,
                Some(unknown.clone()),
            )
            .ok();
            AttestationDraft {
                result_class: IrisAttestationResultClass::Pending,
                attestation,
                error_code: None,
                reason: Some(unknown),
                retry_after_seconds: None,
                message_id: Some(message_id),
                raw_message: Some(entry.message_bytes),
                reattest_allowed: false,
                no_reburn: false,
                preserve_progress: true,
                next_action: Some("wait_and_poll".to_string()),
                request_invalid: false,
            }
        }
        "complete" => {
            let Some(proof_hex) = entry.attestation_hex else {
                return AttestationDraft {
                    result_class: IrisAttestationResultClass::Refused,
                    attestation: None,
                    error_code: Some(CctpErrorCode::InvalidAttestation),
                    reason: None,
                    retry_after_seconds: None,
                    message_id: Some(message_id),
                    raw_message: Some(entry.message_bytes),
                    reattest_allowed: false,
                    no_reburn: false,
                    preserve_progress: true,
                    next_action: Some("refetch_proof".to_string()),
                    request_invalid: false,
                };
            };
            let Some(proof) = parse_proof_hex(&proof_hex) else {
                return AttestationDraft {
                    result_class: IrisAttestationResultClass::Refused,
                    attestation: None,
                    error_code: Some(CctpErrorCode::InvalidAttestationLength),
                    reason: None,
                    retry_after_seconds: None,
                    message_id: Some(message_id),
                    raw_message: Some(entry.message_bytes),
                    reattest_allowed: false,
                    no_reburn: false,
                    preserve_progress: true,
                    next_action: Some("refetch_proof".to_string()),
                    request_invalid: false,
                };
            };
            if proof.is_empty()
                || proof.len() > MAX_BRIDGE_ATTESTATION_BYTES
                || proof.len() % 65 != 0
            {
                return AttestationDraft {
                    result_class: IrisAttestationResultClass::Refused,
                    attestation: None,
                    error_code: Some(CctpErrorCode::InvalidAttestationLength),
                    reason: None,
                    retry_after_seconds: None,
                    message_id: Some(message_id),
                    raw_message: Some(entry.message_bytes),
                    reattest_allowed: false,
                    no_reburn: false,
                    preserve_progress: true,
                    next_action: Some("refetch_proof".to_string()),
                    request_invalid: false,
                };
            }
            let Some(block) = observed_block else {
                let unknown = reason(
                    UnknownReasonCode::MissingEvidence,
                    "observed block unavailable; cannot verify expiration",
                );
                return AttestationDraft::unavailable(
                    Some(message_id),
                    unknown,
                    CctpErrorCode::InvalidAttestation,
                    observed_at,
                    None,
                );
            };
            if block >= expiration_block {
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
                    raw_message: Some(entry.message_bytes),
                    reattest_allowed: true,
                    no_reburn: true,
                    preserve_progress: true,
                    next_action: Some("reattest".to_string()),
                    request_invalid: false,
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
                        result_class: IrisAttestationResultClass::Ready,
                        attestation: Some(attestation),
                        error_code: None,
                        reason: None,
                        retry_after_seconds: None,
                        message_id: Some(message_id),
                        raw_message: Some(entry.message_bytes),
                        reattest_allowed: false,
                        no_reburn: false,
                        preserve_progress: true,
                        next_action: Some("simulate_receive".to_string()),
                        request_invalid: false,
                    },
                    Err(_) => {
                        AttestationDraft::refused(CctpErrorCode::InvalidAttestationLength, false)
                    }
                }
            }
        }
        _ => AttestationDraft::refused(CctpErrorCode::InvalidAttestation, false),
    }
}

pub(crate) fn draft_to_fields(draft: AttestationDraft) -> IrisAttestationOutcomeFields {
    IrisAttestationOutcomeFields {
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
        request_invalid: draft.request_invalid,
    }
}
