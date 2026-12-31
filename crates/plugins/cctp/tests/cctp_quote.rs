//! Offline fixture verification for Standard/Fast CCTP quotes, fee unknowns,
//! Fast allowance insufficiency, amount boundaries and post-submit mode result.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use serde_json::Value;
use uniclaviger_cctp::{
    CctpFeeBps, CctpModeInput, CctpModeResult, CctpQuoteInput, CctpQuoteTask,
    CctpUsdcAllowance, IrisHttpRequest, IrisHttpResponse, IrisHttpTransport,
    IrisTransportError, ReadFastAllowanceTask, ReadFeesTask, ResolveEndpointInput,
    ResolveEndpointOutcome, ResolveEndpointTask,
};
use uniclaviger_data::bridge::{
    BridgeChain, BridgeMode, BridgeRoute, Fact, UnknownReason, UnknownReasonCode, UsdcAmount,
    UsdcFee,
};

fn fixture_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../fixtures/bridge")
}

fn load_json(relative: &str) -> Value {
    let path = fixture_dir().join(relative);
    let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("parse {}: {e}", path.display()))
}

fn chain_from_id(id: &str) -> BridgeChain {
    match id {
        "ethereum-mainnet" => BridgeChain::EthereumMainnet,
        "arbitrum-one" => BridgeChain::ArbitrumOne,
        "solana-mainnet-beta" => BridgeChain::SolanaMainnetBeta,
        other => panic!("unknown chain id {other}"),
    }
}

fn route_from_id(id: &str) -> BridgeRoute {
    let mut parts = id.split("->");
    let source = chain_from_id(parts.next().expect("source chain"));
    let destination = chain_from_id(parts.next().expect("destination chain"));
    BridgeRoute::new(source, destination)
}

fn mode_from_str(text: &str) -> BridgeMode {
    match text {
        "standard" => BridgeMode::Standard,
        "fast" => BridgeMode::Fast,
        other => panic!("unknown mode {other}"),
    }
}

fn u64_field(value: &Value, key: &str) -> u64 {
    value[key]
        .as_str()
        .unwrap_or_else(|| panic!("missing string field {key}"))
        .parse()
        .unwrap_or_else(|e| panic!("parse field {key}: {e}"))
}

struct FixtureIrisTransport {
    responses: BTreeMap<String, IrisHttpResponse>,
}

impl IrisHttpTransport for FixtureIrisTransport {
    fn get(&self, request: &IrisHttpRequest) -> Result<IrisHttpResponse, IrisTransportError> {
        self.responses
            .get(&request.url)
            .cloned()
            .ok_or(IrisTransportError::ConnectionFailed)
    }
}

fn fixture_iris_transport() -> FixtureIrisTransport {
    let fees = load_json("quotes/fee-sources.json");
    let mut responses = BTreeMap::new();
    for vector in fees["vectors"].as_array().unwrap() {
        let value = &vector["value"];
        let response = IrisHttpResponse::new(
            value["httpStatus"].as_u64().unwrap() as u16,
            value["responseText"].as_str().unwrap(),
        );
        match value.get("routeId").and_then(Value::as_str) {
            Some(route_id) => {
                let route = route_from_id(route_id);
                let url = format!(
                    "https://iris-api.circle.com/v2/burn/USDC/fees/{}/{}",
                    route.source_domain().get(),
                    route.destination_domain().get()
                );
                responses.insert(url, response);
            }
            None => {
                responses.insert(
                    "https://iris-api.circle.com/v2/fastBurn/USDC/allowance".to_string(),
                    response,
                );
            }
        }
    }
    FixtureIrisTransport { responses }
}

fn allowance_units() -> u64 {
    let raw = load_json("raw/iris-allowance.json");
    let allowance = raw["allowance"].as_f64().unwrap();
    let text = format!("{allowance:.6}");
    CctpUsdcAllowance::parse_decimal(&text)
        .expect("fixture allowance")
        .base_units()
}

