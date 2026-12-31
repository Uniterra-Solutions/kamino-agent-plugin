//! Private Scope decode operation driving the task machine.
//!
//! The operation owns no cache or global state. Each successful entry read
//! consumes exactly one requested item and strictly reduces remaining work.
//! Any failure discards the partial result and returns one typed failure with
//! the fixed reason plus whatever feed address and index were available.

use std::collections::BTreeSet;

use uniclaviger_data::oracle::{
    OracleDecodeAnswer, OracleDecodeFailure, OracleDecodeFailureReason, OracleDecodeInput,
    OracleFacts, OracleFeedView, OraclePriceFact, OraclePriceIndex, SCOPE_PRICE_ENTRY_COUNT,
};
use uniclaviger_data::position::PositionPlanUsage;
use uniclaviger_data::shapes::{Network, Slot};

use crate::layout::{self, HeaderCheck};
use crate::task::scope_decode_flow::{Event, State};

fn step(state: State, event: Event) -> State {
    state.step(event).unwrap_or_else(|| {
        panic!(
            "scope_decode_flow has no cell from {:?} on {:?}",
            state, event
        )
    })
}

fn failure(
    reason: OracleDecodeFailureReason,
    feed: Option<&uniclaviger_data::shapes::AccountId>,
    index: Option<OraclePriceIndex>,
) -> OracleDecodeAnswer {
    let failure = match OracleDecodeFailure::new(reason, feed.cloned(), index) {
        Ok(failure) => failure,
        Err(_) => OracleDecodeFailure::new(reason, None, None)
            .unwrap_or_else(|_| unreachable!("failure without feed and index is constructible")),
    };
    OracleDecodeAnswer::Failed(failure)
}

fn request_is_valid(input: &OracleDecodeInput) -> bool {
    if input.network() != Network::MainnetBeta
        || input.batch_slot().get() == 0
        || input.feeds().is_empty()
    {
        return false;
    }
    let mut expected_feeds = BTreeSet::new();
    let mut actual_feeds = BTreeSet::new();
    for feed in input.feeds() {
        if !expected_feeds.insert(feed.expected_address().as_str().to_string())
            || !actual_feeds.insert(feed.actual_address().as_str().to_string())
        {
            return false;
        }
        let indices = feed.indices();
        if indices.is_empty() || indices.len() > SCOPE_PRICE_ENTRY_COUNT {
            return false;
        }
        for pair in indices.windows(2) {
            if pair[0] >= pair[1] {
                return false;
            }
        }
    }
    true
}

fn read_and_validate_entry(
    feed: &OracleFeedView,
    index: OraclePriceIndex,
    batch_slot: Slot,
) -> Result<OraclePriceFact, OracleDecodeFailureReason> {
    let raw = layout::read_entry(feed.data(), index.get())
        .ok_or(OracleDecodeFailureReason::MissingPrice)?;
    if raw.value == 0 || raw.unix_timestamp == 0 || raw.last_updated_slot > batch_slot.get() {
        return Err(OracleDecodeFailureReason::InvalidData);
    }
    OraclePriceFact::new(
        feed.expected_address().clone(),
        index,
        raw.value,
        raw.exponent,
        Slot(raw.last_updated_slot),
        raw.unix_timestamp,
        batch_slot,
        PositionPlanUsage::SimulationOnly,
    )
    .map_err(|_| OracleDecodeFailureReason::InvalidData)
}

fn exact_coverage(input: &OracleDecodeInput, facts: &[OraclePriceFact]) -> bool {
    let expected_total: usize = input.feeds().iter().map(|feed| feed.indices().len()).sum();
    if facts.len() != expected_total {
        return false;
    }
    let mut expected = BTreeSet::new();
    for feed in input.feeds() {
        for index in feed.indices() {
            expected.insert((feed.expected_address().as_str().to_string(), index.get()));
        }
    }
    let mut actual = BTreeSet::new();
    for fact in facts {
        if !actual.insert((fact.feed().as_str().to_string(), fact.index().get())) {
            return false;
        }
    }
    actual == expected
}

