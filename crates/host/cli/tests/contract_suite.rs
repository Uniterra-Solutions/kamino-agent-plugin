//! Offline contract suite driven by the real 2026-12-18 API fixtures.
//!
//! Every fixture listed in `fixtures/positions/contracts/manifest.json` is
//! validated for capture metadata, secret-free content and real top-level
//! shape, then replayed through the default portfolio and metrics plugins
//! through fixed transports. No network access is used and no fixture is
//! edited.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use uniclaviger_data::contracts::{
    Currency, EvidenceOutcome, ExternalEvidence, FieldRequest, MetricsReadRequest,
    ObservationPeriod, PortfolioReadRequest, PricingBasis,
};
use uniclaviger_data::positions::{FieldCatalog, MintDecimalsCatalog, PAGE_VERSION};
use uniclaviger_data::shapes::*;
use uniclaviger_metrics as metrics_plugin;
use uniclaviger_portfolio as portfolio_plugin;
use uniclaviger_store::{
    LoadDecimalsOutcome, LoadDecimalsTask, LoadFieldCatalogOutcome, LoadFieldCatalogTask,
};

fn field_catalog() -> &'static FieldCatalog {
    static CATALOG: std::sync::OnceLock<FieldCatalog> = std::sync::OnceLock::new();
    CATALOG.get_or_init(|| match LoadFieldCatalogTask::load() {
        LoadFieldCatalogOutcome::Fields(fields) => fields,
        other => panic!("field catalog must load, got {other:?}"),
    })
}

fn mint_decimals() -> &'static MintDecimalsCatalog {
    static DECIMALS: std::sync::OnceLock<MintDecimalsCatalog> = std::sync::OnceLock::new();
    DECIMALS.get_or_init(|| match LoadDecimalsTask::load() {
        LoadDecimalsOutcome::Decimals(decimals) => decimals,
        other => panic!("decimals catalog must load, got {other:?}"),
    })
}

fn catalog_field(field: &FieldId) -> bool {
    field_catalog()
        .fields
        .iter()
        .any(|row| row.id == field.as_str())
}

const API_BASE: &str = "https://api.kamino.finance";
const READ_AT: i64 = 1_767_000_000_000;
const SECTIONS: [&str; 8] = [
    "lending",
    "multiply",
    "leverage",
    "liquidity",
    "earn",
    "privateCredit",
    "staking",
    "withdrawTickets",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum FixtureKind {
    Portfolio,
    ObligationPnl,
    VaultPnl,
    VaultMetrics,
    LiquidityPnl,
    StrategyMetrics,
}

impl FixtureKind {
    const ALL: [FixtureKind; 6] = [
        FixtureKind::Portfolio,
        FixtureKind::ObligationPnl,
        FixtureKind::VaultPnl,
        FixtureKind::VaultMetrics,
        FixtureKind::LiquidityPnl,
        FixtureKind::StrategyMetrics,
    ];
}

#[derive(Debug, Clone)]
struct ManifestEntry {
    file: String,
    source_url: String,
    endpoint: String,
    wallet: String,
    kind: FixtureKind,
}

impl ManifestEntry {
    fn segments(&self) -> Vec<&str> {
        self.endpoint
            .split('?')
            .next()
            .unwrap_or(&self.endpoint)
            .split('/')
            .filter(|segment| !segment.is_empty())
            .collect()
    }

    fn query(&self) -> Option<&str> {
        self.endpoint.split_once('?').map(|(_, query)| query)
    }
}

fn contracts_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .join("fixtures/positions/contracts")
}

fn forbidden_tokens() -> Vec<String> {
    vec![
        concat!("/v1/", "portfolio").to_string(),
        concat!("/mainnet", "-beta/").to_string(),
        concat!("/positions", "?section=").to_string(),
        concat!("/borrow/user-and-", "loans-data/obligation-pnl").to_string(),
        concat!("/earn/", "user-data/user-vault-pnl").to_string(),
        concat!("/earn/", "vault-data/vault-metrics").to_string(),
        concat!("/liquidity/", "user-data/user-pnl").to_string(),
        concat!("/liquidity/", "strategy-data/strategy-metrics").to_string(),
        concat!("required_metrics", "_fields").to_string(),
    ]
}

fn assert_no_stub_tokens(text: &str, context: &str) {
    for token in forbidden_tokens() {
        assert!(
            !text.contains(token.as_str()),
            "old stub token {token:?} appears in {context}"
        );
    }
}

fn require_str<'a>(value: &'a Value, key: &str, context: &str) -> Result<&'a str, String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .ok_or_else(|| format!("{context}: missing or empty string field {key:?}"))
}

fn require_u64(value: &Value, key: &str, context: &str) -> Result<u64, String> {
    value
        .get(key)
        .and_then(Value::as_u64)
        .ok_or_else(|| format!("{context}: missing unsigned integer field {key:?}"))
}

fn require_object<'a>(
    value: &'a Value,
    key: &str,
    context: &str,
) -> Result<&'a serde_json::Map<String, Value>, String> {
    value
        .get(key)
        .and_then(Value::as_object)
        .ok_or_else(|| format!("{context}: field {key:?} must be a JSON object"))
}

fn require_string_fields(value: &Value, fields: &[&str], context: &str) -> Result<(), String> {
    for field in fields {
        require_str(value, field, context)?;
    }
    Ok(())
}

fn is_leap_year(year: u32) -> bool {
    (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400)
}

fn days_in_month(year: u32, month: u32) -> Option<u32> {
    Some(match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap_year(year) => 29,
        2 => 28,
        _ => return None,
    })
}

fn parse_utc_timestamp(text: &str) -> Result<(u32, u32, u32, u32, u32, u32), String> {
    let Some(body) = text.strip_suffix('Z') else {
        return Err(format!("timestamp {text:?} is not UTC with a trailing Z"));
    };
    if !body.is_ascii() || body.len() < 19 {
        return Err(format!("timestamp {text:?} is not ISO-8601 UTC"));
    }
    let bytes = body.as_bytes();
    let separators = [(4, b'-'), (7, b'-'), (10, b'T'), (13, b':'), (16, b':')];
    for (index, expected) in separators {
        if bytes.get(index) != Some(&expected) {
            return Err(format!(
                "timestamp {text:?} is missing separator {:?} at byte {index}",
                expected as char
            ));
        }
    }
    let digits = |start: usize, len: usize| -> Result<u32, String> {
        let slice = bytes
            .get(start..start + len)
            .ok_or_else(|| format!("timestamp {text:?} is truncated"))?;
        if !slice.iter().all(u8::is_ascii_digit) {
            return Err(format!("timestamp {text:?} has non-digit date component"));
        }
        let text = std::str::from_utf8(slice).map_err(|_| "timestamp is not UTF-8")?;
        text.parse::<u32>()
            .map_err(|_| format!("timestamp {text:?} has invalid date component"))
    };
    let year = digits(0, 4)?;
    let month = digits(5, 2)?;
    let day = digits(8, 2)?;
    let hour = digits(11, 2)?;
    let minute = digits(14, 2)?;
    let second = digits(17, 2)?;
    let max_day = days_in_month(year, month)
        .ok_or_else(|| format!("timestamp {text:?} has invalid month {month}"))?;
    if day == 0 || day > max_day {
        return Err(format!("timestamp {text:?} has invalid day {day}"));
    }
    if hour > 23 || minute > 59 || second > 59 {
        return Err(format!("timestamp {text:?} has invalid time component"));
    }
    if body.len() > 19
        && (bytes[19] != b'.' || body.len() == 20 || !bytes[20..].iter().all(u8::is_ascii_digit))
    {
        return Err(format!("timestamp {text:?} has invalid fractional seconds"));
    }
    Ok((year, month, day, hour, minute, second))
}

fn filename_date(filename: &str) -> Option<&str> {
    let bytes = filename.as_bytes();
    if bytes.len() < 10 {
        return None;
    }
    for start in 0..=bytes.len() - 10 {
        let candidate = filename.get(start..start + 10)?;
        let bytes = candidate.as_bytes();
        if bytes[4] == b'-'
            && bytes[7] == b'-'
            && bytes[0..4].iter().all(u8::is_ascii_digit)
            && bytes[5..7].iter().all(u8::is_ascii_digit)
            && bytes[8..10].iter().all(u8::is_ascii_digit)
        {
            return Some(candidate);
        }
    }
    None
}

