//! Offline record/replay and failure-injection tests for the HTTP-backed
//! metrics source. Responses come from the 2026-12-18 contract fixtures or
//! fixed synthetic payloads; no network access or credentials are used.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use uniclaviger_data::contracts::{
    Currency, EvidenceOutcome, ExternalEvidence, FieldRequest, MetricsReadRequest,
    ObservationPeriod, PricingBasis, StopReason,
};
use uniclaviger_data::positions::{
    CONTRACT_VERSION, FieldCatalog, FieldContract, FieldSource, FieldVerification, PAGE_VERSION,
    REFERENCE_DATE,
};
use uniclaviger_data::shapes::*;
use uniclaviger_metrics::{
    HttpRequest, HttpResponse, HttpTransport, MetricLookup, MetricsConfig, MetricsHttpSource,
    MetricsReadTask, MetricsSource, TransportError,
};

fn test_field_contract(id: &str, unit: &str, status: &str) -> FieldContract {
    FieldContract {
        id: id.to_string(),
        page_version: PAGE_VERSION.to_string(),
        group: "Test".to_string(),
        display_name: id.to_string(),
        applies_when: "test".to_string(),
        definition: "test".to_string(),
        unit: unit.to_string(),
        source: FieldSource {
            kind: "metrics_api".to_string(),
            endpoint: "test".to_string(),
            locator: "test".to_string(),
        },
        source_time: "test".to_string(),
        display_precision: "test".to_string(),
        missing_semantics: "test".to_string(),
        fixed_samples: vec!["test".to_string()],
        verification: FieldVerification {
            status: status.to_string(),
            source: "test".to_string(),
            note: "test".to_string(),
        },
    }
}

fn field_catalog() -> FieldCatalog {
    FieldCatalog {
        page_version: PAGE_VERSION.to_string(),
        contract_version: CONTRACT_VERSION.to_string(),
        reference_date: REFERENCE_DATE.to_string(),
        fields: [
            ("borrowing.applicable_yield", "Ratio", "verified"),
            (
                "borrowing.apr_apy_rewards",
                "PendingVerification",
                "pending",
            ),
            ("borrowing.deposit_usd", "Usd", "verified"),
            ("common.wallet", "Identifier", "verified"),
            ("earn.apy", "Ratio", "verified"),
            ("earn.balance_token", "TokenAmount(decimals)", "verified"),
            ("earn.balance_usd", "Usd", "verified"),
            ("earn.pnl_usd", "Usd", "verified"),
            ("earn.total_earned", "PendingVerification", "pending"),
            ("leverage.classification", "Text", "verified"),
            ("liquidity.rewards_apy", "Ratio", "verified"),
            ("liquidity.strategy_pnl", "Usd", "verified"),
            ("liquidity.yield_rate", "Ratio", "verified"),
            ("multiply.leverage", "Ratio", "verified"),
            ("multiply.net_value", "Usd", "verified"),
            ("multiply.pnl", "Usd", "verified"),
            ("private_credit.product_label", "Text", "verified"),
            ("staking.farm", "Identifier", "verified"),
            ("unknown_product.name", "Text", "verified"),
            ("withdraw_ticket.ticket_id", "Identifier", "verified"),
        ]
        .into_iter()
        .map(|(id, unit, status)| test_field_contract(id, unit, status))
        .collect(),
        pending_verification: Vec::new(),
    }
}

const WALLET: &str = "Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r";
const MARKET: &str = "7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF";
const OBLIGATION: &str = "FWNcAvZnAqR8LAjv7YSjKtRq9MYieuNvxXMseLZRqFNh";
const VAULT: &str = "HDsayqAsDWy3QvANGqh2yNraqcD8Fnjgh73Mhb3WRS5E";
const STRATEGY: &str = "3VXtabCgrd3RYuHa6HisufMfiE4aUk84Hu5quDFhqECD";
const SHARE_MINT: &str = "2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK";
const BASE: &str = "https://metrics.recorded.test/v1";
const DEFAULT_BASE: &str = "https://api.kamino.finance";
const READ_AT: i64 = 1_767_000_000_000;

const OBLIGATION_FIXTURE: &str = "metrics-obligation-pnl-2026-12-18.json";
const VAULT_METRICS_FIXTURE: &str = "metrics-vault-metrics-2026-12-18.json";
const STRATEGY_METRICS_FIXTURE: &str = "metrics-strategy-metrics-2026-12-18.json";
const VAULT_PNL_FIXTURE: &str = "metrics-vault-pnl-2026-12-18.json";
const LIQUIDITY_PNL_FIXTURE: &str = "metrics-liquidity-pnl-2026-12-18.json";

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

