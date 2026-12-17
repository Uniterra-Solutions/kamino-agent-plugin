//! Form, rejection and upgrade tests for the form-only kernel.

use kamino_agent_kernel::{
    BoundaryData, DataFieldSpec, DataSpec, FieldTypeKind, FieldVisibility, KernelError,
    MachineSpec, Transition, data, machine, validate_data, validate_machine,
    validate_machine_const,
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
