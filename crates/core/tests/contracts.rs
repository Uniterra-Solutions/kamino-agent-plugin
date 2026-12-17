//! Contract tests for the shared declarations, expected samples and kernel
//! tooling.

use std::collections::BTreeSet;
use std::str::FromStr;

use kamino_agent_components::address::validate_address_candidate;
use kamino_agent_components::binding::{binding_is_bound, binding_is_unbound};
use kamino_agent_components::requirements::field_requirement_from_contract;
use kamino_agent_components::results::{process_result_class, process_result_error};
use kamino_agent_components::values::{exact_decimal_is_negative, exact_decimal_is_zero};
use kamino_agent_core::contracts::{
    CollectKlendTask, CollectMetricsTask, CollectPortfolioTask, ConfirmRebindTask,
    CreateQueryTargetTask, ProjectOutputTask, ReadBindingTask, ReconcilePositionsTask,
    SealReportTask, StoreBindingTask, TaskContract, TaskKind, TaskSignature, ValidateAddressTask,
    WriteAuthority,
};
use kamino_agent_data::contracts::{
    AddressCandidate, BindingChange, ConditionalWriteProposal, ConfirmationOutcome, Currency,
    EvidenceOutcome, ExternalEvidence, FieldAnswer, FieldRequirementStatus, KlendReadRequest,
    MetricsReadRequest, ObservationPeriod, OutputMode, OutputRequest, PortfolioReadRequest,
    PricingBasis, ProcessResult, ProcessResultClass, QueryTargetRequest, RebindConfirmation,
    ReconciledPositions, RenderedOutput, SealRequest, StoreWriteResult, UnexaminedScope,
    WriteConflict,
};
use kamino_agent_data::positions::{
    CONFIG_VERSION, CONTRACT_VERSION, FieldCatalog, JSON_SCHEMA_VERSION, PAGE_VERSION,
    REFERENCE_DATE, field_catalog, load_field_catalog, load_source_map, load_value_semantics,
    load_versions, source_map, value_semantics, versions,
};
use kamino_agent_data::shapes::*;
use kamino_agent_kernel::{
    BoundaryData, DataFieldSpec, DataSpec, FieldTypeKind, FieldVisibility, KernelError,
    MachineSpec, Transition, data, machine, validate_data, validate_machine,
    validate_machine_const,
};

// ---------------------------------------------------------------------------
// Kernel positive declarations
// ---------------------------------------------------------------------------

machine! {
    pub sample_flow {
        initial: Start;
        states { Start, Working }
        terminal { Done, Rejected }
        events { Begin, Fail, Finish }
        open { Start, Working }
        transitions {
            Start { Begin => Working }
            Working {
                Fail => Rejected,
                Finish => Done,
            }
        }
    }
}

machine! {
    pub binding_flow {
        initial: CheckInput;
        states { CheckInput, ReadBinding, AwaitConfirmation }
        terminal { Rejected, SettingError, Current, SubmitProposal }
        events {
            InputRejected, InputValid, BindingUnreadable, BindingCurrent,
            BindingClearedOrAbsent, BindingDifferent, Confirmed, Cancelled, Unconfirmed
        }
        open { CheckInput, ReadBinding, AwaitConfirmation }
        transitions {
            CheckInput {
                InputRejected => Rejected,
                InputValid => ReadBinding,
            }
            ReadBinding {
                BindingUnreadable => SettingError,
                BindingCurrent => Current,
                BindingClearedOrAbsent => SubmitProposal,
                BindingDifferent => AwaitConfirmation,
            }
            AwaitConfirmation {
                Confirmed => SubmitProposal,
                Cancelled => Current,
                Unconfirmed => Current,
            }
        }
    }
}

machine! {
    pub query_flow {
        initial: AcquireTarget;
        states { AcquireTarget, Collect, MapEquity, FillFields, Seal }
        terminal { Unbound, SettingError, ErrorReport, PartialReport, CompleteReport }
        events {
            UnboundFound, ReadFailed, TargetFrozen, NoUsableFacts, FactsAvailable,
            NeedsFields, NoMoreFields, FieldsResolved, SealedComplete, SealedPartial, SealedError
        }
        open { AcquireTarget, Collect, MapEquity, FillFields, Seal }
        transitions {
            AcquireTarget {
                UnboundFound => Unbound,
                ReadFailed => SettingError,
                TargetFrozen => Collect,
            }
            Collect {
                NoUsableFacts => ErrorReport,
                FactsAvailable => MapEquity,
            }
            MapEquity {
                NeedsFields => FillFields,
                NoMoreFields => Seal,
            }
            FillFields {
                FieldsResolved => Seal,
            }
            Seal {
                SealedComplete => CompleteReport,
                SealedPartial => PartialReport,
                SealedError => ErrorReport,
            }
        }
    }
}

data! {
    pub struct SampleBoundary {
        pub id: u64,
        pub label: String,
        pub tags: Vec<String>,
        pub optional_slot: Option<Slot>,
    }
}

data! {
    pub enum SampleChoice {
        Empty,
        Named(String),
        Pair(u64, String),
    }
}

data! {
    pub struct SampleNewtype(pub String);
}

const WALLET_A: &str = "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a";

fn sample_key(wallet: WalletAddress) -> PositionKey {
    PositionKey::obligation(
        Network::MainnetBeta,
        wallet,
        EquityKind::Lending,
        "GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq",
        "g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT",
    )
}

fn sample_observation(wallet: WalletAddress, field: &str, value: &str) -> Observation {
    Observation {
        key: sample_key(wallet),
        line: Some(AssetLine {
            direction: Direction::Deposit,
            reserve: Some(AccountId::new(
                "2M63RiFcaBhnuEY26tPQJUw7ALwr67d3etXXd5wWSctG",
            )),
            mint: MintId("2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK".to_string()),
        }),
        field: FieldId::new(field),
        value: ObservationValue::Decimal(ExactDecimal::parse(value).unwrap()),
        unit: Unit::TokenAmount(9),
        source: SourceRef {
            origin: SourceOrigin::KlendProgram,
            locator: "fixture:synthetic_wallet_a".to_string(),
        },
        observed_at: Timestamp::from_millis(1_700_000_000_000),
        data_time: Some(Timestamp::from_millis(1_700_000_000_000)),
        slot: Some(Slot(1000)),
    }
}

#[test]
fn kernel_positive_machines_are_valid_and_step() {
    assert_eq!(validate_machine(&sample_flow::SPEC), Ok(()));
    assert!(validate_machine_const(&sample_flow::SPEC));
    assert_eq!(sample_flow::NAME, "sample_flow");
    assert_eq!(sample_flow::State::ALL.len(), 4);
    assert_eq!(sample_flow::Event::ALL.len(), 3);
    assert_eq!(
        sample_flow::State::Start.step(sample_flow::Event::Begin),
        Some(sample_flow::State::Working)
    );
    assert_eq!(
        sample_flow::State::Working.step(sample_flow::Event::Finish),
        Some(sample_flow::State::Done)
    );
    assert_eq!(
        sample_flow::State::Start.step(sample_flow::Event::Finish),
        None
    );
    assert_eq!(sample_flow::State::Start.name(), "Start");
    assert_eq!(sample_flow::Event::Begin.name(), "Begin");

    assert_eq!(validate_machine(&binding_flow::SPEC), Ok(()));
    assert_eq!(validate_machine(&query_flow::SPEC), Ok(()));
}

