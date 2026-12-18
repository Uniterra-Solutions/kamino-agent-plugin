//! HTTP-backed metrics source over an injected transport port.
//!
//! The source maps each cataloged metrics field to the applicable documented
//! endpoint (per-obligation P&L, vault P&L, vault metrics, liquidity P&L and
//! strategy metrics), sends only GET reads for `mainnet-beta`, and translates
//! status, period, currency, null/absent values and quality flags into the
//! existing [`MetricFact`]/[`MetricQuality`] model. Unknown periods are never
//! defaulted and unavailable/ambiguous fields are never converted to zero.

use std::cell::RefCell;
use std::collections::BTreeMap;

use kamino_agent_data::contracts::{Currency, ObservationPeriod, PricingBasis, StopReason};
use kamino_agent_data::positions::field_catalog;
use kamino_agent_data::shapes::*;

use super::http::{HttpRequest, HttpResponse, HttpTransport, TransportError};
use super::{MetricFact, MetricLookup, MetricQuality, MetricsSource};

/// Metrics endpoint configuration. A blank base URL leaves the source
/// unsupported and issues zero requests; no default network is substituted.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MetricsConfig {
    base_url: Option<String>,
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
                detail:
                    "metrics endpoint base URL is not configured; no request was issued and no default endpoint was substituted"
                        .to_string(),
            };
        };
        let endpoint = match endpoint_for(field.as_str(), key) {
            EndpointResolution::Endpoint(endpoint, resource) => (endpoint, resource),
            EndpointResolution::NotProvided(reason) => {
                return MetricLookup::NotProvided {
                    reason: reason.to_string(),
                };
            }
            EndpointResolution::Unverified(reason) => {
                return MetricLookup::NotProvided {
                    reason: reason.to_string(),
                };
            }
        };
        let (endpoint, resource) = endpoint;
        let url = endpoint_url(base_url, endpoint, key, &resource);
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
        translate_response(&root, key, field, pricing, read_at, &url)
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

#[derive(Debug, Clone, Copy)]
enum Endpoint {
    ObligationPnl,
    VaultPnl,
    VaultMetrics,
    LiquidityPnl,
    StrategyMetrics,
}

impl Endpoint {
    fn path(self) -> &'static str {
        match self {
            Endpoint::ObligationPnl => "/borrow/user-and-loans-data/obligation-pnl",
            Endpoint::VaultPnl => "/earn/user-data/user-vault-pnl",
            Endpoint::VaultMetrics => "/earn/vault-data/vault-metrics",
            Endpoint::LiquidityPnl => "/liquidity/user-data/user-pnl",
            Endpoint::StrategyMetrics => "/liquidity/strategy-data/strategy-metrics",
        }
    }

    fn query(self, key: &PositionKey, resource: &str) -> String {
        let encoded_resource = encode_query_value(resource);
        match self {
            Endpoint::ObligationPnl => format!(
                "wallet={}&obligation={}",
                encode_query_value(key.wallet.as_str()),
                encoded_resource
            ),
            Endpoint::VaultPnl => format!(
                "wallet={}&vault={}",
                encode_query_value(key.wallet.as_str()),
                encoded_resource
            ),
            Endpoint::VaultMetrics => format!("vault={encoded_resource}"),
            Endpoint::LiquidityPnl => format!(
                "wallet={}&strategy={}",
                encode_query_value(key.wallet.as_str()),
                encoded_resource
            ),
            Endpoint::StrategyMetrics => format!("strategy={encoded_resource}"),
        }
    }
}

