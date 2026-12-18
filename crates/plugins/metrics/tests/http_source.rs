//! Offline record/replay and failure-injection tests for the HTTP-backed
//! metrics source. Every response is a hand-written fixed JSON payload; no
//! network access or credentials are used.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use kamino_agent_data::contracts::{
    Currency, EvidenceOutcome, ExternalEvidence, FieldAnswer, FieldRequest, MetricsReadRequest,
    ObservationPeriod, PricingBasis, StopReason,
};
use kamino_agent_data::positions::PAGE_VERSION;
use kamino_agent_data::shapes::*;
use kamino_agent_plugin_metrics::{
    HttpRequest, HttpResponse, HttpTransport, MetricLookup, MetricsConfig, MetricsHttpSource,
    MetricsReadTask, MetricsSource, TransportError,
};

const WALLET_A: &str = "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a";
const MARKET: &str = "GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq";
const OBLIGATION_A1: &str = "g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT";
const VAULT: &str = "32AnP5jEbw4UBM8MyKEHSbTzhtXr3xPrRBgiKbFGjFUo";
const STRATEGY: &str = "365C2aTKVmZBb3FLUpVjLXDDxu6ckuVm13zbpnZGT499";
const MINT_SOL: &str = "2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK";
const BASE: &str = "https://metrics.recorded.test/v1";
const READ_AT: i64 = 1_767_000_000_000;
const DATA_TIME: i64 = 1_767_000_000_400;

type Handler = Box<dyn FnMut(&HttpRequest) -> Result<HttpResponse, TransportError>>;

#[derive(Clone)]
struct ScriptedTransport {
    state: Rc<RefCell<TransportState>>,
}

struct TransportState {
    handler: Handler,
    requests: Vec<HttpRequest>,
}

impl ScriptedTransport {
    fn new<F>(handler: F) -> Self
    where
        F: FnMut(&HttpRequest) -> Result<HttpResponse, TransportError> + 'static,
    {
        Self {
            state: Rc::new(RefCell::new(TransportState {
                handler: Box::new(handler),
                requests: Vec::new(),
            })),
        }
    }

    fn fixed(body: impl Into<String>) -> Self {
        let body = body.into();
        Self::new(move |_| Ok(HttpResponse::ok(body.clone())))
    }

    fn queue(responses: VecDeque<Result<HttpResponse, TransportError>>) -> Self {
        let mut responses = responses;
        Self::new(move |_| {
            responses
                .pop_front()
                .unwrap_or(Err(TransportError::ConnectionFailed))
        })
    }

    fn requests(&self) -> Vec<HttpRequest> {
        self.state.borrow().requests.clone()
    }
}

impl HttpTransport for ScriptedTransport {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
        let mut state = self.state.borrow_mut();
        state.requests.push(request.clone());
        (state.handler)(request)
    }
}

fn wallet() -> WalletAddress {
    WalletAddress::parse(WALLET_A).unwrap()
}

fn target(network: Network) -> QueryTarget {
    QueryTarget {
        request_id: RequestId("req-metrics-http".to_string()),
        scope: Scope::new("config-metrics-http", network),
        wallet: wallet(),
        binding_revision: Revision(1),
        read_started_at: Timestamp::from_millis(READ_AT),
        page_version: PageVersion::new(PAGE_VERSION),
    }
}

fn obligation_key(network: Network, kind: EquityKind) -> PositionKey {
    PositionKey::obligation(network, wallet(), kind, MARKET, OBLIGATION_A1)
}

fn vault_key() -> PositionKey {
    PositionKey {
        network: Network::MainnetBeta,
        wallet: wallet(),
        kind: EquityKind::Earn,
        subject: PositionSubject::Vault(VaultLocator {
            vault: AccountId::new(VAULT),
            product_label: None,
        }),
    }
}

fn strategy_key() -> PositionKey {
    PositionKey {
        network: Network::MainnetBeta,
        wallet: wallet(),
        kind: EquityKind::Liquidity,
        subject: PositionSubject::Strategy(StrategyLocator {
            strategy: AccountId::new(STRATEGY),
            share_mint: MintId(MINT_SOL.to_string()),
        }),
    }
}

fn basis(currency: Currency, period: ObservationPeriod) -> PricingBasis {
    PricingBasis { currency, period }
}

fn usd(period: ObservationPeriod) -> PricingBasis {
    basis(Currency::Usd, period)
}

