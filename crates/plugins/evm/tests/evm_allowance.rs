//! Offline allowance, required-amount approval and R11 residual report tests.

use serde_json::Value;
use std::cell::RefCell;
use uniclaviger_data::bridge::{BridgeChain, EvmAddress, UsdcAmount};
use uniclaviger_evm::{
    BuildApprovalInput, BuildApprovalTask, DecideApprovalInput, DecideApprovalOutcome,
    DecideApprovalTask, EvmError, EvmHttpRequest, EvmHttpResponse, EvmProfile, EvmProgress,
    EvmResultClass, EvmRpcTransport, EvmTransportError, EvmU256, ReadAllowanceTask,
    ValidateAssetInput, ValidateAssetTask, report_residual_allowance, resolve_endpoint,
};

const SELECTOR_ALLOWANCE: [u8; 4] = [0xdd, 0x62, 0xed, 0x3e];
const SELECTOR_APPROVE: [u8; 4] = [0x09, 0x5e, 0xa7, 0xb3];

fn decode_hex(text: &str) -> Vec<u8> {
    let hex = text.strip_prefix("0x").unwrap();
    (0..hex.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).unwrap())
        .collect()
}

fn validate_token(profile: &'static EvmProfile, address: EvmAddress, symbol: &str, decimals: u8) -> Result<(), EvmError> {
    ValidateAssetTask::new()
        .run(ValidateAssetInput::Token {
            profile,
            address,
            symbol,
            decimals,
        })
        .into_result()
}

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
            body: serde_json::json!({"jsonrpc": "2.0", "id": 1, "result": result}).to_string(),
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

fn owner() -> EvmAddress {
    EvmAddress::parse("0x1111111111111111111111111111111111111111").unwrap()
}

fn spender(profile: &EvmProfile) -> EvmAddress {
    profile.token_messenger_v2()
}

fn hex_word_u64(value: u64) -> String {
    let mut word = [0u8; 32];
    word[24..32].copy_from_slice(&value.to_be_bytes());
    format!(
        "0x{}",
        word.iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    )
}

fn max_word() -> String {
    format!("0x{}", "ff".repeat(32))
}

#[test]
fn allowance_call_targets_native_usdc_and_designated_spender_only() {
    let eth = EvmProfile::ethereum_mainnet();
    let spender = spender(eth);
    let endpoint = resolve_endpoint(eth, eth.public_rpc_default()).unwrap();
    let transport = FakeTransport::ok(Value::String(hex_word_u64(0)));
    let outcome = ReadAllowanceTask::new(&transport, eth, endpoint.clone())
        .unwrap()
        .run(&owner(), &spender);
    assert_eq!(outcome.error, None);
    let requests = transport.requests();
    assert_eq!(requests.len(), 1);
    let body: Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body["method"], "eth_call");
    assert_eq!(
        body["params"][0]["to"],
        Value::String(eth.native_usdc().as_str().to_string())
    );
    assert_eq!(body["params"][0].as_object().unwrap().len(), 2);
    let data = decode_hex(body["params"][0]["data"].as_str().unwrap());
    assert_eq!(data.len(), 68);
    assert_eq!(&data[..4], &SELECTOR_ALLOWANCE);
    assert!(data[4..16].iter().all(|byte| *byte == 0));
    assert_eq!(&data[16..36], &owner().bytes());
    assert!(data[36..48].iter().all(|byte| *byte == 0));
    assert_eq!(&data[48..68], &spender.bytes());

    let random = EvmAddress::parse("0x2222222222222222222222222222222222222222").unwrap();
    let transport = FakeTransport::ok(Value::String(hex_word_u64(0)));
    let outcome = ReadAllowanceTask::new(&transport, eth, endpoint)
        .unwrap()
        .run(&owner(), &random);
    assert_eq!(outcome.error, Some(EvmError::SpenderNotAllowed));
    assert!(transport.requests().is_empty());
}

