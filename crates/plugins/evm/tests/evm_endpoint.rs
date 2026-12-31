//! Offline EVM endpoint policy and profile-bound RPC failure preservation tests.

use serde_json::Value;
use std::cell::RefCell;
use uniclaviger_data::bridge::BridgeChain;
use uniclaviger_evm::{
    EndpointPolicyMetadata, EvmError, EvmHttpRequest, EvmHttpResponse, EvmProfile, EvmProgress,
    EvmResultClass, EvmRpcTransport, EvmTransportError, VerifyNetworkTask, estimate_gas_flow,
    evm_rpc_flow, read_allowance_flow, read_fee_quote_flow, read_nonce_flow, resolve_endpoint,
    verify_endpoint_policy, verify_network_flow,
};
use uniclaviger_kernel::{IGNORE_TARGET, MachineSpec, REJECT_TARGET};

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

    let default = resolve_endpoint(eth, eth.public_rpc_default()).unwrap();
    assert_eq!(default.profile(), BridgeChain::EthereumMainnet);
    assert_eq!(default.url(), eth.public_rpc_default());
    assert_eq!(default.verify_profile(eth), Ok(()));
    assert_eq!(
        default.verify_profile(arb),
        Err(EvmError::EndpointProfileMismatch)
    );

    let arb_default = resolve_endpoint(arb, arb.public_rpc_default()).unwrap();
    assert_eq!(arb_default.profile(), BridgeChain::ArbitrumOne);
    assert_eq!(arb_default.url(), arb.public_rpc_default());

    let env = resolve_endpoint(eth, " https://env.example/rpc ").unwrap();
    assert_eq!(env.url(), "https://env.example/rpc");

    let flag = resolve_endpoint(eth, "https://flag.example/rpc").unwrap();
    assert_eq!(flag.url(), "https://flag.example/rpc");

    // The adapter never chooses a default or lower layer for blank input.
    assert_eq!(
        resolve_endpoint(eth, "   "),
        Err(EvmError::EndpointRejected)
    );
    assert_eq!(resolve_endpoint(eth, ""), Err(EvmError::EndpointRejected));

    let localhost = resolve_endpoint(eth, "http://127.0.0.1:8545/rpc").unwrap();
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
            resolve_endpoint(eth, invalid),
            Err(EvmError::EndpointRejected),
            "invalid endpoint {invalid:?} must reject without fallback"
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
    let arb_endpoint = resolve_endpoint(
        EvmProfile::arbitrum_one(),
        EvmProfile::arbitrum_one().public_rpc_default(),
    )
    .unwrap();
    let error = match VerifyNetworkTask::new(
        &transport,
        EvmProfile::ethereum_mainnet(),
        arb_endpoint,
    ) {
        Ok(_) => panic!("cross-profile endpoint must be rejected"),
        Err(error) => error,
    };
    assert_eq!(error, EvmError::EndpointProfileMismatch);
    assert!(transport.requests().is_empty());

    let eth_endpoint = resolve_endpoint(
        EvmProfile::ethereum_mainnet(),
        EvmProfile::ethereum_mainnet().public_rpc_default(),
    )
    .unwrap();
    let error = match VerifyNetworkTask::new(&transport, EvmProfile::arbitrum_one(), eth_endpoint)
    {
        Ok(_) => panic!("cross-profile endpoint must be rejected"),
        Err(error) => error,
    };
    assert_eq!(error, EvmError::EndpointProfileMismatch);
    assert!(transport.requests().is_empty());
}

