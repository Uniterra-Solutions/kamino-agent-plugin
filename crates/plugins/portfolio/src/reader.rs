//! Portfolio source reader: issues one GET request for all requested sections,
//! translates the real response sections and errors at the boundary, and
//! returns product observations together with per-section sync evidence.

use std::collections::BTreeSet;

use uniclaviger_data::contracts::{
    EvidenceOutcome, ExternalEvidence, PortfolioReadRequest, StopReason, UnexaminedScope,
};
use uniclaviger_data::positions::MintDecimalsCatalog;
use uniclaviger_data::shapes::*;

use super::http::{HttpRequest, HttpTransport, TransportError};
use super::task::{
    PortfolioTaskOutcome, aggregate_portfolio_outcome, classify_portfolio_outcome,
    portfolio_read_flow,
};
use super::wire::{self, ParsedResponse, TranslateContext, WireFailure, portfolio_source};

/// Plugin configuration carrying the one Host-validated Portfolio API base URL.
/// The plugin never selects a default or alternate endpoint; only mainnet-beta
/// has a trusted portfolio mapping, and unsupported networks are reported and
/// never mapped to mainnet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortfolioConfig {
    base_url: String,
}

impl PortfolioConfig {
    pub fn new(base_url: impl Into<String>) -> Self {
        Self {
            base_url: base_url.into(),
        }
    }

    fn request_url(&self, wallet: &WalletAddress) -> String {
        format!(
            "{}/portfolio/{}",
            self.base_url.trim_end_matches('/'),
            wallet.as_str()
        )
    }
}

/// Portfolio plugin task implementation over an injected HTTP transport.
pub struct PortfolioTask<'a> {
    transport: &'a dyn HttpTransport,
    config: PortfolioConfig,
    mint_decimals: &'a MintDecimalsCatalog,
}

impl<'a> PortfolioTask<'a> {
    #[rustfmt::skip]
    pub fn new(transport: &'a dyn HttpTransport, config: PortfolioConfig, mint_decimals: &'a MintDecimalsCatalog) -> Self {
        Self {
            transport,
            config,
            mint_decimals,
        }
    }

    /// Run the task through its declared state machine, returning terminal
    /// state, result class and evidence for boundary conversion.
    pub fn run(&self, request: &PortfolioReadRequest, read_at: Timestamp) -> PortfolioTaskOutcome {
        let source = portfolio_source(&self.config.request_url(&request.target.wallet));
        let mut reader = Reader {
            transport: self.transport,
            config: &self.config,
            mint_decimals: self.mint_decimals,
            request,
            read_at,
            source,
            observations: Vec::new(),
            sections: Vec::new(),
            issues: Vec::new(),
            unexamined: Vec::new(),
            stop_reasons: Vec::new(),
            had_responded: false,
            had_gap_issue: false,
            flow: portfolio_read_flow::State::Accepted,
        };
        reader.run()
    }
}

