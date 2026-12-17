//! Portfolio source reader: fetches every requested product section, keeps
//! pagination internal, translates wire fields and errors at the boundary,
//! and returns product observations together with per-section sync evidence.

use std::collections::BTreeSet;

use kamino_agent_data::contracts::{
    EvidenceOutcome, ExternalEvidence, PortfolioReadRequest, StopReason, UnexaminedScope,
};
use kamino_agent_data::shapes::*;

use super::http::{HttpRequest, HttpTransport, TransportError};
use super::task::{
    PortfolioTaskOutcome, aggregate_portfolio_outcome, classify_portfolio_outcome,
    portfolio_read_flow,
};
use super::wire::{
    self, ParsedResponse, ParsedSection, TranslateContext, WireFailure, portfolio_source,
};

pub const DEFAULT_MAX_PAGES: usize = 64;
const DEFAULT_BASE_URL: &str = "https://api.kamino.finance/v1/portfolio";

/// Plugin configuration. Only a network with a trusted source mapping is
/// accepted; unsupported networks are reported and never mapped to mainnet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortfolioConfig {
    pub base_url: String,
    pub max_pages: usize,
}

impl Default for PortfolioConfig {
    fn default() -> Self {
        Self {
            base_url: DEFAULT_BASE_URL.to_string(),
            max_pages: DEFAULT_MAX_PAGES,
        }
    }
}

impl PortfolioConfig {
    pub fn new(base_url: impl Into<String>) -> Self {
        Self {
            base_url: base_url.into(),
            max_pages: DEFAULT_MAX_PAGES,
        }
    }

    pub fn with_max_pages(mut self, max_pages: usize) -> Self {
        self.max_pages = max_pages.max(1);
        self
    }

    fn network_segment(&self, network: Network) -> Option<&'static str> {
        match network {
            Network::MainnetBeta => Some("mainnet-beta"),
            Network::Devnet | Network::Testnet => None,
        }
    }
}

/// Pure pagination judgement: decide whether a section continues, stops for
/// budget, lacks a continuation cursor, or repeats a cursor. `None` means the
/// page was the final page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PageContinuation {
    Continue(String),
    StopLimitReached,
    StopMissingCursor,
    StopDuplicateCursor,
}

pub fn decide_page_continuation(
    has_next_page: bool,
    pages_loaded: usize,
    max_pages: usize,
    next_cursor: Option<&str>,
    requested_cursors: &BTreeSet<String>,
) -> Option<PageContinuation> {
    if !has_next_page {
        return None;
    }
    if pages_loaded >= max_pages {
        return Some(PageContinuation::StopLimitReached);
    }
    match next_cursor {
        None => Some(PageContinuation::StopMissingCursor),
        Some(next) if next.is_empty() || requested_cursors.contains(next) => {
            Some(PageContinuation::StopDuplicateCursor)
        }
        Some(next) => Some(PageContinuation::Continue(next.to_string())),
    }
}

/// Portfolio plugin task implementation over an injected HTTP transport.
pub struct PortfolioTask<'a> {
    transport: &'a dyn HttpTransport,
    config: PortfolioConfig,
}

impl<'a> PortfolioTask<'a> {
    pub fn new(transport: &'a dyn HttpTransport, config: PortfolioConfig) -> Self {
        Self { transport, config }
    }

    /// Run the task through its declared state machine, returning terminal
    /// state, result class and evidence for boundary conversion.
    pub fn run(&self, request: &PortfolioReadRequest, read_at: Timestamp) -> PortfolioTaskOutcome {
        let mut reader = Reader {
            transport: self.transport,
            config: &self.config,
            request,
            read_at,
            source: portfolio_source(&self.config.base_url),
            observations: Vec::new(),
            issues: Vec::new(),
            unexamined: Vec::new(),
            stop_reasons: Vec::new(),
            had_responded: false,
            had_gap_issue: false,
            seen_unknown_products: BTreeSet::new(),
            processed_unknown_sections: BTreeSet::new(),
            flow: portfolio_read_flow::State::Accepted,
        };
        reader.run()
    }
}

