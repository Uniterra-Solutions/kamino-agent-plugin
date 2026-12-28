//! Offline EVM endpoint policy and profile-bound RPC failure preservation tests.

use serde_json::Value;
use std::cell::RefCell;
use uniclaviger_data::bridge::BridgeChain;
use uniclaviger_evm::{
    EndpointPolicyMetadata, EndpointSource, EvmError, EvmHttpRequest, EvmHttpResponse, EvmProfile,
    EvmProgress, EvmResultClass, EvmRpcTransport, EvmTask, EvmTransportError, resolve_endpoint,
    verify_endpoint_policy,
};

struct FakeTransport {
    requests: RefCell<Vec<EvmHttpRequest>>,
    response: Result<EvmHttpResponse, EvmTransportError>,
}

impl FakeTransport {
    fn new(response: Result<EvmHttpResponse, EvmTransportError>) -> Self {
        Self {
            requests: RefCell::new(Vec::new()),
            response,
        }
    }

    fn ok(result: Value) -> Self {
        Self::new(Ok(EvmHttpResponse {
            status: 200,
            body: serde_json::json!({
                "jsonrpc": "2.0",
                "id": 1,
                "result": result,
            })
            .to_string(),
        }))
    }

    fn status(status: u16) -> Self {
        Self::new(Ok(EvmHttpResponse {
            status,
            body: String::new(),
        }))
    }

    fn requests(&self) -> Vec<EvmHttpRequest> {
        self.requests.borrow().clone()
    }
}

impl EvmRpcTransport for FakeTransport {
    fn post(&self, request: &EvmHttpRequest) -> Result<EvmHttpResponse, EvmTransportError> {
        self.requests.borrow_mut().push(request.clone());
        self.response.clone()
    }
}

#[test]
fn endpoint_precedence_and_blank_handling_follow_policy() {
    let eth = EvmProfile::ethereum_mainnet();
    let arb = EvmProfile::arbitrum_one();

    let default = resolve_endpoint(eth, None, None).unwrap();
    assert_eq!(default.profile(), BridgeChain::EthereumMainnet);
    assert_eq!(default.url(), eth.public_rpc_default());
    assert_eq!(default.source(), EndpointSource::PublicDefault);
    assert_eq!(default.verify_profile(eth), Ok(()));
    assert_eq!(
        default.verify_profile(arb),
        Err(EvmError::EndpointProfileMismatch)
    );

    let arb_default = resolve_endpoint(arb, None, None).unwrap();
    assert_eq!(arb_default.profile(), BridgeChain::ArbitrumOne);
    assert_eq!(arb_default.url(), arb.public_rpc_default());
    assert_eq!(arb_default.source(), EndpointSource::PublicDefault);

    let env = resolve_endpoint(eth, None, Some(" https://env.example/rpc ")).unwrap();
    assert_eq!(env.url(), "https://env.example/rpc");
    assert_eq!(env.source(), EndpointSource::Env);

    let flag = resolve_endpoint(
        eth,
        Some("https://flag.example/rpc"),
        Some("https://env.example/rpc"),
    )
    .unwrap();
    assert_eq!(flag.url(), "https://flag.example/rpc");
    assert_eq!(flag.source(), EndpointSource::Flag);

    let blank_flag = resolve_endpoint(eth, Some("   "), Some("https://env.example/rpc")).unwrap();
    assert_eq!(blank_flag.url(), "https://env.example/rpc");
    assert_eq!(blank_flag.source(), EndpointSource::Env);

    let blank_both = resolve_endpoint(eth, Some(""), Some("  \t")).unwrap();
    assert_eq!(blank_both.url(), eth.public_rpc_default());
    assert_eq!(blank_both.source(), EndpointSource::PublicDefault);

    let localhost = resolve_endpoint(eth, Some("http://127.0.0.1:8545/rpc"), None).unwrap();
    assert_eq!(localhost.url(), "http://127.0.0.1:8545/rpc");
}

