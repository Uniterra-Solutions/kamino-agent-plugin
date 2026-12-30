//! Metrics supplement read: field facts, pricing basis and quality.
//!
//! The read takes a frozen query target plus deduplicated position keys and
//! field requests, asks an injected metrics source for each field fact, and
//! returns the shared [`ExternalEvidence`] shape. Pricing currency and period
//! are checked explicitly; unknown periods are never defaulted. Negative, zero,
//! null, absent and unavailable values stay distinct, and a field is never
//! derived from another metric such as back-computing earnings from APY.

//!
//! Only the metrics task machine, task handle and declared input/answer types
//! are public; source lookup, quality judgement and display helpers stay
//! private:
//!
//! ```compile_fail
//! use uniclaviger_metrics::collect_metrics;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_metrics::collect_metrics_task;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_metrics::ratio_as_percent;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_metrics::aggregate_metrics_outcome;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_metrics::evidence_outcome;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_metrics::classify_metrics_outcome;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_metrics::task::aggregate_metrics_outcome;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_metrics::task::evidence_outcome;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_metrics::task::classify_metrics_outcome;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_metrics::advance_state;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_metrics::process_field;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_metrics::process_fact;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_metrics::process_missing_reason;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_metrics::parse_catalog_unit;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_metrics::unit_matches_catalog;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_metrics::unit_for_catalog;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_metrics::currency_matches_unit;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_metrics::request_pricing_compatible;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_metrics::field_requires_period;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_metrics::section_for_field;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_metrics::field_issue;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_metrics::pending_issue;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_metrics::unexamined_field;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_metrics::synthesized_missing_observation;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_metrics::apply_pending;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_metrics::slot_range_of;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_metrics::Processed;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_metrics::CatalogUnit;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_metrics::http_source::MetricsHttpSource;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_metrics::http_source::parse_json;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_metrics::http_source::Endpoint;
//! ```
//!
//! Private modules cannot be reached from outside the crate:
//!
//! ```compile_fail
//! use uniclaviger_metrics::tests;
//! ```
//!
//! Private fields cannot be constructed or mutated from outside the crate:
//!
//! ```compile_fail
//! use uniclaviger_metrics::MetricTable;
//!
//! fn main() {
//!     let _ = MetricTable {
//!         facts: Default::default(),
//!         failures: Default::default(),
//!         not_provided: Default::default(),
//!     };
//! }
//! ```
//!
//! ```compile_fail
//! use uniclaviger_metrics::{MetricsReadTask, MetricsSource};
//!
//! fn main(source: &dyn MetricsSource) {
//!     let _ = MetricsReadTask { source };
//! }
//! ```

use std::collections::BTreeMap;

use uniclaviger_data::contracts::{
    Currency, EvidenceOutcome, ExternalEvidence, FieldAnswer, FieldRequest, MetricsReadRequest,
    ObservationPeriod, PricingBasis, StopReason, UnexaminedScope,
};
use uniclaviger_data::positions::{FieldCatalog, FieldContract, PAGE_VERSION};
use uniclaviger_data::shapes::*;

mod http;
mod http_source;

/// Metrics read task state machine and result classes.
pub mod task;

#[cfg(test)]
mod tests;

pub use http::{HttpRequest, HttpResponse, HttpTransport, TransportError};
pub use http_source::{MetricsConfig, MetricsHttpSource};
pub use task::{
    MetricsResultClass, MetricsTaskOutcome, metrics_read_flow, read_liquidity_pnl_flow,
    read_obligation_pnl_flow, read_strategy_metrics_flow, read_vault_metrics_flow,
    read_vault_pnl_flow,
};

/// Field lookup owned by the metrics plugin over Host-injected catalog values.
fn catalog_field<'a>(catalog: &'a FieldCatalog, id: &str) -> Option<&'a FieldContract> {
    catalog.fields.iter().find(|field| field.id == id)
}

/// Quality attached to one metric fact by the source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MetricQuality {
    /// The source completed the metric read for this field.
    Complete,
    /// P&L history is truncated; the value cannot be called full-period.
    TruncatedHistory,
    /// The field is proven not defined for this condition, with a rule reference.
    NotApplicable { rule: String },
    /// The source itself marks the basis or definition as pending verification.
    PendingVerification,
}

/// One metric fact returned by an injected metrics source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetricFact {
    pub observation: Observation,
    pub basis: PricingBasis,
    pub quality: MetricQuality,
}

/// Result of looking up one key and field in a metrics source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MetricLookup {
    /// The source returned a typed fact (its value may still carry a missing reason).
    Fact(Box<MetricFact>),
    /// The source does not provide this field; it must not be derived from others.
    NotProvided { reason: String },
    /// The source read stopped or failed for this key and field.
    Failed { stop: StopReason, detail: String },
}

/// Abstract metrics source injected into the read.
pub trait MetricsSource {
    fn lookup(&self, key: &PositionKey, field: &FieldId) -> MetricLookup;

    /// Lookup with the request pricing basis and frozen read time. Sources that
    /// do not need them keep the default forwarding to [`MetricsSource::lookup`].
    fn lookup_for(
        &self,
        key: &PositionKey,
        field: &FieldId,
        _pricing: &PricingBasis,
        _read_at: Timestamp,
    ) -> MetricLookup {
        self.lookup(key, field)
    }
}

/// Offline or fixture-backed table implementing [`MetricsSource`].
#[derive(Debug, Clone, Default)]
pub struct MetricTable {
    facts: BTreeMap<(PositionKey, FieldId), MetricFact>,
    failures: BTreeMap<(PositionKey, FieldId), (StopReason, String)>,
    not_provided: BTreeMap<(PositionKey, FieldId), String>,
}

impl MetricTable {
    pub fn new() -> Self {
        Self::default()
    }

    /// Insert one fact for its key and field, replacing any earlier answer for that pair.
    pub fn insert(&mut self, fact: MetricFact) -> Option<MetricFact> {
        let slot = (fact.observation.key.clone(), fact.observation.field.clone());
        self.failures.remove(&slot);
        self.not_provided.remove(&slot);
        self.facts.insert(slot, fact)
    }

    /// Record a source failure for one key and field.
    pub fn fail(
        &mut self,
        key: PositionKey,
        field: FieldId,
        stop: StopReason,
        detail: impl Into<String>,
    ) {
        let slot = (key, field);
        self.facts.remove(&slot);
        self.not_provided.remove(&slot);
        self.failures.insert(slot, (stop, detail.into()));
    }

    /// Record that the source explicitly does not provide a key and field.
    pub fn mark_not_provided(
        &mut self,
        key: PositionKey,
        field: FieldId,
        reason: impl Into<String>,
    ) {
        let slot = (key, field);
        self.facts.remove(&slot);
        self.failures.remove(&slot);
        self.not_provided.insert(slot, reason.into());
    }
}

impl MetricsSource for MetricTable {
    fn lookup(&self, key: &PositionKey, field: &FieldId) -> MetricLookup {
        let slot = (key.clone(), field.clone());
        if let Some(fact) = self.facts.get(&slot) {
            return MetricLookup::Fact(Box::new(fact.clone()));
        }
        if let Some((stop, detail)) = self.failures.get(&slot) {
            return MetricLookup::Failed {
                stop: *stop,
                detail: detail.clone(),
            };
        }
        if let Some(reason) = self.not_provided.get(&slot) {
            return MetricLookup::NotProvided {
                reason: reason.clone(),
            };
        }
        MetricLookup::NotProvided {
            reason: "metrics source has no observation for this key and field".to_string(),
        }
    }
}

/// One field answer together with the pricing basis requested and the basis the
/// source actually declared.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldMetricAnswer {
    pub key: PositionKey,
    pub field: FieldId,
    pub requested_basis: PricingBasis,
    pub source_basis: Option<PricingBasis>,
    pub answer: FieldAnswer,
}