/// Task-shaped entry point used by the host adapter.
pub fn run_portfolio_task(
    transport: &dyn HttpTransport,
    config: &PortfolioConfig,
    request: &PortfolioReadRequest,
    read_at: Timestamp,
) -> PortfolioTaskOutcome {
    PortfolioTask::new(transport, config.clone()).run(request, read_at)
}

/// Convenience entry point used by plugin tests and fixtures.
pub fn collect_portfolio(
    transport: &dyn HttpTransport,
    config: &PortfolioConfig,
    request: &PortfolioReadRequest,
    read_at: Timestamp,
) -> ExternalEvidence {
    run_portfolio_task(transport, config, request, read_at).evidence
}

struct Reader<'a> {
    transport: &'a dyn HttpTransport,
    config: &'a PortfolioConfig,
    request: &'a PortfolioReadRequest,
    read_at: Timestamp,
    source: SourceRef,
    observations: Vec<Observation>,
    issues: Vec<Issue>,
    unexamined: Vec<UnexaminedScope>,
    stop_reasons: Vec<StopReason>,
    had_responded: bool,
    had_gap_issue: bool,
    seen_unknown_products: BTreeSet<String>,
    processed_unknown_sections: BTreeSet<String>,
    flow: portfolio_read_flow::State,
}

impl<'a> Reader<'a> {
    fn advance(&mut self, event: portfolio_read_flow::Event) {
        let from = self.flow;
        self.flow = from.step(event).unwrap_or_else(|| {
            panic!(
                "portfolio_read_flow has no cell from {:?} on {:?}",
                from, event
            )
        });
    }

    fn run(&mut self) -> PortfolioTaskOutcome {
        let requested = if self.request.sections.is_empty() {
            PortfolioSection::ALL.to_vec()
        } else {
            self.request.sections.clone()
        };
        let mut sections = Vec::new();
        let network = self.request.target.scope.network;
        let Some(network_segment) = self.config.network_segment(network) else {
            let issue = Issue {
                code: IssueCode::UnsupportedNetwork,
                affected: vec![AffectedItem::All],
                reason: "requested network has no trusted portfolio source mapping; mainnet was not substituted"
                    .to_string(),
                next_step: "use a supported network or add a verified source mapping".to_string(),
                retryable: false,
            };
            for section in &requested {
                let mut section_issue = issue.clone();
                section_issue.affected = vec![AffectedItem::Section(*section)];
                sections.push(SectionEvidence {
                    section: *section,
                    indexed: None,
                    applied_slot: None,
                    min_slot: None,
                    read_at: self.read_at,
                    price_updated_at: None,
                    equity_updated_at: None,
                    stream_held: false,
                    outcome: SectionOutcome::Unsupported,
                    issue: Some(section_issue.clone()),
                });
                self.unexamined.push(UnexaminedScope {
                    description: format!(
                        "section {} was not requested because network {} is unsupported",
                        section.as_str(),
                        network
                    ),
                    section: Some(*section),
                });
            }
            self.issues.push(issue);
            self.advance(portfolio_read_flow::Event::NetworkUnsupported);
            let evidence = ExternalEvidence {
                target: self.request.target.clone(),
                source: self.source.clone(),
                outcome: EvidenceOutcome::Unsupported,
                observations: Vec::new(),
                sections,
                accounts: Vec::new(),
                issues: self.issues.clone(),
                unexamined: self.unexamined.clone(),
                observed_at: self.read_at,
                slot_range: None,
            };
            return PortfolioTaskOutcome::new(self.flow, evidence);
        };

        self.advance(portfolio_read_flow::Event::Begin);
        let mut seen_requested = BTreeSet::new();
        for section in requested {
            if !seen_requested.insert(section) {
                continue;
            }
            self.advance(portfolio_read_flow::Event::BeginSection);
            let evidence = self.read_section(section, network_segment);
            sections.push(evidence);
        }

        let slot_range = slot_range(&sections);
        let outcome = self.aggregate_outcome();
        self.advance(portfolio_read_flow::Event::Finalize);
        let (result_class, terminal_event) = classify_portfolio_outcome(outcome);
        self.advance(terminal_event);
        debug_assert_eq!(
            self.flow,
            result_class.terminal_state(),
            "portfolio task terminal state must match its declared result class"
        );
        let evidence = ExternalEvidence {
            target: self.request.target.clone(),
            source: self.source.clone(),
            outcome,
            observations: self.observations.clone(),
            sections,
            accounts: Vec::new(),
            issues: self.issues.clone(),
            unexamined: self.unexamined.clone(),
            observed_at: self.read_at,
            slot_range,
        };
        PortfolioTaskOutcome::new(self.flow, evidence)
    }