#[test]
fn first_non_blank_invalid_endpoint_rejects_without_fallback() {
    let eth = EvmProfile::ethereum_mainnet();
    for invalid in [
        "ftp://example.com",
        "https://user:pass@example.com",
        "https://example.com/#fragment",
        "https://example.com/a\\b",
        "https://example.com/a b",
        "https://",
        "https://:8545",
        "https://example.com:0",
        "https://example.com:99999",
        "http://exa_mple.com",
        "not-a-url",
    ] {
        assert_eq!(
            resolve_endpoint(eth, Some(invalid), Some("https://env.example/rpc")),
            Err(EvmError::EndpointRejected),
            "invalid flag {invalid:?} must reject instead of using env"
        );
        assert_eq!(
            resolve_endpoint(eth, None, Some(invalid)),
            Err(EvmError::EndpointRejected),
            "invalid env {invalid:?} must reject instead of using default"
        );
    }
}

#[test]
fn endpoint_policy_metadata_rejects_cross_wired_network_names() {
    let eth = EvmProfile::ethereum_mainnet();
    let good = EndpointPolicyMetadata::new(
        eth.profile_id(),
        eth.endpoint_flag(),
        eth.endpoint_env(),
        eth.public_rpc_default(),
    );
    assert_eq!(verify_endpoint_policy(eth, &good), Ok(()));

    let wrong_profile = EndpointPolicyMetadata::new(
        "arbitrum-one",
        eth.endpoint_flag(),
        eth.endpoint_env(),
        eth.public_rpc_default(),
    );
    assert_eq!(
        verify_endpoint_policy(eth, &wrong_profile),
        Err(EvmError::EndpointProfileMismatch)
    );
    let wrong_flag = EndpointPolicyMetadata::new(
        eth.profile_id(),
        "--arbitrum-rpc-url",
        eth.endpoint_env(),
        eth.public_rpc_default(),
    );
    assert_eq!(
        verify_endpoint_policy(eth, &wrong_flag),
        Err(EvmError::EndpointProfileMismatch)
    );
    let wrong_env = EndpointPolicyMetadata::new(
        eth.profile_id(),
        eth.endpoint_flag(),
        "UNICLAVIGER_ARBITRUM_RPC_URL",
        eth.public_rpc_default(),
    );
    assert_eq!(
        verify_endpoint_policy(eth, &wrong_env),
        Err(EvmError::EndpointProfileMismatch)
    );
    let wrong_default = EndpointPolicyMetadata::new(
        eth.profile_id(),
        eth.endpoint_flag(),
        eth.endpoint_env(),
        EvmProfile::arbitrum_one().public_rpc_default(),
    );
    assert_eq!(
        verify_endpoint_policy(eth, &wrong_default),
        Err(EvmError::EndpointProfileMismatch)
    );
}

#[test]
fn task_rejects_endpoint_resolved_for_the_other_network() {
    let transport = FakeTransport::ok(Value::String("0x1".to_string()));
    let arb_endpoint = resolve_endpoint(EvmProfile::arbitrum_one(), None, None).unwrap();
    let error = match EvmTask::new(&transport, EvmProfile::ethereum_mainnet(), arb_endpoint) {
        Ok(_) => panic!("cross-profile endpoint must be rejected"),
        Err(error) => error,
    };
    assert_eq!(error, EvmError::EndpointProfileMismatch);
    assert!(transport.requests().is_empty());

    let eth_endpoint = resolve_endpoint(EvmProfile::ethereum_mainnet(), None, None).unwrap();
    let error = match EvmTask::new(&transport, EvmProfile::arbitrum_one(), eth_endpoint) {
        Ok(_) => panic!("cross-profile endpoint must be rejected"),
        Err(error) => error,
    };
    assert_eq!(error, EvmError::EndpointProfileMismatch);
    assert!(transport.requests().is_empty());
}

