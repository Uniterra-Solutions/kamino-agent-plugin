//! T30 contract tests for the frozen Scope oracle decode data shapes.
//!
//! Counterexamples (duplicates, out-of-range indices, wrong batch slots,
//! invalid identities, missing or elevated usage ceilings and forged JSON
//! deserialization) run before the legal construction and round-trip evidence.

use uniclaviger_data::oracle::*;
use uniclaviger_data::position::{MAX_ACCOUNT_DATA_BYTES, PositionPlanUsage};
use uniclaviger_data::shapes::{AccountId, Network, Slot, WalletAddress};
use uniclaviger_kernel::{BoundaryData, FieldVisibility, validate_data};

const BATCH: u64 = 485_943_898;
const USDC_FEED: &str = "3t4JZcueEzTbVP6kLxXrL3VpWx45jDer4eqysweBchNH";

fn addr(byte: u8) -> AccountId {
    AccountId::new(WalletAddress::from_bytes([byte; 32]).to_string())
}

fn feed_address() -> AccountId {
    AccountId::new(USDC_FEED)
}

fn feed_view(indices: Vec<OraclePriceIndex>) -> OracleFeedView {
    OracleFeedView::new(
        feed_address(),
        feed_address(),
        AccountId::new(SCOPE_ORACLE_OWNER),
        false,
        vec![0u8; SCOPE_PRICES_ACCOUNT_BYTES],
        indices,
    )
    .unwrap()
}

fn fact(feed: AccountId, index: u16, batch: u64) -> OraclePriceFact {
    OraclePriceFact::new(
        feed,
        OraclePriceIndex::new(index).unwrap(),
        99_986_626_000_000_000,
        17,
        Slot(batch - 242),
        1_798_233_372,
        Slot(batch),
        PositionPlanUsage::SimulationOnly,
    )
    .unwrap()
}