    fn aggregate_outcome(&self) -> EvidenceOutcome {
        let first_stop = self.stop_reasons.first().copied();
        let all_stops_equal = self
            .stop_reasons
            .iter()
            .all(|reason| Some(*reason) == first_stop);
        aggregate_portfolio_outcome(
            first_stop,
            all_stops_equal,
            self.had_responded,
            self.had_gap_issue,
        )
    }

    fn push_issue(&mut self, issue: Issue) {
        if !self.issues.contains(&issue) {
            self.issues.push(issue);
        }
    }

    fn section_issue(
        &mut self,
        code: IssueCode,
        section: PortfolioSection,
        reason: &str,
        next_step: &str,
        retryable: bool,
    ) -> Issue {
        let issue = Issue {
            code,
            affected: vec![AffectedItem::Section(section)],
            reason: reason.to_string(),
            next_step: next_step.to_string(),
            retryable,
        };
        self.push_issue(issue.clone());
        issue
    }

    fn push_stop(&mut self, reason: StopReason) {
        self.stop_reasons.push(reason);
    }

    fn read_section(
        &mut self,
        section: PortfolioSection,
        network_segment: &str,
    ) -> SectionEvidence {
        let mut indexed: Option<bool> = None;
        let mut applied_slot: Option<Slot> = None;
        let mut min_slot: Option<Slot> = None;
        let mut price_updated_at: Option<Timestamp> = None;
        let mut equity_updated_at: Option<Timestamp> = None;
        let mut stream_held = false;
        let mut section_price_available = true;
        let mut section_rate_available = true;
        let mut section_outcome: Option<SectionOutcome> = None;
        let mut section_issue: Option<Issue> = None;
        let mut responded_page = false;
        let mut record_count = 0usize;
        let mut row_offset = 0usize;
        let mut pages_loaded = 0usize;
        let mut cursor: Option<String> = None;
        let mut requested_cursors = BTreeSet::new();

        loop {
            let url = self.section_url(network_segment, section, cursor.as_deref());
            let response = match self.transport.send(&HttpRequest::get(url)) {
                Ok(response) => response,
                Err(error) => {
                    let failure = match error {
                        TransportError::Timeout => WireFailure::Timeout,
                        TransportError::ConnectionFailed => WireFailure::SourceFailed,
                    };
                    self.record_failure(
                        section,
                        failure,
                        &mut section_outcome,
                        &mut section_issue,
                        responded_page,
                        format!("section {} request failed", section.as_str()),
                    );
                    self.advance(portfolio_read_flow::Event::SectionFailed);
                    break;
                }
            };

            if !(200..=299).contains(&response.status) {
                if response.status == 404 {
                    let issue = self.section_issue(
                        IssueCode::MissingSection,
                        section,
                        "source did not return the requested product section",
                        "retry or verify the section mapping for this source",
                        true,
                    );
                    self.push_stop(StopReason::SourceFailed);
                    self.unexamined.push(UnexaminedScope {
                        description: format!(
                            "section {} was missing from the source response",
                            section.as_str()
                        ),
                        section: Some(section),
                    });
                    section_outcome = Some(if responded_page {
                        SectionOutcome::Responded
                    } else {
                        SectionOutcome::Missing
                    });
                    section_issue = Some(issue);
                    self.had_gap_issue = true;
                    self.advance(portfolio_read_flow::Event::SectionFailed);
                    break;
                }
                let failure = match response.status {
                    401 | 403 => WireFailure::Rejected,
                    408 | 504 => WireFailure::Timeout,
                    429 => WireFailure::LimitReached,
                    400..=499 => WireFailure::Rejected,
                    _ => WireFailure::SourceFailed,
                };
                self.record_failure(
                    section,
                    failure,
                    &mut section_outcome,
                    &mut section_issue,
                    responded_page,
                    format!(
                        "section {} returned HTTP status {}",
                        section.as_str(),
                        response.status
                    ),
                );
                self.advance(portfolio_read_flow::Event::SectionFailed);
                break;
            }

            let parsed = match wire::parse_response(&response.body, section) {
                Ok(parsed) => parsed,
                Err(()) => {
                    self.record_failure(
                        section,
                        WireFailure::DecodeFailure,
                        &mut section_outcome,
                        &mut section_issue,
                        responded_page,
                        format!(
                            "section {} response body was not valid JSON",
                            section.as_str()
                        ),
                    );
                    self.advance(portfolio_read_flow::Event::SectionFailed);
                    break;
                }
            };

            if let Some(wallet) = parsed.wallet.as_deref()
                && wallet != self.request.target.wallet.as_str()
            {
                let issue = self.section_issue(
                    IssueCode::OwnerMismatch,
                    section,
                    "source response wallet did not match the frozen query target",
                    "verify the source wallet context and retry; results for another wallet are not attributed",
                    false,
                );
                self.push_stop(StopReason::SourceFailed);
                self.unexamined.push(UnexaminedScope {
                    description: format!(
                        "section {} response was rejected because its wallet did not match the frozen target",
                        section.as_str()
                    ),
                    section: Some(section),
                });
                section_outcome = Some(if responded_page {
                    SectionOutcome::Responded
                } else {
                    SectionOutcome::Failed
                });
                section_issue = Some(issue);
                self.had_gap_issue = true;
                self.advance(portfolio_read_flow::Event::SectionFailed);
                break;
            }

            self.process_unknown(&parsed, section, &mut section_issue);

            let Some(parsed_section) = parsed.section else {
                let issue = self.section_issue(
                    IssueCode::MissingSection,
                    section,
                    "source did not return the requested product section",
                    "retry or verify the section mapping for this source",
                    true,
                );
                self.push_stop(StopReason::SourceFailed);
                self.unexamined.push(UnexaminedScope {
                    description: format!(
                        "section {} was missing from the source response",
                        section.as_str()
                    ),
                    section: Some(section),
                });
                section_outcome = Some(if responded_page {
                    SectionOutcome::Responded
                } else {
                    SectionOutcome::Missing
                });
                section_issue = Some(issue);
                self.had_gap_issue = true;
                self.advance(portfolio_read_flow::Event::SectionFailed);
                break;
            };

            if let Some(failure) = parsed_section.explicit_failure
                && parsed_section.records.is_empty()
            {
                let issue = self.failure_issue(
                    section,
                    failure,
                    "source reported a failed section response",
                );
                self.push_stop(failure.stop_reason());
                self.unexamined.push(UnexaminedScope {
                    description: format!(
                        "section {} was not read because the source reported failure",
                        section.as_str()
                    ),
                    section: Some(section),
                });
                section_outcome = Some(if responded_page {
                    SectionOutcome::Responded
                } else {
                    SectionOutcome::Failed
                });
                section_issue = Some(issue);
                self.had_gap_issue = true;
                self.advance(portfolio_read_flow::Event::SectionFailed);
                break;
            }

            merge_page_evidence(
                &parsed_section,
                &mut indexed,
                &mut applied_slot,
                &mut min_slot,
                &mut price_updated_at,
                &mut equity_updated_at,
                &mut stream_held,
            );
            if parsed_section.price_available == Some(false) {
                section_price_available = false;
                let issue = self.section_issue(
                    IssueCode::PriceUnavailable,
                    section,
                    "source reported price data unavailable; USD values are not computed or zeroed",
                    "retry when price data is available",
                    true,
                );
                if section_issue.is_none() {
                    section_issue = Some(issue);
                }
                self.had_gap_issue = true;
            }
            if parsed_section.rate_available == Some(false) {
                section_rate_available = false;
                let issue = self.section_issue(
                    IssueCode::RateUnavailable,
                    section,
                    "source reported rate or conversion data unavailable; dependent quantities are not zeroed",
                    "retry when conversion data is available",
                    true,
                );
                if section_issue.is_none() {
                    section_issue = Some(issue);
                }
                self.had_gap_issue = true;
            }
            if let Some(failure) = parsed_section.explicit_failure {
                let issue = self.failure_issue(
                    section,
                    failure,
                    "source reported a failure while still returning partial records",
                );
                self.push_stop(failure.stop_reason());
                if section_issue.is_none() {
                    section_issue = Some(issue);
                }
                self.had_gap_issue = true;
            }

            let page_slot = parsed_section.applied_slot.or(applied_slot);
            let page_data_time = parsed_section
                .equity_updated_at
                .or(parsed_section.price_updated_at);
            for (index, record) in parsed_section.records.iter().enumerate() {
                let translation = {
                    let ctx = TranslateContext {
                        target: &self.request.target,
                        section,
                        read_at: self.read_at,
                        slot: page_slot,
                        data_time: page_data_time,
                        source: &self.source,
                        row_index: row_offset + index,
                        price_available: section_price_available,
                        rate_available: section_rate_available,
                    };
                    wire::translate_record(&ctx, record)
                };
                for issue in &translation.issues {
                    self.push_issue(issue.clone());
                    self.had_gap_issue = true;
                    if section_issue.is_none() {
                        section_issue = Some(issue.clone());
                    }
                }
                self.observations.extend(translation.observations);
            }
            row_offset += parsed_section.records.len();
            record_count += parsed_section.records.len();
            responded_page = true;
            pages_loaded += 1;
            self.advance(portfolio_read_flow::Event::PageLoaded);

            match decide_page_continuation(
                parsed_section.has_next_page,
                pages_loaded,
                self.config.max_pages,
                parsed_section.next_cursor.as_deref(),
                &requested_cursors,
            ) {
                None => {
                    self.advance(portfolio_read_flow::Event::SectionEnded);
                    break;
                }
                Some(PageContinuation::Continue(next)) => {
                    requested_cursors.insert(next.clone());
                    cursor = Some(next);
                    self.advance(portfolio_read_flow::Event::NextPage);
                    continue;
                }
                Some(PageContinuation::StopLimitReached) => {
                    let issue = self.section_issue(
                        IssueCode::LimitReached,
                        section,
                        "pagination page limit reached before the section ended",
                        "retry with a higher read budget or narrower scope",
                        true,
                    );
                    self.push_stop(StopReason::LimitReached);
                    self.unexamined.push(UnexaminedScope {
                        description: format!(
                            "section {} pagination stopped after {} pages due to the page limit",
                            section.as_str(),
                            pages_loaded
                        ),
                        section: Some(section),
                    });
                    if section_issue.is_none() {
                        section_issue = Some(issue);
                    }
                    self.had_gap_issue = true;
                    self.advance(portfolio_read_flow::Event::BudgetExhausted);
                    break;
                }
                Some(PageContinuation::StopMissingCursor) => {
                    let issue = self.section_issue(
                        IssueCode::PaginationInterrupted,
                        section,
                        "source reported another page without a continuation cursor",
                        "retry the section read",
                        true,
                    );
                    self.push_stop(StopReason::PaginationInterrupted);
                    self.unexamined.push(UnexaminedScope {
                        description: format!(
                            "section {} page after page {} has no cursor",
                            section.as_str(),
                            pages_loaded
                        ),
                        section: Some(section),
                    });
                    if section_issue.is_none() {
                        section_issue = Some(issue);
                    }
                    self.had_gap_issue = true;
                    self.advance(portfolio_read_flow::Event::SectionFailed);
                    break;
                }
                Some(PageContinuation::StopDuplicateCursor) => {
                    let issue = self.section_issue(
                        IssueCode::DuplicateCursor,
                        section,
                        "pagination cursor repeated or was empty; continuation stopped",
                        "retry the section read with a corrected source response",
                        true,
                    );
                    self.push_stop(StopReason::DuplicateCursor);
                    self.unexamined.push(UnexaminedScope {
                        description: format!(
                            "section {} pagination stopped at a duplicate cursor",
                            section.as_str()
                        ),
                        section: Some(section),
                    });
                    if section_issue.is_none() {
                        section_issue = Some(issue);
                    }
                    self.had_gap_issue = true;
                    self.advance(portfolio_read_flow::Event::DuplicateCursorStop);
                    break;
                }
            }
        }
        debug_assert_eq!(self.flow, portfolio_read_flow::State::ReadingSections);

        let outcome = section_outcome.unwrap_or(if responded_page {
            SectionOutcome::Responded
        } else {
            SectionOutcome::Failed
        });
        if outcome == SectionOutcome::Responded {
            self.had_responded = true;
            if indexed == Some(false) && (applied_slot.is_none() || min_slot.is_none()) {
                let issue = self.section_issue(
                    IssueCode::IndexedFalseUnproven,
                    section,
                    "source reported indexed=false without enough slot scope evidence to prove an empty set",
                    "retry when scope and slot evidence are available",
                    true,
                );
                section_issue = Some(issue);
                self.had_gap_issue = true;
            }
            if indexed == Some(false) && record_count > 0 {
                let issue = self.section_issue(
                    IssueCode::IndexedFalseUnproven,
                    section,
                    "source reported indexed=false while also returning records; empty scope is contradictory",
                    "retry after the source index state is corrected",
                    true,
                );
                section_issue = Some(issue);
                self.had_gap_issue = true;
            }
            if applied_slot.is_none() {
                let issue = self.section_issue(
                    IssueCode::AppliedSlotUnknown,
                    section,
                    "section response did not provide an applied slot or equivalent evidence",
                    "retry when the section sync slot is reported",
                    true,
                );
                section_issue = Some(issue);
                self.had_gap_issue = true;
            }
            if let (Some(applied), Some(min)) = (applied_slot, min_slot)
                && applied < min
            {
                let issue = self.section_issue(
                    IssueCode::SyncLag,
                    section,
                    "section applied slot is behind the source minimum slot",
                    "retry after the section index catches up",
                    true,
                );
                section_issue = Some(issue);
                self.had_gap_issue = true;
            }
            if stream_held {
                let issue = self.section_issue(
                    IssueCode::StreamHeld,
                    section,
                    "withdrawal ticket stream is held; coverage is not proven even when other sections succeed",
                    "retry after the stream resumes",
                    true,
                );
                section_issue = Some(issue);
                self.had_gap_issue = true;
            }
        }

        SectionEvidence {
            section,
            indexed,
            applied_slot,
            min_slot,
            read_at: self.read_at,
            price_updated_at,
            equity_updated_at,
            stream_held,
            outcome,
            issue: section_issue,
        }
    }

