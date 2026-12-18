//! HTTP-backed metrics source over an injected transport port.
//!
//! The source maps each cataloged metrics field to the applicable documented
//! 2026-12-18 endpoint (per-obligation P&L, vault P&L, vault metrics,
//! liquidity P&L and strategy metrics), sends only GET reads for
//! `mainnet-beta`, and translates status, period, currency, null/absent values
//! and quality flags into the existing [`MetricFact`]/[`MetricQuality`] model.
//! Endpoint semantics supply the documented observation period (since-inception
//! for P&L totals, current snapshot for supply/strategy APY); an explicit
//! response period overrides it and unknown/absent periods are never defaulted.
//! Unavailable/ambiguous fields are never converted to zero.

use std::cell::RefCell;
use std::collections::BTreeMap;

use kamino_agent_data::contracts::{Currency, ObservationPeriod, PricingBasis, StopReason};
use kamino_agent_data::positions::field_catalog;
use kamino_agent_data::shapes::*;

use super::http::{HttpRequest, HttpResponse, HttpTransport, TransportError};
use super::{MetricFact, MetricLookup, MetricQuality, MetricsSource};

/// Default mainnet metrics API base URL used when no explicit override is set.
const DEFAULT_BASE_URL: &str = "https://api.kamino.finance";

/// Metrics endpoint configuration. Defaults to the public mainnet base URL;
/// an explicit blank base URL (`MetricsConfig::new("")`) leaves the source
/// unsupported and issues zero requests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetricsConfig {
    base_url: Option<String>,
}

impl Default for MetricsConfig {
    fn default() -> Self {
        Self {
            base_url: Some(DEFAULT_BASE_URL.to_string()),
        }
    }
}

impl MetricsConfig {
    pub fn new(base_url: impl Into<String>) -> Self {
        let base = base_url.into();
        let trimmed = base.trim().trim_end_matches('/');
        Self {
            base_url: if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            },
        }
    }
}

/// Metrics source backed by an injected HTTP transport.
pub struct MetricsHttpSource {
    transport: Box<dyn HttpTransport>,
    config: MetricsConfig,
    cache: RefCell<BTreeMap<(i64, String), Result<HttpResponse, TransportError>>>,
}

impl MetricsHttpSource {
    pub fn new(transport: Box<dyn HttpTransport>, config: MetricsConfig) -> Self {
        Self {
            transport,
            config,
            cache: RefCell::new(BTreeMap::new()),
        }
    }

    fn resolve(
        &self,
        key: &PositionKey,
        field: &FieldId,
        pricing: &PricingBasis,
        read_at: Timestamp,
    ) -> MetricLookup {
        if key.network != Network::MainnetBeta {
            return MetricLookup::Failed {
                stop: StopReason::Unsupported,
                detail: format!(
                    "metrics source supports mainnet-beta only; {} was not mapped and mainnet was not substituted",
                    key.network
                ),
            };
        }
        let Some(base_url) = self.config.base_url.as_deref() else {
            return MetricLookup::Failed {
                stop: StopReason::Unsupported,
                detail: "metrics endpoint base URL is not configured; no request was issued"
                    .to_string(),
            };
        };
        let endpoint = match endpoint_for(field.as_str(), key) {
            EndpointResolution::Endpoint(endpoint) => endpoint,
            EndpointResolution::NotProvided(reason) => {
                return MetricLookup::NotProvided {
                    reason: reason.to_string(),
                };
            }
        };
        let url = endpoint_url(base_url, endpoint, key);
        let response = self.send_cached(&url, read_at);
        let response = match response {
            Ok(response) => response,
            Err(TransportError::Timeout) => {
                return MetricLookup::Failed {
                    stop: StopReason::Timeout,
                    detail: "metrics endpoint request timed out".to_string(),
                };
            }
            Err(TransportError::ConnectionFailed) => {
                return MetricLookup::Failed {
                    stop: StopReason::SourceFailed,
                    detail: "metrics endpoint connection or TLS failed".to_string(),
                };
            }
        };
        if !(200..=299).contains(&response.status) {
            return MetricLookup::Failed {
                stop: status_stop_reason(response.status),
                detail: format!("metrics endpoint returned HTTP status {}", response.status),
            };
        }
        let root = match parse_json(&response.body) {
            Ok(root @ Json::Object(_)) => root,
            Ok(_) => {
                return MetricLookup::Failed {
                    stop: StopReason::SourceFailed,
                    detail: "metrics response root was not a JSON object".to_string(),
                };
            }
            Err(_) => {
                return MetricLookup::Failed {
                    stop: StopReason::SourceFailed,
                    detail: "metrics response body was not valid JSON".to_string(),
                };
            }
        };
        translate_response(&root, endpoint, key, field, pricing, read_at, &url)
    }

