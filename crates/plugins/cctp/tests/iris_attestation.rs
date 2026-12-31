//! Offline fixture verification for Iris public attestation query/status
//! classification (pending, ready, expired, fast expired, rate limited,
//! unavailable) with an injected HTTP transport and fail-closed negative cases.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use serde_json::Value;
use uniclaviger_cctp::{
    CctpErrorCode, IrisAttestationRequest, IrisAttestationResultClass, IrisConfig,
    IrisHttpRequest, IrisHttpResponse, IrisHttpTransport, IrisTransportError, ReadAttestationTask,
    ResolveEndpointInput, ResolveEndpointOutcome, ResolveEndpointTask,
    read_fast_allowance_flow, read_fees_flow, resolve_endpoint_flow,
    read_attestation_flow,
};
use uniclaviger_data::bridge::{CctpDomain, IrisAttestationStatus, MessageId};
use uniclaviger_data::shapes::Timestamp;

const OBSERVED_AT: i64 = 1_700_000_000_000;

fn fixture_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../fixtures/bridge")
}

fn load_json(relative: &str) -> Value {
    let path = fixture_dir().join(relative);
    let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("parse {}: {e}", path.display()))
}

fn message_id_from_fixture(text: &str) -> MessageId {
    let hex = text.strip_prefix("0x").unwrap_or(text);
    MessageId::parse_hex(hex).expect("valid fixture message hash")
}

fn message_hash_by_vector_id() -> BTreeMap<String, MessageId> {
    let messages = load_json("messages/burn-messages.json");
    messages["vectors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|vector| {
            (
                vector["id"].as_str().unwrap().to_string(),
                message_id_from_fixture(vector["value"]["messageHashKeccak256"].as_str().unwrap()),
            )
        })
        .collect()
}

fn message_raw_by_vector_id() -> BTreeMap<String, (String, MessageId)> {
    let messages = load_json("messages/burn-messages.json");
    messages["vectors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|vector| {
            (
                vector["id"].as_str().unwrap().to_string(),
                (
                    vector["value"]["rawHex"].as_str().unwrap().to_string(),
                    message_id_from_fixture(
                        vector["value"]["messageHashKeccak256"].as_str().unwrap(),
                    ),
                ),
            )
        })
        .collect()
}

struct StaticTransport {
    response: Result<IrisHttpResponse, IrisTransportError>,
}

impl IrisHttpTransport for StaticTransport {
    fn get(&self, _request: &IrisHttpRequest) -> Result<IrisHttpResponse, IrisTransportError> {
        self.response.clone()
    }
}

fn fixture_transport(value: &Value) -> StaticTransport {
    let status = value["httpStatus"].as_u64().unwrap() as u16;
    let body = serde_json::to_string(&value["response"]).expect("serialize fixture response");
    let mut response = IrisHttpResponse::new(status, body);
    if let Some(retry_after) = value.get("retryAfterSeconds").and_then(Value::as_u64) {
        response = response.with_retry_after(retry_after);
    }
    StaticTransport {
        response: Ok(response),
    }
}

fn transaction_hash_from_fixture(value: &Value) -> String {
    let url = value["request"]["url"].as_str().unwrap();
    url.split("transactionHash=")
        .nth(1)
        .expect("transaction hash in fixture url")
        .to_string()
}

fn result_class_for(classification: &str) -> IrisAttestationResultClass {
    match classification {
        "pending" => IrisAttestationResultClass::Pending,
        "ready" => IrisAttestationResultClass::Ready,
        "expired" => IrisAttestationResultClass::Expired,
        "fast_expired" => IrisAttestationResultClass::FastExpired,
        "rate_limited" => IrisAttestationResultClass::RateLimited,
        "unavailable" => IrisAttestationResultClass::Unavailable,
        other => panic!("unknown iris classification {other}"),
    }
}