    fn record_failure(
        &mut self,
        section: PortfolioSection,
        failure: WireFailure,
        section_outcome: &mut Option<SectionOutcome>,
        section_issue: &mut Option<Issue>,
        responded_page: bool,
        context: String,
    ) {
        let (issue, stop_reason) = if responded_page {
            let issue = self.section_issue(
                IssueCode::PaginationInterrupted,
                section,
                &format!("{context}; earlier pages were kept and continuation stopped"),
                "retry the section read",
                true,
            );
            (issue, StopReason::PaginationInterrupted)
        } else {
            let issue = self.failure_issue(section, failure, &context);
            (issue, failure.stop_reason())
        };
        self.push_stop(stop_reason);
        self.unexamined.push(UnexaminedScope {
            description: format!(
                "{}: section {} was not fully read",
                context,
                section.as_str()
            ),
            section: Some(section),
        });
        *section_outcome = Some(if responded_page {
            SectionOutcome::Responded
        } else {
            SectionOutcome::Failed
        });
        *section_issue = Some(issue);
        self.had_gap_issue = true;
    }

    fn failure_issue(
        &mut self,
        section: PortfolioSection,
        failure: WireFailure,
        context: &str,
    ) -> Issue {
        let (next_step, retryable) = match failure {
            WireFailure::Timeout => ("retry when the source responds", true),
            WireFailure::LimitReached => ("retry later with a bounded read budget", true),
            WireFailure::Rejected => ("check the public source access policy", false),
            WireFailure::Unsupported => ("use a supported network/source mapping", false),
            WireFailure::SourceFailed => ("retry the section read", true),
            WireFailure::DecodeFailure => ("retry after the source payload is corrected", true),
        };
        self.section_issue(failure.issue_code(), section, context, next_step, retryable)
    }

