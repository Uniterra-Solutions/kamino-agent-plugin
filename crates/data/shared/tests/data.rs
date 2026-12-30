//! Data-layer tests: constructor rejection and success, deserialization through
//! the same constructors, serialization round trips and macro coverage.

use std::collections::BTreeSet;
use std::str::FromStr;

use uniclaviger_data::contracts::*;
use uniclaviger_data::positions::*;
use uniclaviger_data::shapes::*;
use uniclaviger_kernel::{BoundaryData, FieldVisibility, validate_data};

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

    // neutral facts in shapes.rs
    assert_valid_shape::<ScopeId>();
    assert_valid_shape::<Address>();
    assert_valid_shape::<PageCursor>();
    assert_valid_shape::<TransactionId>();
    assert_valid_shape::<TransferId>();
    assert_valid_shape::<ChainId>();
    assert_valid_shape::<AssetId>();
    assert_valid_shape::<OccurredAt>();
    assert_valid_shape::<BlockPosition>();
    assert_valid_shape::<Asset>();
    assert_valid_shape::<AssetAmount>();
    assert_valid_shape::<AmountLimit>();
    assert_valid_shape::<FeeSample>();
    assert_valid_shape::<AccountContent>();
    assert_valid_shape::<AccountAbsenceReason>();
    assert_valid_shape::<AccountAbsenceEvidence>();
    assert_valid_shape::<AccountObservation>();
    assert_valid_shape::<DigestValue>();
    assert_valid_shape::<SignatureValue>();
    assert_valid_shape::<MessageSignature>();
    assert_valid_shape::<Payer>();
    assert_valid_shape::<RecipientAccount>();
    assert_valid_shape::<TransactionParameter>();
    assert_valid_shape::<TransactionParameters>();
    assert_valid_shape::<TransactionReference>();
    assert_valid_shape::<SourceEventFact>();
    assert_valid_shape::<SourceEventProof>();
    assert_valid_shape::<ObservedCredit>();
    assert_valid_shape::<VersionStamp>();
    assert_valid_shape::<MetricSample>();
    assert_valid_shape::<HistorySummary>();
    assert_valid_shape::<ObservedFact>();
    assert_valid_shape::<SimulationValue>();
    assert_valid_shape::<SimulationDiff>();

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
    assert_eq!(uniclaviger_data::positions::versions(), &versions);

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
    assert_eq!(uniclaviger_data::positions::source_map(), &source_map);
    assert_eq!(validate_data(&SourceMap::DATA_SPEC), Ok(()));

    let semantics = load_value_semantics().unwrap();
    assert_eq!(semantics.page_version, PAGE_VERSION);
    assert_eq!(semantics.rate_display.example_input, "-0.0446");
    assert_eq!(uniclaviger_data::positions::value_semantics(), &semantics);
    assert_eq!(validate_data(&ValueSemantics::DATA_SPEC), Ok(()));

    let mint_decimals = load_mint_decimals().unwrap();
    assert_eq!(mint_decimals.page_version, PAGE_VERSION);
    assert_eq!(mint_decimals.contract_version, CONTRACT_VERSION);
    assert_eq!(mint_decimals.reference_date, REFERENCE_DATE);
    assert!(!mint_decimals.source.trim().is_empty());
    assert!(!mint_decimals.notes.trim().is_empty());
    assert_eq!(uniclaviger_data::positions::mint_decimals(), &mint_decimals);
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

fn assert_round_trip<T>(value: &T)
where
    T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug,
{
    let encoded = serde_json::to_string(value).unwrap();
    let decoded: T = serde_json::from_str(&encoded).unwrap();
    assert_eq!(&decoded, value);
}

fn neutral_address() -> Address {
    Address::parse(WALLET_A).unwrap()
}

fn neutral_chain() -> ChainId {
    ChainId::parse("ethereum-mainnet").unwrap()
}

fn neutral_asset() -> Asset {
    Asset::new(AssetId::parse("usdc").unwrap(), "USDC", 6).unwrap()
}