/// Combined typed field answers and the shared external-evidence projection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetricsCollection {
    pub answers: Vec<FieldMetricAnswer>,
    pub evidence: ExternalEvidence,
}

/// Metrics read task wrapper over an injected source.
pub struct MetricsReadTask<'a> {
    source: &'a dyn MetricsSource,
    catalog: &'a FieldCatalog,
}

impl<'a> MetricsReadTask<'a> {
    pub fn new(source: &'a dyn MetricsSource, field_catalog: &'a FieldCatalog) -> Self {
        Self {
            source,
            catalog: field_catalog,
        }
    }

    pub fn run(&self, request: MetricsReadRequest) -> MetricsTaskOutcome {
        collect_metrics_task(request, self.source, self.catalog)
    }
}

fn advance_state(
    state: metrics_read_flow::State,
    event: metrics_read_flow::Event,
) -> metrics_read_flow::State {
    state.step(event).unwrap_or_else(|| {
        panic!(
            "metrics_read_flow has no cell from {:?} on {:?}",
            state, event
        )
    })
}

/// Run one metrics read task through its declared state machine.
fn collect_metrics_task(
    request: MetricsReadRequest,
    source: &dyn MetricsSource,
    catalog: &FieldCatalog,
) -> MetricsTaskOutcome {
    let mut flow = advance_state(
        metrics_read_flow::State::Accepted,
        metrics_read_flow::Event::Accept,
    );
    let mut seen: Vec<(PositionKey, FieldId, PricingBasis)> = Vec::new();
    let mut processed: Vec<(PositionKey, FieldId, PricingBasis, Processed)> = Vec::new();

    for field_request in &request.requests {
        flow = advance_state(flow, metrics_read_flow::Event::BeginRequest);
        for field in &field_request.fields {
            let duplicate = seen.iter().any(|(key, prior_field, basis)| {
                key == &field_request.key && prior_field == field && basis == &field_request.pricing
            });
            if duplicate {
                continue;
            }
            seen.push((
                field_request.key.clone(),
                field.clone(),
                field_request.pricing.clone(),
            ));
            let outcome = process_field(&request.target, field_request, field, source, catalog);
            let answer_event = match &outcome.answer {
                FieldAnswer::Known(_) => metrics_read_flow::Event::KnownAnswer,
                FieldAnswer::Partial(_, _) => metrics_read_flow::Event::PartialAnswer,
                FieldAnswer::Undetermined(_) => metrics_read_flow::Event::UndeterminedAnswer,
                FieldAnswer::Unavailable(_) => metrics_read_flow::Event::UnavailableAnswer,
            };
            flow = advance_state(flow, answer_event);
            processed.push((
                field_request.key.clone(),
                field.clone(),
                field_request.pricing.clone(),
                outcome,
            ));
        }
    }

    let mut answers = Vec::with_capacity(processed.len());
    let mut observations = Vec::new();
    let mut issues = Vec::new();
    let mut stops = Vec::new();
    let mut unexamined = Vec::new();

    for (key, field, requested_basis, processed) in processed {
        match &processed.answer {
            FieldAnswer::Known(observation) => observations.push((**observation).clone()),
            FieldAnswer::Partial(partial_observations, issue) => {
                observations.extend(partial_observations.iter().cloned());
                issues.push(issue.clone());
            }
            FieldAnswer::Unavailable(issue) | FieldAnswer::Undetermined(issue) => {
                issues.push(issue.clone());
            }
        }
        observations.extend(processed.extra_observations);
        issues.extend(processed.extra_issues);
        if let Some(stop) = processed.stop {
            stops.push(stop);
        }
        if let Some(scope) = processed.unexamined {
            unexamined.push(scope);
        }
        answers.push(FieldMetricAnswer {
            key,
            field,
            requested_basis,
            source_basis: processed.source_basis,
            answer: processed.answer,
        });
    }

    let usable_fact = observations.iter().any(|observation| {
        matches!(
            observation.value,
            ObservationValue::Decimal(_) | ObservationValue::Boolean(_) | ObservationValue::Text(_)
        )
    });

    let outcome = aggregate_metrics_outcome(stops.first().copied(), usable_fact);
    flow = advance_state(flow, metrics_read_flow::Event::Finalize);
    flow = advance_state(flow, metrics_read_flow::Event::Finalize);
    let (result_class, terminal_event) = classify_metrics_outcome(outcome);
    flow = advance_state(flow, terminal_event);
    debug_assert_eq!(
        flow,
        result_class.terminal_state(),
        "metrics task terminal state must match its declared result class"
    );

    let slot_range = slot_range_of(&observations);
    let evidence = ExternalEvidence {
        target: request.target.clone(),
        source: SourceRef {
            origin: SourceOrigin::MetricsApi,
            locator: "metrics-plugin".to_string(),
        },
        outcome,
        observations,
        sections: Vec::new(),
        accounts: Vec::new(),
        issues,
        unexamined,
        observed_at: request.target.read_started_at,
        slot_range,
    };

    MetricsTaskOutcome::new(flow, MetricsCollection { answers, evidence })
}

/// Pure aggregation of per-field stop reasons and usable facts into the
/// evidence outcome, preserving the existing rules.
fn aggregate_metrics_outcome(first_stop: Option<StopReason>, usable_fact: bool) -> EvidenceOutcome {
    match first_stop {
        None => EvidenceOutcome::Complete,
        Some(stop) if usable_fact => EvidenceOutcome::Partial(stop),
        Some(stop) => evidence_outcome(stop),
    }
}

fn evidence_outcome(stop: StopReason) -> EvidenceOutcome {
    match stop {
        StopReason::Timeout => EvidenceOutcome::TimedOut,
        StopReason::Rejected => EvidenceOutcome::Rejected,
        StopReason::LimitReached => EvidenceOutcome::LimitReached,
        StopReason::DuplicateCursor => EvidenceOutcome::DuplicateCursor,
        StopReason::Unsupported => EvidenceOutcome::Unsupported,
        StopReason::PaginationInterrupted | StopReason::SourceFailed => EvidenceOutcome::Failed,
    }
}

/// Pure classification from shared evidence outcome to terminal class/event.
fn classify_metrics_outcome(
    outcome: EvidenceOutcome,
) -> (MetricsResultClass, metrics_read_flow::Event) {
    match outcome {
        EvidenceOutcome::Complete => (
            MetricsResultClass::CompleteAnswers,
            metrics_read_flow::Event::ReachComplete,
        ),
        EvidenceOutcome::Partial(_) => (
            MetricsResultClass::PartialAnswers,
            metrics_read_flow::Event::ReachPartial,
        ),
        EvidenceOutcome::Unsupported => (
            MetricsResultClass::Unsupported,
            metrics_read_flow::Event::ReachUnsupported,
        ),
        EvidenceOutcome::Rejected => (
            MetricsResultClass::Refused,
            metrics_read_flow::Event::ReachRefused,
        ),
        EvidenceOutcome::TimedOut => (
            MetricsResultClass::UnavailableTimeout,
            metrics_read_flow::Event::ReachTimeout,
        ),
        EvidenceOutcome::LimitReached => (
            MetricsResultClass::StoppedByBudget,
            metrics_read_flow::Event::ReachBudget,
        ),
        EvidenceOutcome::DuplicateCursor => (
            MetricsResultClass::StoppedDuplicateCursor,
            metrics_read_flow::Event::ReachDuplicateCursor,
        ),
        EvidenceOutcome::Failed => (
            MetricsResultClass::Failed,
            metrics_read_flow::Event::ReachFailed,
        ),
    }
}