#[test]
fn negative_oracle_shapes_reject_duplicates_ranges_identity_usage_and_bad_batch() {
    // Index range is 0..=511; 512 is out of range and JSON cannot bypass it.
    assert!(OraclePriceIndex::new(0).is_ok());
    assert!(OraclePriceIndex::new(511).is_ok());
    assert!(OraclePriceIndex::new(512).is_err());
    assert!(serde_json::from_str::<OraclePriceIndex>("512").is_err());
    assert!(serde_json::from_str::<OraclePriceIndex>("-1").is_err());
    assert!(serde_json::from_str::<OraclePriceIndex>("\"13\"").is_err());
    assert_eq!(
        serde_json::from_str::<OraclePriceIndex>("511")
            .unwrap()
            .get(),
        511
    );

    // Feed views reject invalid expected/actual/owner identities, empty and
    // duplicate indices, and oversized account bytes before they can cross.
    let index = OraclePriceIndex::new(13).unwrap();
    assert!(
        OracleFeedView::new(
            AccountId::new("bad"),
            feed_address(),
            AccountId::new(SCOPE_ORACLE_OWNER),
            false,
            vec![],
            vec![index],
        )
        .is_err()
    );
    assert!(
        OracleFeedView::new(
            feed_address(),
            AccountId::new("bad"),
            AccountId::new(SCOPE_ORACLE_OWNER),
            false,
            vec![],
            vec![index],
        )
        .is_err()
    );
    assert!(
        OracleFeedView::new(
            feed_address(),
            feed_address(),
            AccountId::new("bad"),
            false,
            vec![],
            vec![index],
        )
        .is_err()
    );
    assert!(
        OracleFeedView::new(
            feed_address(),
            feed_address(),
            AccountId::new(SCOPE_ORACLE_OWNER),
            false,
            vec![],
            Vec::new(),
        )
        .is_err()
    );
    assert!(
        OracleFeedView::new(
            feed_address(),
            feed_address(),
            AccountId::new(SCOPE_ORACLE_OWNER),
            false,
            vec![],
            vec![index, index],
        )
        .is_err()
    );
    assert!(
        OracleFeedView::new(
            feed_address(),
            feed_address(),
            AccountId::new(SCOPE_ORACLE_OWNER),
            false,
            vec![0u8; MAX_ACCOUNT_DATA_BYTES + 1],
            vec![index],
        )
        .is_err()
    );

    // Decode input is mainnet only, needs a non-zero B and unique feeds.
    let feed = feed_view(vec![index]);
    assert!(matches!(
        OracleDecodeInput::new(Network::Devnet, Slot(BATCH), vec![feed.clone()]),
        Err(error) if error.code == uniclaviger_data::shapes::SafeErrorCode::UnsupportedSource
    ));
    assert!(OracleDecodeInput::new(Network::MainnetBeta, Slot(0), vec![feed.clone()]).is_err());
    assert!(OracleDecodeInput::new(Network::MainnetBeta, Slot(BATCH), Vec::new()).is_err());
    assert!(
        OracleDecodeInput::new(
            Network::MainnetBeta,
            Slot(BATCH),
            vec![feed.clone(), feed.clone()],
        )
        .is_err()
    );
    let second_actual = OracleFeedView::new(
        feed_address(),
        addr(9),
        AccountId::new(SCOPE_ORACLE_OWNER),
        false,
        vec![],
        vec![index],
    )
    .unwrap();
    assert!(
        OracleDecodeInput::new(
            Network::MainnetBeta,
            Slot(BATCH),
            vec![feed.clone(), second_actual],
        )
        .is_err(),
        "duplicate expected feed address must be rejected"
    );

    // Failure carries only a valid optional feed and index.
    assert!(
        OracleDecodeFailure::new(
            OracleDecodeFailureReason::WrongFeed,
            Some(AccountId::new("bad")),
            Some(index),
        )
        .is_err()
    );

    // Facts reject zero value/time, update slot above B, zero B and any usage
    // ceiling other than SimulationOnly.
    let valid_index = OraclePriceIndex::new(13).unwrap();
    assert!(
        OraclePriceFact::new(
            AccountId::new("bad"),
            valid_index,
            1,
            17,
            Slot(BATCH),
            1,
            Slot(BATCH),
            PositionPlanUsage::SimulationOnly,
        )
        .is_err()
    );
    assert!(
        OraclePriceFact::new(
            feed_address(),
            valid_index,
            0,
            17,
            Slot(BATCH),
            1,
            Slot(BATCH),
            PositionPlanUsage::SimulationOnly,
        )
        .is_err()
    );
    assert!(
        OraclePriceFact::new(
            feed_address(),
            valid_index,
            1,
            17,
            Slot(BATCH),
            0,
            Slot(BATCH),
            PositionPlanUsage::SimulationOnly,
        )
        .is_err()
    );
    assert!(
        OraclePriceFact::new(
            feed_address(),
            valid_index,
            1,
            17,
            Slot(BATCH),
            1,
            Slot(0),
            PositionPlanUsage::SimulationOnly,
        )
        .is_err()
    );
    assert!(
        OraclePriceFact::new(
            feed_address(),
            valid_index,
            1,
            17,
            Slot(BATCH + 1),
            1,
            Slot(BATCH),
            PositionPlanUsage::SimulationOnly,
        )
        .is_err()
    );
    assert!(
        OraclePriceFact::new(
            feed_address(),
            valid_index,
            1,
            17,
            Slot(BATCH),
            1,
            Slot(BATCH),
            PositionPlanUsage::ExecuteAllowed,
        )
        .is_err()
    );

    // Facts reject wrong batch association, duplicate feed positions, empty
    // facts, non-mainnet and an elevated usage ceiling.
    let good = fact(feed_address(), 13, BATCH);
    assert!(
        OracleFacts::new(
            Network::Devnet,
            Slot(BATCH),
            vec![good.clone()],
            PositionPlanUsage::SimulationOnly,
        )
        .is_err()
    );
    assert!(
        OracleFacts::new(
            Network::MainnetBeta,
            Slot(0),
            vec![good.clone()],
            PositionPlanUsage::SimulationOnly
        )
        .is_err()
    );
    assert!(
        OracleFacts::new(
            Network::MainnetBeta,
            Slot(BATCH),
            Vec::new(),
            PositionPlanUsage::SimulationOnly
        )
        .is_err()
    );
    assert!(
        OracleFacts::new(
            Network::MainnetBeta,
            Slot(BATCH),
            vec![good.clone()],
            PositionPlanUsage::ExecuteAllowed,
        )
        .is_err()
    );
    assert!(
        OracleFacts::new(
            Network::MainnetBeta,
            Slot(BATCH),
            vec![fact(feed_address(), 13, BATCH + 1)],
            PositionPlanUsage::SimulationOnly,
        )
        .is_err(),
        "a fact from another batch slot must be rejected"
    );
    assert!(
        OracleFacts::new(
            Network::MainnetBeta,
            Slot(BATCH),
            vec![good.clone(), good.clone()],
            PositionPlanUsage::SimulationOnly,
        )
        .is_err()
    );
}

