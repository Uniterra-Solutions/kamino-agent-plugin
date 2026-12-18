//! Data-layer tests: constructor rejection and success, deserialization through
//! the same constructors, serialization round trips and macro coverage.

use std::collections::BTreeSet;

use kamino_agent_data::contracts::*;
use kamino_agent_data::positions::*;
use kamino_agent_data::shapes::*;
use kamino_agent_kernel::{BoundaryData, FieldVisibility, validate_data};

const WALLET_A: &str = "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a";
const FIXED_ADDRESS_ERROR: &str =
    "invalid public address: provide a Solana Base58 public address (32 bytes), never a secret key";
const FIXED_DECIMAL_ERROR: &str = "value is not an exact decimal string";

fn assert_valid_shape<T: BoundaryData>() {
    assert_eq!(validate_data(&T::DATA_SPEC), Ok(()));
}

#[test]
fn every_data_shape_is_declared_with_the_data_macro() {
    // shapes.rs
    assert_valid_shape::<WalletAddress>();
    assert_valid_shape::<AddressError>();
    assert_valid_shape::<Network>();
    assert_valid_shape::<ConfigId>();
    assert_valid_shape::<AccountId>();
    assert_valid_shape::<MarketId>();
    assert_valid_shape::<MintId>();
    assert_valid_shape::<RequestId>();
    assert_valid_shape::<FieldId>();
    assert_valid_shape::<Revision>();
    assert_valid_shape::<Slot>();
    assert_valid_shape::<ChainAccount>();
    assert_valid_shape::<AccountFilter>();
    assert_valid_shape::<Timestamp>();
    assert_valid_shape::<ExactDecimal>();
    assert_valid_shape::<FormatVersion>();
    assert_valid_shape::<PageVersion>();
    assert_valid_shape::<Scope>();
    assert_valid_shape::<Binding>();
    assert_valid_shape::<BindingState>();
    assert_valid_shape::<QueryTarget>();
    assert_valid_shape::<SlotRange>();
    assert_valid_shape::<PortfolioSection>();
    assert_valid_shape::<EquityKind>();
    assert_valid_shape::<Direction>();
    assert_valid_shape::<PositionSubject>();
    assert_valid_shape::<ObligationLocator>();
    assert_valid_shape::<VaultLocator>();
    assert_valid_shape::<StrategyLocator>();
    assert_valid_shape::<StakeLocator>();
    assert_valid_shape::<TicketLocator>();
    assert_valid_shape::<UnknownProductLocator>();
    assert_valid_shape::<PositionKey>();
    assert_valid_shape::<AssetLine>();
    assert_valid_shape::<Unit>();
    assert_valid_shape::<MissingReason>();
    assert_valid_shape::<ObservationValue>();
    assert_valid_shape::<SourceOrigin>();
    assert_valid_shape::<SourceRef>();
    assert_valid_shape::<Observation>();
    assert_valid_shape::<SectionEvidence>();
    assert_valid_shape::<SectionOutcome>();
    assert_valid_shape::<AccountEvidence>();
    assert_valid_shape::<IssueCode>();
    assert_valid_shape::<AffectedItem>();
    assert_valid_shape::<Issue>();
    assert_valid_shape::<Gap>();
    assert_valid_shape::<ConflictingObservation>();
    assert_valid_shape::<Dataset>();
    assert_valid_shape::<Coverage>();
    assert_valid_shape::<Completeness>();
    assert_valid_shape::<PageGroup>();
    assert_valid_shape::<PositionRecord>();
    assert_valid_shape::<PositionGroup>();
    assert_valid_shape::<CommandKind>();
    assert_valid_shape::<Report>();
    assert_valid_shape::<SafeErrorCode>();
    assert_valid_shape::<SafeError>();

    // contracts.rs
    assert_valid_shape::<AddressCandidate>();
    assert_valid_shape::<ProcessResultClass>();
    assert_valid_shape::<ProcessResult<u64>>();
    assert_valid_shape::<ConfirmationOutcome>();
    assert_valid_shape::<RebindConfirmation>();
    assert_valid_shape::<ConditionalWriteProposal>();
    assert_valid_shape::<BindingChange>();
    assert_valid_shape::<WriteConflict>();
    assert_valid_shape::<StoreWriteResult>();
    assert_valid_shape::<QueryTargetRequest>();
    assert_valid_shape::<PortfolioReadRequest>();
    assert_valid_shape::<KlendReadRequest>();
    assert_valid_shape::<FieldAnswer>();
    assert_valid_shape::<Currency>();
    assert_valid_shape::<ObservationPeriod>();
    assert_valid_shape::<PricingBasis>();
    assert_valid_shape::<FieldRequest>();
    assert_valid_shape::<MetricsReadRequest>();
    assert_valid_shape::<StopReason>();
    assert_valid_shape::<EvidenceOutcome>();
    assert_valid_shape::<UnexaminedScope>();
    assert_valid_shape::<ExternalEvidence>();
    assert_valid_shape::<FieldRequirement>();
    assert_valid_shape::<FieldRequirementStatus>();
    assert_valid_shape::<ReconciledPositions>();
    assert_valid_shape::<SealRequest>();
    assert_valid_shape::<OutputMode>();
    assert_valid_shape::<OutputRequest>();
    assert_valid_shape::<RenderedOutput>();

    // positions.rs
    assert_valid_shape::<ContractVersions>();
    assert_valid_shape::<CompatibilityRules>();
    assert_valid_shape::<FieldCatalog>();
    assert_valid_shape::<FieldContract>();
    assert_valid_shape::<FieldSource>();
    assert_valid_shape::<FieldVerification>();
    assert_valid_shape::<PendingVerification>();
    assert_valid_shape::<ValueSemantics>();
    assert_valid_shape::<MintDecimalsCatalog>();
    assert_valid_shape::<MintDecimalsEntry>();
    assert_valid_shape::<ValueKindDefinition>();
    assert_valid_shape::<UnitDefinition>();
    assert_valid_shape::<MissingRuleDefinition>();
    assert_valid_shape::<RateDisplayRule>();
    assert_valid_shape::<SourceMap>();
    assert_valid_shape::<SectionMapping>();
    assert_valid_shape::<SupplementalSource>();
    assert_valid_shape::<ReadBudget>();
    assert_valid_shape::<PendingSource>();

    // Private invariant-carrying shapes narrow their input domain.
    assert!(
        WalletAddress::DATA_SPEC
            .fields
            .iter()
            .all(|field| field.visibility == FieldVisibility::Private)
    );
    assert_eq!(
        ExactDecimal::DATA_SPEC.fields[0].visibility,
        FieldVisibility::Private
    );
    assert_eq!(
        AddressCandidate::DATA_SPEC.fields[0].visibility,
        FieldVisibility::Private
    );
    assert_eq!(ProcessResult::<u64>::DATA_SPEC.fields.len(), 4);
}

