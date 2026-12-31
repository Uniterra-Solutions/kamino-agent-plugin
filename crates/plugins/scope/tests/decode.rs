//! Negative-first offline contract tests for the T32 Scope decode task.
//!
//! Expected real values come from the frozen T29 corrected fixtures, and the
//! edge vectors come from the synthetic layout fixture. Raw field offsets in
//! these tests are computed independently rather than through the decoder.

use serde_json::Value;
use uniclaviger_data::oracle::{
    OracleDecodeAnswer, OracleDecodeFailureReason, OracleDecodeInput, OracleFacts, OracleFeedView,
    OraclePriceFact, OraclePriceIndex, SCOPE_PRICE_ENTRY_BYTES, SCOPE_PRICE_ENTRY_COUNT,
    SCOPE_PRICES_ACCOUNT_BYTES, SCOPE_PRICES_HEADER_BYTES,
};
use uniclaviger_data::position::PositionPlanUsage;
use uniclaviger_data::shapes::{AccountId, Network, Slot, WalletAddress};
use uniclaviger_scope::DecodeScopePricesTask;

const EXPECTED_JSON: &str =
    include_str!("../../../../fixtures/rpc/position-scope-mainnet/expected-corrected.json");
const CAPTURE_JSON: &str = include_str!(
    "../../../../fixtures/rpc/position-scope-mainnet/independent-exploration-capture.json"
);
const EDGES_JSON: &str = include_str!("fixtures/synthetic_edges.json");

const OFFSET_HEADER: usize = 40;
const OFFSET_STRIDE: usize = 56;

fn decode_b64(text: &str) -> Vec<u8> {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD
        .decode(text)
        .expect("fixture base64")
}

fn canonical(byte: u8) -> AccountId {
    AccountId::new(WalletAddress::from_bytes([byte; 32]).to_string())
}

struct Fixture {
    expected: Value,
    capture: Value,
    feed_address: AccountId,
    feed_owner: AccountId,
    feed_data: Vec<u8>,
    batch_slot: Slot,
}

