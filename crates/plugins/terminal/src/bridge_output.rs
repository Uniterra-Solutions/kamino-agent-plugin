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
    BridgeCommand, BridgeError, BridgeNextStep, BridgeQuote, BridgeReport,
    BridgeSimulationDiagnosticCategory, BridgeStage, BridgeStepResult, BridgeTransactionIdentity,
    BridgeTransactionKind, BridgeTransferStatus, Fact, IrisAttestation, IrisAttestationStatus,
    NativeCurrency, NativeFee, SubmittedState, UnknownReason, UnknownReasonCode,
};
use uniclaviger_data::contracts::{OutputMode, ProcessResult, RenderedOutput};
use uniclaviger_data::shapes::{SafeError, SafeErrorCode};

use crate::task::{advance_projection, output_projection_flow};
use crate::{contains_sensitive_bridge_material, format_timestamp};

fn command_label(command: BridgeCommand) -> &'static str {
    match command {
        BridgeCommand::Routes => "routes",
        BridgeCommand::Quote => "quote",
        BridgeCommand::Prepare => "prepare",
        BridgeCommand::Approve => "approve",
        BridgeCommand::Burn => "burn",
        BridgeCommand::Status => "status",
        BridgeCommand::Resume => "resume",
        BridgeCommand::Reattest => "reattest",
        BridgeCommand::Receive => "receive",
    }
}

fn step_result_label(result: BridgeStepResult) -> &'static str {
    match result {
        BridgeStepResult::Simulated => "simulated",
        BridgeStepResult::Confirmed => "confirmed",
        BridgeStepResult::Refused => "refused",
        BridgeStepResult::SimulationFailed => "simulation_failed",
        BridgeStepResult::NeedsPreview => "needs_preview",
        BridgeStepResult::Failed => "failed",
        BridgeStepResult::Rejected => "rejected",
        BridgeStepResult::Pending => "pending",
        BridgeStepResult::Unknown => "unknown",
        BridgeStepResult::Completed => "completed",
    }
}

fn submitted_label(submitted: SubmittedState) -> &'static str {
    match submitted {
        SubmittedState::False => "false",
        SubmittedState::True => "true",
        SubmittedState::Unknown => "unknown",
    }
}

fn transfer_status_label(status: BridgeTransferStatus) -> &'static str {
    match status {
        BridgeTransferStatus::Precheck => "precheck",
        BridgeTransferStatus::Quoted => "quoted",
        BridgeTransferStatus::ApproveNeeded => "approve_needed",
        BridgeTransferStatus::ApproveSkipped => "approve_skipped",
        BridgeTransferStatus::ApproveSimulated => "approve_simulated",
        BridgeTransferStatus::ApproveConfirmed => "approve_confirmed",
        BridgeTransferStatus::BurnSimulated => "burn_simulated",
        BridgeTransferStatus::BurnConfirmed => "burn_confirmed",
        BridgeTransferStatus::BurnFailed => "burn_failed",
        BridgeTransferStatus::BurnUnknown => "burn_unknown",
        BridgeTransferStatus::AttestationPending => "attestation_pending",
        BridgeTransferStatus::AttestationExpired => "attestation_expired",
        BridgeTransferStatus::AttestationReady => "attestation_ready",
        BridgeTransferStatus::ReceiveSimulated => "receive_simulated",
        BridgeTransferStatus::ReceiveConfirmed => "receive_confirmed",
        BridgeTransferStatus::ReceiveFailed => "receive_failed",
        BridgeTransferStatus::ReceiveUnknown => "receive_unknown",
        BridgeTransferStatus::SubmitUnknown => "submit_unknown",
        BridgeTransferStatus::Completed => "completed",
        BridgeTransferStatus::ManualIntervention => "manual_intervention",
        BridgeTransferStatus::Failed => "failed",
        BridgeTransferStatus::Rejected => "rejected",
    }
}

fn next_step_label(step: BridgeNextStep) -> &'static str {
    match step {
        BridgeNextStep::FixInput => "fix_input",
        BridgeNextStep::Precheck => "precheck",
        BridgeNextStep::Quote => "quote",
        BridgeNextStep::Approve => "approve",
        BridgeNextStep::Burn => "burn",
        BridgeNextStep::WaitForAttestation => "wait_for_attestation",
        BridgeNextStep::RequestReattestation => "request_reattestation",
        BridgeNextStep::Receive => "receive",
        BridgeNextStep::Resume => "resume",
        BridgeNextStep::CheckStatus => "check_status",
        BridgeNextStep::ManualIntervention => "manual_intervention",
        BridgeNextStep::Complete => "complete",
    }
}