#[test]
fn negative_forged_deserialization_of_trusted_answers_is_rejected() {
    let index = OraclePriceIndex::new(13).unwrap();
    let feed = feed_view(vec![index]);
    let input = OracleDecodeInput::new(Network::MainnetBeta, Slot(BATCH), vec![feed]).unwrap();
    let facts = OracleFacts::new(
        Network::MainnetBeta,
        Slot(BATCH),
        vec![fact(feed_address(), 13, BATCH)],
        PositionPlanUsage::SimulationOnly,
    )
    .unwrap();
    let answer = OracleDecodeAnswer::Decoded(facts.clone());
    let failed = OracleDecodeAnswer::Failed(
        OracleDecodeFailure::new(
            OracleDecodeFailureReason::MissingPrice,
            Some(feed_address()),
            Some(index),
        )
        .unwrap(),
    );

    // Even a faithfully serialized trusted value cannot be deserialized back.
    for value in [
        serde_json::to_value(&input).unwrap(),
        serde_json::to_value(&facts).unwrap(),
        serde_json::to_value(&answer).unwrap(),
        serde_json::to_value(&failed).unwrap(),
        serde_json::to_value(&PriceDemand::NoExternalDecode).unwrap(),
        serde_json::to_value(&PriceDemand::DecodeScopePrices(input.clone())).unwrap(),
        serde_json::to_value(&OraclePlanEvidence::NoExternalDecode).unwrap(),
        serde_json::to_value(&OraclePlanEvidence::DecodeScopePrices(answer.clone())).unwrap(),
        serde_json::to_value(facts.facts()[0].clone()).unwrap(),
        serde_json::to_value(
            OracleDecodeFailure::new(OracleDecodeFailureReason::InvalidData, None, None).unwrap(),
        )
        .unwrap(),
    ] {
        let text = serde_json::to_string(&value).unwrap();
        assert!(serde_json::from_str::<OracleDecodeInput>(&text).is_err());
        assert!(serde_json::from_str::<OracleFeedView>(&text).is_err());
        assert!(serde_json::from_str::<OracleFacts>(&text).is_err());
        assert!(serde_json::from_str::<OraclePriceFact>(&text).is_err());
        assert!(serde_json::from_str::<OracleDecodeAnswer>(&text).is_err());
        assert!(serde_json::from_str::<OracleDecodeFailure>(&text).is_err());
        assert!(serde_json::from_str::<PriceDemand>(&text).is_err());
        assert!(serde_json::from_str::<OraclePlanEvidence>(&text).is_err());
    }

    // Removing the usage ceiling from serialized facts is explicitly refused.
    let mut forged = serde_json::to_value(&facts).unwrap();
    forged.as_object_mut().unwrap().remove("usage");
    assert!(serde_json::from_value::<OracleFacts>(forged).is_err());
}