    fn send_cached(&self, url: &str, read_at: Timestamp) -> Result<HttpResponse, TransportError> {
        let slot = (read_at.as_millis(), url.to_string());
        if let Some(cached) = self.cache.borrow().get(&slot) {
            return cached.clone();
        }
        let response = self.transport.send(&HttpRequest::get(url));
        self.cache.borrow_mut().insert(slot, response.clone());
        response
    }
}

impl MetricsSource for MetricsHttpSource {
    fn lookup(&self, key: &PositionKey, field: &FieldId) -> MetricLookup {
        let pricing = default_pricing_for(field.as_str());
        self.resolve(key, field, &pricing, Timestamp::from_millis(0))
    }

    fn lookup_for(
        &self,
        key: &PositionKey,
        field: &FieldId,
        pricing: &PricingBasis,
        read_at: Timestamp,
    ) -> MetricLookup {
        self.resolve(key, field, pricing, read_at)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Endpoint {
    ObligationPnl,
    VaultPnl,
    VaultMetrics,
    LiquidityPnl,
    StrategyMetrics,
}

enum EndpointResolution {
    Endpoint(Endpoint),
    NotProvided(&'static str),
}

fn endpoint_for(field: &str, key: &PositionKey) -> EndpointResolution {
    let require_obligation = |endpoint: Endpoint| match &key.subject {
        PositionSubject::Obligation(_) => EndpointResolution::Endpoint(endpoint),
        _ => EndpointResolution::NotProvided("field requires an obligation position key"),
    };
    let require_vault = |endpoint: Endpoint| match &key.subject {
        PositionSubject::Vault(_) => EndpointResolution::Endpoint(endpoint),
        _ => EndpointResolution::NotProvided("field requires a vault position key"),
    };
    let require_strategy = |endpoint: Endpoint| match &key.subject {
        PositionSubject::Strategy(_) => EndpointResolution::Endpoint(endpoint),
        _ => EndpointResolution::NotProvided("field requires a liquidity strategy position key"),
    };
    match field {
        "multiply.pnl" => require_obligation(Endpoint::ObligationPnl),
        "borrowing.apr_apy_rewards" => EndpointResolution::NotProvided(
            "obligation-pnl has no verified APR/APY/rewards selection; rates are not interchangeable",
        ),
        "earn.pnl_usd" => require_vault(Endpoint::VaultPnl),
        "earn.total_earned" => EndpointResolution::NotProvided(
            "vault PnL contract has no verified Total Earned field mapping",
        ),
        "earn.apy" => require_vault(Endpoint::VaultMetrics),
        "liquidity.strategy_pnl" => require_strategy(Endpoint::LiquidityPnl),
        "liquidity.yield_rate" | "liquidity.rewards_apy" => {
            require_strategy(Endpoint::StrategyMetrics)
        }
        _ => EndpointResolution::NotProvided(
            "field is not served by a declared metrics API endpoint",
        ),
    }
}

fn endpoint_url(base_url: &str, endpoint: Endpoint, key: &PositionKey) -> String {
    let base = base_url.trim_end_matches('/');
    match endpoint {
        Endpoint::ObligationPnl => {
            let PositionSubject::Obligation(locator) = &key.subject else {
                unreachable!("endpoint resolution requires an obligation subject")
            };
            format!(
                "{base}/v2/kamino-market/{}/obligations/{}/pnl",
                encode_query_value(locator.market.0.as_str()),
                encode_query_value(locator.obligation.0.as_str())
            )
        }
        Endpoint::VaultPnl => {
            let PositionSubject::Vault(locator) = &key.subject else {
                unreachable!("endpoint resolution requires a vault subject")
            };
            format!(
                "{base}/kvaults/users/{}/vaults/{}/pnl",
                encode_query_value(key.wallet.as_str()),
                encode_query_value(locator.vault.0.as_str())
            )
        }
        Endpoint::VaultMetrics => {
            let PositionSubject::Vault(locator) = &key.subject else {
                unreachable!("endpoint resolution requires a vault subject")
            };
            format!(
                "{base}/kvaults/vaults/{}/metrics",
                encode_query_value(locator.vault.0.as_str())
            )
        }
        Endpoint::LiquidityPnl => {
            let PositionSubject::Strategy(locator) = &key.subject else {
                unreachable!("endpoint resolution requires a strategy subject")
            };
            format!(
                "{base}/v2/strategies/{}/shareholders/{}/pnl?env=mainnet-beta",
                encode_query_value(locator.strategy.0.as_str()),
                encode_query_value(key.wallet.as_str())
            )
        }
        Endpoint::StrategyMetrics => {
            let PositionSubject::Strategy(locator) = &key.subject else {
                unreachable!("endpoint resolution requires a strategy subject")
            };
            format!(
                "{base}/strategies/{}/metrics?env=mainnet-beta",
                encode_query_value(locator.strategy.0.as_str())
            )
        }
    }
}

fn default_pricing_for(field: &str) -> PricingBasis {
    match field {
        "multiply.pnl" | "earn.pnl_usd" | "liquidity.strategy_pnl" => PricingBasis {
            currency: Currency::Usd,
            period: ObservationPeriod::SinceInception,
        },
        "earn.apy" | "liquidity.yield_rate" | "liquidity.rewards_apy" => PricingBasis {
            currency: Currency::Usd,
            period: ObservationPeriod::Current,
        },
        _ => {
            let currency = match field_catalog()
                .get(field)
                .map(|contract| contract.unit.as_str())
            {
                Some("TokenAmount(decimals)") => Currency::Token,
                _ => Currency::Usd,
            };
            PricingBasis {
                currency,
                period: ObservationPeriod::Unknown,
            }
        }
    }
}

fn status_stop_reason(status: u16) -> StopReason {
    match status {
        429 => StopReason::LimitReached,
        401 | 403 => StopReason::Rejected,
        408 | 504 => StopReason::Timeout,
        400..=499 => StopReason::Rejected,
        _ => StopReason::SourceFailed,
    }
}

fn failed(detail: impl Into<String>) -> MetricLookup {
    MetricLookup::Failed {
        stop: StopReason::SourceFailed,
        detail: detail.into(),
    }
}

fn translate_response(
    root: &Json,
    endpoint: Endpoint,
    key: &PositionKey,
    field: &FieldId,
    pricing: &PricingBasis,
    read_at: Timestamp,
    url: &str,
) -> MetricLookup {
    match endpoint {
        Endpoint::ObligationPnl => translate_obligation_pnl(root, key, field, read_at, url),
        Endpoint::VaultPnl => translate_vault_pnl(root, key, field, read_at, url),
        Endpoint::VaultMetrics => translate_vault_metrics(root, key, field, pricing, read_at, url),
        Endpoint::LiquidityPnl => translate_liquidity_pnl(root, key, field, read_at, url),
        Endpoint::StrategyMetrics => {
            translate_strategy_metrics(root, key, field, pricing, read_at, url)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ObligationStatus {
    Complete,
    Partial,
    Unavailable,
}

fn translate_obligation_pnl(
    root: &Json,
    key: &PositionKey,
    field: &FieldId,
    read_at: Timestamp,
    url: &str,
) -> MetricLookup {
    let Some(version) = root.get("accountingVersion") else {
        return failed("obligation PnL response is missing accountingVersion; expected 2");
    };
    if !is_accounting_version_two(version) {
        return failed("obligation PnL accountingVersion must be 2");
    }
    let status = match obligation_status(root) {
        Ok(status) => status,
        Err(detail) => return failed(detail),
    };
    let reasons_present = match root.get("reasons") {
        None | Some(Json::Null) => false,
        Some(Json::Array(items)) => items.iter().any(Json::non_empty),
        Some(_) => return failed("obligation PnL reasons must be an array"),
    };
    let truncated_history = match root.get("truncatedHistory") {
        None | Some(Json::Null) => false,
        Some(Json::Bool(value)) => *value,
        Some(_) => return failed("obligation PnL truncatedHistory must be a boolean"),
    };
    if let Some(invested) = root.get("invested")
        && !matches!(invested, Json::Null | Json::Object(_))
    {
        return failed("obligation PnL invested must be an object or null");
    }
    let (mut value, forced_quality) = match extract_value(root, &["usd"]) {
        Ok(value) => value,
        Err(detail) => return failed(detail),
    };
    let mut quality = forced_quality.unwrap_or(MetricQuality::Complete);
    match status {
        ObligationStatus::Unavailable => {
            value = ObservationValue::Missing(MissingReason::Unavailable);
            quality = MetricQuality::Complete;
        }
        ObligationStatus::Partial => {
            quality = MetricQuality::TruncatedHistory;
        }
        ObligationStatus::Complete => {
            if reasons_present || truncated_history {
                quality = MetricQuality::TruncatedHistory;
            }
        }
    }
    let period = resolved_period(root, &[], ObservationPeriod::SinceInception);
    fact_lookup(
        root,
        key,
        field,
        value,
        Unit::Usd,
        Currency::Usd,
        period,
        quality,
        read_at,
        url,
    )
}

fn is_accounting_version_two(version: &Json) -> bool {
    match version {
        Json::Number(text) => text == "2",
        Json::String(text) => text.trim() == "2",
        _ => false,
    }
}

fn obligation_status(root: &Json) -> Result<ObligationStatus, &'static str> {
    let raw = match root.get("status") {
        None | Some(Json::Null) => return Ok(ObligationStatus::Complete),
        Some(Json::String(text)) => text,
        Some(_) => return Err("obligation PnL status must be a string"),
    };
    match normalize_token(raw).as_str() {
        "complete" => Ok(ObligationStatus::Complete),
        "partial" => Ok(ObligationStatus::Partial),
        "unavailable" => Ok(ObligationStatus::Unavailable),
        _ => Err("obligation PnL status must be complete, partial or unavailable"),
    }
}

fn translate_vault_pnl(
    root: &Json,
    key: &PositionKey,
    field: &FieldId,
    read_at: Timestamp,
    url: &str,
) -> MetricLookup {
    let Some(total_pnl) = root.get("totalPnl") else {
        return failed("vault PnL response is missing required totalPnl object");
    };
    if !matches!(total_pnl, Json::Object(_)) {
        return failed("vault PnL totalPnl must be an object");
    }
    for name in ["totalCostBasis", "queuedValue"] {
        if let Some(node) = root.get(name)
            && !matches!(node, Json::Null | Json::Object(_))
        {
            return failed(format!("vault PnL {name} must be an object or null"));
        }
    }
    let (value, forced_quality) = match extract_value(total_pnl, &["usd"]) {
        Ok(value) => value,
        Err(detail) => return failed(detail),
    };
    let period = resolved_period(root, &[total_pnl], ObservationPeriod::SinceInception);
    fact_lookup(
        root,
        key,
        field,
        value,
        Unit::Usd,
        Currency::Usd,
        period,
        forced_quality.unwrap_or(MetricQuality::Complete),
        read_at,
        url,
    )
}

fn translate_vault_metrics(
    root: &Json,
    key: &PositionKey,
    field: &FieldId,
    pricing: &PricingBasis,
    read_at: Timestamp,
    url: &str,
) -> MetricLookup {
    let (value, forced_quality) = match extract_value(root, &["apy"]) {
        Ok(value) => value,
        Err(detail) => return failed(detail),
    };
    let period = resolved_period(root, &[], ObservationPeriod::Current);
    fact_lookup(
        root,
        key,
        field,
        value,
        Unit::Ratio,
        pricing.currency,
        period,
        forced_quality.unwrap_or(MetricQuality::Complete),
        read_at,
        url,
    )
}

fn translate_liquidity_pnl(
    root: &Json,
    key: &PositionKey,
    field: &FieldId,
    read_at: Timestamp,
    url: &str,
) -> MetricLookup {
    let Some(total_pnl) = root.get("totalPnl") else {
        return failed("liquidity PnL response is missing required totalPnl object");
    };
    if !matches!(total_pnl, Json::Object(_)) {
        return failed("liquidity PnL totalPnl must be an object");
    }
    if let Some(cost_basis) = root.get("totalCostBasis")
        && !matches!(cost_basis, Json::Null | Json::Object(_))
    {
        return failed("liquidity PnL totalCostBasis must be an object or null");
    }
    let (value, forced_quality) = match extract_value(total_pnl, &["usd"]) {
        Ok(value) => value,
        Err(detail) => return failed(detail),
    };
    let period = resolved_period(root, &[total_pnl], ObservationPeriod::SinceInception);
    fact_lookup(
        root,
        key,
        field,
        value,
        Unit::Usd,
        Currency::Usd,
        period,
        forced_quality.unwrap_or(MetricQuality::Complete),
        read_at,
        url,
    )
}

fn translate_strategy_metrics(
    root: &Json,
    key: &PositionKey,
    field: &FieldId,
    pricing: &PricingBasis,
    read_at: Timestamp,
    url: &str,
) -> MetricLookup {
    let (parent, child) = match field.as_str() {
        "liquidity.yield_rate" => ("apy", "totalApy"),
        "liquidity.rewards_apy" => ("kaminoApy", "totalApy"),
        _ => {
            return MetricLookup::NotProvided {
                reason: "field is not served by the strategy metrics contract".to_string(),
            };
        }
    };
    let meta = root
        .get(parent)
        .filter(|node| matches!(node, Json::Object(_)));
    let meta_entries: Vec<&Json> = meta.into_iter().collect();
    let (value, forced_quality) = match extract_value(root, &[parent, child]) {
        Ok(value) => value,
        Err(detail) => return failed(detail),
    };
    let period = resolved_period(root, &meta_entries, ObservationPeriod::Current);
    fact_lookup(
        root,
        key,
        field,
        value,
        Unit::Ratio,
        pricing.currency,
        period,
        forced_quality.unwrap_or(MetricQuality::Complete),
        read_at,
        url,
    )
}

fn extract_value(
    container: &Json,
    path: &[&str],
) -> Result<(ObservationValue, Option<MetricQuality>), String> {
    let mut node = container;
    for key in path {
        let Some(next) = node.get(key) else {
            return Ok((ObservationValue::Missing(MissingReason::FieldAbsent), None));
        };
        node = next;
    }
    value_from_json(node).map_err(str::to_string)
}

fn resolved_period(root: &Json, meta: &[&Json], default: ObservationPeriod) -> ObservationPeriod {
    for node in std::iter::once(root).chain(meta.iter().copied()) {
        if let Some(raw) = node.get_any(&["period", "observation_period", "observationPeriod"]) {
            return parse_period_node(raw);
        }
    }
    default
}

fn parse_period_node(raw: &Json) -> ObservationPeriod {
    let rendered = match raw {
        Json::String(text) => text.clone(),
        _ => match raw.scalar_text() {
            Some(text) => text,
            None => return ObservationPeriod::Unknown,
        },
    };
    match normalize_token(&rendered).as_str() {
        "7d" | "sevendays" => ObservationPeriod::SevenDays,
        "30d" | "thirtydays" => ObservationPeriod::ThirtyDays,
        "alltime" | "all" => ObservationPeriod::AllTime,
        "sinceinception" | "inception" => ObservationPeriod::SinceInception,
        "current" | "snapshot" | "currentsnapshot" => ObservationPeriod::Current,
        _ => ObservationPeriod::Unknown,
    }
}

fn normalize_token(text: &str) -> String {
    text.chars()
        .filter(|ch| !matches!(ch, '_' | '-' | ' ' | '.'))
        .flat_map(|ch| ch.to_lowercase())
        .collect()
}

fn encode_query_value(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        let unreserved = matches!(
            byte,
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~'
        );
        if unreserved {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn fact_lookup(
    root: &Json,
    key: &PositionKey,
    field: &FieldId,
    value: ObservationValue,
    unit: Unit,
    currency: Currency,
    period: ObservationPeriod,
    quality: MetricQuality,
    read_at: Timestamp,
    url: &str,
) -> MetricLookup {
    let data_time = root
        .get_any(&[
            "dataTime",
            "data_time",
            "updatedAt",
            "updated_at",
            "timestamp",
        ])
        .and_then(Json::as_i64)
        .map(Timestamp::from_millis);
    let slot = root
        .get_any(&["slot", "appliedSlot", "applied_slot"])
        .and_then(Json::as_u64)
        .map(Slot);
    let fact = MetricFact {
        observation: Observation {
            key: key.clone(),
            line: None,
            field: field.clone(),
            value,
            unit,
            source: SourceRef {
                origin: SourceOrigin::MetricsApi,
                locator: url.to_string(),
            },
            observed_at: read_at,
            data_time,
            slot,
            corroborating_sources: Vec::new(),
        },
        basis: PricingBasis { currency, period },
        quality,
    };
    MetricLookup::Fact(Box::new(fact))
}

fn value_from_json(node: &Json) -> Result<(ObservationValue, Option<MetricQuality>), &'static str> {
    match node {
        Json::Null => Ok((ObservationValue::Null, None)),
        Json::Bool(value) => Ok((ObservationValue::Boolean(*value), None)),
        Json::Number(text) => ExactDecimal::parse(text.clone())
            .map(|decimal| (ObservationValue::Decimal(decimal), None))
            .map_err(|_| "metric value was not an exact decimal"),
        Json::String(text) => match normalize_token(text).as_str() {
            "sourcenull" => Ok((ObservationValue::Null, None)),
            "unavailable" | "missing" => {
                Ok((ObservationValue::Missing(MissingReason::Unavailable), None))
            }
            "pending" | "pendingverification" => Ok((
                ObservationValue::Missing(MissingReason::PendingVerification),
                Some(MetricQuality::PendingVerification),
            )),
            "notapplicable" | "na" => Ok((
                ObservationValue::Missing(MissingReason::NotApplicable),
                None,
            )),
            "notcomputed" => Ok((ObservationValue::Missing(MissingReason::NotComputed), None)),
            "truncated" | "truncatedhistory" => Ok((
                ObservationValue::Missing(MissingReason::TruncatedHistory),
                Some(MetricQuality::TruncatedHistory),
            )),
            "priceunavailable" => Ok((
                ObservationValue::Missing(MissingReason::PriceUnavailable),
                None,
            )),
            "rateunavailable" => Ok((
                ObservationValue::Missing(MissingReason::RateUnavailable),
                None,
            )),
            "stale" | "staledata" => Ok((ObservationValue::Missing(MissingReason::Stale), None)),
            "streamheld" => Ok((ObservationValue::Missing(MissingReason::StreamHeld), None)),
            "unknownperiod" | "unknown" => Ok((
                ObservationValue::Missing(MissingReason::UnknownPeriod),
                None,
            )),
            "unsupported" => Ok((ObservationValue::Missing(MissingReason::Unsupported), None)),
            "fieldabsent" => Ok((ObservationValue::Missing(MissingReason::FieldAbsent), None)),
            _ => ExactDecimal::parse(text.clone())
                .map(|decimal| (ObservationValue::Decimal(decimal), None))
                .map_err(|_| "metric value was not an exact decimal"),
        },
        Json::Array(_) | Json::Object(_) => Err("metric field value had an unexpected shape"),
    }
}

// Minimal JSON parser for the portfolio HTTP boundary.
//
// The plugin intentionally does not depend on a serialization framework,
// so the wire boundary carries a small self-contained reader. Numbers keep
// their original decimal text instead of passing through floating point.

use std::fmt;

#[derive(Debug, Clone, PartialEq)]
enum Json {
    Null,
    Bool(bool),
    Number(String),
    String(String),
    Array(Vec<Json>),
    Object(Vec<(String, Json)>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct JsonError {
    offset: usize,
    message: &'static str,
}

impl fmt::Display for JsonError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} at byte {}", self.message, self.offset)
    }
}

impl std::error::Error for JsonError {}

impl Json {
    fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Object(entries) => entries
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value),
            _ => None,
        }
    }

    fn get_any(&self, keys: &[&str]) -> Option<&Json> {
        keys.iter().find_map(|key| self.get(key))
    }

    fn as_u64(&self) -> Option<u64> {
        match self {
            Json::Number(text) => text.parse::<u64>().ok(),
            Json::String(text) => text.parse::<u64>().ok(),
            _ => None,
        }
    }

    fn as_i64(&self) -> Option<i64> {
        match self {
            Json::Number(text) => text.parse::<i64>().ok(),
            Json::String(text) => text.parse::<i64>().ok(),
            _ => None,
        }
    }

    fn scalar_text(&self) -> Option<String> {
        match self {
            Json::String(text) => Some(text.clone()),
            Json::Number(text) => Some(text.clone()),
            Json::Bool(value) => Some(value.to_string()),
            _ => None,
        }
    }

    fn non_empty(&self) -> bool {
        match self {
            Json::Null => false,
            Json::Bool(false) => false,
            Json::String(text) => !text.is_empty(),
            Json::Array(items) => !items.is_empty(),
            Json::Object(entries) => !entries.is_empty(),
            _ => true,
        }
    }
}

fn parse_json(input: &str) -> Result<Json, JsonError> {
    let mut parser = Parser {
        bytes: input.as_bytes(),
        position: 0,
        depth: 0,
    };
    parser.skip_whitespace();
    let value = parser.parse_value()?;
    parser.skip_whitespace();
    if parser.position != parser.bytes.len() {
        return Err(JsonError {
            offset: parser.position,
            message: "unexpected trailing input",
        });
    }
    Ok(value)
}

const MAX_DEPTH: usize = 128;

struct Parser<'a> {
    bytes: &'a [u8],
    position: usize,
    depth: usize,
}

impl<'a> Parser<'a> {
    fn skip_whitespace(&mut self) {
        while let Some(byte) = self.bytes.get(self.position) {
            if matches!(byte, b' ' | b'\t' | b'\r' | b'\n') {
                self.position += 1;
            } else {
                break;
            }
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.position).copied()
    }

