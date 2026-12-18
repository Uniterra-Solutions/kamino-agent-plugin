//! Translation from the public portfolio HTTP wire shape into shared evidence
//! types. The real 2026-12-18 endpoint returns one object with a top-level
//! ISO timestamp, a `sections` status map keyed by the eight section names and
//! eight top-level product arrays. No legacy wrapper or response wallet field
//! exists; wallet identity comes from the frozen target and request URL.

use std::collections::{BTreeMap, BTreeSet};

use kamino_agent_data::shapes::*;

use super::json::{self, Json};

pub(crate) fn section_from_str(name: &str) -> Option<PortfolioSection> {
    match name {
        "lending" => Some(PortfolioSection::Lending),
        "multiply" => Some(PortfolioSection::Multiply),
        "leverage" => Some(PortfolioSection::Leverage),
        "earn" => Some(PortfolioSection::Earn),
        "privateCredit" => Some(PortfolioSection::PrivateCredit),
        "liquidity" => Some(PortfolioSection::Liquidity),
        "staking" => Some(PortfolioSection::Staking),
        "withdrawTickets" => Some(PortfolioSection::WithdrawTickets),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WireFailure {
    Timeout,
    LimitReached,
    Rejected,
    SourceFailed,
    DecodeFailure,
}

impl WireFailure {
    pub(crate) fn issue_code(self) -> IssueCode {
        match self {
            WireFailure::Timeout => IssueCode::Timeout,
            WireFailure::LimitReached => IssueCode::LimitReached,
            WireFailure::Rejected => IssueCode::SourceRejected,
            WireFailure::SourceFailed => IssueCode::SourceFailed,
            WireFailure::DecodeFailure => IssueCode::DecodeFailure,
        }
    }

    pub(crate) fn stop_reason(self) -> kamino_agent_data::contracts::StopReason {
        match self {
            WireFailure::Timeout => kamino_agent_data::contracts::StopReason::Timeout,
            WireFailure::LimitReached => kamino_agent_data::contracts::StopReason::LimitReached,
            WireFailure::Rejected => kamino_agent_data::contracts::StopReason::Rejected,
            WireFailure::SourceFailed | WireFailure::DecodeFailure => {
                kamino_agent_data::contracts::StopReason::SourceFailed
            }
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct SectionMeta {
    pub(crate) object: bool,
    pub(crate) indexed: Option<bool>,
    pub(crate) applied_slot: Option<Slot>,
    pub(crate) price_updated_at: Option<Timestamp>,
    pub(crate) equity_updated_at: Option<Timestamp>,
    pub(crate) errors: Vec<String>,
    pub(crate) errors_present: bool,
    pub(crate) errors_valid: bool,
    pub(crate) timestamp_issue: bool,
}

impl SectionMeta {
    fn malformed() -> Self {
        Self {
            object: false,
            indexed: None,
            applied_slot: None,
            price_updated_at: None,
            equity_updated_at: None,
            errors: Vec::new(),
            errors_present: false,
            errors_valid: false,
            timestamp_issue: false,
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct ParsedResponse {
    pub(crate) timestamp: Timestamp,
    pub(crate) wallet: Option<String>,
    pub(crate) sections: BTreeMap<PortfolioSection, SectionMeta>,
    pub(crate) arrays: BTreeMap<PortfolioSection, Vec<Json>>,
    pub(crate) invalid_arrays: BTreeSet<PortfolioSection>,
    pub(crate) unknown_arrays: Vec<(String, Vec<Json>)>,
}

pub(crate) fn parse_response(body: &str) -> Result<ParsedResponse, ()> {
    let root = json::parse(body).map_err(|_| ())?;
    let Json::Object(root_entries) = &root else {
        return Err(());
    };
    let timestamp_text = root.get("timestamp").and_then(Json::as_str).ok_or(())?;
    let timestamp = parse_iso8601(timestamp_text).ok_or(())?;
    let sections_value = root.get("sections").ok_or(())?;
    let Json::Object(section_entries) = sections_value else {
        return Err(());
    };
    let wallet = root
        .get("wallet")
        .and_then(Json::as_str)
        .map(str::to_string);

    let mut sections = BTreeMap::new();
    for (name, value) in section_entries {
        if let Some(section) = section_from_str(name) {
            sections.insert(section, parse_section_meta(value));
        }
    }

    let mut arrays = BTreeMap::new();
    let mut invalid_arrays = BTreeSet::new();
    let mut unknown_arrays = Vec::new();
    for (key, value) in root_entries {
        if matches!(key.as_str(), "timestamp" | "sections" | "wallet") {
            continue;
        }
        if let Some(section) = section_from_str(key) {
            match value.as_array() {
                Some(items) => {
                    arrays.insert(section, items.to_vec());
                }
                None => {
                    invalid_arrays.insert(section);
                }
            }
        } else if let Some(items) = value.as_array() {
            unknown_arrays.push((key.clone(), items.to_vec()));
        }
    }

    Ok(ParsedResponse {
        timestamp,
        wallet,
        sections,
        arrays,
        invalid_arrays,
        unknown_arrays,
    })
}

fn parse_section_meta(value: &Json) -> SectionMeta {
    if !matches!(value, Json::Object(_)) {
        return SectionMeta::malformed();
    }
    let indexed = value.get("indexed").and_then(Json::as_bool);
    let applied_slot = value
        .get_any(&["appliedSlot", "applied_slot"])
        .and_then(Json::as_u64)
        .map(Slot);
    let mut timestamp_issue = false;
    let price_updated_at = parse_optional_timestamp(
        value.get_any(&["pricesRefreshedOn", "prices_refreshed_on"]),
        &mut timestamp_issue,
    );
    let equity_updated_at = parse_optional_timestamp(
        value.get_any(&["positionsRefreshedOn", "positions_refreshed_on"]),
        &mut timestamp_issue,
    );

    let errors_present = value.get("errors").is_some();
    let mut errors = Vec::new();
    let mut errors_valid = errors_present;
    if let Some(raw_errors) = value.get("errors") {
        match raw_errors.as_array() {
            Some(items) => {
                for item in items {
                    match item.get("code").and_then(Json::as_str) {
                        Some(code) if !code.trim().is_empty() => errors.push(code.to_string()),
                        _ => errors_valid = false,
                    }
                }
            }
            None => errors_valid = false,
        }
    }

    SectionMeta {
        object: true,
        indexed,
        applied_slot,
        price_updated_at,
        equity_updated_at,
        errors,
        errors_present,
        errors_valid,
        timestamp_issue,
    }
}

fn parse_optional_timestamp(raw: Option<&Json>, issue: &mut bool) -> Option<Timestamp> {
    match raw {
        None | Some(Json::Null) => None,
        Some(Json::String(text)) => match parse_iso8601(text) {
            Some(timestamp) => Some(timestamp),
            None => {
                *issue = true;
                None
            }
        },
        Some(_) => {
            *issue = true;
            None
        }
    }
}

/// Parse an ISO-8601 UTC timestamp such as `2026-12-18T15:45:22.341Z` into
/// epoch milliseconds without depending on a date-time crate or local clock.
pub(crate) fn parse_iso8601(text: &str) -> Option<Timestamp> {
    let text = text.trim();
    let (date, time_and_zone) = text.split_once(['T', 't'])?;
    let mut date_parts = date.split('-');
    let year: i64 = date_parts.next()?.parse().ok()?;
    let month: i64 = date_parts.next()?.parse().ok()?;
    let day: i64 = date_parts.next()?.parse().ok()?;
    if date_parts.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }

    let (time, offset_seconds) = if let Some(stripped) = time_and_zone
        .strip_suffix('Z')
        .or_else(|| time_and_zone.strip_suffix('z'))
    {
        (stripped, 0i64)
    } else if let Some(index) = time_and_zone.rfind(['+', '-']) {
        let (time, zone) = time_and_zone.split_at(index);
        let sign = if zone.starts_with('-') { -1i64 } else { 1i64 };
        let zone = &zone[1..];
        let (hours, minutes) = zone.split_once(':').unwrap_or((zone, "00"));
        let hours: i64 = hours.parse().ok()?;
        let minutes: i64 = minutes.parse().ok()?;
        (time, sign * (hours * 3600 + minutes * 60))
    } else {
        (time_and_zone, 0i64)
    };

    let (clock, fraction) = match time.split_once('.') {
        Some((clock, fraction)) => (clock, Some(fraction)),
        None => (time, None),
    };
    let mut clock_parts = clock.split(':');
    let hour: i64 = clock_parts.next()?.parse().ok()?;
    let minute: i64 = clock_parts.next()?.parse().ok()?;
    let second: i64 = clock_parts.next()?.parse().ok()?;
    if clock_parts.next().is_some() || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    let millis = match fraction {
        None => 0i64,
        Some(fraction) => {
            if fraction.is_empty() || !fraction.chars().all(|ch| ch.is_ascii_digit()) {
                return None;
            }
            let mut padded = fraction.chars().take(3).collect::<String>();
            while padded.len() < 3 {
                padded.push('0');
            }
            padded.parse().ok()?
        }
    };
    let days = days_from_civil(year, month, day);
    let seconds = days
        .checked_mul(86_400)?
        .checked_add(hour * 3600 + minute * 60 + second)?
        .checked_sub(offset_seconds)?;
    Some(Timestamp::from_millis(
        seconds.checked_mul(1000)?.checked_add(millis)?,
    ))
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let month_prime = if month > 2 { month - 3 } else { month + 9 };
    let day_of_year = (153 * month_prime + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

pub(crate) struct TranslateContext<'a> {
    pub(crate) target: &'a QueryTarget,
    pub(crate) section: PortfolioSection,
    pub(crate) read_at: Timestamp,
    pub(crate) slot: Option<Slot>,
    pub(crate) data_time: Option<Timestamp>,
    pub(crate) source: &'a SourceRef,
    pub(crate) row_index: usize,
    pub(crate) price_available: bool,
    pub(crate) rate_available: bool,
}

pub(crate) struct RecordTranslation {
    pub(crate) observations: Vec<Observation>,
    pub(crate) issues: Vec<Issue>,
}

pub(crate) fn translate_record(ctx: &TranslateContext<'_>, record: &Json) -> RecordTranslation {
    if let Some(wallet) = record.get("wallet").and_then(Json::as_str)
        && wallet != ctx.target.wallet.as_str()
    {
        return RecordTranslation {
            observations: Vec::new(),
            issues: vec![Issue {
                code: IssueCode::OwnerMismatch,
                affected: vec![AffectedItem::Section(ctx.section)],
                reason:
                    "source row wallet did not match the frozen query target; row not attributed"
                        .to_string(),
                next_step: "verify the source wallet context and retry".to_string(),
                retryable: false,
            }],
        };
    }
    if is_unknown_product_record(record) {
        return translate_unknown_product(ctx, record);
    }

    let (key, missing_identity) = build_key(ctx, record);
    let mut translator = Translator::new(ctx, key, record);
    if missing_identity {
        translator.push_issue(
            IssueCode::MissingUniqueKey,
            None,
            "source row lacks the unique identity needed for this section",
            "retry after the source returns a complete identity",
            true,
        );
    }
    translator.translate_section_fields(record);
    translator.finish()
}

pub(crate) fn translate_unknown_product(
    ctx: &TranslateContext<'_>,
    record: &Json,
) -> RecordTranslation {
    let name = record
        .get_any(&["name", "product_name", "productName", "label"])
        .and_then(Json::as_str)
        .map(str::to_string);
    let id = record
        .get_any(&["id", "product_id", "productId", "address"])
        .and_then(Json::as_str)
        .map(str::to_string);
    translate_unknown_product_parts(ctx, name, id)
}

pub(crate) fn translate_unknown_product_parts(
    ctx: &TranslateContext<'_>,
    name: Option<String>,
    id: Option<String>,
) -> RecordTranslation {
    let product_name = name
        .clone()
        .unwrap_or_else(|| format!("unrecognized-{}", ctx.section.as_str()));
    let product_id = id
        .clone()
        .unwrap_or_else(|| format!("row:{}", ctx.row_index));
    let key = PositionKey {
        network: ctx.target.scope.network,
        wallet: ctx.target.wallet.clone(),
        kind: EquityKind::Unknown,
        subject: PositionSubject::UnknownProduct(UnknownProductLocator {
            product_name: product_name.clone(),
            product_id: AccountId::new(product_id.clone()),
        }),
    };
    let mut translator = Translator::new(ctx, key, &Json::Null);
    translator.push_text_obs(
        None,
        "unknown_product.name",
        match name {
            Some(value) => ObservationValue::Text(value),
            None => ObservationValue::Missing(MissingReason::FieldAbsent),
        },
        Unit::Text,
    );
    translator.push_text_obs(
        None,
        "unknown_product.id",
        match id {
            Some(value) => ObservationValue::Text(value),
            None => ObservationValue::Missing(MissingReason::FieldAbsent),
        },
        Unit::Identifier,
    );
    translator.push_text_obs(
        None,
        "unknown_product.gap",
        ObservationValue::Text(
            "unrecognized product preserved as a gap; not mapped to a known page section"
                .to_string(),
        ),
        Unit::Text,
    );
    translator.push_issue(
        IssueCode::UnknownProduct,
        None,
        "source returned a product or equity kind not mapped by the position contract",
        "verify the product mapping before claiming complete frontend coverage",
        true,
    );
    translator.finish()
}

fn is_unknown_product_record(record: &Json) -> bool {
    let Some(kind) = record.get_any(&["kind", "type"]).and_then(Json::as_str) else {
        return false;
    };
    matches!(
        normalize_token(kind).as_str(),
        "unknownproduct" | "unrecognizedproduct" | "omni"
    )
}

fn build_key(ctx: &TranslateContext<'_>, record: &Json) -> (PositionKey, bool) {
    let network = ctx.target.scope.network;
    let wallet = ctx.target.wallet.clone();
    let string = |keys: &[&str]| -> Option<String> {
        record
            .get_any(keys)
            .and_then(Json::as_str)
            .filter(|value| !value.trim().is_empty())
            .map(str::to_string)
    };
    let subject = match ctx.section {
        PortfolioSection::Lending | PortfolioSection::Multiply | PortfolioSection::Leverage => {
            let market = string(&["market"]);
            let obligation = string(&["obligation", "account"]);
            match (market, obligation) {
                (Some(market), Some(obligation)) => (
                    EquityKind::from_section(ctx.section),
                    PositionSubject::Obligation(ObligationLocator {
                        market: MarketId(market),
                        obligation: AccountId::new(obligation),
                    }),
                    false,
                ),
                _ => (EquityKind::Unknown, missing_subject(ctx), true),
            }
        }
        PortfolioSection::Earn => match string(&["vault"]) {
            Some(vault) => (
                EquityKind::Earn,
                PositionSubject::Vault(VaultLocator {
                    vault: AccountId::new(vault),
                    product_label: None,
                }),
                false,
            ),
            None => (EquityKind::Unknown, missing_subject(ctx), true),
        },
        PortfolioSection::PrivateCredit => match string(&["vault"]) {
            Some(vault) => (
                EquityKind::PrivateCredit,
                PositionSubject::Vault(VaultLocator {
                    vault: AccountId::new(vault),
                    product_label: string(&["product_label", "productLabel", "name", "product"]),
                }),
                false,
            ),
            None => (EquityKind::Unknown, missing_subject(ctx), true),
        },
        PortfolioSection::Liquidity => {
            let strategy = string(&["strategy", "strategy_id", "strategyId"]);
            let share_mint = string(&["share_mint", "shareMint"]);
            match (strategy, share_mint) {
                (Some(strategy), Some(share_mint)) => (
                    EquityKind::Liquidity,
                    PositionSubject::Strategy(StrategyLocator {
                        strategy: AccountId::new(strategy),
                        share_mint: MintId(share_mint),
                    }),
                    false,
                ),
                _ => (EquityKind::Unknown, missing_subject(ctx), true),
            }
        }
        PortfolioSection::Staking => {
            let farm = string(&["farm"]);
            let mint = string(&["mint", "tokenMint", "token_mint"]);
            let sub_account = string(&["sub_account", "subAccount"]).map(AccountId::new);
            match (farm, mint) {
                (Some(farm), Some(mint)) => (
                    EquityKind::Staking,
                    PositionSubject::Stake(StakeLocator {
                        farm: AccountId::new(farm),
                        mint: MintId(mint),
                        sub_account,
                    }),
                    false,
                ),
                _ => (EquityKind::Unknown, missing_subject(ctx), true),
            }
        }
        PortfolioSection::WithdrawTickets => match string(&["ticket", "ticket_id", "ticketId"]) {
            Some(ticket) => (
                EquityKind::WithdrawTicket,
                PositionSubject::WithdrawTicket(TicketLocator {
                    ticket: AccountId::new(ticket),
                    reserve: string(&["reserve"]).map(AccountId::new),
                    vault: string(&["vault"]).map(AccountId::new),
                }),
                false,
            ),
            None => (EquityKind::Unknown, missing_subject(ctx), true),
        },
    };
    (
        PositionKey {
            network,
            wallet,
            kind: subject.0,
            subject: subject.1,
        },
        subject.2,
    )
}

fn missing_subject(ctx: &TranslateContext<'_>) -> PositionSubject {
    PositionSubject::UnknownProduct(UnknownProductLocator {
        product_name: format!("missing-identity-{}", ctx.section.as_str()),
        product_id: AccountId::new(format!("row:{}", ctx.row_index)),
    })
}

trait SectionKind {
    fn from_section(section: PortfolioSection) -> EquityKind;
}

impl SectionKind for EquityKind {
    fn from_section(section: PortfolioSection) -> EquityKind {
        match section {
            PortfolioSection::Lending => EquityKind::Lending,
            PortfolioSection::Multiply => EquityKind::Multiply,
            PortfolioSection::Leverage => EquityKind::Leverage,
            PortfolioSection::Earn => EquityKind::Earn,
            PortfolioSection::PrivateCredit => EquityKind::PrivateCredit,
            PortfolioSection::Liquidity => EquityKind::Liquidity,
            PortfolioSection::Staking => EquityKind::Staking,
            PortfolioSection::WithdrawTickets => EquityKind::WithdrawTicket,
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum MissingPolicy {
    Generic,
    Price,
    Rate,
    Pnl,
    Period,
    Pending,
}

struct Translator<'a> {
    ctx: &'a TranslateContext<'a>,
    key: PositionKey,
    observations: Vec<Observation>,
    issues: Vec<Issue>,
    price_available: bool,
    rate_available: bool,
    price_issue_reported: bool,
    rate_issue_reported: bool,
}

impl<'a> Translator<'a> {
    fn new(ctx: &'a TranslateContext<'a>, key: PositionKey, record: &Json) -> Self {
        let price_flag = record
            .get_any(&["price_available", "priceAvailable"])
            .and_then(Json::as_bool);
        let rate_flag = record
            .get_any(&["rate_available", "rateAvailable"])
            .and_then(Json::as_bool);
        Self {
            ctx,
            key,
            observations: Vec::new(),
            issues: Vec::new(),
            price_available: ctx.price_available && price_flag.unwrap_or(true),
            rate_available: ctx.rate_available && rate_flag.unwrap_or(true),
            price_issue_reported: false,
            rate_issue_reported: false,
        }
    }

    fn finish(self) -> RecordTranslation {
        RecordTranslation {
            observations: self.observations,
            issues: self.issues,
        }
    }

    fn push_issue(
        &mut self,
        code: IssueCode,
        field: Option<&str>,
        reason: &str,
        next_step: &str,
        retryable: bool,
    ) {
        let mut affected = vec![AffectedItem::Position(self.key.clone())];
        if let Some(field) = field {
            affected.push(AffectedItem::Field(FieldId::new(field)));
        }
        let issue = Issue {
            code,
            affected,
            reason: reason.to_string(),
            next_step: next_step.to_string(),
            retryable,
        };
        if !self.issues.contains(&issue) {
            self.issues.push(issue);
        }
    }

    fn push_text_obs(
        &mut self,
        line: Option<AssetLine>,
        field: &str,
        value: ObservationValue,
        unit: Unit,
    ) {
        self.observations.push(Observation {
            key: self.key.clone(),
            line,
            field: FieldId::new(field),
            value,
            unit,
            source: self.ctx.source.clone(),
            observed_at: self.ctx.read_at,
            data_time: self.ctx.data_time,
            slot: self.ctx.slot,
        });
    }

    fn push_identifier_field(&mut self, field: &str, raw: Option<&Json>) {
        match raw {
            None => self.push_text_obs(
                None,
                field,
                ObservationValue::Missing(MissingReason::FieldAbsent),
                Unit::Identifier,
            ),
            Some(Json::Null) => {
                self.push_text_obs(None, field, ObservationValue::Null, Unit::Identifier)
            }
            Some(value) => {
                if let Some(text) = value.as_str() {
                    self.push_text_obs(
                        None,
                        field,
                        ObservationValue::Text(text.to_string()),
                        Unit::Identifier,
                    );
                } else if let Some(text) = value.scalar_text() {
                    self.push_text_obs(None, field, ObservationValue::Text(text), Unit::Identifier);
                } else {
                    self.push_text_obs(
                        None,
                        field,
                        ObservationValue::Missing(MissingReason::Unavailable),
                        Unit::Identifier,
                    );
                    self.push_issue(
                        IssueCode::DecodeFailure,
                        Some(field),
                        "identifier field had an unexpected source shape",
                        "retry after the source payload is corrected",
                        true,
                    );
                }
            }
        }
    }

    fn push_identifier_from(&mut self, field: &str, record: &Json, keys: &[&str]) {
        let raw = record.get_any(keys);
        if let Some(raw) = raw {
            self.push_identifier_field(field, Some(raw));
        }
    }

    fn push_text_field(
        &mut self,
        field: &str,
        raw: Option<&Json>,
        unit: Unit,
        policy: MissingPolicy,
    ) {
        match raw {
            None => self.push_text_obs(
                None,
                field,
                ObservationValue::Missing(MissingReason::FieldAbsent),
                unit,
            ),
            Some(Json::Null) => self.push_text_obs(None, field, ObservationValue::Null, unit),
            Some(value) => {
                if let Some(text) = value.as_str() {
                    if let Some(decoded) = self.decode_token(text, field, policy) {
                        self.push_text_obs(None, field, decoded, unit);
                    } else {
                        self.push_text_obs(
                            None,
                            field,
                            ObservationValue::Text(text.to_string()),
                            unit,
                        );
                    }
                } else if let Some(text) = value.scalar_text() {
                    self.push_text_obs(None, field, ObservationValue::Text(text), unit);
                } else {
                    self.push_text_obs(
                        None,
                        field,
                        ObservationValue::Missing(MissingReason::Unavailable),
                        unit,
                    );
                    self.push_issue(
                        IssueCode::DecodeFailure,
                        Some(field),
                        "text field had an unexpected source shape",
                        "retry after the source payload is corrected",
                        true,
                    );
                }
            }
        }
    }

    fn push_decimal_value(
        &mut self,
        line: Option<AssetLine>,
        field: &str,
        value: &Json,
        unit: Unit,
        policy: MissingPolicy,
    ) {
        if matches!(policy, MissingPolicy::Price) && !self.price_available {
            if !self.price_issue_reported {
                self.price_issue_reported = true;
                self.push_issue(
                    IssueCode::PriceUnavailable,
                    Some(field),
                    "price source unavailable; USD value not computed and principal kept",
                    "retry when price data is available",
                    true,
                );
            }
            self.push_text_obs(
                line,
                field,
                ObservationValue::Missing(MissingReason::PriceUnavailable),
                unit,
            );
            return;
        }
        if matches!(policy, MissingPolicy::Rate) && !self.rate_available {
            if !self.rate_issue_reported {
                self.rate_issue_reported = true;
                self.push_issue(
                    IssueCode::RateUnavailable,
                    Some(field),
                    "rate or conversion unavailable; dependent quantity not computed",
                    "retry when conversion data is available",
                    true,
                );
            }
            self.push_text_obs(
                line,
                field,
                ObservationValue::Missing(MissingReason::RateUnavailable),
                unit,
            );
            return;
        }
        match value {
            Json::Null => self.push_text_obs(line, field, ObservationValue::Null, unit),
            Json::String(text) => {
                if let Some(decoded) = self.decode_token(text, field, policy) {
                    self.push_text_obs(line, field, decoded, unit);
                    return;
                }
                match ExactDecimal::parse(text.clone()) {
                    Ok(decimal) => {
                        self.push_text_obs(line, field, ObservationValue::Decimal(decimal), unit)
                    }
                    Err(_) => {
                        self.push_text_obs(
                            line,
                            field,
                            ObservationValue::Missing(MissingReason::Unavailable),
                            unit,
                        );
                        self.push_issue(
                            IssueCode::DecodeFailure,
                            Some(field),
                            "source value was not an exact decimal string",
                            "retry after the source payload is corrected",
                            true,
                        );
                    }
                }
            }
            Json::Number(text) => match ExactDecimal::parse(text.clone()) {
                Ok(decimal) => {
                    self.push_text_obs(line, field, ObservationValue::Decimal(decimal), unit)
                }
                Err(_) => {
                    self.push_text_obs(
                        line,
                        field,
                        ObservationValue::Missing(MissingReason::Unavailable),
                        unit,
                    );
                    self.push_issue(
                        IssueCode::DecodeFailure,
                        Some(field),
                        "source number could not be kept as an exact decimal",
                        "retry after the source payload is corrected",
                        true,
                    );
                }
            },
            _ => {
                self.push_text_obs(
                    line,
                    field,
                    ObservationValue::Missing(MissingReason::Unavailable),
                    unit,
                );
                self.push_issue(
                    IssueCode::DecodeFailure,
                    Some(field),
                    "numeric field had an unexpected source shape",
                    "retry after the source payload is corrected",
                    true,
                );
            }
        }
    }

    fn push_optional_decimal(
        &mut self,
        line: Option<AssetLine>,
        field: &str,
        record: &Json,
        keys: &[&str],
        unit: Unit,
        policy: MissingPolicy,
    ) {
        if let Some(raw) = record.get_any(keys) {
            self.push_decimal_value(line, field, raw, unit, policy);
        }
    }

    fn push_bool_field(&mut self, field: &str, raw: Option<&Json>, unit: Unit) {
        match raw {
            None => self.push_text_obs(
                None,
                field,
                ObservationValue::Missing(MissingReason::FieldAbsent),
                unit,
            ),
            Some(Json::Null) => self.push_text_obs(None, field, ObservationValue::Null, unit),
            Some(Json::Bool(value)) => {
                self.push_text_obs(None, field, ObservationValue::Boolean(*value), unit)
            }
            Some(Json::String(text)) => {
                if let Some(decoded) = self.decode_token(text, field, MissingPolicy::Generic) {
                    self.push_text_obs(None, field, decoded, unit);
                } else if normalize_token(text) == "true" {
                    self.push_text_obs(None, field, ObservationValue::Boolean(true), unit);
                } else if normalize_token(text) == "false" {
                    self.push_text_obs(None, field, ObservationValue::Boolean(false), unit);
                } else {
                    self.push_text_obs(
                        None,
                        field,
                        ObservationValue::Missing(MissingReason::Unavailable),
                        unit,
                    );
                    self.push_issue(
                        IssueCode::DecodeFailure,
                        Some(field),
                        "boolean field was not a recognized boolean",
                        "retry after the source payload is corrected",
                        true,
                    );
                }
            }
            Some(_) => {
                self.push_text_obs(
                    None,
                    field,
                    ObservationValue::Missing(MissingReason::Unavailable),
                    unit,
                );
                self.push_issue(
                    IssueCode::DecodeFailure,
                    Some(field),
                    "boolean field had an unexpected source shape",
                    "retry after the source payload is corrected",
                    true,
                );
            }
        }
    }

    fn decode_token(
        &mut self,
        token: &str,
        field: &str,
        policy: MissingPolicy,
    ) -> Option<ObservationValue> {
        let normalized = normalize_token(token);
        let (reason, code): (MissingReason, Option<(IssueCode, bool)>) = match normalized.as_str() {
            "unavailable" | "missing" => match policy {
                MissingPolicy::Price => (
                    MissingReason::PriceUnavailable,
                    Some((IssueCode::PriceUnavailable, true)),
                ),
                MissingPolicy::Rate => (
                    MissingReason::RateUnavailable,
                    Some((IssueCode::RateUnavailable, true)),
                ),
                MissingPolicy::Pnl => (
                    MissingReason::TruncatedHistory,
                    Some((IssueCode::PnlTruncated, true)),
                ),
                MissingPolicy::Period => (
                    MissingReason::UnknownPeriod,
                    Some((IssueCode::PeriodUnknown, false)),
                ),
                MissingPolicy::Pending => (
                    MissingReason::PendingVerification,
                    Some((IssueCode::PendingVerification, false)),
                ),
                MissingPolicy::Generic => (
                    MissingReason::Unavailable,
                    Some((IssueCode::MissingConverter, false)),
                ),
            },
            "pending" | "pendingverification" => (
                MissingReason::PendingVerification,
                Some((IssueCode::PendingVerification, false)),
            ),
            "unknown" | "unknownperiod" => (
                MissingReason::UnknownPeriod,
                Some((IssueCode::PeriodUnknown, false)),
            ),
            "truncated" | "truncatedhistory" => (
                MissingReason::TruncatedHistory,
                Some((IssueCode::PnlTruncated, true)),
            ),
            "priceunavailable" => (
                MissingReason::PriceUnavailable,
                Some((IssueCode::PriceUnavailable, true)),
            ),
            "rateunavailable" => (
                MissingReason::RateUnavailable,
                Some((IssueCode::RateUnavailable, true)),
            ),
            "stale" | "staledata" => (MissingReason::Stale, Some((IssueCode::StaleData, true))),
            "streamheld" => (
                MissingReason::StreamHeld,
                Some((IssueCode::StreamHeld, true)),
            ),
            "notapplicable" | "na" => (MissingReason::NotApplicable, None),
            "notcomputed" => (MissingReason::NotComputed, None),
            "fieldabsent" => (MissingReason::FieldAbsent, None),
            "sourcenull" => return Some(ObservationValue::Null),
            _ => return None,
        };
        if let Some((code, retryable)) = code {
            self.push_issue(
                code,
                Some(field),
                "source reported that the requested field is not available",
                if retryable {
                    "retry when the source data is updated"
                } else {
                    "review the source gap before claiming this field"
                },
                retryable,
            );
        }
        Some(ObservationValue::Missing(reason))
    }

    fn push_extra_pairs(
        &mut self,
        field: &str,
        line: Option<AssetLine>,
        pairs: &[(&str, Option<&Json>)],
    ) {
        let mut parts = Vec::new();
        for (name, raw) in pairs {
            if let Some(text) = raw.and_then(raw_scalar) {
                parts.push(format!("{name}={text}"));
            }
        }
        if parts.is_empty() {
            return;
        }
        self.push_text_obs(
            line,
            field,
            ObservationValue::Text(parts.join("; ")),
            Unit::Text,
        );
    }

    fn translate_section_fields(&mut self, record: &Json) {
        match self.ctx.section {
            PortfolioSection::Lending => self.translate_lending(record),
            PortfolioSection::Multiply => self.translate_multiply(record),
            PortfolioSection::Leverage => self.translate_leverage(record),
            PortfolioSection::Earn => self.translate_earn(record),
            PortfolioSection::PrivateCredit => self.translate_private_credit(record),
            PortfolioSection::Liquidity => self.translate_liquidity(record),
            PortfolioSection::Staking => self.translate_staking(record),
            PortfolioSection::WithdrawTickets => self.translate_withdraw_ticket(record),
        }
    }

    fn translate_lending(&mut self, record: &Json) {
        self.push_identifier_from("borrowing.market", record, &["market"]);
        self.push_identifier_from("borrowing.account", record, &["obligation", "account"]);
        self.push_optional_decimal(
            None,
            "borrowing.net_value",
            record,
            &["netValue", "net_value_usd", "netValueUsd", "net_value"],
            Unit::Usd,
            MissingPolicy::Price,
        );
        self.push_optional_decimal(
            None,
            "borrowing.ltv",
            record,
            &["ltv"],
            Unit::Ratio,
            MissingPolicy::Rate,
        );
        self.push_optional_decimal(
            None,
            "borrowing.applicable_yield",
            record,
            &["netApy", "net_apy"],
            Unit::Ratio,
            MissingPolicy::Rate,
        );
        self.push_optional_decimal(
            None,
            "borrowing.apr_apy_rewards",
            record,
            &["farmRewardsApy", "farm_rewards_apy"],
            Unit::Ratio,
            MissingPolicy::Rate,
        );
        self.push_extra_pairs(
            "borrowing.extra_columns",
            None,
            &[
                ("tag", record.get("tag")),
                (
                    "totalDepositValue",
                    record.get_any(&["totalDepositValue", "total_deposit_value"]),
                ),
                (
                    "totalBorrowValue",
                    record.get_any(&["totalBorrowValue", "total_borrow_value"]),
                ),
                ("leverage", record.get_any(&["leverage"])),
                ("baseApy", record.get_any(&["baseApy", "base_apy"])),
                (
                    "assetYieldApy",
                    record.get_any(&["assetYieldApy", "asset_yield_apy"]),
                ),
                ("maxLtv", record.get_any(&["maxLtv", "max_ltv"])),
                (
                    "liquidationLtv",
                    record.get_any(&["liquidationLtv", "liquidation_ltv"]),
                ),
            ],
        );
        self.translate_obligation_tokens(
            record,
            "borrowing.deposit_quantity",
            "borrowing.deposit_usd",
            "borrowing.borrow_quantity",
            "borrowing.borrow_usd",
            "borrowing.extra_columns",
            true,
        );
    }

    fn translate_multiply(&mut self, record: &Json) {
        let market = record.get("market").and_then(Json::as_str);
        let obligation = record
            .get_any(&["obligation", "account"])
            .and_then(Json::as_str);
        if let Some(obligation) = obligation {
            let label = match market {
                Some(market) => format!("{market}:{obligation}"),
                None => obligation.to_string(),
            };
            self.push_text_obs(
                None,
                "multiply.position",
                ObservationValue::Text(label),
                Unit::Identifier,
            );
        }
        self.push_optional_decimal(
            None,
            "multiply.net_value",
            record,
            &["netValue", "net_value_usd", "netValueUsd", "net_value"],
            Unit::Usd,
            MissingPolicy::Price,
        );
        self.push_optional_decimal(
            None,
            "multiply.ltv",
            record,
            &["ltv"],
            Unit::Ratio,
            MissingPolicy::Rate,
        );
        self.push_optional_decimal(
            None,
            "multiply.net_apy",
            record,
            &["netApy", "net_apy"],
            Unit::Ratio,
            MissingPolicy::Rate,
        );
        self.push_optional_decimal(
            None,
            "multiply.leverage",
            record,
            &["leverage"],
            Unit::Ratio,
            MissingPolicy::Rate,
        );
        self.push_optional_decimal(
            None,
            "multiply.pnl",
            record,
            &["pnl", "pnl_usd", "pnlUsd"],
            Unit::Text,
            MissingPolicy::Pnl,
        );
        self.translate_status_field(
            record,
            &["pnl_status", "pnlStatus"],
            "multiply.pnl",
            Unit::Text,
            MissingPolicy::Pnl,
        );
        self.translate_status_field(
            record,
            &["net_apy_status", "netApyStatus", "apy_status", "apyStatus"],
            "multiply.net_apy",
            Unit::Ratio,
            MissingPolicy::Period,
        );
        self.push_extra_pairs(
            "multiply.extra_columns",
            None,
            &[
                ("tag", record.get("tag")),
                ("baseApy", record.get_any(&["baseApy", "base_apy"])),
                (
                    "farmRewardsApy",
                    record.get_any(&["farmRewardsApy", "farm_rewards_apy"]),
                ),
                (
                    "assetYieldApy",
                    record.get_any(&["assetYieldApy", "asset_yield_apy"]),
                ),
                ("maxLtv", record.get_any(&["maxLtv", "max_ltv"])),
                (
                    "liquidationLtv",
                    record.get_any(&["liquidationLtv", "liquidation_ltv"]),
                ),
            ],
        );
        self.translate_obligation_tokens(
            record,
            "borrowing.deposit_quantity",
            "borrowing.deposit_usd",
            "borrowing.borrow_quantity",
            "borrowing.borrow_usd",
            "multiply.extra_columns",
            true,
        );
        self.translate_declared_mints(record, "multiply.extra_columns");
    }

    fn translate_leverage(&mut self, record: &Json) {
        self.push_identifier_from("leverage.obligation", record, &["obligation", "account"]);
        if let Some(raw) = record.get_any(&["classification", "tag", "label"]) {
            self.push_text_field(
                "leverage.classification",
                Some(raw),
                Unit::Text,
                MissingPolicy::Generic,
            );
        }
        self.push_extra_pairs(
            "leverage.extra_columns",
            None,
            &[
                ("market", record.get("market")),
                (
                    "netValue",
                    record.get_any(&["netValue", "net_value_usd", "netValueUsd"]),
                ),
                ("ltv", record.get("ltv")),
                ("netApy", record.get_any(&["netApy", "net_apy"])),
                ("leverage", record.get("leverage")),
                ("baseApy", record.get_any(&["baseApy", "base_apy"])),
                (
                    "farmRewardsApy",
                    record.get_any(&["farmRewardsApy", "farm_rewards_apy"]),
                ),
                (
                    "assetYieldApy",
                    record.get_any(&["assetYieldApy", "asset_yield_apy"]),
                ),
                ("maxLtv", record.get_any(&["maxLtv", "max_ltv"])),
                (
                    "liquidationLtv",
                    record.get_any(&["liquidationLtv", "liquidation_ltv"]),
                ),
            ],
        );
        self.translate_obligation_tokens(
            record,
            "leverage.collateral_quantity",
            "",
            "leverage.debt_quantity",
            "",
            "leverage.extra_columns",
            false,
        );
        self.translate_declared_mints(record, "leverage.extra_columns");
    }

    #[allow(clippy::too_many_arguments)]
    fn translate_obligation_tokens(
        &mut self,
        record: &Json,
        deposit_field: &str,
        deposit_usd_field: &str,
        borrow_field: &str,
        borrow_usd_field: &str,
        extra_field: &str,
        include_usd: bool,
    ) {
        for (key, direction, quantity_field, usd_field) in [
            (
                "deposits",
                Direction::Deposit,
                deposit_field,
                deposit_usd_field,
            ),
            ("borrows", Direction::Borrow, borrow_field, borrow_usd_field),
        ] {
            if let Some(items) = record.get(key).and_then(Json::as_array) {
                for token in items {
                    self.translate_obligation_token(
                        token,
                        direction,
                        quantity_field,
                        usd_field,
                        extra_field,
                        include_usd,
                    );
                }
            }
        }
    }

    fn translate_obligation_token(
        &mut self,
        token: &Json,
        direction: Direction,
        quantity_field: &str,
        usd_field: &str,
        extra_field: &str,
        include_usd: bool,
    ) {
        let mint = token
            .get_any(&["mint", "tokenMint", "token_mint"])
            .and_then(Json::as_str);
        let line = mint.map(|mint| AssetLine {
            direction,
            reserve: token
                .get("reserve")
                .and_then(Json::as_str)
                .map(AccountId::new),
            mint: MintId(mint.to_string()),
        });
        if mint.is_none() {
            self.push_issue(
                IssueCode::MissingUniqueKey,
                Some(quantity_field),
                "asset line lacks a mint identity",
                "retry after the source returns the asset mint",
                true,
            );
        }
        let decimals = token_decimals(token);
        if let Some(amount) = token.get_any(&["amount", "quantity"]) {
            self.push_decimal_value(
                line.clone(),
                quantity_field,
                amount,
                Unit::TokenAmount(decimals),
                MissingPolicy::Generic,
            );
        }
        if include_usd
            && let Some(value) = token.get_any(&["value", "valueUsd", "value_usd", "netValue"])
        {
            self.push_decimal_value(
                line.clone(),
                usd_field,
                value,
                Unit::Usd,
                MissingPolicy::Price,
            );
        }
        self.push_extra_pairs(
            extra_field,
            line,
            &[
                ("mint", token.get_any(&["mint", "tokenMint", "token_mint"])),
                ("symbol", token.get("symbol")),
                (
                    "value",
                    token.get_any(&["value", "valueUsd", "value_usd", "netValue"]),
                ),
                ("price", token.get("price")),
                ("maxLtv", token.get_any(&["maxLtv", "max_ltv"])),
                (
                    "liquidationLtv",
                    token.get_any(&["liquidationLtv", "liquidation_ltv"]),
                ),
                (
                    "borrowFactor",
                    token.get_any(&["borrowFactor", "borrow_factor"]),
                ),
                (
                    "farmRewardsApy",
                    token.get_any(&["farmRewardsApy", "farm_rewards_apy"]),
                ),
            ],
        );
    }

    fn translate_declared_mints(&mut self, record: &Json, extra_field: &str) {
        for (key, direction) in [
            (["depositMint", "deposit_mint"], Direction::Deposit),
            (["borrowMint", "borrow_mint"], Direction::Borrow),
        ] {
            let Some(mint) = record.get_any(&key).and_then(Json::as_str) else {
                continue;
            };
            if mint.trim().is_empty() {
                continue;
            }
            let line = Some(AssetLine {
                direction,
                reserve: None,
                mint: MintId(mint.to_string()),
            });
            self.push_text_obs(
                line,
                extra_field,
                ObservationValue::Text(format!("mint={mint}")),
                Unit::Text,
            );
        }
    }

    fn translate_earn(&mut self, record: &Json) {
        self.push_identifier_from(
            "earn.asset",
            record,
            &["tokenMint", "token_mint", "mint", "asset"],
        );
        let balance = record.get_any(&[
            "amount",
            "balance",
            "balance_token",
            "balanceToken",
            "shares",
        ]);
        if let Some(raw) = balance {
            self.push_decimal_value(
                None,
                "earn.balance_token",
                raw,
                Unit::TokenAmount(record_decimals(record)),
                MissingPolicy::Generic,
            );
        }
        self.push_optional_decimal(
            None,
            "earn.balance_usd",
            record,
            &[
                "netValue",
                "net_value_usd",
                "netValueUsd",
                "balanceUsd",
                "balance_usd",
            ],
            Unit::Usd,
            MissingPolicy::Price,
        );
        if let Some(raw) = record.get_any(&["apy", "apy_ratio", "apyRatio"]) {
            if record.get_any(&["apy_period", "apyPeriod"]).is_some() {
                self.push_decimal_value(None, "earn.apy", raw, Unit::Ratio, MissingPolicy::Rate);
            } else {
                self.push_text_obs(
                    None,
                    "earn.apy",
                    ObservationValue::Missing(MissingReason::UnknownPeriod),
                    Unit::Ratio,
                );
                self.push_issue(
                    IssueCode::PeriodUnknown,
                    Some("earn.apy"),
                    "APY observation period is unknown; period is never defaulted",
                    "confirm the APY period before using this value",
                    false,
                );
            }
        }
        self.translate_status_field(
            record,
            &["apy_period", "apyPeriod"],
            "earn.apy",
            Unit::Ratio,
            MissingPolicy::Period,
        );
        if let Some(raw) = record.get_any(&["total_earned", "totalEarned"]) {
            self.push_text_field(
                "earn.total_earned",
                Some(raw),
                Unit::Text,
                MissingPolicy::Pending,
            );
            self.push_issue(
                IssueCode::PendingVerification,
                Some("earn.total_earned"),
                "Total Earned definition and period are pending verification",
                "confirm the frontend Total Earned definition before claiming parity",
                false,
            );
        }
        let mut extras = vec![
            ("symbol", record.get("symbol")),
            ("name", record.get("name")),
            ("shares", record.get_any(&["shares"])),
            (
                "staked_split",
                record.get_any(&["staked_split", "stakedSplit"]),
            ),
        ];
        if record.get_any(&["amount"]).is_none() {
            extras.push(("amount", record.get_any(&["amount"])));
        }
        self.push_extra_pairs("earn.extra_columns", None, &extras);
    }

    fn translate_private_credit(&mut self, record: &Json) {
        self.push_identifier_from("private_credit.vault", record, &["vault"]);
        if let Some(raw) = record.get_any(&["product_label", "productLabel", "name", "product"]) {
            self.push_text_field(
                "private_credit.product_label",
                Some(raw),
                Unit::Text,
                MissingPolicy::Generic,
            );
        }
        if let Some(raw) = record.get_any(&["shares", "share_quantity", "shareQuantity", "amount"])
        {
            self.push_decimal_value(
                None,
                "private_credit.share_quantity",
                raw,
                Unit::TokenAmount(record_decimals(record)),
                MissingPolicy::Generic,
            );
        }
        self.push_extra_pairs(
            "private_credit.extra_columns",
            None,
            &[
                (
                    "tokenMint",
                    record.get_any(&["tokenMint", "token_mint", "mint"]),
                ),
                ("symbol", record.get("symbol")),
                ("name", record.get("name")),
                ("amount", record.get("amount")),
                (
                    "netValue",
                    record.get_any(&["netValue", "net_value_usd", "netValueUsd"]),
                ),
            ],
        );
    }

    fn translate_liquidity(&mut self, record: &Json) {
        self.push_identifier_from(
            "liquidity.strategy",
            record,
            &["strategy", "strategy_id", "strategyId"],
        );
        self.push_identifier_from("liquidity.share_mint", record, &["share_mint", "shareMint"]);
        self.push_optional_decimal(
            None,
            "liquidity.share_quantity",
            record,
            &["share_quantity", "shareQuantity", "shares"],
            Unit::TokenAmount(record_decimals(record)),
            MissingPolicy::Generic,
        );
        self.push_optional_decimal(
            None,
            "liquidity.net_value",
            record,
            &["netValue", "net_value_usd", "netValueUsd", "net_value"],
            Unit::Usd,
            MissingPolicy::Price,
        );
        for (keys, field, direction) in [
            (
                &["tokenA", "token_a"][..],
                "liquidity.token_a",
                Direction::TokenA,
            ),
            (
                &["tokenB", "token_b"][..],
                "liquidity.token_b",
                Direction::TokenB,
            ),
        ] {
            if let Some(raw) = record.get_any(keys) {
                self.translate_liquidity_token(raw, field, direction);
            }
        }
        self.push_optional_decimal(
            None,
            "liquidity.yield_rate",
            record,
            &["yieldRate", "yield_rate"],
            Unit::Ratio,
            MissingPolicy::Rate,
        );
        self.push_optional_decimal(
            None,
            "liquidity.rewards_apy",
            record,
            &["rewardsApy", "rewards_apy"],
            Unit::Ratio,
            MissingPolicy::Rate,
        );
        self.push_optional_decimal(
            None,
            "liquidity.strategy_pnl",
            record,
            &["strategyPnl", "strategy_pnl", "pnl"],
            Unit::Text,
            MissingPolicy::Pnl,
        );
        self.translate_status_field(
            record,
            &["yield_rate_type", "yieldRateType"],
            "liquidity.yield_rate",
            Unit::Ratio,
            MissingPolicy::Generic,
        );
        self.translate_status_field(
            record,
            &["pnl_status", "pnlStatus"],
            "liquidity.strategy_pnl",
            Unit::Text,
            MissingPolicy::Pnl,
        );
        self.push_extra_pairs(
            "liquidity.extra_columns",
            None,
            &[
                ("symbol", record.get("symbol")),
                ("name", record.get("name")),
                ("apy", record.get("apy")),
            ],
        );
    }

    fn translate_liquidity_token(&mut self, raw: &Json, field: &str, direction: Direction) {
        if let Some(text) = raw.as_str() {
            if let Some(decoded) = self.decode_token(text, field, MissingPolicy::Generic) {
                self.push_text_obs(None, field, decoded, Unit::Text);
            } else {
                self.push_text_obs(
                    None,
                    field,
                    ObservationValue::Text(text.to_string()),
                    Unit::Text,
                );
            }
            return;
        }
        if !matches!(raw, Json::Object(_)) {
            return;
        }
        let mint = raw
            .get_any(&["mint", "tokenMint", "token_mint"])
            .and_then(Json::as_str);
        let line = mint.map(|mint| AssetLine {
            direction,
            reserve: raw
                .get("reserve")
                .and_then(Json::as_str)
                .map(AccountId::new),
            mint: MintId(mint.to_string()),
        });
        if let Some(amount) = raw.get_any(&["amount", "quantity"]) {
            self.push_decimal_value(
                line.clone(),
                field,
                amount,
                Unit::TokenAmount(json_decimals(raw)),
                MissingPolicy::Generic,
            );
        }
        self.push_extra_pairs(
            "liquidity.extra_columns",
            line,
            &[
                ("mint", raw.get_any(&["mint", "tokenMint", "token_mint"])),
                ("symbol", raw.get("symbol")),
                ("value", raw.get_any(&["value", "valueUsd", "value_usd"])),
                ("price", raw.get("price")),
            ],
        );
    }

    fn translate_staking(&mut self, record: &Json) {
        self.push_identifier_from("staking.farm", record, &["farm"]);
        self.push_identifier_from("staking.mint", record, &["mint", "tokenMint", "token_mint"]);
        if let Some(raw) = record.get_any(&["sub_account", "subAccount"]) {
            self.push_identifier_field("staking.sub_account", Some(raw));
        }
        self.push_optional_decimal(
            None,
            "staking.staked_quantity",
            record,
            &["amount", "staked", "staked_quantity", "stakedQuantity"],
            Unit::TokenAmount(record_decimals(record)),
            MissingPolicy::Generic,
        );
        self.push_extra_pairs(
            "staking.extra_columns",
            None,
            &[
                ("symbol", record.get("symbol")),
                ("value", record.get_any(&["value", "valueUsd", "value_usd"])),
                ("price", record.get("price")),
            ],
        );
    }

    fn translate_withdraw_ticket(&mut self, record: &Json) {
        self.push_identifier_from(
            "withdraw_ticket.ticket_id",
            record,
            &["ticket", "ticket_id", "ticketId"],
        );
        let reserve_raw = record.get("reserve");
        let reserve = reserve_raw
            .and_then(Json::as_str)
            .filter(|value| !value.trim().is_empty())
            .map(AccountId::new);
        self.push_identifier_field("withdraw_ticket.reserve", reserve_raw);

        let token_mint = record
            .get_any(&["tokenMint", "token_mint", "mint"])
            .and_then(Json::as_str)
            .filter(|value| !value.trim().is_empty());
        let ticket_line = token_mint.map(|mint| AssetLine {
            direction: Direction::Ticket,
            reserve: reserve.clone(),
            mint: MintId(mint.to_string()),
        });

        if let Some(raw) = record.get_any(&["collateralAmount", "collateral_amount"]) {
            self.push_decimal_value(
                ticket_line.clone(),
                "withdraw_ticket.remaining_shares",
                raw,
                Unit::TokenAmount(record_decimals(record)),
                MissingPolicy::Generic,
            );
        }
        if let Some(raw) = record.get_any(&["amount", "underlying", "underlying_quantity"]) {
            self.push_decimal_value(
                ticket_line.clone(),
                "withdraw_ticket.underlying_quantity",
                raw,
                Unit::TokenAmount(record_decimals(record)),
                MissingPolicy::Rate,
            );
        }

        let unlinked_flag = record
            .get_any(&["unlinked", "is_unlinked", "isUnlinked"])
            .and_then(Json::as_bool)
            .unwrap_or(false);
        let vault_raw = record.get("vault");
        let vault = vault_raw
            .and_then(Json::as_str)
            .filter(|value| !value.trim().is_empty());
        if let Some(vault) = vault {
            self.push_text_obs(
                None,
                "withdraw_ticket.vault_or_unlinked",
                ObservationValue::Text(vault.to_string()),
                Unit::Identifier,
            );
        } else if unlinked_flag {
            self.push_text_obs(
                None,
                "withdraw_ticket.vault_or_unlinked",
                ObservationValue::Text("unlinked".to_string()),
                Unit::Identifier,
            );
        } else {
            self.push_text_obs(
                None,
                "withdraw_ticket.vault_or_unlinked",
                ObservationValue::Missing(MissingReason::FieldAbsent),
                Unit::Identifier,
            );
        }
        if unlinked_flag || (vault.is_none() && reserve.is_none()) {
            self.push_issue(
                IssueCode::WithdrawTicketUnlinked,
                Some("withdraw_ticket.vault_or_unlinked"),
                "withdraw ticket is not linked to a vault or reserve; unlinked does not mean nonexistent",
                "verify the ticket association before hiding or merging it",
                false,
            );
        }

        let invalid_raw = record.get_any(&["invalid", "invalid_flag", "invalidFlag"]);
        let expired_raw = record.get_any(&["expired", "is_expired", "isExpired"]);
        let invalid_flag = invalid_raw.or(expired_raw);
        self.push_bool_field("withdraw_ticket.invalid_flag", invalid_flag, Unit::Boolean);
        let invalid = invalid_flag.and_then(Json::as_bool).unwrap_or(false);
        if invalid {
            self.push_issue(
                IssueCode::WithdrawTicketExpired,
                Some("withdraw_ticket.invalid_flag"),
                "source flagged the withdrawal ticket invalid or expired; ticket fields preserved",
                "review the flagged ticket with the source before treating it as absent",
                false,
            );
        }

        self.push_extra_pairs(
            "withdraw_ticket.extra_columns",
            ticket_line,
            &[
                (
                    "tokenMint",
                    record.get_any(&["tokenMint", "token_mint", "mint"]),
                ),
                (
                    "product",
                    record.get_any(&["product", "productLabel", "productName"]),
                ),
                (
                    "netValue",
                    record.get_any(&["netValue", "value", "valueUsd"]),
                ),
                ("apy", record.get("apy")),
                ("createdOn", record.get_any(&["createdOn", "created_on"])),
            ],
        );
    }

    fn translate_status_field(
        &mut self,
        record: &Json,
        keys: &[&str],
        field: &str,
        unit: Unit,
        policy: MissingPolicy,
    ) {
        let Some(raw) = record.get_any(keys) else {
            return;
        };
        let Some(status) = raw.as_str() else {
            return;
        };
        let normalized = normalize_token(status);
        if matches!(
            normalized.as_str(),
            "complete"
                | "ok"
                | "available"
                | "verified"
                | "alltime"
                | "sinceinception"
                | "7d"
                | "30d"
                | "sevendays"
                | "thirtydays"
                | "1d"
                | "daily"
                | "weekly"
        ) {
            return;
        }
        if let Some(decoded) = self.decode_token(status, field, policy) {
            self.push_text_obs(None, field, decoded, unit);
        } else {
            self.push_text_obs(
                None,
                field,
                ObservationValue::Missing(MissingReason::Unavailable),
                unit,
            );
            self.push_issue(
                IssueCode::DecodeFailure,
                Some(field),
                "unrecognized source quality status",
                "review the source status before using this field",
                true,
            );
        }
    }
}

fn raw_scalar(raw: &Json) -> Option<String> {
    match raw {
        Json::Null => Some("null".to_string()),
        Json::String(text) => Some(text.clone()),
        Json::Number(text) => Some(text.clone()),
        Json::Bool(value) => Some(value.to_string()),
        _ => None,
    }
}

fn normalize_token(text: &str) -> String {
    text.chars()
        .filter(|ch| !matches!(ch, '_' | '-' | ' ' | '.'))
        .flat_map(|ch| ch.to_lowercase())
        .collect()
}

fn record_decimals(record: &Json) -> u8 {
    record
        .get_any(&["decimals", "mint_decimals", "mintDecimals"])
        .and_then(Json::as_u64)
        .and_then(|value| u8::try_from(value).ok())
        .unwrap_or(0)
}

fn json_decimals(record: &Json) -> u8 {
    record_decimals(record)
}

fn token_decimals(token: &Json) -> u8 {
    record_decimals(token)
}

pub(crate) fn portfolio_source(locator: &str) -> SourceRef {
    SourceRef {
        origin: SourceOrigin::PortfolioApi,
        locator: locator.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_normalization_is_punctuation_insensitive() {
        assert_eq!(normalize_token("truncatedHistory"), "truncatedhistory");
        assert_eq!(normalize_token("unknown_period"), "unknownperiod");
        assert_eq!(normalize_token("price-unavailable"), "priceunavailable");
    }

    #[test]
    fn iso8601_timestamp_parses_to_utc_millis() {
        assert_eq!(
            parse_iso8601("1970-01-01T00:00:00.000Z"),
            Some(Timestamp::from_millis(0))
        );
        assert_eq!(
            parse_iso8601("2026-12-18T15:45:22.341Z"),
            Some(Timestamp::from_millis(1_797_608_722_341))
        );
        assert_eq!(
            parse_iso8601("2026-12-18T23:45:22.341+08:00"),
            Some(Timestamp::from_millis(1_797_608_722_341))
        );
        assert_eq!(parse_iso8601("not-a-timestamp"), None);
        assert_eq!(parse_iso8601("2026-13-18T15:45:22.341Z"), None);
    }
}