#[test]
fn observation_period_current_serializes_as_current_snapshot() {
    assert_eq!(
        serde_json::to_value(ObservationPeriod::Current).unwrap(),
        serde_json::json!("current")
    );
    assert_eq!(
        serde_json::from_str::<ObservationPeriod>("\"current\"").unwrap(),
        ObservationPeriod::Current
    );
    for variant in [
        ObservationPeriod::SevenDays,
        ObservationPeriod::ThirtyDays,
        ObservationPeriod::AllTime,
        ObservationPeriod::SinceInception,
        ObservationPeriod::Current,
        ObservationPeriod::Unknown,
    ] {
        let encoded = serde_json::to_string(&variant).unwrap();
        let decoded: ObservationPeriod = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, variant);
    }
}

#[test]
fn wallet_address_constructor_rejects_illegal_and_simulated_secret_input() {
    let parsed = WalletAddress::parse(WALLET_A).unwrap();
    assert_eq!(parsed.as_str(), WALLET_A);
    assert_eq!(parsed.bytes().len(), 32);
    assert_eq!(WalletAddress::from_bytes(parsed.bytes()), parsed);
    assert_eq!(WALLET_A.parse::<WalletAddress>().unwrap(), parsed);
    assert_eq!(parsed.to_string(), WALLET_A);

    let simulated_secret_array = "[1,2,3,4,5,6,7,8]";
    let long_key =
        "1GMkH3brNXiNNs1tiFZHu4yZSRrzJwxi5wB9bHFtMinfCXNnR1adh8Vo8NTheK4evneedH4qmvjeqcBBNAefgS";
    for bad in [
        "1",
        "1111",
        "0OIl",
        "not base58!",
        simulated_secret_array,
        long_key,
        "",
        " 4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a",
    ] {
        let error = WalletAddress::parse(bad).unwrap_err();
        assert_eq!(error, AddressError::InvalidPublicAddress);
        assert_eq!(error.to_string(), FIXED_ADDRESS_ERROR);
        if !bad.is_empty() {
            assert!(!error.to_string().contains(bad));
        }
        let json = serde_json::to_string(bad).unwrap();
        let deserialize_error = serde_json::from_str::<WalletAddress>(&json)
            .unwrap_err()
            .to_string();
        assert!(deserialize_error.contains(FIXED_ADDRESS_ERROR));
        if !bad.is_empty() {
            assert!(!deserialize_error.contains(bad));
        }
    }
}