/// Run one complete Scope decode round for one checked input. No partial facts
/// are ever returned: success carries complete sorted facts and every failure
/// carries only the fixed typed reason with available feed/index.
pub(super) fn run_decode(input: &OracleDecodeInput) -> OracleDecodeAnswer {
    let mut state = State::Accepted;
    if !request_is_valid(input) {
        state = step(state, Event::RequestInvalid);
        debug_assert_eq!(state, State::InvalidRequest);
        return failure(OracleDecodeFailureReason::InvalidRequest, None, None);
    }
    state = step(state, Event::RequestValid);
    debug_assert_eq!(state, State::CheckingFeed);

    let total_items: usize = input.feeds().iter().map(|feed| feed.indices().len()).sum();
    let mut remaining = total_items;
    let mut facts = Vec::with_capacity(total_items);
    let mut feed_position = 0usize;
    let mut entry_position = 0usize;

    loop {
        match state {
            State::CheckingFeed => {
                let Some(feed) = input.feeds().get(feed_position) else {
                    return failure(OracleDecodeFailureReason::Incomplete, None, None);
                };
                let expected = feed.expected_address();
                match layout::check_header(feed) {
                    HeaderCheck::Valid => {
                        state = step(state, Event::HeaderValid);
                        debug_assert_eq!(state, State::DecodingEntry);
                        entry_position = 0;
                    }
                    HeaderCheck::MissingBytes => {
                        let terminal = step(state, Event::MissingBytes);
                        debug_assert_eq!(terminal, State::Incomplete);
                        return failure(
                            OracleDecodeFailureReason::Incomplete,
                            Some(expected),
                            None,
                        );
                    }
                    HeaderCheck::IdentityMismatch => {
                        let terminal = step(state, Event::IdentityMismatch);
                        debug_assert_eq!(terminal, State::WrongFeed);
                        return failure(OracleDecodeFailureReason::WrongFeed, Some(expected), None);
                    }
                    HeaderCheck::UnsupportedLayout => {
                        let terminal = step(state, Event::UnsupportedLayout);
                        debug_assert_eq!(terminal, State::UnsupportedFormat);
                        return failure(
                            OracleDecodeFailureReason::UnsupportedFormat,
                            Some(expected),
                            None,
                        );
                    }
                    HeaderCheck::MalformedHeader => {
                        let terminal = step(state, Event::MalformedHeader);
                        debug_assert_eq!(terminal, State::InvalidData);
                        return failure(
                            OracleDecodeFailureReason::InvalidData,
                            Some(expected),
                            None,
                        );
                    }
                }
            }
            State::DecodingEntry => {
                let feed = &input.feeds()[feed_position];
                let expected = feed.expected_address();
                let Some(index) = feed.indices().get(entry_position).copied() else {
                    return failure(OracleDecodeFailureReason::Incomplete, Some(expected), None);
                };
                if usize::from(index.get()) >= SCOPE_PRICE_ENTRY_COUNT {
                    let terminal = step(state, Event::BadIndex);
                    debug_assert_eq!(terminal, State::InvalidRequest);
                    return failure(
                        OracleDecodeFailureReason::InvalidRequest,
                        Some(expected),
                        Some(index),
                    );
                }
                if layout::read_entry(feed.data(), index.get()).is_none() {
                    let terminal = step(state, Event::EntryAbsent);
                    debug_assert_eq!(terminal, State::MissingPrice);
                    return failure(
                        OracleDecodeFailureReason::MissingPrice,
                        Some(expected),
                        Some(index),
                    );
                }
                let fact = match read_and_validate_entry(feed, index, input.batch_slot()) {
                    Ok(fact) => fact,
                    Err(reason) => {
                        let terminal = step(state, Event::BadValue);
                        debug_assert_eq!(terminal, State::InvalidData);
                        return failure(reason, Some(expected), Some(index));
                    }
                };
                facts.push(fact);
                let before = remaining;
                remaining = remaining.checked_sub(1).unwrap_or_else(|| {
                    unreachable!("successful entry read requires a remaining item")
                });
                debug_assert!(remaining < before);
                entry_position += 1;

                if entry_position < feed.indices().len() {
                    state = step(state, Event::MoreEntries);
                    debug_assert_eq!(state, State::DecodingEntry);
                } else if feed_position + 1 < input.feeds().len() {
                    state = step(state, Event::FeedFinished);
                    debug_assert_eq!(state, State::CheckingFeed);
                    feed_position += 1;
                    entry_position = 0;
                } else {
                    state = step(state, Event::AllFinished);
                    debug_assert_eq!(state, State::Sealing);
                }
            }
            State::Sealing => {
                if remaining != 0 || !exact_coverage(input, &facts) {
                    let terminal = step(state, Event::CoverageMismatch);
                    debug_assert_eq!(terminal, State::Incomplete);
                    return failure(OracleDecodeFailureReason::Incomplete, None, None);
                }
                let collected = match OracleFacts::new(
                    input.network(),
                    input.batch_slot(),
                    facts,
                    PositionPlanUsage::SimulationOnly,
                ) {
                    Ok(facts) => facts.with_decoder_evidence(input),
                    Err(_) => {
                        let terminal = step(state, Event::CoverageMismatch);
                        debug_assert_eq!(terminal, State::Incomplete);
                        return failure(OracleDecodeFailureReason::Incomplete, None, None);
                    }
                };
                let terminal = step(state, Event::ExactCoverage);
                debug_assert_eq!(terminal, State::Decoded);
                return OracleDecodeAnswer::Decoded(collected);
            }
            State::Accepted
            | State::Decoded
            | State::InvalidRequest
            | State::Incomplete
            | State::WrongFeed
            | State::UnsupportedFormat
            | State::MissingPrice
            | State::InvalidData => {
                unreachable!("terminal or pre-accept state is not handled by the decode loop")
            }
        }
    }
}