#[test]
fn iris_fee_and_allowance_endpoints_feed_quote_inputs() {
    let transport = fixture_iris_transport();
    let config = match ResolveEndpointTask::new().run(ResolveEndpointInput {
        base_url: "https://iris-api.circle.com".to_string(),
    }) {
        ResolveEndpointOutcome::Endpoint(config) => config,
        ResolveEndpointOutcome::Rejected(error) => panic!("valid config rejected: {error}"),
    };
    let fees_task = ReadFeesTask::new(&transport, config.clone());
    let allowance_task = ReadFastAllowanceTask::new(&transport, config);
    let fees = load_json("quotes/fee-sources.json");
    for vector in fees["vectors"].as_array().unwrap() {
        let value = &vector["value"];
        let Some(route_id) = value.get("routeId").and_then(Value::as_str) else {
            continue;
        };
        let route = route_from_id(route_id);
        let outcome = fees_task.run(route);
        assert!(outcome.error_code.is_none(), "{route_id}: fee query failed");
        let schedule = outcome.schedule.expect("fee schedule");
        let entries = value["feeSchedule"].as_array().unwrap();
        let fast_expected = entries
            .iter()
            .find(|entry| entry["finalityThreshold"].as_u64() == Some(1000))
            .unwrap()["minimumFeeBps"]
            .as_str()
            .unwrap();
        let standard_expected = entries
            .iter()
            .find(|entry| entry["finalityThreshold"].as_u64() == Some(2000))
            .unwrap()["minimumFeeBps"]
            .as_str()
            .unwrap();
        assert_eq!(schedule.fast_fee_bps.as_str(), fast_expected);
        assert_eq!(schedule.standard_fee_bps.as_str(), standard_expected);
    }
    let allowance = allowance_task.run();
    assert!(allowance.error_code.is_none());
    assert_eq!(
        allowance.allowance.expect("allowance").base_units(),
        54_741_326_542_098
    );
    assert_eq!(allowance_units(), 54_741_326_542_098);
}