fn config_for(base_url: &str) -> IrisConfig {
    match ResolveEndpointTask::new().run(ResolveEndpointInput {
        base_url: base_url.to_string(),
    }) {
        ResolveEndpointOutcome::Endpoint(config) => config,
        ResolveEndpointOutcome::Rejected(error) => panic!("valid Iris endpoint rejected: {error}"),
    }
}

fn terminal_for_class(class: &str, expected: &Value) -> read_attestation_flow::State {
    match class {
        "pending" => read_attestation_flow::State::Pending,
        "ready" => read_attestation_flow::State::Evidence,
        "expired" => read_attestation_flow::State::Expired,
        "fast_expired" => read_attestation_flow::State::FastExpired,
        "rate_limited" => read_attestation_flow::State::RateLimited,
        "unavailable" => match expected["missingReasons"][0]["reason"].as_str() {
            Some(text) if text.contains("expirationBlock") => {
                read_attestation_flow::State::Expired
            }
            _ => read_attestation_flow::State::Unavailable,
        },
        other => panic!("unknown iris classification {other}"),
    }
}

fn status_for_result(class: IrisAttestationResultClass) -> IrisAttestationStatus {
    match class {
        IrisAttestationResultClass::Pending => IrisAttestationStatus::Pending,
        IrisAttestationResultClass::Ready => IrisAttestationStatus::Ready,
        IrisAttestationResultClass::Expired => IrisAttestationStatus::Expired,
        IrisAttestationResultClass::FastExpired => IrisAttestationStatus::FastExpired,
        IrisAttestationResultClass::RateLimited => IrisAttestationStatus::RateLimited,
        IrisAttestationResultClass::Unavailable => IrisAttestationStatus::Unavailable,
        IrisAttestationResultClass::Refused => panic!("no attestation status for refused"),
    }
}

fn error_code_for_reason(reason: &str) -> CctpErrorCode {
    match reason {
        "AttestationExpired" => CctpErrorCode::AttestationExpired,
        "FastAttestationExpired" => CctpErrorCode::FastAttestationExpired,
        "RateLimited" => CctpErrorCode::RateLimited,
        other => panic!("unexpected fixture reason code {other}"),
    }
}