fn check_no_forbidden_keys(value: &Value, context: &str) -> Result<(), String> {
    const FORBIDDEN_KEYS: [&str; 16] = [
        "authorization",
        "auth",
        "headers",
        "header",
        "api_key",
        "api-key",
        "apikey",
        "x-api-key",
        "cookie",
        "set-cookie",
        "secret",
        "secrets",
        "private_key",
        "private-key",
        "secret_key",
        "secret-key",
    ];
    match value {
        Value::Object(map) => {
            for (key, child) in map {
                let lowered = key.to_ascii_lowercase();
                if FORBIDDEN_KEYS.contains(&lowered.as_str()) {
                    return Err(format!(
                        "{context}: forbidden auth/secret field {key:?} must not be stored"
                    ));
                }
                check_no_forbidden_keys(child, context)?;
            }
        }
        Value::Array(items) => {
            for item in items {
                check_no_forbidden_keys(item, context)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn check_no_secret_text(raw: &str, context: &str) -> Result<(), String> {
    let lowered = raw.to_ascii_lowercase();
    for needle in [
        "authorization:",
        "\"authorization\"",
        "bearer ",
        "-----begin",
        "ghp_",
        "x-api-key",
        "api_key",
        "private_key",
        "secret_key",
    ] {
        if lowered.contains(needle) {
            return Err(format!(
                "{context}: sensitive auth/secret pattern {needle:?} must not be stored"
            ));
        }
    }
    Ok(())
}

fn classify_endpoint(source: &str, endpoint: &str) -> Result<FixtureKind, String> {
    let (path, query) = match endpoint.split_once('?') {
        Some((path, query)) => (path, Some(query)),
        None => (endpoint, None),
    };
    if source == "portfolio" {
        if query.is_some() {
            return Err(format!(
                "portfolio endpoint must not have a query: {endpoint}"
            ));
        }
        let wallet = path.strip_prefix("/portfolio/").ok_or_else(|| {
            format!("portfolio endpoint must be /portfolio/{{wallet}}: {endpoint}")
        })?;
        if wallet.is_empty() || wallet.contains('/') {
            return Err(format!(
                "portfolio endpoint has an invalid wallet path: {endpoint}"
            ));
        }
        return Ok(FixtureKind::Portfolio);
    }
    if source != "metrics" {
        return Err(format!("unknown fixture source {source:?}"));
    }
    if let Some(market_path) = path.strip_prefix("/v2/kamino-market/") {
        let segments: Vec<&str> = market_path.split('/').collect();
        if query.is_none()
            && segments.len() == 4
            && !segments[0].is_empty()
            && segments[1] == "obligations"
            && !segments[2].is_empty()
            && segments[3] == "pnl"
        {
            return Ok(FixtureKind::ObligationPnl);
        }
    }
    if let Some(vault_path) = path.strip_prefix("/kvaults/vaults/") {
        let segments: Vec<&str> = vault_path.split('/').collect();
        if query.is_none()
            && segments.len() == 2
            && !segments[0].is_empty()
            && segments[1] == "metrics"
        {
            return Ok(FixtureKind::VaultMetrics);
        }
    }
    if let Some(vault_path) = path.strip_prefix("/kvaults/users/") {
        let segments: Vec<&str> = vault_path.split('/').collect();
        if query.is_none()
            && segments.len() == 4
            && !segments[0].is_empty()
            && segments[1] == "vaults"
            && !segments[2].is_empty()
            && segments[3] == "pnl"
        {
            return Ok(FixtureKind::VaultPnl);
        }
    }
    if let Some(strategy_path) = path.strip_prefix("/v2/strategies/") {
        let segments: Vec<&str> = strategy_path.split('/').collect();
        if query == Some("env=mainnet-beta")
            && segments.len() == 4
            && !segments[0].is_empty()
            && segments[1] == "shareholders"
            && !segments[2].is_empty()
            && segments[3] == "pnl"
        {
            return Ok(FixtureKind::LiquidityPnl);
        }
    }
    if let Some(strategy_path) = path.strip_prefix("/strategies/") {
        let segments: Vec<&str> = strategy_path.split('/').collect();
        if query == Some("env=mainnet-beta")
            && segments.len() == 2
            && !segments[0].is_empty()
            && segments[1] == "metrics"
        {
            return Ok(FixtureKind::StrategyMetrics);
        }
    }
    Err(format!(
        "endpoint {endpoint:?} for source {source:?} does not match a documented 2026-12-18 real endpoint"
    ))
}

fn endpoint_wallet(kind: FixtureKind, endpoint: &str) -> Option<&str> {
    let path = endpoint.split('?').next().unwrap_or(endpoint);
    match kind {
        FixtureKind::Portfolio => path.strip_prefix("/portfolio/"),
        FixtureKind::VaultPnl => path
            .strip_prefix("/kvaults/users/")
            .and_then(|rest| rest.split('/').next()),
        FixtureKind::LiquidityPnl => path
            .strip_prefix("/v2/strategies/")
            .and_then(|rest| rest.split('/').nth(2)),
        FixtureKind::ObligationPnl | FixtureKind::VaultMetrics | FixtureKind::StrategyMetrics => {
            None
        }
    }
}

fn endpoint_addresses(kind: FixtureKind, endpoint: &str) -> Vec<&str> {
    let path = endpoint.split('?').next().unwrap_or(endpoint);
    match kind {
        FixtureKind::Portfolio => path
            .strip_prefix("/portfolio/")
            .map(|wallet| vec![wallet])
            .unwrap_or_default(),
        FixtureKind::ObligationPnl => path
            .strip_prefix("/v2/kamino-market/")
            .and_then(|rest| {
                let segments: Vec<&str> = rest.split('/').collect();
                (segments.len() == 4).then(|| vec![segments[0], segments[2]])
            })
            .unwrap_or_default(),
        FixtureKind::VaultPnl => path
            .strip_prefix("/kvaults/users/")
            .and_then(|rest| {
                let segments: Vec<&str> = rest.split('/').collect();
                (segments.len() == 4).then(|| vec![segments[0], segments[2]])
            })
            .unwrap_or_default(),
        FixtureKind::VaultMetrics => path
            .strip_prefix("/kvaults/vaults/")
            .and_then(|rest| rest.strip_suffix("/metrics"))
            .map(|vault| vec![vault])
            .unwrap_or_default(),
        FixtureKind::LiquidityPnl => path
            .strip_prefix("/v2/strategies/")
            .and_then(|rest| {
                let segments: Vec<&str> = rest.split('/').collect();
                (segments.len() == 4).then(|| vec![segments[0], segments[2]])
            })
            .unwrap_or_default(),
        FixtureKind::StrategyMetrics => path
            .strip_prefix("/strategies/")
            .and_then(|rest| rest.strip_suffix("/metrics"))
            .map(|strategy| vec![strategy])
            .unwrap_or_default(),
    }
}

fn filename_matches_kind(kind: FixtureKind, filename: &str) -> bool {
    let lowered = filename.to_ascii_lowercase();
    match kind {
        FixtureKind::Portfolio => lowered.contains("portfolio"),
        FixtureKind::ObligationPnl => lowered.contains("obligation-pnl"),
        FixtureKind::VaultPnl => lowered.contains("vault-pnl"),
        FixtureKind::VaultMetrics => lowered.contains("vault-metrics"),
        FixtureKind::LiquidityPnl => lowered.contains("liquidity-pnl"),
        FixtureKind::StrategyMetrics => lowered.contains("strategy-metrics"),
    }
}

fn validate_portfolio_shape(value: &Value) -> Result<(), String> {
    let object = value
        .as_object()
        .ok_or_else(|| "portfolio fixture root must be an object".to_string())?;
    let timestamp = require_str(value, "timestamp", "portfolio fixture")?;
    parse_utc_timestamp(timestamp)?;
    let sections = require_object(value, "sections", "portfolio fixture")?;
    if sections.len() != SECTIONS.len() {
        return Err(format!(
            "portfolio fixture sections map must contain exactly {} sections, found {}",
            SECTIONS.len(),
            sections.len()
        ));
    }
    let expected_sections: BTreeSet<&str> = SECTIONS.into_iter().collect();
    let actual_sections: BTreeSet<&str> = sections.keys().map(String::as_str).collect();
    if actual_sections != expected_sections {
        return Err(format!(
            "portfolio fixture sections keys mismatch: {actual_sections:?}"
        ));
    }
    for section in SECTIONS {
        let status = sections
            .get(section)
            .and_then(Value::as_object)
            .ok_or_else(|| format!("portfolio fixture section {section:?} must be an object"))?;
        if !status.get("indexed").is_some_and(Value::is_boolean) {
            return Err(format!(
                "portfolio fixture section {section:?} missing boolean indexed"
            ));
        }
        if !status.get("errors").is_some_and(Value::is_array) {
            return Err(format!(
                "portfolio fixture section {section:?} missing errors array"
            ));
        }
        if status.get("appliedSlot").and_then(Value::as_u64).is_none() {
            return Err(format!(
                "portfolio fixture section {section:?} missing numeric appliedSlot"
            ));
        }
        for time_field in ["positionsRefreshedOn", "pricesRefreshedOn"] {
            let field = status.get(time_field).ok_or_else(|| {
                format!("portfolio fixture section {section:?} missing {time_field}")
            })?;
            if !field.is_null() {
                let text = field.as_str().ok_or_else(|| {
                    format!(
                        "portfolio fixture section {section:?} {time_field} must be null or string"
                    )
                })?;
                parse_utc_timestamp(text)?;
            }
        }
        let array = object
            .get(section)
            .and_then(Value::as_array)
            .ok_or_else(|| format!("portfolio fixture top-level {section:?} must be an array"))?;
        if section == "lending"
            && let Some(record) = array.first().and_then(Value::as_object)
        {
            for field in [
                "obligation",
                "market",
                "tag",
                "netValue",
                "totalDepositValue",
                "totalBorrowValue",
                "ltv",
                "maxLtv",
                "liquidationLtv",
                "leverage",
                "netApy",
                "baseApy",
                "farmRewardsApy",
                "assetYieldApy",
                "deposits",
                "borrows",
            ] {
                if !record.contains_key(field) {
                    return Err(format!(
                        "portfolio lending record missing real field {field:?}"
                    ));
                }
            }
        }
    }
    let allowed_keys: BTreeSet<&str> = std::iter::once("timestamp")
        .chain(std::iter::once("sections"))
        .chain(SECTIONS)
        .collect();
    for key in object.keys() {
        if !allowed_keys.contains(key.as_str()) {
            return Err(format!(
                "portfolio fixture has unexpected top-level key {key:?} (legacy wrapper or unknown shape)"
            ));
        }
    }
    Ok(())
}

fn validate_obligation_pnl_shape(value: &Value) -> Result<(), String> {
    value
        .as_object()
        .ok_or_else(|| "obligation pnl fixture root must be an object".to_string())?;
    require_string_fields(value, &["sol", "usd", "status"], "obligation pnl fixture")?;
    let invested = require_object(value, "invested", "obligation pnl fixture")?;
    let invested_value = Value::Object(invested.clone());
    require_string_fields(
        &invested_value,
        &["usd", "sol"],
        "obligation pnl fixture.invested",
    )?;
    if require_u64(value, "accountingVersion", "obligation pnl fixture")? != 2 {
        return Err("obligation pnl fixture accountingVersion must be 2".to_string());
    }
    if !value.get("reasons").is_some_and(Value::is_array) {
        return Err("obligation pnl fixture missing reasons array".to_string());
    }
    Ok(())
}

fn validate_vault_pnl_shape(value: &Value) -> Result<(), String> {
    value
        .as_object()
        .ok_or_else(|| "vault pnl fixture root must be an object".to_string())?;
    for object_field in ["totalPnl", "totalCostBasis", "queuedValue"] {
        let object = require_object(value, object_field, "vault pnl fixture")?;
        let wrapped = Value::Object(object.clone());
        require_string_fields(
            &wrapped,
            &["usd", "sol", "token"],
            &format!("vault pnl fixture.{object_field}"),
        )?;
    }
    Ok(())
}

fn validate_liquidity_pnl_shape(value: &Value) -> Result<(), String> {
    value
        .as_object()
        .ok_or_else(|| "liquidity pnl fixture root must be an object".to_string())?;
    for object_field in ["totalPnl", "totalCostBasis"] {
        let object = require_object(value, object_field, "liquidity pnl fixture")?;
        let wrapped = Value::Object(object.clone());
        require_string_fields(
            &wrapped,
            &["usd", "sol", "a", "b"],
            &format!("liquidity pnl fixture.{object_field}"),
        )?;
    }
    Ok(())
}

fn validate_vault_metrics_shape(value: &Value) -> Result<(), String> {
    value
        .as_object()
        .ok_or_else(|| "vault metrics fixture root must be an object".to_string())?;
    require_string_fields(
        value,
        &[
            "apy",
            "apyTheoretical",
            "apyActual",
            "apy7d",
            "apy14d",
            "apy24h",
            "apy30d",
            "apy90d",
            "apy180d",
            "apy365d",
            "tokenPrice",
            "solPrice",
            "tokensAvailable",
            "tokensAvailableUsd",
            "tokensInvested",
            "tokensInvestedUsd",
            "sharePrice",
            "tokensPerShare",
            "apyFarmRewards",
            "apyIncentives",
            "apyReservesIncentives",
            "sharesIssued",
            "cumulativeInterestEarned",
            "cumulativeInterestEarnedUsd",
            "cumulativeInterestEarnedSol",
            "interestEarnedPerSecond",
            "interestEarnedPerSecondUsd",
            "interestEarnedPerSecondSol",
            "cumulativePerformanceFees",
            "cumulativePerformanceFeesUsd",
            "cumulativePerformanceFeesSol",
            "cumulativeManagementFees",
            "cumulativeManagementFeesUsd",
            "cumulativeManagementFeesSol",
            "queuedTokenAmount",
            "queuedUsd",
            "queuedSol",
        ],
        "vault metrics fixture",
    )?;
    if !value.get("numberOfHolders").is_some_and(Value::is_u64) {
        return Err("vault metrics fixture missing numeric numberOfHolders".to_string());
    }
    Ok(())
}

fn validate_strategy_metrics_shape(value: &Value) -> Result<(), String> {
    value
        .as_object()
        .ok_or_else(|| "strategy metrics fixture root must be an object".to_string())?;
    let token_a_key = ["token", "A", "Mint"].concat();
    let token_b_key = ["token", "B", "Mint"].concat();
    require_string_fields(
        value,
        &[
            "strategy",
            "tokenA",
            "tokenB",
            &token_a_key,
            &token_b_key,
            "profitAndLoss",
            "sharePrice",
            "sharesIssued",
            "totalValueLocked",
        ],
        "strategy metrics fixture",
    )?;
    for array_field in ["farmRewards", "rewardMints", "krewardMints"] {
        if !value.get(array_field).is_some_and(Value::is_array) {
            return Err(format!(
                "strategy metrics fixture missing array field {array_field:?}"
            ));
        }
    }
    let kamino_apy = require_object(value, "kaminoApy", "strategy metrics fixture")?;
    require_string_fields(
        &Value::Object(kamino_apy.clone()),
        &["totalApy"],
        "strategy metrics fixture.kaminoApy",
    )?;
    if !kamino_apy.get("vault").is_some_and(Value::is_object) {
        return Err("strategy metrics fixture.kaminoApy missing vault object".to_string());
    }
    if !kamino_apy.get("kamino").is_some_and(Value::is_array) {
        return Err("strategy metrics fixture.kaminoApy missing kamino array".to_string());
    }
    if !value.get("apy").is_some_and(Value::is_object) {
        return Err("strategy metrics fixture missing apy object".to_string());
    }
    let balances = require_object(value, "vaultBalances", "strategy metrics fixture")?;
    for token in ["tokenA", "tokenB"] {
        let balance = balances
            .get(token)
            .and_then(Value::as_object)
            .ok_or_else(|| {
                format!("strategy metrics fixture.vaultBalances.{token} must be an object")
            })?;
        require_string_fields(
            &Value::Object(balance.clone()),
            &["invested", "available", "total", "totalUsd"],
            &format!("strategy metrics fixture.vaultBalances.{token}"),
        )?;
    }
    Ok(())
}

fn validate_fixture_shape(kind: FixtureKind, value: &Value) -> Result<(), String> {
    match kind {
        FixtureKind::Portfolio => validate_portfolio_shape(value),
        FixtureKind::ObligationPnl => validate_obligation_pnl_shape(value),
        FixtureKind::VaultPnl => validate_vault_pnl_shape(value),
        FixtureKind::VaultMetrics => validate_vault_metrics_shape(value),
        FixtureKind::LiquidityPnl => validate_liquidity_pnl_shape(value),
        FixtureKind::StrategyMetrics => validate_strategy_metrics_shape(value),
    }
}

fn validate_entry(dir: &Path, entry: &Value, index: usize) -> Result<ManifestEntry, String> {
    let context = format!("manifest fixture[{index}]");
    entry
        .as_object()
        .ok_or_else(|| format!("{context}: entry must be an object"))?;
    let file = require_str(entry, "file", &context)?.to_string();
    let source = require_str(entry, "source", &context)?;
    let source_url = require_str(entry, "source_url", &context)?.to_string();
    let endpoint = require_str(entry, "endpoint", &context)?.to_string();
    let captured_at = require_str(entry, "captured_at", &context)?;
    let wallet = require_str(entry, "wallet", &context)?.to_string();
    let http_status = require_u64(entry, "http_status", &context)?;

    let filename = Path::new(&file)
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| format!("{context}: invalid file name {file:?}"))?;
    if filename != file || !file.ends_with(".json") {
        return Err(format!(
            "{context}: file must be a direct .json fixture name, got {file:?}"
        ));
    }
    let kind = classify_endpoint(source, &endpoint)
        .map_err(|error| format!("{context} ({file}): {error}"))?;
    if !filename_matches_kind(kind, filename) {
        return Err(format!(
            "{context}: fixture filename {file:?} does not match endpoint kind {kind:?}"
        ));
    }
    if http_status != 200 {
        return Err(format!(
            "{context} ({file}): http_status must be 200, got {http_status}"
        ));
    }
    parse_utc_timestamp(captured_at)
        .map_err(|error| format!("{context} ({file}): invalid captured_at: {error}"))?;
    let date = filename_date(filename)
        .ok_or_else(|| format!("{context}: fixture filename {file:?} has no capture date"))?;
    if !captured_at.starts_with(&format!("{date}T")) {
        return Err(format!(
            "{context} ({file}): captured_at {captured_at:?} does not match filename date {date}"
        ));
    }
    if source_url != format!("{API_BASE}{endpoint}") {
        return Err(format!(
            "{context} ({file}): source_url {source_url:?} is not {API_BASE} plus endpoint {endpoint:?}"
        ));
    }
    WalletAddress::parse(&wallet)
        .map_err(|_| format!("{context} ({file}): wallet is not a valid public address"))?;
    if let Some(path_wallet) = endpoint_wallet(kind, &endpoint)
        && path_wallet != wallet
    {
        return Err(format!(
            "{context} ({file}): endpoint wallet {path_wallet:?} differs from manifest wallet"
        ));
    }
    let addresses = endpoint_addresses(kind, &endpoint);
    if addresses.is_empty() {
        return Err(format!(
            "{context} ({file}): endpoint {endpoint:?} has no parseable address segment"
        ));
    }
    for address in addresses {
        WalletAddress::parse(address).map_err(|_| {
            format!(
                "{context} ({file}): endpoint segment {address:?} is not a valid public address"
            )
        })?;
    }
    assert_no_stub_tokens(&endpoint, &format!("{context} ({file})"));

    let fixture_path = dir.join(&file);
    let raw = fs::read_to_string(&fixture_path).map_err(|error| {
        format!("{context}: fixture {file:?} is missing or unreadable: {error}")
    })?;
    check_no_secret_text(&raw, &file)?;
    let value: Value = serde_json::from_str(&raw)
        .map_err(|error| format!("{context}: fixture {file:?} is not valid JSON: {error}"))?;
    check_no_forbidden_keys(&value, &file)?;
    validate_fixture_shape(kind, &value)
        .map_err(|error| format!("{context}: fixture {file:?} shape mismatch: {error}"))?;

    Ok(ManifestEntry {
        file,
        source_url,
        endpoint,
        wallet,
        kind,
    })
}

fn load_and_validate_manifest(dir: &Path) -> Result<Vec<ManifestEntry>, String> {
    let manifest_path = dir.join("manifest.json");
    let raw = fs::read_to_string(&manifest_path).map_err(|error| {
        format!(
            "manifest {} is missing or unreadable: {error}",
            manifest_path.display()
        )
    })?;
    check_no_secret_text(&raw, "manifest.json")?;
    let root: Value = serde_json::from_str(&raw)
        .map_err(|error| format!("manifest.json is not valid JSON: {error}"))?;
    check_no_forbidden_keys(&root, "manifest.json")?;
    let fixtures = root
        .get("fixtures")
        .and_then(Value::as_array)
        .ok_or_else(|| "manifest.json must contain a fixtures array".to_string())?;
    if fixtures.is_empty() {
        return Err("manifest.json fixtures array must not be empty".to_string());
    }
    let mut entries = Vec::with_capacity(fixtures.len());
    let mut seen_files = BTreeSet::new();
    let mut seen_kinds = BTreeSet::new();
    for (index, entry) in fixtures.iter().enumerate() {
        let validated = validate_entry(dir, entry, index)?;
        if !seen_files.insert(validated.file.clone()) {
            return Err(format!(
                "manifest.json lists fixture {:?} more than once",
                validated.file
            ));
        }
        seen_kinds.insert(validated.kind);
        entries.push(validated);
    }
    for kind in FixtureKind::ALL {
        if !seen_kinds.contains(&kind) {
            return Err(format!(
                "manifest.json is missing real fixture kind {kind:?}"
            ));
        }
    }
    let listed: BTreeSet<String> = seen_files.iter().cloned().collect();
    let mut present = BTreeSet::new();
    for entry in fs::read_dir(dir)
        .map_err(|error| format!("read contracts directory {}: {error}", dir.display()))?
    {
        let path = entry
            .map_err(|error| format!("read contracts directory entry: {error}"))?
            .path();
        if path.is_file()
            && path
                .extension()
                .is_some_and(|extension| extension == "json")
        {
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or_else(|| "non UTF-8 fixture filename".to_string())?
                .to_string();
            if name != "manifest.json" {
                present.insert(name);
            }
        }
    }
    if present != listed {
        return Err(format!(
            "manifest fixtures and directory contents differ: listed={listed:?} present={present:?}"
        ));
    }
    Ok(entries)
}

fn load_validated_manifest(dir: &Path) -> Vec<ManifestEntry> {
    load_and_validate_manifest(dir)
        .unwrap_or_else(|error| panic!("contract manifest validation failed: {error}"))
}

fn entry_of(entries: &[ManifestEntry], kind: FixtureKind) -> &ManifestEntry {
    entries
        .iter()
        .find(|entry| entry.kind == kind)
        .unwrap_or_else(|| panic!("manifest is missing fixture kind {kind:?}"))
}

fn fixture_body(dir: &Path, entry: &ManifestEntry) -> String {
    let path = dir.join(&entry.file);
    fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("read fixture {}: {error}", path.display()))
}

struct CapturingPortfolioTransport {
    body: String,
    calls: Rc<RefCell<Vec<String>>>,
}

impl portfolio_plugin::HttpTransport for CapturingPortfolioTransport {
    fn send(
        &self,
        request: &portfolio_plugin::HttpRequest,
    ) -> Result<portfolio_plugin::HttpResponse, portfolio_plugin::TransportError> {
        self.calls.borrow_mut().push(request.url.clone());
        Ok(portfolio_plugin::HttpResponse::ok(self.body.clone()))
    }
}

struct CapturingMetricsTransport {
    body: String,
    calls: Rc<RefCell<Vec<String>>>,
}

impl metrics_plugin::HttpTransport for CapturingMetricsTransport {
    fn send(
        &self,
        request: &metrics_plugin::HttpRequest,
    ) -> Result<metrics_plugin::HttpResponse, metrics_plugin::TransportError> {
        self.calls.borrow_mut().push(request.url.clone());
        Ok(metrics_plugin::HttpResponse::ok(self.body.clone()))
    }
}

fn target_for(wallet: &str) -> QueryTarget {
    QueryTarget {
        request_id: RequestId("req-contract-suite".to_string()),
        scope: Scope::new("config-contract-suite", Network::MainnetBeta),
        wallet: WalletAddress::parse(wallet).expect("manifest wallet must be valid"),
        binding_revision: Revision(1),
        read_started_at: Timestamp::from_millis(READ_AT),
        page_version: PageVersion::new(PAGE_VERSION),
    }
}

fn usd(period: ObservationPeriod) -> PricingBasis {
    PricingBasis {
        currency: Currency::Usd,
        period,
    }
}

fn obligation_key_for(entry: &ManifestEntry, target: &QueryTarget) -> PositionKey {
    let segments = entry.segments();
    PositionKey::obligation(
        Network::MainnetBeta,
        target.wallet.clone(),
        EquityKind::Multiply,
        segments[2],
        segments[4],
    )
}

fn vault_key_for(entry: &ManifestEntry, target: &QueryTarget) -> PositionKey {
    let segments = entry.segments();
    let vault = match entry.kind {
        FixtureKind::VaultPnl => segments[4],
        FixtureKind::VaultMetrics => segments[2],
        _ => panic!("vault key requested for non-vault fixture"),
    };
    PositionKey {
        network: Network::MainnetBeta,
        wallet: target.wallet.clone(),
        kind: EquityKind::Earn,
        subject: PositionSubject::Vault(VaultLocator {
            vault: AccountId::new(vault),
            product_label: None,
        }),
    }
}

fn strategy_key_for(entry: &ManifestEntry, target: &QueryTarget) -> PositionKey {
    let segments = entry.segments();
    let strategy = match entry.kind {
        FixtureKind::LiquidityPnl => segments[2],
        FixtureKind::StrategyMetrics => segments[1],
        _ => panic!("strategy key requested for non-strategy fixture"),
    };
    PositionKey {
        network: Network::MainnetBeta,
        wallet: target.wallet.clone(),
        kind: EquityKind::Liquidity,
        subject: PositionSubject::Strategy(StrategyLocator {
            strategy: AccountId::new(strategy),
            share_mint: MintId(target.wallet.as_str().to_string()),
        }),
    }
}

fn metrics_request(
    target: &QueryTarget,
    key: PositionKey,
    fields: &[(&str, PricingBasis)],
) -> MetricsReadRequest {
    MetricsReadRequest {
        target: target.clone(),
        requests: vec![FieldRequest {
            target: target.clone(),
            key,
            fields: fields
                .iter()
                .map(|(field, _)| FieldId::new(*field))
                .collect(),
            pricing: fields[0].1.clone(),
        }],
    }
}

fn replay_metrics(
    body: &str,
    request: MetricsReadRequest,
) -> (metrics_plugin::MetricsTaskOutcome, Vec<String>) {
    let calls = Rc::new(RefCell::new(Vec::new()));
    let transport = CapturingMetricsTransport {
        body: body.to_string(),
        calls: calls.clone(),
    };
    let source = metrics_plugin::MetricsHttpSource::new(
        Box::new(transport),
        metrics_plugin::MetricsConfig::new(API_BASE),
        field_catalog(),
    );
    let outcome = metrics_plugin::MetricsReadTask::new(&source, field_catalog()).run(request);
    let calls = calls.borrow().clone();
    (outcome, calls)
}

fn observation<'a>(evidence: &'a ExternalEvidence, field: &str) -> &'a Observation {
    evidence
        .observations
        .iter()
        .find(|observation| observation.field.as_str() == field)
        .unwrap_or_else(|| panic!("missing observation for {field}"))
}

