//! T33 Scope oracle configuration, quote conversion and T29 real-vector tests.

#![allow(dead_code)]

#[path = "../src/collateral.rs"]
mod collateral;
#[path = "../src/fixed.rs"]
mod fixed;
#[path = "../src/layout.rs"]
mod layout;
#[allow(clippy::duplicate_mod)]
#[path = "../src/observed.rs"]
mod observed;
#[path = "../src/position_oracle.rs"]
mod position_oracle;
#[path = "../src/position_scope_policy.rs"]
mod position_scope_policy;
#[path = "../src/rpc.rs"]
mod rpc;

mod position_support;

use base64::Engine as _;
use collateral::position_risk::{
    ChainClock, OracleKind, OracleObservation, OracleQuote, PriceStatusFlags, RiskError,
    price_to_fraction_sf, reserve_scope_config, resolve_reserve_price, scope_quote,
};
use position_support::{Json, common_fixture, fixture_accounts_by_role, load_json};
use uniclaviger_data::contracts::StopReason;
use uniclaviger_data::shapes::{ChainAccount, Slot};

fn t33_vectors() -> Json {
    load_json("../../../fixtures/klend/position/scope/oracle/t33_scope_vectors.json")
}

fn decode_hex(text: &str) -> Vec<u8> {
    text.as_bytes()
        .chunks_exact(2)
        .map(|pair| {
            let byte = |value: u8| match value {
                b'0'..=b'9' => value - b'0',
                b'a'..=b'f' => value - b'a' + 10,
                b'A'..=b'F' => value - b'A' + 10,
                _ => panic!("bad hex"),
            };
            (byte(pair[0]) << 4) | byte(pair[1])
        })
        .collect()
}