#[test]
fn positive_oracle_shapes_retain_identity_bytes_batch_usage_and_sorted_indices() {
    assert_eq!(validate_data(&OraclePriceIndex::DATA_SPEC), Ok(()));
    assert_eq!(validate_data(&OracleFeedView::DATA_SPEC), Ok(()));
    assert_eq!(validate_data(&OracleDecodeInput::DATA_SPEC), Ok(()));
    assert_eq!(validate_data(&OracleDecodeFailureReason::DATA_SPEC), Ok(()));
    assert_eq!(validate_data(&OracleDecodeFailure::DATA_SPEC), Ok(()));
    assert_eq!(validate_data(&OraclePriceFact::DATA_SPEC), Ok(()));
    assert_eq!(validate_data(&OracleFacts::DATA_SPEC), Ok(()));
    assert_eq!(validate_data(&OracleDecodeAnswer::DATA_SPEC), Ok(()));
    assert_eq!(validate_data(&PriceDemand::DATA_SPEC), Ok(()));
    assert_eq!(validate_data(&OraclePlanEvidence::DATA_SPEC), Ok(()));
    for shape in [
        OraclePriceIndex::DATA_SPEC,
        OracleFeedView::DATA_SPEC,
        OracleDecodeInput::DATA_SPEC,
        OracleDecodeFailure::DATA_SPEC,
        OraclePriceFact::DATA_SPEC,
        OracleFacts::DATA_SPEC,
    ] {
        assert!(
            shape
                .fields
                .iter()
                .all(|field| field.visibility == FieldVisibility::Private),
            "{} exposes a public field",
            shape.name
        );
    }

    // Indices are unique, sorted and retained with all feed identity fields.
    let indices = vec![
        OraclePriceIndex::new(456).unwrap(),
        OraclePriceIndex::new(13).unwrap(),
    ];
    let feed = OracleFeedView::new(
        feed_address(),
        addr(9),
        AccountId::new(SCOPE_ORACLE_OWNER),
        true,
        vec![1, 2, 3],
        indices,
    )
    .unwrap();
    assert_eq!(feed.expected_address(), &feed_address());
    assert_eq!(feed.actual_address(), &addr(9));
    assert_eq!(feed.owner(), &AccountId::new(SCOPE_ORACLE_OWNER));
    assert!(feed.executable());
    assert_eq!(feed.data(), &[1, 2, 3]);
    assert_eq!(feed.indices()[0].get(), 13);
    assert_eq!(feed.indices()[1].get(), 456);

    // Decode input canonicalizes feed order while preserving all feed views.
    let other_feed = AccountId::new(WalletAddress::from_bytes([21u8; 32]).to_string());
    let other = OracleFeedView::new(
        other_feed.clone(),
        other_feed,
        AccountId::new(SCOPE_ORACLE_OWNER),
        false,
        vec![],
        vec![OraclePriceIndex::new(175).unwrap()],
    )
    .unwrap();
    let input = OracleDecodeInput::new(
        Network::MainnetBeta,
        Slot(BATCH),
        vec![feed.clone(), other.clone()],
    )
    .unwrap();
    assert_eq!(input.network(), Network::MainnetBeta);
    assert_eq!(input.batch_slot(), Slot(BATCH));
    assert_eq!(input.feeds().len(), 2);
    let mut expected_order = vec![
        feed.expected_address().as_str().to_string(),
        other.expected_address().as_str().to_string(),
    ];
    expected_order.sort();
    let actual_order: Vec<String> = input
        .feeds()
        .iter()
        .map(|view| view.expected_address().as_str().to_string())
        .collect();
    assert_eq!(actual_order, expected_order);

    // Facts retain raw integers including an exponent wider than u8, update
    // slot <= B, source feed address and the SimulationOnly ceiling.
    let wide_exp = OraclePriceFact::new(
        feed_address(),
        OraclePriceIndex::new(511).unwrap(),
        u64::MAX,
        300,
        Slot(BATCH),
        1_798_233_425,
        Slot(BATCH),
        PositionPlanUsage::SimulationOnly,
    )
    .unwrap();
    assert_eq!(wide_exp.value(), u64::MAX);
    assert_eq!(wide_exp.exponent(), 300);
    assert_eq!(wide_exp.last_updated_slot(), Slot(BATCH));
    assert_eq!(wide_exp.unix_timestamp(), 1_798_233_425);
    assert_eq!(wide_exp.batch_slot(), Slot(BATCH));
    assert_eq!(wide_exp.usage(), PositionPlanUsage::SimulationOnly);

    let facts = OracleFacts::new(
        Network::MainnetBeta,
        Slot(BATCH),
        vec![
            fact(addr(22), 462, BATCH),
            fact(feed_address(), 456, BATCH),
            fact(feed_address(), 13, BATCH),
        ],
        PositionPlanUsage::SimulationOnly,
    )
    .unwrap();
    assert_eq!(facts.usage(), PositionPlanUsage::SimulationOnly);
    assert_eq!(facts.network(), Network::MainnetBeta);
    assert_eq!(facts.batch_slot(), Slot(BATCH));
    assert_eq!(facts.facts().len(), 3);
    let mut expected_facts = vec![
        (addr(22).as_str().to_string(), 462u16),
        (feed_address().as_str().to_string(), 456u16),
        (feed_address().as_str().to_string(), 13u16),
    ];
    expected_facts.sort();
    let actual_facts: Vec<(String, u16)> = facts
        .facts()
        .iter()
        .map(|entry| (entry.feed().as_str().to_string(), entry.index().get()))
        .collect();
    assert_eq!(actual_facts, expected_facts);

    // Both answer variants and work/evidence variants are constructible and
    // carry no partial facts on failure.
    let failed = OracleDecodeFailure::new(
        OracleDecodeFailureReason::Incomplete,
        Some(feed_address()),
        Some(OraclePriceIndex::new(456).unwrap()),
    )
    .unwrap();
    assert_eq!(failed.reason(), OracleDecodeFailureReason::Incomplete);
    assert_eq!(failed.feed(), Some(&feed_address()));
    assert_eq!(failed.index().map(OraclePriceIndex::get), Some(456));
    let answer = OracleDecodeAnswer::Decoded(facts.clone());
    assert_eq!(answer, OracleDecodeAnswer::Decoded(facts));
    let _ = OracleDecodeAnswer::Failed(failed);
    let work = PriceDemand::DecodeScopePrices(input.clone());
    assert_ne!(work, PriceDemand::NoExternalDecode);
    assert_ne!(
        OraclePlanEvidence::NoExternalDecode,
        OraclePlanEvidence::DecodeScopePrices(answer)
    );
}