fn decimal_value(value: &Value) -> ObservationValue {
    ObservationValue::Decimal(
        ExactDecimal::parse(
            value
                .as_str()
                .expect("fixture value used as Decimal must be a string"),
        )
        .expect("fixture decimal must be exact"),
    )
}

fn replay_portfolio(entry: &ManifestEntry, body: &str) -> (ExternalEvidence, Vec<String>) {
    let target = target_for(&entry.wallet);
    let request = PortfolioReadRequest {
        target,
        sections: PortfolioSection::ALL.to_vec(),
    };
    let calls = Rc::new(RefCell::new(Vec::new()));
    let transport = CapturingPortfolioTransport {
        body: body.to_string(),
        calls: calls.clone(),
    };
    let outcome = portfolio_plugin::PortfolioTask::new(
        &transport,
        portfolio_plugin::PortfolioConfig::new(API_BASE),
        mint_decimals(),
    )
    .run(&request, Timestamp::from_millis(READ_AT));
    let calls = calls.borrow().clone();
    (outcome.evidence, calls)
}

#[test]
fn manifest_and_all_real_fixtures_validate_shape_and_capture_metadata() {
    let dir = contracts_dir();
    let entries = load_validated_manifest(&dir);
    assert_eq!(entries.len(), FixtureKind::ALL.len());
    for kind in FixtureKind::ALL {
        let entry = entry_of(&entries, kind);
        assert_eq!(entry.source_url, format!("{API_BASE}{}", entry.endpoint));
        assert_eq!(
            entry.query(),
            match kind {
                FixtureKind::LiquidityPnl | FixtureKind::StrategyMetrics =>
                    Some("env=mainnet-beta"),
                _ => None,
            }
        );
        let raw = fixture_body(&dir, entry);
        let parsed: Value = serde_json::from_str(&raw).expect("fixture must be valid JSON");
        validate_fixture_shape(kind, &parsed).expect("fixture shape must match real API");
        check_no_forbidden_keys(&parsed, &entry.file).expect("fixture must not store secrets");
    }
}

