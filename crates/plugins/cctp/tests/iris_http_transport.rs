//! Iris HTTP transport contract, fail-closed response classification and real
//! read-only capture replay tests. No network is used; every raw capture is
//! loaded from fixtures/iris-http after SHA-256 verification.

use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;

use serde_json::Value;
use uniclaviger_cctp::{
    CctpErrorCode, IRIS_USER_AGENT, IrisAttestationRequest, IrisAttestationResultClass,
    IrisConfig, IrisFailureCategory, IrisHttpRequest, IrisHttpResponse, IrisHttpTransport,
    IrisTransportError, ReadAttestationTask, ReadFastAllowanceTask, ReadFeesTask,
    ResolveEndpointInput, ResolveEndpointOutcome, ResolveEndpointTask, read_attestation_flow,
    read_fast_allowance_flow, read_fees_flow,
};
use uniclaviger_data::bridge::{
    BridgeChain, BridgeRoute, BridgeSimulationDiagnosticCategory, CctpDomain, MessageId,
    UnknownReasonCode,
};
use uniclaviger_data::shapes::Timestamp;

const OBSERVED_AT: i64 = 1_700_000_000_000;

fn fixture_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../fixtures/iris-http")
}

fn load_manifest() -> Value {
    let path = fixture_dir().join("manifest.json");
    let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    serde_json::from_str(&text).expect("parse iris manifest")
}