#[test]
fn kernel_negative_machine_samples_are_rejected() {
    const MISSING_STATES: &[&str] = &["A", "B"];
    const MISSING_EVENTS: &[&str] = &["E1", "E2"];
    const MISSING_TRANSITIONS: &[Transition] = &[Transition {
        from: "A",
        event: "E1",
        target: "B",
    }];
    let missing = MachineSpec {
        name: "missing_cell_sample",
        initial: "A",
        states: MISSING_STATES,
        terminal: &[],
        events: MISSING_EVENTS,
        transitions: MISSING_TRANSITIONS,
        open: &["B"],
    };
    assert_eq!(
        validate_machine(&missing),
        Err(KernelError::MissingCell {
            state: "A".to_string(),
            event: "E2".to_string(),
        })
    );
    assert!(!validate_machine_const(&missing));

    const UNREACHABLE_STATES: &[&str] = &["A", "B"];
    const UNREACHABLE_EVENTS: &[&str] = &["E1"];
    let unreachable = MachineSpec {
        name: "unreachable_sample",
        initial: "A",
        states: UNREACHABLE_STATES,
        terminal: &[],
        events: UNREACHABLE_EVENTS,
        transitions: &[],
        open: &["A", "B"],
    };
    assert_eq!(
        validate_machine(&unreachable),
        Err(KernelError::UnreachableState {
            state: "B".to_string(),
        })
    );
    assert!(!validate_machine_const(&unreachable));

    const DUP_STATES: &[&str] = &["A", "B"];
    const DUP_EVENTS: &[&str] = &["E1"];
    const DUP_TRANSITIONS: &[Transition] = &[
        Transition {
            from: "A",
            event: "E1",
            target: "B",
        },
        Transition {
            from: "A",
            event: "E1",
            target: "B",
        },
    ];
    let duplicate = MachineSpec {
        name: "duplicate_target_sample",
        initial: "A",
        states: DUP_STATES,
        terminal: &[],
        events: DUP_EVENTS,
        transitions: DUP_TRANSITIONS,
        open: &["A", "B"],
    };
    assert_eq!(
        validate_machine(&duplicate),
        Err(KernelError::DuplicateTarget {
            state: "A".to_string(),
            event: "E1".to_string(),
        })
    );
    assert!(!validate_machine_const(&duplicate));

    let unknown_initial = MachineSpec {
        name: "unknown_initial_sample",
        initial: "Missing",
        states: DUP_STATES,
        terminal: &[],
        events: DUP_EVENTS,
        transitions: &[],
        open: &["A", "B"],
    };
    assert!(matches!(
        validate_machine(&unknown_initial),
        Err(KernelError::TypeMismatch { .. })
    ));
    assert!(!validate_machine_const(&unknown_initial));

    const TERM_STATES: &[&str] = &["A", "Done"];
    let terminal_outgoing = MachineSpec {
        name: "terminal_outgoing_sample",
        initial: "A",
        states: TERM_STATES,
        terminal: &["Done"],
        events: DUP_EVENTS,
        transitions: &[Transition {
            from: "Done",
            event: "E1",
            target: "Done",
        }],
        open: &["A"],
    };
    assert!(matches!(
        validate_machine(&terminal_outgoing),
        Err(KernelError::TypeMismatch { .. })
    ));
    assert!(!validate_machine_const(&terminal_outgoing));

    let unknown_event = MachineSpec {
        name: "unknown_event_sample",
        initial: "A",
        states: DUP_STATES,
        terminal: &[],
        events: DUP_EVENTS,
        transitions: &[Transition {
            from: "A",
            event: "Nope",
            target: "B",
        }],
        open: &["A", "B"],
    };
    assert!(matches!(
        validate_machine(&unknown_event),
        Err(KernelError::TypeMismatch { .. })
    ));
    assert!(!validate_machine_const(&unknown_event));
}

#[test]
fn kernel_data_declaration_and_negative_samples() {
    assert_eq!(validate_data(&SampleBoundary::DATA_SPEC), Ok(()));
    assert_eq!(SampleBoundary::DATA_SPEC.name, "SampleBoundary");
    assert_eq!(SampleBoundary::DATA_SPEC.fields.len(), 4);
    assert_eq!(validate_data(&SampleChoice::DATA_SPEC), Ok(()));
    assert_eq!(validate_data(&SampleNewtype::DATA_SPEC), Ok(()));

    let private_field = DataSpec {
        name: "PrivateFieldSample",
        fields: &[DataFieldSpec {
            name: "secret",
            visibility: FieldVisibility::Private,
            type_name: "String",
            type_kind: FieldTypeKind::Supported,
        }],
    };
    assert_eq!(validate_data(&private_field), Ok(()));

    // Hand-written boundary shapes migrated into `data!` expose a valid spec,
    // including private fields narrowed by their constructors.
    assert_eq!(validate_data(&WalletAddress::DATA_SPEC), Ok(()));
    assert_eq!(WalletAddress::DATA_SPEC.fields.len(), 2);
    assert!(
        WalletAddress::DATA_SPEC
            .fields
            .iter()
            .all(|field| field.visibility == FieldVisibility::Private)
    );
    assert_eq!(validate_data(&AddressError::DATA_SPEC), Ok(()));
    assert_eq!(validate_data(&AddressCandidate::DATA_SPEC), Ok(()));
    assert_eq!(
        AddressCandidate::DATA_SPEC.fields[0].visibility,
        FieldVisibility::Private
    );
    assert_eq!(validate_data(&ProcessResult::<u64>::DATA_SPEC), Ok(()));
    assert_eq!(ProcessResult::<u64>::DATA_SPEC.fields.len(), 4);

    let type_bad = DataSpec {
        name: "FloatFieldSample",
        fields: &[DataFieldSpec {
            name: "amount",
            visibility: FieldVisibility::Public,
            type_name: "f64",
            type_kind: FieldTypeKind::Unsupported,
        }],
    };
    assert_eq!(
        validate_data(&type_bad),
        Err(KernelError::TypeMismatch {
            subject: "FloatFieldSample".to_string(),
            detail: "field amount has unsupported boundary type f64".to_string(),
        })
    );
}

// ---------------------------------------------------------------------------
// Address and value samples
// ---------------------------------------------------------------------------