#[test]
fn address_candidate_never_echoes_raw_input() {
    let raw = "[11,22,33,44,55,66,77,88]";
    let candidate = AddressCandidate::from_input(raw.to_string());
    assert_eq!(candidate.raw_input(), raw);
    assert_eq!(format!("{candidate:?}"), "AddressCandidate(<redacted>)");
    assert_eq!(format!("{candidate}"), "<redacted address input>");
    assert!(!format!("{candidate:?}").contains(raw));
    assert!(!format!("{candidate}").contains(raw));
}

#[test]
fn exact_decimal_constructor_and_serde_round_trip_share_the_same_rule() {
    for good in ["0", "-0", "-0.0446", "0.000000001", "123.450", "2.25"] {
        let parsed = ExactDecimal::parse(good).unwrap();
        assert_eq!(parsed.as_str(), good);
        assert_eq!(parsed.to_string(), good);
        let encoded = serde_json::to_string(&parsed).unwrap();
        assert_eq!(encoded, format!("\"{good}\""));
        let decoded: ExactDecimal = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, parsed);
    }
    let raw_invalid = "+1";
    let simulated_secret = "[1,2,3,4,5,6,7,8]";
    for bad in [
        "",
        raw_invalid,
        "1e-9",
        ".5",
        "1.",
        "1.2.3",
        "-",
        " 1",
        simulated_secret,
    ] {
        let error = ExactDecimal::parse(bad).unwrap_err();
        assert_eq!(error.code, SafeErrorCode::ContractViolation);
        assert_eq!(error.message, FIXED_DECIMAL_ERROR);
        if !bad.is_empty() {
            assert!(!error.to_string().contains(bad));
        }
        let json = serde_json::to_string(bad).unwrap();
        let deserialize_error = serde_json::from_str::<ExactDecimal>(&json)
            .unwrap_err()
            .to_string();
        assert!(deserialize_error.contains(FIXED_DECIMAL_ERROR));
        if !bad.is_empty() {
            assert!(!deserialize_error.contains(bad));
        }
    }
}

#[test]
fn other_constructors_succeed_and_keep_shape() {
    assert_eq!(ConfigId::new("cfg").0, "cfg");
    let account = AccountId::new("account");
    assert_eq!(account.as_str(), "account");
    let field = FieldId::new("field");
    assert_eq!(field.as_str(), "field");
    assert_eq!(Revision::INITIAL.get(), 0);
    assert_eq!(Revision::INITIAL.next(), Revision(1));
    assert_eq!(Revision(2).to_string(), "2");
    assert_eq!(Slot(7).get(), 7);
    assert_eq!(Timestamp::from_millis(1234).as_millis(), 1234);
    assert_eq!(FormatVersion::new("v1").as_str(), "v1");
    assert_eq!(PageVersion::new("p1").as_str(), "p1");
    let scope = Scope::new("cfg", Network::MainnetBeta);
    assert_eq!(scope.config_id, ConfigId::new("cfg"));
    assert_eq!(scope.network.as_str(), "mainnet-beta");
    assert_eq!(scope.network.to_string(), "mainnet-beta");
    assert_eq!("devnet".parse::<Network>().unwrap(), Network::Devnet);
    assert!("unknown".parse::<Network>().is_err());
    assert_eq!(Network::ALL.len(), 3);
    assert_eq!(PortfolioSection::ALL.len(), 8);
    assert_eq!(Direction::Ticket.as_str(), "ticket");

    let wallet = WalletAddress::parse(WALLET_A).unwrap();
    let bound = Binding::bound(Revision(2), wallet.clone());
    assert_eq!(bound.wallet(), Some(&wallet));
    assert_eq!(Binding::unbound(Revision(0)).wallet(), None);
    assert_eq!(Binding::cleared(Revision(3)).wallet(), None);
    let range = SlotRange::new(Some(Slot(1)), Some(Slot(2)));
    assert_eq!(range.min, Some(Slot(1)));
    let key = PositionKey::obligation(
        Network::MainnetBeta,
        wallet,
        EquityKind::Lending,
        "market",
        "obligation",
    );
    assert!(matches!(key.subject, PositionSubject::Obligation(_)));
    let error = SafeError::new(SafeErrorCode::InvalidInput, "fixed message");
    assert_eq!(error.to_string(), "fixed message");
}

