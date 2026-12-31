//! KLend account enumeration, ownership verification and exact amount read.
//!
//! The reader queries program accounts by program id and wallet owner rather
//! than walking a market list, so obligations in halted markets are still
//! examined. Every account and reserve is checked for program owner, wallet
//! owner, market and supported layout before its facts are converted. Bad data
//! or missing conversion inputs become explicit issues and missing
//! observations; they never become an empty account or numeric zero.

use std::collections::BTreeMap;

use uniclaviger_data::contracts::{
    EvidenceOutcome, ExternalEvidence, KlendReadRequest, StopReason, UnexaminedScope,
};
use uniclaviger_data::shapes::{
    AccountEvidence, AccountId, AffectedItem, AssetLine, Direction, EquityKind, ExactDecimal,
    FieldId, Issue, IssueCode, MarketId, MintId, MissingReason, Observation, ObservationValue,
    PositionKey, Slot, SlotRange, SourceOrigin, SourceRef, Timestamp, Unit,
};

use super::fixed::{
    FixedPointError, accrue_borrow_to_token_amount, certificate_to_token_amount, liquidity_sf,
};
use super::layout::{DecodeError, OBLIGATION_LAYOUT, decode_obligation, decode_reserve};
use super::observed::{SlotBounds, account_address_is, account_owner_is};
use super::query_read::{
    ScanResult, ScanSession, ScanStep, ScanTerminal, failed_outcome, gap, stop_issue_code,
    stop_missing_reason, stop_reason_label,
};
use super::rpc::{AccountResponse, AccountScanQuery, KlendAccountSource, ScanPage};
use uniclaviger_data::shapes::ChainAccount;

const DEPOSIT_FIELD: &str = "borrowing.deposit_quantity";
const BORROW_FIELD: &str = "borrowing.borrow_quantity";

/// KLend read task driven by Host-forwarded scan events.
///
/// The Host starts the request, receives each `AccountScanQuery` read event,
/// forwards the ordinary RPC scan result back as `ScanPage`, and calls
/// `finish` with the injected account source only for reserve-account reads.
pub struct KlendTask {
    request: Option<KlendReadRequest>,
    session: Option<ScanSession>,
    scan: Option<ScanResult>,
}

impl KlendTask {
    pub fn new() -> Self {
        Self {
            request: None,
            session: None,
            scan: None,
        }
    }

    /// Begin the scan and return the first read event for the Host to forward.
    pub fn start(&mut self, request: &KlendReadRequest) -> AccountScanQuery {
        self.request = Some(request.clone());
        self.scan = None;
        let session = ScanSession::new(request.program_id.clone(), &request.target.wallet);
        let (session, query) = session.start();
        self.session = Some(session);
        query
    }

    /// Accept one Host-forwarded scan page; `Some(query)` requests the next
    /// page and `None` marks the scan complete and ready for `finish`.
    pub fn accept_scan_page(&mut self, page: ScanPage) -> Option<AccountScanQuery> {
        let session = self
            .session
            .take()
            .expect("KLendTask::start must precede a scan page event");
        match session.accept(page) {
            ScanStep::Continue(session, query) => {
                self.session = Some(session);
                Some(query)
            }
            ScanStep::Done(result) => {
                self.scan = Some(result);
                None
            }
        }
    }

    /// Resolve the completed scan into shared evidence using the injected
    /// account source for reserve-account reads.
    pub fn finish(mut self, source: &mut dyn KlendAccountSource) -> ExternalEvidence {
        let request = self
            .request
            .take()
            .expect("KLendTask::start must precede finish");
        let scan = self
            .scan
            .take()
            .expect("KLendTask scan must complete before finish");
        run_klend_task(&request, source, scan)
    }
}

impl Default for KlendTask {
    fn default() -> Self {
        Self::new()
    }
}

/// Run one KLend read from Host-forwarded scan evidence and return the shared evidence.
fn run_klend_task(
    request: &KlendReadRequest,
    source: &mut dyn KlendAccountSource,
    scan: ScanResult,
) -> ExternalEvidence {
    let source_ref = SourceRef {
        origin: SourceOrigin::KlendProgram,
        locator: format!("program:{}", request.program_id.as_str()),
    };
    let ScanResult {
        accounts,
        terminal,
        issue,
        unexamined,
        slots,
    } = scan;

    let mut reader = KlendReader {
        request,
        source,
        source_ref: source_ref.clone(),
        observations: Vec::new(),
        accounts: Vec::new(),
        issues: Vec::new(),
        unexamined,
        slots,
        reserves: BTreeMap::new(),
        seen_accounts: BTreeMap::new(),
        had_processing_issue: false,
        had_valid_wallet_account: false,
    };
    if let Some(issue) = issue {
        reader.issues.push(issue);
    }
    for raw in accounts {
        reader.process_raw_account(raw);
    }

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
    ExternalEvidence {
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
    }
}

/// Collect one complete or partial KLend evidence set from a simulated or
/// offline RPC source. All failures terminate as explicit evidence outcomes.
#[cfg(test)]
pub(crate) fn collect_klend_evidence(
    request: &KlendReadRequest,
    source: &mut dyn KlendAccountSource,
) -> ExternalEvidence {
    let mut task = KlendTask::new();
    let mut query = task.start(request);
    loop {
        let page = source.scan_program_accounts(&query);
        match task.accept_scan_page(page) {
            Some(next) => query = next,
            None => return task.finish(source),
        }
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
    slots: SlotBounds,
    reserves: BTreeMap<String, ReserveState>,
    seen_accounts: BTreeMap<String, AccountFingerprint>,
    had_processing_issue: bool,
    had_valid_wallet_account: bool,
}

impl KlendReader<'_> {
    fn record_slot(&mut self, slot: Option<Slot>) {
        self.slots.record(slot);
    }

    fn slot_range(&self) -> Option<SlotRange> {
        match (self.slots.min(), self.slots.max()) {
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

        if !account_owner_is(&raw, self.request.program_id.as_str()) {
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
            Ok(obligation) => obligation,
            Err(error) => {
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
            return cached.clone();
        }
        let state = match self
            .source
            .get_account(&AccountId::new(address.to_string()))
        {
            AccountResponse::Found(raw) => {
                self.record_slot(raw.slot);
                if !account_address_is(&raw, address) {
                    ReserveState::Failed(ReserveFailure {
                        code: IssueCode::ContractViolation,
                        missing: MissingReason::Unavailable,
                        detail: format!(
                            "reserve read returned account {} instead of {address}",
                            raw.address.as_str()
                        ),
                    })
                } else if !account_owner_is(&raw, self.request.program_id.as_str()) {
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