#[test]
fn wallet_address_positive_and_negative_samples() {
    let parsed = WalletAddress::parse(WALLET_A).unwrap();
    assert_eq!(parsed.as_str(), WALLET_A);
    assert_eq!(parsed.bytes().len(), 32);
    assert_eq!(WalletAddress::from_bytes(parsed.bytes()), parsed);
    let roundtrip: WalletAddress =
        serde_json::from_str(&serde_json::to_string(&parsed).unwrap()).unwrap();
    assert_eq!(roundtrip, parsed);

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
        assert_eq!(
            error.to_string(),
            "invalid public address: provide a Solana Base58 public address (32 bytes), never a secret key"
        );
        if !bad.is_empty() {
            assert!(!error.to_string().contains(bad));
        }
    }
    assert!(
        validate_address_candidate(&AddressCandidate::from_input(
            simulated_secret_array.to_string(),
        ))
        .is_err()
    );
    assert_eq!(
        format!(
            "{:?}",
            AddressCandidate::from_input(simulated_secret_array.to_string())
        ),
        "AddressCandidate(<redacted>)"
    );
}

#[test]
fn exact_decimal_and_resolution_types() {
    for good in ["0", "-0.0446", "0.000000001", "123.450", "-0", "2.25"] {
        let parsed = ExactDecimal::parse(good).unwrap();
        assert_eq!(parsed.as_str(), good);
    }
    for bad in ["", "+1", "1e-9", ".5", "1.", "1.2.3", "-", " 1"] {
        assert!(ExactDecimal::parse(bad).is_err(), "{bad} should fail");
    }
    assert!(exact_decimal_is_negative(
        &ExactDecimal::parse("-0.0446").unwrap()
    ));
    assert!(!exact_decimal_is_negative(
        &ExactDecimal::parse("0").unwrap()
    ));
    assert!(exact_decimal_is_zero(&ExactDecimal::parse("0").unwrap()));
    assert_eq!(Revision::INITIAL.next(), Revision(1));
    assert_eq!(
        Network::from_str("mainnet-beta").unwrap(),
        Network::MainnetBeta
    );
    assert_eq!(Network::MainnetBeta.to_string(), "mainnet-beta");
    assert!(Network::from_str("unknown").is_err());
    assert_eq!(PortfolioSection::ALL.len(), 8);
}

// ---------------------------------------------------------------------------
// Positive boundary samples and task declarations
// ---------------------------------------------------------------------------

#[test]
fn positive_data_samples_and_report_roundtrip() {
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
    let binding = Binding::bound(Revision(2), wallet.clone());
    assert_eq!(binding.wallet(), Some(&wallet));
    assert!(binding_is_bound(&binding));
    let unbound = Binding::unbound(Revision(0));
    assert!(binding_is_unbound(&unbound));
    let cleared = Binding::cleared(Revision(3));
    assert!(binding_is_unbound(&cleared));

    let key = sample_key(wallet.clone());
    assert_eq!(key.network, Network::MainnetBeta);
    let obs = sample_observation(wallet.clone(), "borrowing.deposit_quantity", "10");
    let issue = Issue {
        code: IssueCode::PriceUnavailable,
        affected: vec![AffectedItem::Field(FieldId::new("borrowing.deposit_usd"))],
        reason: "price source unavailable".to_string(),
        next_step: "retry later".to_string(),
        retryable: true,
    };
    let section = SectionEvidence {
        section: PortfolioSection::Lending,
        indexed: Some(true),
        applied_slot: Some(Slot(1000)),
        min_slot: Some(Slot(1000)),
        read_at: Timestamp::from_millis(1_700_000_000_000),
        price_updated_at: None,
        equity_updated_at: None,
        stream_held: false,
        outcome: SectionOutcome::Responded,
        issue: None,
    };
    let account = AccountEvidence {
        obligation: AccountId::new("g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT"),
        market: MarketId("GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq".to_string()),
        program_owner: AccountId::new("2gdreoMtSHnPQVPxVzqaa1iKRh4ZZ6JQXJnWFRxh6hWi"),
        wallet_owner: AccountId::new(WALLET_A),
        layout: "obligation-v2".to_string(),
        program_owner_verified: true,
        wallet_owner_verified: true,
        market_verified: true,
        layout_supported: true,
        slot: Some(Slot(1000)),
        observed_at: Timestamp::from_millis(1_700_000_000_000),
        source: obs.source.clone(),
    };
    let conflict = ConflictingObservation {
        key: key.clone(),
        field: obs.field.clone(),
        first: obs.clone(),
        second: sample_observation(wallet.clone(), "borrowing.deposit_quantity", "11"),
        reason: "two sources disagree".to_string(),
    };
    let dataset = Dataset {
        target: target.clone(),
        observations: vec![obs.clone()],
        conflicts: vec![conflict.clone()],
        sections: vec![section.clone()],
        accounts: vec![account.clone()],
        issues: vec![issue.clone()],
        slot_range: Some(SlotRange::new(Some(Slot(1000)), Some(Slot(1000)))),
        observed_at: Timestamp::from_millis(1_700_000_000_000),
    };
    let coverage = Coverage {
        sections: vec![section],
        accounts: vec![account],
        conflicts: vec![conflict],
        slot_range: dataset.slot_range,
    };
    let record = PositionRecord {
        key: key.clone(),
        group: PageGroup::Borrowing,
        observations: vec![obs],
        issues: vec![issue.clone()],
    };
    let group = PositionGroup {
        group: PageGroup::Borrowing,
        label: "SOL".to_string(),
        position_count: Some(1),
        records: vec![record.clone()],
    };
    let report = Report {
        schema_version: FormatVersion::new(JSON_SCHEMA_VERSION),
        command: CommandKind::Query,
        binding,
        scope: Some(scope.clone()),
        target: Some(target),
        observed_at: Timestamp::from_millis(1_700_000_000_000),
        slot_range: dataset.slot_range,
        scope_version: PageVersion::new(PAGE_VERSION),
        status: Completeness::Partial,
        coverage,
        groups: vec![group],
        positions: vec![record],
        issues: vec![issue],
    };
    let encoded = serde_json::to_string(&report).unwrap();
    let decoded: Report = serde_json::from_str(&encoded).unwrap();
    assert_eq!(decoded, report);
    let json: serde_json::Value = serde_json::from_str(&encoded).unwrap();
    assert_eq!(json["schema_version"], JSON_SCHEMA_VERSION);
    assert_eq!(json["status"], "partial");
    assert_eq!(json["scope"]["network"], "mainnet_beta");
    assert_eq!(json["scope"]["config_id"], "config-default");

    // Binding reports have no target and still carry the scope identity.
    let binding_report = Report {
        schema_version: FormatVersion::new(JSON_SCHEMA_VERSION),
        command: CommandKind::Bind,
        binding: Binding::bound(Revision(3), wallet.clone()),
        scope: Some(scope.clone()),
        target: None,
        observed_at: Timestamp::from_millis(1_700_000_000_000),
        slot_range: None,
        scope_version: PageVersion::new(PAGE_VERSION),
        status: Completeness::Complete,
        coverage: Coverage {
            sections: Vec::new(),
            accounts: Vec::new(),
            conflicts: Vec::new(),
            slot_range: None,
        },
        groups: Vec::new(),
        positions: Vec::new(),
        issues: Vec::new(),
    };
    let binding_json: serde_json::Value =
        serde_json::from_str(&serde_json::to_string(&binding_report).unwrap()).unwrap();
    assert!(binding_json["target"].is_null());
    assert_eq!(binding_json["scope"]["network"], "mainnet_beta");
    assert_eq!(binding_json["scope"]["config_id"], "config-default");
    assert_eq!(binding_json["binding"]["state"]["Bound"], WALLET_A);
    let decoded_binding: Report =
        serde_json::from_str(&serde_json::to_string(&binding_report).unwrap()).unwrap();
    assert_eq!(decoded_binding, binding_report);
    assert!(json["coverage"].is_object());
    assert!(json["positions"].is_array());
    assert!(json["groups"].is_array());
    assert!(json["issues"].is_array());

    assert_eq!(
        process_result_class(&ProcessResult::Completed(7u64)),
        ProcessResultClass::Completed
    );
    let refusal: ProcessResult<u64> = ProcessResult::Refused(SafeError::new(
        SafeErrorCode::InvalidInput,
        "invalid public address",
    ));
    assert_eq!(process_result_class(&refusal), ProcessResultClass::Refused);
    assert!(process_result_error(&refusal).is_some());
    assert_eq!(
        SafeError::new(SafeErrorCode::Unbound, "bind a public address first").to_string(),
        "bind a public address first"
    );
}