#[test]
fn decode_allowance_result_requires_exact_32_byte_word() {
    let eth = EvmProfile::ethereum_mainnet();
    let spender = spender(eth);
    let endpoint = resolve_endpoint(eth, eth.public_rpc_default()).unwrap();
    let valid = FakeTransport::ok(Value::String(hex_word_u64(100_000_000)));
    let outcome = ReadAllowanceTask::new(&valid, eth, endpoint.clone())
        .unwrap()
        .run(&owner(), &spender);
    assert_eq!(
        outcome.result.unwrap().allowance(),
        EvmU256::from_u64(100_000_000)
    );
    let max = FakeTransport::ok(Value::String(max_word()));
    let outcome = ReadAllowanceTask::new(&max, eth, endpoint.clone())
        .unwrap()
        .run(&owner(), &spender);
    assert_eq!(
        outcome.result.unwrap().allowance().to_decimal_string(),
        "115792089237316195423570985008687907853269984665640564039457584007913129639935"
    );
    for invalid in [
        "0x",
        "0x01",
        "0x0001",
        "not-hex",
        "00",
        &format!("0x{}", "00".repeat(33)),
        &format!("{}", "00".repeat(32)),
    ] {
        let transport = FakeTransport::ok(Value::String(invalid.to_string()));
        let outcome = ReadAllowanceTask::new(&transport, eth, endpoint.clone())
            .unwrap()
            .run(&owner(), &spender);
        assert_eq!(
            outcome.error,
            Some(EvmError::InvalidAllowance),
            "invalid allowance word {invalid:?} must reject"
        );
    }
}

#[test]
fn sufficient_allowance_skips_approve_and_shortfall_approves_only_required_amount() {
    let eth = EvmProfile::ethereum_mainnet();
    let spender = spender(eth);
    let required = UsdcAmount::new(100_000_000).unwrap();

    let decide = |spender: EvmAddress, required: UsdcAmount, current: EvmU256| {
        DecideApprovalTask::new().run(DecideApprovalInput {
            source: BridgeChain::EthereumMainnet,
            owner: owner(),
            spender,
            required,
            current,
        })
    };
    let zero = decide(spender.clone(), required, EvmU256::ZERO);
    assert!(zero.approval_required());
    assert_eq!(zero.required(), EvmU256::from_u64(100_000_000));
    assert_eq!(zero.observation().chain(), BridgeChain::EthereumMainnet);
    assert_eq!(zero.observation().token(), &eth.native_usdc());
    assert_eq!(zero.observation().spender(), &spender);
    assert_eq!(zero.observation().owner(), &owner());
    let approve = zero.approve_call().expect("approval call");
    assert_eq!(approve.to(), &eth.native_usdc());
    assert_eq!(approve.data().len(), 68);
    assert_eq!(&approve.data()[..4], &SELECTOR_APPROVE);
    assert_eq!(&approve.data()[16..36], &spender.bytes());
    assert_eq!(
        &approve.data()[36..68],
        &EvmU256::from_u64(100_000_000).to_be_bytes()
    );
    assert_ne!(approve.data()[36..68], [0xff; 32]);

    let one_less = UsdcAmount::new(99_999_999).unwrap();
    let short = decide(
        spender.clone(),
        one_less,
        EvmU256::from_u64(100_000_000),
    );
    assert!(!short.approval_required());
    assert!(short.approve_call().is_none());
    assert_eq!(short.required(), EvmU256::from_u64(99_999_999));

    let exact = decide(
        spender.clone(),
        required,
        EvmU256::from_u64(100_000_000),
    );
    assert!(!exact.approval_required());

    let more = decide(
        spender.clone(),
        required,
        EvmU256::from_u64(500_000_000),
    );
    assert!(!more.approval_required());

    let infinite_existing = decide(
        spender.clone(),
        required,
        EvmU256::from_be_bytes([0xff; 32]),
    );
    assert!(!infinite_existing.approval_required());
    assert!(infinite_existing.approve_call().is_none());

    let wrong_spender = EvmAddress::parse("0x3333333333333333333333333333333333333333").unwrap();
    assert_eq!(
        decide(wrong_spender, required, EvmU256::ZERO),
        DecideApprovalOutcome::WrongSpender
    );
    let unsupported = DecideApprovalTask::new().run(DecideApprovalInput {
        source: BridgeChain::SolanaMainnetBeta,
        owner: owner(),
        spender: spender.clone(),
        required,
        current: EvmU256::ZERO,
    });
    assert_eq!(unsupported, DecideApprovalOutcome::UnsupportedSource);
}