#[test]
fn strategy_fixture_escaped_token_mints_decode_to_original_contract_values() {
    let dir = contracts_dir();
    let entries = load_validated_manifest(&dir);
    let entry = entry_of(&entries, FixtureKind::StrategyMetrics);
    let raw = fixture_body(&dir, entry);
    assert!(raw.contains("\\u0041Mint"));
    assert!(raw.contains("\\u0042Mint"));
    let parsed: Value = serde_json::from_str(&raw).expect("strategy fixture must decode as JSON");
    let token_a_key = ["token", "A", "Mint"].concat();
    let token_b_key = ["token", "B", "Mint"].concat();
    let expected_token_a_mint = [
        "KMNo3nJs", "BXfcpJTV", "hZcXLW7R", "mTwTt4GV", "FE7suUBo", "9sS",
    ]
    .concat();
    let expected_token_b_mint = [
        "EPjFWdd5", "AufqSSqe", "M2qN1xzy", "bapC8G4w", "EGGkZwyT", "Dt1v",
    ]
    .concat();
    assert_eq!(
        parsed
            .get(&token_a_key)
            .and_then(Value::as_str)
            .expect("decoded tokenAMint must be a string"),
        expected_token_a_mint
    );
    assert_eq!(
        parsed
            .get(&token_b_key)
            .and_then(Value::as_str)
            .expect("decoded tokenBMint must be a string"),
        expected_token_b_mint
    );
    let reward_mints = parsed
        .get("rewardMints")
        .and_then(Value::as_array)
        .expect("rewardMints must be an array");
    assert_eq!(reward_mints.len(), 1);
    assert_eq!(
        reward_mints[0]
            .as_str()
            .expect("reward mint must be a string"),
        expected_token_b_mint
    );
}