#[test]
fn abstract_task_declarations_and_conditional_write_contract() {
    let wallet = WalletAddress::parse(WALLET_A).unwrap();
    let scope = Scope::new("config-default", Network::Devnet);
    let proposal = ConditionalWriteProposal {
        scope: scope.clone(),
        expected_revision: Revision(1),
        change: BindingChange::Set(wallet.clone()),
    };
    assert_eq!(proposal.expected_revision, Revision(1));
    let conflict = WriteConflict {
        expected: Revision(1),
        actual: Revision(2),
    };
    let outcomes = [
        StoreWriteResult::Applied(Revision(2)),
        StoreWriteResult::Conflict(conflict),
        StoreWriteResult::NotSubmitted(SafeError::new(
            SafeErrorCode::WriteNotSubmitted,
            "write not submitted",
        )),
        StoreWriteResult::Uncertain(SafeError::new(
            SafeErrorCode::WriteUncertain,
            "write result uncertain after reread",
        )),
    ];
    assert_eq!(outcomes.len(), 4);

    let confirm = RebindConfirmation {
        scope: scope.clone(),
        current: wallet.clone(),
        proposed: WalletAddress::parse("8qbVKHS3o5A7Lgxowd2qQ4ZCiCaueRW8wxnaxH4DXMH").unwrap(),
    };
    assert_ne!(confirm.current, confirm.proposed);
    assert_eq!(
        ConfirmationOutcome::Cancelled,
        ConfirmationOutcome::Cancelled
    );

    let descriptor = ValidateAddressTask::descriptor();
    assert_eq!(descriptor.kind, TaskKind::ValidateAddress);
    assert_eq!(descriptor.authority, WriteAuthority::ReadOnly);
    assert!(descriptor.input_type.contains("AddressCandidate"));
    assert!(descriptor.output_type.contains("ProcessResult"));

    assert_eq!(ReadBindingTask::KIND, TaskKind::ReadBinding);
    assert_eq!(ConfirmRebindTask::KIND, TaskKind::ConfirmRebind);
    assert_eq!(StoreBindingTask::KIND, TaskKind::StoreBinding);
    assert_eq!(
        StoreBindingTask::AUTHORITY,
        WriteAuthority::HostExclusiveSharedWrite
    );
    assert_eq!(
        ValidateAddressTask::AUTHORITY,
        WriteAuthority::ReadOnly,
        "validation must not write"
    );
    assert_eq!(ReadBindingTask::AUTHORITY, WriteAuthority::ReadOnly);
    assert_eq!(ConfirmRebindTask::AUTHORITY, WriteAuthority::ReadOnly);
    assert_eq!(CreateQueryTargetTask::KIND, TaskKind::CreateQueryTarget);
    assert_eq!(CollectPortfolioTask::KIND, TaskKind::CollectPortfolio);
    assert_eq!(CollectKlendTask::KIND, TaskKind::CollectKlend);
    assert_eq!(CollectMetricsTask::KIND, TaskKind::CollectMetrics);
    assert_eq!(ReconcilePositionsTask::KIND, TaskKind::ReconcilePositions);
    assert_eq!(SealReportTask::KIND, TaskKind::SealReport);
    assert_eq!(ProjectOutputTask::KIND, TaskKind::ProjectOutput);

    // Only the store task owns shared write authority.
    let authorities = [
        ValidateAddressTask::AUTHORITY,
        ReadBindingTask::AUTHORITY,
        ConfirmRebindTask::AUTHORITY,
        StoreBindingTask::AUTHORITY,
        CreateQueryTargetTask::AUTHORITY,
        CollectPortfolioTask::AUTHORITY,
        CollectKlendTask::AUTHORITY,
        CollectMetricsTask::AUTHORITY,
        ReconcilePositionsTask::AUTHORITY,
        SealReportTask::AUTHORITY,
        ProjectOutputTask::AUTHORITY,
    ];
    assert_eq!(
        authorities
            .iter()
            .filter(|a| **a == WriteAuthority::HostExclusiveSharedWrite)
            .count(),
        1
    );
    let _sig: TaskSignature<ConditionalWriteProposal, StoreWriteResult> = TaskSignature::default();

    let target = QueryTarget {
        request_id: RequestId("req-2".to_string()),
        scope,
        wallet: wallet.clone(),
        binding_revision: Revision(2),
        read_started_at: Timestamp::from_millis(1_700_000_000_000),
        page_version: PageVersion::new(PAGE_VERSION),
    };
    let target_request = QueryTargetRequest {
        request_id: RequestId("req-2".to_string()),
        scope: target.scope.clone(),
        binding: Binding::bound(Revision(2), wallet.clone()),
        page_version: PageVersion::new(PAGE_VERSION),
        read_started_at: target.read_started_at,
    };
    assert_eq!(target_request.binding.revision, Revision(2));
    let portfolio_request = PortfolioReadRequest {
        target: target.clone(),
        sections: PortfolioSection::ALL.to_vec(),
    };
    let klend_request = KlendReadRequest {
        target: target.clone(),
        program_id: AccountId::new("2gdreoMtSHnPQVPxVzqaa1iKRh4ZZ6JQXJnWFRxh6hWi"),
    };
    let field_request = kamino_agent_data::contracts::FieldRequest {
        target: target.clone(),
        key: sample_key(wallet.clone()),
        fields: vec![FieldId::new("borrowing.deposit_usd")],
        pricing: PricingBasis {
            currency: Currency::Usd,
            period: ObservationPeriod::Unknown,
        },
    };
    let metrics_request = MetricsReadRequest {
        target: target.clone(),
        requests: vec![field_request],
    };
    assert_eq!(portfolio_request.sections.len(), 8);
    assert_eq!(
        klend_request.program_id.as_str(),
        "2gdreoMtSHnPQVPxVzqaa1iKRh4ZZ6JQXJnWFRxh6hWi"
    );
    assert_eq!(
        metrics_request.requests[0].pricing.period,
        ObservationPeriod::Unknown
    );

    let obs = sample_observation(wallet.clone(), "multiply.pnl", "-0.0446");
    let issue = Issue {
        code: IssueCode::PnlTruncated,
        affected: vec![AffectedItem::Position(sample_key(wallet.clone()))],
        reason: "truncated history".to_string(),
        next_step: "retry for full history".to_string(),
        retryable: true,
    };
    let answers = [
        FieldAnswer::Known(Box::new(obs.clone())),
        FieldAnswer::Partial(vec![obs.clone()], issue.clone()),
        FieldAnswer::Unavailable(issue.clone()),
        FieldAnswer::Undetermined(issue.clone()),
    ];
    assert_eq!(answers.len(), 4);

    let evidence = ExternalEvidence {
        target: target.clone(),
        source: obs.source.clone(),
        outcome: EvidenceOutcome::Partial(
            kamino_agent_data::contracts::StopReason::PaginationInterrupted,
        ),
        observations: vec![obs.clone()],
        sections: vec![],
        accounts: vec![],
        issues: vec![issue.clone()],
        unexamined: vec![UnexaminedScope {
            description: "page 2 of lending section".to_string(),
            section: Some(PortfolioSection::Lending),
        }],
        observed_at: target.read_started_at,
        slot_range: Some(SlotRange::new(Some(Slot(1000)), Some(Slot(1001)))),
    };
    assert!(matches!(evidence.outcome, EvidenceOutcome::Partial(_)));
    assert_eq!(evidence.unexamined.len(), 1);
    assert_eq!(EvidenceOutcome::TimedOut, EvidenceOutcome::TimedOut);
    assert_eq!(EvidenceOutcome::Unsupported, EvidenceOutcome::Unsupported);
    assert_eq!(
        EvidenceOutcome::DuplicateCursor,
        EvidenceOutcome::DuplicateCursor
    );
    assert_eq!(EvidenceOutcome::LimitReached, EvidenceOutcome::LimitReached);
    assert_eq!(EvidenceOutcome::Rejected, EvidenceOutcome::Rejected);
    assert_eq!(EvidenceOutcome::Failed, EvidenceOutcome::Failed);
    assert_eq!(EvidenceOutcome::Complete, EvidenceOutcome::Complete);

    let reconciled = ReconciledPositions {
        records: vec![],
        groups: vec![],
        conflicts: vec![],
        issues: vec![issue.clone()],
    };
    let seal_request = SealRequest {
        binding: Binding::bound(Revision(2), wallet.clone()),
        dataset: Dataset {
            target: target.clone(),
            observations: vec![obs.clone()],
            conflicts: vec![],
            sections: vec![],
            accounts: vec![],
            issues: vec![issue.clone()],
            slot_range: None,
            observed_at: target.read_started_at,
        },
    };
    let output_request = OutputRequest {
        report: Report {
            schema_version: FormatVersion::new(JSON_SCHEMA_VERSION),
            command: CommandKind::Query,
            binding: seal_request.binding.clone(),
            scope: Some(target.scope.clone()),
            target: Some(target),
            observed_at: Timestamp::from_millis(1_700_000_000_000),
            slot_range: None,
            scope_version: PageVersion::new(PAGE_VERSION),
            status: Completeness::Partial,
            coverage: Coverage {
                sections: vec![],
                accounts: vec![],
                conflicts: vec![],
                slot_range: None,
            },
            groups: vec![],
            positions: vec![],
            issues: vec![issue],
        },
        mode: OutputMode::Json,
    };
    let rendered = RenderedOutput {
        mode: output_request.mode,
        content: "{}".to_string(),
    };
    assert_eq!(rendered.mode, OutputMode::Json);
    assert!(reconciled.records.is_empty());
    assert!(matches!(OutputMode::Text, OutputMode::Text));
}