    fn process_unknown(
        &mut self,
        parsed: &ParsedResponse,
        requested_section: PortfolioSection,
        section_issue: &mut Option<Issue>,
    ) {
        for entry in &parsed.unknown_products {
            let key = format!("{:?}|{:?}", entry.name, entry.id);
            if !self.seen_unknown_products.insert(key) {
                continue;
            }
            let translation = {
                let ctx = TranslateContext {
                    target: &self.request.target,
                    section: requested_section,
                    read_at: self.read_at,
                    slot: None,
                    data_time: None,
                    source: &self.source,
                    row_index: 0,
                    price_available: true,
                    rate_available: true,
                };
                wire::translate_unknown_product_parts(&ctx, entry.name.clone(), entry.id.clone())
            };
            self.merge_translation(translation, section_issue);
        }
        for (name, records) in &parsed.unknown_sections {
            if !self.processed_unknown_sections.insert(name.clone()) {
                continue;
            }
            for (index, record) in records.iter().enumerate() {
                let has_name = record
                    .get_any(&["name", "product_name", "productName"])
                    .and_then(|value| value.as_str())
                    .is_some();
                let translation = {
                    let ctx = TranslateContext {
                        target: &self.request.target,
                        section: requested_section,
                        read_at: self.read_at,
                        slot: None,
                        data_time: None,
                        source: &self.source,
                        row_index: index,
                        price_available: true,
                        rate_available: true,
                    };
                    if has_name {
                        wire::translate_unknown_product(&ctx, record)
                    } else {
                        wire::translate_unknown_product_parts(
                            &ctx,
                            Some(name.clone()),
                            Some(format!("row:{index}")),
                        )
                    }
                };
                self.merge_translation(translation, section_issue);
            }
        }
    }

