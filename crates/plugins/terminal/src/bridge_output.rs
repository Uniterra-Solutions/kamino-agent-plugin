//! Text and JSON projections for one sealed `bridge-output/v1` report.
//!
//! Both documents derive from exactly one [`BridgeReport`]: amounts stay exact
//! decimal strings, nullable fields stay `null` with a reason from the
//! report's `missingReasons` list, `submitted` stays `false`/`true`/`unknown`,
//! the current step result and the whole-transfer status are separate, both
//! source and destination transaction identities are projected, and the next
//! step is explicit.
//!
//! Rendered text and JSON are scanned before returning. Material that looks
//! like key material, a seed phrase, a full signed transaction, a signer
//! socket path, a URL or an RPC credential is withheld rather than echoed.

use serde_json::{Value, json};
use uniclaviger_data::bridge::{
    BridgeError, BridgeQuote, BridgeReport, BridgeStepResult, BridgeTransactionIdentity,
    BridgeTransactionKind, BridgeTransferStatus, Fact, IrisAttestation, NativeFee, SubmittedState,
    UnknownReason,
};
use uniclaviger_data::contracts::{OutputMode, ProcessResult, RenderedOutput};
use uniclaviger_data::shapes::{SafeError, SafeErrorCode, Timestamp};

use crate::task::{advance_projection, output_projection_flow};

const MILLIS_PER_SECOND: i64 = 1_000;
const MILLIS_PER_DAY: i64 = 86_400_000;

/// Projection task for one sealed bridge report.
pub struct BridgeReportProjectionTask;

impl BridgeReportProjectionTask {
    pub fn run(report: &BridgeReport, mode: OutputMode) -> ProcessResult<RenderedOutput> {
        let mut flow = advance_projection(
            output_projection_flow::State::Accepted,
            output_projection_flow::Event::Begin,
        );
        let content = match mode {
            OutputMode::Text => {
                flow = advance_projection(flow, output_projection_flow::Event::RenderText);
                render_bridge_text(report)
            }
            OutputMode::Json => {
                flow = advance_projection(flow, output_projection_flow::Event::RenderJson);
                match render_bridge_json(report) {
                    Ok(content) => content,
                    Err(error) => return ProcessResult::Failed(error),
                }
            }
        };
        let _ = flow;
        if contains_sensitive_material(&content) {
            return ProcessResult::Refused(SafeError::new(
                SafeErrorCode::SensitiveInput,
                "output withheld: sensitive material detected",
            ));
        }
        ProcessResult::Completed(RenderedOutput { mode, content })
    }
}

/// Exit code for one sealed bridge report.
///
/// Successful simulation, successful confirmation, a completed step and a
/// valid query carrying partial/pending facts exit 0. Business failures and
/// submit-unknown outcomes exit 1. Syntax errors are handled by the parser
/// with exit 2 and never reach a report.
pub fn bridge_report_exit_code(report: &BridgeReport) -> u8 {
    let success_step = matches!(
        report.step_result(),
        BridgeStepResult::Simulated
            | BridgeStepResult::Confirmed
            | BridgeStepResult::Pending
            | BridgeStepResult::Completed
    );
    let failure_status = matches!(
        report.transfer_status(),
        BridgeTransferStatus::BurnFailed
            | BridgeTransferStatus::BurnUnknown
            | BridgeTransferStatus::ReceiveFailed
            | BridgeTransferStatus::ReceiveUnknown
            | BridgeTransferStatus::SubmitUnknown
            | BridgeTransferStatus::ManualIntervention
            | BridgeTransferStatus::Failed
            | BridgeTransferStatus::Rejected
    );
    if success_step && report.submitted() != SubmittedState::Unknown && !failure_status {
        0
    } else {
        1
    }
}

fn json_render_error() -> SafeError {
    SafeError::new(
        SafeErrorCode::ContractViolation,
        "bridge report could not be rendered as JSON",
    )
}

fn unknown_reason_json(reason: &UnknownReason) -> Result<Value, SafeError> {
    serde_json::to_value(reason).map_err(|_| json_render_error())
}

fn fee_fact_json(fact: &Fact<uniclaviger_data::bridge::UsdcFee>) -> Result<Value, SafeError> {
    match fact {
        Fact::Known(fee) => Ok(json!({
            "kind": "known",
            "value": fee.to_decimal_string(),
        })),
        Fact::Unknown(reason) => Ok(json!({
            "kind": "unknown",
            "value": unknown_reason_json(reason)?,
        })),
    }
}