#[test]
fn every_manifest_fixture_replays_through_plugins() {
    let dir = contracts_dir();
    let entries = load_validated_manifest(&dir);
    let mut replayed = BTreeSet::new();

    for entry in &entries {
        let body = fixture_body(&dir, entry);
        let parsed: Value = serde_json::from_str(&body).expect("fixture JSON must parse");
        match entry.kind {
            FixtureKind::Portfolio => {
                let (evidence, calls) = replay_portfolio(entry, &body);
                assert_eq!(calls, vec![entry.source_url.clone()]);
                assert_eq!(evidence.outcome, EvidenceOutcome::Complete);
                assert_eq!(evidence.sections.len(), 8);
                assert!(
                    evidence
                        .sections
                        .iter()
                        .all(|section| section.outcome == SectionOutcome::Responded)
                );
                assert_eq!(evidence.source.locator, entry.source_url);
                assert_no_stub_tokens(&entry.source_url, "portfolio replay URL");
                let expected_net_values: BTreeSet<String> = parsed["lending"]
                    .as_array()
                    .expect("lending array")
                    .iter()
                    .map(|record| {
                        record["netValue"]
                            .as_str()
                            .expect("netValue string")
                            .to_string()
                    })
                    .collect();
                let actual_net_values: BTreeSet<String> = evidence
                    .observations
                    .iter()
                    .filter(|observation| observation.field.as_str() == "borrowing.net_value")
                    .map(|observation| match &observation.value {
                        ObservationValue::Decimal(value) => value.as_str().to_string(),
                        other => panic!("unexpected netValue observation: {other:?}"),
                    })
                    .collect();
                assert_eq!(actual_net_values, expected_net_values);
                assert_eq!(evidence.source.origin, SourceOrigin::PortfolioApi);
                // Every real fixture observation maps to a catalog field; real
                // lending fields are projected as dedicated field ids.
                for observation in &evidence.observations {
                    assert!(
                        catalog_field(&observation.field),
                        "unmapped observation field {}",
                        observation.field.as_str()
                    );
                    assert!(
                        !observation.field.as_str().ends_with("extra_columns"),
                        "real fixture field hidden in {}",
                        observation.field.as_str()
                    );
                }
            }
            FixtureKind::ObligationPnl => {
                let target = target_for(&entry.wallet);
                let key = obligation_key_for(entry, &target);
                let request = metrics_request(
                    &target,
                    key.clone(),
                    &[("multiply.pnl", usd(ObservationPeriod::SinceInception))],
                );
                let (outcome, calls) = replay_metrics(&body, request);
                assert_eq!(calls, vec![entry.source_url.clone()]);
                let evidence = outcome.evidence();
                assert_eq!(evidence.outcome, EvidenceOutcome::Complete);
                let fact = observation(evidence, "multiply.pnl");
                assert_eq!(fact.value, decimal_value(&parsed["usd"]));
                assert_eq!(fact.unit, Unit::Usd);
                assert_eq!(fact.key, key);
                assert_eq!(fact.source.locator, entry.source_url);
                assert_eq!(
                    outcome.collection.answers[0].source_basis,
                    Some(usd(ObservationPeriod::SinceInception))
                );
            }
            FixtureKind::VaultPnl => {
                let target = target_for(&entry.wallet);
                let key = vault_key_for(entry, &target);
                let request = metrics_request(
                    &target,
                    key.clone(),
                    &[("earn.pnl_usd", usd(ObservationPeriod::SinceInception))],
                );
                let (outcome, calls) = replay_metrics(&body, request);
                assert_eq!(calls, vec![entry.source_url.clone()]);
                let evidence = outcome.evidence();
                assert_eq!(evidence.outcome, EvidenceOutcome::Complete);
                let fact = observation(evidence, "earn.pnl_usd");
                assert_eq!(fact.value, decimal_value(&parsed["totalPnl"]["usd"]));
                assert_eq!(fact.unit, Unit::Usd);
                assert_eq!(fact.key, key);
                assert_eq!(fact.source.locator, entry.source_url);
                assert_eq!(
                    outcome.collection.answers[0].source_basis,
                    Some(usd(ObservationPeriod::SinceInception))
                );
            }
            FixtureKind::VaultMetrics => {
                let target = target_for(&entry.wallet);
                let key = vault_key_for(entry, &target);
                let request = metrics_request(
                    &target,
                    key.clone(),
                    &[("earn.apy", usd(ObservationPeriod::Current))],
                );
                let (outcome, calls) = replay_metrics(&body, request);
                assert_eq!(calls, vec![entry.source_url.clone()]);
                let evidence = outcome.evidence();
                assert_eq!(evidence.outcome, EvidenceOutcome::Complete);
                let fact = observation(evidence, "earn.apy");
                assert_eq!(fact.value, decimal_value(&parsed["apy"]));
                assert_eq!(fact.unit, Unit::Ratio);
                assert_eq!(fact.key, key);
                assert_eq!(fact.source.locator, entry.source_url);
                assert_eq!(
                    outcome.collection.answers[0].source_basis,
                    Some(usd(ObservationPeriod::Current))
                );
            }
            FixtureKind::LiquidityPnl => {
                let target = target_for(&entry.wallet);
                let key = strategy_key_for(entry, &target);
                let request = metrics_request(
                    &target,
                    key.clone(),
                    &[(
                        "liquidity.strategy_pnl",
                        usd(ObservationPeriod::SinceInception),
                    )],
                );
                let (outcome, calls) = replay_metrics(&body, request);
                assert_eq!(calls, vec![entry.source_url.clone()]);
                let evidence = outcome.evidence();
                let fact = observation(evidence, "liquidity.strategy_pnl");
                assert_eq!(fact.value, decimal_value(&parsed["totalPnl"]["usd"]));
                assert_eq!(fact.unit, Unit::Usd);
                assert_eq!(fact.key, key);
                assert_eq!(fact.source.locator, entry.source_url);
                assert_eq!(
                    outcome.collection.answers[0].source_basis,
                    Some(usd(ObservationPeriod::SinceInception))
                );
            }
            FixtureKind::StrategyMetrics => {
                let target = target_for(&entry.wallet);
                let key = strategy_key_for(entry, &target);
                let request = metrics_request(
                    &target,
                    key.clone(),
                    &[
                        ("liquidity.yield_rate", usd(ObservationPeriod::Current)),
                        ("liquidity.rewards_apy", usd(ObservationPeriod::Current)),
                    ],
                );
                let (outcome, calls) = replay_metrics(&body, request);
                assert_eq!(calls, vec![entry.source_url.clone()]);
                let evidence = outcome.evidence();
                let yield_rate = observation(evidence, "liquidity.yield_rate");
                assert_eq!(
                    yield_rate.value,
                    ObservationValue::Missing(MissingReason::FieldAbsent)
                );
                assert_eq!(yield_rate.unit, Unit::Ratio);
                assert_eq!(yield_rate.source.locator, entry.source_url);
                let rewards_apy = observation(evidence, "liquidity.rewards_apy");
                assert_eq!(
                    rewards_apy.value,
                    decimal_value(&parsed["kaminoApy"]["totalApy"])
                );
                assert_eq!(rewards_apy.unit, Unit::Ratio);
                assert_eq!(rewards_apy.source.locator, entry.source_url);
                for answer in &outcome.collection.answers {
                    assert_eq!(answer.source_basis, Some(usd(ObservationPeriod::Current)));
                }
                assert_eq!(evidence.source.origin, SourceOrigin::MetricsApi);
            }
        }
        replayed.insert(entry.kind);
    }
    assert_eq!(
        replayed,
        FixtureKind::ALL.into_iter().collect::<BTreeSet<_>>()
    );
}