// ---------------------------------------------------------------------------
// Contract files under contracts/positions/
// ---------------------------------------------------------------------------

#[test]
fn contract_versions_match_files() {
    let loaded = load_versions().unwrap();
    assert_eq!(loaded.contract_version, CONTRACT_VERSION);
    assert_eq!(loaded.page_version, PAGE_VERSION);
    assert_eq!(loaded.config_version, CONFIG_VERSION);
    assert_eq!(loaded.json_schema_version, JSON_SCHEMA_VERSION);
    assert_eq!(loaded.reference_date, REFERENCE_DATE);
    assert_eq!(versions().contract_version, CONTRACT_VERSION);
    assert!(
        loaded
            .compatibility
            .config_unknown_version
            .contains("must not")
    );
    assert!(loaded.compatibility.json_breaking_change.contains("major"));
}

#[test]
fn page_field_catalog_has_applicability_units_sources_and_explicit_pending() {
    let catalog: FieldCatalog = load_field_catalog().unwrap();
    assert_eq!(catalog.page_version, PAGE_VERSION);
    assert_eq!(catalog.contract_version, CONTRACT_VERSION);
    assert_eq!(catalog.reference_date, REFERENCE_DATE);
    assert_eq!(field_catalog().fields.len(), catalog.fields.len());
    assert!(
        catalog.fields.len() >= 40,
        "page field list must be populated"
    );

    let mut ids = BTreeSet::new();
    for field in &catalog.fields {
        assert!(
            ids.insert(field.id.clone()),
            "duplicate field id {}",
            field.id
        );
        assert_eq!(field.page_version, PAGE_VERSION);
        assert!(!field.id.trim().is_empty());
        assert!(!field.group.trim().is_empty(), "{} missing group", field.id);
        assert!(
            !field.display_name.trim().is_empty(),
            "{} missing display name",
            field.id
        );
        assert!(
            !field.applies_when.trim().is_empty(),
            "{} missing applicability condition",
            field.id
        );
        assert!(
            !field.definition.trim().is_empty(),
            "{} missing definition",
            field.id
        );
        assert!(!field.unit.trim().is_empty(), "{} missing unit", field.id);
        assert!(
            !field.source.kind.trim().is_empty()
                && !field.source.endpoint.trim().is_empty()
                && !field.source.locator.trim().is_empty(),
            "{} missing source mapping",
            field.id
        );
        assert!(
            !field.source_time.trim().is_empty(),
            "{} missing source time",
            field.id
        );
        assert!(
            !field.display_precision.trim().is_empty(),
            "{} missing display precision",
            field.id
        );
        assert!(
            !field.missing_semantics.trim().is_empty(),
            "{} missing missing-value semantics",
            field.id
        );
        assert!(
            !field.fixed_samples.is_empty(),
            "{} missing fixed sample reference",
            field.id
        );
        assert!(
            !field.verification.source.trim().is_empty(),
            "{} missing verification source",
            field.id
        );
        assert!(
            matches!(field.verification.status.as_str(), "verified" | "pending"),
            "{} has unknown verification status {}",
            field.id,
            field.verification.status
        );
        if field.verification.status == "pending" {
            let pending = catalog.pending_for(&field.id).unwrap_or_else(|| {
                panic!(
                    "pending field {} lacks pending_verification entry",
                    field.id
                )
            });
            assert!(!pending.reason.trim().is_empty());
            assert!(!pending.impact.trim().is_empty());
        }
    }

    for required in [
        "common.wallet",
        "common.network",
        "common.observed_at",
        "common.slot_range",
        "common.completeness",
        "earn.asset",
        "earn.position_count",
        "earn.balance_token",
        "earn.balance_usd",
        "earn.total_earned",
        "earn.apy",
        "multiply.position",
        "multiply.net_value",
        "multiply.pnl",
        "multiply.ltv",
        "multiply.net_apy",
        "borrowing.market",
        "borrowing.account",
        "borrowing.deposit_quantity",
        "borrowing.deposit_usd",
        "borrowing.borrow_quantity",
        "borrowing.borrow_usd",
        "borrowing.net_value",
        "borrowing.ltv",
        "borrowing.applicable_yield",
        "liquidity.strategy",
        "liquidity.share_mint",
        "liquidity.share_quantity",
        "liquidity.token_a",
        "liquidity.token_b",
        "liquidity.net_value",
        "liquidity.strategy_pnl",
        "liquidity.yield_rate",
        "withdraw_ticket.ticket_id",
        "withdraw_ticket.remaining_shares",
        "withdraw_ticket.underlying_quantity",
        "withdraw_ticket.invalid_flag",
    ] {
        assert!(
            catalog.get(required).is_some(),
            "missing field row {required}"
        );
    }

    assert!(
        !catalog.pending_verification.is_empty(),
        "unverified UI fields must be explicitly listed, not an empty list"
    );
    let pending_ids: BTreeSet<&str> = catalog
        .pending_verification
        .iter()
        .map(|p| p.field_id.as_str())
        .collect();
    for expected_pending in [
        "borrowing.full_header",
        "liquidity.full_header",
        "metrics.yield_period",
        "metrics.pnl_basis",
        "grouping.special_products",
        "frontend.logged_in_parity",
        "borrowing.extra_columns",
        "liquidity.extra_columns",
        "earn.apy",
        "earn.total_earned",
        "multiply.pnl",
        "liquidity.strategy_pnl",
    ] {
        assert!(
            pending_ids.contains(expected_pending),
            "pending verification list must name {expected_pending}"
        );
    }
    for pending in &catalog.pending_verification {
        assert!(!pending.field_id.trim().is_empty());
        assert!(!pending.area.trim().is_empty());
        assert!(!pending.reason.trim().is_empty());
        assert!(!pending.impact.trim().is_empty());
    }

    // Every catalog field yields a requirement with applicability, unit source
    // and verification status.
    let mut ok_pending = 0usize;
    let mut ok_verified = 0usize;
    for field in &catalog.fields {
        let requirement = field_requirement_from_contract(field);
        assert!(!requirement.applies_when.trim().is_empty());
        assert!(!requirement.unit.trim().is_empty());
        assert!(!requirement.source_time.trim().is_empty());
        match requirement.verification {
            FieldRequirementStatus::Verified => ok_verified += 1,
            FieldRequirementStatus::PendingVerification => ok_pending += 1,
        }
    }
    assert!(ok_verified > 0);
    assert!(ok_pending > 0);
}