fn neutral_block() -> BlockPosition {
    BlockPosition::new(Slot(42), Some(100), Some("abc123".to_string())).unwrap()
}

fn neutral_source() -> SourceRef {
    SourceRef {
        origin: SourceOrigin::HostClock,
        locator: "fixture:neutral".to_string(),
    }
}

fn neutral_occurred_at() -> OccurredAt {
    OccurredAt::from_millis(1_700_000_000_000).unwrap()
}

fn neutral_amount() -> AssetAmount {
    AssetAmount::new(neutral_asset(), 1_000_000, Unit::TokenAmount(6)).unwrap()
}

fn neutral_digest() -> DigestValue {
    DigestValue::parse_hex(&"ab".repeat(32)).unwrap()
}

fn neutral_signature() -> SignatureValue {
    SignatureValue::new(vec![1, 2, 3, 4]).unwrap()
}

#[test]
fn neutral_identifiers_reject_blank_or_whitespace_and_round_trip() {
    let scope_id = ScopeId::parse("cfg-1").unwrap();
    assert_eq!(ScopeId::from_str("cfg-1").unwrap(), scope_id);
    assert_eq!(scope_id.to_string(), "cfg-1");
    assert_eq!(scope_id.as_str(), "cfg-1");
    assert_eq!(ScopeId::new("cfg-1").unwrap(), scope_id);

    macro_rules! check_id {
        ($ty:ty, $value:expr) => {{
            let value: $ty = $value;
            let encoded = serde_json::to_string(&value).unwrap();
            assert!(encoded.starts_with('"'));
            assert!(!value.as_str().is_empty());
            assert_eq!(value.to_string(), value.as_str());
            let decoded: $ty = serde_json::from_str(&encoded).unwrap();
            assert_eq!(decoded, value);
        }};
    }
    check_id!(ScopeId, scope_id.clone());
    check_id!(Address, Address::parse(WALLET_A).unwrap());
    check_id!(PageCursor, PageCursor::parse("cursor:1").unwrap());
    check_id!(TransactionId, TransactionId::parse("0xdeadbeef").unwrap());
    check_id!(TransferId, TransferId::parse("transfer-1_A").unwrap());
    check_id!(ChainId, ChainId::parse("ethereum-mainnet").unwrap());
    check_id!(AssetId, AssetId::parse("usdc").unwrap());
    assert_eq!(
        serde_json::from_str::<Address>(&serde_json::to_string(WALLET_A).unwrap()).unwrap(),
        neutral_address()
    );

    let rejected = ["", " ", "  ", "a b", "\t", "a\nb", " a", "a "];
    for bad in rejected {
        assert!(ScopeId::parse(bad).is_err(), "ScopeId accepted {bad:?}");
        assert!(Address::parse(bad).is_err(), "Address accepted {bad:?}");
        assert!(
            PageCursor::parse(bad).is_err(),
            "PageCursor accepted {bad:?}"
        );
        assert!(
            TransactionId::parse(bad).is_err(),
            "TransactionId accepted {bad:?}"
        );
        assert!(
            TransferId::parse(bad).is_err(),
            "TransferId accepted {bad:?}"
        );
        assert!(ChainId::parse(bad).is_err(), "ChainId accepted {bad:?}");
        assert!(AssetId::parse(bad).is_err(), "AssetId accepted {bad:?}");
        assert!(serde_json::from_str::<ScopeId>(&serde_json::to_string(bad).unwrap()).is_err());
        assert!(serde_json::from_str::<Address>(&serde_json::to_string(bad).unwrap()).is_err());
        assert!(serde_json::from_str::<PageCursor>(&serde_json::to_string(bad).unwrap()).is_err());
        assert!(
            serde_json::from_str::<TransactionId>(&serde_json::to_string(bad).unwrap()).is_err()
        );
        assert!(serde_json::from_str::<TransferId>(&serde_json::to_string(bad).unwrap()).is_err());
        assert!(serde_json::from_str::<ChainId>(&serde_json::to_string(bad).unwrap()).is_err());
        assert!(serde_json::from_str::<AssetId>(&serde_json::to_string(bad).unwrap()).is_err());
    }
    for bad in ["-", "_", "a/b", "a:b", "a,b", "é"] {
        assert!(
            TransferId::parse(bad).is_err(),
            "TransferId accepted {bad:?}"
        );
        assert!(Address::parse(bad).is_err(), "Address accepted {bad:?}");
    }
    for bad in ["a/b", "a,b", "é"] {
        assert!(ChainId::parse(bad).is_err(), "ChainId accepted {bad:?}");
        assert!(AssetId::parse(bad).is_err(), "AssetId accepted {bad:?}");
    }
    assert!(PageCursor::parse("é").is_err());
    assert!(TransactionId::parse("é").is_err());
    assert!(ScopeId::parse("é").is_ok());
}