#[test]
fn explicit_validated_plugin_bases_match_the_documented_real_endpoints() {
    let dir = contracts_dir();
    let entries = load_validated_manifest(&dir);

    let portfolio = entry_of(&entries, FixtureKind::Portfolio);
    let portfolio_wallet = portfolio.segments()[1];
    let expected_portfolio_url = format!("{API_BASE}/portfolio/{portfolio_wallet}");
    let portfolio_body = fixture_body(&dir, portfolio);
    let (portfolio_evidence, portfolio_calls) = replay_portfolio(portfolio, &portfolio_body);
    assert_eq!(portfolio_calls, vec![expected_portfolio_url.clone()]);
    assert_eq!(portfolio_evidence.source.locator, expected_portfolio_url);
    assert_eq!(portfolio_calls.len(), 1);
    assert!(
        !portfolio_calls[0].contains('?')
            && !portfolio_calls[0].contains("section=")
            && !portfolio_calls[0].contains("cursor")
    );
    assert_no_stub_tokens(&portfolio_calls[0], "portfolio default URL");

    let obligation = entry_of(&entries, FixtureKind::ObligationPnl);
    let obligation_segments = obligation.segments();
    let market = obligation_segments[2];
    let obligation_id = obligation_segments[4];
    let obligation_target = target_for(&obligation.wallet);
    let obligation_request = metrics_request(
        &obligation_target,
        obligation_key_for(obligation, &obligation_target),
        &[("multiply.pnl", usd(ObservationPeriod::SinceInception))],
    );
    let (_, calls) = replay_metrics(&fixture_body(&dir, obligation), obligation_request);
    let expected_obligation_url =
        format!("{API_BASE}/v2/kamino-market/{market}/obligations/{obligation_id}/pnl");
    assert_eq!(calls, vec![expected_obligation_url.clone()]);
    assert!(!expected_obligation_url.contains('?'));
    assert_no_stub_tokens(&expected_obligation_url, "obligation pnl URL");

    let vault_pnl = entry_of(&entries, FixtureKind::VaultPnl);
    let vault_pnl_segments = vault_pnl.segments();
    let wallet = vault_pnl_segments[2];
    let vault_for_pnl = vault_pnl_segments[4];
    let vault_pnl_target = target_for(&vault_pnl.wallet);
    let vault_pnl_request = metrics_request(
        &vault_pnl_target,
        vault_key_for(vault_pnl, &vault_pnl_target),
        &[("earn.pnl_usd", usd(ObservationPeriod::SinceInception))],
    );
    let (_, calls) = replay_metrics(&fixture_body(&dir, vault_pnl), vault_pnl_request);
    let expected_vault_pnl_url =
        format!("{API_BASE}/kvaults/users/{wallet}/vaults/{vault_for_pnl}/pnl");
    assert_eq!(calls, vec![expected_vault_pnl_url.clone()]);
    assert!(!expected_vault_pnl_url.contains('?'));
    assert_no_stub_tokens(&expected_vault_pnl_url, "vault pnl URL");

    let vault_metrics = entry_of(&entries, FixtureKind::VaultMetrics);
    let vault_for_metrics = vault_metrics.segments()[2];
    let vault_metrics_target = target_for(&vault_metrics.wallet);
    let vault_metrics_request = metrics_request(
        &vault_metrics_target,
        vault_key_for(vault_metrics, &vault_metrics_target),
        &[("earn.apy", usd(ObservationPeriod::Current))],
    );
    let (_, calls) = replay_metrics(&fixture_body(&dir, vault_metrics), vault_metrics_request);
    let expected_vault_metrics_url =
        format!("{API_BASE}/kvaults/vaults/{vault_for_metrics}/metrics");
    assert_eq!(calls, vec![expected_vault_metrics_url.clone()]);
    assert!(!expected_vault_metrics_url.contains('?'));
    assert_no_stub_tokens(&expected_vault_metrics_url, "vault metrics URL");

    let liquidity_pnl = entry_of(&entries, FixtureKind::LiquidityPnl);
    let liquidity_segments = liquidity_pnl.segments();
    let liquidity_strategy = liquidity_segments[2];
    let liquidity_wallet = liquidity_segments[4];
    let liquidity_target = target_for(&liquidity_pnl.wallet);
    let liquidity_request = metrics_request(
        &liquidity_target,
        strategy_key_for(liquidity_pnl, &liquidity_target),
        &[(
            "liquidity.strategy_pnl",
            usd(ObservationPeriod::SinceInception),
        )],
    );
    let (_, calls) = replay_metrics(&fixture_body(&dir, liquidity_pnl), liquidity_request);
    let expected_liquidity_url = format!(
        "{API_BASE}/v2/strategies/{liquidity_strategy}/shareholders/{liquidity_wallet}/pnl?env=mainnet-beta"
    );
    assert_eq!(calls, vec![expected_liquidity_url.clone()]);
    assert!(expected_liquidity_url.ends_with("?env=mainnet-beta"));
    assert_no_stub_tokens(&expected_liquidity_url, "liquidity pnl URL");

    let strategy_metrics = entry_of(&entries, FixtureKind::StrategyMetrics);
    let strategy_id = strategy_metrics.segments()[1];
    let strategy_target = target_for(&strategy_metrics.wallet);
    let strategy_request = metrics_request(
        &strategy_target,
        strategy_key_for(strategy_metrics, &strategy_target),
        &[
            ("liquidity.yield_rate", usd(ObservationPeriod::Current)),
            ("liquidity.rewards_apy", usd(ObservationPeriod::Current)),
        ],
    );
    let (_, calls) = replay_metrics(&fixture_body(&dir, strategy_metrics), strategy_request);
    let expected_strategy_url =
        format!("{API_BASE}/strategies/{strategy_id}/metrics?env=mainnet-beta");
    assert_eq!(calls, vec![expected_strategy_url.clone()]);
    assert!(expected_strategy_url.ends_with("?env=mainnet-beta"));
    assert_no_stub_tokens(&expected_strategy_url, "strategy metrics URL");

    // The documented real endpoints are exactly the manifest source URLs.
    let expected_by_kind: BTreeMap<FixtureKind, String> = [
        (FixtureKind::Portfolio, expected_portfolio_url),
        (FixtureKind::ObligationPnl, expected_obligation_url),
        (FixtureKind::VaultPnl, expected_vault_pnl_url),
        (FixtureKind::VaultMetrics, expected_vault_metrics_url),
        (FixtureKind::LiquidityPnl, expected_liquidity_url),
        (FixtureKind::StrategyMetrics, expected_strategy_url),
    ]
    .into_iter()
    .collect();
    for entry in &entries {
        assert_eq!(
            entry.source_url,
            *expected_by_kind
                .get(&entry.kind)
                .expect("all fixture kinds have an explicit default URL")
        );
    }
}