#[test]
fn source_map_and_value_semantics_cover_sections_and_units() {
    let map = load_source_map().unwrap();
    assert_eq!(map.page_version, PAGE_VERSION);
    assert_eq!(source_map().sections.len(), PortfolioSection::ALL.len());
    let section_names: BTreeSet<&str> = map
        .sections
        .iter()
        .map(|section| section.portfolio_section.as_str())
        .collect();
    for section in PortfolioSection::ALL {
        assert!(
            section_names.contains(section.as_str()),
            "source map missing section {}",
            section.as_str()
        );
    }
    for section in &map.sections {
        assert!(!section.page_group.trim().is_empty());
        assert!(!section.primary_source.trim().is_empty());
        assert!(!section.display_rule.trim().is_empty());
        assert!(!section.dedup_rule.trim().is_empty());
        assert!(!section.verification_status.trim().is_empty());
    }
    assert!(map.supplemental.len() >= 5);
    for supplemental in &map.supplemental {
        assert!(!supplemental.endpoint.trim().is_empty());
        assert!(!supplemental.granularity.trim().is_empty());
        assert!(!supplemental.returns.is_empty());
        assert!(!supplemental.quality_rules.is_empty());
    }
    assert!(map.read_budget.formula.contains("1 + O + 2V + 2L"));
    assert!(!map.pending_sources.is_empty());

    let semantics = load_value_semantics().unwrap();
    assert_eq!(semantics.page_version, PAGE_VERSION);
    assert_eq!(
        value_semantics().missing_rules.len(),
        semantics.missing_rules.len()
    );
    assert!(semantics.value_kinds.len() >= 6);
    for kind in &semantics.value_kinds {
        assert!(!kind.kind.trim().is_empty());
        assert!(!kind.rule.trim().is_empty());
    }
    for expected_unit in [
        "TokenAmount",
        "Usd",
        "Ratio",
        "Percent",
        "Count",
        "Boolean",
        "Text",
        "Identifier",
        "Slot",
        "Timestamp",
        "UnixMilliseconds",
    ] {
        assert!(
            semantics
                .unit_definitions
                .iter()
                .any(|unit| unit.unit.starts_with(expected_unit)),
            "unit definition missing {expected_unit}"
        );
    }
    for rule in &semantics.missing_rules {
        assert!(rule.not_zero, "missing rule {} must not be zero", rule.code);
        assert!(!rule.storage.trim().is_empty());
    }
    assert_eq!(semantics.rate_display.example_input, "-0.0446");
    assert_eq!(semantics.rate_display.example_output, "-4.46%");
    assert!(semantics.rate_display.never_derive_earned_amount_from_apy);
    assert!(
        semantics
            .precision_rules
            .iter()
            .any(|rule| rule.contains("0.000000001"))
    );
}

// ---------------------------------------------------------------------------
// Fixtures under fixtures/positions/
// ---------------------------------------------------------------------------

fn fixture(name: &str) -> serde_json::Value {
    let path = format!(
        "{}/../../fixtures/positions/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {path}: {e}"));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("parse {path}: {e}"))
}