    fn merge_translation(
        &mut self,
        translation: wire::RecordTranslation,
        section_issue: &mut Option<Issue>,
    ) {
        for issue in &translation.issues {
            self.push_issue(issue.clone());
            self.had_gap_issue = true;
            if section_issue.is_none() {
                *section_issue = Some(issue.clone());
            }
        }
        self.observations.extend(translation.observations);
    }

    fn section_url(
        &self,
        network_segment: &str,
        section: PortfolioSection,
        cursor: Option<&str>,
    ) -> String {
        let base = self.config.base_url.trim_end_matches('/');
        let mut url = format!(
            "{}/{}/{}/{}?section={}",
            base,
            network_segment,
            self.request.target.wallet.as_str(),
            "positions",
            encode_query_value(section.as_str())
        );
        if let Some(cursor) = cursor {
            url.push_str("&cursor=");
            url.push_str(&encode_query_value(cursor));
        }
        url
    }
}

fn merge_page_evidence(
    page: &ParsedSection,
    indexed: &mut Option<bool>,
    applied_slot: &mut Option<Slot>,
    min_slot: &mut Option<Slot>,
    price_updated_at: &mut Option<Timestamp>,
    equity_updated_at: &mut Option<Timestamp>,
    stream_held: &mut bool,
) {
    if let Some(page_indexed) = page.indexed {
        *indexed = Some(match *indexed {
            Some(existing) => existing && page_indexed,
            None => page_indexed,
        });
    }
    if let Some(slot) = page.applied_slot {
        *applied_slot = Some(match *applied_slot {
            Some(existing) if existing >= slot => existing,
            _ => slot,
        });
    }
    if let Some(slot) = page.min_slot {
        *min_slot = Some(match *min_slot {
            Some(existing) if existing >= slot => existing,
            _ => slot,
        });
    }
    if let Some(timestamp) = page.price_updated_at {
        *price_updated_at = Some(match *price_updated_at {
            Some(existing) if existing >= timestamp => existing,
            _ => timestamp,
        });
    }
    if let Some(timestamp) = page.equity_updated_at {
        *equity_updated_at = Some(match *equity_updated_at {
            Some(existing) if existing >= timestamp => existing,
            _ => timestamp,
        });
    }
    *stream_held = *stream_held || page.stream_held;
}

fn slot_range(sections: &[SectionEvidence]) -> Option<SlotRange> {
    let mut min = None;
    let mut max = None;
    for section in sections {
        if let Some(slot) = section.applied_slot {
            min = Some(match min {
                Some(existing) if existing <= slot => existing,
                _ => slot,
            });
            max = Some(match max {
                Some(existing) if existing >= slot => existing,
                _ => slot,
            });
        }
    }
    match (min, max) {
        (None, None) => None,
        (min, max) => Some(SlotRange::new(min, max)),
    }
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
