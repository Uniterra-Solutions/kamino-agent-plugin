//! Form, rejection and upgrade tests for the form-only kernel.

use uniclaviger_kernel::{
    BoundaryData, DataFieldSpec, DataSpec, FieldTypeKind, FieldVisibility, IGNORE_TARGET,
    KernelError, MachineSpec, REJECT_TARGET, Transition, data, machine, validate_data,
    validate_machine, validate_machine_const,
};

machine! {
    pub toy_flow {
        initial: Start;
        states { Start, Middle }
        terminal { Done }
        events { Forward, Finish }
        open {}
        transitions {
            Start {
                Forward => Middle,
                Finish => Done,
            }
            Middle {
                Forward => Middle,
                Finish => Done,
            }
        }
    }
}

machine! {
    pub legacy_flow {
        initial: Open;
        states { Open }
        terminal { Closed }
        events { Stop }
        open { Open }
        transitions {
            Open {
                Stop => Closed,
            }
        }
    }
}

machine! {
    pub convergent_flow {
        initial: Start;
        states { Start }
        terminal { Done }
        events { First, Second }
        open {}
        transitions {
            Start {
                First => Done,
                Second => Done,
            }
        }
    }
}

machine! {
    pub explicit_flow {
        initial: Start;
        states { Start, Working }
        terminal { Done }
        events { Go, Stop, Pause }
        open {}
        transitions {
            Start { Go => Working }
            Working { Go => Done }
        }
        reject {
            Start { Stop }
            Working { Stop }
        }
        ignore {
            Start { Pause }
            Working { Pause }
        }
    }
}

data! {
    /// A named shape with public and private fields.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct ToyRecord {
        pub id: u64,
        label: String,
        hidden: Option<u64>,
    }
}

impl ToyRecord {
    pub fn new(id: u64, label: String, hidden: Option<u64>) -> Self {
        Self { id, label, hidden }
    }
}

data! {
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct ToyTuple(pub u64, String);
}

data! {
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct ToyPrivateTuple(u64);
}

impl ToyPrivateTuple {
    pub fn new(value: u64) -> Self {
        Self(value)
    }
}

data! {
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct ToyMarker;
}

data! {
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct ToyEmptyTuple();
}

data! {
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum ToyChoice<T>
    where
        T: Clone,
    {
        Empty,
        One(T),
        Pair(u64, String),
        Named { value: T, tag: String },
    }
}

data! {
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct ToyEnvelope<T>
    where
        T: Clone,
    {
        pub payload: T,
        note: String,
    }
}

data! {
    /// Legacy upgrade declaration: named struct with public fields only.
    pub struct LegacyNamed {
        pub id: u64,
        pub label: String,
        pub tags: Vec<String>,
        pub optional_flag: Option<u64>,
    }
}

data! {
    /// Legacy upgrade declaration: enum with unit and tuple variants.
    pub enum LegacyChoice {
        Empty,
        Named(String),
        Pair(u64, String),
    }
}

data! {
    /// Legacy upgrade declaration: public tuple struct.
    pub struct LegacyNewtype(pub String);
}