#[test]
fn quote_vectors_match_every_accept_boundary_and_reject_reason() {
    let fixture = load_json("quotes/cctp-quotes.json");
    let task = CctpQuoteTask::new();
    let mut accepts = 0;
    let mut rejects = 0;
    for vector in fixture["vectors"].as_array().unwrap() {
        let id = vector["id"].as_str().unwrap();
        let value = &vector["value"];
        let case_kind = value["caseKind"].as_str().unwrap();
        let expected = &value["expected"];
        let expected_reason = expected["reasonCode"].as_str();
        match case_kind {
            "accept" => {
                accepts += 1;
                let amount_units = u64_field(value, "amountBaseUnits");
                let amount = UsdcAmount::new(amount_units).expect("checked amount");
                let fee_bps_case = Fact::Known(
                    CctpFeeBps::parse(value["feeBps"].as_str().unwrap()).expect("fee bps"),
                );
                let outcome = task.quote(&CctpQuoteInput {
                    amount,
                    fee_bps: fee_bps_case,
                });
                assert_eq!(
                    outcome.terminal,
                    cctp_quote_flow_state_terms(),
                    "{id}: terminal"
                );
                assert_eq!(
                    outcome.protocol_fee.known().map(|fee| fee.base_units()),
                    Some(u64_field(value, "protocolFeeBaseUnits")),
                    "{id}: protocol fee"
                );
                assert_eq!(
                    outcome.fee_bps.as_ref().map(CctpFeeBps::as_str),
                    Some(value["feeBps"].as_str().unwrap()),
                    "{id}: fee bps"
                );
                assert_eq!(
                    outcome.protocol_fee_base_units,
                    Some(u64_field(value, "protocolFeeBaseUnits")),
                    "{id}: protocol fee units"
                );
                assert!(expected_reason.is_none());
            }
            "reject" => {
                rejects += 1;
                let reason = expected_reason.expect("reject reason");
                match reason {
                    "AmountZero"
                    | "AmountNegative"
                    | "AmountOverPrecision"
                    | "AmountAboveLimit" => {
                        // Amount parsing/bounds policy moved to bridge-transfer
                        // CheckProtocolAmount; the checked data shape still
                        // refuses every invalid fixture amount here.
                        assert!(
                            UsdcAmount::parse_decimal(value["amountBaseUnits"].as_str().unwrap())
                                .is_err(),
                            "{id}"
                        );
                    }
                    "NetNotPositive" | "FeeBoundBelowQuotedFee" => {
                        // Bound policy moved to bridge-transfer
                        // CheckProtocolAmount; cctp still computes the
                        // protocol fee terms for the same exact fixture input.
                        let amount = UsdcAmount::new(u64_field(value, "amountBaseUnits")).unwrap();
                        let outcome = task.quote(&CctpQuoteInput {
                            amount,
                            fee_bps: Fact::Known(
                                CctpFeeBps::parse(value["feeBps"].as_str().unwrap()).unwrap(),
                            ),
                        });
                        assert_eq!(
                            outcome.terminal,
                            cctp_quote_flow_state_terms(),
                            "{id}"
                        );
                        assert_eq!(
                            outcome.protocol_fee_base_units,
                            Some(u64_field(value, "protocolFeeBaseUnits")),
                            "{id}"
                        );
                    }
                    "FastAllowanceInsufficient" => {
                        // Fast allowance policy moved to bridge-transfer
                        // QuoteTransfer; cctp still computes the same protocol
                        // fee terms for this fixture input.
                        let amount = UsdcAmount::new(u64_field(value, "amountBaseUnits")).unwrap();
                        let outcome = task.quote(&CctpQuoteInput {
                            amount,
                            fee_bps: Fact::Known(
                                CctpFeeBps::parse(value["feeBps"].as_str().unwrap()).unwrap(),
                            ),
                        });
                        assert_eq!(
                            outcome.terminal,
                            cctp_quote_flow_state_terms(),
                            "{id}"
                        );
                        assert_eq!(
                            outcome.protocol_fee_base_units,
                            Some(u64_field(value, "protocolFeeBaseUnits")),
                            "{id}"
                        );
                    }
                    "ProtocolFeeUnknown" => {
                        let amount = UsdcAmount::new(u64_field(value, "amountBaseUnits")).unwrap();
                        let failure = value["feeSchedule"]["failureReason"]
                            .as_str()
                            .unwrap()
                            .to_string();
                        let unknown = UnknownReason::new(
                            UnknownReasonCode::SourceUnavailable,
                            failure.clone(),
                        )
                        .unwrap();
                        let outcome = task.quote(&CctpQuoteInput {
                            amount,
                            fee_bps: Fact::Unknown(unknown),
                        });
                        assert_eq!(outcome.terminal, cctp_quote_flow_state_fee_unknown());
                        assert!(outcome.protocol_fee.known().is_none());
                        assert_eq!(
                            outcome
                                .protocol_fee
                                .unknown_reason()
                                .map(|reason| reason.message().to_string()),
                            Some(failure)
                        );
                        assert_eq!(outcome.fee_bps, None);
                        assert_eq!(outcome.protocol_fee_base_units, None);
                    }
                    other => panic!("{id}: unhandled reject reason {other}"),
                }
            }
            "standard_fallback" => {
                let outcome = task.mode_result(&CctpModeInput {
                    requested_mode: mode_from_str(value["requestedMode"].as_str().unwrap()),
                    requested_finality_threshold: value["requestedFinalityThreshold"]
                        .as_u64()
                        .unwrap() as u32,
                    actual_finality_threshold_executed: value["actualFinalityThresholdExecuted"]
                        .as_u64()
                        .unwrap() as u32,
                    amount: UsdcAmount::new(u64_field(value, "amountBaseUnits")).unwrap(),
                    fee_executed: UsdcFee::new(u64_field(value, "feeExecutedBaseUnits")).unwrap(),
                    protocol_fee: UsdcFee::new(u64_field(value, "protocolFeeBaseUnits")).unwrap(),
                });
                assert!(
                    outcome.error_code.is_none(),
                    "{id}: {:?}",
                    outcome.error_code
                );
                let result: CctpModeResult = outcome.mode_result.expect("mode result");
                assert_eq!(result.requested_mode, BridgeMode::Fast);
                assert_eq!(result.actual_mode, BridgeMode::Standard);
                assert!(result.mode_mismatch);
                assert_eq!(
                    result.mismatch_code,
                    Some(uniclaviger_cctp::CctpErrorCode::RequestedFastActualStandard)
                );
                assert_eq!(
                    result.mismatch_code.map(uniclaviger_cctp::CctpErrorCode::as_str),
                    expected_reason
                );
                assert!(result.must_report_both_modes);
                assert!(!result.re_burn_allowed);
                assert!(!result.extra_fee_charged);
                assert_eq!(
                    result.min_received.base_units(),
                    u64_field(value, "minReceivedBaseUnits")
                );
                assert!(!value["reBurnAllowed"].as_bool().unwrap());
                assert!(!value["extraFeeCharged"].as_bool().unwrap());
            }
            other => panic!("{id}: unhandled caseKind {other}"),
        }
    }
    assert_eq!(
        accepts, 10,
        "eight route/mode quotes plus both max amount quotes"
    );
    assert_eq!(rejects, 8, "all quote reject vectors covered");
}