fn request(
    network: Network,
    key: PositionKey,
    fields: &[&str],
    pricing: PricingBasis,
) -> MetricsReadRequest {
    let target = target(network);
    MetricsReadRequest {
        target: target.clone(),
        requests: vec![FieldRequest {
            target,
            key,
            fields: fields.iter().map(|field| FieldId::new(*field)).collect(),
            pricing,
        }],
    }
}

fn decimal(text: &str) -> ObservationValue {
    ObservationValue::Decimal(ExactDecimal::parse(text).unwrap())
}

fn observation<'a>(evidence: &'a ExternalEvidence, field: &str) -> &'a Observation {
    evidence
        .observations
        .iter()
        .find(|observation| observation.field.as_str() == field)
        .unwrap_or_else(|| panic!("missing observation for {field}"))
}

fn issue_codes(evidence: &ExternalEvidence) -> Vec<IssueCode> {
    evidence.issues.iter().map(|issue| issue.code).collect()
}

fn run(
    transport: &ScriptedTransport,
    config: MetricsConfig,
    request: MetricsReadRequest,
) -> kamino_agent_plugin_metrics::MetricsTaskOutcome {
    let source = MetricsHttpSource::new(Box::new(transport.clone()), config);
    MetricsReadTask::new(&source).run(request)
}

#[test]
fn obligation_pnl_replay_uses_documented_endpoint_and_preserves_exact_values() {
    let body = r#"{
      "status":"complete",
      "reasons":[],
      "accountingVersion":"v1",
      "truncatedHistory":false,
      "period":"all_time",
      "currency":"usd",
      "dataTime":1767000000400,
      "slot":4242,
      "pnl":"-125.50"
    }"#;
    let transport = ScriptedTransport::fixed(body);
    let key = obligation_key(Network::MainnetBeta, EquityKind::Multiply);
    let outcome = run(
        &transport,
        MetricsConfig::new(format!("{BASE}/")),
        request(
            Network::MainnetBeta,
            key.clone(),
            &["multiply.pnl"],
            usd(ObservationPeriod::AllTime),
        ),
    );
    let evidence = outcome.evidence();
    assert_eq!(evidence.outcome, EvidenceOutcome::Complete);
    assert_eq!(
        evidence.source.origin,
        SourceOrigin::MetricsApi,
        "metrics evidence keeps its declared origin"
    );
    let fact = observation(evidence, "multiply.pnl");
    assert_eq!(fact.value, decimal("-125.50"));
    assert_eq!(fact.unit, Unit::Usd);
    assert_eq!(fact.key, key);
    assert_eq!(fact.observed_at, Timestamp::from_millis(READ_AT));
    assert_eq!(fact.data_time, Some(Timestamp::from_millis(DATA_TIME)));
    assert_eq!(fact.slot, Some(Slot(4242)));
    assert_eq!(fact.source.origin, SourceOrigin::MetricsApi);
    assert_eq!(
        fact.source.locator,
        format!(
            "{BASE}/borrow/user-and-loans-data/obligation-pnl?wallet={WALLET_A}&obligation={OBLIGATION_A1}"
        )
    );
    assert_eq!(
        outcome.collection.answers[0].source_basis,
        Some(usd(ObservationPeriod::AllTime))
    );
    assert!(issue_codes(evidence).contains(&IssueCode::PendingVerification));
    let requests = transport.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].url, fact.source.locator);
}