#[test]
fn iris_attestation_fixture_classifications_are_fail_closed_and_preserve_progress() {
    let fixture = load_json("iris/attestations.json");
    let hashes = message_hash_by_vector_id();
    let config = config_for("https://iris-api.circle.com");
    let standard_id = hashes
        .get("message.valid.ethereum-mainnet->solana-mainnet-beta.standard")
        .copied()
        .unwrap();
    let mut checked = 0;
    for vector in fixture["vectors"].as_array().unwrap() {
        let id = vector["id"].as_str().unwrap();
        let value = &vector["value"];
        let case_kind = value["caseKind"].as_str().unwrap();
        let expected = &value["expected"];
        let expected_class = result_class_for(expected["classification"].as_str().unwrap());
        let expected_id = value
            .get("referenceMessageVectorId")
            .and_then(Value::as_str)
            .and_then(|message_id| hashes.get(message_id))
            .copied()
            .unwrap_or(standard_id);
        let observed_block = value
            .get("observedBlock")
            .and_then(Value::as_str)
            .map(|text| text.parse::<u64>().unwrap())
            .or(Some(24_000_000));
        let transport = fixture_transport(value);
        let task = ReadAttestationTask::new(&transport, config.clone());
        let request = IrisAttestationRequest {
            source_domain: CctpDomain::new(0).unwrap(),
            transaction_hash: transaction_hash_from_fixture(value),
            expected_message_id: Some(expected_id),
        };
        let outcome = task.run(
            &request,
            Timestamp::from_millis(OBSERVED_AT),
            observed_block,
        );
        assert_eq!(outcome.result_class, expected_class, "{id}: result class");
        assert_eq!(
            outcome.terminal,
            terminal_for_class(expected["classification"].as_str().unwrap(), expected),
            "{id}: terminal state"
        );
        assert!(
            outcome.preserve_progress,
            "{id}: progress must be preserved"
        );
        assert_eq!(
            outcome.next_action.as_deref(),
            expected["nextAction"].as_str(),
            "{id}: next action"
        );
        assert_eq!(
            outcome.reattest_allowed,
            expected["reattestAllowed"].as_bool().unwrap_or(false),
            "{id}: reattest allowed"
        );
        if let Some(no_reburn) = expected.get("noReburn").and_then(Value::as_bool) {
            assert_eq!(outcome.no_reburn, no_reburn, "{id}: no reburn");
        }
        match expected.get("reasonCode").and_then(Value::as_str) {
            Some(reason) => {
                assert_eq!(
                    outcome.error_code,
                    Some(error_code_for_reason(reason)),
                    "{id}"
                );
            }
            None => assert!(outcome.error_code.is_none(), "{id}: unexpected error code"),
        }
        let attestation = outcome.attestation.expect("attestation outcome");
        assert_eq!(
            attestation.status(),
            status_for_result(expected_class),
            "{id}: attestation status"
        );
        assert_eq!(
            attestation.message_id(),
            expected_id,
            "{id}: bound message id"
        );
        assert_eq!(
            attestation.observed_at(),
            Timestamp::from_millis(OBSERVED_AT)
        );
        if expected_class == IrisAttestationResultClass::Ready {
            assert!(
                attestation
                    .attestation()
                    .is_some_and(|proof| proof.len() == 65),
                "{id}: ready proof must be 65 bytes"
            );
            assert!(attestation.reason().is_none());
            assert!(outcome.raw_message.is_some());
            assert_eq!(outcome.message_id, Some(expected_id));
        } else {
            assert!(attestation.attestation().is_none(), "{id}: no proof bytes");
            let expected_reason = expected["missingReasons"][0]["reason"].as_str().unwrap();
            assert_eq!(
                attestation.reason().map(|reason| reason.message()),
                Some(expected_reason),
                "{id}: attestation reason"
            );
            assert_eq!(
                outcome.reason.as_ref().map(|reason| reason.message()),
                Some(expected_reason),
                "{id}: outcome reason"
            );
        }
        if case_kind == "rate_limited" {
            assert_eq!(outcome.retry_after_seconds, Some(300));
        }
        checked += 1;
    }
    assert_eq!(
        checked, 6,
        "pending/404/ready/expired/fast-expired/rate-limited"
    );
}