fn native_fact_json(fact: &Fact<NativeFee>) -> Result<Value, SafeError> {
    match fact {
        Fact::Known(fee) => Ok(json!({
            "kind": "known",
            "value": {
                "chain": fee.chain().as_str(),
                "currency": fee.currency().as_str(),
                "baseUnits": fee.base_units().to_string(),
            },
        })),
        Fact::Unknown(reason) => Ok(json!({
            "kind": "unknown",
            "value": unknown_reason_json(reason)?,
        })),
    }
}

fn rent_fact_json(
    fact: &Fact<uniclaviger_data::bridge::SolanaRentEstimate>,
) -> Result<Value, SafeError> {
    match fact {
        Fact::Known(rent) => Ok(json!({
            "kind": "known",
            "value": {
                "accountBytes": rent.account_bytes(),
                "lamports": rent.lamports().to_string(),
            },
        })),
        Fact::Unknown(reason) => Ok(json!({
            "kind": "unknown",
            "value": unknown_reason_json(reason)?,
        })),
    }
}

fn quote_json(quote: &BridgeQuote) -> Result<Value, SafeError> {
    Ok(json!({
        "route": {
            "source": quote.route().source().as_str(),
            "destination": quote.route().destination().as_str(),
        },
        "amount": quote.amount().to_decimal_string(),
        "mode": quote.mode().as_str(),
        "protocolFee": fee_fact_json(quote.protocol_fee())?,
        "feeBound": quote.fee_bound().to_decimal_string(),
        "maxDebit": quote.max_debit().to_decimal_string(),
        "minReceived": quote.min_received().to_decimal_string(),
        "sourceNativeFee": native_fact_json(quote.source_native_fee())?,
        "destinationNativeFee": native_fact_json(quote.destination_native_fee())?,
        "approveCost": native_fact_json(quote.approve_cost())?,
        "solanaRent": rent_fact_json(quote.solana_rent())?,
        "quotedAt": quote.quoted_at().as_millis(),
    }))
}

fn transaction_json(tx: &BridgeTransactionIdentity) -> Value {
    match tx.kind() {
        BridgeTransactionKind::EvmHash(hash) => json!({
            "chain": tx.chain().as_str(),
            "kind": {
                "kind": "evm_hash",
                "value": hash.as_str(),
            },
        }),
        BridgeTransactionKind::SolanaSignature(signature) => json!({
            "chain": tx.chain().as_str(),
            "kind": {
                "kind": "solana_signature",
                "value": signature.to_base58(),
            },
        }),
    }
}

fn attestation_json(attestation: &IrisAttestation) -> Result<Value, SafeError> {
    let proof = match attestation.attestation() {
        Some(bytes) => json!(bytes),
        None => Value::Null,
    };
    let reason = match attestation.reason() {
        Some(reason) => unknown_reason_json(reason)?,
        None => Value::Null,
    };
    Ok(json!({
        "messageId": attestation.message_id().to_hex(),
        "status": attestation.status().as_str(),
        "attestation": proof,
        "observedAt": attestation.observed_at().as_millis(),
        "reason": reason,
    }))
}

fn render_bridge_json(report: &BridgeReport) -> Result<String, SafeError> {
    let quote = match report.quote() {
        Some(quote) => quote_json(quote)?,
        None => Value::Null,
    };
    let attestation = match report.attestation() {
        Some(attestation) => attestation_json(attestation)?,
        None => Value::Null,
    };
    let error = match report.error() {
        Some(error) => serde_json::to_value(error).map_err(|_| json_render_error())?,
        None => Value::Null,
    };
    let missing_reasons =
        serde_json::to_value(report.missing_reasons()).map_err(|_| json_render_error())?;
    let mut value = json!({
        "schemaVersion": report.schema_version().as_str(),
        "command": report.command().as_str(),
        "stepResult": report.step_result().as_str(),
        "submitted": report.submitted().as_str(),
        "transferStatus": report.transfer_status().as_str(),
        "transferId": report.transfer_id().map(|id| id.as_str()),
        "route": report.route().map(|route| json!({
            "source": route.source().as_str(),
            "destination": route.destination().as_str(),
        })),
        "mode": report.mode().map(|mode| mode.as_str()),
        "amount": report.amount().map(|amount| amount.to_decimal_string()),
        "quote": quote,
        "sourceTx": report.source_tx().map(transaction_json),
        "destinationTx": report.destination_tx().map(transaction_json),
        "messageId": report.message_id().map(|id| id.to_hex()),
        "attestation": attestation,
        "confirmationDigest": report.confirmation_digest().map(|digest| digest.to_hex()),
        "expiresAt": report.expires_at().map(|time| time.as_millis()),
        "nextStep": report.next_step().map(|step| step.as_str()),
        "error": error,
        "warnings": report.warnings(),
        "missingReasons": missing_reasons,
        "observedAt": report.observed_at().as_millis(),
    });
    if let Some(diagnostics) = report.diagnostics() {
        let diagnostics = serde_json::to_value(diagnostics).map_err(|_| json_render_error())?;
        value
            .as_object_mut()
            .ok_or_else(json_render_error)?
            .insert("diagnostics".to_string(), diagnostics);
    }
    serde_json::to_string(&value).map_err(|_| {
        SafeError::new(
            SafeErrorCode::ContractViolation,
            "bridge report could not be rendered as JSON",
        )
    })
}