#[test]
fn vault_pnl_and_metrics_replay_cover_all_fields_and_deduplicate_identical_reads() {
    let transport = ScriptedTransport::new(|request| {
        if request.url.contains("/earn/user-data/user-vault-pnl") {
            Ok(HttpResponse::ok(
                r#"{"status":"complete","period":"30d","currency":"usd","pnl":"12.34","total_earned":"3.21"}"#,
            ))
        } else if request.url.contains("/earn/vault-data/vault-metrics") {
            Ok(HttpResponse::ok(
                r#"{"status":"complete","period":"30d","apy":"0.08"}"#,
            ))
        } else {
            panic!("unexpected metrics URL: {}", request.url);
        }
    });
    let outcome = run(
        &transport,
        MetricsConfig::new(BASE),
        request(
            Network::MainnetBeta,
            vault_key(),
            &["earn.pnl_usd", "earn.total_earned", "earn.apy"],
            usd(ObservationPeriod::ThirtyDays),
        ),
    );
    let evidence = outcome.evidence();
    assert_eq!(
        observation(evidence, "earn.pnl_usd").value,
        decimal("12.34")
    );
    assert_eq!(
        observation(evidence, "earn.total_earned").value,
        decimal("3.21")
    );
    let apy = observation(evidence, "earn.apy");
    assert_eq!(apy.value, decimal("0.08"));
    assert_eq!(apy.unit, Unit::Ratio);
    assert_eq!(
        outcome.collection.answers[0].source_basis,
        Some(usd(ObservationPeriod::ThirtyDays))
    );
    // Two fields share the same vault P&L endpoint and read time: one read.
    assert_eq!(transport.requests().len(), 2);
    let urls: Vec<String> = transport
        .requests()
        .into_iter()
        .map(|request| request.url)
        .collect();
    assert!(urls.iter().any(|url| url
        == &format!("{BASE}/earn/user-data/user-vault-pnl?wallet={WALLET_A}&vault={VAULT}")));
    assert!(
        urls.iter()
            .any(|url| url == &format!("{BASE}/earn/vault-data/vault-metrics?vault={VAULT}"))
    );
    assert!(issue_codes(evidence).contains(&IssueCode::PendingVerification));
}

#[test]
fn liquidity_pnl_and_strategy_metrics_respect_rate_type_without_interchange() {
    let transport = ScriptedTransport::new(|request| {
        if request.url.contains("/liquidity/user-data/user-pnl") {
            Ok(HttpResponse::ok(
                r#"{"status":"complete","period":"30d","currency":"usd","pnl":"-4.5"}"#,
            ))
        } else if request
            .url
            .contains("/liquidity/strategy-data/strategy-metrics")
        {
            Ok(HttpResponse::ok(
                r#"{"status":"complete","period":"thirty_days","apr":"0.10","apy":"0.12","rewards_apy":"0.02","yield_rate_type":"apy"}"#,
            ))
        } else {
            panic!("unexpected metrics URL: {}", request.url);
        }
    });
    let outcome = run(
        &transport,
        MetricsConfig::new(BASE),
        request(
            Network::MainnetBeta,
            strategy_key(),
            &[
                "liquidity.strategy_pnl",
                "liquidity.yield_rate",
                "liquidity.rewards_apy",
            ],
            usd(ObservationPeriod::ThirtyDays),
        ),
    );
    let evidence = outcome.evidence();
    assert_eq!(
        observation(evidence, "liquidity.strategy_pnl").value,
        decimal("-4.5")
    );
    assert_eq!(
        observation(evidence, "liquidity.yield_rate").value,
        decimal("0.12")
    );
    assert_eq!(
        observation(evidence, "liquidity.rewards_apy").value,
        decimal("0.02")
    );
    assert_eq!(transport.requests().len(), 2);
    for request in transport.requests() {
        assert!(
            !request.url.contains("wallet=")
                || request.url.contains("/liquidity/user-data/user-pnl")
        );
    }

    // Without an explicit yield rate type, APR/APY/rewards are not
    // interchanged: the field stays missing/pending with no decimal value.
    let ambiguous = ScriptedTransport::fixed(
        r#"{"status":"complete","period":"thirty_days","apr":"0.10","apy":"0.12","rewards_apy":"0.02"}"#,
    );
    let outcome = run(
        &ambiguous,
        MetricsConfig::new(BASE),
        request(
            Network::MainnetBeta,
            strategy_key(),
            &["liquidity.yield_rate"],
            usd(ObservationPeriod::ThirtyDays),
        ),
    );
    let evidence = outcome.evidence();
    let fact = observation(evidence, "liquidity.yield_rate");
    assert_eq!(
        fact.value,
        ObservationValue::Missing(MissingReason::PendingVerification)
    );
    assert!(!matches!(fact.value, ObservationValue::Decimal(_)));
    assert!(issue_codes(evidence).contains(&IssueCode::PendingVerification));
}