#[test]
fn form_test_machine_can_be_listed_stepped_and_checked() {
    assert_eq!(validate_machine(&toy_flow::SPEC), Ok(()));
    assert!(validate_machine_const(&toy_flow::SPEC));
    assert_eq!(toy_flow::NAME, "toy_flow");
    assert_eq!(toy_flow::SPEC.name, "toy_flow");
    assert_eq!(toy_flow::SPEC.initial, "Start");
    assert_eq!(toy_flow::SPEC.states, &["Start", "Middle", "Done"]);
    assert_eq!(toy_flow::SPEC.terminal, &["Done"]);
    assert_eq!(toy_flow::SPEC.events, &["Forward", "Finish"]);
    assert_eq!(toy_flow::SPEC.transitions.len(), 4);
    assert_eq!(toy_flow::State::ALL.len(), 3);
    assert_eq!(toy_flow::Event::ALL.len(), 2);
    assert_eq!(
        toy_flow::State::Start.step(toy_flow::Event::Forward),
        Some(toy_flow::State::Middle)
    );
    assert_eq!(
        toy_flow::State::Start.step(toy_flow::Event::Finish),
        Some(toy_flow::State::Done)
    );
    assert_eq!(
        toy_flow::State::Middle.step(toy_flow::Event::Forward),
        Some(toy_flow::State::Middle)
    );
    assert_eq!(toy_flow::State::Done.step(toy_flow::Event::Forward), None);
    assert_eq!(toy_flow::State::Start.name(), "Start");
    assert_eq!(toy_flow::Event::Finish.name(), "Finish");

    // Several events of one state may target the same state.
    assert_eq!(validate_machine(&convergent_flow::SPEC), Ok(()));
    assert!(validate_machine_const(&convergent_flow::SPEC));
    assert_eq!(convergent_flow::SPEC.transitions.len(), 2);
    assert_eq!(
        convergent_flow::State::Start.step(convergent_flow::Event::First),
        Some(convergent_flow::State::Done)
    );
    assert_eq!(
        convergent_flow::State::Start.step(convergent_flow::Event::Second),
        Some(convergent_flow::State::Done)
    );

    // Explicit reject and ignore cells fill the table without self-loops.
    assert_eq!(validate_machine(&explicit_flow::SPEC), Ok(()));
    assert!(validate_machine_const(&explicit_flow::SPEC));
    assert_eq!(
        explicit_flow::SPEC
            .transitions
            .iter()
            .filter(|transition| transition.target == REJECT_TARGET)
            .count(),
        2
    );
    assert_eq!(
        explicit_flow::SPEC
            .transitions
            .iter()
            .filter(|transition| transition.target == IGNORE_TARGET)
            .count(),
        2
    );
    assert_eq!(
        explicit_flow::State::Start.step(explicit_flow::Event::Go),
        Some(explicit_flow::State::Working)
    );
    assert_eq!(
        explicit_flow::State::Start.step(explicit_flow::Event::Stop),
        None
    );
    assert_eq!(
        explicit_flow::State::Start.step(explicit_flow::Event::Pause),
        None
    );
    assert_eq!(
        explicit_flow::State::Working.step(explicit_flow::Event::Go),
        Some(explicit_flow::State::Done)
    );
    assert_eq!(
        explicit_flow::State::Done.step(explicit_flow::Event::Go),
        None
    );
}

#[test]
fn form_test_data_shapes_expose_fields_types_and_visibility() {
    assert_eq!(validate_data(&ToyRecord::DATA_SPEC), Ok(()));
    assert_eq!(ToyRecord::DATA_SPEC.name, "ToyRecord");
    assert_eq!(ToyRecord::DATA_SPEC.fields.len(), 3);
    assert_eq!(ToyRecord::DATA_SPEC.fields[0].name, "id");
    assert_eq!(
        ToyRecord::DATA_SPEC.fields[0].visibility,
        FieldVisibility::Public
    );
    assert_eq!(ToyRecord::DATA_SPEC.fields[0].type_name, "u64");
    assert_eq!(ToyRecord::DATA_SPEC.fields[1].name, "label");
    assert_eq!(
        ToyRecord::DATA_SPEC.fields[1].visibility,
        FieldVisibility::Private
    );
    assert_eq!(ToyRecord::DATA_SPEC.fields[1].type_name, "String");
    assert_eq!(
        ToyRecord::DATA_SPEC.fields[2].visibility,
        FieldVisibility::Private
    );
    assert!(
        ToyRecord::DATA_SPEC
            .fields
            .iter()
            .all(|field| { field.type_kind == FieldTypeKind::Supported })
    );
    let record = ToyRecord::new(7, "label".to_string(), None);
    assert_eq!(record.id, 7);

    assert_eq!(validate_data(&ToyTuple::DATA_SPEC), Ok(()));
    assert_eq!(ToyTuple::DATA_SPEC.fields.len(), 2);
    assert_eq!(ToyTuple::DATA_SPEC.fields[0].name, "0");
    assert_eq!(
        ToyTuple::DATA_SPEC.fields[0].visibility,
        FieldVisibility::Public
    );
    assert_eq!(ToyTuple::DATA_SPEC.fields[0].type_name, "u64");
    assert_eq!(ToyTuple::DATA_SPEC.fields[1].name, "1");
    assert_eq!(
        ToyTuple::DATA_SPEC.fields[1].visibility,
        FieldVisibility::Private
    );
    assert_eq!(ToyTuple::DATA_SPEC.fields[1].type_name, "String");
    let _ = ToyTuple(1, "x".to_string());

    assert_eq!(validate_data(&ToyPrivateTuple::DATA_SPEC), Ok(()));
    assert_eq!(
        ToyPrivateTuple::DATA_SPEC.fields[0].visibility,
        FieldVisibility::Private
    );
    let _ = ToyPrivateTuple::new(1);

    assert_eq!(validate_data(&ToyMarker::DATA_SPEC), Ok(()));
    assert!(ToyMarker::DATA_SPEC.fields.is_empty());
    let _ = ToyMarker;

    assert_eq!(validate_data(&ToyEmptyTuple::DATA_SPEC), Ok(()));
    assert!(ToyEmptyTuple::DATA_SPEC.fields.is_empty());
    let _ = ToyEmptyTuple();

    assert_eq!(validate_data(&ToyChoice::<u64>::DATA_SPEC), Ok(()));
    assert_eq!(ToyChoice::<u64>::DATA_SPEC.fields.len(), 4);
    assert_eq!(ToyChoice::<u64>::DATA_SPEC.fields[0].name, "Empty");
    assert_eq!(ToyChoice::<u64>::DATA_SPEC.fields[3].name, "Named");
    let choice: ToyChoice<u64> = ToyChoice::Named {
        value: 3,
        tag: "tag".to_string(),
    };
    assert_eq!(choice, choice.clone());

    assert_eq!(validate_data(&ToyEnvelope::<u64>::DATA_SPEC), Ok(()));
    assert_eq!(ToyEnvelope::<u64>::DATA_SPEC.fields.len(), 2);
    assert_eq!(
        ToyEnvelope::<u64>::DATA_SPEC.fields[0].visibility,
        FieldVisibility::Public
    );
    assert_eq!(
        ToyEnvelope::<u64>::DATA_SPEC.fields[1].visibility,
        FieldVisibility::Private
    );
    let envelope = ToyEnvelope {
        payload: 3u64,
        note: "note".to_string(),
    };
    assert_eq!(envelope.payload, 3);
}