fn collect_rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap_or_else(|error| panic!("read {}: {error}", dir.display()))
        .map(|entry| entry.expect("directory entry").path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            if path.file_name().and_then(|name| name.to_str()) == Some("target") {
                continue;
            }
            collect_rust_files(&path, out);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn host_query_attribution_uses_reconcile_owner_and_seal_has_no_duplicate_ownership_logic() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .to_path_buf();
    let host_manifest =
        fs::read_to_string(root.join("crates/host/cli/Cargo.toml")).expect("read host manifest");
    let normal_dependencies = host_manifest
        .split("[dev-dependencies]")
        .next()
        .expect("host manifest dependencies section");
    assert!(
        normal_dependencies.contains("uniclaviger-component-position-reconcile.workspace = true"),
        "Host must depend formally on position-reconcile for query attribution"
    );
    assert!(
        !host_manifest
            .split("[dev-dependencies]")
            .nth(1)
            .unwrap_or("")
            .contains("uniclaviger-component-position-reconcile"),
        "position-reconcile must not remain a dev-only Host dependency"
    );
    let host_source =
        fs::read_to_string(root.join("crates/host/cli/src/host/mod.rs")).expect("read host mod");
    assert!(
        host_source
            .contains("ReconcileTask::attribute_dataset(dataset, field_catalog, source_map)"),
        "Host query wiring must invoke the ReconcilePositions single-semantics attribution operation with the Host catalog and source map"
    );
    assert!(
        host_source.contains(".reconcile_positions(")
            && host_source.contains("&self.config.field_catalog,")
            && host_source.contains("&self.config.source_map,"),
        "Host must forward the injected field catalog and source map without re-judging conflicts or applicability"
    );
    assert!(
        host_source.contains("source_map: loaded_source_map()"),
        "HostConfig must load the SourceMap through the store static adapter"
    );
    assert!(
        host_source.contains("QueryTaskInput::AcceptReconciled("),
        "Host must return the reconcile attribution answer to the query task"
    );
    for forbidden in [
        "detect_conflicts",
        "values_conflict",
        "conflict_sort_key",
        "fn catalog_field(",
        "fn catalog_pending(",
        "field_applicability_status(",
        "fn group_for_key(",
        "fn group_for_section(",
        "fn issue_applies_to_key(",
        "group_breaking_issue_codes",
        "fn unmapped_field",
    ] {
        assert!(
            !host_source.contains(forbidden),
            "Host must not re-judge conflict detection or field applicability: {forbidden}"
        );
    }
    let seal_source =
        fs::read_to_string(root.join("crates/components/positions-query/src/query/seal.rs"))
            .expect("read query seal");
    for forbidden in [
        "collect_obligation_kinds",
        "canonical_key(",
        "rekey_issue",
        "rekey_conflict",
        "ObligationIdentity",
        "obligation_kind_rank",
    ] {
        assert!(
            !seal_source.contains(forbidden),
            "seal must not duplicate attribution/identity logic: {forbidden}"
        );
    }
    let reconcile_source =
        fs::read_to_string(root.join("crates/components/position-reconcile/src/reconcile/mod.rs"))
            .expect("read reconcile mod");
    for required in [
        "fn attributed(",
        "fn attributed_observations(",
        "fn attributed_issues(",
        "fn build_attributed_dataset(",
        "fn collect_obligation_kinds(",
        "fn canonical_key(",
        "fn rekey_issue(",
        "fn rekey_conflict(",
    ] {
        assert!(
            reconcile_source.contains(required),
            "position-reconcile must own single-semantics attribution/identity logic: {required}"
        );
    }
    for forbidden in [
        "attribute_query_dataset(",
        "reconcile_attribution_flow",
        "merge_query_observations(",
        "query_observation_sort_key(",
        "query_conflict_sort_key(",
        "query_field_applicability(",
        "query_position_accounts(",
        "query_unknown_product(",
    ] {
        assert!(
            !reconcile_source.contains(forbidden),
            "query-only projection difference must be retired: {forbidden}"
        );
    }
    let lib_source =
        fs::read_to_string(root.join("crates/components/position-reconcile/src/lib.rs"))
            .expect("read reconcile lib");
    assert!(
        !lib_source.contains("attribute_query_dataset"),
        "retired query attribution helper must not remain in doctests"
    );
    let task_contract =
        fs::read_to_string(root.join("crates/components/task-contract/src/contracts.rs"))
            .expect("read task-contract declarations");
    assert!(
        !task_contract.contains("pub struct ReconcilePositionsTask;"),
        "ReconcilePositionsTask descriptor must be withdrawn into the owner"
    );
    assert!(
        task_contract.contains("ReconcilePositions,"),
        "Host task-order TaskKind::ReconcilePositions remains until I32"
    );
    assert!(
        !task_contract.contains("pub struct SealReportTask;"),
        "SealReportTask descriptor must be withdrawn into the SealReport owner"
    );
    assert!(
        task_contract.contains("SealReport,"),
        "Host task-order TaskKind::SealReport remains until I32"
    );
    assert!(
        host_source.contains("QueryDispatch::Seal(request)"),
        "Host must dispatch the Seal permit to the SealReport owner"
    );
    assert!(
        host_source.contains("TaskKind::SealReport"),
        "Host must record the SealReport task for Host task-order tracking"
    );
    assert!(
        host_source.contains("fn seal_report(") && host_source.contains("SealReportSession::new()"),
        "Host default seal port must invoke the single SealReport operation"
    );
    let terminal_render = fs::read_to_string(root.join("crates/plugins/terminal/src/render.rs"))
        .expect("read terminal render");
    assert!(
        terminal_render.contains("report.proven_empty_scope"),
        "terminal projection must consume the sealed empty-scope answer"
    );
    for forbidden in ["report_may_claim_empty", "report_requires_retry"] {
        assert!(
            !host_source.contains(forbidden),
            "Host must not keep a second empty/gap judgement: {forbidden}"
        );
    }
    let acceptance_source = fs::read_to_string(root.join("crates/host/cli/tests/acceptance.rs"))
        .expect("read Host acceptance tests");
    for forbidden in ["fn report_may_claim_empty(", "fn report_requires_retry("] {
        assert!(
            !acceptance_source.contains(forbidden),
            "Host acceptance must consume sealed answer facts instead of re-deriving empty/gap judgement: {forbidden}"
        );
    }
    let data_contracts = fs::read_to_string(root.join("crates/data/shared/src/contracts.rs"))
        .expect("read data contracts");
    assert!(
        data_contracts.contains("pub struct MissingRequiredField {")
            && data_contracts.contains("pub struct SealRequest {")
            && data_contracts.contains("pub dataset: AttributedDataset,"),
        "SealRequest must carry attributed evidence and missing required field facts"
    );
    let data_shapes = fs::read_to_string(root.join("crates/data/shared/src/shapes.rs"))
        .expect("read data shapes");
    assert!(
        data_shapes.contains("pub proven_empty_scope: bool,")
            && data_shapes.contains("pub requires_retry: bool,"),
        "Report must carry the sealed empty-scope and retry facts for projections"
    );
}