#[test]
fn quality_flags_null_absent_pending_truncated_and_not_applicable_stay_distinct() {
    let transport = ScriptedTransport::new(|request| {
        if request.url.contains("/earn/user-data/user-vault-pnl") {
            Ok(HttpResponse::ok(
                r#"{"status":"complete","period":"all_time","currency":"usd","truncatedHistory":true,"pnl":"42.5","total_earned":null}"#,
            ))
        } else if request.url.contains("/earn/vault-data/vault-metrics") {
            Ok(HttpResponse::ok(
                r#"{"status":"complete","period":"all_time"}"#,
            ))
        } else {
            panic!("unexpected metrics URL: {}", request.url);
        }
    });
    let outcome = run(
        &transport,
        MetricsConfig::new(BASE),
        request(
            Network::MainnetBeta,
            vault_key(),
            &["earn.pnl_usd", "earn.total_earned", "earn.apy"],
            usd(ObservationPeriod::AllTime),
        ),
    );
    let evidence = outcome.evidence();
    assert_eq!(
        observation(evidence, "earn.pnl_usd").value,
        ObservationValue::Missing(MissingReason::TruncatedHistory)
    );
    assert_eq!(
        observation(evidence, "earn.total_earned").value,
        ObservationValue::Missing(MissingReason::TruncatedHistory)
    );
    assert_eq!(
        observation(evidence, "earn.apy").value,
        ObservationValue::Missing(MissingReason::FieldAbsent)
    );
    assert!(issue_codes(evidence).contains(&IssueCode::PnlTruncated));
    assert!(issue_codes(evidence).contains(&IssueCode::PendingVerification));
    assert!(
        evidence
            .observations
            .iter()
            .all(|observation| !matches!(observation.value, ObservationValue::Decimal(_)))
    );

    // A literal source null stays Null when the response is not truncated.
    let null_transport = ScriptedTransport::new(|request| {
        if request.url.contains("/earn/user-data/user-vault-pnl") {
            Ok(HttpResponse::ok(
                r#"{"status":"complete","period":"all_time","currency":"usd","total_earned":null}"#,
            ))
        } else {
            panic!("unexpected metrics URL: {}", request.url);
        }
    });
    let outcome = run(
        &null_transport,
        MetricsConfig::new(BASE),
        request(
            Network::MainnetBeta,
            vault_key(),
            &["earn.total_earned"],
            usd(ObservationPeriod::AllTime),
        ),
    );
    assert_eq!(
        observation(outcome.evidence(), "earn.total_earned").value,
        ObservationValue::Null
    );

    // Explicit not-applicable with a rule reference is an asserted gap.
    let not_applicable = ScriptedTransport::fixed(
        r#"{"status":"not_applicable","rule":"no vault shares held","period":"all_time","currency":"usd","pnl":"0"}"#,
    );
    let outcome = run(
        &not_applicable,
        MetricsConfig::new(BASE),
        request(
            Network::MainnetBeta,
            vault_key(),
            &["earn.pnl_usd"],
            usd(ObservationPeriod::AllTime),
        ),
    );
    let evidence = outcome.evidence();
    let fact = observation(evidence, "earn.pnl_usd");
    assert_eq!(
        fact.value,
        ObservationValue::Missing(MissingReason::NotApplicable)
    );
    assert_eq!(fact.source.origin, SourceOrigin::Contract);
    assert_eq!(fact.source.locator, "no vault shares held");
    assert!(matches!(
        outcome.collection.answers[0].answer,
        FieldAnswer::Known(_)
    ));

    // Pending source status keeps the fact explicitly pending, not accepted.
    let pending = ScriptedTransport::fixed(
        r#"{"status":"pending","period":"all_time","currency":"usd","pnl":"5"}"#,
    );
    let outcome = run(
        &pending,
        MetricsConfig::new(BASE),
        request(
            Network::MainnetBeta,
            vault_key(),
            &["earn.pnl_usd"],
            usd(ObservationPeriod::AllTime),
        ),
    );
    assert!(issue_codes(outcome.evidence()).contains(&IssueCode::PendingVerification));
    assert!(matches!(
        outcome.collection.answers[0].answer,
        FieldAnswer::Partial(_, _)
    ));
}