#[test]
fn approve_call_is_exact_amount_and_rejects_wrong_spender() {
    let eth = EvmProfile::ethereum_mainnet();
    let required = UsdcAmount::new(1).unwrap();
    let call = BuildApprovalTask::new()
        .run(BuildApprovalInput {
            profile: eth,
            spender: spender(eth),
            amount: required,
        })
        .into_result()
        .unwrap();
    assert_eq!(call.to(), &eth.native_usdc());
    assert_eq!(&call.data()[..4], &SELECTOR_APPROVE);
    assert_eq!(&call.data()[36..68], &EvmU256::from_u64(1).to_be_bytes());
    let arbitrary = EvmAddress::parse("0x4444444444444444444444444444444444444444").unwrap();
    assert_eq!(
        BuildApprovalTask::new()
            .run(BuildApprovalInput {
                profile: eth,
                spender: arbitrary,
                amount: required,
            })
            .into_result(),
        Err(EvmError::SpenderNotAllowed)
    );
}

#[test]
fn residual_allowance_report_is_guidance_only_and_never_auto_revokes() {
    let eth = EvmProfile::ethereum_mainnet();
    let spender = spender(eth);

    let clear = report_residual_allowance(eth, &spender, EvmU256::ZERO).unwrap();
    assert!(!clear.has_residual());
    assert!(!clear.auto_revoke());
    assert_eq!(clear.chain(), BridgeChain::EthereumMainnet);
    assert_eq!(clear.token(), &eth.native_usdc());
    assert_eq!(clear.spender(), &spender);
    assert!(clear.guidance().contains("No residual allowance"));

    let residual = report_residual_allowance(eth, &spender, EvmU256::from_u64(1234)).unwrap();
    assert!(residual.has_residual());
    assert!(!residual.auto_revoke());
    assert_eq!(residual.allowance().as_u64(), Some(1234));
    assert!(residual.guidance().contains("not automatically revoked"));
    assert!(residual.guidance().contains("Revoke manually"));

    let max = report_residual_allowance(eth, &spender, EvmU256::from_be_bytes([0xff; 32])).unwrap();
    assert!(max.has_residual());
    assert!(!max.auto_revoke());
    assert_eq!(
        max.allowance().to_decimal_string(),
        "115792089237316195423570985008687907853269984665640564039457584007913129639935"
    );

    let arbitrary = EvmAddress::parse("0x5555555555555555555555555555555555555555").unwrap();
    assert_eq!(
        report_residual_allowance(eth, &arbitrary, EvmU256::ZERO),
        Err(EvmError::SpenderNotAllowed)
    );
}