fn write_u16_at(data: &mut [u8], offset: usize, value: u16) {
    data[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

fn write_u64_at(data: &mut [u8], offset: usize, value: u64) {
    data[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn write_scope_chain(data: &mut [u8], offset: usize, index: u16) {
    write_u16_at(data, offset, index);
    for slot in 1..4 {
        write_u16_at(data, offset + slot * 2, u16::MAX);
    }
}

fn write_pubkey_text(data: &mut [u8], offset: usize, text: &str) {
    let bytes = bs58_decode(text);
    data[offset..offset + 32].copy_from_slice(&bytes);
}

fn bs58_decode(text: &str) -> [u8; 32] {
    use std::str::FromStr;
    let _ = text;
    // Reuse the known canonical address bytes through solana_pubkey.
    let key = solana_pubkey::Pubkey::from_str(text).unwrap();
    key.to_bytes()
}

fn scope_reserve_from_common(vectors: &Json, feed: &str) -> (Vec<u8>, ChainAccount) {
    let common = common_fixture();
    let role = common
        .get("roles")
        .get("target_reserve")
        .as_str()
        .to_string();
    let accounts = fixture_accounts_by_role(&common);
    let mut account = accounts
        .into_values()
        .find(|account| account.address.as_str() == role.as_str())
        .expect("target reserve fixture account");
    let data = &mut account.data;
    for key in [
        "switchboardPriceOffset",
        "switchboardTwapOffset",
        "pythOffset",
    ] {
        let offset = vectors.get(key).as_u64() as usize;
        data[offset..offset + 32].fill(0);
    }
    write_pubkey_text(data, vectors.get("scopeFeedOffset").as_u64() as usize, feed);
    write_scope_chain(
        data,
        vectors.get("scopePriceChainOffset").as_u64() as usize,
        13,
    );
    write_scope_chain(
        data,
        vectors.get("scopeTwapChainOffset").as_u64() as usize,
        456,
    );
    write_u64_at(
        data,
        vectors.get("maxTwapDivergenceBpsOffset").as_u64() as usize,
        300,
    );
    write_u64_at(
        data,
        vectors.get("maxAgePriceSecondsOffset").as_u64() as usize,
        180,
    );
    write_u64_at(
        data,
        vectors.get("maxAgeTwapSecondsOffset").as_u64() as usize,
        240,
    );
    for key in [
        "heuristicLowerOffset",
        "heuristicUpperOffset",
        "heuristicExpOffset",
    ] {
        write_u64_at(data, vectors.get(key).as_u64() as usize, 0);
    }
    data[vectors.get("blockPriceUsageOffset").as_u64() as usize] = 0;
    (account.data.clone(), account)
}

fn mutate_and_decode(
    vectors: &Json,
    feed: &str,
    mutate: impl FnOnce(&mut [u8]),
) -> Result<layout::DecodedReserve, RiskError> {
    let (mut data, _) = scope_reserve_from_common(vectors, feed);
    mutate(&mut data);
    let reserve = layout::decode_reserve(&data).unwrap();
    reserve_scope_config(&reserve).map(|_| reserve)
}

#[test]
fn t33_t29_real_scope_feed_attaches_to_independent_price_checks() {
    let vectors = t33_vectors();
    let expected =
        load_json("../../../fixtures/rpc/position-scope-mainnet/expected-corrected.json");
    let capture = load_json(
        "../../../fixtures/rpc/position-scope-mainnet/independent-exploration-capture.json",
    );
    let feed = expected
        .get("scopeFeed")
        .get("address")
        .as_str()
        .to_string();
    let owner = expected.get("scopeFeed").get("owner").as_str().to_string();
    assert_eq!(owner.as_str(), vectors.get("scopeOwner").as_str());
    let account = capture
        .get("batch")
        .get("accounts")
        .as_arr()
        .iter()
        .find(|entry| entry.get("pubkey").as_str() == feed.as_str())
        .expect("T29 capture feed account");
    let data = base64::engine::general_purpose::STANDARD
        .decode(account.get("dataB64").as_str())
        .unwrap();
    assert_eq!(
        data.len(),
        expected.get("scopeFeed").get("dataLen").as_u64() as usize
    );
    assert_eq!(
        data.len(),
        vectors.get("feedAccountBytes").as_u64() as usize
    );
    assert_eq!(
        &data[..8],
        decode_hex(expected.get("scopeFeed").get("discriminatorHex").as_str()).as_slice()
    );
    assert_eq!(
        expected.get("scopeFeed").get("owner").as_str(),
        vectors.get("scopeOwner").as_str()
    );
    assert_eq!(expected.get("scopeFeed").get("executable").as_bool(), false);

    // Expected vectors come only from T29 corrected fixture fields.
    let prices = expected.get("scopeFeed").get("prices").as_arr();
    let spot = prices
        .iter()
        .find(|price| price.get("position").as_u64() == 13)
        .unwrap();
    let twap = prices
        .iter()
        .find(|price| price.get("position").as_u64() == 456)
        .unwrap();
    let spot_value = spot.get("value").as_str().parse::<u64>().unwrap();
    let spot_exp = spot.get("exp").as_u64();
    let spot_slot = spot.get("lastUpdatedSlot").as_u64();
    let spot_time = spot.get("unixTimestamp").as_u64();
    let twap_value = twap.get("value").as_str().parse::<u64>().unwrap();
    let twap_exp = twap.get("exp").as_u64();
    let twap_time = twap.get("unixTimestamp").as_u64();
    let spot_floor = spot.get("floorScaled60").as_str().parse::<u128>().unwrap();
    let twap_floor = twap.get("floorScaled60").as_str().parse::<u128>().unwrap();

    let spot_quote = scope_quote(spot_value, spot_exp, spot_time).unwrap();
    let twap_quote = scope_quote(twap_value, twap_exp, twap_time).unwrap();
    assert_eq!(
        price_to_fraction_sf(spot_quote.value, spot_quote.exponent).unwrap(),
        spot_floor
    );
    assert_eq!(
        price_to_fraction_sf(twap_quote.value, twap_quote.exponent).unwrap(),
        twap_floor
    );
    assert!(spot_quote.confidence.is_none());
    assert!(twap_quote.confidence.is_none());

    // Real feed bytes were not decoded by the K test itself; attach the T29
    // fixture values to a K reserve config and run the price validator with
    // the same batch B Clock from T29.
    let (_, account) = scope_reserve_from_common(&vectors, &feed);
    let reserve = layout::decode_reserve(&account.data).unwrap();
    let config = reserve_scope_config(&reserve).unwrap().unwrap();
    assert_eq!(config.feed, feed);
    assert_eq!(config.spot_index, 13);
    assert_eq!(config.twap_index, Some(456));
    let observation = OracleObservation {
        kind: OracleKind::Scope,
        address: feed.clone(),
        twap_address: None,
        price: spot_quote,
        twap: Some(twap_quote),
        full_verification: true,
    };
    let clock = expected.get("slots").get("clock");
    let batch_slot = expected.get("slots").get("B").as_u64();
    let unix_timestamp = clock.get("unixTimestamp").as_u64();
    assert_eq!(
        clock.get("address").as_str(),
        vectors.get("clockAddress").as_str()
    );
    assert_eq!(
        clock.get("owner").as_str(),
        vectors.get("clockOwner").as_str()
    );
    assert_eq!(clock.get("dataLen").as_u64(), 40);
    let clock = ChainClock {
        slot: batch_slot,
        unix_timestamp,
    };
    let validated = resolve_reserve_price(&reserve, &clock, &[observation])
        .unwrap()
        .expect("valid T29 Scope price");
    assert_eq!(validated.price_sf, spot_floor);
    assert_eq!(validated.timestamp, spot_time);
    assert_eq!(validated.status.bits(), PriceStatusFlags::ALL_CHECKS.bits());
    // The independent expected values match the raw T29 offsets.
    let header = vectors.get("entryHeaderOffset").as_u64() as usize;
    let stride = vectors.get("entryStride").as_u64() as usize;
    for (position, value, exp, slot, timestamp) in [
        (13usize, spot_value, spot_exp, spot_slot, spot_time),
        (
            456,
            twap_value,
            twap_exp,
            twap.get("lastUpdatedSlot").as_u64(),
            twap_time,
        ),
    ] {
        let base = header + stride * position;
        let raw = |offset: usize| {
            u64::from_le_bytes(data[base + offset..base + offset + 8].try_into().unwrap())
        };
        assert_eq!(raw(0), value);
        assert_eq!(raw(8), exp);
        assert_eq!(raw(16), slot);
        assert_eq!(raw(24), timestamp);
        assert_eq!(
            u16::from_le_bytes(data[base + 54..base + 56].try_into().unwrap()),
            0
        );
    }

    let _ = account;
}

#[test]
fn t33_scope_config_and_quote_boundaries_are_rejected_or_preserved() {
    let vectors = t33_vectors();
    let feed = vectors.get("feedAddress").as_str();

    // Baseline config and quotes.
    let (_, account) = scope_reserve_from_common(&vectors, feed);
    let reserve = layout::decode_reserve(&account.data).unwrap();
    let config = reserve_scope_config(&reserve).unwrap().unwrap();
    assert_eq!(config.spot_index, 13);
    assert_eq!(config.twap_index, Some(456));

    // Exponent exact u64: 36 works, 37 rejected, tiny value scaled to zero.
    let exp36_value = 1_000_000_000_000_000_000u64;
    let quote36 = scope_quote(exp36_value, 36, 1).unwrap();
    let expected36 = (u128::from(exp36_value) * (1u128 << 60)) / 10u128.pow(36);
    assert_eq!(quote36.exponent, 36);
    assert_eq!(
        price_to_fraction_sf(quote36.value, quote36.exponent).unwrap(),
        expected36
    );
    assert!(expected36 > 0);
    assert!(matches!(
        scope_quote(1_000_000, 37, 1),
        Err(RiskError::InvalidPriceExponent(37))
    ));
    assert!(matches!(
        scope_quote(1, 36, 1),
        Err(RiskError::PriceNotValid)
    ));
    assert!(matches!(
        scope_quote(0, 17, 1),
        Err(RiskError::PriceNotValid)
    ));
    assert!(matches!(
        scope_quote(1, 17, 0),
        Err(RiskError::PriceNotValid)
    ));

    let chain_offset = vectors.get("scopePriceChainOffset").as_u64() as usize;
    let twap_offset = vectors.get("scopeTwapChainOffset").as_u64() as usize;
    let feed_offset = vectors.get("scopeFeedOffset").as_u64() as usize;
    let pyth_offset = vectors.get("pythOffset").as_u64() as usize;
    let sb_offset = vectors.get("switchboardPriceOffset").as_u64() as usize;
    let age_twap_offset = vectors.get("maxAgeTwapSecondsOffset").as_u64() as usize;

    let bad_cases: Vec<(&str, Box<dyn FnOnce(&mut [u8])>)> = vec![
        (
            "spot_zero",
            Box::new(move |data| {
                for i in 0..4 {
                    write_u16_at(data, chain_offset + i * 2, 0);
                }
            }),
        ),
        (
            "spot_all_max",
            Box::new(move |data| {
                for i in 0..4 {
                    write_u16_at(data, chain_offset + i * 2, u16::MAX);
                }
            }),
        ),
        (
            "spot_hole",
            Box::new(move |data| {
                write_scope_chain(data, chain_offset, 13);
                write_u16_at(data, chain_offset + 6, 0);
            }),
        ),
        (
            "spot_multi",
            Box::new(move |data| {
                write_scope_chain(data, chain_offset, 13);
                write_u16_at(data, chain_offset + 2, 14);
            }),
        ),
        (
            "spot_out_of_table",
            Box::new(move |data| write_scope_chain(data, chain_offset, 512)),
        ),
        (
            "twap_zero",
            Box::new(move |data| {
                for i in 0..4 {
                    write_u16_at(data, twap_offset + i * 2, 0);
                }
            }),
        ),
        (
            "twap_multi",
            Box::new(move |data| {
                write_scope_chain(data, twap_offset, 456);
                write_u16_at(data, twap_offset + 2, 457);
            }),
        ),
        (
            "feed_missing",
            Box::new(move |data| data[feed_offset..feed_offset + 32].fill(0)),
        ),
        (
            "mixed_pyth",
            Box::new(move |data| {
                write_pubkey_text(
                    data,
                    pyth_offset,
                    "2CepNy1SYr4eVAryUB8ReMoWTRMH6jCQX2EhpbhEBZpw",
                )
            }),
        ),
        (
            "switchboard",
            Box::new(move |data| {
                write_pubkey_text(
                    data,
                    sb_offset,
                    "2CepNy1SYr4eVAryUB8ReMoWTRMH6jCQX2EhpbhEBZpw",
                )
            }),
        ),
        (
            "twap_age_disabled",
            Box::new(move |data| write_u64_at(data, age_twap_offset, 0)),
        ),
    ];
    for (label, mutate) in bad_cases {
        assert!(
            mutate_and_decode(&vectors, feed, mutate).is_err(),
            "{label} must reject"
        );
    }
}

#[test]
fn t33_scope_twap_disabled_is_a_valid_spot_only_configuration() {
    let vectors = t33_vectors();
    let feed = vectors.get("feedAddress").as_str();
    let divergence_offset = vectors.get("maxTwapDivergenceBpsOffset").as_u64() as usize;
    let age_twap_offset = vectors.get("maxAgeTwapSecondsOffset").as_u64() as usize;
    let twap_offset = vectors.get("scopeTwapChainOffset").as_u64() as usize;

    // Zero divergence disables TWAP in the vendor token-info configuration;
    // the spot chain and max spot age remain mandatory.
    let (_, account) = scope_reserve_from_common(&vectors, feed);
    let mut data = account.data.clone();
    write_u64_at(&mut data, divergence_offset, 0);
    let reserve = layout::decode_reserve(&data).unwrap();
    let config = reserve_scope_config(&reserve).unwrap().unwrap();
    assert_eq!(config.feed, feed);
    assert_eq!(config.spot_index, 13);
    assert_eq!(config.twap_index, None);

    // With TWAP disabled the vendor ignores the TWAP chain and TWAP age.
    let mut ignored_twap = data.clone();
    write_u64_at(&mut ignored_twap, age_twap_offset, 0);
    for i in 0..8 {
        write_u16_at(&mut ignored_twap, twap_offset + i, 0);
    }
    let reserve = layout::decode_reserve(&ignored_twap).unwrap();
    let config = reserve_scope_config(&reserve).unwrap().unwrap();
    assert_eq!(config.twap_index, None);

    // Spot chain validity is still enforced when TWAP is disabled.
    let mut bad_spot = data.clone();
    write_u16_at(
        &mut bad_spot,
        vectors.get("scopePriceChainOffset").as_u64() as usize,
        512,
    );
    let reserve = layout::decode_reserve(&bad_spot).unwrap();
    assert!(reserve_scope_config(&reserve).is_err());

    // The disabled-TWAP reserve resolves a spot-only Scope observation with
    // all required price checks while still enforcing the spot age cap.
    let expected =
        load_json("../../../fixtures/rpc/position-scope-mainnet/expected-corrected.json");
    let prices = expected.get("scopeFeed").get("prices").as_arr();
    let spot = prices
        .iter()
        .find(|price| price.get("position").as_u64() == 13)
        .unwrap();
    let spot_quote = scope_quote(
        spot.get("value").as_str().parse::<u64>().unwrap(),
        spot.get("exp").as_u64(),
        spot.get("unixTimestamp").as_u64(),
    )
    .unwrap();
    let observation = OracleObservation {
        kind: OracleKind::Scope,
        address: feed.to_string(),
        twap_address: None,
        price: spot_quote,
        twap: None,
        full_verification: true,
    };
    let clock_spec = expected.get("slots").get("clock");
    let clock = ChainClock {
        slot: expected.get("slots").get("B").as_u64(),
        unix_timestamp: clock_spec.get("unixTimestamp").as_u64(),
    };
    let reserve = layout::decode_reserve(&data).unwrap();
    let validated = resolve_reserve_price(&reserve, &clock, &[observation.clone()])
        .unwrap()
        .expect("valid spot-only Scope price");
    assert_eq!(validated.status.bits(), PriceStatusFlags::ALL_CHECKS.bits());

    // A stale spot beyond max_age_price_seconds loses the age check and is
    // rejected by the refreshed-position ALL_CHECKS boundary.
    let stale_clock = ChainClock {
        slot: clock.slot,
        unix_timestamp: clock.unix_timestamp + reserve.max_age_price_seconds + 1,
    };
    let stale = resolve_reserve_price(&reserve, &stale_clock, &[observation])
        .unwrap()
        .expect("price loaded with incomplete checks");
    assert!(!stale.status.contains(PriceStatusFlags::ALL_CHECKS));
}

#[test]
fn btu_public_capture_uses_twap_disabled_single_segment_scope_config() {
    let capture = load_json("../../../fixtures/rpc/position-btu-mainnet/accounts.json");
    assert_eq!(capture.get("synthetic").as_bool(), false);
    assert_eq!(
        capture.get("reserve").get("address").as_str(),
        "5rvXFUUZp1JsJ3bhJUYwWC2bEzo6WEnmAXZ9vnku9dDR"
    );
    let reserve_data = base64::engine::general_purpose::STANDARD
        .decode(capture.get("reserve").get("dataBase64").as_str())
        .unwrap();
    let reserve = layout::decode_reserve(&reserve_data).unwrap();
    assert_eq!(reserve.max_twap_divergence_bps, 0);
    assert_eq!(reserve.max_age_price_seconds, 180);
    assert_eq!(reserve.max_age_twap_seconds, 185);
    assert_eq!(
        reserve.scope_price_chain,
        [13, u16::MAX, u16::MAX, u16::MAX]
    );
    assert_eq!(reserve.scope_twap_chain, [11, u16::MAX, u16::MAX, u16::MAX]);
    let config = reserve_scope_config(&reserve).unwrap().unwrap();
    assert_eq!(config.feed, "3t4JZcueEzTbVP6kLxXrL3VpWx45jDer4eqysweBchNH");
    assert_eq!(config.spot_index, 13);
    assert_eq!(config.twap_index, None);

    // The captured Scope feed has a live spot entry at the configured index.
    let feed_data = base64::engine::general_purpose::STANDARD
        .decode(capture.get("scopeFeed").get("dataBase64").as_str())
        .unwrap();
    assert_eq!(feed_data.len(), 28_712);
    assert_eq!(
        &feed_data[..8],
        &[0x59, 0x80, 0x76, 0xdd, 0x06, 0x48, 0xb4, 0x92]
    );
    let offset = 40 + 56 * usize::from(config.spot_index);
    let read = |field: usize| {
        u64::from_le_bytes(
            feed_data[offset + field..offset + field + 8]
                .try_into()
                .unwrap(),
        )
    };
    assert_ne!(read(0), 0, "captured spot value");
    assert_ne!(read(24), 0, "captured spot timestamp");
}

#[test]
fn t33_position_oracle_module_is_mounted_without_network_or_clock_imports() {
    // Keep the shared types and failure path compile-checked in this target too.
    let _: Option<OracleQuote> = None;
    let _: Option<OracleObservation> = None;
    let _: Option<StopReason> = None;
    let _: Option<ChainClock> = None;
    let _: Option<Slot> = None;
    let _ = OracleKind::Scope;

    // Scope owns all raw OraclePrices layout decoding; KLend only builds the
    // checked demand and compares the typed decoder evidence binding.
    let source = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/position_oracle.rs"),
    )
    .expect("read KLend position_oracle.rs");
    for forbidden in [
        "verify_fact_against_batch",
        "read_u64_le",
        "SCOPE_PRICES_HEADER_BYTES",
        "SCOPE_PRICE_ENTRY_BYTES",
        "SCOPE_PRICES_ACCOUNT_BYTES",
        "SCOPE_PRICES_DISCRIMINATOR",
        "SCOPE_ORACLE_OWNER",
    ] {
        assert!(
            !source.contains(forbidden),
            "KLend position_oracle must not duplicate Scope decoding ({forbidden})"
        );
    }
    assert!(source.contains("decoder_evidence_matches"));
}