fn sample_observation(wallet: WalletAddress) -> Observation {
    Observation {
        key: PositionKey::obligation(
            Network::MainnetBeta,
            wallet,
            EquityKind::Lending,
            "GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq",
            "g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT",
        ),
        line: None,
        field: FieldId::new("borrowing.deposit_quantity"),
        value: ObservationValue::Decimal(ExactDecimal::parse("10").unwrap()),
        unit: Unit::TokenAmount(9),
        source: SourceRef {
            origin: SourceOrigin::KlendProgram,
            locator: "fixture:synthetic".to_string(),
        },
        observed_at: Timestamp::from_millis(1_700_000_000_000),
        data_time: None,
        slot: Some(Slot(1000)),
        corroborating_sources: Vec::new(),
    }
}

fn sample_report() -> Report {
    let wallet = WalletAddress::parse(WALLET_A).unwrap();
    let scope = Scope::new("config-default", Network::MainnetBeta);
    let target = QueryTarget {
        request_id: RequestId("req-1".to_string()),
        scope: scope.clone(),
        wallet: wallet.clone(),
        binding_revision: Revision(2),
        read_started_at: Timestamp::from_millis(1_700_000_000_000),
        page_version: PageVersion::new(PAGE_VERSION),
    };
    let issue = Issue {
        code: IssueCode::PriceUnavailable,
        affected: vec![AffectedItem::Field(FieldId::new("borrowing.deposit_usd"))],
        reason: "price source unavailable".to_string(),
        next_step: "retry later".to_string(),
        retryable: true,
    };
    Report {
        schema_version: FormatVersion::new(JSON_SCHEMA_VERSION),
        command: CommandKind::Query,
        binding: Binding::bound(Revision(2), wallet),
        scope: Some(scope),
        target: Some(target),
        observed_at: Timestamp::from_millis(1_700_000_000_000),
        slot_range: Some(SlotRange::new(Some(Slot(1000)), Some(Slot(1000)))),
        scope_version: PageVersion::new(PAGE_VERSION),
        status: Completeness::Partial,
        coverage: Coverage {
            sections: Vec::new(),
            accounts: Vec::new(),
            conflicts: Vec::new(),
            slot_range: None,
        },
        groups: Vec::new(),
        positions: Vec::new(),
        issues: vec![issue],
    }
}