fn fixture() -> Fixture {
    let expected: Value = serde_json::from_str(EXPECTED_JSON).unwrap();
    let capture: Value = serde_json::from_str(CAPTURE_JSON).unwrap();
    let feed_address = AccountId::new(expected["scopeFeed"]["address"].as_str().unwrap());
    let feed_owner = AccountId::new(expected["scopeFeed"]["owner"].as_str().unwrap());
    let account = capture["batch"]["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["pubkey"].as_str() == Some(feed_address.as_str()))
        .expect("T29 fixture contains the Scope feed account");
    assert_eq!(account["owner"].as_str(), Some(feed_owner.as_str()));
    assert_eq!(account["executable"].as_bool(), Some(false));
    let feed_data = decode_b64(account["dataB64"].as_str().unwrap());
    assert_eq!(
        feed_data.len(),
        expected["scopeFeed"]["dataLen"].as_u64().unwrap() as usize
    );
    assert_eq!(feed_data.len(), SCOPE_PRICES_ACCOUNT_BYTES);
    let batch_slot = Slot(expected["slots"]["B"].as_u64().unwrap());
    Fixture {
        expected,
        capture,
        feed_address,
        feed_owner,
        feed_data,
        batch_slot,
    }
}

fn view(
    data: Vec<u8>,
    expected_address: &AccountId,
    actual_address: &AccountId,
    owner: &AccountId,
    executable: bool,
    indices: &[u16],
) -> OracleFeedView {
    let indices = indices
        .iter()
        .map(|index| OraclePriceIndex::new(*index).unwrap())
        .collect();
    OracleFeedView::new(
        expected_address.clone(),
        actual_address.clone(),
        owner.clone(),
        executable,
        data,
        indices,
    )
    .unwrap()
}

fn input(feeds: Vec<OracleFeedView>, batch_slot: Slot) -> OracleDecodeInput {
    OracleDecodeInput::new(Network::MainnetBeta, batch_slot, feeds).unwrap()
}

fn decoded(answer: OracleDecodeAnswer) -> OracleFacts {
    match answer {
        OracleDecodeAnswer::Decoded(facts) => facts,
        OracleDecodeAnswer::Failed(failure) => {
            panic!("expected decoded facts, got failure {:?}", failure.reason())
        }
    }
}

fn failed(
    answer: OracleDecodeAnswer,
) -> (OracleDecodeFailureReason, Option<AccountId>, Option<u16>) {
    match answer {
        OracleDecodeAnswer::Failed(failure) => (
            failure.reason(),
            failure.feed().cloned(),
            failure.index().map(OraclePriceIndex::get),
        ),
        OracleDecodeAnswer::Decoded(_) => panic!("expected typed failure, got decoded facts"),
    }
}

fn feed_of(fixture: &Fixture, data: Vec<u8>, indices: &[u16]) -> OracleFeedView {
    view(
        data,
        &fixture.feed_address,
        &fixture.feed_address,
        &fixture.feed_owner,
        false,
        indices,
    )
}

fn set_u64_at(data: &mut [u8], index: usize, field_offset: usize, value: u64) {
    let offset = OFFSET_HEADER + OFFSET_STRIDE * index + field_offset;
    data[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn expected_price<'a>(fixture: &'a Fixture, position: u16) -> &'a Value {
    fixture.expected["scopeFeed"]["prices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|price| price["position"].as_u64() == Some(u64::from(position)))
        .expect("T29 expected price for requested position")
}

// ------------------------- negative cases first -------------------------

#[test]
fn negative_header_identity_layout_and_discriminator_are_named_failures() {
    let fixture = fixture();

    // Wrong owner, expected != actual and executable feed are WrongFeed.
    let wrong_owner = canonical(200);
    let wrong_actual = canonical(201);
    for view in [
        view(
            fixture.feed_data.clone(),
            &fixture.feed_address,
            &fixture.feed_address,
            &wrong_owner,
            false,
            &[13],
        ),
        view(
            fixture.feed_data.clone(),
            &fixture.feed_address,
            &wrong_actual,
            &fixture.feed_owner,
            false,
            &[13],
        ),
        view(
            fixture.feed_data.clone(),
            &fixture.feed_address,
            &fixture.feed_address,
            &fixture.feed_owner,
            true,
            &[13],
        ),
    ] {
        let answer = DecodeScopePricesTask.run(&input(vec![view], fixture.batch_slot));
        let (reason, feed, index) = failed(answer);
        assert_eq!(reason, OracleDecodeFailureReason::WrongFeed);
        assert_eq!(feed, Some(fixture.feed_address.clone()));
        assert_eq!(index, None);
    }

    // Short bytes at empty, header-only and last-byte-missing boundaries are
    // Incomplete and never read any entry.
    for len in [0usize, OFFSET_HEADER, SCOPE_PRICES_ACCOUNT_BYTES - 1] {
        let answer = DecodeScopePricesTask.run(&input(
            vec![feed_of(&fixture, fixture.feed_data[..len].to_vec(), &[13])],
            fixture.batch_slot,
        ));
        let (reason, feed, index) = failed(answer);
        assert_eq!(reason, OracleDecodeFailureReason::Incomplete, "len={len}");
        assert_eq!(feed, Some(fixture.feed_address.clone()));
        assert_eq!(index, None);
    }

    // Unknown/extended layout version (extra bytes) is UnsupportedFormat.
    let mut extended = fixture.feed_data.clone();
    extended.push(0);
    let answer = DecodeScopePricesTask.run(&input(
        vec![feed_of(&fixture, extended, &[13])],
        fixture.batch_slot,
    ));
    let (reason, feed, index) = failed(answer);
    assert_eq!(reason, OracleDecodeFailureReason::UnsupportedFormat);
    assert_eq!(feed, Some(fixture.feed_address.clone()));
    assert_eq!(index, None);

    // Wrong Account discriminator is a malformed header -> InvalidData.
    let mut wrong_discriminator = fixture.feed_data.clone();
    wrong_discriminator[0] ^= 0x01;
    let answer = DecodeScopePricesTask.run(&input(
        vec![feed_of(&fixture, wrong_discriminator, &[13])],
        fixture.batch_slot,
    ));
    let (reason, feed, index) = failed(answer);
    assert_eq!(reason, OracleDecodeFailureReason::InvalidData);
    assert_eq!(feed, Some(fixture.feed_address.clone()));
    assert_eq!(index, None);
}

#[test]
fn negative_entry_failures_return_no_partial_facts_and_name_first_last_index() {
    let fixture = fixture();
    assert_eq!(
        SCOPE_PRICES_HEADER_BYTES, OFFSET_HEADER,
        "independent offset check"
    );
    assert_eq!(SCOPE_PRICE_ENTRY_BYTES, OFFSET_STRIDE);
    assert_eq!(SCOPE_PRICE_ENTRY_COUNT, 512);

    // First requested entry fails: zero value, future update slot, zero time.
    for (field_offset, bad_value) in [(0usize, 0u64), (16, fixture.batch_slot.get() + 1), (24, 0)] {
        let mut data = fixture.feed_data.clone();
        set_u64_at(&mut data, 13, field_offset, bad_value);
        let answer = DecodeScopePricesTask.run(&input(
            vec![feed_of(&fixture, data, &[13, 456])],
            fixture.batch_slot,
        ));
        let (reason, feed, index) = failed(answer);
        assert_eq!(reason, OracleDecodeFailureReason::InvalidData);
        assert_eq!(feed, Some(fixture.feed_address.clone()));
        assert_eq!(index, Some(13));
    }

    // Last requested entry fails after the first succeeded: no partial facts.
    let mut data = fixture.feed_data.clone();
    set_u64_at(&mut data, 456, 0, 0);
    let answer = DecodeScopePricesTask.run(&input(
        vec![feed_of(&fixture, data, &[13, 456])],
        fixture.batch_slot,
    ));
    let (reason, feed, index) = failed(answer);
    assert_eq!(reason, OracleDecodeFailureReason::InvalidData);
    assert_eq!(feed, Some(fixture.feed_address.clone()));
    assert_eq!(index, Some(456));

    // Zero value explicitly reports InvalidData at its own index.
    let mut data = fixture.feed_data.clone();
    set_u64_at(&mut data, 13, 0, 0);
    let (reason, _, index) = failed(DecodeScopePricesTask.run(&input(
        vec![feed_of(&fixture, data, &[13, 456])],
        fixture.batch_slot,
    )));
    assert_eq!(reason, OracleDecodeFailureReason::InvalidData);
    assert_eq!(index, Some(13));

    // Update slot equal to B is allowed (not required to equal B), and an
    // update slot before B is already exercised by the real fixture data.
    let mut data = fixture.feed_data.clone();
    set_u64_at(&mut data, 456, 16, fixture.batch_slot.get());
    let facts = decoded(DecodeScopePricesTask.run(&input(
        vec![feed_of(&fixture, data, &[456])],
        fixture.batch_slot,
    )));
    assert_eq!(facts.facts().len(), 1);
    assert_eq!(facts.facts()[0].last_updated_slot(), fixture.batch_slot);

    // Trailing +54 u16 is not required to equal the array index; non-zero
    // preserved bytes do not affect decoding by array position.
    let mut data = fixture.feed_data.clone();
    let trailing = OFFSET_HEADER + OFFSET_STRIDE * 13 + 54;
    data[trailing..trailing + 2].copy_from_slice(&99u16.to_le_bytes());
    let facts = decoded(DecodeScopePricesTask.run(&input(
        vec![feed_of(&fixture, data, &[13])],
        fixture.batch_slot,
    )));
    let expected = expected_price(&fixture, 13);
    assert_eq!(
        facts.facts()[0].value(),
        expected["value"].as_str().unwrap().parse::<u64>().unwrap()
    );

    // Exponent is preserved as exact u64 (not truncated to u8).
    let mut data = fixture.feed_data.clone();
    set_u64_at(&mut data, 13, 8, 300);
    let facts = decoded(DecodeScopePricesTask.run(&input(
        vec![feed_of(&fixture, data, &[13])],
        fixture.batch_slot,
    )));
    assert_eq!(facts.facts()[0].exponent(), 300);
}

#[test]
fn negative_duplicate_requests_bounds_and_cross_batch_substitution_are_rejected() {
    let fixture = fixture();

    // Index bounds: 0 and 511 are valid, 512 is out of range.
    assert!(OraclePriceIndex::new(0).is_ok());
    assert!(OraclePriceIndex::new(511).is_ok());
    assert!(OraclePriceIndex::new(512).is_err());

    // Duplicate positions in one feed are rejected by the checked input shape.
    assert!(
        OracleFeedView::new(
            fixture.feed_address.clone(),
            fixture.feed_address.clone(),
            fixture.feed_owner.clone(),
            false,
            fixture.feed_data.clone(),
            vec![
                OraclePriceIndex::new(13).unwrap(),
                OraclePriceIndex::new(13).unwrap(),
            ],
        )
        .is_err()
    );
    // Duplicate expected or actual feed addresses are rejected.
    let same_expected_other_actual = view(
        fixture.feed_data.clone(),
        &fixture.feed_address,
        &canonical(201),
        &fixture.feed_owner,
        false,
        &[13],
    );
    assert!(
        OracleDecodeInput::new(
            Network::MainnetBeta,
            fixture.batch_slot,
            vec![
                feed_of(&fixture, fixture.feed_data.clone(), &[13]),
                same_expected_other_actual
            ],
        )
        .is_err()
    );
    let other_expected_same_actual = view(
        fixture.feed_data.clone(),
        &canonical(202),
        &fixture.feed_address,
        &fixture.feed_owner,
        false,
        &[13],
    );
    assert!(
        OracleDecodeInput::new(
            Network::MainnetBeta,
            fixture.batch_slot,
            vec![
                feed_of(&fixture, fixture.feed_data.clone(), &[13]),
                other_expected_same_actual
            ],
        )
        .is_err()
    );

    // Cross-batch replacement: the same feed bytes decoded at B1 and B2 yield
    // facts bound to their own batch slot; mixing B1 facts into a B2 answer is
    // rejected by the checked facts constructor.
    let first = decoded(DecodeScopePricesTask.run(&input(
        vec![feed_of(&fixture, fixture.feed_data.clone(), &[13])],
        fixture.batch_slot,
    )));
    let later_slot = Slot(fixture.batch_slot.get() + 1);
    let second = decoded(DecodeScopePricesTask.run(&input(
        vec![feed_of(&fixture, fixture.feed_data.clone(), &[13])],
        later_slot,
    )));
    assert_ne!(first, second);
    assert_eq!(first.batch_slot(), fixture.batch_slot);
    assert_eq!(second.batch_slot(), later_slot);
    assert_eq!(first.facts()[0].value(), second.facts()[0].value());
    assert_eq!(second.facts()[0].batch_slot(), later_slot);
    assert!(
        OracleFacts::new(
            Network::MainnetBeta,
            later_slot,
            first.facts().to_vec(),
            PositionPlanUsage::SimulationOnly,
        )
        .is_err()
    );

    // A batch slot before an entry's update slot is InvalidData at that entry.
    let early_slot = Slot(485_943_655);
    let (reason, feed, index) = failed(DecodeScopePricesTask.run(&input(
        vec![feed_of(&fixture, fixture.feed_data.clone(), &[13])],
        early_slot,
    )));
    assert_eq!(reason, OracleDecodeFailureReason::InvalidData);
    assert_eq!(feed, Some(fixture.feed_address.clone()));
    assert_eq!(index, Some(13));

    // The T29 capture has all four real trailing index fields at a zero u16.
    let expected_prices = fixture.expected["scopeFeed"]["prices"].as_array().unwrap();
    for price in expected_prices {
        let position = price["position"].as_u64().unwrap() as usize;
        let trailing = OFFSET_HEADER + OFFSET_STRIDE * position + 54;
        assert_eq!(
            u16::from_le_bytes(
                fixture.feed_data[trailing..trailing + 2]
                    .try_into()
                    .unwrap()
            ),
            0,
            "position {position} trailing field"
        );
    }
}

// ------------------------- positive evidence -------------------------

#[test]
fn positive_real_t29_shared_feed_decodes_all_four_positions_once() {
    let fixture = fixture();
    // Shared table processes four requested positions in one run, sorted by
    // array index; expected values come from the frozen T29 corrected fixture.
    let positions = [462u16, 13, 456, 175];
    let decode_input = input(
        vec![feed_of(&fixture, fixture.feed_data.clone(), &positions)],
        fixture.batch_slot,
    );
    let facts = decoded(DecodeScopePricesTask.run(&decode_input));
    assert!(
        facts.decoder_evidence_matches(&decode_input),
        "decoded facts must carry the evidence binding of the observed batch"
    );
    let mut changed_data = fixture.feed_data.clone();
    changed_data[OFFSET_HEADER + OFFSET_STRIDE * 13] ^= 0x01;
    let changed_input = input(
        vec![feed_of(&fixture, changed_data, &positions)],
        fixture.batch_slot,
    );
    assert!(
        !facts.decoder_evidence_matches(&changed_input),
        "a different observed batch must not match the decoded evidence binding"
    );

    assert_eq!(facts.network(), Network::MainnetBeta);
    assert_eq!(facts.batch_slot(), fixture.batch_slot);
    assert_eq!(facts.usage(), PositionPlanUsage::SimulationOnly);
    assert_eq!(facts.facts().len(), 4);
    let actual_positions: Vec<u16> = facts
        .facts()
        .iter()
        .map(|fact| fact.index().get())
        .collect();
    assert_eq!(actual_positions, vec![13, 175, 456, 462]);
    for fact in facts.facts() {
        let expected = expected_price(&fixture, fact.index().get());
        assert_eq!(fact.feed(), &fixture.feed_address);
        assert_eq!(
            fact.value(),
            expected["value"].as_str().unwrap().parse::<u64>().unwrap()
        );
        assert_eq!(fact.exponent(), expected["exp"].as_u64().unwrap());
        assert_eq!(
            fact.last_updated_slot().get(),
            expected["lastUpdatedSlot"].as_u64().unwrap()
        );
        assert_eq!(
            fact.unix_timestamp(),
            expected["unixTimestamp"].as_u64().unwrap()
        );
        assert_eq!(fact.batch_slot(), fixture.batch_slot);
        assert_eq!(fact.usage(), PositionPlanUsage::SimulationOnly);
        assert_ne!(fact.value(), 0);
    }

    // Only requested facts are returned: a single-index request returns one
    // fact, never the whole 512-entry table.
    let single = decoded(DecodeScopePricesTask.run(&input(
        vec![feed_of(&fixture, fixture.feed_data.clone(), &[456])],
        fixture.batch_slot,
    )));
    assert_eq!(single.facts().len(), 1);
    assert_eq!(single.facts()[0].index().get(), 456);
    assert_eq!(
        single.facts()[0].value(),
        expected_price(&fixture, 456)["value"]
            .as_str()
            .unwrap()
            .parse::<u64>()
            .unwrap()
    );

    // The capture JSON itself is preserved in the fixture directory.
    assert_eq!(
        fixture.capture["batch"]["accounts"]
            .as_array()
            .unwrap()
            .len(),
        21
    );
    assert_eq!(fixture.capture["slots"]["B"], fixture.batch_slot.get());
}

#[test]
fn positive_multiple_feeds_follow_canonical_order_and_keep_batch_linkage() {
    let fixture = fixture();
    let second_address = canonical(203);
    let first = feed_of(&fixture, fixture.feed_data.clone(), &[13]);
    let second = view(
        fixture.feed_data.clone(),
        &second_address,
        &second_address,
        &fixture.feed_owner,
        false,
        &[175],
    );
    let facts = decoded(DecodeScopePricesTask.run(&input(vec![second, first], fixture.batch_slot)));
    assert_eq!(facts.facts().len(), 2);
    let actual: Vec<(String, u16)> = facts
        .facts()
        .iter()
        .map(|fact| (fact.feed().as_str().to_string(), fact.index().get()))
        .collect();
    let mut expected = vec![
        (fixture.feed_address.as_str().to_string(), 13u16),
        (second_address.as_str().to_string(), 175u16),
    ];
    expected.sort();
    assert_eq!(actual, expected);
    for fact in facts.facts() {
        let position = fact.index().get();
        let expected_price = expected_price(&fixture, position);
        assert_eq!(
            fact.value(),
            expected_price["value"]
                .as_str()
                .unwrap()
                .parse::<u64>()
                .unwrap()
        );
        assert_eq!(fact.batch_slot(), fixture.batch_slot);
    }
}

#[test]
fn positive_boundary_indices_zero_and_511_use_independent_synthetic_vectors() {
    let edges: Value = serde_json::from_str(EDGES_JSON).unwrap();
    assert_eq!(
        edges["accountBytes"].as_u64().unwrap() as usize,
        SCOPE_PRICES_ACCOUNT_BYTES
    );
    assert_eq!(edges["headerBytes"].as_u64().unwrap() as usize, 40);
    assert_eq!(edges["entryBytes"].as_u64().unwrap() as usize, 56);
    assert_eq!(edges["arrayLength"].as_u64().unwrap() as usize, 512);
    let owner = AccountId::new(edges["owner"].as_str().unwrap());
    let discriminator = decode_hex(edges["discriminatorHex"].as_str().unwrap());
    assert_eq!(discriminator.len(), 8);
    let batch_slot = Slot(edges["batchSlot"].as_u64().unwrap());
    let mut data = vec![0u8; SCOPE_PRICES_ACCOUNT_BYTES];
    data[..8].copy_from_slice(&discriminator);
    // Header oracle_mappings bytes 8..40 are intentionally left as preserved
    // bytes; decoding must not interpret them as version or validity.
    data[20] = 0xAA;
    for entry in edges["entries"].as_array().unwrap() {
        let index = entry["index"].as_u64().unwrap() as usize;
        let base = OFFSET_HEADER + OFFSET_STRIDE * index;
        data[base..base + 8].copy_from_slice(
            &entry["value"]
                .as_str()
                .unwrap()
                .parse::<u64>()
                .unwrap()
                .to_le_bytes(),
        );
        data[base + 8..base + 16].copy_from_slice(&entry["exp"].as_u64().unwrap().to_le_bytes());
        data[base + 16..base + 24]
            .copy_from_slice(&entry["lastUpdatedSlot"].as_u64().unwrap().to_le_bytes());
        data[base + 24..base + 32]
            .copy_from_slice(&entry["unixTimestamp"].as_u64().unwrap().to_le_bytes());
        data[base + 54..base + 56]
            .copy_from_slice(&(entry["trailingIndex"].as_u64().unwrap() as u16).to_le_bytes());
    }
    let address = canonical(204);
    let feed = view(data, &address, &address, &owner, false, &[511, 0]);
    let facts = decoded(DecodeScopePricesTask.run(&input(vec![feed], batch_slot)));
    assert_eq!(facts.facts().len(), 2);
    assert_eq!(facts.facts()[0].index().get(), 0);
    assert_eq!(facts.facts()[0].value(), 11);
    assert_eq!(facts.facts()[0].exponent(), 0);
    assert_eq!(facts.facts()[0].last_updated_slot(), Slot(1));
    assert_eq!(facts.facts()[0].unix_timestamp(), 1);
    assert_eq!(facts.facts()[1].index().get(), 511);
    assert_eq!(facts.facts()[1].value(), u64::MAX);
    assert_eq!(facts.facts()[1].exponent(), 36);
    assert_eq!(facts.facts()[1].last_updated_slot(), batch_slot);
    assert_eq!(facts.facts()[1].unix_timestamp(), 1_798_233_425);
    assert_eq!(facts.facts()[1].batch_slot(), batch_slot);
    assert_eq!(facts.facts()[1].usage(), PositionPlanUsage::SimulationOnly);
}

fn decode_hex(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    assert!(bytes.len().is_multiple_of(2));
    bytes
        .chunks_exact(2)
        .map(|pair| {
            let high = hex_digit(pair[0]);
            let low = hex_digit(pair[1]);
            (high << 4) | low
        })
        .collect()
}

fn hex_digit(byte: u8) -> u8 {
    match byte {
        b'0'..=b'9' => byte - b'0',
        b'a'..=b'f' => byte - b'a' + 10,
        b'A'..=b'F' => byte - b'A' + 10,
        _ => panic!("invalid hex digit"),
    }
}

// Keep the typed fact constructor and index types in compile-time contract.
#[test]
fn positive_scope_fact_type_contract_is_frozen() {
    let fixture = fixture();
    let _: fn(&DecodeScopePricesTask, &OracleDecodeInput) -> OracleDecodeAnswer =
        DecodeScopePricesTask::run;
    let fact: OraclePriceFact = OraclePriceFact::new(
        fixture.feed_address.clone(),
        OraclePriceIndex::new(13).unwrap(),
        99_986_626_000_000_000,
        17,
        Slot(485_943_656),
        1_798_233_372,
        fixture.batch_slot,
        PositionPlanUsage::SimulationOnly,
    )
    .unwrap();
    assert_eq!(fact.usage(), PositionPlanUsage::SimulationOnly);
    assert!(
        OraclePriceFact::new(
            fixture.feed_address.clone(),
            OraclePriceIndex::new(13).unwrap(),
            1,
            17,
            Slot(485_943_656),
            1,
            fixture.batch_slot,
            PositionPlanUsage::ExecuteAllowed,
        )
        .is_err()
    );
    let decode_input = input(
        vec![feed_of(&fixture, fixture.feed_data.clone(), &[13])],
        fixture.batch_slot,
    );
    let forged = OracleFacts::new(
        Network::MainnetBeta,
        fixture.batch_slot,
        vec![fact],
        PositionPlanUsage::SimulationOnly,
    )
    .unwrap();
    assert!(
        !forged.decoder_evidence_matches(&decode_input),
        "plainly constructed facts must not carry the decoder evidence binding"
    );
}