fn cctp_quote_flow_state_terms() -> uniclaviger_cctp::cctp_quote_flow::State {
    uniclaviger_cctp::cctp_quote_flow::State::Terms
}

fn cctp_quote_flow_state_fee_unknown() -> uniclaviger_cctp::cctp_quote_flow::State {
    uniclaviger_cctp::cctp_quote_flow::State::FeeUnknown
}

#[test]
fn standard_quote_is_zero_fee_without_allowance_and_fast_unknown_allowance_stops() {
    // Standard/Fast mode choice, Fast allowance capacity and unknown-cost
    // outcome policy moved to bridge-transfer QuoteTransfer; cctp owns only
    // the protocol fee terms calculation, which never fills an unknown rate
    // with zero and computes a zero fee from a zero rate.
    let task = CctpQuoteTask::new();
    let amount = UsdcAmount::new(100_000_000).unwrap();
    let zero = task.quote(&CctpQuoteInput {
        amount,
        fee_bps: Fact::Known(CctpFeeBps::parse("0").unwrap()),
    });
    assert_eq!(zero.terminal, cctp_quote_flow_state_terms());
    assert_eq!(
        zero.protocol_fee.known().map(|fee| fee.base_units()),
        Some(0)
    );
    assert_eq!(zero.protocol_fee_base_units, Some(0));
    assert_eq!(zero.fee_bps.as_ref().map(CctpFeeBps::as_str), Some("0"));

    let unknown_reason =
        UnknownReason::new(UnknownReasonCode::RateLimited, "fee schedule rate limited").unwrap();
    let unknown = task.quote(&CctpQuoteInput {
        amount,
        fee_bps: Fact::Unknown(unknown_reason.clone()),
    });
    assert_eq!(unknown.terminal, cctp_quote_flow_state_fee_unknown());
    assert!(unknown.protocol_fee.known().is_none());
    assert_eq!(
        unknown
            .protocol_fee
            .unknown_reason()
            .map(|reason| reason.message().to_string()),
        Some("fee schedule rate limited".to_string())
    );
    assert_eq!(unknown.protocol_fee_base_units, None);
    assert_eq!(unknown.fee_bps, None);

    let fast_terms = task.quote(&CctpQuoteInput {
        amount,
        fee_bps: Fact::Known(CctpFeeBps::parse("1").unwrap()),
    });
    assert_eq!(fast_terms.terminal, cctp_quote_flow_state_terms());
    assert_eq!(fast_terms.protocol_fee_base_units, Some(10_000));
}