#[test]
fn native_usdc_identity_rejects_usdce_and_same_symbol_fake_tokens() {
    let eth = EvmProfile::ethereum_mainnet();
    let arb = EvmProfile::arbitrum_one();
    let eth_usdc = eth.native_usdc();
    assert_eq!(validate_token(eth, eth_usdc.clone(), "USDC", 6), Ok(()));

    let arb_usdce = EvmAddress::parse("0xFF970A61A04b1cA14834A43f5dE4533eBDDB5CC8").unwrap();
    assert_eq!(
        validate_token(arb, arb_usdce.clone(), "USDC.e", 6),
        Err(EvmError::WrongAsset)
    );
    assert_eq!(
        validate_token(arb, arb_usdce, "USDC", 6),
        Err(EvmError::WrongAsset)
    );
    let fake_same_symbol = EvmAddress::parse("0x000000000000000000000000000000000000cafe").unwrap();
    assert_eq!(
        validate_token(eth, fake_same_symbol, "USDC", 6),
        Err(EvmError::WrongAsset)
    );
    assert_eq!(
        validate_token(eth, eth_usdc.clone(), "USDC.e", 6),
        Err(EvmError::WrongAsset)
    );
    assert_eq!(
        validate_token(eth, eth_usdc.clone(), "FAKE", 6),
        Err(EvmError::WrongAsset)
    );
    assert_eq!(
        validate_token(eth, eth_usdc, "USDC", 18),
        Err(EvmError::WrongAsset)
    );
    assert_eq!(
        validate_token(eth, arb.native_usdc(), "USDC", 6),
        Err(EvmError::WrongAsset)
    );
}

#[test]
fn task_read_allowance_uses_eth_call_and_preserves_failures() {
    let eth = EvmProfile::ethereum_mainnet();
    let spender = spender(eth);
    let transport = FakeTransport::ok(Value::String(hex_word_u64(42_000_000)));
    let task = ReadAllowanceTask::new(
        &transport,
        eth,
        resolve_endpoint(eth, eth.public_rpc_default()).unwrap(),
    )
    .unwrap();
    let outcome = task.run(&owner(), &spender);
    assert_eq!(outcome.result_class, EvmResultClass::Complete);
    assert_eq!(outcome.chain, BridgeChain::EthereumMainnet);
    assert_eq!(outcome.progress, EvmProgress::Decoded);
    let observation = outcome.result.unwrap();
    assert_eq!(observation.allowance(), EvmU256::from_u64(42_000_000));
    assert_eq!(observation.spender(), &spender);
    let requests = transport.requests();
    assert_eq!(requests.len(), 1);
    let body: Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body["method"], "eth_call");
    assert_eq!(
        body["params"][0]["to"],
        serde_json::Value::String(eth.native_usdc().as_str().to_string())
    );
    let data = decode_hex(body["params"][0]["data"].as_str().unwrap());
    assert_eq!(data.len(), 68);
    assert_eq!(&data[..4], &SELECTOR_ALLOWANCE);
    assert_eq!(&data[16..36], &owner().bytes());
    assert_eq!(&data[48..68], &spender.bytes());
    assert_eq!(body["params"][1], "latest");

    let transport = FakeTransport::ok(Value::String(hex_word_u64(1)));
    let task = ReadAllowanceTask::new(
        &transport,
        eth,
        resolve_endpoint(eth, eth.public_rpc_default()).unwrap(),
    )
    .unwrap();
    let wrong = EvmAddress::parse("0x6666666666666666666666666666666666666666").unwrap();
    let outcome = task.run(&owner(), &wrong);
    assert_eq!(outcome.error, Some(EvmError::SpenderNotAllowed));
    assert_eq!(outcome.result_class, EvmResultClass::Refused);
    assert_eq!(outcome.progress, EvmProgress::Accepted);
    assert_eq!(outcome.chain, BridgeChain::EthereumMainnet);
    assert!(transport.requests().is_empty());

    let transport = FakeTransport::new(Ok(EvmHttpResponse {
        status: 429,
        body: String::new(),
    }));
    let task = ReadAllowanceTask::new(
        &transport,
        eth,
        resolve_endpoint(eth, eth.public_rpc_default()).unwrap(),
    )
    .unwrap();
    let outcome = task.run(&owner(), &spender);
    assert_eq!(outcome.error, Some(EvmError::RateLimited));
    assert_eq!(outcome.result_class, EvmResultClass::RateLimited);
    assert_eq!(outcome.chain, BridgeChain::EthereumMainnet);
    assert_eq!(outcome.progress, EvmProgress::ResponseReceived);
    assert_eq!(transport.requests().len(), 1);
}