enum EndpointResolution {
    Endpoint(Endpoint, String),
    NotProvided(&'static str),
    Unverified(&'static str),
}

fn endpoint_for(field: &str, key: &PositionKey) -> EndpointResolution {
    let require_obligation = |endpoint: Endpoint| match &key.subject {
        PositionSubject::Obligation(locator) => {
            EndpointResolution::Endpoint(endpoint, locator.obligation.as_str().to_string())
        }
        _ => EndpointResolution::NotProvided("field requires an obligation position key"),
    };
    let require_vault = |endpoint: Endpoint| match &key.subject {
        PositionSubject::Vault(locator) => {
            EndpointResolution::Endpoint(endpoint, locator.vault.as_str().to_string())
        }
        _ => EndpointResolution::NotProvided("field requires a vault position key"),
    };
    let require_strategy = |endpoint: Endpoint| match &key.subject {
        PositionSubject::Strategy(locator) => {
            EndpointResolution::Endpoint(endpoint, locator.strategy.as_str().to_string())
        }
        _ => EndpointResolution::NotProvided("field requires a liquidity strategy position key"),
    };
    match field {
        "multiply.pnl" => require_obligation(Endpoint::ObligationPnl),
        "borrowing.apr_apy_rewards" => EndpointResolution::Unverified(
            "obligation-pnl has no verified APR/APY/rewards selection; rates are not interchangeable",
        ),
        "earn.pnl_usd" | "earn.total_earned" => require_vault(Endpoint::VaultPnl),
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

fn endpoint_url(base_url: &str, endpoint: Endpoint, key: &PositionKey, resource: &str) -> String {
    format!(
        "{}{}?{}",
        base_url.trim_end_matches('/'),
        endpoint.path(),
        endpoint.query(key, resource)
    )
}

fn default_pricing_for(field: &str) -> PricingBasis {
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

fn status_stop_reason(status: u16) -> StopReason {
    match status {
        429 => StopReason::LimitReached,
        401 | 403 => StopReason::Rejected,
        408 | 504 => StopReason::Timeout,
        400..=499 => StopReason::Rejected,
        _ => StopReason::SourceFailed,
    }
}

fn stop_reason_from_text(text: &str) -> StopReason {
    let normalized = normalize_token(text);
    if normalized.contains("timeout")
        || normalized.contains("timedout")
        || normalized.contains("504")
    {
        StopReason::Timeout
    } else if normalized.contains("ratelimit")
        || normalized.contains("toomany")
        || normalized.contains("limit")
        || normalized.contains("429")
    {
        StopReason::LimitReached
    } else if normalized.contains("reject")
        || normalized.contains("forbidden")
        || normalized.contains("unauthor")
        || normalized.contains("401")
        || normalized.contains("403")
    {
        StopReason::Rejected
    } else if normalized.contains("unsupported") {
        StopReason::Unsupported
    } else {
        StopReason::SourceFailed
    }
}

fn translate_response(
    root: &Json,
    key: &PositionKey,
    field: &FieldId,
    pricing: &PricingBasis,
    read_at: Timestamp,
    url: &str,
) -> MetricLookup {
    let status_text = root
        .get("status")
        .and_then(Json::as_str)
        .unwrap_or("complete");
    let normalized_status = normalize_token(status_text);
    let failure_text = response_failure_text(root, status_text, &normalized_status);
    if let Some(text) = failure_text {
        let stop = stop_reason_from_text(&text);
        return MetricLookup::Failed {
            stop,
            detail: format!("metrics source reported failure: {}", summarize(text)),
        };
    }
    if !matches!(
        normalized_status.as_str(),
        "complete"
            | "ok"
            | "available"
            | "verified"
            | "partial"
            | "incomplete"
            | "truncated"
            | "truncatedhistory"
            | "pending"
            | "pendingverification"
            | "notapplicable"
            | "na"
    ) {
        return MetricLookup::Failed {
            stop: StopReason::SourceFailed,
            detail: "metrics source returned an unrecognized quality status".to_string(),
        };
    }

    let extracted = match extract_field(root, field.as_str(), &normalized_status, pricing) {
        Extract::Value(picked) => picked,
        Extract::PendingRate => Picked {
            value: None,
            meta: None,
            forced_missing: Some(MissingReason::PendingVerification),
        },
        Extract::NotProvided(reason) => {
            return MetricLookup::NotProvided {
                reason: reason.to_string(),
            };
        }
    };

    let meta = extracted.meta.as_ref();
    let lookup_meta = |keys: &[&str]| -> Option<&Json> {
        meta.and_then(|value| value.get_any(keys))
            .or_else(|| root.get_any(keys))
    };
    let period = parse_period(lookup_meta(&[
        "period",
        "observation_period",
        "observationPeriod",
    ]));
    let declared_currency = match lookup_meta(&["currency", "quote_currency", "quoteCurrency"]) {
        Some(Json::Null) | None => None,
        Some(value) => {
            let text = match value {
                Json::String(text) => text.clone(),
                _ => value.scalar_text().unwrap_or_default(),
            };
            match Some(normalize_token(&text)).as_deref() {
                Some("usd") => Some(Currency::Usd),
                Some("token") | Some("tokens") | Some("tokenamount") => Some(Currency::Token),
                _ => {
                    return MetricLookup::Failed {
                        stop: StopReason::SourceFailed,
                        detail: "metrics source returned an unrecognized currency basis"
                            .to_string(),
                    };
                }
            }
        }
    };
    let catalog_unit = field_catalog()
        .get(field.as_str())
        .map(|contract| contract.unit.as_str())
        .unwrap_or("PendingVerification");
    if (catalog_unit == "Usd" && declared_currency == Some(Currency::Token))
        || (catalog_unit == "TokenAmount(decimals)" && declared_currency == Some(Currency::Usd))
    {
        return MetricLookup::Failed {
            stop: StopReason::SourceFailed,
            detail: "metrics source currency basis contradicts the field catalog unit".to_string(),
        };
    }
    let (unit, currency) = unit_and_currency(field.as_str(), declared_currency, pricing);

    let truncated = lookup_meta(&["truncatedHistory", "truncated_history", "truncated"])
        .and_then(Json::as_bool)
        .unwrap_or(false)
        || matches!(
            normalized_status.as_str(),
            "partial" | "incomplete" | "truncated" | "truncatedhistory"
        );
    let pending = lookup_meta(&["pending", "pendingVerification", "pending_verification"])
        .and_then(Json::as_bool)
        .unwrap_or(false)
        || matches!(
            normalized_status.as_str(),
            "pending" | "pendingverification"
        );
    let not_applicable = matches!(normalized_status.as_str(), "notapplicable" | "na")
        || lookup_meta(&["notApplicable", "not_applicable"])
            .and_then(Json::as_bool)
            .unwrap_or(false);
    let rule = not_applicable_rule(meta, root);

    let mut value = match extracted.forced_missing {
        Some(reason) => ObservationValue::Missing(reason),
        None => match extracted.value {
            None => ObservationValue::Missing(MissingReason::FieldAbsent),
            Some(node) => match value_from_json(&node) {
                Ok((value, quality_override)) => {
                    if let Some(quality) = quality_override {
                        return fact_lookup(
                            root,
                            key,
                            field,
                            pricing,
                            read_at,
                            url,
                            period,
                            unit,
                            currency,
                            value,
                            Some(quality),
                            truncated,
                            pending,
                            not_applicable,
                            rule,
                        );
                    }
                    value
                }
                Err(detail) => {
                    return MetricLookup::Failed {
                        stop: StopReason::SourceFailed,
                        detail: detail.to_string(),
                    };
                }
            },
        },
    };

    if not_applicable
        && matches!(
            value,
            ObservationValue::Decimal(_) | ObservationValue::Missing(_)
        )
    {
        value = ObservationValue::Missing(MissingReason::NotApplicable);
    }
    fact_lookup(
        root,
        key,
        field,
        pricing,
        read_at,
        url,
        period,
        unit,
        currency,
        value,
        None,
        truncated,
        pending,
        not_applicable,
        rule,
    )
}

#[allow(clippy::too_many_arguments)]
fn fact_lookup(
    root: &Json,
    key: &PositionKey,
    field: &FieldId,
    _pricing: &PricingBasis,
    read_at: Timestamp,
    url: &str,
    period: ObservationPeriod,
    unit: Unit,
    currency: Currency,
    value: ObservationValue,
    quality_override: Option<MetricQuality>,
    truncated: bool,
    pending: bool,
    not_applicable: bool,
    rule: Option<String>,
) -> MetricLookup {
    let quality = if let Some(quality) = quality_override {
        quality
    } else if not_applicable {
        match rule {
            Some(rule) if !rule.trim().is_empty() => MetricQuality::NotApplicable { rule },
            _ => MetricQuality::Complete,
        }
    } else if truncated {
        MetricQuality::TruncatedHistory
    } else if pending {
        MetricQuality::PendingVerification
    } else {
        MetricQuality::Complete
    };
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
        },
        basis: PricingBasis { currency, period },
        quality,
    };
    MetricLookup::Fact(Box::new(fact))
}

fn response_failure_text(
    root: &Json,
    status_text: &str,
    normalized_status: &str,
) -> Option<String> {
    if matches!(
        normalized_status,
        "failed"
            | "failure"
            | "error"
            | "timeout"
            | "timedout"
            | "rejected"
            | "forbidden"
            | "ratelimit"
            | "ratelimited"
            | "toomanyrequests"
            | "limitreached"
            | "unsupported"
    ) {
        return Some(response_reason_text(root).unwrap_or_else(|| status_text.to_string()));
    }
    if root.get("success").and_then(Json::as_bool) == Some(false) {
        return Some(response_reason_text(root).unwrap_or_else(|| "success=false".to_string()));
    }
    if let Some(error) = root.get("error")
        && error.non_empty()
    {
        return Some(error_text(error));
    }
    if let Some(code) = root
        .get_any(&["errorCode", "error_code"])
        .filter(|value| value.non_empty())
    {
        return Some(code.scalar_text().unwrap_or_default());
    }
    None
}

fn response_reason_text(root: &Json) -> Option<String> {
    for key in ["reasons", "reason"] {
        match root.get(key) {
            Some(Json::String(text)) if !text.is_empty() => return Some(text.clone()),
            Some(Json::Array(items)) => {
                let joined = items
                    .iter()
                    .filter_map(Json::as_str)
                    .collect::<Vec<_>>()
                    .join(",");
                if !joined.is_empty() {
                    return Some(joined);
                }
            }
            _ => {}
        }
    }
    root.get("message")
        .and_then(Json::as_str)
        .map(str::to_string)
}

fn error_text(error: &Json) -> String {
    if let Some(text) = error.as_str() {
        return text.to_string();
    }
    if let Some(code) = error.get_any(&["code", "errorCode", "error_code", "name"])
        && let Some(text) = code.scalar_text()
    {
        return text;
    }
    if let Some(message) = error.get("message")
        && let Some(text) = message.as_str()
    {
        return text.to_string();
    }
    error.scalar_text().unwrap_or_default()
}

fn summarize(text: String) -> String {
    let mut out = text.chars().take(120).collect::<String>();
    if out.len() == 120 {
        out.push_str("...");
    }
    out
}

fn not_applicable_rule(meta: Option<&Json>, root: &Json) -> Option<String> {
    let lookup = |keys: &[&str]| -> Option<&Json> {
        meta.and_then(|value| value.get_any(keys))
            .or_else(|| root.get_any(keys))
    };
    for key in ["notApplicableRule", "not_applicable_rule", "rule"] {
        if let Some(value) = lookup(&[key])
            && let Some(text) = value.as_str().filter(|text| !text.trim().is_empty())
        {
            return Some(text.to_string());
        }
    }
    if let Some(value) = lookup(&["reason"])
        && let Some(text) = value.as_str().filter(|text| !text.trim().is_empty())
    {
        return Some(text.to_string());
    }
    if let Some(Json::Array(items)) = lookup(&["reasons"])
        && let Some(text) = items
            .iter()
            .filter_map(Json::as_str)
            .find(|text| !text.trim().is_empty())
    {
        return Some(text.to_string());
    }
    None
}

struct Picked {
    value: Option<Json>,
    meta: Option<Json>,
    forced_missing: Option<MissingReason>,
}

enum Extract {
    Value(Picked),
    PendingRate,
    NotProvided(&'static str),
}

fn extract_field(
    root: &Json,
    field: &str,
    normalized_status: &str,
    _pricing: &PricingBasis,
) -> Extract {
    match field {
        "multiply.pnl" => pick(root, &["pnl", "pnl_usd", "pnlUsd"]),
        "earn.pnl_usd" => pick(root, &["pnl_usd", "pnlUsd", "pnl"]),
        "earn.total_earned" => pick(root, &["total_earned", "totalEarned"]),
        "earn.apy" => pick(root, &["apy", "apy_ratio", "apyRatio"]),
        "liquidity.strategy_pnl" => pick(root, &["pnl", "strategy_pnl", "strategyPnl"]),
        "liquidity.rewards_apy" => pick(root, &["rewards_apy", "rewardsApy"]),
        "liquidity.yield_rate" => pick_yield_rate(root, normalized_status),
        "borrowing.apr_apy_rewards" => Extract::NotProvided(
            "obligation-pnl has no verified APR/APY/rewards selection; rates are not interchangeable",
        ),
        _ => Extract::NotProvided("field is not served by a declared metrics API endpoint"),
    }
}

fn pick(root: &Json, keys: &[&str]) -> Extract {
    let Some(node) = root.get_any(keys) else {
        return Extract::Value(Picked {
            value: None,
            meta: None,
            forced_missing: None,
        });
    };
    match node {
        Json::Object(_) if node.get("value").is_some() || node.get("amount").is_some() => {
            let value = node.get("value").or_else(|| node.get("amount")).cloned();
            Extract::Value(Picked {
                value,
                meta: Some(node.clone()),
                forced_missing: None,
            })
        }
        other => Extract::Value(Picked {
            value: Some(other.clone()),
            meta: None,
            forced_missing: None,
        }),
    }
}

fn pick_yield_rate(root: &Json, normalized_status: &str) -> Extract {
    let rate_type = root
        .get_any(&["yield_rate_type", "yieldRateType", "rate_type", "rateType"])
        .and_then(Json::as_str)
        .map(normalize_token);
    match rate_type.as_deref() {
        Some("apr") | Some("apy") | Some("rewardsapy") | Some("rewardapy") => {}
        Some(_) => return Extract::PendingRate,
        None => {}
    }
    if let Some(node) = root.get_any(&["yield_rate", "yieldRate"]) {
        if rate_type.is_none() {
            return Extract::PendingRate;
        }
        return pick_node(node);
    }
    match rate_type.as_deref() {
        Some("apr") => pick(root, &["apr"]),
        Some("apy") => pick(root, &["apy"]),
        Some("rewardsapy") | Some("rewardapy") => pick(root, &["rewards_apy", "rewardsApy"]),
        _ => {
            let _ = normalized_status;
            Extract::PendingRate
        }
    }
}

fn pick_node(node: &Json) -> Extract {
    match node {
        Json::Object(_) if node.get("value").is_some() || node.get("amount").is_some() => {
            let value = node.get("value").or_else(|| node.get("amount")).cloned();
            Extract::Value(Picked {
                value,
                meta: Some(node.clone()),
                forced_missing: None,
            })
        }
        other => Extract::Value(Picked {
            value: Some(other.clone()),
            meta: None,
            forced_missing: None,
        }),
    }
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

fn unit_and_currency(
    field: &str,
    declared_currency: Option<Currency>,
    pricing: &PricingBasis,
) -> (Unit, Currency) {
    let unit_name = field_catalog()
        .get(field)
        .map(|contract| contract.unit.as_str())
        .unwrap_or("PendingVerification");
    match unit_name {
        "Usd" => (Unit::Usd, Currency::Usd),
        "Ratio" => (Unit::Ratio, declared_currency.unwrap_or(pricing.currency)),
        "Percent" => (Unit::Percent, declared_currency.unwrap_or(pricing.currency)),
        "TokenAmount(decimals)" => (Unit::TokenAmount(0), Currency::Token),
        _ => {
            if field.contains("apy")
                || field.contains("apr")
                || field.contains("yield")
                || field.contains("reward")
            {
                (Unit::Ratio, declared_currency.unwrap_or(pricing.currency))
            } else {
                let currency = declared_currency.unwrap_or(pricing.currency);
                let unit = if currency == Currency::Usd {
                    Unit::Usd
                } else {
                    Unit::TokenAmount(0)
                };
                (unit, currency)
            }
        }
    }
}

fn parse_period(raw: Option<&Json>) -> ObservationPeriod {
    let Some(raw) = raw else {
        return ObservationPeriod::Unknown;
    };
    let text = match raw {
        Json::String(text) => text.clone(),
        _ => match raw.scalar_text() {
            Some(text) => text,
            None => return ObservationPeriod::Unknown,
        },
    };
    match normalize_token(&text).as_str() {
        "7d" | "sevendays" => ObservationPeriod::SevenDays,
        "30d" | "thirtydays" => ObservationPeriod::ThirtyDays,
        "alltime" | "all" => ObservationPeriod::AllTime,
        "sinceinception" | "inception" => ObservationPeriod::SinceInception,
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

    fn as_str(&self) -> Option<&str> {
        match self {
            Json::String(text) => Some(text),
            _ => None,
        }
    }

    fn as_bool(&self) -> Option<bool> {
        match self {
            Json::Bool(value) => Some(*value),
            _ => None,
        }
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