#[test]
fn periods_are_taken_from_the_response_and_never_defaulted() {
    // Missing response period: source basis is Unknown, value withheld.
    let missing_period = ScriptedTransport::fixed(
        r#"{"status":"complete","currency":"usd","accountingVersion":"v1","pnl":"99"}"#,
    );
    let outcome = run(
        &missing_period,
        MetricsConfig::new(BASE),
        request(
            Network::MainnetBeta,
            obligation_key(Network::MainnetBeta, EquityKind::Multiply),
            &["multiply.pnl"],
            usd(ObservationPeriod::AllTime),
        ),
    );
    assert_eq!(
        outcome.collection.answers[0].source_basis,
        Some(usd(ObservationPeriod::Unknown))
    );
    assert_eq!(
        observation(outcome.evidence(), "multiply.pnl").value,
        ObservationValue::Missing(MissingReason::UnknownPeriod)
    );
    assert!(issue_codes(outcome.evidence()).contains(&IssueCode::PeriodUnknown));
    assert!(
        outcome
            .evidence()
            .observations
            .iter()
            .all(|observation| !matches!(observation.value, ObservationValue::Decimal(_)))
    );
    assert_eq!(
        outcome.result_class,
        kamino_agent_plugin_metrics::MetricsResultClass::CompleteAnswers
    );
    assert_eq!(
        outcome.evidence().observations[0].field.as_str(),
        "multiply.pnl"
    );
    assert_eq!(
        outcome.evidence().outcome,
        EvidenceOutcome::Complete,
        "unknown period is an answer gap, not a transport failure"
    );

    // Response period differs from the requested period: no substitution.
    let mismatch = ScriptedTransport::fixed(
        r#"{"status":"complete","period":"7d","currency":"usd","pnl":"99"}"#,
    );
    let outcome = run(
        &mismatch,
        MetricsConfig::new(BASE),
        request(
            Network::MainnetBeta,
            obligation_key(Network::MainnetBeta, EquityKind::Multiply),
            &["multiply.pnl"],
            usd(ObservationPeriod::ThirtyDays),
        ),
    );
    assert_eq!(
        outcome.collection.answers[0].source_basis,
        Some(usd(ObservationPeriod::SevenDays))
    );
    assert_eq!(
        observation(outcome.evidence(), "multiply.pnl").value,
        ObservationValue::Missing(MissingReason::UnknownPeriod)
    );
    assert!(issue_codes(outcome.evidence()).contains(&IssueCode::PeriodUnknown));
}

#[test]
fn failures_map_to_failed_lookups_and_preserve_partial_success() {
    let key = vault_key();
    let cases = [
        (
            Err(TransportError::Timeout),
            StopReason::Timeout,
            IssueCode::Timeout,
            EvidenceOutcome::TimedOut,
        ),
        (
            Ok(HttpResponse::new(429, "")),
            StopReason::LimitReached,
            IssueCode::LimitReached,
            EvidenceOutcome::LimitReached,
        ),
        (
            Ok(HttpResponse::new(403, "")),
            StopReason::Rejected,
            IssueCode::SourceRejected,
            EvidenceOutcome::Rejected,
        ),
        (
            Ok(HttpResponse::ok("{ not json")),
            StopReason::SourceFailed,
            IssueCode::SourceFailed,
            EvidenceOutcome::Failed,
        ),
        (
            Ok(HttpResponse::new(503, "")),
            StopReason::SourceFailed,
            IssueCode::SourceFailed,
            EvidenceOutcome::Failed,
        ),
        (
            Ok(HttpResponse::ok(
                r#"{"status":"failed","reasons":["rate_limited"]}"#,
            )),
            StopReason::LimitReached,
            IssueCode::LimitReached,
            EvidenceOutcome::LimitReached,
        ),
    ];
    for (expected_response, stop, issue_code, expected_outcome) in cases {
        let mut queue = VecDeque::new();
        queue.push_back(expected_response.clone());
        let transport = ScriptedTransport::queue(queue);
        let source = MetricsHttpSource::new(Box::new(transport), MetricsConfig::new(BASE));
        let lookup = source.lookup_for(
            &key,
            &FieldId::new("earn.pnl_usd"),
            &usd(ObservationPeriod::AllTime),
            Timestamp::from_millis(READ_AT),
        );
        match lookup {
            MetricLookup::Failed {
                stop: actual_stop, ..
            } => assert_eq!(actual_stop, stop),
            other => panic!("expected failed lookup, got {other:?}"),
        }
        let transport = ScriptedTransport::new(move |request| {
            if request.url.contains("/earn/user-data/user-vault-pnl") {
                match &expected_response {
                    Err(error) => Err(*error),
                    Ok(response) => Ok(response.clone()),
                }
            } else {
                panic!("unexpected URL: {}", request.url);
            }
        });
        let outcome = run(
            &transport,
            MetricsConfig::new(BASE),
            request(
                Network::MainnetBeta,
                key.clone(),
                &["earn.pnl_usd"],
                usd(ObservationPeriod::AllTime),
            ),
        );
        let evidence = outcome.evidence();
        assert_eq!(evidence.outcome, expected_outcome);
        assert!(issue_codes(evidence).contains(&issue_code));
        assert!(evidence.observations.is_empty());
    }

    // One field succeeds while another endpoint times out: known data is kept
    // and the evidence outcome is partial with the stop reason preserved.
    let transport = ScriptedTransport::new(|request| {
        if request.url.contains("/earn/user-data/user-vault-pnl") {
            Ok(HttpResponse::ok(
                r#"{"status":"complete","period":"all_time","currency":"usd","pnl":"12.34"}"#,
            ))
        } else if request.url.contains("/earn/vault-data/vault-metrics") {
            Err(TransportError::Timeout)
        } else {
            panic!("unexpected URL: {}", request.url);
        }
    });
    let outcome = run(
        &transport,
        MetricsConfig::new(BASE),
        request(
            Network::MainnetBeta,
            vault_key(),
            &["earn.pnl_usd", "earn.apy"],
            usd(ObservationPeriod::AllTime),
        ),
    );
    let evidence = outcome.evidence();
    assert_eq!(
        evidence.outcome,
        EvidenceOutcome::Partial(StopReason::Timeout)
    );
    assert_eq!(
        observation(evidence, "earn.pnl_usd").value,
        decimal("12.34")
    );
    assert!(
        evidence
            .observations
            .iter()
            .all(|observation| observation.field.as_str() != "earn.apy")
    );
    assert!(issue_codes(evidence).contains(&IssueCode::Timeout));
}