#[test]
fn report_serialization_round_trip_and_illegal_nested_values_are_rejected() {
    let report = sample_report();
    let encoded = serde_json::to_string(&report).unwrap();
    let decoded: Report = serde_json::from_str(&encoded).unwrap();
    assert_eq!(decoded, report);

    let mut value: serde_json::Value = serde_json::from_str(&encoded).unwrap();
    let legal_decimal = ObservationValue::Decimal(ExactDecimal::parse("10").unwrap());
    assert_eq!(
        serde_json::to_value(&legal_decimal).unwrap()["Decimal"],
        "10"
    );
    let decoded_value: ObservationValue =
        serde_json::from_value(serde_json::to_value(&legal_decimal).unwrap()).unwrap();
    assert_eq!(decoded_value, legal_decimal);

    // An illegal exact decimal cannot enter through deserialization.
    value["schema_version"] = serde_json::Value::String(JSON_SCHEMA_VERSION.to_string());
    value["issues"][0]["affected"][0] = serde_json::json!({"Field": "borrowing.deposit_usd"});
    let legal_again: Report = serde_json::from_value(value.clone()).unwrap();
    assert_eq!(legal_again, report);

    let mut bad_binding = value.clone();
    bad_binding["binding"]["state"] = serde_json::json!({"Bound": "[11,22,33,44,55,66,77,88]"});
    let error = serde_json::from_value::<Report>(bad_binding)
        .unwrap_err()
        .to_string();
    assert!(error.contains(FIXED_ADDRESS_ERROR));
    assert!(!error.contains("[11,22,33,44,55,66,77,88]"));
}

#[test]
fn embedded_contract_shapes_load_through_the_data_layer() {
    let versions = load_versions().unwrap();
    assert_eq!(versions.contract_version, CONTRACT_VERSION);
    assert_eq!(versions.page_version, PAGE_VERSION);
    assert_eq!(versions.config_version, CONFIG_VERSION);
    assert_eq!(versions.json_schema_version, JSON_SCHEMA_VERSION);
    assert_eq!(versions.reference_date, REFERENCE_DATE);
    assert_eq!(kamino_agent_data::positions::versions(), &versions);

    let catalog = load_field_catalog().unwrap();
    assert_eq!(catalog.page_version, PAGE_VERSION);
    assert!(catalog.get("common.wallet").is_some());
    assert!(catalog.pending_for("earn.total_earned").is_some());
    assert!(catalog.pending_for("earn.apy").is_none());
    assert_eq!(
        catalog.get("earn.apy").unwrap().verification.status,
        "verified"
    );
    assert_eq!(validate_data(&FieldCatalog::DATA_SPEC), Ok(()));

    let source_map = load_source_map().unwrap();
    assert_eq!(source_map.page_version, PAGE_VERSION);
    assert_eq!(source_map.sections.len(), PortfolioSection::ALL.len());
    assert_eq!(kamino_agent_data::positions::source_map(), &source_map);
    assert_eq!(validate_data(&SourceMap::DATA_SPEC), Ok(()));

    let semantics = load_value_semantics().unwrap();
    assert_eq!(semantics.page_version, PAGE_VERSION);
    assert_eq!(semantics.rate_display.example_input, "-0.0446");
    assert_eq!(kamino_agent_data::positions::value_semantics(), &semantics);
    assert_eq!(validate_data(&ValueSemantics::DATA_SPEC), Ok(()));

    let mint_decimals = load_mint_decimals().unwrap();
    assert_eq!(mint_decimals.page_version, PAGE_VERSION);
    assert_eq!(mint_decimals.contract_version, CONTRACT_VERSION);
    assert_eq!(mint_decimals.reference_date, REFERENCE_DATE);
    assert!(!mint_decimals.source.trim().is_empty());
    assert!(!mint_decimals.notes.trim().is_empty());
    assert_eq!(
        kamino_agent_data::positions::mint_decimals(),
        &mint_decimals
    );
    assert_eq!(validate_data(&MintDecimalsCatalog::DATA_SPEC), Ok(()));
}