#[test]
fn neutral_facts_round_trip_and_keep_checked_fields() {
    let occurred = neutral_occurred_at();
    assert_eq!(occurred.as_millis(), 1_700_000_000_000);
    assert_eq!(occurred.to_string(), "1700000000000");
    assert_round_trip(&occurred);

    let block = neutral_block();
    assert_eq!(block.slot(), Slot(42));
    assert_eq!(block.height(), Some(100));
    assert_eq!(block.block_hash(), Some("abc123"));
    assert_round_trip(&block);

    let asset = neutral_asset();
    assert_eq!(asset.id().as_str(), "usdc");
    assert_eq!(asset.symbol(), "USDC");
    assert_eq!(asset.decimals(), 6);
    assert_round_trip(&asset);

    let amount = neutral_amount();
    assert_eq!(amount.amount(), 1_000_000);
    assert_eq!(amount.unit(), &Unit::TokenAmount(6));
    assert_round_trip(&amount);

    let limit = AmountLimit::new(asset.clone(), 10_000_000, Unit::TokenAmount(6)).unwrap();
    assert_eq!(limit.limit(), 10_000_000);
    assert_round_trip(&limit);

    let fee = FeeSample::new(
        asset.clone(),
        5_000,
        Unit::TokenAmount(6),
        neutral_source(),
        occurred,
    )
    .unwrap();
    assert_eq!(fee.amount(), 5_000);
    assert_eq!(fee.observed_at(), occurred);
    assert_round_trip(&fee);

    let content = AccountContent::new(
        neutral_address(),
        Address::parse("11111111111111111111111111111111").unwrap(),
        vec![1, 2, 3],
        Slot(42),
    );
    assert_eq!(content.data(), &[1, 2, 3]);
    assert_round_trip(&content);

    let absence = AccountAbsenceEvidence::new(
        neutral_address(),
        Slot(42),
        occurred,
        neutral_source(),
        AccountAbsenceReason::MissingAccount,
    )
    .unwrap();
    assert_eq!(absence.slot(), Slot(42));
    assert_eq!(absence.reason(), AccountAbsenceReason::MissingAccount);
    assert_round_trip(&absence);

    let present = AccountObservation::Present(content);
    let absent = AccountObservation::Absent(absence);
    assert_round_trip(&present);
    assert_round_trip(&absent);

    let digest = neutral_digest();
    assert_eq!(digest.to_hex(), "ab".repeat(32));
    assert_eq!(digest.to_string(), "ab".repeat(32));
    assert_eq!(digest.bytes(), [0xab; 32]);
    assert_eq!(DigestValue::from_bytes(digest.bytes()), digest);
    assert_eq!(digest.to_string().parse::<DigestValue>().unwrap(), digest);
    assert_round_trip(&digest);

    let signature = neutral_signature();
    assert_eq!(signature.as_bytes(), &[1, 2, 3, 4]);
    assert_eq!(signature.to_hex(), "01020304");
    assert_eq!("01020304".parse::<SignatureValue>().unwrap(), signature);
    assert_eq!(SignatureValue::parse_hex("01020304").unwrap(), signature);
    assert_round_trip(&signature);

    let message_signature = MessageSignature::new(digest, signature);
    assert_eq!(message_signature.digest(), digest);
    assert_round_trip(&message_signature);

    let payer = Payer::new(neutral_chain(), neutral_address());
    assert_eq!(payer.chain().as_str(), "ethereum-mainnet");
    assert_round_trip(&payer);

    let recipient = RecipientAccount::new(neutral_chain(), neutral_address());
    assert_round_trip(&recipient);

    let parameter = TransactionParameter::new(
        FieldId::new("amount"),
        ObservationValue::Decimal(ExactDecimal::parse("10").unwrap()),
        Unit::TokenAmount(6),
    )
    .unwrap();
    assert_round_trip(&parameter);

    let parameters = TransactionParameters::new(
        neutral_chain(),
        payer.clone(),
        Some(recipient.clone()),
        Some(limit),
        vec![parameter],
    )
    .unwrap();
    assert_eq!(parameters.parameters().len(), 1);
    assert_round_trip(&parameters);

    let transaction =
        TransactionReference::new(neutral_chain(), TransactionId::parse("0xabc").unwrap());
    assert_round_trip(&transaction);

    let source_event = SourceEventFact::new(
        neutral_chain(),
        transaction.clone(),
        7,
        neutral_address(),
        block.clone(),
        occurred,
    )
    .unwrap();
    assert_eq!(source_event.event_index(), 7);
    assert_round_trip(&source_event);

    let proof = SourceEventProof::new(
        TransferId::parse("transfer-1").unwrap(),
        digest,
        source_event.clone(),
        vec![0xde, 0xad],
        occurred,
    )
    .unwrap();
    assert_eq!(proof.proof(), &[0xde, 0xad]);
    assert_round_trip(&proof);

    let credit = ObservedCredit::new(
        TransferId::parse("transfer-1").unwrap(),
        transaction,
        neutral_address(),
        asset.clone(),
        amount,
        block.clone(),
        occurred,
    )
    .unwrap();
    assert_eq!(credit.asset(), &asset);
    assert_round_trip(&credit);

    let version = VersionStamp::new(FormatVersion::new("fact/v1"), Revision(3)).unwrap();
    assert_eq!(version.revision(), Revision(3));
    assert_round_trip(&version);

    let metric = MetricSample::new(
        FieldId::new("apy"),
        ObservationValue::Decimal(ExactDecimal::parse("0.05").unwrap()),
        Unit::Ratio,
        neutral_source(),
        occurred,
        Some(block.clone()),
    )
    .unwrap();
    assert_eq!(metric.observed_at(), occurred);
    assert_round_trip(&metric);

    let history = HistorySummary::new(Revision(1), Revision(3), 2, occurred).unwrap();
    assert_eq!(history.entry_count(), 2);
    assert_round_trip(&history);

    let fact = ObservedFact::new(
        FieldId::new("balance"),
        ObservationValue::Boolean(true),
        Unit::Boolean,
        neutral_source(),
        occurred,
        Some(Slot(7)),
    )
    .unwrap();
    assert_eq!(fact.slot(), Some(Slot(7)));
    assert_round_trip(&fact);

    let simulation_value = SimulationValue::new(
        neutral_address(),
        FieldId::new("balance"),
        ObservationValue::Decimal(ExactDecimal::parse("10").unwrap()),
        ObservationValue::Decimal(ExactDecimal::parse("12").unwrap()),
        Unit::TokenAmount(6),
    )
    .unwrap();
    assert_round_trip(&simulation_value);

    let simulation = SimulationDiff::new(block, vec![simulation_value], occurred);
    assert_eq!(simulation.values().len(), 1);
    assert_round_trip(&simulation);
}

