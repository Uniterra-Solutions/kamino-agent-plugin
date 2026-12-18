//! KLend account enumeration, ownership verification and exact amount read.
//!
//! The reader queries program accounts by program id and wallet owner rather
//! than walking a market list, so obligations in halted markets are still
//! examined. Every account and reserve is checked for program owner, wallet
//! owner, market and supported layout before its facts are converted. Bad data
//! or missing conversion inputs become explicit issues and missing
//! observations; they never become an empty account or numeric zero.

use std::collections::{BTreeMap, BTreeSet};

use kamino_agent_data::contracts::{
    EvidenceOutcome, ExternalEvidence, KlendReadRequest, StopReason, UnexaminedScope,
};
use kamino_agent_data::shapes::{
    AccountEvidence, AccountId, AffectedItem, AssetLine, Direction, EquityKind, ExactDecimal,
    FieldId, Issue, IssueCode, MarketId, MintId, MissingReason, Observation, ObservationValue,
    PositionKey, Slot, SlotRange, SourceOrigin, SourceRef, Timestamp, Unit, WalletAddress,
};

use super::fixed::{
    FixedPointError, accrue_borrow_to_token_amount, certificate_to_token_amount, liquidity_sf,
};
use super::layout::{
    DecodeError, OBLIGATION_LAYOUT, decode_obligation, decode_reserve, obligation_owner_filter,
};
use super::rpc::{AccountResponse, AccountScanQuery, KlendAccountSource, ScanPage};
use super::task::{KlendTaskOutcome, classify_klend_outcome, klend_read_flow};
use kamino_agent_data::shapes::ChainAccount;

const MAX_SCAN_PAGES: usize = 256;

const DEPOSIT_FIELD: &str = "borrowing.deposit_quantity";
const BORROW_FIELD: &str = "borrowing.borrow_quantity";

/// KLend read task wrapper over an injected account source.
pub struct KlendTask<'a> {
    source: &'a mut dyn KlendAccountSource,
}

impl<'a> KlendTask<'a> {
    pub fn new(source: &'a mut dyn KlendAccountSource) -> Self {
        Self { source }
    }

    pub fn run(&mut self, request: &KlendReadRequest) -> KlendTaskOutcome {
        run_klend_task(request, self.source)
    }
}

fn advance_state(
    state: klend_read_flow::State,
    event: klend_read_flow::Event,
) -> klend_read_flow::State {
    state.step(event).unwrap_or_else(|| {
        panic!(
            "klend_read_flow has no cell from {:?} on {:?}",
            state, event
        )
    })
}

/// Run one KLend read task through its declared state machine.
fn run_klend_task(
    request: &KlendReadRequest,
    source: &mut dyn KlendAccountSource,
) -> KlendTaskOutcome {
    let source_ref = SourceRef {
        origin: SourceOrigin::KlendProgram,
        locator: format!("program:{}", request.program_id.as_str()),
    };
    let mut flow = advance_state(
        klend_read_flow::State::Accepted,
        klend_read_flow::Event::Accept,
    );
    let ScanResult {
        accounts,
        terminal,
        issue,
        unexamined,
        slot_min,
        slot_max,
    } = scan_all(
        source,
        &request.program_id,
        &request.target.wallet,
        &mut flow,
    );

    let mut reader = KlendReader {
        request,
        source,
        source_ref: source_ref.clone(),
        observations: Vec::new(),
        accounts: Vec::new(),
        issues: Vec::new(),
        unexamined,
        slot_min,
        slot_max,
        reserves: BTreeMap::new(),
        seen_accounts: BTreeMap::new(),
        had_processing_issue: false,
        had_valid_wallet_account: false,
        flow,
    };
    if let Some(issue) = issue {
        reader.issues.push(issue);
    }
    for raw in accounts {
        reader.process_raw_account(raw);
    }

    let processing_undecidable = matches!(terminal, ScanTerminal::Complete)
        && reader.had_processing_issue
        && !reader.had_valid_wallet_account;
    let outcome = match terminal {
        ScanTerminal::Partial(reason) => EvidenceOutcome::Partial(reason),
        ScanTerminal::Failed(reason) => failed_outcome(reason),
        ScanTerminal::Complete => {
            if reader.had_processing_issue {
                if reader.had_valid_wallet_account {
                    EvidenceOutcome::Partial(StopReason::SourceFailed)
                } else {
                    EvidenceOutcome::Failed
                }
            } else {
                EvidenceOutcome::Complete
            }
        }
    };

    let slot_range = reader.slot_range();
    let finalizing = advance_state(reader.flow, klend_read_flow::Event::Finalize);
    let (result_class, terminal_event) = classify_klend_outcome(outcome, processing_undecidable);
    let terminal = advance_state(finalizing, terminal_event);
    debug_assert_eq!(
        terminal,
        result_class.terminal_state(),
        "KLend task terminal state must match its declared result class"
    );
    let evidence = ExternalEvidence {
        target: request.target.clone(),
        source: source_ref,
        outcome,
        observations: reader.observations,
        sections: Vec::new(),
        accounts: reader.accounts,
        issues: reader.issues,
        unexamined: reader.unexamined,
        observed_at: request.target.read_started_at,
        slot_range,
    };
    KlendTaskOutcome::new(terminal, evidence)
}