#[test]
fn chain_id_verification_succeeds_and_uses_resolved_endpoint() {
    let transport = FakeTransport::ok(Value::String("0x1".to_string()));
    let task = VerifyNetworkTask::new(
        &transport,
        EvmProfile::ethereum_mainnet(),
        resolve_endpoint(EvmProfile::ethereum_mainnet(), "https://flag.example/eth").unwrap(),
    )
    .unwrap();
    let outcome = task.run();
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
    let task = VerifyNetworkTask::new(
        &transport,
        EvmProfile::arbitrum_one(),
        resolve_endpoint(
            EvmProfile::arbitrum_one(),
            EvmProfile::arbitrum_one().public_rpc_default(),
        )
        .unwrap(),
    )
    .unwrap();
    let outcome = task.run();
    assert_eq!(
        outcome.terminal,
        verify_network_flow::State::WrongNetwork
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
    let endpoint = resolve_endpoint(
        EvmProfile::ethereum_mainnet(),
        EvmProfile::ethereum_mainnet().public_rpc_default(),
    )
    .unwrap();

    let transport = FakeTransport::status(429);
    let task = VerifyNetworkTask::new(
        &transport,
        EvmProfile::ethereum_mainnet(),
        endpoint.clone(),
    )
    .unwrap();
    let outcome = task.run();
    assert_eq!(outcome.result_class, EvmResultClass::RateLimited);
    assert_eq!(outcome.error, Some(EvmError::RateLimited));
    assert_eq!(outcome.chain, BridgeChain::EthereumMainnet);
    assert_eq!(outcome.progress, EvmProgress::ResponseReceived);
    assert_eq!(transport.requests().len(), 1);

    let transport = FakeTransport::status(503);
    let task = VerifyNetworkTask::new(
        &transport,
        EvmProfile::ethereum_mainnet(),
        endpoint.clone(),
    )
    .unwrap();
    let outcome = task.run();
    assert_eq!(outcome.result_class, EvmResultClass::ServerError);
    assert_eq!(outcome.error, Some(EvmError::ServerError));
    assert_eq!(outcome.chain, BridgeChain::EthereumMainnet);
    assert_eq!(outcome.progress, EvmProgress::ResponseReceived);

    let transport = FakeTransport::new(Ok(EvmHttpResponse {
        status: 200,
        body: "not json".to_string(),
    }));
    let task = VerifyNetworkTask::new(
        &transport,
        EvmProfile::ethereum_mainnet(),
        endpoint.clone(),
    )
    .unwrap();
    let outcome = task.run();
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
    let task = VerifyNetworkTask::new(
        &transport,
        EvmProfile::ethereum_mainnet(),
        endpoint.clone(),
    )
    .unwrap();
    let outcome = task.run();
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
    let task =
        VerifyNetworkTask::new(&transport, EvmProfile::ethereum_mainnet(), endpoint).unwrap();
    let outcome = task.run();
    assert_eq!(outcome.result_class, EvmResultClass::TimedOut);
    assert_eq!(outcome.error, Some(EvmError::TimedOut));
    assert_eq!(outcome.chain, BridgeChain::EthereumMainnet);
    assert_eq!(outcome.progress, EvmProgress::Dispatched);
    assert_eq!(transport.requests().len(), 1);
}

#[test]
fn invalid_jsonrpc_envelope_and_http_rejection_are_fixed_errors() {
    let endpoint = resolve_endpoint(
        EvmProfile::ethereum_mainnet(),
        EvmProfile::ethereum_mainnet().public_rpc_default(),
    )
    .unwrap();

    let transport = FakeTransport::new(Ok(EvmHttpResponse {
        status: 200,
        body: serde_json::json!({"jsonrpc": "2.0", "id": 2, "result": "0x1"}).to_string(),
    }));
    let task = VerifyNetworkTask::new(
        &transport,
        EvmProfile::ethereum_mainnet(),
        endpoint.clone(),
    )
    .unwrap();
    let outcome = task.run();
    assert_eq!(outcome.result_class, EvmResultClass::MalformedResponse);
    assert_eq!(outcome.error, Some(EvmError::MalformedResponse));
    assert_eq!(outcome.chain, BridgeChain::EthereumMainnet);
    assert_eq!(outcome.progress, EvmProgress::ResponseReceived);

    let transport = FakeTransport::status(403);
    let task = VerifyNetworkTask::new(
        &transport,
        EvmProfile::ethereum_mainnet(),
        endpoint.clone(),
    )
    .unwrap();
    let outcome = task.run();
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
    let task =
        VerifyNetworkTask::new(&transport, EvmProfile::ethereum_mainnet(), endpoint).unwrap();
    let outcome = task.run();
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

fn declared_target<'a>(spec: &'a MachineSpec, state: &str, event: &str) -> Option<&'a str> {
    spec.transitions
        .iter()
        .find(|transition| transition.from == state && transition.event == event)
        .map(|transition| transition.target)
}

fn declared_step(target: &str) -> Option<&str> {
    if target == REJECT_TARGET || target == IGNORE_TARGET {
        None
    } else {
        Some(target)
    }
}

macro_rules! assert_flow_closed {
    ($flow:ident) => {{
        let spec = &$flow::SPEC;
        uniclaviger_kernel::validate_machine(spec).unwrap();
        assert!(
            spec.open.is_empty(),
            concat!(
                stringify!($flow),
                " must close open states with explicit reject cells"
            )
        );
        for state in $flow::State::ALL {
            for event in $flow::Event::ALL {
                let declared = declared_target(spec, state.name(), event.name());
                if !spec.terminal.contains(&state.name()) {
                    assert!(
                        declared.is_some(),
                        "missing explicit cell ({}, {})",
                        state.name(),
                        event.name()
                    );
                }
                assert_eq!(
                    state.step(*event).map($flow::State::name),
                    declared.and_then(declared_step),
                    "cell ({}, {}) disagrees with declaration",
                    state.name(),
                    event.name()
                );
                if spec.terminal.contains(&state.name()) {
                    assert_eq!(
                        state.step(*event),
                        None,
                        "terminal state {} must not accept {}",
                        state.name(),
                        event.name()
                    );
                }
            }
        }
    }};
}

#[test]
fn evm_flows_close_open_states_with_explicit_reject_cells() {
    assert_flow_closed!(evm_rpc_flow);
    assert_flow_closed!(verify_network_flow);
    assert_flow_closed!(read_nonce_flow);
    assert_flow_closed!(read_fee_quote_flow);
    assert_flow_closed!(estimate_gas_flow);
    assert_flow_closed!(read_allowance_flow);
}