#[test]
fn neutral_facts_reject_negative_wrong_unit_and_missing_fields() {
    assert!(OccurredAt::from_millis(-1).is_err());
    assert!(serde_json::from_str::<OccurredAt>("-1").is_err());

    let asset = neutral_asset();
    let wrong_unit_amounts = [Unit::TokenAmount(9), Unit::Usd, Unit::Count];
    for unit in wrong_unit_amounts {
        assert!(AssetAmount::new(asset.clone(), 1, unit.clone()).is_err());
        assert!(AmountLimit::new(asset.clone(), 1, unit.clone()).is_err());
        assert!(
            FeeSample::new(
                asset.clone(),
                1,
                unit,
                neutral_source(),
                neutral_occurred_at()
            )
            .is_err()
        );
    }
    for unit in [Unit::Boolean, Unit::Text, Unit::Identifier] {
        assert!(
            ObservedFact::new(
                FieldId::new("field"),
                ObservationValue::Decimal(ExactDecimal::parse("1").unwrap()),
                unit,
                neutral_source(),
                neutral_occurred_at(),
                None
            )
            .is_err()
        );
    }

    let mut amount_json = serde_json::to_value(neutral_amount()).unwrap();
    amount_json["amount"] = serde_json::json!(-1);
    assert!(serde_json::from_value::<AssetAmount>(amount_json).is_err());

    let mut amount_json = serde_json::to_value(neutral_amount()).unwrap();
    amount_json["unit"] = serde_json::json!({"TokenAmount": 9});
    assert!(serde_json::from_value::<AssetAmount>(amount_json).is_err());

    let mut amount_json = serde_json::to_value(neutral_amount()).unwrap();
    amount_json.as_object_mut().unwrap().remove("asset");
    assert!(serde_json::from_value::<AssetAmount>(amount_json).is_err());

    let mut limit_json =
        serde_json::to_value(AmountLimit::new(asset.clone(), 10, Unit::TokenAmount(6)).unwrap())
            .unwrap();
    limit_json["limit"] = serde_json::json!(-5);
    assert!(serde_json::from_value::<AmountLimit>(limit_json).is_err());

    let fee = FeeSample::new(
        asset.clone(),
        1,
        Unit::TokenAmount(6),
        neutral_source(),
        neutral_occurred_at(),
    )
    .unwrap();
    let mut fee_json = serde_json::to_value(&fee).unwrap();
    fee_json["amount"] = serde_json::json!(-1);
    assert!(serde_json::from_value::<FeeSample>(fee_json).is_err());

    let mut fee_json = serde_json::to_value(&fee).unwrap();
    fee_json["source"]["locator"] = serde_json::json!(" ");
    assert!(serde_json::from_value::<FeeSample>(fee_json).is_err());

    assert!(
        FeeSample::new(
            asset.clone(),
            1,
            Unit::TokenAmount(6),
            SourceRef {
                origin: SourceOrigin::HostClock,
                locator: String::new(),
            },
            neutral_occurred_at(),
        )
        .is_err()
    );

    for bad_name in ["", " ", "a b", "x\ny"] {
        assert!(
            TransactionParameter::new(
                FieldId::new(bad_name),
                ObservationValue::Boolean(true),
                Unit::Boolean,
            )
            .is_err(),
            "blank field name accepted {bad_name:?}"
        );
        assert!(
            ObservedFact::new(
                FieldId::new(bad_name),
                ObservationValue::Boolean(true),
                Unit::Boolean,
                neutral_source(),
                neutral_occurred_at(),
                None,
            )
            .is_err()
        );
        assert!(
            MetricSample::new(
                FieldId::new(bad_name),
                ObservationValue::Boolean(true),
                Unit::Boolean,
                neutral_source(),
                neutral_occurred_at(),
                None,
            )
            .is_err()
        );
        assert!(
            SimulationValue::new(
                neutral_address(),
                FieldId::new(bad_name),
                ObservationValue::Boolean(true),
                ObservationValue::Boolean(false),
                Unit::Boolean,
            )
            .is_err()
        );
    }

    assert!(
        TransactionParameter::new(
            FieldId::new("flag"),
            ObservationValue::Decimal(ExactDecimal::parse("1").unwrap()),
            Unit::Boolean,
        )
        .is_err()
    );
    assert!(
        TransactionParameter::new(
            FieldId::new("label"),
            ObservationValue::Text("x".to_string()),
            Unit::TokenAmount(6),
        )
        .is_err()
    );
    assert!(
        SimulationValue::new(
            neutral_address(),
            FieldId::new("field"),
            ObservationValue::Decimal(ExactDecimal::parse("1").unwrap()),
            ObservationValue::Boolean(true),
            Unit::TokenAmount(6),
        )
        .is_err()
    );

    let block = neutral_block();
    let mut block_json = serde_json::to_value(&block).unwrap();
    block_json.as_object_mut().unwrap().remove("slot");
    assert!(serde_json::from_value::<BlockPosition>(block_json).is_err());

    let asset_json = serde_json::to_value(&asset).unwrap();
    let mut missing_asset = asset_json.clone();
    missing_asset.as_object_mut().unwrap().remove("decimals");
    assert!(serde_json::from_value::<Asset>(missing_asset).is_err());
    let mut blank_asset = asset_json;
    blank_asset["symbol"] = serde_json::json!(" ");
    assert!(serde_json::from_value::<Asset>(blank_asset).is_err());

    let content = AccountContent::new(neutral_address(), neutral_address(), vec![1], Slot(1));
    let mut content_json = serde_json::to_value(&content).unwrap();
    content_json.as_object_mut().unwrap().remove("data");
    assert!(serde_json::from_value::<AccountContent>(content_json).is_err());

    let parameters = TransactionParameters::new(
        neutral_chain(),
        Payer::new(neutral_chain(), neutral_address()),
        None,
        None,
        Vec::new(),
    )
    .unwrap();
    let mut parameters_json = serde_json::to_value(&parameters).unwrap();
    parameters_json
        .as_object_mut()
        .unwrap()
        .remove("parameters");
    assert!(serde_json::from_value::<TransactionParameters>(parameters_json).is_err());
    let mut parameters_json = serde_json::to_value(&parameters).unwrap();
    parameters_json["payer"]["chain"] = serde_json::json!("solana-mainnet-beta");
    assert!(serde_json::from_value::<TransactionParameters>(parameters_json).is_err());

    let signature = MessageSignature::new(neutral_digest(), neutral_signature());
    let mut signature_json = serde_json::to_value(&signature).unwrap();
    signature_json.as_object_mut().unwrap().remove("signature");
    assert!(serde_json::from_value::<MessageSignature>(signature_json).is_err());

    let version = VersionStamp::new(FormatVersion::new("v1"), Revision(0)).unwrap();
    let mut version_json = serde_json::to_value(&version).unwrap();
    version_json["schema"] = serde_json::json!(" ");
    assert!(serde_json::from_value::<VersionStamp>(version_json).is_err());

    let mut history_json = serde_json::to_value(
        HistorySummary::new(Revision(1), Revision(2), 1, neutral_occurred_at()).unwrap(),
    )
    .unwrap();
    history_json["from_revision"] = serde_json::json!(3);
    assert!(serde_json::from_value::<HistorySummary>(history_json).is_err());

    let transaction =
        TransactionReference::new(neutral_chain(), TransactionId::parse("0xabc").unwrap());
    let source_event = SourceEventFact::new(
        neutral_chain(),
        transaction.clone(),
        0,
        neutral_address(),
        block.clone(),
        neutral_occurred_at(),
    )
    .unwrap();
    let proof = SourceEventProof::new(
        TransferId::parse("transfer-1").unwrap(),
        neutral_digest(),
        source_event.clone(),
        vec![1],
        neutral_occurred_at(),
    )
    .unwrap();
    let mut proof_json = serde_json::to_value(&proof).unwrap();
    proof_json["proof"] = serde_json::json!([]);
    assert!(serde_json::from_value::<SourceEventProof>(proof_json).is_err());
    let mut proof_json = serde_json::to_value(&proof).unwrap();
    proof_json.as_object_mut().unwrap().remove("proof");
    assert!(serde_json::from_value::<SourceEventProof>(proof_json).is_err());
    let mut source_json = serde_json::to_value(&source_event).unwrap();
    source_json["transaction"]["chain"] = serde_json::json!("arbitrum-one");
    assert!(serde_json::from_value::<SourceEventFact>(source_json).is_err());

    let other_asset = Asset::new(AssetId::parse("weth").unwrap(), "WETH", 18).unwrap();
    assert!(
        ObservedCredit::new(
            TransferId::parse("transfer-1").unwrap(),
            transaction.clone(),
            neutral_address(),
            other_asset,
            neutral_amount(),
            block,
            neutral_occurred_at(),
        )
        .is_err()
    );

    let simulation_value = SimulationValue::new(
        neutral_address(),
        FieldId::new("balance"),
        ObservationValue::Decimal(ExactDecimal::parse("1").unwrap()),
        ObservationValue::Decimal(ExactDecimal::parse("2").unwrap()),
        Unit::TokenAmount(6),
    )
    .unwrap();
    let mut simulation_json = serde_json::to_value(SimulationDiff::new(
        neutral_block(),
        vec![simulation_value],
        neutral_occurred_at(),
    ))
    .unwrap();
    simulation_json
        .as_object_mut()
        .unwrap()
        .remove("observed_at");
    assert!(serde_json::from_value::<SimulationDiff>(simulation_json).is_err());
}