/// Collect one complete or partial KLend evidence set from a simulated or
/// offline RPC source. All failures terminate as explicit evidence outcomes.
#[cfg(test)]
pub(crate) fn collect_klend_evidence(
    request: &KlendReadRequest,
    source: &mut dyn KlendAccountSource,
) -> ExternalEvidence {
    run_klend_task(request, source).evidence
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScanTerminal {
    Complete,
    Partial(StopReason),
    Failed(StopReason),
}

struct ScanResult {
    accounts: Vec<ChainAccount>,
    terminal: ScanTerminal,
    issue: Option<Issue>,
    unexamined: Vec<UnexaminedScope>,
    slot_min: Option<Slot>,
    slot_max: Option<Slot>,
}

fn scan_all(
    source: &mut dyn KlendAccountSource,
    program_id: &AccountId,
    wallet: &WalletAddress,
    flow: &mut klend_read_flow::State,
) -> ScanResult {
    let owner_filter = obligation_owner_filter(wallet);
    let mut accounts = Vec::new();
    let mut cursor: Option<String> = None;
    let mut seen_cursors: BTreeSet<String> = BTreeSet::new();
    let mut pages = 0usize;
    let mut slot_min: Option<Slot> = None;
    let mut slot_max: Option<Slot> = None;
    let mut missing_context_slot = false;

    loop {
        pages += 1;
        let query = AccountScanQuery {
            program_id: program_id.clone(),
            filters: vec![owner_filter.clone()],
            cursor: cursor.clone(),
        };
        match source.scan_program_accounts(&query) {
            ScanPage::Page {
                accounts: mut page_accounts,
                next_cursor,
                context_slot,
            } => {
                if let Some(slot) = context_slot {
                    slot_min = Some(slot_min.map_or(slot, |min| min.min(slot)));
                    slot_max = Some(slot_max.map_or(slot, |max| max.max(slot)));
                } else {
                    missing_context_slot = true;
                }
                *flow = advance_state(*flow, klend_read_flow::Event::ScanPage);
                accounts.append(&mut page_accounts);
                match next_cursor {
                    None => {
                        *flow = advance_state(*flow, klend_read_flow::Event::ScanComplete);
                        if missing_context_slot {
                            let reason = StopReason::SourceFailed;
                            let terminal = if accounts.is_empty() {
                                ScanTerminal::Failed(reason)
                            } else {
                                ScanTerminal::Partial(reason)
                            };
                            return ScanResult {
                                accounts,
                                terminal,
                                issue: Some(missing_context_slot_issue()),
                                unexamined: vec![UnexaminedScope {
                                    description: "KLend account completeness could not be certified because the scan response omitted its context slot".to_string(),
                                    section: None,
                                }],
                                slot_min,
                                slot_max,
                            };
                        }
                        return ScanResult {
                            accounts,
                            terminal: ScanTerminal::Complete,
                            issue: None,
                            unexamined: Vec::new(),
                            slot_min,
                            slot_max,
                        };
                    }
                    Some(next) => {
                        if !seen_cursors.insert(next.clone()) {
                            *flow = advance_state(*flow, klend_read_flow::Event::CursorRepeated);
                            let reason = StopReason::DuplicateCursor;
                            return ScanResult {
                                accounts,
                                terminal: ScanTerminal::Partial(reason),
                                issue: Some(stop_issue(
                                    reason,
                                    "KLend program account scan repeated a pagination cursor",
                                )),
                                unexamined: vec![UnexaminedScope {
                                    description: "remaining KLend accounts after a repeated pagination cursor"
                                        .to_string(),
                                    section: None,
                                }],
                                slot_min,
                                slot_max,
                            };
                        }
                        if pages >= MAX_SCAN_PAGES {
                            *flow = advance_state(*flow, klend_read_flow::Event::ScanLimitReached);
                            let reason = StopReason::LimitReached;
                            return ScanResult {
                                accounts,
                                terminal: ScanTerminal::Partial(reason),
                                issue: Some(stop_issue(
                                    reason,
                                    "KLend program account scan reached its page limit",
                                )),
                                unexamined: vec![UnexaminedScope {
                                    description:
                                        "remaining KLend accounts after the scan page limit"
                                            .to_string(),
                                    section: None,
                                }],
                                slot_min,
                                slot_max,
                            };
                        }
                        *flow = advance_state(*flow, klend_read_flow::Event::NextPage);
                        cursor = Some(next);
                    }
                }
            }
            ScanPage::Interrupted {
                accounts: mut page_accounts,
                reason,
                context_slot,
            } => {
                if let Some(slot) = context_slot {
                    slot_min = Some(slot_min.map_or(slot, |min| min.min(slot)));
                    slot_max = Some(slot_max.map_or(slot, |max| max.max(slot)));
                }
                *flow = advance_state(*flow, klend_read_flow::Event::ScanInterrupted);
                accounts.append(&mut page_accounts);
                return ScanResult {
                    accounts,
                    terminal: ScanTerminal::Partial(reason),
                    issue: Some(stop_issue(
                        reason,
                        "KLend program account scan stopped before all pages were examined",
                    )),
                    unexamined: vec![UnexaminedScope {
                        description: format!(
                            "remaining KLend accounts after scan interruption: {}",
                            stop_reason_label(reason)
                        ),
                        section: None,
                    }],
                    slot_min,
                    slot_max,
                };
            }
            ScanPage::Failed {
                reason,
                context_slot,
            } => {
                if let Some(slot) = context_slot {
                    slot_min = Some(slot_min.map_or(slot, |min| min.min(slot)));
                    slot_max = Some(slot_max.map_or(slot, |max| max.max(slot)));
                }
                *flow = advance_state(*flow, klend_read_flow::Event::ScanFailed);
                return ScanResult {
                    accounts,
                    terminal: ScanTerminal::Failed(reason),
                    issue: Some(stop_issue(
                        reason,
                        "KLend program account scan failed before accounts were enumerated",
                    )),
                    unexamined: vec![UnexaminedScope {
                        description: format!(
                            "all KLend accounts for the wallet were not examined: {}",
                            stop_reason_label(reason)
                        ),
                        section: None,
                    }],
                    slot_min,
                    slot_max,
                };
            }
        }
    }
}

fn missing_context_slot_issue() -> Issue {
    Issue {
        code: IssueCode::SourceFailed,
        affected: vec![AffectedItem::All],
        reason:
            "KLend program account scan omitted the context slot required to certify completeness"
                .to_string(),
        next_step: next_step(true).to_string(),
        retryable: true,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct AccountFingerprint {
    owner: String,
    data: Vec<u8>,
    slot: Option<Slot>,
}

#[derive(Debug, Clone)]
enum ReserveState {
    Loaded {
        reserve: Box<super::layout::DecodedReserve>,
        data_slot: Option<Slot>,
    },
    Failed(ReserveFailure),
}

#[derive(Debug, Clone)]
struct ReserveFailure {
    code: IssueCode,
    missing: MissingReason,
    detail: String,
}

struct KlendReader<'a> {
    request: &'a KlendReadRequest,
    source: &'a mut dyn KlendAccountSource,
    source_ref: SourceRef,
    observations: Vec<Observation>,
    accounts: Vec<AccountEvidence>,
    issues: Vec<Issue>,
    unexamined: Vec<UnexaminedScope>,
    slot_min: Option<Slot>,
    slot_max: Option<Slot>,
    reserves: BTreeMap<String, ReserveState>,
    seen_accounts: BTreeMap<String, AccountFingerprint>,
    had_processing_issue: bool,
    had_valid_wallet_account: bool,
    flow: klend_read_flow::State,
}

impl KlendReader<'_> {
    fn advance(&mut self, event: klend_read_flow::Event) {
        self.flow = advance_state(self.flow, event);
    }

    fn advance_reserve_state(&mut self, state: &ReserveState) {
        match state {
            ReserveState::Loaded { .. } => self.advance(klend_read_flow::Event::ReserveLoaded),
            ReserveState::Failed(_) => self.advance(klend_read_flow::Event::ReserveFailed),
        }
    }

    fn record_slot(&mut self, slot: Option<Slot>) {
        if let Some(slot) = slot {
            self.slot_min = Some(self.slot_min.map_or(slot, |min| min.min(slot)));
            self.slot_max = Some(self.slot_max.map_or(slot, |max| max.max(slot)));
        }
    }

    fn slot_range(&self) -> Option<SlotRange> {
        match (self.slot_min, self.slot_max) {
            (None, None) => None,
            (min, max) => Some(SlotRange::new(min, max)),
        }
    }

    fn add_issue(&mut self, issue: Issue) {
        self.had_processing_issue = true;
        self.issues.push(issue);
    }

    fn add_unexamined(&mut self, description: String) {
        self.unexamined.push(UnexaminedScope {
            description,
            section: None,
        });
    }

    fn process_raw_account(&mut self, raw: ChainAccount) {
        self.advance(klend_read_flow::Event::AccountReceived);
        self.record_slot(raw.slot);
        let address = raw.address.as_str().to_string();
        let fingerprint = AccountFingerprint {
            owner: raw.owner.as_str().to_string(),
            data: raw.data.clone(),
            slot: raw.slot,
        };
        if let Some(previous) = self.seen_accounts.get(&address) {
            if previous != &fingerprint {
                self.add_issue(gap(
                    IssueCode::ConflictingObservation,
                    vec![AffectedItem::Account(AccountId::new(address.clone()))],
                    format!("duplicate KLend account response for {address} carried different data or slot"),
                    false,
                ));
                self.add_unexamined(format!(
                    "duplicate KLend account {address} had conflicting content"
                ));
            }
            return;
        }
        self.seen_accounts.insert(address.clone(), fingerprint);

        if raw.owner.as_str() != self.request.program_id.as_str() {
            self.advance(klend_read_flow::Event::OwnerRejected);
            self.add_issue(gap(
                IssueCode::OwnerMismatch,
                vec![AffectedItem::Account(AccountId::new(address.clone()))],
                format!(
                    "account {address} program owner {} does not match requested program {}",
                    raw.owner.as_str(),
                    self.request.program_id.as_str()
                ),
                true,
            ));
            self.add_unexamined(format!("account {address} has an unexpected program owner"));
            return;
        }

        let obligation = match decode_obligation(&raw.data) {
            Ok(obligation) => {
                self.advance(klend_read_flow::Event::DecodeSucceeded);
                obligation
            }
            Err(error) => {
                self.advance(klend_read_flow::Event::DecodeFailed);
                self.add_issue(gap(
                    decode_error_code(&error),
                    vec![AffectedItem::Account(AccountId::new(address.clone()))],
                    format!(
                        "obligation account {address} failed validation: {}",
                        error.description()
                    ),
                    true,
                ));
                self.add_unexamined(format!("obligation account {address} could not be decoded"));
                return;
            }
        };

        // Another wallet's obligation is a normal scan result, not a fact about
        // the queried wallet. Pending ownership transfer never substitutes for
        // the current owner.
        if obligation.owner.as_str() != self.request.target.wallet.as_str() {
            return;
        }

        let has_position = obligation
            .deposits
            .iter()
            .any(|deposit| deposit.deposited_certificate_atoms > 0)
            || obligation
                .borrows
                .iter()
                .any(|borrow| borrow.borrowed_amount_sf > 0);
        if !has_position {
            return;
        }

        self.process_obligation(&raw, &obligation);
    }

    fn process_obligation(
        &mut self,
        raw: &ChainAccount,
        obligation: &super::layout::DecodedObligation,
    ) {
        let obligation_address = raw.address.as_str().to_string();
        let market = obligation.lending_market.clone();
        let obligation_slot = effective_data_slot(raw.slot, obligation.last_update_slot);
        let obligation_time = timestamp_millis(obligation.last_update_timestamp);
        self.record_slot(obligation_slot);

        let key = PositionKey::obligation(
            self.request.target.scope.network,
            self.request.target.wallet.clone(),
            EquityKind::Lending,
            market.clone(),
            obligation_address.clone(),
        );
        self.push_identity_observations(
            &key,
            &market,
            &obligation_address,
            obligation_slot,
            obligation_time,
        );

        let mut reserve_market_mismatch = false;
        for deposit in &obligation.deposits {
            if deposit.deposited_certificate_atoms == 0 {
                continue;
            }
            let state = self.load_reserve(&deposit.reserve);
            let field = FieldId::new(DEPOSIT_FIELD);
            match state {
                ReserveState::Failed(failure) => {
                    self.add_issue(gap(
                        failure.code,
                        vec![
                            AffectedItem::Position(key.clone()),
                            AffectedItem::Field(field),
                        ],
                        format!(
                            "deposit on obligation {obligation_address} at reserve {}: {}",
                            deposit.reserve, failure.detail
                        ),
                        true,
                    ));
                    self.add_unexamined(format!(
                        "reserve {} for obligation {obligation_address} deposit could not be converted",
                        deposit.reserve
                    ));
                    self.push_missing_quantity(
                        &key,
                        None,
                        DEPOSIT_FIELD,
                        Unit::TokenAmount(0),
                        failure.missing,
                        obligation_slot,
                        None,
                    );
                }
                ReserveState::Loaded {
                    reserve,
                    data_slot: reserve_slot,
                } => {
                    if reserve.lending_market != market {
                        reserve_market_mismatch = true;
                        self.add_issue(gap(
                            IssueCode::OwnerMismatch,
                            vec![
                                AffectedItem::Position(key.clone()),
                                AffectedItem::Field(field.clone()),
                            ],
                            format!(
                                "reserve {} belongs to market {}, obligation {obligation_address} belongs to {}",
                                deposit.reserve, reserve.lending_market, market
                            ),
                            true,
                        ));
                        let line = deposit_line(&deposit.reserve, &reserve.mint);
                        self.push_missing_quantity(
                            &key,
                            Some(line),
                            DEPOSIT_FIELD,
                            Unit::TokenAmount(reserve.mint_decimals),
                            MissingReason::Unavailable,
                            reserve_slot.or(obligation_slot),
                            None,
                        );
                        continue;
                    }

                    // Deposits are converted at the reserve's query-time
                    // exchange rate. The obligation slot only records when
                    // this account was last touched, so a newer reserve slot
                    // is expected; the conversion is valid whenever both
                    // slots are present and the reserve is not older.
                    let chronological = matches!(
                        (obligation_slot, reserve_slot),
                        (Some(obligation_slot), Some(reserve_slot))
                            if reserve_slot >= obligation_slot
                    );
                    if !chronological {
                        self.add_issue(gap(
                            IssueCode::StaleData,
                            vec![
                                AffectedItem::Position(key.clone()),
                                AffectedItem::Field(field.clone()),
                            ],
                            format!(
                                "deposit conversion for reserve {} cannot be ordered in time: obligation slot {:?}, reserve slot {:?}",
                                deposit.reserve, obligation_slot, reserve_slot
                            ),
                            true,
                        ));
                        let line = deposit_line(&deposit.reserve, &reserve.mint);
                        self.push_missing_quantity(
                            &key,
                            Some(line),
                            DEPOSIT_FIELD,
                            Unit::TokenAmount(reserve.mint_decimals),
                            MissingReason::Stale,
                            reserve_slot.or(obligation_slot),
                            None,
                        );
                        continue;
                    }

                    let converted = liquidity_sf(
                        reserve.total_available_amount,
                        reserve.borrowed_amount_sf,
                        reserve.accumulated_protocol_fees_sf,
                        reserve.accumulated_referrer_fees_sf,
                        reserve.pending_referrer_fees_sf,
                    )
                    .and_then(|liquidity| {
                        certificate_to_token_amount(
                            deposit.deposited_certificate_atoms,
                            liquidity,
                            reserve.collateral_mint_total_supply,
                            reserve.mint_decimals,
                        )
                    });
                    match converted {
                        Ok(amount) => {
                            self.advance(klend_read_flow::Event::ConversionDone);
                            let line = deposit_line(&deposit.reserve, &reserve.mint);
                            self.push_decimal_quantity(
                                &key,
                                Some(line),
                                DEPOSIT_FIELD,
                                amount,
                                Unit::TokenAmount(reserve.mint_decimals),
                                reserve_slot,
                                timestamp_millis(reserve.last_update_timestamp),
                            );
                        }
                        Err(error) => {
                            self.advance(klend_read_flow::Event::ConversionFailed);
                            let (code, missing, reason) = fixed_error_gap(error);
                            self.add_issue(gap(
                                code,
                                vec![
                                    AffectedItem::Position(key.clone()),
                                    AffectedItem::Field(field),
                                ],
                                format!(
                                    "deposit on obligation {obligation_address} at reserve {}: {reason}",
                                    deposit.reserve
                                ),
                                true,
                            ));
                            let line = deposit_line(&deposit.reserve, &reserve.mint);
                            self.push_missing_quantity(
                                &key,
                                Some(line),
                                DEPOSIT_FIELD,
                                Unit::TokenAmount(reserve.mint_decimals),
                                missing,
                                reserve_slot.or(obligation_slot),
                                None,
                            );
                        }
                    }
                }
            }
        }

        for borrow in &obligation.borrows {
            if borrow.borrowed_amount_sf == 0 {
                continue;
            }
            let state = self.load_reserve(&borrow.reserve);
            let field = FieldId::new(BORROW_FIELD);
            match state {
                ReserveState::Failed(failure) => {
                    self.add_issue(gap(
                        failure.code,
                        vec![
                            AffectedItem::Position(key.clone()),
                            AffectedItem::Field(field),
                        ],
                        format!(
                            "borrow on obligation {obligation_address} at reserve {}: {}",
                            borrow.reserve, failure.detail
                        ),
                        true,
                    ));
                    self.add_unexamined(format!(
                        "reserve {} for obligation {obligation_address} borrow could not be converted",
                        borrow.reserve
                    ));
                    self.push_missing_quantity(
                        &key,
                        None,
                        BORROW_FIELD,
                        Unit::TokenAmount(0),
                        failure.missing,
                        obligation_slot,
                        None,
                    );
                }
                ReserveState::Loaded {
                    reserve,
                    data_slot: reserve_slot,
                } => {
                    if reserve.lending_market != market {
                        reserve_market_mismatch = true;
                        self.add_issue(gap(
                            IssueCode::OwnerMismatch,
                            vec![
                                AffectedItem::Position(key.clone()),
                                AffectedItem::Field(field.clone()),
                            ],
                            format!(
                                "reserve {} belongs to market {}, obligation {obligation_address} belongs to {}",
                                borrow.reserve, reserve.lending_market, market
                            ),
                            true,
                        ));
                        let line = borrow_line(&borrow.reserve, &reserve.mint);
                        self.push_missing_quantity(
                            &key,
                            Some(line),
                            BORROW_FIELD,
                            Unit::TokenAmount(reserve.mint_decimals),
                            MissingReason::Unavailable,
                            reserve_slot.or(obligation_slot),
                            None,
                        );
                        continue;
                    }

                    let accrued = accrue_borrow_to_token_amount(
                        borrow.borrowed_amount_sf,
                        borrow.cumulative_borrow_rate_sf,
                        reserve.cumulative_borrow_rate_sf,
                        reserve.mint_decimals,
                    );
                    match accrued {
                        Ok(amount) => {
                            self.advance(klend_read_flow::Event::ConversionDone);
                            let chronological = matches!(
                                (obligation_slot, reserve_slot),
                                (Some(obligation_slot), Some(reserve_slot))
                                    if reserve_slot >= obligation_slot
                            );
                            if !chronological {
                                self.add_issue(gap(
                                    IssueCode::StaleData,
                                    vec![
                                        AffectedItem::Position(key.clone()),
                                        AffectedItem::Field(field.clone()),
                                    ],
                                    format!(
                                        "borrow accrual for reserve {} cannot be ordered in time: obligation slot {:?}, reserve slot {:?}",
                                        borrow.reserve, obligation_slot, reserve_slot
                                    ),
                                    true,
                                ));
                                let line = borrow_line(&borrow.reserve, &reserve.mint);
                                self.push_missing_quantity(
                                    &key,
                                    Some(line),
                                    BORROW_FIELD,
                                    Unit::TokenAmount(reserve.mint_decimals),
                                    MissingReason::Stale,
                                    reserve_slot.or(obligation_slot),
                                    None,
                                );
                            } else {
                                let line = borrow_line(&borrow.reserve, &reserve.mint);
                                self.push_decimal_quantity(
                                    &key,
                                    Some(line),
                                    BORROW_FIELD,
                                    amount,
                                    Unit::TokenAmount(reserve.mint_decimals),
                                    reserve_slot.or(obligation_slot),
                                    timestamp_millis(reserve.last_update_timestamp)
                                        .or(obligation_time),
                                );
                            }
                        }
                        Err(error) => {
                            self.advance(klend_read_flow::Event::ConversionFailed);
                            let (code, missing, reason) = fixed_error_gap(error);
                            self.add_issue(gap(
                                code,
                                vec![
                                    AffectedItem::Position(key.clone()),
                                    AffectedItem::Field(field),
                                ],
                                format!(
                                    "borrow on obligation {obligation_address} at reserve {}: {reason}",
                                    borrow.reserve
                                ),
                                true,
                            ));
                            let line = borrow_line(&borrow.reserve, &reserve.mint);
                            self.push_missing_quantity(
                                &key,
                                Some(line),
                                BORROW_FIELD,
                                Unit::TokenAmount(reserve.mint_decimals),
                                missing,
                                reserve_slot.or(obligation_slot),
                                None,
                            );
                        }
                    }
                }
            }
        }

        self.accounts.push(AccountEvidence {
            obligation: AccountId::new(obligation_address),
            market: MarketId(market),
            program_owner: raw.owner.clone(),
            wallet_owner: AccountId::new(obligation.owner.clone()),
            layout: OBLIGATION_LAYOUT.to_string(),
            program_owner_verified: true,
            wallet_owner_verified: true,
            market_verified: !reserve_market_mismatch,
            layout_supported: true,
            slot: obligation_slot.or(raw.slot),
            observed_at: self.request.target.read_started_at,
            source: self.source_ref.clone(),
        });
        self.had_valid_wallet_account = true;
    }

    fn load_reserve(&mut self, address: &str) -> ReserveState {
        if let Some(cached) = self.reserves.get(address) {
            let state = cached.clone();
            self.advance_reserve_state(&state);
            return state;
        }
        let state = match self
            .source
            .get_account(&AccountId::new(address.to_string()))
        {
            AccountResponse::Found(raw) => {
                self.record_slot(raw.slot);
                if raw.address.as_str() != address {
                    ReserveState::Failed(ReserveFailure {
                        code: IssueCode::ContractViolation,
                        missing: MissingReason::Unavailable,
                        detail: format!(
                            "reserve read returned account {} instead of {address}",
                            raw.address.as_str()
                        ),
                    })
                } else if raw.owner.as_str() != self.request.program_id.as_str() {
                    ReserveState::Failed(ReserveFailure {
                        code: IssueCode::OwnerMismatch,
                        missing: MissingReason::Unavailable,
                        detail: format!(
                            "reserve program owner {} does not match requested program {}",
                            raw.owner.as_str(),
                            self.request.program_id.as_str()
                        ),
                    })
                } else {
                    match decode_reserve(&raw.data) {
                        Ok(reserve) => {
                            let data_slot = effective_data_slot(raw.slot, reserve.last_update_slot);
                            self.record_slot(data_slot);
                            ReserveState::Loaded {
                                reserve: Box::new(reserve),
                                data_slot,
                            }
                        }
                        Err(error) => ReserveState::Failed(ReserveFailure {
                            code: decode_error_code(&error),
                            missing: MissingReason::Unavailable,
                            detail: error.description(),
                        }),
                    }
                }
            }
            AccountResponse::NotFound { context_slot } => {
                self.record_slot(context_slot);
                ReserveState::Failed(ReserveFailure {
                    code: IssueCode::MissingConverter,
                    missing: MissingReason::RateUnavailable,
                    detail: "reserve account was not found".to_string(),
                })
            }
            AccountResponse::Failed {
                reason,
                context_slot,
            } => {
                self.record_slot(context_slot);
                ReserveState::Failed(ReserveFailure {
                    code: stop_issue_code(reason),
                    missing: stop_missing_reason(reason),
                    detail: format!("reserve account read failed: {}", stop_reason_label(reason)),
                })
            }
        };
        self.reserves.insert(address.to_string(), state.clone());
        self.advance_reserve_state(&state);
        state
    }

    #[allow(clippy::too_many_arguments)]
    fn push_identity_observations(
        &mut self,
        key: &PositionKey,
        market: &str,
        obligation: &str,
        slot: Option<Slot>,
        data_time: Option<Timestamp>,
    ) {
        for (field, value) in [
            ("borrowing.market", market),
            ("borrowing.account", obligation),
        ] {
            self.observations.push(Observation {
                key: key.clone(),
                line: None,
                field: FieldId::new(field),
                value: ObservationValue::Text(value.to_string()),
                unit: Unit::Identifier,
                source: self.source_ref.clone(),
                observed_at: self.request.target.read_started_at,
                data_time,
                slot,
                corroborating_sources: Vec::new(),
            });
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn push_decimal_quantity(
        &mut self,
        key: &PositionKey,
        line: Option<AssetLine>,
        field: &str,
        amount: ExactDecimal,
        unit: Unit,
        slot: Option<Slot>,
        data_time: Option<Timestamp>,
    ) {
        self.observations.push(Observation {
            key: key.clone(),
            line,
            field: FieldId::new(field),
            value: ObservationValue::Decimal(amount),
            unit,
            source: self.source_ref.clone(),
            observed_at: self.request.target.read_started_at,
            data_time,
            slot,
            corroborating_sources: Vec::new(),
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn push_missing_quantity(
        &mut self,
        key: &PositionKey,
        line: Option<AssetLine>,
        field: &str,
        unit: Unit,
        missing: MissingReason,
        slot: Option<Slot>,
        data_time: Option<Timestamp>,
    ) {
        self.observations.push(Observation {
            key: key.clone(),
            line,
            field: FieldId::new(field),
            value: ObservationValue::Missing(missing),
            unit,
            source: self.source_ref.clone(),
            observed_at: self.request.target.read_started_at,
            data_time,
            slot,
            corroborating_sources: Vec::new(),
        });
    }
}

fn deposit_line(reserve: &str, mint: &str) -> AssetLine {
    AssetLine {
        direction: Direction::Deposit,
        reserve: Some(AccountId::new(reserve)),
        mint: MintId(mint.to_string()),
    }
}

fn borrow_line(reserve: &str, mint: &str) -> AssetLine {
    AssetLine {
        direction: Direction::Borrow,
        reserve: Some(AccountId::new(reserve)),
        mint: MintId(mint.to_string()),
    }
}

fn effective_data_slot(raw_slot: Option<Slot>, last_update_slot: u64) -> Option<Slot> {
    if last_update_slot != 0 {
        Some(Slot(last_update_slot))
    } else {
        raw_slot
    }
}

fn timestamp_millis(timestamp_seconds: u32) -> Option<Timestamp> {
    if timestamp_seconds == 0 {
        None
    } else {
        Some(Timestamp::from_millis(i64::from(timestamp_seconds) * 1_000))
    }
}

fn decode_error_code(error: &DecodeError) -> IssueCode {
    if error.is_unsupported_layout() {
        IssueCode::LayoutUnsupported
    } else {
        IssueCode::DecodeFailure
    }
}

fn fixed_error_gap(error: FixedPointError) -> (IssueCode, MissingReason, &'static str) {
    match error {
        FixedPointError::DivisionByZero => (
            IssueCode::ConflictingObservation,
            MissingReason::RateUnavailable,
            "reserve conversion divisor is zero",
        ),
        FixedPointError::Underflow => (
            IssueCode::ConflictingObservation,
            MissingReason::RateUnavailable,
            "reserve fee buckets exceed total liquidity",
        ),
        FixedPointError::Overflow => (
            IssueCode::Overflow,
            MissingReason::Unavailable,
            "fixed-point result exceeded the checked integer range",
        ),
        FixedPointError::NonZeroWithoutSupply => (
            IssueCode::ConflictingObservation,
            MissingReason::RateUnavailable,
            "nonzero position references zero collateral supply",
        ),
        FixedPointError::ZeroFactor => (
            IssueCode::RateUnavailable,
            MissingReason::RateUnavailable,
            "obligation cumulative borrow factor is zero",
        ),
        FixedPointError::FactorRegression => (
            IssueCode::InterestRegression,
            MissingReason::RateUnavailable,
            "reserve cumulative borrow factor is lower than the obligation factor",
        ),
        FixedPointError::BasisMismatch => (
            IssueCode::RateUnavailable,
            MissingReason::RateUnavailable,
            "cumulative borrow factors use different fixed-point scales",
        ),
    }
}

fn stop_issue_code(reason: StopReason) -> IssueCode {
    match reason {
        StopReason::PaginationInterrupted => IssueCode::PaginationInterrupted,
        StopReason::Timeout => IssueCode::Timeout,
        StopReason::Rejected => IssueCode::SourceRejected,
        StopReason::LimitReached => IssueCode::LimitReached,
        StopReason::DuplicateCursor => IssueCode::DuplicateCursor,
        StopReason::SourceFailed => IssueCode::SourceFailed,
        StopReason::Unsupported => IssueCode::UnsupportedNetwork,
    }
}

fn stop_missing_reason(reason: StopReason) -> MissingReason {
    match reason {
        StopReason::PaginationInterrupted
        | StopReason::Timeout
        | StopReason::Rejected
        | StopReason::LimitReached
        | StopReason::DuplicateCursor
        | StopReason::SourceFailed => MissingReason::Unavailable,
        StopReason::Unsupported => MissingReason::Unsupported,
    }
}

fn stop_reason_label(reason: StopReason) -> &'static str {
    match reason {
        StopReason::PaginationInterrupted => "pagination interrupted",
        StopReason::Timeout => "timeout",
        StopReason::Rejected => "source rejected",
        StopReason::LimitReached => "read limit reached",
        StopReason::DuplicateCursor => "duplicate pagination cursor",
        StopReason::SourceFailed => "source failed",
        StopReason::Unsupported => "unsupported source",
    }
}

fn failed_outcome(reason: StopReason) -> EvidenceOutcome {
    match reason {
        StopReason::Timeout => EvidenceOutcome::TimedOut,
        StopReason::Rejected => EvidenceOutcome::Rejected,
        StopReason::LimitReached => EvidenceOutcome::LimitReached,
        StopReason::DuplicateCursor => EvidenceOutcome::DuplicateCursor,
        StopReason::Unsupported => EvidenceOutcome::Unsupported,
        StopReason::SourceFailed | StopReason::PaginationInterrupted => EvidenceOutcome::Failed,
    }
}

fn stop_issue(reason: StopReason, context: &str) -> Issue {
    let code = stop_issue_code(reason);
    let retryable = !matches!(reason, StopReason::Unsupported);
    Issue {
        code,
        affected: vec![AffectedItem::All],
        reason: format!("{context}: {}", stop_reason_label(reason)),
        next_step: next_step(retryable).to_string(),
        retryable,
    }
}

fn gap(code: IssueCode, affected: Vec<AffectedItem>, reason: String, retryable: bool) -> Issue {
    Issue {
        code,
        affected,
        reason,
        next_step: next_step(retryable).to_string(),
        retryable,
    }
}

fn next_step(retryable: bool) -> &'static str {
    if retryable {
        "retry the KLend read; do not treat the affected amount as zero"
    } else {
        "review the conflicting source data before retrying"
    }
}
