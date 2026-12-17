//! Translation from the public portfolio HTTP wire shape into shared evidence
//! types. Field names, camelCase/snake_case aliases and provider error codes
//! are handled here and never cross the plugin boundary.

use kamino_agent_data::shapes::*;

use super::json::{self, Json};

const KNOWN_SECTIONS: &[PortfolioSection] = PortfolioSection::ALL;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WireFailure {
    Timeout,
    LimitReached,
    Rejected,
    Unsupported,
    SourceFailed,
    DecodeFailure,
}

impl WireFailure {
    pub(crate) fn issue_code(self) -> IssueCode {
        match self {
            WireFailure::Timeout => IssueCode::Timeout,
            WireFailure::LimitReached => IssueCode::LimitReached,
            WireFailure::Rejected => IssueCode::SourceRejected,
            WireFailure::Unsupported => IssueCode::UnsupportedNetwork,
            WireFailure::SourceFailed | WireFailure::DecodeFailure => IssueCode::SourceFailed,
        }
    }

    pub(crate) fn stop_reason(self) -> kamino_agent_data::contracts::StopReason {
        match self {
            WireFailure::Timeout => kamino_agent_data::contracts::StopReason::Timeout,
            WireFailure::LimitReached => kamino_agent_data::contracts::StopReason::LimitReached,
            WireFailure::Rejected => kamino_agent_data::contracts::StopReason::Rejected,
            WireFailure::Unsupported => kamino_agent_data::contracts::StopReason::Unsupported,
            WireFailure::SourceFailed | WireFailure::DecodeFailure => {
                kamino_agent_data::contracts::StopReason::SourceFailed
            }
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct ParsedSection {
    pub(crate) indexed: Option<bool>,
    pub(crate) applied_slot: Option<Slot>,
    pub(crate) min_slot: Option<Slot>,
    pub(crate) price_updated_at: Option<Timestamp>,
    pub(crate) equity_updated_at: Option<Timestamp>,
    pub(crate) stream_held: bool,
    pub(crate) has_next_page: bool,
    pub(crate) next_cursor: Option<String>,
    pub(crate) records: Vec<Json>,
    pub(crate) explicit_failure: Option<WireFailure>,
    pub(crate) price_available: Option<bool>,
    pub(crate) rate_available: Option<bool>,
}

#[derive(Debug, Clone)]
pub(crate) struct UnknownProductEntry {
    pub(crate) name: Option<String>,
    pub(crate) id: Option<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct ParsedResponse {
    pub(crate) section: Option<ParsedSection>,
    pub(crate) wallet: Option<String>,
    pub(crate) unknown_products: Vec<UnknownProductEntry>,
    pub(crate) unknown_sections: Vec<(String, Vec<Json>)>,
}

pub(crate) fn parse_response(
    body: &str,
    requested: PortfolioSection,
) -> Result<ParsedResponse, ()> {
    let root = json::parse(body).map_err(|_| ())?;
    if !matches!(root, Json::Object(_)) {
        return Err(());
    }
    let root_failure = failure_from_json(&root);
    let wallet = root
        .get("wallet")
        .and_then(Json::as_str)
        .map(str::to_string);
    let unknown_products = extract_unknown_products(&root);
    let mut unknown_sections = Vec::new();
    let mut section = None;

    if let Some(sections) = root.get("sections") {
        let entries = sections.as_array().ok_or(())?;
        for entry in entries {
            match entry.get("section").and_then(Json::as_str) {
                Some(name) if name == requested.as_str() => {
                    section = Some(parse_section(entry));
                }
                Some(name) if KNOWN_SECTIONS.iter().any(|s| s.as_str() == name) => {}
                Some(name) => {
                    let records = entry
                        .get("records")
                        .and_then(Json::as_array)
                        .map(|items| items.to_vec())
                        .unwrap_or_else(|| vec![entry.clone()]);
                    unknown_sections.push((name.to_string(), records));
                }
                None => {}
            }
        }
    } else if let Some(name) = root.get("section").and_then(Json::as_str) {
        if name == requested.as_str() {
            section = Some(parse_section(&root));
        } else if KNOWN_SECTIONS.iter().any(|s| s.as_str() == name) {
            // A response for another known section does not satisfy this request.
        } else {
            let records = root
                .get("records")
                .and_then(Json::as_array)
                .map(|items| items.to_vec())
                .unwrap_or_else(|| vec![root.clone()]);
            unknown_sections.push((name.to_string(), records));
        }
    } else {
        section = Some(parse_section(&root));
    }

    if let Some(parsed) = section.as_mut()
        && parsed.explicit_failure.is_none()
    {
        parsed.explicit_failure = root_failure;
    }

    Ok(ParsedResponse {
        section,
        wallet,
        unknown_products,
        unknown_sections,
    })
}

fn parse_section(entry: &Json) -> ParsedSection {
    let indexed = entry.get("indexed").and_then(Json::as_bool);
    let applied_slot = entry
        .get_any(&["appliedSlot", "applied_slot"])
        .and_then(Json::as_u64)
        .map(Slot);
    let min_slot = entry
        .get_any(&["minSlot", "min_slot"])
        .and_then(Json::as_u64)
        .map(Slot);
    let price_updated_at = entry
        .get_any(&["priceUpdatedAt", "price_updated_at"])
        .and_then(Json::as_i64)
        .map(Timestamp::from_millis);
    let equity_updated_at = entry
        .get_any(&["equityUpdatedAt", "equity_updated_at"])
        .and_then(Json::as_i64)
        .map(Timestamp::from_millis);
    let stream_held = entry
        .get_any(&["streamHeld", "stream_held"])
        .and_then(Json::as_bool)
        .unwrap_or(false);
    let has_next_page = entry
        .get_any(&["hasNextPage", "has_next_page"])
        .and_then(Json::as_bool)
        .unwrap_or(false);
    let next_cursor = entry
        .get_any(&["nextCursor", "next_cursor"])
        .and_then(Json::as_str)
        .map(str::to_string);
    let records = entry
        .get("records")
        .and_then(Json::as_array)
        .map(|items| items.to_vec())
        .unwrap_or_default();
    let explicit_failure = failure_from_json(entry);
    let price_available = entry
        .get_any(&["priceAvailable", "price_available"])
        .and_then(Json::as_bool);
    let rate_available = entry
        .get_any(&["rateAvailable", "rate_available"])
        .and_then(Json::as_bool);

    ParsedSection {
        indexed,
        applied_slot,
        min_slot,
        price_updated_at,
        equity_updated_at,
        stream_held,
        has_next_page,
        next_cursor,
        records,
        explicit_failure,
        price_available,
        rate_available,
    }
}

fn failure_from_json(value: &Json) -> Option<WireFailure> {
    if let Some(status) = value.get("status").and_then(Json::as_str) {
        let normalized = normalize_token(status);
        if matches!(
            normalized.as_str(),
            "failed" | "error" | "failure" | "rejected" | "timeout"
        ) {
            return Some(map_failure_text(status, value));
        }
    }
    if value.get("success").and_then(Json::as_bool) == Some(false) {
        return Some(map_failure_text("", value));
    }
    if let Some(error) = value.get("error")
        && error.non_empty()
    {
        return Some(map_failure_text(&error_text(error), value));
    }
    for key in ["errorCode", "error_code"] {
        if let Some(code) = value.get(key)
            && code.non_empty()
        {
            return Some(map_failure_text(
                &code.scalar_text().unwrap_or_default(),
                value,
            ));
        }
    }
    None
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

fn map_failure_text(text: &str, value: &Json) -> WireFailure {
    let mut haystack = normalize_token(text);
    if let Some(code) = value
        .get_any(&["errorCode", "error_code", "code"])
        .and_then(Json::scalar_text)
    {
        haystack.push(' ');
        haystack.push_str(&normalize_token(&code));
    }
    if haystack.contains("timeout") || haystack.contains("timedout") || haystack.contains("504") {
        WireFailure::Timeout
    } else if haystack.contains("ratelimit")
        || haystack.contains("toomany")
        || haystack.contains("limit")
        || haystack.contains("429")
    {
        WireFailure::LimitReached
    } else if haystack.contains("reject")
        || haystack.contains("forbidden")
        || haystack.contains("unauthor")
        || haystack.contains("403")
        || haystack.contains("401")
    {
        WireFailure::Rejected
    } else if haystack.contains("unsupported") || haystack.contains("network") {
        WireFailure::Unsupported
    } else if haystack.contains("decode")
        || haystack.contains("parse")
        || haystack.contains("malformed")
    {
        WireFailure::DecodeFailure
    } else {
        WireFailure::SourceFailed
    }
}

fn extract_unknown_products(root: &Json) -> Vec<UnknownProductEntry> {
    let mut out = Vec::new();
    for key in ["unknownProducts", "unknown_products"] {
        let Some(items) = root.get(key).and_then(Json::as_array) else {
            continue;
        };
        for item in items {
            let name = item
                .get_any(&["name", "product_name", "productName", "label"])
                .and_then(Json::as_str)
                .map(str::to_string);
            let id = item
                .get_any(&["id", "product_id", "productId", "address"])
                .and_then(Json::as_str)
                .map(str::to_string);
            out.push(UnknownProductEntry { name, id });
        }
    }
    out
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
    let kind = record.get_any(&["kind", "type"]).and_then(Json::as_str);
    if let Some(kind) = kind
        && matches!(
            normalize_token(kind).as_str(),
            "unknownproduct" | "unrecognizedproduct" | "omni"
        )
    {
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
                    product_label: string(&["product_label", "productLabel"]),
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
            let mint = string(&["mint"]);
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

    fn push_identifier(&mut self, field: &str, value: &str) {
        self.push_text_obs(
            None,
            field,
            ObservationValue::Text(value.to_string()),
            Unit::Identifier,
        );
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

    fn push_decimal_line(
        &mut self,
        line: Option<AssetLine>,
        field: &str,
        raw: Option<&Json>,
        unit: Unit,
        policy: MissingPolicy,
    ) {
        match raw {
            None => self.push_text_obs(
                line,
                field,
                ObservationValue::Missing(MissingReason::FieldAbsent),
                unit,
            ),
            Some(value) => self.push_decimal_value(line, field, value, unit, policy),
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
        if let Some(market) = record.get("market").and_then(Json::as_str) {
            self.push_identifier("borrowing.market", market);
        }
        if let Some(obligation) = record
            .get_any(&["obligation", "account"])
            .and_then(Json::as_str)
        {
            self.push_identifier("borrowing.account", obligation);
        }
        if let Some(lines) = record.get("lines").and_then(Json::as_array) {
            for line in lines {
                self.translate_obligation_line(line, false);
            }
        } else if record.get_any(&["side", "direction"]).is_some() {
            self.translate_obligation_line(record, false);
        }
        if let Some(raw) = record.get_any(&["net_value_usd", "netValueUsd", "net_value"]) {
            self.push_decimal_value(
                None,
                "borrowing.net_value",
                raw,
                Unit::Usd,
                MissingPolicy::Price,
            );
        }
        if let Some(raw) = record.get("ltv") {
            self.push_decimal_value(None, "borrowing.ltv", raw, Unit::Ratio, MissingPolicy::Rate);
        }
        if let Some(raw) = record.get_any(&["deposit_usd", "depositUsd"]) {
            self.push_decimal_value(
                None,
                "borrowing.deposit_usd",
                raw,
                Unit::Usd,
                MissingPolicy::Price,
            );
        }
        if let Some(raw) = record.get_any(&["borrow_usd", "borrowUsd"]) {
            self.push_decimal_value(
                None,
                "borrowing.borrow_usd",
                raw,
                Unit::Usd,
                MissingPolicy::Price,
            );
        }
        if let Some(raw) =
            record.get_any(&["applicable_yield", "applicableYield", "net_apy", "netApy"])
        {
            self.push_decimal_value(
                None,
                "borrowing.applicable_yield",
                raw,
                Unit::Ratio,
                MissingPolicy::Rate,
            );
        }
        self.translate_status_field(
            record,
            &[
                "obligation_pnl_status",
                "obligationPnlStatus",
                "pnl_status",
                "pnlStatus",
            ],
            "borrowing.applicable_yield",
            Unit::Ratio,
            MissingPolicy::Pnl,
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
        if let Some(raw) =
            record.get_any(&["net_value_usd", "netValueUsd", "net_value", "netValue"])
        {
            self.push_decimal_value(
                None,
                "multiply.net_value",
                raw,
                Unit::Usd,
                MissingPolicy::Price,
            );
        }
        if let Some(raw) = record.get("ltv") {
            self.push_decimal_value(None, "multiply.ltv", raw, Unit::Ratio, MissingPolicy::Rate);
        }
        if let Some(raw) = record.get_any(&["net_apy", "netApy"]) {
            self.push_decimal_value(
                None,
                "multiply.net_apy",
                raw,
                Unit::Ratio,
                MissingPolicy::Rate,
            );
        }
        self.translate_status_field(
            record,
            &["pnl_status", "pnlStatus"],
            "multiply.pnl",
            Unit::Text,
            MissingPolicy::Pnl,
        );
        if let Some(raw) = record.get_any(&["pnl", "pnl_usd", "pnlUsd"]) {
            self.push_decimal_value(None, "multiply.pnl", raw, Unit::Text, MissingPolicy::Pnl);
        }
        self.translate_status_field(
            record,
            &["net_apy_status", "netApyStatus", "apy_status", "apyStatus"],
            "multiply.net_apy",
            Unit::Ratio,
            MissingPolicy::Period,
        );
        if let Some(raw) = record.get("leverage") {
            self.push_text_field(
                "multiply.leverage",
                Some(raw),
                Unit::Text,
                MissingPolicy::Generic,
            );
        }
        if let Some(lines) = record.get("lines").and_then(Json::as_array) {
            for line in lines {
                self.translate_obligation_line(line, true);
            }
        }
    }

    fn translate_leverage(&mut self, record: &Json) {
        if let Some(obligation) = record
            .get_any(&["obligation", "account"])
            .and_then(Json::as_str)
        {
            self.push_identifier("leverage.obligation", obligation);
        }
        if let Some(raw) = record.get_any(&["classification", "label"]) {
            self.push_text_field(
                "leverage.classification",
                Some(raw),
                Unit::Text,
                MissingPolicy::Generic,
            );
        }
        if let Some(collateral) = record.get("collateral") {
            self.translate_leverage_side(
                collateral,
                Direction::Deposit,
                "leverage.collateral_quantity",
            );
        }
        if let Some(debt) = record.get("debt") {
            self.translate_leverage_side(debt, Direction::Borrow, "leverage.debt_quantity");
        }
        if let Some(raw) = record.get_any(&["collateral_quantity", "collateralQuantity"]) {
            self.push_decimal_value(
                None,
                "leverage.collateral_quantity",
                raw,
                Unit::TokenAmount(record_decimals(record)),
                MissingPolicy::Generic,
            );
        }
        if let Some(raw) = record.get_any(&["debt_quantity", "debtQuantity"]) {
            self.push_decimal_value(
                None,
                "leverage.debt_quantity",
                raw,
                Unit::TokenAmount(record_decimals(record)),
                MissingPolicy::Generic,
            );
        }
        if let Some(lines) = record.get("lines").and_then(Json::as_array) {
            for line in lines {
                self.translate_obligation_line(line, true);
            }
        }
    }

    fn translate_leverage_side(&mut self, value: &Json, direction: Direction, field: &str) {
        match value {
            Json::Array(items) => {
                for item in items {
                    if let Some(text) = item.as_str() {
                        self.push_text_obs(
                            None,
                            field,
                            ObservationValue::Text(text.to_string()),
                            Unit::Text,
                        );
                    } else if matches!(item, Json::Object(_)) {
                        self.translate_obligation_line_with(item, direction, field);
                    }
                }
            }
            Json::String(text) => {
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
            }
            Json::Null => self.push_text_obs(None, field, ObservationValue::Null, Unit::Text),
            other => self.push_decimal_value(
                None,
                field,
                other,
                Unit::TokenAmount(record_decimals(&Json::Null)),
                MissingPolicy::Generic,
            ),
        }
    }

    fn translate_earn(&mut self, record: &Json) {
        if let Some(raw) = record.get_any(&["mint", "asset"]) {
            self.push_identifier_field("earn.asset", Some(raw));
        }
        if let Some(raw) = record.get_any(&["balance", "balance_token", "balanceToken"]) {
            self.push_decimal_value(
                None,
                "earn.balance_token",
                raw,
                Unit::TokenAmount(record_decimals(record)),
                MissingPolicy::Generic,
            );
        }
        if let Some(raw) = record.get_any(&["balance_usd", "balanceUsd"]) {
            self.push_decimal_value(
                None,
                "earn.balance_usd",
                raw,
                Unit::Usd,
                MissingPolicy::Price,
            );
        }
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
        if let Some(raw) = record.get_any(&["staked_split", "stakedSplit"]) {
            self.push_text_field(
                "earn.staked_split",
                Some(raw),
                Unit::Text,
                MissingPolicy::Generic,
            );
        }
    }

    fn translate_private_credit(&mut self, record: &Json) {
        if let Some(raw) = record.get_any(&["vault"]) {
            self.push_identifier_field("private_credit.vault", Some(raw));
        }
        if let Some(raw) = record.get_any(&["product_label", "productLabel"]) {
            self.push_text_field(
                "private_credit.product_label",
                Some(raw),
                Unit::Text,
                MissingPolicy::Generic,
            );
        }
        if let Some(raw) = record.get_any(&["shares", "share_quantity", "shareQuantity"]) {
            self.push_decimal_value(
                None,
                "private_credit.share_quantity",
                raw,
                Unit::TokenAmount(record_decimals(record)),
                MissingPolicy::Generic,
            );
        }
    }

    fn translate_liquidity(&mut self, record: &Json) {
        if let Some(raw) = record.get_any(&["strategy", "strategy_id", "strategyId"]) {
            self.push_identifier_field("liquidity.strategy", Some(raw));
        }
        if let Some(raw) = record.get_any(&["share_mint", "shareMint"]) {
            self.push_identifier_field("liquidity.share_mint", Some(raw));
        }
        if let Some(raw) = record.get_any(&["share_quantity", "shareQuantity", "shares"]) {
            self.push_decimal_value(
                None,
                "liquidity.share_quantity",
                raw,
                Unit::TokenAmount(record_decimals(record)),
                MissingPolicy::Generic,
            );
        }
        for (keys, field, direction) in [
            (
                &["token_a", "tokenA"][..],
                "liquidity.token_a",
                Direction::TokenA,
            ),
            (
                &["token_b", "tokenB"][..],
                "liquidity.token_b",
                Direction::TokenB,
            ),
        ] {
            if let Some(raw) = record.get_any(keys) {
                self.translate_liquidity_token(raw, field, direction);
            }
        }
        if let Some(raw) = record.get_any(&["net_value", "net_value_usd", "netValueUsd"]) {
            self.push_decimal_value(
                None,
                "liquidity.net_value",
                raw,
                Unit::Usd,
                MissingPolicy::Price,
            );
        }
        self.translate_status_field(
            record,
            &["yield_rate_type", "yieldRateType"],
            "liquidity.yield_rate",
            Unit::Ratio,
            MissingPolicy::Generic,
        );
        if let Some(raw) = record.get_any(&["yield_rate", "yieldRate"]) {
            self.push_decimal_value(
                None,
                "liquidity.yield_rate",
                raw,
                Unit::Ratio,
                MissingPolicy::Rate,
            );
        }
        if let Some(raw) = record.get_any(&["strategy_pnl", "strategyPnl", "pnl"]) {
            self.push_text_field(
                "liquidity.strategy_pnl",
                Some(raw),
                Unit::Text,
                MissingPolicy::Pnl,
            );
        }
        self.translate_status_field(
            record,
            &["pnl_status", "pnlStatus"],
            "liquidity.strategy_pnl",
            Unit::Text,
            MissingPolicy::Pnl,
        );
        if let Some(raw) = record.get_any(&["rewards_apy", "rewardsApy"]) {
            self.push_decimal_value(
                None,
                "liquidity.rewards_apy",
                raw,
                Unit::Ratio,
                MissingPolicy::Rate,
            );
        }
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
        if matches!(raw, Json::Object(_)) {
            let amount = raw.get("amount");
            let mint = raw.get("mint").and_then(Json::as_str);
            let line = mint.map(|mint| AssetLine {
                direction,
                reserve: raw
                    .get("reserve")
                    .and_then(Json::as_str)
                    .map(AccountId::new),
                mint: MintId(mint.to_string()),
            });
            if let Some(amount) = amount {
                self.push_decimal_value(
                    line,
                    field,
                    amount,
                    Unit::TokenAmount(json_decimals(raw)),
                    MissingPolicy::Generic,
                );
            }
        }
    }

    fn translate_staking(&mut self, record: &Json) {
        if let Some(raw) = record.get("farm") {
            self.push_identifier_field("staking.farm", Some(raw));
        }
        if let Some(raw) = record.get("mint") {
            self.push_identifier_field("staking.mint", Some(raw));
        }
        if let Some(raw) = record.get_any(&["sub_account", "subAccount"]) {
            self.push_identifier_field("staking.sub_account", Some(raw));
        } else {
            self.push_text_obs(
                None,
                "staking.sub_account",
                ObservationValue::Missing(MissingReason::FieldAbsent),
                Unit::Identifier,
            );
        }
        if let Some(raw) = record.get_any(&["staked", "staked_quantity", "stakedQuantity"]) {
            self.push_decimal_value(
                None,
                "staking.staked_quantity",
                raw,
                Unit::TokenAmount(record_decimals(record)),
                MissingPolicy::Generic,
            );
        }
    }

    fn translate_withdraw_ticket(&mut self, record: &Json) {
        if let Some(raw) = record.get_any(&["ticket", "ticket_id", "ticketId"]) {
            self.push_identifier_field("withdraw_ticket.ticket_id", Some(raw));
        }
        if let Some(raw) = record.get_any(&[
            "remaining_certificate",
            "remainingCertificate",
            "remaining_shares",
            "remainingShares",
        ]) {
            self.push_decimal_value(
                None,
                "withdraw_ticket.remaining_shares",
                raw,
                Unit::TokenAmount(record_decimals(record)),
                MissingPolicy::Generic,
            );
        }
        if let Some(raw) =
            record.get_any(&["underlying", "underlying_quantity", "underlyingQuantity"])
        {
            self.push_decimal_value(
                None,
                "withdraw_ticket.underlying_quantity",
                raw,
                Unit::TokenAmount(record_decimals(record)),
                MissingPolicy::Rate,
            );
        }
        if let Some(raw) = record.get("reserve") {
            self.push_identifier_field("withdraw_ticket.reserve", Some(raw));
        }
        let unlinked = record
            .get_any(&["unlinked", "is_unlinked", "isUnlinked"])
            .and_then(Json::as_bool)
            .unwrap_or(false);
        let vault_raw = record.get("vault");
        let vault = vault_raw.and_then(Json::as_str);
        if let Some(vault) = vault {
            self.push_text_obs(
                None,
                "withdraw_ticket.vault_or_unlinked",
                ObservationValue::Text(vault.to_string()),
                Unit::Identifier,
            );
        } else if unlinked {
            self.push_text_obs(
                None,
                "withdraw_ticket.vault_or_unlinked",
                ObservationValue::Text("unlinked".to_string()),
                Unit::Text,
            );
        } else {
            self.push_text_obs(
                None,
                "withdraw_ticket.vault_or_unlinked",
                ObservationValue::Missing(MissingReason::FieldAbsent),
                Unit::Identifier,
            );
        }
        if unlinked || (vault_raw.is_none() && record.get("reserve").is_none_or(Json::is_null)) {
            self.push_issue(
                IssueCode::WithdrawTicketUnlinked,
                Some("withdraw_ticket.vault_or_unlinked"),
                "withdraw ticket is not linked to a vault or reserve; unlinked does not mean nonexistent",
                "verify the ticket association before hiding or merging it",
                false,
            );
        }
        if let Some(raw) = record.get_any(&["invalid", "invalid_flag", "invalidFlag"]) {
            self.push_bool_field("withdraw_ticket.invalid_flag", Some(raw), Unit::Boolean);
        } else {
            self.push_text_obs(
                None,
                "withdraw_ticket.invalid_flag",
                ObservationValue::Missing(MissingReason::FieldAbsent),
                Unit::Boolean,
            );
        }
        let invalid = record
            .get_any(&["invalid", "invalid_flag", "invalidFlag"])
            .and_then(Json::as_bool)
            .unwrap_or(false);
        if invalid {
            self.push_issue(
                IssueCode::WithdrawTicketExpired,
                Some("withdraw_ticket.invalid_flag"),
                "source flagged the withdrawal ticket invalid or expired; ticket fields preserved",
                "review the flagged ticket with the source before treating it as absent",
                false,
            );
        }
    }

    fn translate_obligation_line(&mut self, line_value: &Json, _multiply: bool) {
        let direction = line_value
            .get_any(&["direction", "side"])
            .and_then(Json::as_str)
            .map(parse_direction)
            .unwrap_or(Direction::Deposit);
        let field = match direction {
            Direction::Borrow => "borrowing.borrow_quantity",
            _ => "borrowing.deposit_quantity",
        };
        if !matches!(
            self.ctx.section,
            PortfolioSection::Lending | PortfolioSection::Multiply | PortfolioSection::Leverage
        ) {
            return;
        }
        self.translate_obligation_line_with(line_value, direction, field);
    }

    fn translate_obligation_line_with(
        &mut self,
        line_value: &Json,
        direction: Direction,
        field: &str,
    ) {
        let mint = line_value.get("mint").and_then(Json::as_str);
        let line = mint.map(|mint| AssetLine {
            direction,
            reserve: line_value
                .get("reserve")
                .and_then(Json::as_str)
                .map(AccountId::new),
            mint: MintId(mint.to_string()),
        });
        if mint.is_none() {
            self.push_issue(
                IssueCode::MissingUniqueKey,
                Some(field),
                "asset line lacks a mint identity",
                "retry after the source returns the asset mint",
                true,
            );
        }
        let amount = line_value.get("amount");
        let decimals = json_decimals(line_value);
        self.push_decimal_line(
            line,
            field,
            amount,
            Unit::TokenAmount(decimals),
            MissingPolicy::Generic,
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

fn normalize_token(text: &str) -> String {
    text.chars()
        .filter(|ch| !matches!(ch, '_' | '-' | ' ' | '.'))
        .flat_map(|ch| ch.to_lowercase())
        .collect()
}

fn parse_direction(text: &str) -> Direction {
    match normalize_token(text).as_str() {
        "borrow" | "debt" | "borrowed" => Direction::Borrow,
        "share" | "shares" => Direction::Share,
        "tokena" | "a" => Direction::TokenA,
        "tokenb" | "b" => Direction::TokenB,
        "staked" => Direction::Staked,
        "unstaked" => Direction::Unstaked,
        "reward" => Direction::Reward,
        "ticket" => Direction::Ticket,
        _ => Direction::Deposit,
    }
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
}