#[test]
fn neutral_absence_evidence_cannot_be_forged() {
    let source = SourceRef {
        origin: SourceOrigin::KlendProgram,
        locator: " ".to_string(),
    };
    assert!(
        AccountAbsenceEvidence::new(
            neutral_address(),
            Slot(1),
            neutral_occurred_at(),
            source,
            AccountAbsenceReason::MissingAccount,
        )
        .is_err()
    );

    let evidence = AccountAbsenceEvidence::new(
        neutral_address(),
        Slot(1),
        neutral_occurred_at(),
        neutral_source(),
        AccountAbsenceReason::OwnerMismatch,
    )
    .unwrap();
    let valid = serde_json::to_value(&evidence).unwrap();
    assert_eq!(
        serde_json::from_value::<AccountAbsenceEvidence>(valid.clone()).unwrap(),
        evidence
    );

    let mut missing_source = valid.clone();
    missing_source.as_object_mut().unwrap().remove("source");
    assert!(serde_json::from_value::<AccountAbsenceEvidence>(missing_source).is_err());

    let mut missing_time = valid.clone();
    missing_time.as_object_mut().unwrap().remove("observed_at");
    assert!(serde_json::from_value::<AccountAbsenceEvidence>(missing_time).is_err());

    let mut missing_slot = valid.clone();
    missing_slot.as_object_mut().unwrap().remove("slot");
    assert!(serde_json::from_value::<AccountAbsenceEvidence>(missing_slot).is_err());

    let mut blank_source = valid.clone();
    blank_source["source"]["locator"] = serde_json::json!("");
    assert!(serde_json::from_value::<AccountAbsenceEvidence>(blank_source).is_err());

    let mut negative_time = valid.clone();
    negative_time["observed_at"] = serde_json::json!(-1);
    assert!(serde_json::from_value::<AccountAbsenceEvidence>(negative_time).is_err());

    let mut forged_with_bytes = valid.clone();
    forged_with_bytes["data"] = serde_json::json!([1, 2, 3]);
    assert!(serde_json::from_value::<AccountAbsenceEvidence>(forged_with_bytes).is_err());

    let mut forged_absence = serde_json::json!({
        "Absent": {
            "address": WALLET_A,
            "slot": 1,
            "observed_at": 1
        }
    });
    assert!(serde_json::from_value::<AccountObservation>(forged_absence.clone()).is_err());
    forged_absence["Absent"]["source"] = serde_json::json!(null);
    forged_absence["Absent"]["reason"] = serde_json::json!("missing_account");
    assert!(serde_json::from_value::<AccountObservation>(forged_absence).is_err());
}