struct Reader<'a> {
    transport: &'a dyn HttpTransport,
    config: &'a PortfolioConfig,
    mint_decimals: &'a MintDecimalsCatalog,
    request: &'a PortfolioReadRequest,
    read_at: Timestamp,
    source: SourceRef,
    observations: Vec<Observation>,
    sections: Vec<SectionEvidence>,
    issues: Vec<Issue>,
    unexamined: Vec<UnexaminedScope>,
    stop_reasons: Vec<StopReason>,
    had_responded: bool,
    had_gap_issue: bool,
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
            let mut seen = BTreeSet::new();
            self.request
                .sections
                .iter()
                .copied()
                .filter(|section| seen.insert(*section))
                .collect()
        };
        let network = self.request.target.scope.network;

        if network != Network::MainnetBeta {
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
                self.sections.push(SectionEvidence {
                    section: *section,
                    indexed: None,
                    applied_slot: None,
                    min_slot: None,
                    read_at: self.read_at,
                    price_updated_at: None,
                    equity_updated_at: None,
                    stream_held: false,
                    outcome: SectionOutcome::Unsupported,
                    issue: Some(section_issue),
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
                sections: self.sections.clone(),
                accounts: Vec::new(),
                issues: self.issues.clone(),
                unexamined: self.unexamined.clone(),
                observed_at: self.read_at,
                slot_range: None,
            };
            return PortfolioTaskOutcome::new(self.flow, evidence);
        }

        self.advance(portfolio_read_flow::Event::Begin);
        let url = self.config.request_url(&self.request.target.wallet);
        let response = match self.transport.send(&HttpRequest::get(url)) {
            Ok(response) => response,
            Err(error) => {
                let failure = match error {
                    TransportError::Timeout => WireFailure::Timeout,
                    TransportError::ConnectionFailed => WireFailure::SourceFailed,
                };
                self.fail_all(
                    &requested,
                    failure,
                    false,
                    "portfolio request failed before a response was received",
                );
                self.advance(portfolio_read_flow::Event::RequestFailed);
                return self.finish();
            }
        };

        if response.status == 404 {
            self.fail_all(
                &requested,
                WireFailure::SourceFailed,
                true,
                "source did not return the portfolio response (HTTP 404)",
            );
            self.advance(portfolio_read_flow::Event::RequestFailed);
            return self.finish();
        }
        if !(200..=299).contains(&response.status) {
            let failure = match response.status {
                401 | 403 => WireFailure::Rejected,
                408 | 504 => WireFailure::Timeout,
                429 => WireFailure::LimitReached,
                400..=499 => WireFailure::Rejected,
                _ => WireFailure::SourceFailed,
            };
            self.fail_all(
                &requested,
                failure,
                false,
                &format!("portfolio request returned HTTP status {}", response.status),
            );
            self.advance(portfolio_read_flow::Event::RequestFailed);
            return self.finish();
        }

        let parsed = match wire::parse_response(&response.body) {
            Ok(parsed) => parsed,
            Err(()) => {
                self.fail_all(
                    &requested,
                    WireFailure::DecodeFailure,
                    false,
                    "portfolio response body did not match the real wire shape",
                );
                self.advance(portfolio_read_flow::Event::RequestFailed);
                return self.finish();
            }
        };

        self.advance(portfolio_read_flow::Event::ResponseReceived);
        self.process_parsed(&requested, &parsed);
        self.advance(portfolio_read_flow::Event::SectionsChecked);
        self.finish()
    }

    fn finish(&mut self) -> PortfolioTaskOutcome {
        let slot_range = slot_range(&self.sections);
        let outcome = self.aggregate_outcome();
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
            sections: self.sections.clone(),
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

    fn push_stop(&mut self, reason: StopReason) {
        self.stop_reasons.push(reason);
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

    #[allow(clippy::too_many_arguments)]
    fn note_section_issue(
        &mut self,
        section: PortfolioSection,
        code: IssueCode,
        reason: &str,
        next_step: &str,
        retryable: bool,
        first: &mut Option<Issue>,
        had_gap: &mut bool,
    ) {
        let issue = self.section_issue(code, section, reason, next_step, retryable);
        if first.is_none() {
            *first = Some(issue);
        }
        *had_gap = true;
    }

    fn failure_next_step(failure: WireFailure) -> (&'static str, bool) {
        match failure {
            WireFailure::Timeout => ("retry when the source responds", true),
            WireFailure::LimitReached => ("retry later with a bounded read budget", true),
            WireFailure::Rejected => ("check the public source access policy", false),
            WireFailure::SourceFailed => ("retry the portfolio read", true),
            WireFailure::DecodeFailure => ("retry after the source payload is corrected", true),
        }
    }

    fn fail_all(
        &mut self,
        requested: &[PortfolioSection],
        failure: WireFailure,
        missing_section: bool,
        context: &str,
    ) {
        let (code, stop_reason, outcome) = if missing_section {
            (
                IssueCode::MissingSection,
                StopReason::SourceFailed,
                SectionOutcome::Missing,
            )
        } else {
            (
                failure.issue_code(),
                failure.stop_reason(),
                SectionOutcome::Failed,
            )
        };
        let (next_step, retryable) = if missing_section {
            (
                "retry or verify the portfolio endpoint for this source",
                true,
            )
        } else {
            Self::failure_next_step(failure)
        };
        for section in requested {
            let issue = self.section_issue(code, *section, context, next_step, retryable);
            self.push_stop(stop_reason);
            self.unexamined.push(UnexaminedScope {
                description: format!(
                    "section {} was not read because {}",
                    section.as_str(),
                    context
                ),
                section: Some(*section),
            });
            self.sections.push(SectionEvidence {
                section: *section,
                indexed: None,
                applied_slot: None,
                min_slot: None,
                read_at: self.read_at,
                price_updated_at: None,
                equity_updated_at: None,
                stream_held: false,
                outcome,
                issue: Some(issue),
            });
        }
        self.had_gap_issue = true;
    }

    fn process_parsed(&mut self, requested: &[PortfolioSection], parsed: &ParsedResponse) {
        if let Some(wallet) = parsed.wallet.as_deref()
            && wallet != self.request.target.wallet.as_str()
        {
            for section in requested {
                let issue = self.section_issue(
                    IssueCode::OwnerMismatch,
                    *section,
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
                    section: Some(*section),
                });
                self.sections.push(SectionEvidence {
                    section: *section,
                    indexed: None,
                    applied_slot: None,
                    min_slot: None,
                    read_at: self.read_at,
                    price_updated_at: None,
                    equity_updated_at: None,
                    stream_held: false,
                    outcome: SectionOutcome::Failed,
                    issue: Some(issue),
                });
            }
            self.had_gap_issue = true;
            return;
        }

        self.process_unknown_arrays(requested, parsed);

        for section in requested {
            let evidence = self.read_section_success(*section, parsed);
            self.sections.push(evidence);
        }
    }

    fn process_unknown_arrays(&mut self, requested: &[PortfolioSection], parsed: &ParsedResponse) {
        if parsed.unknown_arrays.is_empty() {
            return;
        }
        let unknown_section = requested
            .first()
            .copied()
            .unwrap_or(PortfolioSection::Lending);
        for (key, items) in &parsed.unknown_arrays {
            for (index, item) in items.iter().enumerate() {
                let item_name = item
                    .get_any(&["name", "product_name", "productName", "label"])
                    .and_then(|value| value.as_str())
                    .map(str::to_string);
                let item_id = item
                    .get_any(&["id", "product_id", "productId", "address"])
                    .and_then(|value| value.as_str())
                    .map(str::to_string);
                let translation = {
                    let ctx = TranslateContext {
                        target: &self.request.target,
                        section: unknown_section,
                        read_at: self.read_at,
                        slot: None,
                        data_time: Some(parsed.timestamp),
                        source: &self.source,
                        row_index: index,
                        price_available: true,
                        rate_available: true,
                        mint_decimals: self.mint_decimals,
                    };
                    if item_name.is_some() || item_id.is_some() {
                        wire::translate_unknown_product_parts(&ctx, item_name, item_id)
                    } else {
                        wire::translate_unknown_product_parts(
                            &ctx,
                            Some(key.clone()),
                            Some(format!("{key}:row:{index}")),
                        )
                    }
                };
                self.merge_translation(translation);
            }
        }
    }

    fn read_section_success(
        &mut self,
        section: PortfolioSection,
        parsed: &ParsedResponse,
    ) -> SectionEvidence {
        let mut first_issue: Option<Issue> = None;
        let mut had_gap = false;
        let mut price_available = true;
        let mut rate_available = true;
        let mut stream_held = false;

        let Some(meta) = parsed.sections.get(&section).cloned() else {
            let issue = self.section_issue(
                IssueCode::MissingSection,
                section,
                "source response did not include the requested section status",
                "retry or verify the portfolio endpoint section mapping",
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
            self.had_gap_issue = true;
            return SectionEvidence {
                section,
                indexed: None,
                applied_slot: None,
                min_slot: None,
                read_at: self.read_at,
                price_updated_at: None,
                equity_updated_at: None,
                stream_held: false,
                outcome: SectionOutcome::Missing,
                issue: Some(issue),
            };
        };

        let records = match parsed.arrays.get(&section) {
            Some(records) => records,
            None => {
                let (code, outcome, reason) = if parsed.invalid_arrays.contains(&section) {
                    (
                        IssueCode::DecodeFailure,
                        SectionOutcome::Failed,
                        "source section product array had an unexpected shape",
                    )
                } else {
                    (
                        IssueCode::MissingSection,
                        SectionOutcome::Missing,
                        "source response did not include the requested top-level product array",
                    )
                };
                let issue = self.section_issue(
                    code,
                    section,
                    reason,
                    "retry or verify the portfolio endpoint section mapping",
                    true,
                );
                self.push_stop(StopReason::SourceFailed);
                self.unexamined.push(UnexaminedScope {
                    description: format!(
                        "section {} array was missing or malformed in the source response",
                        section.as_str()
                    ),
                    section: Some(section),
                });
                self.had_gap_issue = true;
                return SectionEvidence {
                    section,
                    indexed: meta.indexed,
                    applied_slot: meta.applied_slot,
                    min_slot: None,
                    read_at: self.read_at,
                    price_updated_at: meta.price_updated_at,
                    equity_updated_at: meta.equity_updated_at,
                    stream_held: false,
                    outcome,
                    issue: Some(issue),
                };
            }
        };

        if !meta.object {
            let issue = self.section_issue(
                IssueCode::DecodeFailure,
                section,
                "source section status had an unexpected shape",
                "retry after the source payload is corrected",
                true,
            );
            self.push_stop(StopReason::SourceFailed);
            self.unexamined.push(UnexaminedScope {
                description: format!(
                    "section {} status was malformed in the source response",
                    section.as_str()
                ),
                section: Some(section),
            });
            self.had_gap_issue = true;
            return SectionEvidence {
                section,
                indexed: None,
                applied_slot: None,
                min_slot: None,
                read_at: self.read_at,
                price_updated_at: None,
                equity_updated_at: None,
                stream_held: false,
                outcome: SectionOutcome::Failed,
                issue: Some(issue),
            };
        };

        if meta.indexed.is_none() {
            self.note_section_issue(
                section,
                IssueCode::DecodeFailure,
                "source section status omitted the indexed flag",
                "retry after the source payload is corrected",
                true,
                &mut first_issue,
                &mut had_gap,
            );
        }
        if !meta.errors_present {
            self.note_section_issue(
                section,
                IssueCode::DecodeFailure,
                "source section status omitted the errors array",
                "retry after the source payload is corrected",
                true,
                &mut first_issue,
                &mut had_gap,
            );
        } else if !meta.errors_valid {
            self.note_section_issue(
                section,
                IssueCode::DecodeFailure,
                "source section errors array was malformed",
                "retry after the source payload is corrected",
                true,
                &mut first_issue,
                &mut had_gap,
            );
        }
        if meta.timestamp_issue {
            self.note_section_issue(
                section,
                IssueCode::DecodeFailure,
                "source section refresh timestamp was malformed",
                "retry after the source payload is corrected",
                true,
                &mut first_issue,
                &mut had_gap,
            );
        }
        if meta.applied_slot.is_none() {
            self.note_section_issue(
                section,
                IssueCode::AppliedSlotUnknown,
                "section response did not provide an appliedSlot",
                "retry when the section sync slot is reported",
                true,
                &mut first_issue,
                &mut had_gap,
            );
        }

        if meta.errors_valid {
            for code in &meta.errors {
                match code.as_str() {
                    "klend-withdraw-ticket-rate-unavailable" => {
                        rate_available = false;
                        self.note_section_issue(
                            section,
                            IssueCode::RateUnavailable,
                            "source reported withdrawal ticket rate unavailable",
                            "retry when conversion data is available",
                            true,
                            &mut first_issue,
                            &mut had_gap,
                        );
                    }
                    "klend-withdraw-ticket-price-unavailable" => {
                        price_available = false;
                        self.note_section_issue(
                            section,
                            IssueCode::PriceUnavailable,
                            "source reported withdrawal ticket price unavailable; USD values are not zeroed",
                            "retry when price data is available",
                            true,
                            &mut first_issue,
                            &mut had_gap,
                        );
                    }
                    "klend-withdraw-ticket-stream-held" => {
                        stream_held = true;
                        self.note_section_issue(
                            section,
                            IssueCode::StreamHeld,
                            "withdrawal ticket stream is held; coverage is not proven even when other sections succeed",
                            "retry after the stream resumes",
                            true,
                            &mut first_issue,
                            &mut had_gap,
                        );
                    }
                    other => {
                        let reason =
                            format!("section reported an unrecognized source error code {other}");
                        self.note_section_issue(
                            section,
                            IssueCode::SourceFailed,
                            &reason,
                            "retry or verify the section error mapping for this source",
                            true,
                            &mut first_issue,
                            &mut had_gap,
                        );
                    }
                }
            }
        }

        if meta.indexed == Some(false) {
            let proven_empty = meta.applied_slot.is_some()
                && meta.errors_present
                && meta.errors_valid
                && meta.errors.is_empty()
                && records.is_empty();
            if !proven_empty {
                let reason = if !records.is_empty() {
                    "source reported indexed=false while also returning records; empty scope is contradictory"
                } else {
                    "source reported indexed=false without enough slot/error evidence to prove an empty set"
                };
                self.note_section_issue(
                    section,
                    IssueCode::IndexedFalseUnproven,
                    reason,
                    "retry when scope and slot evidence are available",
                    true,
                    &mut first_issue,
                    &mut had_gap,
                );
            }
        }

        let data_time = meta
            .equity_updated_at
            .or(meta.price_updated_at)
            .or(Some(parsed.timestamp));
        for (index, record) in records.iter().enumerate() {
            let translation = {
                let ctx = TranslateContext {
                    target: &self.request.target,
                    section,
                    read_at: self.read_at,
                    slot: meta.applied_slot,
                    data_time,
                    source: &self.source,
                    row_index: index,
                    price_available,
                    rate_available,
                    mint_decimals: self.mint_decimals,
                };
                wire::translate_record(&ctx, record)
            };
            for issue in &translation.issues {
                self.push_issue(issue.clone());
                had_gap = true;
                if first_issue.is_none() {
                    first_issue = Some(issue.clone());
                }
            }
            self.observations.extend(translation.observations);
        }

        if had_gap {
            self.had_gap_issue = true;
        }
        self.had_responded = true;
        SectionEvidence {
            section,
            indexed: meta.indexed,
            applied_slot: meta.applied_slot,
            min_slot: None,
            read_at: self.read_at,
            price_updated_at: meta.price_updated_at,
            equity_updated_at: meta.equity_updated_at,
            stream_held,
            outcome: SectionOutcome::Responded,
            issue: first_issue,
        }
    }

    fn merge_translation(&mut self, translation: wire::RecordTranslation) {
        for issue in &translation.issues {
            self.push_issue(issue.clone());
            self.had_gap_issue = true;
        }
        self.observations.extend(translation.observations);
    }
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