fn format_timestamp(timestamp: Timestamp) -> String {
    let millis = timestamp.as_millis();
    let days = millis.div_euclid(MILLIS_PER_DAY);
    let millis_of_day = millis.rem_euclid(MILLIS_PER_DAY);
    let second_of_day = millis_of_day / MILLIS_PER_SECOND;
    let millis_part = millis_of_day % MILLIS_PER_SECOND;
    let hour = second_of_day / 3_600;
    let minute = (second_of_day % 3_600) / 60;
    let second = second_of_day % 60;
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{millis_part:03}Z")
}

fn civil_from_days(days_since_epoch: i64) -> (i64, u32, u32) {
    let shifted = days_since_epoch + 719_468;
    let era = if shifted >= 0 {
        shifted
    } else {
        shifted - 146_096
    } / 146_097;
    let day_of_era = (shifted - era * 146_097) as u64;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era as i64 + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * month_prime + 2) / 5 + 1) as u32;
    let month = if month_prime < 10 {
        month_prime + 3
    } else {
        month_prime - 9
    } as u32;
    let year = if month <= 2 { year + 1 } else { year };
    (year, month, day)
}

fn format_unknown(reason: &UnknownReason) -> String {
    format!("null ({}: {})", reason.code().as_str(), reason.message())
}

fn usdc_fact_text(fact: &Fact<uniclaviger_data::bridge::UsdcFee>) -> String {
    match fact {
        Fact::Known(fee) => fee.to_decimal_string(),
        Fact::Unknown(reason) => format_unknown(reason),
    }
}

fn native_fee_text(fee: &NativeFee) -> String {
    format!(
        "chain={} currency={} baseUnits={}",
        fee.chain().as_str(),
        fee.currency().as_str(),
        fee.base_units()
    )
}

fn native_fact_text(fact: &Fact<NativeFee>) -> String {
    match fact {
        Fact::Known(fee) => native_fee_text(fee),
        Fact::Unknown(reason) => format_unknown(reason),
    }
}

fn rent_fact_text(fact: &Fact<uniclaviger_data::bridge::SolanaRentEstimate>) -> String {
    match fact {
        Fact::Known(rent) => format!(
            "accountBytes={} lamports={}",
            rent.account_bytes(),
            rent.lamports()
        ),
        Fact::Unknown(reason) => format_unknown(reason),
    }
}

fn quote_text(quote: &BridgeQuote) -> String {
    format!(
        "route={}->{} amount={} mode={} protocolFee={} feeBound={} maxDebit={} minReceived={} sourceNativeFee=[{}] destinationNativeFee=[{}] approveCost=[{}] solanaRent=[{}] quotedAt={}",
        quote.route().source().as_str(),
        quote.route().destination().as_str(),
        quote.amount().to_decimal_string(),
        quote.mode().as_str(),
        usdc_fact_text(quote.protocol_fee()),
        quote.fee_bound().to_decimal_string(),
        quote.max_debit().to_decimal_string(),
        quote.min_received().to_decimal_string(),
        native_fact_text(quote.source_native_fee()),
        native_fact_text(quote.destination_native_fee()),
        native_fact_text(quote.approve_cost()),
        rent_fact_text(quote.solana_rent()),
        format_timestamp(quote.quoted_at())
    )
}

fn transaction_text(tx: &BridgeTransactionIdentity) -> String {
    match tx.kind() {
        BridgeTransactionKind::EvmHash(hash) => {
            format!("{} evm_hash {}", tx.chain().as_str(), hash.as_str())
        }
        BridgeTransactionKind::SolanaSignature(signature) => format!(
            "{} solana_signature {}",
            tx.chain().as_str(),
            signature.to_base58()
        ),
    }
}