#[test]
fn mint_decimals_catalog_maps_common_kamino_tokens() {
    let catalog = load_mint_decimals().unwrap();
    let usdc = [
        "EPjFWdd5", "AufqSSqe", "M2qN1xzy", "bapC8G4w", "EGGkZwyT", "Dt1v",
    ]
    .concat();
    let cbbtc = [
        "cbbtcf3a", "a214zXHb", "iAZQwf41", "22FBYbra", "NdFqgw4i", "Mij",
    ]
    .concat();
    let wsol = [
        "So111111", "11111111", "11111111", "11111111", "11111111", "112",
    ]
    .concat();
    let kmno = [
        "KMNo3nJs", "BXfcpJTV", "hZcXLW7R", "mTwTt4GV", "FE7suUBo", "9sS",
    ]
    .concat();
    assert_eq!(catalog.decimals_for(&usdc), Some(6));
    assert_eq!(catalog.decimals_for(&cbbtc), Some(8));
    assert_eq!(catalog.decimals_for(&wsol), Some(9));
    assert_eq!(catalog.decimals_for(&kmno), Some(6));
    let usdt = [
        "Es9vMFrz", "aCERmJfr", "F4H2FYD4", "KCoNkY11", "McCe8Ben", "wNYB",
    ]
    .concat();
    assert_eq!(catalog.decimals_for(&usdt), Some(6));
    assert_eq!(
        catalog.decimals_for("11111111111111111111111111111111"),
        None
    );

    let mut mints = BTreeSet::new();
    for entry in &catalog.mints {
        assert!(
            mints.insert(entry.mint.as_str()),
            "duplicate mint entry {}",
            entry.mint
        );
        assert!(!entry.symbol.trim().is_empty());
        assert!(
            WalletAddress::parse(&entry.mint).is_ok(),
            "catalog mint must be a canonical 32-byte public address: {}",
            entry.mint
        );
    }
}

#[test]
fn deserializing_illegal_observation_decimal_fails_at_construction() {
    let wallet = WalletAddress::parse(WALLET_A).unwrap();
    let observation = sample_observation(wallet);
    let mut value = serde_json::to_value(&observation).unwrap();
    value["value"] = serde_json::json!({"Decimal": "+1"});
    let error = serde_json::from_value::<Observation>(value)
        .unwrap_err()
        .to_string();
    assert!(error.contains(FIXED_DECIMAL_ERROR));
    assert!(!error.contains("+1"));
}

#[test]
fn chain_account_and_account_filter_round_trip_and_reject_malformed_input() {
    let account = ChainAccount {
        address: AccountId::new("g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT"),
        owner: AccountId::new("KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD"),
        data: vec![1, 2, 3, 4],
        slot: Some(Slot(42)),
    };
    let encoded = serde_json::to_string(&account).unwrap();
    let decoded: ChainAccount = serde_json::from_str(&encoded).unwrap();
    assert_eq!(decoded, account);

    let filter = AccountFilter {
        offset: 64,
        value: vec![0xAA, 0xBB, 0xCC],
    };
    let encoded = serde_json::to_string(&filter).unwrap();
    let decoded: AccountFilter = serde_json::from_str(&encoded).unwrap();
    assert_eq!(decoded, filter);

    assert!(
        serde_json::from_str::<ChainAccount>(r#"{"address":"a","owner":"b","slot":null}"#).is_err(),
        "a ChainAccount without data must be rejected"
    );
    assert!(
        serde_json::from_str::<ChainAccount>(
            r#"{"address":"a","owner":"b","data":"not-bytes","slot":null}"#
        )
        .is_err(),
        "non-byte account data must be rejected"
    );
    assert!(
        serde_json::from_str::<AccountFilter>(r#"{"offset":-1,"value":[]}"#).is_err(),
        "a negative filter offset must be rejected"
    );
    assert!(
        serde_json::from_str::<AccountFilter>(r#"{"offset":0}"#).is_err(),
        "a filter without value must be rejected"
    );
}

#[test]
fn observation_provenance_collection_round_trips_and_defaults_for_legacy_json() {
    let wallet = WalletAddress::parse(WALLET_A).unwrap();
    let mut observation = sample_observation(wallet);
    let second_source = SourceRef {
        origin: SourceOrigin::PortfolioApi,
        locator: "portfolio:lending:row0".to_string(),
    };
    observation
        .corroborating_sources
        .push(second_source.clone());

    let value = serde_json::to_value(&observation).unwrap();
    assert_eq!(value["corroborating_sources"].as_array().unwrap().len(), 1);
    assert!(
        !observation
            .corroborating_sources
            .contains(&observation.source)
    );
    let decoded: Observation = serde_json::from_value(value).unwrap();
    assert_eq!(decoded, observation);

    let legacy =
        serde_json::to_value(sample_observation(WalletAddress::parse(WALLET_A).unwrap())).unwrap();
    assert!(legacy.get("corroborating_sources").is_none());
    let decoded: Observation = serde_json::from_value(legacy).unwrap();
    assert!(decoded.corroborating_sources.is_empty());
}