#[test]
fn rejection_test_malformed_machine_specs_are_reported() {
    const STATES: &[&str] = &["A", "B"];
    const EVENTS: &[&str] = &["E1", "E2"];
    const ONE_TRANSITION: &[Transition] = &[Transition {
        from: "A",
        event: "E1",
        target: "B",
    }];
    let missing = MachineSpec {
        name: "missing_cell",
        initial: "A",
        states: STATES,
        terminal: &[],
        events: EVENTS,
        transitions: ONE_TRANSITION,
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

    let unreachable = MachineSpec {
        name: "unreachable",
        initial: "A",
        states: STATES,
        terminal: &[],
        events: &["E1"],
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

    const DUPLICATE: &[Transition] = &[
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
        name: "duplicate",
        initial: "A",
        states: STATES,
        terminal: &[],
        events: &["E1"],
        transitions: DUPLICATE,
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
        name: "unknown_initial",
        initial: "Missing",
        states: STATES,
        terminal: &[],
        events: &["E1"],
        transitions: &[],
        open: &["A", "B"],
    };
    assert!(matches!(
        validate_machine(&unknown_initial),
        Err(KernelError::TypeMismatch { .. })
    ));
    assert!(!validate_machine_const(&unknown_initial));

    const RETARGET_STATES: &[&str] = &["A", "B", "C"];
    const RETARGETED: &[Transition] = &[
        Transition {
            from: "A",
            event: "E1",
            target: "B",
        },
        Transition {
            from: "A",
            event: "E1",
            target: "C",
        },
    ];
    let retargeted = MachineSpec {
        name: "retargeted",
        initial: "A",
        states: RETARGET_STATES,
        terminal: &[],
        events: &["E1"],
        transitions: RETARGETED,
        open: &["A", "B", "C"],
    };
    assert_eq!(
        validate_machine(&retargeted),
        Err(KernelError::RetargetedCell {
            state: "A".to_string(),
            event: "E1".to_string(),
        })
    );
    assert!(!validate_machine_const(&retargeted));

    const CONFLICTING_OUTCOME: &[Transition] = &[
        Transition {
            from: "A",
            event: "E1",
            target: "B",
        },
        Transition {
            from: "A",
            event: "E1",
            target: REJECT_TARGET,
        },
    ];
    let conflicting_outcome = MachineSpec {
        name: "conflicting_outcome",
        initial: "A",
        states: STATES,
        terminal: &[],
        events: &["E1"],
        transitions: CONFLICTING_OUTCOME,
        open: &["A", "B"],
    };
    assert_eq!(
        validate_machine(&conflicting_outcome),
        Err(KernelError::RetargetedCell {
            state: "A".to_string(),
            event: "E1".to_string(),
        })
    );
    assert!(!validate_machine_const(&conflicting_outcome));

    const UNTYPED_REJECTION: &[Transition] = &[
        Transition {
            from: "A",
            event: "E1",
            target: IGNORE_TARGET,
        },
        Transition {
            from: "A",
            event: "Missing",
            target: REJECT_TARGET,
        },
    ];
    let untyped_rejection = MachineSpec {
        name: "untyped_rejection",
        initial: "A",
        states: STATES,
        terminal: &[],
        events: &["E1"],
        transitions: UNTYPED_REJECTION,
        open: &["A", "B"],
    };
    assert!(matches!(
        validate_machine(&untyped_rejection),
        Err(KernelError::TypeMismatch { .. })
    ));
    assert!(!validate_machine_const(&untyped_rejection));
}

#[test]
fn rejection_test_malformed_data_specs_are_reported() {
    let private = DataSpec {
        name: "PrivateAccepted",
        fields: &[DataFieldSpec {
            name: "secret",
            visibility: FieldVisibility::Private,
            type_name: "String",
            type_kind: FieldTypeKind::Supported,
        }],
    };
    assert_eq!(validate_data(&private), Ok(()));

    let unsupported = DataSpec {
        name: "UnsupportedField",
        fields: &[DataFieldSpec {
            name: "value",
            visibility: FieldVisibility::Public,
            type_name: "f64",
            type_kind: FieldTypeKind::Unsupported,
        }],
    };
    assert_eq!(
        validate_data(&unsupported),
        Err(KernelError::TypeMismatch {
            subject: "UnsupportedField".to_string(),
            detail: "field value has unsupported boundary type f64".to_string(),
        })
    );

    let duplicate = DataSpec {
        name: "DuplicateField",
        fields: &[
            DataFieldSpec {
                name: "id",
                visibility: FieldVisibility::Public,
                type_name: "u64",
                type_kind: FieldTypeKind::Supported,
            },
            DataFieldSpec {
                name: "id",
                visibility: FieldVisibility::Private,
                type_name: "u64",
                type_kind: FieldTypeKind::Supported,
            },
        ],
    };
    assert_eq!(
        validate_data(&duplicate),
        Err(KernelError::TypeMismatch {
            subject: "DuplicateField".to_string(),
            detail: "duplicate field id".to_string(),
        })
    );
}

#[test]
fn upgrade_test_legacy_declarations_still_pass() {
    assert_eq!(validate_machine(&legacy_flow::SPEC), Ok(()));
    assert!(validate_machine_const(&legacy_flow::SPEC));

    assert_eq!(validate_data(&LegacyNamed::DATA_SPEC), Ok(()));
    assert_eq!(LegacyNamed::DATA_SPEC.fields.len(), 4);
    assert!(LegacyNamed::DATA_SPEC.fields.iter().all(|field| {
        field.visibility == FieldVisibility::Public && field.type_kind == FieldTypeKind::Supported
    }));
    let _ = LegacyNamed {
        id: 1,
        label: "label".to_string(),
        tags: vec!["a".to_string()],
        optional_flag: Some(2),
    };

    assert_eq!(validate_data(&LegacyChoice::DATA_SPEC), Ok(()));
    assert_eq!(LegacyChoice::DATA_SPEC.fields.len(), 3);
    let _ = LegacyChoice::Pair(1, "two".to_string());

    assert_eq!(validate_data(&LegacyNewtype::DATA_SPEC), Ok(()));
    assert_eq!(LegacyNewtype::DATA_SPEC.fields[0].name, "0");
    assert_eq!(
        LegacyNewtype::DATA_SPEC.fields[0].visibility,
        FieldVisibility::Public
    );
    let _ = LegacyNewtype("value".to_string());
}

// ---------------------------------------------------------------------------
// Migrated task-contract (I32) kernel form tests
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