#[test]
fn non_mainnet_missing_base_url_and_unsupported_fields_issue_zero_requests() {
    let devnet_key = obligation_key(Network::Devnet, EquityKind::Multiply);
    let transport = ScriptedTransport::new(|_| panic!("non-mainnet must issue zero requests"));
    let source = MetricsHttpSource::new(Box::new(transport.clone()), MetricsConfig::new(BASE));
    let lookup = source.lookup_for(
        &devnet_key,
        &FieldId::new("multiply.pnl"),
        &usd(ObservationPeriod::AllTime),
        Timestamp::from_millis(READ_AT),
    );
    assert!(matches!(
        lookup,
        MetricLookup::Failed {
            stop: StopReason::Unsupported,
            ..
        }
    ));
    assert!(transport.requests().is_empty());

    let outcome = run(
        &transport,
        MetricsConfig::new(BASE),
        request(
            Network::Devnet,
            devnet_key.clone(),
            &["multiply.pnl"],
            usd(ObservationPeriod::AllTime),
        ),
    );
    assert_eq!(
        outcome.evidence().outcome,
        EvidenceOutcome::Unsupported,
        "non-mainnet task reaches the unsupported source without any request"
    );
    assert_eq!(outcome.evidence().outcome, EvidenceOutcome::Unsupported);
    assert!(transport.requests().is_empty());

    let mainnet_key = obligation_key(Network::MainnetBeta, EquityKind::Multiply);
    let outcome = run(
        &transport,
        MetricsConfig::default(),
        request(
            Network::MainnetBeta,
            mainnet_key.clone(),
            &["multiply.pnl"],
            usd(ObservationPeriod::AllTime),
        ),
    );
    assert_eq!(outcome.evidence().outcome, EvidenceOutcome::Unsupported);
    assert!(
        outcome
            .evidence()
            .issues
            .iter()
            .any(|issue| issue.retryable || !issue.retryable)
    );
    assert!(transport.requests().is_empty());

    let lookup = source.lookup_for(
        &mainnet_key,
        &FieldId::new("borrowing.applicable_yield"),
        &usd(ObservationPeriod::AllTime),
        Timestamp::from_millis(READ_AT),
    );
    assert!(matches!(lookup, MetricLookup::NotProvided { .. }));
    assert!(transport.requests().is_empty());

    let lookup = source.lookup_for(
        &vault_key(),
        &FieldId::new("liquidity.strategy_pnl"),
        &usd(ObservationPeriod::AllTime),
        Timestamp::from_millis(READ_AT),
    );
    assert!(matches!(lookup, MetricLookup::NotProvided { .. }));
    assert!(transport.requests().is_empty());
}