    fn bump(&mut self) -> Option<u8> {
        let byte = self.peek()?;
        self.position += 1;
        Some(byte)
    }

    fn error(&self, message: &'static str) -> JsonError {
        JsonError {
            offset: self.position,
            message,
        }
    }

    fn parse_value(&mut self) -> Result<Json, JsonError> {
        self.skip_whitespace();
        match self.peek() {
            Some(b'n') => self.parse_literal("null", Json::Null),
            Some(b't') => self.parse_literal("true", Json::Bool(true)),
            Some(b'f') => self.parse_literal("false", Json::Bool(false)),
            Some(b'"') => self.parse_string().map(Json::String),
            Some(b'[') => self.parse_array(),
            Some(b'{') => self.parse_object(),
            Some(b'-' | b'0'..=b'9') => self.parse_number(),
            Some(_) => Err(self.error("unexpected token")),
            None => Err(self.error("unexpected end of input")),
        }
    }

    fn parse_literal(&mut self, literal: &str, value: Json) -> Result<Json, JsonError> {
        let end = self.position + literal.len();
        if self.bytes.get(self.position..end) == Some(literal.as_bytes()) {
            self.position = end;
            Ok(value)
        } else {
            Err(self.error("invalid literal"))
        }
    }

    fn parse_number(&mut self) -> Result<Json, JsonError> {
        let start = self.position;
        if self.peek() == Some(b'-') {
            self.position += 1;
        }
        let digits_start = self.position;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.position += 1;
        }
        if self.position == digits_start {
            return Err(self.error("invalid number"));
        }
        if self.peek() == Some(b'.') {
            self.position += 1;
            let fraction_start = self.position;
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.position += 1;
            }
            if self.position == fraction_start {
                return Err(self.error("invalid number fraction"));
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.position += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.position += 1;
            }
            let exponent_start = self.position;
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.position += 1;
            }
            if self.position == exponent_start {
                return Err(self.error("invalid number exponent"));
            }
        }
        let text = std::str::from_utf8(&self.bytes[start..self.position])
            .map_err(|_| self.error("invalid number encoding"))?;
        Ok(Json::Number(text.to_string()))
    }

    fn parse_string(&mut self) -> Result<String, JsonError> {
        if self.bump() != Some(b'"') {
            return Err(self.error("expected string"));
        }
        let mut out = String::new();
        loop {
            let byte = self
                .bump()
                .ok_or_else(|| self.error("unterminated string"))?;
            match byte {
                b'"' => return Ok(out),
                b'\\' => {
                    let escaped = self
                        .bump()
                        .ok_or_else(|| self.error("unterminated escape"))?;
                    match escaped {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{0008}'),
                        b'f' => out.push('\u{000c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let first = self.parse_hex4()?;
                            let code_point = if (0xD800..=0xDBFF).contains(&first) {
                                if self.bump() != Some(b'\\') || self.bump() != Some(b'u') {
                                    return Err(self.error("missing low surrogate"));
                                }
                                let second = self.parse_hex4()?;
                                if !(0xDC00..=0xDFFF).contains(&second) {
                                    return Err(self.error("invalid low surrogate"));
                                }
                                0x10000
                                    + (((first as u32) - 0xD800) << 10)
                                    + ((second as u32) - 0xDC00)
                            } else {
                                first as u32
                            };
                            let ch = char::from_u32(code_point)
                                .ok_or_else(|| self.error("invalid unicode escape"))?;
                            out.push(ch);
                        }
                        _ => return Err(self.error("invalid escape")),
                    }
                }
                0x00..=0x1F => return Err(self.error("control character in string")),
                0x20..=0x7F => out.push(byte as char),
                _ => {
                    // Decode a UTF-8 sequence starting at the previous byte.
                    let start = self.position - 1;
                    let mut end = self.position;
                    while end < self.bytes.len() && (self.bytes[end] & 0b1100_0000) == 0b1000_0000 {
                        end += 1;
                    }
                    let text = std::str::from_utf8(&self.bytes[start..end])
                        .map_err(|_| self.error("invalid string encoding"))?;
                    out.push_str(text);
                    self.position = end;
                }
            }
        }
    }

    fn parse_hex4(&mut self) -> Result<u16, JsonError> {
        let mut value = 0u16;
        for _ in 0..4 {
            let byte = self
                .bump()
                .ok_or_else(|| self.error("unterminated unicode escape"))?;
            let digit = match byte {
                b'0'..=b'9' => (byte - b'0') as u16,
                b'a'..=b'f' => (byte - b'a' + 10) as u16,
                b'A'..=b'F' => (byte - b'A' + 10) as u16,
                _ => return Err(self.error("invalid unicode escape")),
            };
            value = (value << 4) | digit;
        }
        Ok(value)
    }

    fn parse_array(&mut self) -> Result<Json, JsonError> {
        if self.depth >= MAX_DEPTH {
            return Err(self.error("maximum nesting depth exceeded"));
        }
        self.depth += 1;
        self.position += 1; // '['
        let mut items = Vec::new();
        self.skip_whitespace();
        if self.peek() == Some(b']') {
            self.position += 1;
            self.depth -= 1;
            return Ok(Json::Array(items));
        }
        loop {
            let value = self.parse_value()?;
            items.push(value);
            self.skip_whitespace();
            match self.bump() {
                Some(b',') => continue,
                Some(b']') => break,
                _ => return Err(self.error("expected ',' or ']'")),
            }
        }
        self.depth -= 1;
        Ok(Json::Array(items))
    }

    fn parse_object(&mut self) -> Result<Json, JsonError> {
        if self.depth >= MAX_DEPTH {
            return Err(self.error("maximum nesting depth exceeded"));
        }
        self.depth += 1;
        self.position += 1; // '{'
        let mut entries = Vec::new();
        self.skip_whitespace();
        if self.peek() == Some(b'}') {
            self.position += 1;
            self.depth -= 1;
            return Ok(Json::Object(entries));
        }
        loop {
            self.skip_whitespace();
            let key = self.parse_string()?;
            self.skip_whitespace();
            if self.bump() != Some(b':') {
                return Err(self.error("expected ':'"));
            }
            let value = self.parse_value()?;
            entries.push((key, value));
            self.skip_whitespace();
            match self.bump() {
                Some(b',') => continue,
                Some(b'}') => break,
                _ => return Err(self.error("expected ',' or '}'")),
            }
        }
        self.depth -= 1;
        Ok(Json::Object(entries))
    }
}