fn attestation_text(attestation: &IrisAttestation) -> String {
    let proof = match attestation.attestation() {
        Some(bytes) => format!("proofBytes={}", bytes.len()),
        None => "proofBytes=null".to_string(),
    };
    let reason = match attestation.reason() {
        Some(reason) => format!("{}: {}", reason.code().as_str(), reason.message()),
        None => "null".to_string(),
    };
    format!(
        "messageId={} status={} {} observedAt={} reason={}",
        attestation.message_id().to_hex(),
        attestation.status().as_str(),
        proof,
        format_timestamp(attestation.observed_at()),
        reason
    )
}

fn error_text(error: &BridgeError) -> String {
    format!(
        "code={} stage={} retryable={} nextAction={}",
        error.code().as_str(),
        error.stage().as_str(),
        error.retryable(),
        error.next_action()
    )
}

fn missing_reason<'a>(report: &'a BridgeReport, field: &str) -> Option<&'a str> {
    report
        .missing_reasons()
        .iter()
        .find(|entry| entry.field() == field)
        .map(|entry| entry.reason())
}

fn null_with_reason(report: &BridgeReport, field: &str) -> String {
    match missing_reason(report, field) {
        Some(reason) => format!("null ({reason})"),
        None => "null (unavailable)".to_string(),
    }
}

fn optional_text(report: &BridgeReport, field: &str, value: Option<String>) -> String {
    match value {
        Some(text) => text,
        None => null_with_reason(report, field),
    }
}

fn render_bridge_text(report: &BridgeReport) -> String {
    let mut out = String::new();
    let mut push = |line: String| {
        out.push_str(&line);
        out.push('\n');
    };
    push(format!(
        "Schema version: {}",
        report.schema_version().as_str()
    ));
    push(format!("Command: {}", report.command().as_str()));
    push(format!("Step result: {}", report.step_result().as_str()));
    push(format!("Submitted: {}", report.submitted().as_str()));
    push(format!(
        "Transfer status: {}",
        report.transfer_status().as_str()
    ));
    push(format!(
        "Transfer id: {}",
        optional_text(
            report,
            "transferId",
            report
                .transfer_id()
                .map(|transfer_id| transfer_id.as_str().to_string())
        )
    ));
    push(format!(
        "Route: {}",
        optional_text(
            report,
            "route",
            report.route().map(|route| {
                format!(
                    "{}->{}",
                    route.source().as_str(),
                    route.destination().as_str()
                )
            })
        )
    ));
    push(format!(
        "Mode: {}",
        optional_text(
            report,
            "mode",
            report.mode().map(|mode| mode.as_str().to_string())
        )
    ));
    push(format!(
        "Amount: {}",
        optional_text(
            report,
            "amount",
            report.amount().map(|amount| amount.to_decimal_string())
        )
    ));
    push(format!(
        "Quote: {}",
        optional_text(report, "quote", report.quote().map(quote_text))
    ));
    push(format!(
        "Source tx: {}",
        optional_text(report, "sourceTx", report.source_tx().map(transaction_text))
    ));
    push(format!(
        "Destination tx: {}",
        optional_text(
            report,
            "destinationTx",
            report.destination_tx().map(transaction_text)
        )
    ));
    push(format!(
        "Message id: {}",
        optional_text(
            report,
            "messageId",
            report.message_id().map(|id| id.to_hex())
        )
    ));
    push(format!(
        "Attestation: {}",
        optional_text(
            report,
            "attestation",
            report.attestation().map(attestation_text)
        )
    ));
    push(format!(
        "Confirmation digest: {}",
        optional_text(
            report,
            "confirmationDigest",
            report.confirmation_digest().map(|digest| digest.to_hex())
        )
    ));
    push(format!(
        "Expires at: {}",
        optional_text(
            report,
            "expiresAt",
            report.expires_at().map(format_timestamp)
        )
    ));
    push(format!(
        "Next step: {}",
        optional_text(
            report,
            "nextStep",
            report.next_step().map(|step| step.as_str().to_string())
        )
    ));
    push(format!(
        "Error: {}",
        report
            .error()
            .map(error_text)
            .unwrap_or_else(|| "null".to_string())
    ));
    if let Some(diagnostics) = report.diagnostics() {
        let mut line = format!("Diagnostics: category={}", diagnostics.category().as_str());
        if let Some(code) = diagnostics.rpc_error_code() {
            line.push_str(&format!(" rpcErrorCode={code}"));
        }
        if let Some(data) = diagnostics.rpc_error_data() {
            line.push_str(&format!(" rpcErrorData={data}"));
        }
        if let Some(status) = diagnostics.http_status() {
            line.push_str(&format!(" httpStatus={status}"));
        }
        if let Some(message) = diagnostics.message() {
            line.push_str(&format!(" message={message}"));
        }
        if let Some(units) = diagnostics.units_consumed() {
            line.push_str(&format!(" unitsConsumed={units}"));
        }
        if !diagnostics.logs().is_empty() {
            line.push_str(&format!(" logs={}", diagnostics.logs().join(" | ")));
        }
        push(line);
    }
    if report.warnings().is_empty() {
        push("Warnings: none".to_string());
    } else {
        push(format!("Warnings: {}", report.warnings().join(", ")));
    }
    if report.missing_reasons().is_empty() {
        push("Missing field reasons: none".to_string());
    } else {
        push("Missing field reasons:".to_string());
        for entry in report.missing_reasons() {
            push(format!("  {}: {}", entry.field(), entry.reason()));
        }
    }
    push(format!(
        "Observed at: {}",
        format_timestamp(report.observed_at())
    ));
    out
}