#[test]
fn chain_id_verification_succeeds_and_uses_resolved_endpoint() {
    let transport = FakeTransport::ok(Value::String("0x1".to_string()));
    let task = EvmTask::with_endpoint_inputs(
        &transport,
        EvmProfile::ethereum_mainnet(),
        Some("https://flag.example/eth"),
        Some("https://env.example/eth"),
    )
    .unwrap();
    let outcome = task.verify_chain_id();
    assert_eq!(outcome.result_class, EvmResultClass::Complete);
    assert_eq!(outcome.chain, BridgeChain::EthereumMainnet);
    assert_eq!(outcome.progress, EvmProgress::ChainVerified);
    assert_eq!(outcome.result, Some(1));
    assert_eq!(outcome.error, None);
    let requests = transport.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].url, "https://flag.example/eth");
    let body: Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body["method"], "eth_chainId");
    assert_eq!(body["params"], serde_json::json!([]));
}

#[test]
fn wrong_rpc_network_is_rejected_and_preserves_network_and_progress() {
    let transport = FakeTransport::ok(Value::String("0x1".to_string()));
    let task = EvmTask::new(
        &transport,
        EvmProfile::arbitrum_one(),
        resolve_endpoint(EvmProfile::arbitrum_one(), None, None).unwrap(),
    )
    .unwrap();
    let outcome = task.verify_chain_id();
    assert_eq!(
        outcome.terminal,
        uniclaviger_evm::evm_rpc_flow::State::WrongNetwork
    );
    assert_eq!(outcome.result_class, EvmResultClass::WrongNetwork);
    assert_eq!(outcome.error, Some(EvmError::WrongNetwork));
    assert_eq!(outcome.result, None);
    assert_eq!(outcome.chain, BridgeChain::ArbitrumOne);
    assert_eq!(outcome.progress, EvmProgress::Decoded);
    assert_eq!(transport.requests().len(), 1);
}

#[test]
fn rate_limit_server_error_malformed_and_timeout_preserve_network_and_progress() {
    let endpoint = resolve_endpoint(EvmProfile::ethereum_mainnet(), None, None).unwrap();

    let transport = FakeTransport::status(429);
    let task = EvmTask::new(&transport, EvmProfile::ethereum_mainnet(), endpoint.clone()).unwrap();
    let outcome = task.verify_chain_id();
    assert_eq!(outcome.result_class, EvmResultClass::RateLimited);
    assert_eq!(outcome.error, Some(EvmError::RateLimited));
    assert_eq!(outcome.chain, BridgeChain::EthereumMainnet);
    assert_eq!(outcome.progress, EvmProgress::ResponseReceived);
    assert!(outcome.error.unwrap().retryable());
    assert_eq!(transport.requests().len(), 1);

    let transport = FakeTransport::status(503);
    let task = EvmTask::new(&transport, EvmProfile::ethereum_mainnet(), endpoint.clone()).unwrap();
    let outcome = task.verify_chain_id();
    assert_eq!(outcome.result_class, EvmResultClass::ServerError);
    assert_eq!(outcome.error, Some(EvmError::ServerError));
    assert_eq!(outcome.chain, BridgeChain::EthereumMainnet);
    assert_eq!(outcome.progress, EvmProgress::ResponseReceived);

    let transport = FakeTransport::new(Ok(EvmHttpResponse {
        status: 200,
        body: "not json".to_string(),
    }));
    let task = EvmTask::new(&transport, EvmProfile::ethereum_mainnet(), endpoint.clone()).unwrap();
    let outcome = task.verify_chain_id();
    assert_eq!(outcome.result_class, EvmResultClass::MalformedResponse);
    assert_eq!(outcome.error, Some(EvmError::MalformedResponse));
    assert_eq!(outcome.chain, BridgeChain::EthereumMainnet);
    assert_eq!(outcome.progress, EvmProgress::ResponseReceived);

    let transport = FakeTransport::new(Ok(EvmHttpResponse {
        status: 200,
        body: serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "error": { "code": -32005, "message": "rate limited" }
        })
        .to_string(),
    }));
    let task = EvmTask::new(&transport, EvmProfile::ethereum_mainnet(), endpoint.clone()).unwrap();
    let outcome = task.verify_chain_id();
    assert_eq!(outcome.result_class, EvmResultClass::JsonRpcError);
    assert_eq!(outcome.error, Some(EvmError::JsonRpcError { code: -32005 }));
    let detail = outcome.error_detail.clone().expect("rpc error detail");
    assert_eq!(detail.rpc_code, Some(-32005));
    assert_eq!(detail.http_status, None);
    assert_eq!(detail.message.as_deref(), Some("rate limited"));
    assert_eq!(detail.data, None);
    assert_eq!(outcome.chain, BridgeChain::EthereumMainnet);
    assert_eq!(outcome.progress, EvmProgress::ResponseReceived);

    let transport = FakeTransport::new(Err(EvmTransportError::Timeout));
    let task = EvmTask::new(&transport, EvmProfile::ethereum_mainnet(), endpoint).unwrap();
    let outcome = task.verify_chain_id();
    assert_eq!(outcome.result_class, EvmResultClass::TimedOut);
    assert_eq!(outcome.error, Some(EvmError::TimedOut));
    assert_eq!(outcome.chain, BridgeChain::EthereumMainnet);
    assert_eq!(outcome.progress, EvmProgress::Dispatched);
    assert_eq!(transport.requests().len(), 1);
}