#[cfg(test)]
mod fixture_tests {
    use super::{Json, parse_json};

    fn string_field<'a>(json: &'a Json, key: &str) -> &'a str {
        match json.get(key) {
            Some(Json::String(value)) => value.as_str(),
            other => panic!("expected string field {key}, got {other:?}"),
        }
    }

    #[test]
    fn strategy_metrics_fixture_replay_decodes_escaped_token_mints() {
        let raw = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../fixtures/positions/contracts/metrics-strategy-metrics-2026-12-18.json"
        ))
        .expect("read strategy metrics contract fixture");
        assert!(raw.contains("\\u0041Mint"));
        assert!(raw.contains("\\u0042Mint"));
        let parsed = parse_json(&raw).expect("fixture must decode through the metrics JSON parser");
        let token_a_key = ["token", "A", "Mint"].concat();
        let token_b_key = ["token", "B", "Mint"].concat();
        let expected_a = [
            "KMNo3nJs", "BXfcpJTV", "hZcXLW7R", "mTwTt4GV", "FE7suUBo", "9sS",
        ]
        .concat();
        let expected_b = [
            "EPjFWdd5", "AufqSSqe", "M2qN1xzy", "bapC8G4w", "EGGkZwyT", "Dt1v",
        ]
        .concat();
        assert_eq!(string_field(&parsed, &token_a_key), expected_a);
        assert_eq!(string_field(&parsed, &token_b_key), expected_b);
        let reward_mints = match parsed.get("rewardMints") {
            Some(Json::Array(items)) => items,
            other => panic!("expected rewardMints array, got {other:?}"),
        };
        assert_eq!(reward_mints.len(), 1);
        assert_eq!(
            string_field(
                &Json::Object(vec![("reward".to_string(), reward_mints[0].clone())]),
                "reward"
            ),
            expected_b
        );
    }
}