fn render_atoms(atoms: u128, decimals: u32) -> String {
    let scale = 10u128.pow(decimals);
    let integer = atoms / scale;
    let fraction = atoms % scale;
    if fraction == 0 {
        integer.to_string()
    } else {
        let padded = format!("{fraction:0width$}", width = decimals as usize);
        let trimmed = padded.trim_end_matches('0');
        format!("{integer}.{trimmed}")
    }
}

#[test]
fn synthetic_wallet_fixture_matches_r4_expected_set() {
    let value = fixture("synthetic-wallet-a.json");
    assert_eq!(value["network"], "mainnet-beta");
    let wallet = value["wallet"].as_str().unwrap();
    assert!(WalletAddress::parse(wallet).is_ok());
    let pages = value["pages"].as_array().unwrap();
    assert_eq!(pages.len(), 2, "A3 must be on page 2");

    let mut unique_accounts = BTreeSet::new();
    let mut labels = BTreeSet::new();
    let mut saw_duplicate = false;
    let mut saw_other_wallet = false;
    let mut saw_empty = false;
    let mut saw_halted = false;
    for page in pages {
        for record in page["records"].as_array().unwrap() {
            if let Some(record_wallet) = record.get("wallet").and_then(|v| v.as_str())
                && record_wallet != wallet
            {
                saw_other_wallet = true;
                continue;
            }
            if record.get("duplicate_of").is_some() {
                saw_duplicate = true;
                continue;
            }
            if record["lines"].as_array().unwrap().is_empty() {
                saw_empty = true;
                continue;
            }
            let obligation = record["obligation"].as_str().unwrap();
            unique_accounts.insert(obligation.to_string());
            labels.insert(record["record_id"].as_str().unwrap().to_string());
            if record["market_new_deposits_halted"].as_bool() == Some(true) {
                saw_halted = true;
            }
        }
    }
    let expected: BTreeSet<String> = value["expected_unique_accounts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect();
    assert_eq!(unique_accounts, expected);
    assert_eq!(unique_accounts.len(), 3, "exactly A1, A2, A3");
    assert_eq!(labels.len(), 3);
    assert!(saw_duplicate, "duplicate A1 sample must be present");
    assert!(
        saw_other_wallet,
        "other wallet account sample must be present"
    );
    assert!(saw_empty, "empty account sample must be present");
    assert!(saw_halted, "halted market A3 sample must be present");
    assert_eq!(
        value["expected_labeled_accounts"].as_array().unwrap().len(),
        3
    );
}

#[test]
fn public_deidentified_sample_covers_sections_and_tickets() {
    let value = fixture("public-deidentified-sample.json");
    let sections = value["sections"].as_array().unwrap();
    assert_eq!(sections.len(), 8);
    assert_eq!(
        value["expected_section_count"].as_u64().unwrap(),
        sections.len() as u64
    );
    let names: BTreeSet<&str> = sections
        .iter()
        .map(|s| s["section"].as_str().unwrap())
        .collect();
    for expected in [
        "lending",
        "multiply",
        "leverage",
        "earn",
        "privateCredit",
        "liquidity",
        "staking",
        "withdrawTickets",
    ] {
        assert!(
            names.contains(expected),
            "sample missing section {expected}"
        );
    }
    let tickets = sections
        .iter()
        .find(|s| s["section"] == "withdrawTickets")
        .unwrap();
    assert_eq!(tickets["stream_held"], true);
    let ticket = &tickets["records"][0];
    assert_eq!(ticket["remaining_certificate"], "0");
    assert!(ticket.get("invalid").is_some());
    assert!(
        value["wallet_note"]
            .as_str()
            .unwrap()
            .contains("not a real")
    );
    assert!(value.get("private_key").is_none());
    let pending_headers = value["expected_pending_headers"].as_array().unwrap();
    assert!(!pending_headers.is_empty());
}

#[test]
fn hand_calculated_vectors_match_expected_exact_decimals() {
    let value = fixture("hand-calculated-vectors.json");
    let scale = value["fixed_point"]["scale_sf"]
        .as_str()
        .unwrap()
        .parse::<u128>()
        .unwrap();
    assert_eq!(scale, 1u128 << 60);
    let vectors = value["vectors"].as_array().unwrap();
    let mut ids = BTreeSet::new();
    for vector in vectors {
        ids.insert(vector["id"].as_str().unwrap().to_string());
    }
    for required in ["1", "2", "2.25", "0.000000001"] {
        assert!(ids.contains(required), "missing hand vector {required}");
    }

    let by_id = |id: &str| {
        vectors
            .iter()
            .find(|v| v["id"] == id)
            .unwrap_or_else(|| panic!("vector {id}"))
    };

    // Vector 1: reserve share conversion with three fee buckets.
    let v1 = by_id("1");
    let inp = &v1["inputs"];
    let available = inp["available_atoms"].as_u64().unwrap() as u128;
    let borrowed = inp["borrowed_atoms"].as_u64().unwrap() as u128;
    let fees = inp["protocol_fee_atoms"].as_u64().unwrap() as u128
        + inp["cumulative_referral_fee_atoms"].as_u64().unwrap() as u128
        + inp["pending_referral_fee_atoms"].as_u64().unwrap() as u128;
    let supply = inp["supply_atoms"].as_u64().unwrap() as u128;
    let certificate = inp["certificate_atoms"].as_u64().unwrap() as u128;
    let decimals = inp["token_decimals"].as_u64().unwrap() as u32;
    let liquidity_sf = available * scale + borrowed * scale - fees * scale;
    let tokens_sf = (certificate * liquidity_sf / supply) / scale;
    assert_eq!(
        render_atoms(tokens_sf, decimals),
        v1["expected"].as_str().unwrap()
    );

    // Vectors 2 and 2.25: borrow accrual with factor 1 -> 1 and 1 -> 1.125.
    for id in ["2", "2.25"] {
        let v = by_id(id);
        let inp = &v["inputs"];
        let stored = inp["stored_borrow_atoms"].as_u64().unwrap() as u128;
        let old_factor = inp["old_cumulative_factor_sf"]
            .as_str()
            .unwrap()
            .parse::<u128>()
            .unwrap();
        let new_factor = inp["current_cumulative_factor_sf"]
            .as_str()
            .unwrap()
            .parse::<u128>()
            .unwrap();
        let decimals = inp["token_decimals"].as_u64().unwrap() as u32;
        let accrued_atoms = stored * new_factor / old_factor;
        assert_eq!(
            render_atoms(accrued_atoms, decimals),
            v["expected"].as_str().unwrap()
        );
    }
    let v225 = by_id("2.25");
    assert_eq!(
        v225["inputs"]["current_cumulative_factor_sf"]
            .as_str()
            .unwrap(),
        (scale + scale / 8).to_string()
    );

    // Vector 3 and lowest unit: tiny non-zero values remain exact.
    for id in ["0.000000001", "lowest_fixed_point_unit"] {
        let v = by_id(id);
        let raw = v["inputs"]["raw_atoms"].as_u64().unwrap() as u128;
        let decimals = v["inputs"]["token_decimals"].as_u64().unwrap() as u32;
        let rendered = render_atoms(raw, decimals);
        assert_eq!(rendered, v["expected"].as_str().unwrap());
        assert_ne!(rendered, "0");
        assert!(ExactDecimal::parse(&rendered).is_ok());
    }

    let negative = by_id("negative_pnl_ratio");
    assert_eq!(negative["inputs"]["ratio"], "-0.0446");
    assert_eq!(negative["expected_display"], "-4.46%");
    assert!(exact_decimal_is_negative(
        &ExactDecimal::parse("-0.0446").unwrap()
    ));

    let identity = by_id("same_name_different_mint");
    assert_ne!(identity["inputs"]["mint_a"], identity["inputs"]["mint_b"]);
    assert_eq!(identity["expected_separate_positions"], 2);

    let semantics = by_id("missing_and_true_zero");
    assert_eq!(semantics["inputs"]["zero"], "0");
    assert_eq!(semantics["expected"]["zero"], "known 0");
    assert!(
        semantics["expected"]["source_null"]
            .as_str()
            .unwrap()
            .contains("Null")
    );
    assert!(
        semantics["expected"]["field_absent"]
            .as_str()
            .unwrap()
            .contains("Missing")
    );
}

#[test]
fn fault_table_covers_required_cases_and_invariants() {
    let value = fixture("fault-table.json");
    let fixtures = value["fixtures"].as_array().unwrap();
    let mut by_id = std::collections::BTreeMap::new();
    for entry in fixtures {
        by_id.insert(entry["id"].as_str().unwrap(), entry);
    }
    for required in [
        "complete_empty",
        "complete_positions",
        "partial_account_decode_failure",
        "pagination_interrupt",
        "full_timeout",
        "source_failed_empty_list",
        "unproven_coverage_empty",
        "stream_held",
        "rate_unavailable",
        "price_unavailable",
        "different_slots",
        "stale_data",
        "truncated_pnl",
        "unknown_product",
        "missing_unique_key",
        "conflicting_same_key",
        "unsupported_network",
        "unbound_query",
    ] {
        assert!(
            by_id.contains_key(required),
            "fault table missing {required}"
        );
    }
    for (id, entry) in &by_id {
        let status = entry["expected_status"].as_str().unwrap();
        assert!(
            matches!(status, "complete" | "partial" | "error"),
            "{id} has invalid status {status}"
        );
        let usable = entry["usable_facts"].as_bool().unwrap();
        if !usable {
            assert_eq!(status, "error", "{id} without usable facts must be error");
        }
        if entry["may_claim_no_positions"].as_bool().unwrap() {
            assert_eq!(status, "complete");
            assert_eq!(entry["proven_empty_scope"], true);
            assert_eq!(id, &"complete_empty");
        }
        assert!(entry["expected_issue_codes"].is_array());
        assert!(entry["scenario"].as_str().unwrap().len() > 5);
    }
    assert_eq!(
        by_id["partial_account_decode_failure"]["expected_status"],
        "partial"
    );
    assert_eq!(by_id["pagination_interrupt"]["expected_status"], "partial");
    assert_eq!(by_id["full_timeout"]["expected_status"], "error");
    assert_eq!(by_id["source_failed_empty_list"]["usable_facts"], false);
    assert_eq!(by_id["unproven_coverage_empty"]["expected_status"], "error");
    assert_eq!(by_id["stream_held"]["expected_status"], "partial");
    assert_eq!(by_id["different_slots"]["expected_status"], "complete");
    assert!(by_id["different_slots"]["retry_hint"] == false);
}

#[test]
fn expected_event_sequences_drive_declared_machines() {
    let value = fixture("expected-event-sequences.json");

    fn state_by_name(name: &str) -> binding_flow::State {
        binding_flow::State::ALL
            .iter()
            .copied()
            .find(|s| s.name() == name)
            .unwrap_or_else(|| panic!("unknown binding state {name}"))
    }
    fn event_by_name(name: &str) -> binding_flow::Event {
        binding_flow::Event::ALL
            .iter()
            .copied()
            .find(|e| e.name() == name)
            .unwrap_or_else(|| panic!("unknown binding event {name}"))
    }

    let binding = &value["binding_flow"];
    assert_eq!(binding["initial"], binding_flow::SPEC.initial);
    let sequences = binding["sequences"].as_array().unwrap();
    assert!(sequences.len() >= 7);
    for sequence in sequences {
        for step in sequence["steps"].as_array().unwrap() {
            let from = state_by_name(step[0].as_str().unwrap());
            let event = event_by_name(step[1].as_str().unwrap());
            let expected = state_by_name(step[2].as_str().unwrap());
            assert_eq!(
                from.step(event),
                Some(expected),
                "binding sequence {} failed at {:?}",
                sequence["id"],
                step
            );
        }
    }

    fn q_state_by_name(name: &str) -> query_flow::State {
        query_flow::State::ALL
            .iter()
            .copied()
            .find(|s| s.name() == name)
            .unwrap_or_else(|| panic!("unknown query state {name}"))
    }
    fn q_event_by_name(name: &str) -> query_flow::Event {
        query_flow::Event::ALL
            .iter()
            .copied()
            .find(|e| e.name() == name)
            .unwrap_or_else(|| panic!("unknown query event {name}"))
    }
    let query = &value["query_flow"];
    assert_eq!(query["initial"], query_flow::SPEC.initial);
    let q_sequences = query["sequences"].as_array().unwrap();
    assert!(q_sequences.len() >= 6);
    for sequence in q_sequences {
        for step in sequence["steps"].as_array().unwrap() {
            let from = q_state_by_name(step[0].as_str().unwrap());
            let event = q_event_by_name(step[1].as_str().unwrap());
            let expected = q_state_by_name(step[2].as_str().unwrap());
            assert_eq!(
                from.step(event),
                Some(expected),
                "query sequence {} failed at {:?}",
                sequence["id"],
                step
            );
        }
    }

    let routes = value["host_routes"].as_array().unwrap();
    assert_eq!(routes.len(), 5);
    assert!(routes.iter().any(|route| {
        route["target"]
            .as_str()
            .unwrap()
            .contains("conditional_store_task")
    }));
}

#[test]
fn kernel_error_display_is_stable() {
    let error = KernelError::MissingCell {
        state: "A".to_string(),
        event: "E".to_string(),
    };
    assert_eq!(error.to_string(), "missing cell for state A and event E");
    assert!(
        KernelError::UnreachableState {
            state: "B".to_string()
        }
        .to_string()
        .contains("B")
    );
    assert!(
        KernelError::DuplicateTarget {
            state: "A".to_string(),
            event: "E".to_string()
        }
        .to_string()
        .contains("duplicate")
    );
    assert!(
        KernelError::TypeMismatch {
            subject: "X".to_string(),
            detail: "bad".to_string()
        }
        .to_string()
        .contains("bad")
    );
}