#[test]
fn invalid_jsonrpc_envelope_and_http_rejection_are_fixed_errors() {
    let endpoint = resolve_endpoint(EvmProfile::ethereum_mainnet(), None, None).unwrap();

    let transport = FakeTransport::new(Ok(EvmHttpResponse {
        status: 200,
        body: serde_json::json!({"jsonrpc": "2.0", "id": 2, "result": "0x1"}).to_string(),
    }));
    let task = EvmTask::new(&transport, EvmProfile::ethereum_mainnet(), endpoint.clone()).unwrap();
    let outcome = task.verify_chain_id();
    assert_eq!(outcome.result_class, EvmResultClass::MalformedResponse);
    assert_eq!(outcome.error, Some(EvmError::MalformedResponse));
    assert_eq!(outcome.chain, BridgeChain::EthereumMainnet);
    assert_eq!(outcome.progress, EvmProgress::ResponseReceived);

    let transport = FakeTransport::status(403);
    let task = EvmTask::new(&transport, EvmProfile::ethereum_mainnet(), endpoint.clone()).unwrap();
    let outcome = task.verify_chain_id();
    assert_eq!(outcome.result_class, EvmResultClass::HttpRejected);
    assert_eq!(outcome.error, Some(EvmError::HttpRejected { status: 403 }));
    let detail = outcome.error_detail.clone().expect("http error detail");
    assert_eq!(detail.http_status, Some(403));
    assert_eq!(outcome.chain, BridgeChain::EthereumMainnet);
    assert_eq!(outcome.progress, EvmProgress::ResponseReceived);

    let transport = FakeTransport::new(Ok(EvmHttpResponse {
        status: 200,
        body: serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "error": {
                "code": -32000,
                "message": "max fee per gas less than block base fee",
                "data": {"reason": "fee_cap_below_base_fee"}
            }
        })
        .to_string(),
    }));
    let task = EvmTask::new(&transport, EvmProfile::ethereum_mainnet(), endpoint).unwrap();
    let outcome = task.verify_chain_id();
    assert_eq!(outcome.result_class, EvmResultClass::JsonRpcError);
    let detail = outcome.error_detail.unwrap();
    assert_eq!(detail.rpc_code, Some(-32000));
    assert_eq!(
        detail.message.as_deref(),
        Some("max fee per gas less than block base fee")
    );
    assert_eq!(
        detail.data.as_deref(),
        Some("{\"reason\":\"fee_cap_below_base_fee\"}")
    );
}