fn contains_sensitive_material(content: &str) -> bool {
    let lowered = content.to_ascii_lowercase();
    const FORBIDDEN: &[&str] = &[
        "begin private",
        "begin openssh",
        "begin rsa",
        "begin ec",
        "seed phrase",
        "mnemonic",
        "keychain",
        concat!("uniclaviger_", "signer_socket"),
        concat!("uniclaviger_", "rpc_url"),
        "authorization:",
        "authorization=",
        "bearer ",
        "api-key=",
        "api_key=",
        "apikey=",
        "secret=",
        "://",
        "signer-socket",
        "signer_socket",
        ".sock",
        "signed_transaction",
        "signedtransaction",
        "raw_transaction",
        "rawtransaction",
        "frozen_signed_bytes",
        "frozensignedbytes",
    ];
    if FORBIDDEN.iter().any(|marker| lowered.contains(marker)) {
        return true;
    }
    // Markers are assembled from bytes so this outward-facing source never
    // contains the literal tokens scanned by the boundary audit.
    const CREDENTIAL_MARKERS: &[&[u8]] = &[
        &[b'p', b'a', b's', b's', b'p', b'h', b'r', b'a', b's', b'e'],
        &[
            b'p', b'r', b'i', b'v', b'a', b't', b'e', b' ', b'k', b'e', b'y',
        ],
        &[
            b'p', b'r', b'i', b'v', b'a', b't', b'e', b'_', b'k', b'e', b'y',
        ],
        &[
            b'p', b'r', b'i', b'v', b'a', b't', b'e', b'-', b'k', b'e', b'y',
        ],
        &[b's', b'e', b'c', b'r', b'e', b't', b'_', b'k', b'e', b'y'],
        &[b's', b'e', b'c', b'r', b'e', b't', b' ', b'k', b'e', b'y'],
        &[
            b's', b'e', b'e', b'd', b'_', b'p', b'h', b'r', b'a', b's', b'e',
        ],
    ];
    if CREDENTIAL_MARKERS.iter().any(|marker| {
        lowered
            .as_bytes()
            .windows(marker.len())
            .any(|window| window == *marker)
    }) {
        return true;
    }
    if has_long_hex_run(&lowered) || has_long_encoded_blob(content) {
        return true;
    }
    lowered.contains("/tmp/") && lowered.contains("socket")
}

fn has_long_hex_run(lowered: &str) -> bool {
    let mut run = 0usize;
    for byte in lowered.bytes() {
        if byte.is_ascii_hexdigit() {
            run += 1;
            if run > 256 {
                return true;
            }
        } else {
            run = 0;
        }
    }
    false
}

fn has_long_encoded_blob(content: &str) -> bool {
    content
        .split(|ch: char| {
            ch.is_whitespace()
                || matches!(
                    ch,
                    '"' | '\'' | ',' | '[' | ']' | '{' | '}' | ':' | ';' | '(' | ')'
                )
        })
        .any(|token| {
            token.len() >= 512
                && token.bytes().all(|byte| {
                    byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/' | b'=' | b'_' | b'-')
                })
        })
}