fn stage_label(stage: BridgeStage) -> &'static str {
    match stage {
        BridgeStage::Parse => "parse",
        BridgeStage::Resolve => "resolve",
        BridgeStage::Precheck => "precheck",
        BridgeStage::Quote => "quote",
        BridgeStage::Approve => "approve",
        BridgeStage::Burn => "burn",
        BridgeStage::Simulate => "simulate",
        BridgeStage::Preview => "preview",
        BridgeStage::Execute => "execute",
        BridgeStage::Sign => "sign",
        BridgeStage::Submit => "submit",
        BridgeStage::Attest => "attest",
        BridgeStage::Status => "status",
        BridgeStage::Resume => "resume",
        BridgeStage::Receive => "receive",
        BridgeStage::Confirm => "confirm",
        BridgeStage::Store => "store",
        BridgeStage::Project => "project",
    }
}

fn reason_code_label(code: UnknownReasonCode) -> &'static str {
    match code {
        UnknownReasonCode::SourceUnavailable => "source_unavailable",
        UnknownReasonCode::RateLimited => "rate_limited",
        UnknownReasonCode::TimedOut => "timed_out",
        UnknownReasonCode::NotQueried => "not_queried",
        UnknownReasonCode::PendingAttestation => "pending_attestation",
        UnknownReasonCode::MissingEvidence => "missing_evidence",
        UnknownReasonCode::NotApplicable => "not_applicable",
        UnknownReasonCode::UnsupportedFormat => "unsupported_format",
        UnknownReasonCode::InsufficientData => "insufficient_data",
    }
}

fn currency_label(currency: NativeCurrency) -> &'static str {
    match currency {
        NativeCurrency::Eth => "eth",
        NativeCurrency::Sol => "sol",
    }
}

fn attestation_status_label(status: IrisAttestationStatus) -> &'static str {
    match status {
        IrisAttestationStatus::Pending => "pending",
        IrisAttestationStatus::Ready => "ready",
        IrisAttestationStatus::Expired => "expired",
        IrisAttestationStatus::FastExpired => "fast_expired",
        IrisAttestationStatus::RateLimited => "rate_limited",
        IrisAttestationStatus::Unavailable => "unavailable",
    }
}

fn diagnostic_category_label(category: BridgeSimulationDiagnosticCategory) -> &'static str {
    match category {
        BridgeSimulationDiagnosticCategory::RpcRequestError => "rpc_request_error",
        BridgeSimulationDiagnosticCategory::RpcRejected => "rpc_rejected",
        BridgeSimulationDiagnosticCategory::HttpRejected => "http_rejected",
        BridgeSimulationDiagnosticCategory::TransportError => "transport_error",
        BridgeSimulationDiagnosticCategory::Timeout => "timeout",
        BridgeSimulationDiagnosticCategory::LocalValidation => "local_validation",
        BridgeSimulationDiagnosticCategory::Precondition => "precondition",
        BridgeSimulationDiagnosticCategory::ProgramRejected => "program_rejected",
        BridgeSimulationDiagnosticCategory::RpcUnavailable => "rpc_unavailable",
        BridgeSimulationDiagnosticCategory::MalformedResponse => "malformed_response",
        BridgeSimulationDiagnosticCategory::IrisTransportError => "iris_transport_error",
        BridgeSimulationDiagnosticCategory::IrisHttpError => "iris_http_error",
        BridgeSimulationDiagnosticCategory::IrisNonJsonResponse => "iris_non_json_response",
        BridgeSimulationDiagnosticCategory::IrisShapeMismatch => "iris_shape_mismatch",
        BridgeSimulationDiagnosticCategory::Other => "other",
    }
}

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
        if contains_sensitive_bridge_material(&content) {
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
                "currency": currency_label(fee.currency()),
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
        "status": attestation_status_label(attestation.status()),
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
        "command": command_label(report.command()),
        "stepResult": step_result_label(report.step_result()),
        "submitted": submitted_label(report.submitted()),
        "transferStatus": transfer_status_label(report.transfer_status()),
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
        "nextStep": report.next_step().map(next_step_label),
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

fn format_unknown(reason: &UnknownReason) -> String {
    format!(
        "null ({}: {})",
        reason_code_label(reason.code()),
        reason.message()
    )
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
        currency_label(fee.currency()),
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
        Some(reason) => format!("{}: {}", reason_code_label(reason.code()), reason.message()),
        None => "null".to_string(),
    };
    format!(
        "messageId={} status={} {} observedAt={} reason={}",
        attestation.message_id().to_hex(),
        attestation_status_label(attestation.status()),
        proof,
        format_timestamp(attestation.observed_at()),
        reason
    )
}

fn error_text(error: &BridgeError) -> String {
    format!(
        "code={} stage={} retryable={} nextAction={}",
        error.code().as_str(),
        stage_label(error.stage()),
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
    push(format!("Command: {}", command_label(report.command())));
    push(format!(
        "Step result: {}",
        step_result_label(report.step_result())
    ));
    push(format!(
        "Submitted: {}",
        submitted_label(report.submitted())
    ));
    push(format!(
        "Transfer status: {}",
        transfer_status_label(report.transfer_status())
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
            report
                .next_step()
                .map(|step| next_step_label(step).to_string())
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
        let mut line = format!(
            "Diagnostics: category={}",
            diagnostic_category_label(diagnostics.category())
        );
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