#[test]
fn query_key_normalization_uses_reconcile_owner_and_seal_has_no_input_duplicates() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .to_path_buf();
    let reconcile_mod =
        fs::read_to_string(root.join("crates/components/position-reconcile/src/reconcile/mod.rs"))
            .expect("read reconcile mod");
    let reconcile_session = fs::read_to_string(
        root.join("crates/components/position-reconcile/src/reconcile/session.rs"),
    )
    .expect("read reconcile session");
    let requirements_source = fs::read_to_string(
        root.join("crates/components/position-reconcile/src/reconcile/requirements.rs"),
    )
    .expect("read reconcile requirements");
    for required in [
        "fn normalize_dataset_keys(",
        "fn merge_record_observations(",
        "fn detect_conflicts_in_record(",
        "fn detect_record_conflicts(",
        "fn values_conflict(",
        "fn field_is_pending(",
        "fn merge_equal_observations(",
        "fn source_sort_key(",
        "fn observation_meta_sort_key(",
        "fn observation_sort_key(",
        "fn conflict_identity(",
        "fn build_attributed_dataset(",
        "fn position_accounts(",
        "fn canonical_conflict(",
    ] {
        assert!(
            reconcile_mod.contains(required),
            "position-reconcile must own the single key normalization, merge, conflict canonicalization and attribution derivation: {required}"
        );
    }
    for required in [
        "normalize_dataset_keys(",
        "merge_record_observations(",
        "detect_record_conflicts(",
        "build_attributed_dataset(",
        "pub fn attribute_dataset(",
        "self.attributed_dataset = Some(attributed_dataset);",
        "conflicts.extend(detected_conflicts);",
        "conflicts.sort_by(|a, b| {",
        "conflicts.dedup_by(|a, b| conflict_identity(a) == conflict_identity(b));",
    ] {
        assert!(
            reconcile_session.contains(required),
            "full reconciliation and the attribution answer must share the single pipeline operations: {required}"
        );
    }
    for forbidden in ["AttributionSession", "reconcile_attribution_flow"] {
        assert!(
            !reconcile_session.contains(forbidden) && !reconcile_mod.contains(forbidden),
            "legacy query attribution projection path must be deleted: {forbidden}"
        );
    }
    let seal_source =
        fs::read_to_string(root.join("crates/components/positions-query/src/query/seal.rs"))
            .expect("read query seal");
    for forbidden in [
        "canonical_conflict(",
        "fn canonical_conflict(",
        "fn canonicalize_record_observations(",
        "fn merge_equal_observations(",
        "fn merge_record_observations(",
        "fn merge_query_observations(",
        "fn source_sort_key(",
        "fn observation_meta_sort_key(",
        "by_line_field",
        "partitions",
        "fn issue_for_missing_value(",
        "foreign_issues",
        "observation_fields",
        "unknown_product",
        "FieldApplicabilityStatus",
        "two sources disagree for the same key and field",
        "source returned an unrecognized product",
        "not mapped in the page field catalog",
    ] {
        assert!(
            !seal_source.contains(forbidden),
            "seal must not duplicate reconcile key normalization or same-value merge: {forbidden}"
        );
    }
    for forbidden in [
        "observations.sort_by_key(observation_sort_key);",
        "attributed_observations.sort_by_key(observation_sort_key);",
        "sort_by_key(query_observation_sort_key)",
    ] {
        assert!(
            !seal_source.contains(forbidden),
            "seal must not re-sort reconcile-ordered observations: {forbidden}"
        );
    }
    for forbidden in [
        "fn detect_conflicts(",
        "fn detect_conflicts_in_record(",
        "fn values_conflict(",
        "fn conflict_sort_key(",
        "fn observation_sort_key(",
        "fn source_origin_key(",
        "fn field_is_pending(",
        "detect_conflicts(",
        "values_conflict(",
        "conflict_sort_key(",
        "observation_sort_key(",
        "source_origin_key(",
        "field_is_pending(",
    ] {
        assert!(
            !seal_source.contains(forbidden),
            "seal must not duplicate reconcile conflict detection, value decision or ordering: {forbidden}"
        );
    }
    for required in [
        "pub seal_report_flow {",
        "pub enum SealReportOutcome {",
        "Complete(Report)",
        "Partial(Report)",
        "Error(Report)",
        "InvalidEvidence(SafeError)",
        "fn reduce(",
        "fn issue_affected_sort_key(",
        "fn position_subject_sort_key(",
        "fn push_issue(",
        "fn require_position_fact",
        "fn missing_required_field_issue(",
    ] {
        assert!(
            seal_source.contains(required),
            "SealReport must own the single completeness, empty-scope, gap, ordering and invalid-evidence judgement: {required}"
        );
    }
    for forbidden in [
        "fn seal_dataset(",
        "fn assess_dataset(",
        "fn may_claim_no_positions(",
        "fn requires_retry(",
    ] {
        assert!(
            !seal_source.contains(forbidden),
            "SealReport must be the only sealing entry, not a loose free helper: {forbidden}"
        );
    }
    for marker in [
        "I12 pending owner:",
        "I11b pending owner:",
        "I11c pending owner:",
        "I11d pending owner:",
        "I11e pending owner:",
    ] {
        assert!(
            !seal_source.contains(marker),
            "seal must not keep pending-owner markers: {marker}"
        );
    }
    for forbidden in [
        "fn catalog_field(",
        "fn catalog_pending(",
        "FieldCatalog",
        "FieldContract",
        "PendingVerification {",
        "field_applicability_status(",
        "fn group_for_key(",
        "fn group_label(",
        "fn group_for_section(",
        "fn sections_for_group(",
        "fn obligation_group(",
        "fn breaks_group_count(",
        "fn issue_applies_to_key(",
        "PositionSubject::",
        "EquityKind::Unknown",
        "locator.obligation",
        "locator.vault",
        "locator.strategy",
        "locator.farm",
        "locator.ticket",
        "locator.product_id",
    ] {
        assert!(
            !seal_source.contains(forbidden),
            "seal must not duplicate reconcile field/group applicability judgement: {forbidden}"
        );
    }
    for required in [
        "fn build_attributed_dataset(",
        "fn position_accounts(",
        "fn default_group_for_section(",
        "fn group_for_key(",
        "fn group_for_section(",
        "fn sections_for_group(",
        "fn obligation_group(",
        "fn group_label(",
        "fn breaks_group_count(",
        "const GROUP_BREAKING_ISSUE_CODES:",
        "FieldApplicabilityStatus",
        "field_applicability_status(",
        "AttributedFieldApplicability {",
        "field_applicability: AttributedFieldApplicability {",
        "sections: sections_for_group(group, source_map),",
    ] {
        assert!(
            reconcile_mod.contains(required),
            "position-reconcile must own field/group applicability logic: {required}"
        );
    }
    for required in [
        "fn field_applicability_status(",
        "super::catalog_field(",
        "super::catalog_pending(",
    ] {
        assert!(
            requirements_source.contains(required),
            "position-reconcile requirements module must own catalog field applicability: {required}"
        );
    }
    let data_contracts = fs::read_to_string(root.join("crates/data/shared/src/contracts.rs"))
        .expect("read data contracts");
    for required in [
        "pub enum FieldApplicabilityStatus",
        "pub struct PositionFieldApplicability",
        "pub struct PageGroupApplicability",
        "pub struct AttributedFieldApplicability",
        "pub field_applicability: AttributedFieldApplicability,",
    ] {
        assert!(
            data_contracts.contains(required),
            "data shared must carry reconcile field applicability facts: {required}"
        );
    }
    for forbidden in [
        "pub struct ObservationFieldApplicability",
        "pub foreign_issues:",
        "pub observation_fields:",
        "pub unknown_product:",
    ] {
        assert!(
            !data_contracts.contains(forbidden),
            "retired query-projection shape field must be removed: {forbidden}"
        );
    }
    let query_session =
        fs::read_to_string(root.join("crates/components/positions-query/src/query/session.rs"))
            .expect("read query session");
    assert!(
        !query_session.contains("FieldCatalog")
            && !query_session.contains("field_catalog")
            && !query_session.contains("SourceMap")
            && !query_session.contains("source_map"),
        "query component must not keep a second injected field catalog or source map path outside reconcile"
    );
}

#[test]
fn old_stub_paths_are_absent_from_all_crate_rust_sources() {
    let crates_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .join("crates");
    let mut files = Vec::new();
    collect_rust_files(&crates_root, &mut files);
    assert!(!files.is_empty(), "guard must scan crate Rust sources");
    let tokens = forbidden_tokens();
    for path in files {
        let text = fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
        for token in &tokens {
            if let Some(index) = text.find(token.as_str()) {
                let line = text[..index].bytes().filter(|byte| *byte == b'\n').count() + 1;
                panic!(
                    "old stub path {token:?} still present in {}:{}",
                    path.display(),
                    line
                );
            }
        }
    }
}

struct TempContractDir {
    path: PathBuf,
}

impl TempContractDir {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "uniclaviger-contract-suite-{label}-{}-{nanos}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).expect("create temp contract dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempContractDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[test]
fn manifest_validation_fails_closed_on_missing_fixture_and_bad_metadata() {
    let temp = TempContractDir::new("negative");
    let wallet = WalletAddress::from_bytes([7u8; 32]);
    let endpoint = format!("/portfolio/{}", wallet.as_str());
    let manifest = json!({
        "fixtures": [{
            "file": "portfolio-wallet-2026-12-18.json",
            "source": "portfolio",
            "source_url": format!("{API_BASE}{endpoint}"),
            "endpoint": endpoint,
            "http_status": 200,
            "captured_at": "2026-12-18T15:45:22.341Z",
            "wallet": wallet.as_str()
        }]
    });
    fs::write(
        temp.path().join("manifest.json"),
        serde_json::to_string_pretty(&manifest).unwrap(),
    )
    .unwrap();
    let error = load_and_validate_manifest(temp.path()).unwrap_err();
    assert!(
        error.contains("missing or unreadable"),
        "missing fixture must fail closed, got: {error}"
    );

    assert!(parse_utc_timestamp("2026-12-18T16:05:23Z").is_ok());
    assert!(parse_utc_timestamp("2026-12-18T16:05:23.341Z").is_ok());
    assert!(parse_utc_timestamp("2026-12-18T16:05:23").is_err());
    assert!(parse_utc_timestamp("2026-12-18T16:05:23+00:00").is_err());
    assert!(parse_utc_timestamp("2026-13-18T16:05:23Z").is_err());
    assert!(parse_utc_timestamp("2026-12-18T24:05:23Z").is_err());
    assert!(classify_endpoint("portfolio", &["/v1/", "portfolio"].concat()).is_err());
    assert!(
        classify_endpoint(
            "metrics",
            &["/borrow/user-and-", "loans-data/obligation-pnl"].concat()
        )
        .is_err()
    );
    assert!(
        classify_endpoint(
            "metrics",
            &format!("{API_BASE}/strategies/strategy/metrics")
        )
        .is_err(),
        "strategy metrics without env query must fail closed"
    );
    assert!(check_no_forbidden_keys(&json!({"headers": {}}), "test").is_err());
    assert!(check_no_forbidden_keys(&json!({"Authorization": "value"}), "test").is_err());
    assert!(check_no_secret_text("Authorization: Bearer abc", "test").is_err());
    assert!(check_no_forbidden_keys(&json!({"tokenA": "value"}), "test").is_ok());
}