#[test]
fn iris_rejects_substituted_message_and_invalid_proof_length() {
    let fixture = load_json("iris/attestations.json");
    let hashes = message_hash_by_vector_id();
    let messages = message_raw_by_vector_id();
    let ready = fixture["vectors"]
        .as_array()
        .unwrap()
        .iter()
        .find(|vector| vector["id"].as_str() == Some("iris.attestation.ready"))
        .expect("ready vector");
    let standard_id = hashes
        .get("message.valid.ethereum-mainnet->solana-mainnet-beta.standard")
        .copied()
        .unwrap();
    let fast_id = hashes
        .get("message.valid.ethereum-mainnet->solana-mainnet-beta.fast")
        .copied()
        .unwrap();
    let config = config_for("https://iris-api.circle.com");
    let transport = fixture_transport(&ready["value"]);
    let task = ReadAttestationTask::new(&transport, config.clone());
    // Response carries the standard message, but the caller expected the Fast
    // message identity: this is a proof for a different transfer and fails closed.
    let substituted = task.run(
        &IrisAttestationRequest {
            source_domain: CctpDomain::new(0).unwrap(),
            transaction_hash: transaction_hash_from_fixture(&ready["value"]),
            expected_message_id: Some(fast_id),
        },
        Timestamp::from_millis(OBSERVED_AT),
        Some(24_000_000),
    );
    assert_eq!(
        substituted.result_class,
        IrisAttestationResultClass::Refused
    );
    assert_eq!(substituted.error_code, Some(CctpErrorCode::MessageMismatch));
    assert!(substituted.attestation.is_none());
    assert!(substituted.preserve_progress);

    let (standard_raw, _) = messages
        .get("message.valid.ethereum-mainnet->solana-mainnet-beta.standard")
        .cloned()
        .unwrap();
    let invalid_length_body = serde_json::json!({
        "messages": [{
            "attestation": format!("0x{}", "11".repeat(64)),
            "cctpVersion": 2,
            "message": standard_raw,
            "status": "complete"
        }]
    });
    let invalid_transport = StaticTransport {
        response: Ok(IrisHttpResponse::new(
            200,
            serde_json::to_string(&invalid_length_body).unwrap(),
        )),
    };
    let task = ReadAttestationTask::new(&invalid_transport, config);
    let invalid_length = task.run(
        &IrisAttestationRequest {
            source_domain: CctpDomain::new(0).unwrap(),
            transaction_hash: "0x1212121212121212121212121212121212121212121212121212121212121212"
                .to_string(),
            expected_message_id: Some(standard_id),
        },
        Timestamp::from_millis(OBSERVED_AT),
        Some(24_000_000),
    );
    assert_eq!(
        invalid_length.result_class,
        IrisAttestationResultClass::Refused
    );
    assert_eq!(
        invalid_length.error_code,
        Some(CctpErrorCode::InvalidAttestationLength)
    );
    assert!(invalid_length.attestation.is_none());

    // Wrong cctpVersion is rejected as an invalid response, never downgraded.
    let wrong_version_body = serde_json::json!({
        "messages": [{
            "attestation": format!("0x{}", "22".repeat(65)),
            "cctpVersion": 1,
            "message": standard_raw,
            "status": "complete"
        }]
    });
    let wrong_version_transport = StaticTransport {
        response: Ok(IrisHttpResponse::new(
            200,
            serde_json::to_string(&wrong_version_body).unwrap(),
        )),
    };
    let task = ReadAttestationTask::new(
        &wrong_version_transport,
        config_for("https://iris-api.circle.com"),
    );
    let wrong_version = task.run(
        &IrisAttestationRequest {
            source_domain: CctpDomain::new(0).unwrap(),
            transaction_hash: "0x1212121212121212121212121212121212121212121212121212121212121212"
                .to_string(),
            expected_message_id: Some(standard_id),
        },
        Timestamp::from_millis(OBSERVED_AT),
        Some(24_000_000),
    );
    assert_eq!(
        wrong_version.result_class,
        IrisAttestationResultClass::Unavailable
    );
    assert_eq!(
        wrong_version.error_code,
        Some(CctpErrorCode::InvalidAttestation)
    );
}