fn fixture(name: &str) -> String {
    let path = format!(
        "{}/../../../fixtures/positions/contracts/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    fs::read_to_string(&path).unwrap_or_else(|error| panic!("read {path}: {error}"))
}

fn wallet() -> WalletAddress {
    WalletAddress::parse(WALLET).unwrap()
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

fn obligation_key(kind: EquityKind) -> PositionKey {
    PositionKey::obligation(Network::MainnetBeta, wallet(), kind, MARKET, OBLIGATION)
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
            share_mint: MintId(SHARE_MINT.to_string()),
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
    fields: &[(&str, PricingBasis)],
) -> MetricsReadRequest {
    let target = target(network);
    MetricsReadRequest {
        target: target.clone(),
        requests: vec![FieldRequest {
            target,
            key,
            fields: fields
                .iter()
                .map(|(field, _)| FieldId::new(*field))
                .collect(),
            pricing: fields[0].1.clone(),
        }],
    }
}

fn request_multi(
    network: Network,
    key: PositionKey,
    requests: &[(&[&str], PricingBasis)],
) -> MetricsReadRequest {
    let target = target(network);
    MetricsReadRequest {
        target: target.clone(),
        requests: requests
            .iter()
            .map(|(fields, pricing)| FieldRequest {
                target: target.clone(),
                key: key.clone(),
                fields: fields.iter().map(|field| FieldId::new(*field)).collect(),
                pricing: pricing.clone(),
            })
            .collect(),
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
) -> uniclaviger_metrics::MetricsTaskOutcome {
    let catalog = field_catalog();
    let source = MetricsHttpSource::new(Box::new(transport.clone()), config, &catalog);
    MetricsReadTask::new(&source, &catalog).run(request)
}

#[test]
fn obligation_pnl_fixture_replays_real_endpoint_without_wallet_query() {
    let transport = ScriptedTransport::fixed(fixture(OBLIGATION_FIXTURE));
    let key = obligation_key(EquityKind::Multiply);
    let expected_url = format!("{BASE}/v2/kamino-market/{MARKET}/obligations/{OBLIGATION}/pnl");
    let outcome = run(
        &transport,
        MetricsConfig::new(format!("{BASE}/")),
        request(
            Network::MainnetBeta,
            key.clone(),
            &[("multiply.pnl", usd(ObservationPeriod::SinceInception))],
        ),
    );
    let evidence = outcome.evidence();
    assert_eq!(evidence.outcome, EvidenceOutcome::Complete);
    assert_eq!(evidence.source.origin, SourceOrigin::MetricsApi);
    let fact = observation(evidence, "multiply.pnl");
    assert_eq!(fact.value, decimal("152.73311112951129319"));
    assert_eq!(fact.unit, Unit::Usd);
    assert_eq!(fact.key, key);
    assert_eq!(fact.observed_at, Timestamp::from_millis(READ_AT));
    assert_eq!(fact.data_time, None);
    assert_eq!(fact.slot, None);
    assert_eq!(fact.source.locator, expected_url);
    let answer = &outcome.collection.answers[0];
    assert_eq!(
        answer.requested_basis,
        usd(ObservationPeriod::SinceInception)
    );
    assert_eq!(
        answer.source_basis,
        Some(usd(ObservationPeriod::SinceInception))
    );
    assert!(!issue_codes(evidence).contains(&IssueCode::PnlTruncated));
    let requests = transport.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].url, expected_url);
    assert!(!requests[0].url.contains("wallet="));
    assert_eq!(requests[0].url, fact.source.locator);
}

#[test]
fn obligation_pnl_status_reasons_truncation_unavailable_and_version_are_preserved() {
    let key = obligation_key(EquityKind::Multiply);
    let cases: Vec<(String, ObservationValue, Option<IssueCode>)> = vec![
        (
            r#"{"accountingVersion":2,"status":"partial","reasons":["history-short"],"usd":"10.5"}"#
                .to_string(),
            ObservationValue::Missing(MissingReason::TruncatedHistory),
            Some(IssueCode::PnlTruncated),
        ),
        (
            r#"{"accountingVersion":2,"status":"complete","reasons":["limited"],"usd":"10.5"}"#
                .to_string(),
            ObservationValue::Missing(MissingReason::TruncatedHistory),
            Some(IssueCode::PnlTruncated),
        ),
        (
            r#"{"accountingVersion":2,"status":"complete","reasons":[],"truncatedHistory":true,"usd":"10.5"}"#
                .to_string(),
            ObservationValue::Missing(MissingReason::TruncatedHistory),
            Some(IssueCode::PnlTruncated),
        ),
        (
            r#"{"accountingVersion":2,"status":"unavailable","reasons":["no-history"],"usd":"10.5"}"#
                .to_string(),
            ObservationValue::Missing(MissingReason::Unavailable),
            Some(IssueCode::SourceFailed),
        ),
        (
            r#"{"accountingVersion":2,"status":"complete","reasons":[],"usd":null}"#.to_string(),
            ObservationValue::Null,
            None,
        ),
        (
            r#"{"accountingVersion":2,"status":"complete","reasons":[]}"#.to_string(),
            ObservationValue::Missing(MissingReason::FieldAbsent),
            None,
        ),
    ];
    for (body, expected_value, expected_issue) in cases {
        let transport = ScriptedTransport::fixed(body.clone());
        let outcome = run(
            &transport,
            MetricsConfig::new(BASE),
            request(
                Network::MainnetBeta,
                key.clone(),
                &[("multiply.pnl", usd(ObservationPeriod::SinceInception))],
            ),
        );
        let evidence = outcome.evidence();
        let fact = observation(evidence, "multiply.pnl");
        assert_eq!(fact.value, expected_value, "body {body}");
        assert_eq!(
            outcome.collection.answers[0].source_basis,
            Some(usd(ObservationPeriod::SinceInception))
        );
        if let Some(code) = expected_issue {
            assert!(
                issue_codes(evidence).contains(&code),
                "body {body} missing issue {code:?}: {:?}",
                evidence.issues
            );
        }
    }

    for body in [
        r#"{"status":"complete","usd":"10.5"}"#,
        r#"{"accountingVersion":"v1","status":"complete","usd":"10.5"}"#,
        r#"{"accountingVersion":3,"status":"complete","usd":"10.5"}"#,
    ] {
        let transport = ScriptedTransport::fixed(body);
        let outcome = run(
            &transport,
            MetricsConfig::new(BASE),
            request(
                Network::MainnetBeta,
                key.clone(),
                &[("multiply.pnl", usd(ObservationPeriod::SinceInception))],
            ),
        );
        let evidence = outcome.evidence();
        assert_eq!(evidence.outcome, EvidenceOutcome::Failed);
        assert!(evidence.observations.is_empty());
        assert!(issue_codes(evidence).contains(&IssueCode::SourceFailed));
    }
}

#[test]
fn obligation_pnl_period_is_since_inception_and_mismatch_is_not_defaulted() {
    let key = obligation_key(EquityKind::Multiply);
    let transport = ScriptedTransport::fixed(fixture(OBLIGATION_FIXTURE));
    let outcome = run(
        &transport,
        MetricsConfig::new(BASE),
        request(
            Network::MainnetBeta,
            key,
            &[("multiply.pnl", usd(ObservationPeriod::AllTime))],
        ),
    );
    let evidence = outcome.evidence();
    assert_eq!(
        outcome.collection.answers[0].source_basis,
        Some(usd(ObservationPeriod::SinceInception))
    );
    assert_eq!(
        observation(evidence, "multiply.pnl").value,
        ObservationValue::Missing(MissingReason::UnknownPeriod)
    );
    assert!(issue_codes(evidence).contains(&IssueCode::PeriodUnknown));

    // An explicit response period is honored; an unknown one stays Unknown.
    let explicit = ScriptedTransport::fixed(
        r#"{"accountingVersion":2,"status":"complete","reasons":[],"period":"30d","usd":"10.5"}"#,
    );
    let outcome = run(
        &explicit,
        MetricsConfig::new(BASE),
        request(
            Network::MainnetBeta,
            obligation_key(EquityKind::Multiply),
            &[("multiply.pnl", usd(ObservationPeriod::SinceInception))],
        ),
    );
    assert_eq!(
        outcome.collection.answers[0].source_basis,
        Some(usd(ObservationPeriod::ThirtyDays))
    );
    assert_eq!(
        observation(outcome.evidence(), "multiply.pnl").value,
        ObservationValue::Missing(MissingReason::UnknownPeriod)
    );
}

#[test]
fn vault_pnl_fixture_replays_required_total_pnl_shape_and_missing_values() {
    let key = vault_key();
    let expected_url = format!("{BASE}/kvaults/users/{WALLET}/vaults/{VAULT}/pnl");
    let transport = ScriptedTransport::fixed(fixture(VAULT_PNL_FIXTURE));
    let outcome = run(
        &transport,
        MetricsConfig::new(BASE),
        request(
            Network::MainnetBeta,
            key.clone(),
            &[("earn.pnl_usd", usd(ObservationPeriod::SinceInception))],
        ),
    );
    let evidence = outcome.evidence();
    assert_eq!(evidence.outcome, EvidenceOutcome::Complete);
    let fact = observation(evidence, "earn.pnl_usd");
    assert_eq!(fact.value, decimal("0"));
    assert_eq!(fact.unit, Unit::Usd);
    assert_eq!(fact.source.locator, expected_url);
    assert_eq!(
        outcome.collection.answers[0].source_basis,
        Some(usd(ObservationPeriod::SinceInception))
    );
    assert_eq!(transport.requests().len(), 1);
    assert_eq!(transport.requests()[0].url, expected_url);

    let cases = [
        (
            r#"{"totalPnl":{"usd":null},"totalCostBasis":null,"queuedValue":null}"#,
            ObservationValue::Null,
        ),
        (
            r#"{"totalPnl":{},"totalCostBasis":{},"queuedValue":{}}"#,
            ObservationValue::Missing(MissingReason::FieldAbsent),
        ),
    ];
    for (body, expected) in cases {
        let transport = ScriptedTransport::fixed(body);
        let outcome = run(
            &transport,
            MetricsConfig::new(BASE),
            request(
                Network::MainnetBeta,
                key.clone(),
                &[("earn.pnl_usd", usd(ObservationPeriod::SinceInception))],
            ),
        );
        assert_eq!(
            observation(outcome.evidence(), "earn.pnl_usd").value,
            expected
        );
    }

    for body in [r#"{}"#, r#"{"totalPnl":null}"#, r#"{"totalPnl":[]}"#] {
        let transport = ScriptedTransport::fixed(body);
        let outcome = run(
            &transport,
            MetricsConfig::new(BASE),
            request(
                Network::MainnetBeta,
                key.clone(),
                &[("earn.pnl_usd", usd(ObservationPeriod::SinceInception))],
            ),
        );
        let evidence = outcome.evidence();
        assert_eq!(evidence.outcome, EvidenceOutcome::Failed);
        assert!(evidence.observations.is_empty());
        assert!(issue_codes(evidence).contains(&IssueCode::SourceFailed));
    }
}

#[test]
fn vault_metrics_fixture_replays_current_snapshot_apy_without_window_defaults() {
    let key = vault_key();
    let expected_url = format!("{BASE}/kvaults/vaults/{VAULT}/metrics");
    let transport = ScriptedTransport::fixed(fixture(VAULT_METRICS_FIXTURE));
    let outcome = run(
        &transport,
        MetricsConfig::new(BASE),
        request(
            Network::MainnetBeta,
            key.clone(),
            &[("earn.apy", usd(ObservationPeriod::Current))],
        ),
    );
    let evidence = outcome.evidence();
    assert_eq!(evidence.outcome, EvidenceOutcome::Complete);
    let fact = observation(evidence, "earn.apy");
    assert_eq!(fact.value, decimal("0.035256142639481514"));
    assert_eq!(fact.unit, Unit::Ratio);
    assert_eq!(fact.source.locator, expected_url);
    assert_eq!(
        outcome.collection.answers[0].source_basis,
        Some(usd(ObservationPeriod::Current))
    );
    assert_eq!(transport.requests()[0].url, expected_url);

    let cases = [
        (r#"{"apy":null}"#, ObservationValue::Null),
        (
            r#"{}"#,
            ObservationValue::Missing(MissingReason::FieldAbsent),
        ),
        (
            r#"{"apy7d":"0.05","apy30d":"0.04","apyTheoretical":"0.03"}"#,
            ObservationValue::Missing(MissingReason::FieldAbsent),
        ),
    ];
    for (body, expected) in cases {
        let transport = ScriptedTransport::fixed(body);
        let outcome = run(
            &transport,
            MetricsConfig::new(BASE),
            request(
                Network::MainnetBeta,
                key.clone(),
                &[("earn.apy", usd(ObservationPeriod::Current))],
            ),
        );
        assert_eq!(observation(outcome.evidence(), "earn.apy").value, expected);
    }

    // 503/no snapshot is a gap, never zero.
    let unavailable = ScriptedTransport::new(|_| Ok(HttpResponse::new(503, "")));
    let outcome = run(
        &unavailable,
        MetricsConfig::new(BASE),
        request(
            Network::MainnetBeta,
            key,
            &[("earn.apy", usd(ObservationPeriod::Current))],
        ),
    );
    let evidence = outcome.evidence();
    assert_eq!(evidence.outcome, EvidenceOutcome::Failed);
    assert!(evidence.observations.is_empty());
    assert!(issue_codes(evidence).contains(&IssueCode::SourceFailed));
}

#[test]
fn liquidity_pnl_and_strategy_metrics_fixtures_replay_real_endpoints() {
    let key = strategy_key();
    let pnl_url =
        format!("{BASE}/v2/strategies/{STRATEGY}/shareholders/{WALLET}/pnl?env=mainnet-beta");
    let pnl_transport = ScriptedTransport::fixed(fixture(LIQUIDITY_PNL_FIXTURE));
    let outcome = run(
        &pnl_transport,
        MetricsConfig::new(BASE),
        request(
            Network::MainnetBeta,
            key.clone(),
            &[(
                "liquidity.strategy_pnl",
                usd(ObservationPeriod::SinceInception),
            )],
        ),
    );
    let evidence = outcome.evidence();
    let fact = observation(evidence, "liquidity.strategy_pnl");
    assert_eq!(fact.value, decimal("0"));
    assert_eq!(fact.unit, Unit::Usd);
    assert_eq!(fact.source.locator, pnl_url);
    assert_eq!(
        outcome.collection.answers[0].source_basis,
        Some(usd(ObservationPeriod::SinceInception))
    );
    assert_eq!(pnl_transport.requests()[0].url, pnl_url);
    assert!(pnl_url.ends_with("?env=mainnet-beta"));

    let missing_total = ScriptedTransport::fixed(r#"{"totalCostBasis":{"usd":"0"}}"#);
    let outcome = run(
        &missing_total,
        MetricsConfig::new(BASE),
        request(
            Network::MainnetBeta,
            key.clone(),
            &[(
                "liquidity.strategy_pnl",
                usd(ObservationPeriod::SinceInception),
            )],
        ),
    );
    assert_eq!(outcome.evidence().outcome, EvidenceOutcome::Failed);
    assert!(issue_codes(outcome.evidence()).contains(&IssueCode::SourceFailed));

    let metrics_url = format!("{BASE}/strategies/{STRATEGY}/metrics?env=mainnet-beta");
    let metrics_transport = ScriptedTransport::fixed(fixture(STRATEGY_METRICS_FIXTURE));
    let outcome = run(
        &metrics_transport,
        MetricsConfig::new(BASE),
        request(
            Network::MainnetBeta,
            key.clone(),
            &[
                ("liquidity.yield_rate", usd(ObservationPeriod::Current)),
                ("liquidity.rewards_apy", usd(ObservationPeriod::Current)),
            ],
        ),
    );
    let evidence = outcome.evidence();
    assert_eq!(
        observation(evidence, "liquidity.yield_rate").value,
        ObservationValue::Missing(MissingReason::FieldAbsent)
    );
    assert_eq!(
        observation(evidence, "liquidity.rewards_apy").value,
        decimal("0")
    );
    assert_eq!(
        observation(evidence, "liquidity.yield_rate").unit,
        Unit::Ratio
    );
    assert_eq!(
        observation(evidence, "liquidity.rewards_apy").unit,
        Unit::Ratio
    );
    for answer in &outcome.collection.answers {
        assert_eq!(answer.requested_basis, usd(ObservationPeriod::Current));
        assert_eq!(answer.source_basis, Some(usd(ObservationPeriod::Current)));
    }
    // Both fields share one strategy metrics URL and read time: one request.
    assert_eq!(metrics_transport.requests().len(), 1);
    assert_eq!(metrics_transport.requests()[0].url, metrics_url);

    // Window APY values are never used as a default when totalApy is absent.
    let windows = ScriptedTransport::fixed(
        r#"{"apy":{"vault":{"apy30d":"0.05","apy7d":"0.06"}},"kaminoApy":{"vault":{"apy30d":"0.01"}}}"#,
    );
    let outcome = run(
        &windows,
        MetricsConfig::new(BASE),
        request(
            Network::MainnetBeta,
            key.clone(),
            &[
                ("liquidity.yield_rate", usd(ObservationPeriod::Current)),
                ("liquidity.rewards_apy", usd(ObservationPeriod::Current)),
            ],
        ),
    );
    assert_eq!(
        observation(outcome.evidence(), "liquidity.yield_rate").value,
        ObservationValue::Missing(MissingReason::FieldAbsent)
    );
    assert_eq!(
        observation(outcome.evidence(), "liquidity.rewards_apy").value,
        ObservationValue::Missing(MissingReason::FieldAbsent)
    );

    // Explicit totalApy values are mapped; null stays null.
    let explicit =
        ScriptedTransport::fixed(r#"{"apy":{"totalApy":"0.12"},"kaminoApy":{"totalApy":null}}"#);
    let outcome = run(
        &explicit,
        MetricsConfig::new(BASE),
        request(
            Network::MainnetBeta,
            key,
            &[
                ("liquidity.yield_rate", usd(ObservationPeriod::Current)),
                ("liquidity.rewards_apy", usd(ObservationPeriod::Current)),
            ],
        ),
    );
    assert_eq!(
        observation(outcome.evidence(), "liquidity.yield_rate").value,
        decimal("0.12")
    );
    assert_eq!(
        observation(outcome.evidence(), "liquidity.rewards_apy").value,
        ObservationValue::Null
    );
}

#[test]
fn explicit_validated_base_uses_received_url_and_non_mainnet_issues_zero_requests() {
    let transport = ScriptedTransport::fixed(fixture(OBLIGATION_FIXTURE));
    let outcome = run(
        &transport,
        MetricsConfig::new(DEFAULT_BASE),
        request(
            Network::MainnetBeta,
            obligation_key(EquityKind::Multiply),
            &[("multiply.pnl", usd(ObservationPeriod::SinceInception))],
        ),
    );
    assert_eq!(outcome.evidence().outcome, EvidenceOutcome::Complete);
    let requests = transport.requests();
    assert_eq!(requests.len(), 1);
    assert!(requests[0].url.starts_with(DEFAULT_BASE));
    assert_eq!(
        requests[0].url,
        format!("{DEFAULT_BASE}/v2/kamino-market/{MARKET}/obligations/{OBLIGATION}/pnl")
    );

    let devnet_key = obligation_key(EquityKind::Multiply);
    let devnet_key = PositionKey {
        network: Network::Devnet,
        ..devnet_key
    };
    let transport = ScriptedTransport::new(|_| panic!("non-mainnet must issue zero requests"));
    let source = MetricsHttpSource::new(
        Box::new(transport.clone()),
        MetricsConfig::new(DEFAULT_BASE),
        &field_catalog(),
    );
    let lookup = source.lookup_for(
        &devnet_key,
        &FieldId::new("multiply.pnl"),
        &usd(ObservationPeriod::SinceInception),
        Timestamp::from_millis(READ_AT),
    );
    assert!(matches!(
        lookup,
        MetricLookup::Failed {
            stop: StopReason::Unsupported,
            ..
        }
    ));
    let outcome = run(
        &transport,
        MetricsConfig::new(DEFAULT_BASE),
        request(
            Network::Devnet,
            devnet_key,
            &[("multiply.pnl", usd(ObservationPeriod::SinceInception))],
        ),
    );
    assert_eq!(outcome.evidence().outcome, EvidenceOutcome::Unsupported);
    assert!(transport.requests().is_empty());
}

#[test]
fn unsupported_fields_and_wrong_subject_keys_issue_zero_requests() {
    let transport = ScriptedTransport::new(|_| panic!("unsupported fields must issue no request"));
    let source = MetricsHttpSource::new(
        Box::new(transport.clone()),
        MetricsConfig::new(DEFAULT_BASE),
        &field_catalog(),
    );
    for (key, field) in [
        (
            obligation_key(EquityKind::Lending),
            "borrowing.applicable_yield",
        ),
        (
            obligation_key(EquityKind::Lending),
            "borrowing.apr_apy_rewards",
        ),
        (vault_key(), "earn.total_earned"),
        (vault_key(), "liquidity.strategy_pnl"),
        (strategy_key(), "earn.apy"),
    ] {
        let lookup = source.lookup_for(
            &key,
            &FieldId::new(field),
            &usd(ObservationPeriod::Unknown),
            Timestamp::from_millis(READ_AT),
        );
        assert!(
            matches!(lookup, MetricLookup::NotProvided { .. }),
            "field {field} should be NotProvided, got {lookup:?}"
        );
    }
    assert!(transport.requests().is_empty());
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
            Ok(HttpResponse::new(404, "")),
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
            Ok(HttpResponse::ok("[]")),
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
    ];
    for (expected_response, stop, issue_code, expected_outcome) in cases {
        let mut queue = VecDeque::new();
        queue.push_back(expected_response.clone());
        let transport = ScriptedTransport::queue(queue);
        let source = MetricsHttpSource::new(
            Box::new(transport),
            MetricsConfig::new(BASE),
            &field_catalog(),
        );
        let lookup = source.lookup_for(
            &key,
            &FieldId::new("earn.pnl_usd"),
            &usd(ObservationPeriod::SinceInception),
            Timestamp::from_millis(READ_AT),
        );
        match lookup {
            MetricLookup::Failed {
                stop: actual_stop, ..
            } => assert_eq!(actual_stop, stop),
            other => panic!("expected failed lookup, got {other:?}"),
        }
        let transport = ScriptedTransport::new(move |request| {
            if request
                .url
                .ends_with(&format!("/kvaults/users/{WALLET}/vaults/{VAULT}/pnl"))
            {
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
                &[("earn.pnl_usd", usd(ObservationPeriod::SinceInception))],
            ),
        );
        let evidence = outcome.evidence();
        assert_eq!(evidence.outcome, expected_outcome);
        assert!(issue_codes(evidence).contains(&issue_code));
        assert!(evidence.observations.is_empty());
    }

    // One field succeeds while another endpoint times out: known data is kept
    // and the evidence outcome is partial with the stop reason preserved.
    let pnl_body = fixture(VAULT_PNL_FIXTURE);
    let transport = ScriptedTransport::new(move |request| {
        if request
            .url
            .ends_with(&format!("/kvaults/users/{WALLET}/vaults/{VAULT}/pnl"))
        {
            Ok(HttpResponse::ok(pnl_body.clone()))
        } else if request
            .url
            .ends_with(&format!("/kvaults/vaults/{VAULT}/metrics"))
        {
            Err(TransportError::Timeout)
        } else {
            panic!("unexpected URL: {}", request.url);
        }
    });
    let outcome = run(
        &transport,
        MetricsConfig::new(BASE),
        request_multi(
            Network::MainnetBeta,
            key,
            &[
                (&["earn.pnl_usd"], usd(ObservationPeriod::SinceInception)),
                (&["earn.apy"], usd(ObservationPeriod::Current)),
            ],
        ),
    );
    let evidence = outcome.evidence();
    assert_eq!(
        evidence.outcome,
        EvidenceOutcome::Partial(StopReason::Timeout)
    );
    assert_eq!(observation(evidence, "earn.pnl_usd").value, decimal("0"));
    assert!(
        evidence
            .observations
            .iter()
            .all(|observation| observation.field.as_str() != "earn.apy")
    );
    assert!(issue_codes(evidence).contains(&IssueCode::Timeout));
}

fn collect_rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let entries =
        fs::read_dir(dir).unwrap_or_else(|error| panic!("read {}: {error}", dir.display()));
    for entry in entries {
        let path = entry.expect("dir entry").path();
        if path.is_dir() {
            collect_rust_files(&path, out);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn old_metrics_stub_paths_are_absent_from_workspace_sources_and_tests() {
    let forbidden = [
        ["/borrow/", "user-and-loans-data", "/obligation-pnl"].concat(),
        ["/earn/", "user-data", "/user-vault-pnl"].concat(),
        ["/earn/", "vault-data", "/vault-metrics"].concat(),
        ["/liquidity/", "user-data", "/user-pnl"].concat(),
        ["/liquidity/", "strategy-data", "/strategy-metrics"].concat(),
    ];
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .join("crates");
    let mut files = Vec::new();
    collect_rust_files(&root, &mut files);
    assert!(!files.is_empty());
    for path in files {
        let text = fs::read_to_string(&path).expect("read rust source");
        for stub in &forbidden {
            assert!(
                !text.contains(stub.as_str()),
                "old metrics stub path {stub} still present in {}",
                path.display()
            );
        }
    }
}