/// Display a raw decimal ratio as a percentage by multiplying by 100 exactly once.
///
/// The stored [`ExactDecimal`] is never modified and no floating point is used.
#[cfg(test)]
fn ratio_as_percent(ratio: &ExactDecimal) -> String {
    let text = ratio.as_str();
    let (negative, body) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    let (integer, fraction) = match body.split_once('.') {
        Some((integer, fraction)) => (integer, fraction),
        None => (body, ""),
    };
    let mut digits = String::with_capacity(integer.len() + fraction.len());
    digits.push_str(integer);
    digits.push_str(fraction);
    let point = integer.len() + 2;
    let (whole, fractional) = if point >= digits.len() {
        let mut whole = digits.clone();
        while whole.len() < point {
            whole.push('0');
        }
        (whole, String::new())
    } else {
        (digits[..point].to_string(), digits[point..].to_string())
    };
    let whole_trimmed = whole.trim_start_matches('0');
    let whole_display = if whole_trimmed.is_empty() {
        "0"
    } else {
        whole_trimmed
    };
    let fractional_trimmed = fractional.trim_end_matches('0');
    let mut rendered = String::new();
    if negative {
        rendered.push('-');
    }
    rendered.push_str(whole_display);
    if !fractional_trimmed.is_empty() {
        rendered.push('.');
        rendered.push_str(fractional_trimmed);
    }
    rendered.push('%');
    rendered
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FieldVerdict {
    Fields,
    NotProvided,
    WrongUnit,
    UnknownPeriod,
    BadShape,
    Refused,
    UnavailableTimeout,
    StoppedByBudget,
    StoppedDuplicateCursor,
    Unsupported,
    Failed,
}

struct Processed {
    answer: FieldAnswer,
    extra_observations: Vec<Observation>,
    extra_issues: Vec<Issue>,
    source_basis: Option<PricingBasis>,
    stop: Option<StopReason>,
    unexamined: Option<UnexaminedScope>,
    verdict: FieldVerdict,
}

impl Processed {
    fn known(observation: Observation) -> Self {
        Self {
            answer: FieldAnswer::Known(Box::new(observation)),
            extra_observations: Vec::new(),
            extra_issues: Vec::new(),
            source_basis: None,
            stop: None,
            unexamined: None,
            verdict: FieldVerdict::Fields,
        }
    }

    fn partial(observations: Vec<Observation>, issue: Issue) -> Self {
        Self {
            answer: FieldAnswer::Partial(observations, issue),
            extra_observations: Vec::new(),
            extra_issues: Vec::new(),
            source_basis: None,
            stop: None,
            unexamined: None,
            verdict: FieldVerdict::Fields,
        }
    }

    fn undetermined(issue: Issue, observations: Vec<Observation>) -> Self {
        Self {
            answer: FieldAnswer::Undetermined(issue),
            extra_observations: observations,
            extra_issues: Vec::new(),
            source_basis: None,
            stop: None,
            unexamined: None,
            verdict: FieldVerdict::UnknownPeriod,
        }
    }

    fn unavailable(issue: Issue) -> Self {
        Self {
            answer: FieldAnswer::Unavailable(issue),
            extra_observations: Vec::new(),
            extra_issues: Vec::new(),
            source_basis: None,
            stop: None,
            unexamined: None,
            verdict: FieldVerdict::Failed,
        }
    }

    fn with_source_basis(mut self, basis: PricingBasis) -> Self {
        self.source_basis = Some(basis);
        self
    }

    fn with_stop(mut self, stop: StopReason) -> Self {
        self.stop = Some(stop);
        self
    }

    fn with_unexamined(mut self, scope: UnexaminedScope) -> Self {
        self.unexamined = Some(scope);
        self
    }

    fn with_verdict(mut self, verdict: FieldVerdict) -> Self {
        self.verdict = verdict;
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CatalogUnit {
    Usd,
    Ratio,
    Percent,
    Count,
    Boolean,
    Text,
    Identifier,
    Slot,
    Timestamp,
    UnixMilliseconds,
    TokenAmount,
    PendingVerification,
}

fn parse_catalog_unit(text: &str) -> CatalogUnit {
    match text {
        "Usd" => CatalogUnit::Usd,
        "Ratio" => CatalogUnit::Ratio,
        "Percent" => CatalogUnit::Percent,
        "Count" => CatalogUnit::Count,
        "Boolean" => CatalogUnit::Boolean,
        "Text" => CatalogUnit::Text,
        "Identifier" => CatalogUnit::Identifier,
        "Slot" => CatalogUnit::Slot,
        "Timestamp" => CatalogUnit::Timestamp,
        "UnixMilliseconds" => CatalogUnit::UnixMilliseconds,
        "TokenAmount(decimals)" => CatalogUnit::TokenAmount,
        _ => CatalogUnit::PendingVerification,
    }
}

fn unit_matches_catalog(unit: &Unit, expected: CatalogUnit) -> bool {
    match expected {
        CatalogUnit::Usd => matches!(unit, Unit::Usd),
        CatalogUnit::Ratio => matches!(unit, Unit::Ratio),
        CatalogUnit::Percent => matches!(unit, Unit::Percent),
        CatalogUnit::Count => matches!(unit, Unit::Count),
        CatalogUnit::Boolean => matches!(unit, Unit::Boolean),
        CatalogUnit::Text => matches!(unit, Unit::Text),
        CatalogUnit::Identifier => matches!(unit, Unit::Identifier),
        CatalogUnit::Slot => matches!(unit, Unit::Slot),
        CatalogUnit::Timestamp => matches!(unit, Unit::Timestamp),
        CatalogUnit::UnixMilliseconds => matches!(unit, Unit::UnixMilliseconds),
        CatalogUnit::TokenAmount => matches!(unit, Unit::TokenAmount(_)),
        CatalogUnit::PendingVerification => true,
    }
}

fn unit_for_catalog(contract: &FieldContract, pricing: &PricingBasis) -> Unit {
    match parse_catalog_unit(&contract.unit) {
        CatalogUnit::Usd => Unit::Usd,
        CatalogUnit::Ratio => Unit::Ratio,
        CatalogUnit::Percent => Unit::Percent,
        CatalogUnit::Count => Unit::Count,
        CatalogUnit::Boolean => Unit::Boolean,
        CatalogUnit::Text => Unit::Text,
        CatalogUnit::Identifier => Unit::Identifier,
        CatalogUnit::Slot => Unit::Slot,
        CatalogUnit::Timestamp => Unit::Timestamp,
        CatalogUnit::UnixMilliseconds => Unit::UnixMilliseconds,
        CatalogUnit::TokenAmount => Unit::TokenAmount(0),
        CatalogUnit::PendingVerification => {
            if contract.id.contains("apy")
                || contract.id.contains("apr")
                || contract.id.contains("yield")
            {
                Unit::Ratio
            } else if pricing.currency == Currency::Usd {
                Unit::Usd
            } else {
                Unit::TokenAmount(0)
            }
        }
    }
}

fn currency_matches_unit(unit: &Unit, currency: Currency) -> bool {
    match unit {
        Unit::Usd => currency == Currency::Usd,
        Unit::TokenAmount(_) => currency == Currency::Token,
        _ => true,
    }
}

fn request_pricing_compatible(expected: CatalogUnit, pricing: &PricingBasis) -> Result<(), String> {
    match expected {
        CatalogUnit::Usd if pricing.currency != Currency::Usd => {
            Err("USD field requested with a non-USD pricing currency".to_string())
        }
        CatalogUnit::TokenAmount if pricing.currency != Currency::Token => {
            Err("token amount field requested with a non-token pricing currency".to_string())
        }
        _ => Ok(()),
    }
}

fn field_requires_period(field: &str) -> bool {
    field.contains("pnl")
        || field.contains("apy")
        || field.contains("apr")
        || field.contains("yield")
        || field.contains("earned")
}

fn section_for_field(field: &str) -> Option<PortfolioSection> {
    if field.starts_with("earn.") {
        Some(PortfolioSection::Earn)
    } else if field.starts_with("multiply.") {
        Some(PortfolioSection::Multiply)
    } else if field.starts_with("borrowing.") {
        Some(PortfolioSection::Lending)
    } else if field.starts_with("leverage.") {
        Some(PortfolioSection::Leverage)
    } else if field.starts_with("private_credit.") {
        Some(PortfolioSection::PrivateCredit)
    } else if field.starts_with("liquidity.") {
        Some(PortfolioSection::Liquidity)
    } else if field.starts_with("staking.") {
        Some(PortfolioSection::Staking)
    } else if field.starts_with("withdraw_ticket.") {
        Some(PortfolioSection::WithdrawTickets)
    } else {
        None
    }
}

fn field_issue(
    code: IssueCode,
    key: &PositionKey,
    field: &FieldId,
    reason: impl Into<String>,
    next_step: impl Into<String>,
    retryable: bool,
) -> Issue {
    Issue {
        code,
        affected: vec![
            AffectedItem::Field(field.clone()),
            AffectedItem::Position(key.clone()),
        ],
        reason: reason.into(),
        next_step: next_step.into(),
        retryable,
    }
}

fn pending_issue(key: &PositionKey, field: &FieldId) -> Issue {
    field_issue(
        IssueCode::PendingVerification,
        key,
        field,
        format!(
            "field {} is marked pending verification in field catalog {}",
            field.as_str(),
            PAGE_VERSION
        ),
        "verify the frontend definition against a dated sample before claiming parity",
        false,
    )
}

fn unexamined_field(field: &FieldId, key: &PositionKey) -> UnexaminedScope {
    UnexaminedScope {
        description: format!(
            "metrics field {} for {:?} position",
            field.as_str(),
            key.kind
        ),
        section: section_for_field(field.as_str()),
    }
}

fn synthesized_missing_observation(
    target: &QueryTarget,
    field_request: &FieldRequest,
    field: &FieldId,
    contract: &FieldContract,
    reason: MissingReason,
) -> Observation {
    Observation {
        key: field_request.key.clone(),
        line: None,
        field: field.clone(),
        value: ObservationValue::Missing(reason),
        unit: unit_for_catalog(contract, &field_request.pricing),
        source: SourceRef {
            origin: SourceOrigin::Contract,
            locator: format!("field-catalog:{}#{}", PAGE_VERSION, field.as_str()),
        },
        observed_at: target.read_started_at,
        data_time: None,
        slot: None,
        corroborating_sources: Vec::new(),
    }
}

fn is_obligation_pnl_field(field: &FieldId) -> bool {
    matches!(field.as_str(), "multiply.pnl" | "borrowing.apr_apy_rewards")
}

fn is_vault_pnl_field(field: &FieldId) -> bool {
    matches!(field.as_str(), "earn.pnl_usd" | "earn.total_earned")
}

fn is_vault_metrics_field(field: &FieldId) -> bool {
    matches!(field.as_str(), "earn.apy")
}

fn is_liquidity_pnl_field(field: &FieldId) -> bool {
    matches!(field.as_str(), "liquidity.strategy_pnl")
}

fn is_strategy_metrics_field(field: &FieldId) -> bool {
    matches!(
        field.as_str(),
        "liquidity.yield_rate" | "liquidity.rewards_apy"
    )
}

fn advance_obligation_pnl(
    state: read_obligation_pnl_flow::State,
    event: read_obligation_pnl_flow::Event,
) -> read_obligation_pnl_flow::State {
    state.step(event).unwrap_or_else(|| {
        panic!(
            "read_obligation_pnl_flow has no cell from {:?} on {:?}",
            state, event
        )
    })
}

fn obligation_terminal(
    verdict: FieldVerdict,
) -> (
    read_obligation_pnl_flow::State,
    read_obligation_pnl_flow::Event,
) {
    match verdict {
        FieldVerdict::Fields => (
            read_obligation_pnl_flow::State::Fields,
            read_obligation_pnl_flow::Event::ReachFields,
        ),
        FieldVerdict::NotProvided => (
            read_obligation_pnl_flow::State::NotProvided,
            read_obligation_pnl_flow::Event::ReachNotProvided,
        ),
        FieldVerdict::WrongUnit => (
            read_obligation_pnl_flow::State::WrongUnit,
            read_obligation_pnl_flow::Event::ReachWrongUnit,
        ),
        FieldVerdict::UnknownPeriod => (
            read_obligation_pnl_flow::State::UnknownPeriod,
            read_obligation_pnl_flow::Event::ReachUnknownPeriod,
        ),
        FieldVerdict::BadShape => (
            read_obligation_pnl_flow::State::BadShape,
            read_obligation_pnl_flow::Event::ReachBadShape,
        ),
        FieldVerdict::Refused => (
            read_obligation_pnl_flow::State::Refused,
            read_obligation_pnl_flow::Event::ReachRefused,
        ),
        FieldVerdict::UnavailableTimeout => (
            read_obligation_pnl_flow::State::UnavailableTimeout,
            read_obligation_pnl_flow::Event::ReachTimeout,
        ),
        FieldVerdict::StoppedByBudget => (
            read_obligation_pnl_flow::State::StoppedByBudget,
            read_obligation_pnl_flow::Event::ReachBudget,
        ),
        FieldVerdict::StoppedDuplicateCursor => (
            read_obligation_pnl_flow::State::StoppedDuplicateCursor,
            read_obligation_pnl_flow::Event::ReachDuplicateCursor,
        ),
        FieldVerdict::Unsupported => (
            read_obligation_pnl_flow::State::Unsupported,
            read_obligation_pnl_flow::Event::ReachUnsupported,
        ),
        FieldVerdict::Failed => (
            read_obligation_pnl_flow::State::Failed,
            read_obligation_pnl_flow::Event::ReachFailed,
        ),
    }
}

fn advance_vault_pnl(
    state: read_vault_pnl_flow::State,
    event: read_vault_pnl_flow::Event,
) -> read_vault_pnl_flow::State {
    state.step(event).unwrap_or_else(|| {
        panic!(
            "read_vault_pnl_flow has no cell from {:?} on {:?}",
            state, event
        )
    })
}

fn vault_terminal(
    verdict: FieldVerdict,
) -> (read_vault_pnl_flow::State, read_vault_pnl_flow::Event) {
    match verdict {
        FieldVerdict::Fields => (
            read_vault_pnl_flow::State::Fields,
            read_vault_pnl_flow::Event::ReachFields,
        ),
        FieldVerdict::NotProvided => (
            read_vault_pnl_flow::State::NotProvided,
            read_vault_pnl_flow::Event::ReachNotProvided,
        ),
        FieldVerdict::WrongUnit => (
            read_vault_pnl_flow::State::WrongUnit,
            read_vault_pnl_flow::Event::ReachWrongUnit,
        ),
        FieldVerdict::UnknownPeriod => (
            read_vault_pnl_flow::State::UnknownPeriod,
            read_vault_pnl_flow::Event::ReachUnknownPeriod,
        ),
        FieldVerdict::BadShape => (
            read_vault_pnl_flow::State::BadShape,
            read_vault_pnl_flow::Event::ReachBadShape,
        ),
        FieldVerdict::Refused => (
            read_vault_pnl_flow::State::Refused,
            read_vault_pnl_flow::Event::ReachRefused,
        ),
        FieldVerdict::UnavailableTimeout => (
            read_vault_pnl_flow::State::UnavailableTimeout,
            read_vault_pnl_flow::Event::ReachTimeout,
        ),
        FieldVerdict::StoppedByBudget => (
            read_vault_pnl_flow::State::StoppedByBudget,
            read_vault_pnl_flow::Event::ReachBudget,
        ),
        FieldVerdict::StoppedDuplicateCursor => (
            read_vault_pnl_flow::State::StoppedDuplicateCursor,
            read_vault_pnl_flow::Event::ReachDuplicateCursor,
        ),
        FieldVerdict::Unsupported => (
            read_vault_pnl_flow::State::Unsupported,
            read_vault_pnl_flow::Event::ReachUnsupported,
        ),
        FieldVerdict::Failed => (
            read_vault_pnl_flow::State::Failed,
            read_vault_pnl_flow::Event::ReachFailed,
        ),
    }
}

fn advance_vault_metrics(
    state: read_vault_metrics_flow::State,
    event: read_vault_metrics_flow::Event,
) -> read_vault_metrics_flow::State {
    state.step(event).unwrap_or_else(|| {
        panic!(
            "read_vault_metrics_flow has no cell from {:?} on {:?}",
            state, event
        )
    })
}

fn vault_metrics_terminal(
    verdict: FieldVerdict,
) -> (
    read_vault_metrics_flow::State,
    read_vault_metrics_flow::Event,
) {
    match verdict {
        FieldVerdict::Fields => (
            read_vault_metrics_flow::State::Fields,
            read_vault_metrics_flow::Event::ReachFields,
        ),
        FieldVerdict::NotProvided => (
            read_vault_metrics_flow::State::NotProvided,
            read_vault_metrics_flow::Event::ReachNotProvided,
        ),
        FieldVerdict::WrongUnit => (
            read_vault_metrics_flow::State::WrongUnit,
            read_vault_metrics_flow::Event::ReachWrongUnit,
        ),
        FieldVerdict::UnknownPeriod => (
            read_vault_metrics_flow::State::UnknownPeriod,
            read_vault_metrics_flow::Event::ReachUnknownPeriod,
        ),
        FieldVerdict::BadShape => (
            read_vault_metrics_flow::State::BadShape,
            read_vault_metrics_flow::Event::ReachBadShape,
        ),
        FieldVerdict::Refused => (
            read_vault_metrics_flow::State::Refused,
            read_vault_metrics_flow::Event::ReachRefused,
        ),
        FieldVerdict::UnavailableTimeout => (
            read_vault_metrics_flow::State::UnavailableTimeout,
            read_vault_metrics_flow::Event::ReachTimeout,
        ),
        FieldVerdict::StoppedByBudget => (
            read_vault_metrics_flow::State::StoppedByBudget,
            read_vault_metrics_flow::Event::ReachBudget,
        ),
        FieldVerdict::StoppedDuplicateCursor => (
            read_vault_metrics_flow::State::StoppedDuplicateCursor,
            read_vault_metrics_flow::Event::ReachDuplicateCursor,
        ),
        FieldVerdict::Unsupported => (
            read_vault_metrics_flow::State::Unsupported,
            read_vault_metrics_flow::Event::ReachUnsupported,
        ),
        FieldVerdict::Failed => (
            read_vault_metrics_flow::State::Failed,
            read_vault_metrics_flow::Event::ReachFailed,
        ),
    }
}

fn advance_liquidity_pnl(
    state: read_liquidity_pnl_flow::State,
    event: read_liquidity_pnl_flow::Event,
) -> read_liquidity_pnl_flow::State {
    state.step(event).unwrap_or_else(|| {
        panic!(
            "read_liquidity_pnl_flow has no cell from {:?} on {:?}",
            state, event
        )
    })
}

fn liquidity_pnl_terminal(
    verdict: FieldVerdict,
) -> (
    read_liquidity_pnl_flow::State,
    read_liquidity_pnl_flow::Event,
) {
    match verdict {
        FieldVerdict::Fields => (
            read_liquidity_pnl_flow::State::Fields,
            read_liquidity_pnl_flow::Event::ReachFields,
        ),
        FieldVerdict::NotProvided => (
            read_liquidity_pnl_flow::State::NotProvided,
            read_liquidity_pnl_flow::Event::ReachNotProvided,
        ),
        FieldVerdict::WrongUnit => (
            read_liquidity_pnl_flow::State::WrongUnit,
            read_liquidity_pnl_flow::Event::ReachWrongUnit,
        ),
        FieldVerdict::UnknownPeriod => (
            read_liquidity_pnl_flow::State::UnknownPeriod,
            read_liquidity_pnl_flow::Event::ReachUnknownPeriod,
        ),
        FieldVerdict::BadShape => (
            read_liquidity_pnl_flow::State::BadShape,
            read_liquidity_pnl_flow::Event::ReachBadShape,
        ),
        FieldVerdict::Refused => (
            read_liquidity_pnl_flow::State::Refused,
            read_liquidity_pnl_flow::Event::ReachRefused,
        ),
        FieldVerdict::UnavailableTimeout => (
            read_liquidity_pnl_flow::State::UnavailableTimeout,
            read_liquidity_pnl_flow::Event::ReachTimeout,
        ),
        FieldVerdict::StoppedByBudget => (
            read_liquidity_pnl_flow::State::StoppedByBudget,
            read_liquidity_pnl_flow::Event::ReachBudget,
        ),
        FieldVerdict::StoppedDuplicateCursor => (
            read_liquidity_pnl_flow::State::StoppedDuplicateCursor,
            read_liquidity_pnl_flow::Event::ReachDuplicateCursor,
        ),
        FieldVerdict::Unsupported => (
            read_liquidity_pnl_flow::State::Unsupported,
            read_liquidity_pnl_flow::Event::ReachUnsupported,
        ),
        FieldVerdict::Failed => (
            read_liquidity_pnl_flow::State::Failed,
            read_liquidity_pnl_flow::Event::ReachFailed,
        ),
    }
}

fn advance_strategy_metrics(
    state: read_strategy_metrics_flow::State,
    event: read_strategy_metrics_flow::Event,
) -> read_strategy_metrics_flow::State {
    state.step(event).unwrap_or_else(|| {
        panic!(
            "read_strategy_metrics_flow has no cell from {:?} on {:?}",
            state, event
        )
    })
}

fn strategy_metrics_terminal(
    verdict: FieldVerdict,
) -> (
    read_strategy_metrics_flow::State,
    read_strategy_metrics_flow::Event,
) {
    match verdict {
        FieldVerdict::Fields => (
            read_strategy_metrics_flow::State::Fields,
            read_strategy_metrics_flow::Event::ReachFields,
        ),
        FieldVerdict::NotProvided => (
            read_strategy_metrics_flow::State::NotProvided,
            read_strategy_metrics_flow::Event::ReachNotProvided,
        ),
        FieldVerdict::WrongUnit => (
            read_strategy_metrics_flow::State::WrongUnit,
            read_strategy_metrics_flow::Event::ReachWrongUnit,
        ),
        FieldVerdict::UnknownPeriod => (
            read_strategy_metrics_flow::State::UnknownPeriod,
            read_strategy_metrics_flow::Event::ReachUnknownPeriod,
        ),
        FieldVerdict::BadShape => (
            read_strategy_metrics_flow::State::BadShape,
            read_strategy_metrics_flow::Event::ReachBadShape,
        ),
        FieldVerdict::Refused => (
            read_strategy_metrics_flow::State::Refused,
            read_strategy_metrics_flow::Event::ReachRefused,
        ),
        FieldVerdict::UnavailableTimeout => (
            read_strategy_metrics_flow::State::UnavailableTimeout,
            read_strategy_metrics_flow::Event::ReachTimeout,
        ),
        FieldVerdict::StoppedByBudget => (
            read_strategy_metrics_flow::State::StoppedByBudget,
            read_strategy_metrics_flow::Event::ReachBudget,
        ),
        FieldVerdict::StoppedDuplicateCursor => (
            read_strategy_metrics_flow::State::StoppedDuplicateCursor,
            read_strategy_metrics_flow::Event::ReachDuplicateCursor,
        ),
        FieldVerdict::Unsupported => (
            read_strategy_metrics_flow::State::Unsupported,
            read_strategy_metrics_flow::Event::ReachUnsupported,
        ),
        FieldVerdict::Failed => (
            read_strategy_metrics_flow::State::Failed,
            read_strategy_metrics_flow::Event::ReachFailed,
        ),
    }
}

fn precheck_field<'a>(
    target: &QueryTarget,
    field_request: &FieldRequest,
    field: &FieldId,
    catalog: &'a FieldCatalog,
) -> Result<(&'a FieldContract, CatalogUnit), Processed> {
    if field_request.target != *target {
        let issue = field_issue(
            IssueCode::ContractViolation,
            &field_request.key,
            field,
            "field request target does not match the metrics read target",
            "re-issue the field request bound to the frozen query target",
            false,
        );
        return Err(Processed::unavailable(issue)
            .with_stop(StopReason::Rejected)
            .with_unexamined(unexamined_field(field, &field_request.key))
            .with_verdict(FieldVerdict::BadShape));
    }
    if field_request.key.network != target.scope.network
        || field_request.key.wallet != target.wallet
    {
        let issue = field_issue(
            IssueCode::ContractViolation,
            &field_request.key,
            field,
            "position key identity does not match the frozen query target",
            "read metrics only for positions owned by the frozen target",
            false,
        );
        return Err(Processed::unavailable(issue)
            .with_stop(StopReason::Rejected)
            .with_unexamined(unexamined_field(field, &field_request.key))
            .with_verdict(FieldVerdict::BadShape));
    }
    if target.page_version.as_str() != PAGE_VERSION {
        let issue = field_issue(
            IssueCode::ContractViolation,
            &field_request.key,
            field,
            format!(
                "query target page version {} does not match supported field catalog version {}",
                target.page_version.as_str(),
                PAGE_VERSION
            ),
            "freeze the query with the supported field catalog version",
            false,
        );
        return Err(Processed::unavailable(issue)
            .with_stop(StopReason::Rejected)
            .with_unexamined(unexamined_field(field, &field_request.key))
            .with_verdict(FieldVerdict::BadShape));
    }
    let Some(contract) = catalog_field(catalog, field.as_str()) else {
        let issue = field_issue(
            IssueCode::UnmappedField,
            &field_request.key,
            field,
            format!(
                "field {} is not present in field catalog {}",
                field.as_str(),
                PAGE_VERSION
            ),
            "map the field in the field catalog before reading it",
            false,
        );
        return Err(Processed::unavailable(issue)
            .with_stop(StopReason::Unsupported)
            .with_unexamined(unexamined_field(field, &field_request.key))
            .with_verdict(FieldVerdict::NotProvided));
    };
    let expected_unit = parse_catalog_unit(&contract.unit);
    if let Err(detail) = request_pricing_compatible(expected_unit, &field_request.pricing) {
        let issue = field_issue(
            IssueCode::ContractViolation,
            &field_request.key,
            field,
            detail,
            "request a pricing currency that matches the field unit",
            false,
        );
        return Err(Processed::unavailable(issue)
            .with_stop(StopReason::Rejected)
            .with_unexamined(unexamined_field(field, &field_request.key))
            .with_verdict(FieldVerdict::WrongUnit));
    }
    if field_requires_period(field.as_str())
        && field_request.pricing.period == ObservationPeriod::Unknown
    {
        let issue = field_issue(
            IssueCode::PeriodUnknown,
            &field_request.key,
            field,
            format!(
                "observation period is unknown for {}; periods are never defaulted",
                field.as_str()
            ),
            "specify an explicit observation period for this field",
            true,
        );
        let observation = synthesized_missing_observation(
            target,
            field_request,
            field,
            contract,
            MissingReason::UnknownPeriod,
        );
        let mut processed = Processed::undetermined(issue, vec![observation]);
        if contract.verification.status == "pending" {
            processed
                .extra_issues
                .push(pending_issue(&field_request.key, field));
        }
        return Err(processed);
    }
    Ok((contract, expected_unit))
}

fn lookup_field(
    target: &QueryTarget,
    field_request: &FieldRequest,
    field: &FieldId,
    contract: &FieldContract,
    expected_unit: CatalogUnit,
    source: &dyn MetricsSource,
) -> Processed {
    match source.lookup_for(
        &field_request.key,
        field,
        &field_request.pricing,
        target.read_started_at,
    ) {
        MetricLookup::Failed { stop, detail } => {
            let (code, next_step, retryable) = match stop {
                StopReason::Timeout => (
                    IssueCode::Timeout,
                    "retry the metrics read with a bounded timeout",
                    true,
                ),
                StopReason::Rejected => (
                    IssueCode::SourceRejected,
                    "check the source configuration before retrying",
                    false,
                ),
                StopReason::LimitReached => (
                    IssueCode::LimitReached,
                    "retry after narrowing the requested metrics",
                    true,
                ),
                StopReason::DuplicateCursor => (
                    IssueCode::DuplicateCursor,
                    "retry with a source that does not repeat cursors",
                    true,
                ),
                StopReason::Unsupported => (
                    IssueCode::UnmappedField,
                    "use a source that supports this metric",
                    false,
                ),
                StopReason::PaginationInterrupted => (
                    IssueCode::PaginationInterrupted,
                    "retry to finish reading the interrupted pages",
                    true,
                ),
                StopReason::SourceFailed => {
                    (IssueCode::SourceFailed, "retry the metrics read", true)
                }
            };
            let verdict = match stop {
                StopReason::Timeout => FieldVerdict::UnavailableTimeout,
                StopReason::Rejected => FieldVerdict::Refused,
                StopReason::LimitReached => FieldVerdict::StoppedByBudget,
                StopReason::DuplicateCursor => FieldVerdict::StoppedDuplicateCursor,
                StopReason::Unsupported => FieldVerdict::Unsupported,
                StopReason::PaginationInterrupted | StopReason::SourceFailed => {
                    FieldVerdict::Failed
                }
            };
            let issue = field_issue(
                code,
                &field_request.key,
                field,
                detail,
                next_step,
                retryable,
            );
            Processed::unavailable(issue)
                .with_stop(stop)
                .with_unexamined(unexamined_field(field, &field_request.key))
                .with_verdict(verdict)
        }
        MetricLookup::NotProvided { reason } => {
            let issue = field_issue(
                IssueCode::UnmappedField,
                &field_request.key,
                field,
                format!(
                    "metrics source does not provide {}: {}",
                    field.as_str(),
                    reason
                ),
                "read this field from a source that provides it; do not derive it from another metric",
                false,
            );
            Processed::unavailable(issue)
                .with_stop(StopReason::Unsupported)
                .with_unexamined(unexamined_field(field, &field_request.key))
                .with_verdict(FieldVerdict::NotProvided)
        }
        MetricLookup::Fact(fact) => {
            process_fact(field_request, field, contract, expected_unit, *fact)
        }
    }
}

fn read_obligation_pnl(
    target: &QueryTarget,
    field_request: &FieldRequest,
    field: &FieldId,
    source: &dyn MetricsSource,
    catalog: &FieldCatalog,
) -> Processed {
    let mut flow = read_obligation_pnl_flow::State::Requested;
    let processed = match precheck_field(target, field_request, field, catalog) {
        Err(processed) => {
            flow = advance_obligation_pnl(flow, read_obligation_pnl_flow::Event::SkipGet);
            processed
        }
        Ok((contract, expected_unit)) => {
            flow = advance_obligation_pnl(flow, read_obligation_pnl_flow::Event::Get);
            let processed = lookup_field(
                target,
                field_request,
                field,
                contract,
                expected_unit,
                source,
            );
            flow = advance_obligation_pnl(flow, read_obligation_pnl_flow::Event::LookupComplete);
            processed
        }
    };
    flow = advance_obligation_pnl(flow, read_obligation_pnl_flow::Event::Decide);
    let (terminal, event) = obligation_terminal(processed.verdict);
    flow = advance_obligation_pnl(flow, event);
    debug_assert_eq!(
        flow, terminal,
        "ReadObligationPnl terminal state must match its field verdict"
    );
    processed
}

fn read_vault_pnl(
    target: &QueryTarget,
    field_request: &FieldRequest,
    field: &FieldId,
    source: &dyn MetricsSource,
    catalog: &FieldCatalog,
) -> Processed {
    let mut flow = read_vault_pnl_flow::State::Requested;
    let processed = match precheck_field(target, field_request, field, catalog) {
        Err(processed) => {
            flow = advance_vault_pnl(flow, read_vault_pnl_flow::Event::SkipGet);
            processed
        }
        Ok((contract, expected_unit)) => {
            flow = advance_vault_pnl(flow, read_vault_pnl_flow::Event::Get);
            let processed = lookup_field(
                target,
                field_request,
                field,
                contract,
                expected_unit,
                source,
            );
            flow = advance_vault_pnl(flow, read_vault_pnl_flow::Event::LookupComplete);
            processed
        }
    };
    flow = advance_vault_pnl(flow, read_vault_pnl_flow::Event::Decide);
    let (terminal, event) = vault_terminal(processed.verdict);
    flow = advance_vault_pnl(flow, event);
    debug_assert_eq!(
        flow, terminal,
        "ReadVaultPnl terminal state must match its field verdict"
    );
    processed
}

fn read_vault_metrics(
    target: &QueryTarget,
    field_request: &FieldRequest,
    field: &FieldId,
    source: &dyn MetricsSource,
    catalog: &FieldCatalog,
) -> Processed {
    let mut flow = read_vault_metrics_flow::State::Requested;
    let processed = match precheck_field(target, field_request, field, catalog) {
        Err(processed) => {
            flow = advance_vault_metrics(flow, read_vault_metrics_flow::Event::SkipGet);
            processed
        }
        Ok((contract, expected_unit)) => {
            flow = advance_vault_metrics(flow, read_vault_metrics_flow::Event::Get);
            let processed = lookup_field(
                target,
                field_request,
                field,
                contract,
                expected_unit,
                source,
            );
            flow = advance_vault_metrics(flow, read_vault_metrics_flow::Event::LookupComplete);
            processed
        }
    };
    flow = advance_vault_metrics(flow, read_vault_metrics_flow::Event::Decide);
    let (terminal, event) = vault_metrics_terminal(processed.verdict);
    flow = advance_vault_metrics(flow, event);
    debug_assert_eq!(
        flow, terminal,
        "ReadVaultMetrics terminal state must match its field verdict"
    );
    processed
}

fn read_liquidity_pnl(
    target: &QueryTarget,
    field_request: &FieldRequest,
    field: &FieldId,
    source: &dyn MetricsSource,
    catalog: &FieldCatalog,
) -> Processed {
    let mut flow = read_liquidity_pnl_flow::State::Requested;
    let processed = match precheck_field(target, field_request, field, catalog) {
        Err(processed) => {
            flow = advance_liquidity_pnl(flow, read_liquidity_pnl_flow::Event::SkipGet);
            processed
        }
        Ok((contract, expected_unit)) => {
            flow = advance_liquidity_pnl(flow, read_liquidity_pnl_flow::Event::Get);
            let processed = lookup_field(
                target,
                field_request,
                field,
                contract,
                expected_unit,
                source,
            );
            flow = advance_liquidity_pnl(flow, read_liquidity_pnl_flow::Event::LookupComplete);
            processed
        }
    };
    flow = advance_liquidity_pnl(flow, read_liquidity_pnl_flow::Event::Decide);
    let (terminal, event) = liquidity_pnl_terminal(processed.verdict);
    flow = advance_liquidity_pnl(flow, event);
    debug_assert_eq!(
        flow, terminal,
        "ReadLiquidityPnl terminal state must match its field verdict"
    );
    processed
}

fn read_strategy_metrics(
    target: &QueryTarget,
    field_request: &FieldRequest,
    field: &FieldId,
    source: &dyn MetricsSource,
    catalog: &FieldCatalog,
) -> Processed {
    let mut flow = read_strategy_metrics_flow::State::Requested;
    let processed = match precheck_field(target, field_request, field, catalog) {
        Err(processed) => {
            flow = advance_strategy_metrics(flow, read_strategy_metrics_flow::Event::SkipGet);
            processed
        }
        Ok((contract, expected_unit)) => {
            flow = advance_strategy_metrics(flow, read_strategy_metrics_flow::Event::Get);
            let processed = lookup_field(
                target,
                field_request,
                field,
                contract,
                expected_unit,
                source,
            );
            flow =
                advance_strategy_metrics(flow, read_strategy_metrics_flow::Event::LookupComplete);
            processed
        }
    };
    flow = advance_strategy_metrics(flow, read_strategy_metrics_flow::Event::Decide);
    let (terminal, event) = strategy_metrics_terminal(processed.verdict);
    flow = advance_strategy_metrics(flow, event);
    debug_assert_eq!(
        flow, terminal,
        "ReadStrategyMetrics terminal state must match its field verdict"
    );
    processed
}

fn process_field(
    target: &QueryTarget,
    field_request: &FieldRequest,
    field: &FieldId,
    source: &dyn MetricsSource,
    catalog: &FieldCatalog,
) -> Processed {
    if is_obligation_pnl_field(field) {
        return read_obligation_pnl(target, field_request, field, source, catalog);
    }
    if is_vault_pnl_field(field) {
        return read_vault_pnl(target, field_request, field, source, catalog);
    }
    if is_vault_metrics_field(field) {
        return read_vault_metrics(target, field_request, field, source, catalog);
    }
    if is_liquidity_pnl_field(field) {
        return read_liquidity_pnl(target, field_request, field, source, catalog);
    }
    if is_strategy_metrics_field(field) {
        return read_strategy_metrics(target, field_request, field, source, catalog);
    }
    match precheck_field(target, field_request, field, catalog) {
        Ok((contract, expected_unit)) => lookup_field(
            target,
            field_request,
            field,
            contract,
            expected_unit,
            source,
        ),
        Err(processed) => processed,
    }
}

fn process_fact(
    field_request: &FieldRequest,
    field: &FieldId,
    contract: &FieldContract,
    expected_unit: CatalogUnit,
    fact: MetricFact,
) -> Processed {
    if fact.observation.key != field_request.key || fact.observation.field != *field {
        let issue = field_issue(
            IssueCode::ContractViolation,
            &field_request.key,
            field,
            "metric source returned an observation for a different key or field",
            "re-issue the metrics read bound to the frozen target and key",
            false,
        );
        return Processed::unavailable(issue)
            .with_stop(StopReason::Rejected)
            .with_unexamined(unexamined_field(field, &field_request.key))
            .with_verdict(FieldVerdict::BadShape);
    }
    if !unit_matches_catalog(&fact.observation.unit, expected_unit) {
        let issue = field_issue(
            IssueCode::ContractViolation,
            &field_request.key,
            field,
            format!(
                "metric unit {:?} for {} does not match field catalog unit {}",
                fact.observation.unit,
                field.as_str(),
                contract.unit
            ),
            "fix the source unit so it matches the field catalog",
            false,
        );
        return Processed::unavailable(issue)
            .with_stop(StopReason::Rejected)
            .with_unexamined(unexamined_field(field, &field_request.key))
            .with_verdict(FieldVerdict::WrongUnit);
    }
    if !currency_matches_unit(&fact.observation.unit, fact.basis.currency) {
        let issue = field_issue(
            IssueCode::ContractViolation,
            &field_request.key,
            field,
            format!(
                "metric unit {:?} for {} is inconsistent with basis currency {:?}",
                fact.observation.unit,
                field.as_str(),
                fact.basis.currency
            ),
            "fix the source basis currency so it matches the observed unit",
            false,
        );
        return Processed::unavailable(issue)
            .with_stop(StopReason::Rejected)
            .with_unexamined(unexamined_field(field, &field_request.key))
            .with_verdict(FieldVerdict::WrongUnit);
    }
    if fact.basis.currency != field_request.pricing.currency {
        let issue = field_issue(
            IssueCode::ContractViolation,
            &field_request.key,
            field,
            format!(
                "requested pricing currency {:?} differs from source basis currency {:?}",
                field_request.pricing.currency, fact.basis.currency
            ),
            "request the pricing currency the source provides",
            false,
        );
        return Processed::unavailable(issue)
            .with_stop(StopReason::Rejected)
            .with_unexamined(unexamined_field(field, &field_request.key))
            .with_verdict(FieldVerdict::WrongUnit);
    }

    let pending_needed = contract.verification.status == "pending"
        || fact.quality == MetricQuality::PendingVerification;
    let pending = pending_issue(&field_request.key, field);
    let basis = fact.basis.clone();

    if field_requires_period(field.as_str())
        && (fact.basis.period == ObservationPeriod::Unknown
            || fact.basis.period != field_request.pricing.period)
    {
        let reason = if fact.basis.period == ObservationPeriod::Unknown {
            format!(
                "source returned an unknown observation period for {}",
                field.as_str()
            )
        } else {
            format!(
                "source period {:?} differs from requested period {:?}; no default period is substituted",
                fact.basis.period, field_request.pricing.period
            )
        };
        let issue = field_issue(
            IssueCode::PeriodUnknown,
            &field_request.key,
            field,
            reason,
            "request the source with an explicit matching period",
            true,
        );
        let mut observation = fact.observation.clone();
        observation.value = ObservationValue::Missing(MissingReason::UnknownPeriod);
        let mut processed =
            Processed::undetermined(issue, vec![observation]).with_source_basis(basis);
        if pending_needed {
            processed.extra_issues.push(pending);
        }
        return processed;
    }

    match fact.quality {
        MetricQuality::NotApplicable { rule } => {
            let mut observation = fact.observation.clone();
            observation.value = ObservationValue::Missing(MissingReason::NotApplicable);
            observation.source = SourceRef {
                origin: SourceOrigin::Contract,
                locator: rule,
            };
            Processed::known(observation).with_source_basis(basis)
        }
        MetricQuality::TruncatedHistory => {
            let mut observation = fact.observation.clone();
            observation.value = ObservationValue::Missing(MissingReason::TruncatedHistory);
            let issue = field_issue(
                IssueCode::PnlTruncated,
                &field_request.key,
                field,
                format!(
                    "{} history is truncated and cannot claim a full-period value",
                    field.as_str()
                ),
                "retry when the full P&L history is available",
                true,
            );
            let mut processed =
                Processed::partial(vec![observation], issue).with_source_basis(basis);
            if pending_needed {
                processed.extra_issues.push(pending);
            }
            processed
        }
        MetricQuality::Complete | MetricQuality::PendingVerification => {
            let observation = fact.observation.clone();
            let value = observation.value.clone();
            let mut processed = match &value {
                ObservationValue::Decimal(_)
                | ObservationValue::Boolean(_)
                | ObservationValue::Text(_)
                | ObservationValue::Null => Processed::known(observation),
                ObservationValue::Missing(reason) => {
                    process_missing_reason(&field_request.key, field, observation, *reason)
                }
            }
            .with_source_basis(basis);
            if pending_needed {
                apply_pending(&mut processed, pending);
            }
            processed
        }
    }
}

fn process_missing_reason(
    key: &PositionKey,
    field: &FieldId,
    observation: Observation,
    reason: MissingReason,
) -> Processed {
    match reason {
        MissingReason::SourceNull => {
            let mut normalized = observation;
            normalized.value = ObservationValue::Null;
            Processed::known(normalized)
        }
        MissingReason::FieldAbsent => Processed::known(observation),
        MissingReason::NotApplicable => {
            let mut unproven = observation;
            unproven.value = ObservationValue::Missing(MissingReason::PendingVerification);
            let issue = field_issue(
                IssueCode::PendingVerification,
                key,
                field,
                "not-applicable answer has no rule reference and cannot be asserted",
                "provide a proven not-applicable rule or keep the field unknown",
                false,
            );
            Processed::partial(vec![unproven], issue)
        }
        MissingReason::TruncatedHistory => {
            let issue = field_issue(
                IssueCode::PnlTruncated,
                key,
                field,
                format!(
                    "{} history is truncated and cannot claim a full-period value",
                    field.as_str()
                ),
                "retry when the full P&L history is available",
                true,
            );
            Processed::partial(vec![observation], issue)
        }
        MissingReason::UnknownPeriod => {
            let issue = field_issue(
                IssueCode::PeriodUnknown,
                key,
                field,
                format!("observation period is unknown for {}", field.as_str()),
                "request the source with an explicit observation period",
                true,
            );
            Processed::undetermined(issue, vec![observation])
        }
        MissingReason::RateUnavailable => {
            let issue = field_issue(
                IssueCode::RateUnavailable,
                key,
                field,
                "rate is unavailable; dependent amount or yield is not computed",
                "retry when rate data is available",
                true,
            );
            Processed::partial(vec![observation], issue)
        }
        MissingReason::PriceUnavailable => {
            let issue = field_issue(
                IssueCode::PriceUnavailable,
                key,
                field,
                "price is unavailable; USD value is not computed and principal is not zero",
                "retry when price data is available",
                true,
            );
            Processed::partial(vec![observation], issue)
        }
        MissingReason::Stale => {
            let issue = field_issue(
                IssueCode::StaleData,
                key,
                field,
                "metric data is stale relative to the query target",
                "retry after the source refreshes",
                true,
            );
            Processed::partial(vec![observation], issue)
        }
        MissingReason::StreamHeld => {
            let issue = field_issue(
                IssueCode::StreamHeld,
                key,
                field,
                "source stream is held so coverage is unproven",
                "retry after the stream resumes",
                true,
            );
            Processed::partial(vec![observation], issue)
        }
        MissingReason::PendingVerification => {
            let issue = field_issue(
                IssueCode::PendingVerification,
                key,
                field,
                format!(
                    "field {} is pending verification and cannot be treated as accepted or zero",
                    field.as_str()
                ),
                "verify the field definition before claiming parity",
                false,
            );
            Processed::partial(vec![observation], issue)
        }
        MissingReason::Unsupported => {
            let issue = field_issue(
                IssueCode::UnmappedField,
                key,
                field,
                "metric field is unsupported by the source",
                "use a supported source or map the field",
                false,
            );
            Processed::partial(vec![observation], issue)
        }
        MissingReason::NotComputed => {
            let issue = field_issue(
                IssueCode::UnmappedField,
                key,
                field,
                "value was not computed by the source and is not derived from other metrics",
                "obtain the metric from a source that computes it",
                false,
            );
            Processed::partial(vec![observation], issue)
        }
        MissingReason::Unavailable => {
            let issue = field_issue(
                IssueCode::SourceFailed,
                key,
                field,
                "metric value is unavailable from the source",
                "retry the metrics read",
                true,
            );
            Processed::partial(vec![observation], issue)
        }
    }
}

fn apply_pending(processed: &mut Processed, pending: Issue) {
    match &mut processed.answer {
        FieldAnswer::Known(observation) => {
            let observation = (**observation).clone();
            processed.answer = FieldAnswer::Partial(vec![observation], pending);
        }
        FieldAnswer::Partial(_, issue)
        | FieldAnswer::Unavailable(issue)
        | FieldAnswer::Undetermined(issue) => {
            if issue.code != IssueCode::PendingVerification {
                processed.extra_issues.push(pending);
            }
        }
    }
}

fn slot_range_of(observations: &[Observation]) -> Option<SlotRange> {
    let mut min_slot: Option<Slot> = None;
    let mut max_slot: Option<Slot> = None;
    for observation in observations {
        if let Some(slot) = observation.slot {
            min_slot = Some(match min_slot {
                Some(current) if current <= slot => current,
                _ => slot,
            });
            max_slot = Some(match max_slot {
                Some(current) if current >= slot => current,
                _ => slot,
            });
        }
    }
    min_slot.map(|min| SlotRange::new(Some(min), max_slot))
}