#[test]
fn iris_transport_errors_timeouts_and_invalid_requests_fail_closed() {
    for spec in [
        &resolve_endpoint_flow::SPEC,
        &read_fees_flow::SPEC,
        &read_fast_allowance_flow::SPEC,
        &read_attestation_flow::SPEC,
    ] {
        assert_eq!(
            uniclaviger_kernel::validate_machine(spec),
            Ok(()),
            "{} is invalid",
            spec.name
        );
        assert!(spec.open.is_empty(), "{} must close open", spec.name);
    }
    let config = config_for("https://iris-api.circle.com");
    let timeout_transport = StaticTransport {
        response: Err(IrisTransportError::Timeout),
    };
    let task = ReadAttestationTask::new(&timeout_transport, config.clone());
    let timeout = task.run(
        &IrisAttestationRequest {
            source_domain: CctpDomain::new(0).unwrap(),
            transaction_hash: "0x1212121212121212121212121212121212121212121212121212121212121212"
                .to_string(),
            expected_message_id: None,
        },
        Timestamp::from_millis(OBSERVED_AT),
        Some(24_000_000),
    );
    assert_eq!(
        timeout.result_class,
        IrisAttestationResultClass::Unavailable
    );
    assert_eq!(timeout.error_code, Some(CctpErrorCode::TimedOut));
    assert!(timeout.preserve_progress);

    let server_error = StaticTransport {
        response: Ok(IrisHttpResponse::new(503, "{\"error\":\"down\"}")),
    };
    let task = ReadAttestationTask::new(&server_error, config.clone());
    let unavailable = task.run(
        &IrisAttestationRequest {
            source_domain: CctpDomain::new(0).unwrap(),
            transaction_hash: "0x1212121212121212121212121212121212121212121212121212121212121212"
                .to_string(),
            expected_message_id: None,
        },
        Timestamp::from_millis(OBSERVED_AT),
        Some(24_000_000),
    );
    assert_eq!(
        unavailable.result_class,
        IrisAttestationResultClass::Unavailable
    );
    assert_eq!(
        unavailable.error_code,
        Some(CctpErrorCode::SourceUnavailable)
    );
    assert!(unavailable.preserve_progress);

    let malformed = StaticTransport {
        response: Ok(IrisHttpResponse::new(200, "not json")),
    };
    let task = ReadAttestationTask::new(&malformed, config.clone());
    let invalid = task.run(
        &IrisAttestationRequest {
            source_domain: CctpDomain::new(0).unwrap(),
            transaction_hash: "0x1212121212121212121212121212121212121212121212121212121212121212"
                .to_string(),
            expected_message_id: None,
        },
        Timestamp::from_millis(OBSERVED_AT),
        Some(24_000_000),
    );
    assert_eq!(
        invalid.result_class,
        IrisAttestationResultClass::Unavailable
    );
    assert_eq!(invalid.error_code, Some(CctpErrorCode::InvalidAttestation));

    let empty_hash = task.run(
        &IrisAttestationRequest {
            source_domain: CctpDomain::new(0).unwrap(),
            transaction_hash: String::new(),
            expected_message_id: None,
        },
        Timestamp::from_millis(OBSERVED_AT),
        Some(24_000_000),
    );
    assert_eq!(empty_hash.result_class, IrisAttestationResultClass::Refused);
    assert_eq!(empty_hash.error_code, Some(CctpErrorCode::InvalidInput));
    assert_eq!(
        empty_hash.terminal,
        read_attestation_flow::State::Refused
    );

    let zero_time = task.run(
        &IrisAttestationRequest {
            source_domain: CctpDomain::new(0).unwrap(),
            transaction_hash: "0x1212121212121212121212121212121212121212121212121212121212121212"
                .to_string(),
            expected_message_id: None,
        },
        Timestamp::from_millis(0),
        Some(24_000_000),
    );
    assert_eq!(zero_time.result_class, IrisAttestationResultClass::Refused);
    assert_eq!(zero_time.error_code, Some(CctpErrorCode::InvalidInput));

    // Ready attestation without an observed block cannot prove expiration
    // status and is therefore fail-closed unavailable.
    let fixture = load_json("iris/attestations.json");
    let ready = fixture["vectors"]
        .as_array()
        .unwrap()
        .iter()
        .find(|vector| vector["id"].as_str() == Some("iris.attestation.ready"))
        .unwrap();
    let transport = fixture_transport(&ready["value"]);
    let task = ReadAttestationTask::new(&transport, config);
    let hashes = message_hash_by_vector_id();
    let readiness = task.run(
        &IrisAttestationRequest {
            source_domain: CctpDomain::new(0).unwrap(),
            transaction_hash: transaction_hash_from_fixture(&ready["value"]),
            expected_message_id: Some(
                hashes
                    .get("message.valid.ethereum-mainnet->solana-mainnet-beta.standard")
                    .copied()
                    .unwrap(),
            ),
        },
        Timestamp::from_millis(OBSERVED_AT),
        None,
    );
    assert_eq!(
        readiness.result_class,
        IrisAttestationResultClass::Unavailable
    );
    assert!(readiness.preserve_progress);
}