fn capture(id: &str) -> (IrisHttpResponse, Value) {
    let manifest = load_manifest();
    let entry = manifest["captures"]
        .as_array()
        .unwrap()
        .iter()
        .find(|capture| capture["id"].as_str() == Some(id))
        .unwrap_or_else(|| panic!("missing capture {id}"))
        .clone();
    let raw_path = fixture_dir().join(entry["path"].as_str().unwrap());
    let bytes = fs::read(&raw_path).unwrap_or_else(|e| panic!("read {}: {e}", raw_path.display()));
    assert_eq!(
        entry["sha256"].as_str().unwrap(),
        sha256_hex(&bytes),
        "{id}: capture sha256 mismatch"
    );
    let body = String::from_utf8(bytes).expect("capture is UTF-8");
    let response = IrisHttpResponse::new(
        u16::try_from(entry["httpStatus"].as_u64().unwrap()).unwrap(),
        body,
    )
    .with_content_type(entry["contentType"].as_str().unwrap());
    (response, entry)
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

struct RecordingTransport {
    response: Result<IrisHttpResponse, IrisTransportError>,
    requests: RefCell<Vec<IrisHttpRequest>>,
}

impl RecordingTransport {
    fn new(response: Result<IrisHttpResponse, IrisTransportError>) -> Self {
        Self {
            response,
            requests: RefCell::new(Vec::new()),
        }
    }
}

impl IrisHttpTransport for RecordingTransport {
    fn get(&self, request: &IrisHttpRequest) -> Result<IrisHttpResponse, IrisTransportError> {
        self.requests.borrow_mut().push(request.clone());
        self.response.clone()
    }
}

fn resolve_endpoint(base_url: &str) -> Result<IrisConfig, uniclaviger_data::shapes::SafeError> {
    match ResolveEndpointTask::new().run(ResolveEndpointInput {
        base_url: base_url.to_string(),
    }) {
        ResolveEndpointOutcome::Endpoint(config) => Ok(config),
        ResolveEndpointOutcome::Rejected(error) => Err(error),
    }
}

fn config_for(base_url: &str) -> IrisConfig {
    resolve_endpoint(base_url).expect("valid Iris endpoint")
}

fn request(tx: &str, expected: Option<MessageId>) -> IrisAttestationRequest {
    IrisAttestationRequest {
        source_domain: CctpDomain::new(5).unwrap(),
        transaction_hash: tx.to_string(),
        expected_message_id: expected,
    }
}

const TX: &str =
    "35Uy5UnGB8dV26x5WqMeD66PK3kcE9N2tXGdAk4jifFiLztiLczc4Qzx7Gf9Y2cPGsgY8jMFfoDc239842e7NNm";

#[test]
fn every_iris_query_request_carries_explicit_user_agent_and_accept_headers() {
    assert!(resolve_endpoint("").is_err());
    assert!(resolve_endpoint("ftp://iris.invalid").is_err());
    assert!(resolve_endpoint("https://iris-api.circle.com/a b").is_err());
    assert_eq!(
        config_for("https://iris-api.circle.com/").base_url(),
        "https://iris-api.circle.com"
    );
    let config = config_for("https://iris-api.circle.com");
    let route = BridgeRoute::new(BridgeChain::SolanaMainnetBeta, BridgeChain::ArbitrumOne);
    let transport = RecordingTransport::new(Ok(IrisHttpResponse::new(404, "{}")));
    let _ = ReadFeesTask::new(&transport, config.clone()).run(route);
    let _ = ReadFastAllowanceTask::new(&transport, config.clone()).run();
    let _ = ReadAttestationTask::new(&transport, config.clone()).run(
        &request(TX, None),
        Timestamp::from_millis(OBSERVED_AT),
        Some(1),
    );
    let requests = transport.requests.borrow();
    assert_eq!(requests.len(), 3);
    let expected_agent = format!("uniclaviger/{}", env!("CARGO_PKG_VERSION"));
    assert_eq!(IRIS_USER_AGENT, expected_agent);
    for sent in requests.iter() {
        assert_eq!(sent.header("user-agent"), Some(expected_agent.as_str()));
        assert_eq!(sent.header("accept"), Some("application/json"));
    }
}

#[test]
fn iris_http_403_cloudflare_1010_is_structured_retryable_and_not_unsupported_format() {
    let (response, entry) = capture("iris.cloudflare-block-403-1010");
    let transport = RecordingTransport::new(Ok(response));
    let task = ReadAttestationTask::new(
        &transport,
        config_for("https://iris-api.circle.com"),
    );
    let outcome = task.run(
        &request(entry["query"]["transactionHash"].as_str().unwrap(), None),
        Timestamp::from_millis(OBSERVED_AT),
        Some(1),
    );
    assert_eq!(
        outcome.result_class,
        IrisAttestationResultClass::Unavailable
    );
    assert_eq!(
        outcome.terminal,
        read_attestation_flow::State::HttpError
    );
    assert_eq!(outcome.error_code, Some(CctpErrorCode::SourceUnavailable));
    let reason = outcome.reason.as_ref().expect("reason");
    assert_eq!(reason.code(), UnknownReasonCode::SourceUnavailable);
    assert_ne!(reason.code(), UnknownReasonCode::UnsupportedFormat);
    assert!(reason.message().contains("403"));
    assert!(reason.message().contains("1010"));
    assert!(outcome.preserve_progress);
    assert_eq!(outcome.next_action.as_deref(), Some("wait_and_retry"));
    let diagnostic = outcome.diagnostic.as_ref().expect("diagnostic");
    assert_eq!(diagnostic.category, IrisFailureCategory::HttpError);
    assert_eq!(diagnostic.category.as_str(), "iris_http_error");
    assert_eq!(diagnostic.http_status, Some(403));
    assert!(diagnostic.message.as_deref().unwrap().contains("1010"));
    let projected = diagnostic
        .bridge_diagnostics()
        .expect("projected Iris diagnostic");
    assert_eq!(
        projected.category(),
        BridgeSimulationDiagnosticCategory::IrisHttpError
    );
    assert_eq!(projected.http_status(), Some(403));
    assert_eq!(projected.message(), Some("Iris HTTP 403 error code: 1010"));
}

#[test]
fn iris_non_json_html_and_json_shape_mismatch_are_distinct_fail_closed_classes() {
    let config = config_for("https://iris-api.circle.com");
    let html = RecordingTransport::new(Ok(IrisHttpResponse::new(
        200,
        "<html><body>maintenance</body></html>",
    )
    .with_content_type("text/html; charset=utf-8")));
    let task = ReadAttestationTask::new(&html, config.clone());
    let outcome = task.run(
        &request(TX, None),
        Timestamp::from_millis(OBSERVED_AT),
        Some(1),
    );
    assert_eq!(
        outcome.result_class,
        IrisAttestationResultClass::Unavailable
    );
    assert_eq!(
        outcome.terminal,
        read_attestation_flow::State::NonJson
    );
    assert_eq!(outcome.error_code, Some(CctpErrorCode::InvalidAttestation));
    assert_eq!(
        outcome.reason.as_ref().unwrap().code(),
        UnknownReasonCode::UnsupportedFormat
    );
    let diagnostic = outcome.diagnostic.as_ref().expect("diagnostic");
    assert_eq!(diagnostic.category, IrisFailureCategory::NonJsonResponse);
    assert_eq!(diagnostic.http_status, Some(200));
    assert!(diagnostic.message.as_deref().unwrap().contains("HTML"));
    assert_eq!(
        diagnostic
            .bridge_diagnostics()
            .expect("projected Iris diagnostic")
            .category(),
        BridgeSimulationDiagnosticCategory::IrisNonJsonResponse
    );

    let shape =
        RecordingTransport::new(Ok(IrisHttpResponse::new(200, r#"{"unexpected":true}"#)
            .with_content_type("application/json")));
    let task = ReadAttestationTask::new(&shape, config.clone());
    let outcome = task.run(
        &request(TX, None),
        Timestamp::from_millis(OBSERVED_AT),
        Some(1),
    );
    assert_eq!(
        outcome.result_class,
        IrisAttestationResultClass::Unavailable
    );
    assert_eq!(
        outcome.terminal,
        read_attestation_flow::State::ShapeMismatch
    );
    assert_eq!(outcome.error_code, Some(CctpErrorCode::InvalidAttestation));
    assert_eq!(
        outcome.reason.as_ref().unwrap().code(),
        UnknownReasonCode::InsufficientData
    );
    let diagnostic = outcome.diagnostic.as_ref().expect("diagnostic");
    assert_eq!(diagnostic.category, IrisFailureCategory::ShapeMismatch);
    assert_eq!(diagnostic.http_status, Some(200));
    assert_eq!(
        diagnostic
            .bridge_diagnostics()
            .expect("projected Iris diagnostic")
            .category(),
        BridgeSimulationDiagnosticCategory::IrisShapeMismatch
    );
    assert!(outcome.preserve_progress);
    assert_eq!(outcome.next_action.as_deref(), Some("wait_and_retry"));
}

#[test]
fn iris_timeout_rate_limit_and_server_error_keep_fixed_decision_paths() {
    let config = config_for("https://iris-api.circle.com");
    let timeout = RecordingTransport::new(Err(IrisTransportError::Timeout));
    let task = ReadAttestationTask::new(&timeout, config.clone());
    let outcome = task.run(
        &request(TX, None),
        Timestamp::from_millis(OBSERVED_AT),
        Some(1),
    );
    assert_eq!(outcome.error_code, Some(CctpErrorCode::TimedOut));
    assert_eq!(
        outcome.result_class,
        IrisAttestationResultClass::Unavailable
    );
    assert_eq!(
        outcome.terminal,
        read_attestation_flow::State::TransportError
    );
    assert!(outcome.preserve_progress);
    let timeout_diagnostic = outcome.diagnostic.as_ref().unwrap();
    assert_eq!(
        timeout_diagnostic.category,
        IrisFailureCategory::TransportTimeout
    );
    assert_eq!(
        timeout_diagnostic
            .bridge_diagnostics()
            .expect("projected Iris diagnostic")
            .category(),
        BridgeSimulationDiagnosticCategory::IrisTransportError
    );
    let long = format!("iris {}", "x".repeat(400));
    let projected = uniclaviger_cctp::IrisDiagnostic {
        category: IrisFailureCategory::TransportUnavailable,
        http_status: None,
        message: Some(format!("https://user:pass@iris.invalid?key=secret {long}")),
    }
    .bridge_diagnostics()
    .expect("bounded diagnostic");
    assert_eq!(
        projected.category(),
        BridgeSimulationDiagnosticCategory::IrisTransportError
    );
    let message = projected.message().unwrap();
    assert!(!message.contains("secret"));
    assert!(message.chars().count() <= 256);
    assert!(!message.contains('\n'));

    let limited =
        RecordingTransport::new(Ok(IrisHttpResponse::new(429, "{}").with_retry_after(300)));
    let task = ReadAttestationTask::new(&limited, config.clone());
    let outcome = task.run(
        &request(TX, None),
        Timestamp::from_millis(OBSERVED_AT),
        Some(1),
    );
    assert_eq!(
        outcome.result_class,
        IrisAttestationResultClass::RateLimited
    );
    assert_eq!(
        outcome.terminal,
        read_attestation_flow::State::RateLimited
    );
    assert_eq!(outcome.error_code, Some(CctpErrorCode::RateLimited));
    assert_eq!(outcome.retry_after_seconds, Some(300));
    assert!(outcome.diagnostic.is_none());

    let server = RecordingTransport::new(Ok(IrisHttpResponse::new(503, r#"{"error":"down"}"#)));
    let task = ReadAttestationTask::new(&server, config);
    let outcome = task.run(
        &request(TX, None),
        Timestamp::from_millis(OBSERVED_AT),
        Some(1),
    );
    assert_eq!(
        outcome.result_class,
        IrisAttestationResultClass::Unavailable
    );
    assert_eq!(outcome.terminal, read_attestation_flow::State::HttpError);
    assert_eq!(outcome.error_code, Some(CctpErrorCode::SourceUnavailable));
    let diagnostic = outcome.diagnostic.as_ref().expect("diagnostic");
    assert_eq!(diagnostic.category, IrisFailureCategory::HttpError);
    assert_eq!(diagnostic.http_status, Some(503));
}

#[test]
fn iris_fee_and_allowance_share_the_same_http_and_response_classification() {
    let config = config_for("https://iris-api.circle.com");
    let route = BridgeRoute::new(BridgeChain::SolanaMainnetBeta, BridgeChain::ArbitrumOne);
    let forbidden = RecordingTransport::new(Ok(IrisHttpResponse::new(403, "error code: 1010\n")
        .with_content_type("text/plain; charset=UTF-8")));
    let fees = ReadFeesTask::new(&forbidden, config.clone()).run(route);
    assert_eq!(fees.terminal, read_fees_flow::State::HttpError);
    assert_eq!(fees.error_code, Some(CctpErrorCode::QuoteUnavailable));
    assert_eq!(
        fees.reason.as_ref().unwrap().code(),
        UnknownReasonCode::SourceUnavailable
    );
    assert_eq!(
        fees.diagnostic.as_ref().unwrap().category,
        IrisFailureCategory::HttpError
    );
    assert_eq!(fees.diagnostic.as_ref().unwrap().http_status, Some(403));
    let allowance = ReadFastAllowanceTask::new(&forbidden, config.clone()).run();
    assert_eq!(
        allowance.terminal,
        read_fast_allowance_flow::State::HttpError
    );
    assert_eq!(allowance.error_code, Some(CctpErrorCode::QuoteUnavailable));
    assert_eq!(
        allowance.diagnostic.as_ref().unwrap().http_status,
        Some(403)
    );

    let html = RecordingTransport::new(Ok(
        IrisHttpResponse::new(200, "<html>blocked</html>").with_content_type("text/html")
    ));
    let fees = ReadFeesTask::new(&html, config.clone()).run(route);
    assert_eq!(fees.terminal, read_fees_flow::State::NonJson);
    assert_eq!(
        fees.diagnostic.as_ref().unwrap().category,
        IrisFailureCategory::NonJsonResponse
    );
    let allowance = ReadFastAllowanceTask::new(&html, config.clone()).run();
    assert_eq!(allowance.terminal, read_fast_allowance_flow::State::NonJson);
    assert_eq!(
        allowance.diagnostic.as_ref().unwrap().category,
        IrisFailureCategory::NonJsonResponse
    );

    let shape = RecordingTransport::new(Ok(IrisHttpResponse::new(200, r#"{"bad":1}"#)));
    let fees = ReadFeesTask::new(&shape, config.clone()).run(route);
    assert_eq!(fees.terminal, read_fees_flow::State::ShapeMismatch);
    assert_eq!(
        fees.diagnostic.as_ref().unwrap().category,
        IrisFailureCategory::ShapeMismatch
    );
    let allowance = ReadFastAllowanceTask::new(&shape, config.clone()).run();
    assert_eq!(
        allowance.terminal,
        read_fast_allowance_flow::State::ShapeMismatch
    );
    assert_eq!(
        allowance.diagnostic.as_ref().unwrap().category,
        IrisFailureCategory::ShapeMismatch
    );
}

#[test]
fn real_ready_capture_replays_as_ready_with_zero_expiration_block() {
    let (response, entry) = capture("iris.attestation.ready-real");
    let message_id =
        MessageId::parse_hex(entry["expected"]["messageId"].as_str().unwrap()).unwrap();
    let transport = RecordingTransport::new(Ok(response));
    let task = ReadAttestationTask::new(
        &transport,
        config_for("https://iris-api.circle.com"),
    );
    let outcome = task.run(
        &request(TX, Some(message_id)),
        Timestamp::from_millis(OBSERVED_AT),
        Some(1),
    );
    assert_eq!(outcome.result_class, IrisAttestationResultClass::Ready);
    assert_eq!(outcome.error_code, None);
    assert!(outcome.reason.is_none());
    assert!(outcome.diagnostic.is_none());
    assert_eq!(outcome.message_id, Some(message_id));
    let attestation = outcome.attestation.as_ref().expect("attestation");
    assert_eq!(attestation.attestation().map(<[u8]>::len), Some(130));
    assert_eq!(
        attestation.attestation().unwrap().len() % 65,
        0,
        "real ready proof must be a multiple of 65-byte signatures"
    );
    assert_eq!(outcome.raw_message.as_ref().map(Vec::len), Some(376));
    assert_eq!(outcome.next_action.as_deref(), Some("simulate_receive"));
    assert!(outcome.preserve_progress);
}

#[test]
fn real_pending_capture_replays_as_pending_without_fake_message_bytes() {
    let (response, entry) = capture("iris.attestation.pending-real");
    let pending_tx = entry["query"]["transactionHash"].as_str().unwrap();
    let message_id =
        MessageId::parse_hex("1026d38e703aff90454d0a74bb803a21fefe139eae97a6a950d3b05248207e05")
            .unwrap();
    let transport = RecordingTransport::new(Ok(response));
    let task = ReadAttestationTask::new(
        &transport,
        config_for("https://iris-api.circle.com"),
    );
    let outcome = task.run(
        &request(pending_tx, Some(message_id)),
        Timestamp::from_millis(OBSERVED_AT),
        Some(1),
    );
    assert_eq!(outcome.result_class, IrisAttestationResultClass::Pending);
    assert_eq!(outcome.error_code, None);
    assert_eq!(
        outcome.reason.as_ref().unwrap().code(),
        UnknownReasonCode::PendingAttestation
    );
    assert_eq!(outcome.message_id, Some(message_id));
    assert!(outcome.attestation.is_some());
    assert!(outcome.raw_message.is_none());
    assert!(outcome.diagnostic.is_none());
    assert!(outcome.preserve_progress);
    assert_eq!(outcome.next_action.as_deref(), Some("wait_and_poll"));
}
