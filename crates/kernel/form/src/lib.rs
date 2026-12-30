//! Form-only kernel declarations shared by every layer in this workspace.
//!
//! The kernel deliberately contains no product names, concrete state sets,
//! domain rules or identifiers. It provides two declarative forms:
//!
//! * [`machine!`] declares a table-driven task machine. From one declaration it
//!   derives the state/event enums, a `step` transition function, a
//!   [`MachineSpec`] descriptor and compile-time validation for missing cells,
//!   unreachable states, duplicate cells, conflicting re-targets of one cell and
//!   type mismatches. Several events of the same state may target the same
//!   state; a non-terminal cell may also be declared explicitly as `reject` or
//!   `ignore`, both of which keep `step` returning `None` instead of a
//!   self-loop.
//! * [`data!`] declares a boundary data shape. Every field has a type whose
//!   boundary support is checked through the sealed [`BoundaryValue`] marker;
//!   field visibility is recorded truthfully in the generated [`DataSpec`].
//!   Named structs (public or private fields), tuple structs, unit structs,
//!   enums with unit/tuple/struct variants and generic declarations with
//!   where-clauses are supported. References, runtime closures and floating
//!   point types are intentionally rejected on the boundary.
//!
//! The kernel validates form only. Business invariants belong in the declaring
//! layer's single constructor, not in either macro.
//!
//! # Rejection examples
//!
//! Missing transition cell:
//!
//! ```compile_fail
//! use uniclaviger_kernel::machine;
//!
//! machine! {
//!     pub missing_cell_flow {
//!         initial: Start;
//!         states { Start, Next }
//!         terminal { Done }
//!         events { Go, Stop }
//!         open {}
//!         transitions {
//!             Start { Go => Next }
//!             Next { Stop => Done }
//!         }
//!     }
//! }
//! ```
//!
//! Unreachable state:
//!
//! ```compile_fail
//! use uniclaviger_kernel::machine;
//!
//! machine! {
//!     pub unreachable_flow {
//!         initial: Start;
//!         states { Start, Orphan }
//!         terminal { Done, Orphan }
//!         events { Go }
//!         open { Start }
//!         transitions {
//!             Start { Go => Done }
//!         }
//!     }
//! }
//! ```
//!
//! Duplicate transition cell:
//!
//! ```compile_fail
//! use uniclaviger_kernel::machine;
//!
//! machine! {
//!     pub duplicate_flow {
//!         initial: Start;
//!         states { Start }
//!         terminal { Done }
//!         events { Go }
//!         open {}
//!         transitions {
//!             Start {
//!                 Go => Done,
//!                 Go => Done,
//!             }
//!         }
//!     }
//! }
//! ```
//!
//! Conflicting targets for the same cell:
//!
//! ```compile_fail
//! use uniclaviger_kernel::machine;
//!
//! machine! {
//!     pub retargeted_flow {
//!         initial: Start;
//!         states { Start, Left, Right }
//!         terminal {}
//!         events { Go }
//!         open {}
//!         transitions {
//!             Start {
//!                 Go => Left,
//!                 Go => Right,
//!             }
//!             Left { Go => Left }
//!             Right { Go => Right }
//!         }
//!     }
//! }
//! ```
//!
//! Rejection cell for an undeclared event (untyped rejection):
//!
//! ```compile_fail
//! use uniclaviger_kernel::machine;
//!
//! machine! {
//!     pub untyped_rejection_flow {
//!         initial: Start;
//!         states { Start }
//!         terminal { Done }
//!         events { Go }
//!         open {}
//!         transitions {
//!             Start { Go => Done }
//!         }
//!         reject {
//!             Start { Missing }
//!         }
//!     }
//! }
//! ```
//!
//! Unsupported boundary type:
//!
//! ```compile_fail
//! use uniclaviger_kernel::data;
//!
//! data! {
//!     pub struct BadBoundary {
//!         pub value: f64,
//!     }
//! }
//! ```
//!
//! A hand-written shape is not accepted by the checker:
//!
//! ```compile_fail
//! use uniclaviger_kernel::BoundaryData;
//!
//! struct HandWritten {
//!     pub id: u64,
//! }
//!
//! fn require_boundary_data<T: BoundaryData>() {}
//!
//! fn main() {
//!     require_boundary_data::<HandWritten>();
//! }
//! ```
//!
//! A field without a type cannot be declared:
//!
//! ```compile_fail
//! use uniclaviger_kernel::data;
//!
//! data! {
//!     pub struct MissingType {
//!         pub id,
//!     }
//! }
//! ```
//!
//! A private field cannot be constructed outside its declaring layer:
//!
//! ```compile_fail
//! use uniclaviger_kernel::data;
//!
//! mod inner {
//!     use uniclaviger_kernel::data;
//!
//!     data! {
//!         pub struct Guarded {
//!             hidden: u64,
//!         }
//!     }
//!
//!     impl Guarded {
//!         pub fn new(value: u64) -> Self {
//!             Self { hidden: value }
//!         }
//!     }
//! }
//!
//! fn main() {
//!     let _ = inner::Guarded { hidden: 1 };
//! }
//! ```

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Violations detectable from a machine or data declaration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KernelError {
    /// A non-terminal state did not answer a declared event and did not opt
    /// into ignoring unlisted events.
    MissingCell { state: String, event: String },
    /// A declared state cannot be reached from the initial state.
    UnreachableState { state: String },
    /// The same `(state, event)` cell is answered more than once with the same
    /// target or outcome.
    DuplicateTarget { state: String, event: String },
    /// The same `(state, event)` cell is answered more than once with
    /// conflicting targets or explicit outcomes.
    RetargetedCell { state: String, event: String },
    /// A declaration used an unknown name, an unsupported boundary type or a
    /// duplicate field.
    TypeMismatch { subject: String, detail: String },
}

impl fmt::Display for KernelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingCell { state, event } => {
                write!(f, "missing cell for state {state} and event {event}")
            }
            Self::UnreachableState { state } => write!(f, "unreachable state {state}"),
            Self::DuplicateTarget { state, event } => {
                write!(f, "duplicate target for state {state} and event {event}")
            }
            Self::RetargetedCell { state, event } => {
                write!(f, "conflicting targets for state {state} and event {event}")
            }
            Self::TypeMismatch { subject, detail } => {
                write!(f, "type mismatch in {subject}: {detail}")
            }
        }
    }
}

impl std::error::Error for KernelError {}

/// One declared transition in a [`MachineSpec`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Transition {
    pub from: &'static str,
    pub event: &'static str,
    pub target: &'static str,
}

/// Runtime description generated by [`machine!`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MachineSpec {
    pub name: &'static str,
    pub initial: &'static str,
    pub states: &'static [&'static str],
    pub terminal: &'static [&'static str],
    pub events: &'static [&'static str],
    /// Declared cells. Explicit `reject`/`ignore` cells emitted by `machine!`
    /// use [`REJECT_TARGET`] or [`IGNORE_TARGET`] instead of a state name.
    pub transitions: &'static [Transition],
    /// Legacy states for which events without an explicit cell are
    /// intentionally ignored instead of counting as a missing cell. New or
    /// tightened declarations list those cells explicitly with `reject` or
    /// `ignore` instead of relying on `open`.
    pub open: &'static [&'static str],
}

/// Reserved [`Transition::target`] marker emitted by `machine!` for an explicit
/// `reject` cell. Validator accepts it as a filled non-terminal cell while
/// `State::step` still returns `None`.
pub const REJECT_TARGET: &str = "<reject>";

/// Reserved [`Transition::target`] marker emitted by `machine!` for an explicit
/// `ignore` cell. Validator accepts it as a filled non-terminal cell while
/// `State::step` still returns `None`.
pub const IGNORE_TARGET: &str = "<ignore>";

const fn is_explicit_outcome(target: &str) -> bool {
    str_eq(target, REJECT_TARGET) || str_eq(target, IGNORE_TARGET)
}

const fn str_eq(a: &str, b: &str) -> bool {
    let a = a.as_bytes();
    let b = b.as_bytes();
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

const fn in_list(list: &[&str], value: &str) -> bool {
    let mut i = 0;
    while i < list.len() {
        if str_eq(list[i], value) {
            return true;
        }
        i += 1;
    }
    false
}

const fn in_prefix(list: &[&str], len: usize, value: &str) -> bool {
    let mut i = 0;
    while i < len {
        if str_eq(list[i], value) {
            return true;
        }
        i += 1;
    }
    false
}

/// Compile-time variant of [`validate_machine`] used by the `machine!` macro.
///
/// The fixed-size reachability buffer caps compile-time reachability checking
/// at 128 states. Larger declarations are rejected by the const check; the
/// runtime validator has no such limit.
pub const fn validate_machine_const(spec: &MachineSpec) -> bool {
    // Unique state names and unique event names.
    let mut i = 0;
    while i < spec.states.len() {
        let mut j = i + 1;
        while j < spec.states.len() {
            if str_eq(spec.states[i], spec.states[j]) {
                return false;
            }
            j += 1;
        }
        i += 1;
    }
    i = 0;
    while i < spec.events.len() {
        let mut j = i + 1;
        while j < spec.events.len() {
            if str_eq(spec.events[i], spec.events[j]) {
                return false;
            }
            j += 1;
        }
        i += 1;
    }
    if !in_list(spec.states, spec.initial) {
        return false;
    }
    // Terminal and open states must be declared and disjoint from each other.
    i = 0;
    while i < spec.terminal.len() {
        if !in_list(spec.states, spec.terminal[i]) || in_list(spec.open, spec.terminal[i]) {
            return false;
        }
        let mut j = i + 1;
        while j < spec.terminal.len() {
            if str_eq(spec.terminal[i], spec.terminal[j]) {
                return false;
            }
            j += 1;
        }
        i += 1;
    }
    i = 0;
    while i < spec.open.len() {
        if !in_list(spec.states, spec.open[i]) || in_list(spec.terminal, spec.open[i]) {
            return false;
        }
        let mut j = i + 1;
        while j < spec.open.len() {
            if str_eq(spec.open[i], spec.open[j]) {
                return false;
            }
            j += 1;
        }
        i += 1;
    }
    // Transitions reference declared names and are unique per cell.
    i = 0;
    while i < spec.transitions.len() {
        let t = &spec.transitions[i];
        if !in_list(spec.states, t.from)
            || !in_list(spec.events, t.event)
            || (!in_list(spec.states, t.target) && !is_explicit_outcome(t.target))
            || in_list(spec.terminal, t.from)
        {
            return false;
        }
        let mut j = i + 1;
        while j < spec.transitions.len() {
            let other = &spec.transitions[j];
            if str_eq(t.from, other.from) && str_eq(t.event, other.event) {
                return false;
            }
            j += 1;
        }
        i += 1;
    }
    // Missing cells: every non-terminal state without a catch-all must answer
    // every declared event.
    i = 0;
    while i < spec.states.len() {
        let state = spec.states[i];
        if !in_list(spec.terminal, state) && !in_list(spec.open, state) {
            let mut e = 0;
            while e < spec.events.len() {
                let event = spec.events[e];
                let mut found = false;
                let mut t = 0;
                while t < spec.transitions.len() {
                    let tr = &spec.transitions[t];
                    if str_eq(tr.from, state) && str_eq(tr.event, event) {
                        found = true;
                        break;
                    }
                    t += 1;
                }
                if !found {
                    return false;
                }
                e += 1;
            }
        }
        i += 1;
    }
    // Reachability from the initial state.
    if spec.states.len() > 128 {
        return false;
    }
    let mut reached = [""; 128];
    reached[0] = spec.initial;
    let mut reached_count = 1usize;
    loop {
        let mut changed = false;
        let mut t = 0;
        while t < spec.transitions.len() {
            let tr = &spec.transitions[t];
            if !is_explicit_outcome(tr.target)
                && in_prefix(&reached, reached_count, tr.from)
                && !in_prefix(&reached, reached_count, tr.target)
            {
                reached[reached_count] = tr.target;
                reached_count += 1;
                changed = true;
            }
            t += 1;
        }
        if !changed {
            break;
        }
    }
    i = 0;
    while i < spec.states.len() {
        if !in_prefix(&reached, reached_count, spec.states[i]) {
            return false;
        }
        i += 1;
    }
    true
}

/// Validate a [`MachineSpec`], reporting the first violation found.
pub fn validate_machine(spec: &MachineSpec) -> Result<(), KernelError> {
    let mut states = BTreeSet::new();
    for state in spec.states {
        if !states.insert(*state) {
            return Err(KernelError::TypeMismatch {
                subject: spec.name.to_string(),
                detail: format!("duplicate state declaration {state}"),
            });
        }
    }
    let mut events = BTreeSet::new();
    for event in spec.events {
        if !events.insert(*event) {
            return Err(KernelError::TypeMismatch {
                subject: spec.name.to_string(),
                detail: format!("duplicate event declaration {event}"),
            });
        }
    }
    if !states.contains(spec.initial) {
        return Err(KernelError::TypeMismatch {
            subject: spec.name.to_string(),
            detail: format!("unknown initial state {}", spec.initial),
        });
    }
    let mut terminal = BTreeSet::new();
    for state in spec.terminal {
        if !states.contains(state) {
            return Err(KernelError::TypeMismatch {
                subject: spec.name.to_string(),
                detail: format!("unknown terminal state {state}"),
            });
        }
        if !terminal.insert(*state) {
            return Err(KernelError::TypeMismatch {
                subject: spec.name.to_string(),
                detail: format!("duplicate terminal state {state}"),
            });
        }
    }
    let mut open = BTreeSet::new();
    for state in spec.open {
        if !states.contains(state) {
            return Err(KernelError::TypeMismatch {
                subject: spec.name.to_string(),
                detail: format!("unknown open state {state}"),
            });
        }
        if terminal.contains(state) {
            return Err(KernelError::TypeMismatch {
                subject: spec.name.to_string(),
                detail: format!("terminal state {state} cannot be open"),
            });
        }
        if !open.insert(*state) {
            return Err(KernelError::TypeMismatch {
                subject: spec.name.to_string(),
                detail: format!("duplicate open state {state}"),
            });
        }
    }
    let mut cells: BTreeMap<(&str, &str), &str> = BTreeMap::new();
    for transition in spec.transitions {
        for (kind, name) in [("state", transition.from), ("event", transition.event)] {
            let pool = if kind == "state" { &states } else { &events };
            if !pool.contains(name) {
                return Err(KernelError::TypeMismatch {
                    subject: spec.name.to_string(),
                    detail: format!("unknown {kind} {name}"),
                });
            }
        }
        if !states.contains(transition.target) && !is_explicit_outcome(transition.target) {
            return Err(KernelError::TypeMismatch {
                subject: spec.name.to_string(),
                detail: format!("unknown target state {}", transition.target),
            });
        }
        if terminal.contains(transition.from) {
            return Err(KernelError::TypeMismatch {
                subject: spec.name.to_string(),
                detail: format!(
                    "terminal state {} has an outgoing transition",
                    transition.from
                ),
            });
        }
        match cells.get(&(transition.from, transition.event)) {
            Some(existing) if *existing != transition.target => {
                return Err(KernelError::RetargetedCell {
                    state: transition.from.to_string(),
                    event: transition.event.to_string(),
                });
            }
            Some(_) => {
                return Err(KernelError::DuplicateTarget {
                    state: transition.from.to_string(),
                    event: transition.event.to_string(),
                });
            }
            None => {
                cells.insert((transition.from, transition.event), transition.target);
            }
        }
    }
    for state in spec.states {
        if terminal.contains(state) || open.contains(state) {
            continue;
        }
        for event in spec.events {
            if !cells.contains_key(&(*state, *event)) {
                return Err(KernelError::MissingCell {
                    state: state.to_string(),
                    event: event.to_string(),
                });
            }
        }
    }
    let mut reached: BTreeSet<&str> = BTreeSet::new();
    reached.insert(spec.initial);
    loop {
        let mut changed = false;
        for transition in spec.transitions {
            if is_explicit_outcome(transition.target) {
                continue;
            }
            if reached.contains(transition.from) && reached.insert(transition.target) {
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    for state in spec.states {
        if !reached.contains(state) {
            return Err(KernelError::UnreachableState {
                state: (*state).to_string(),
            });
        }
    }
    Ok(())
}

/// Visibility recorded for a boundary data field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldVisibility {
    Public,
    Private,
}

/// Runtime classification used to reject unsupported boundary field types.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldTypeKind {
    Supported,
    Unsupported,
}

/// Description of one field for the runtime data declaration validator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DataFieldSpec {
    pub name: &'static str,
    pub visibility: FieldVisibility,
    pub type_name: &'static str,
    pub type_kind: FieldTypeKind,
}

/// Runtime description generated by [`data!`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DataSpec {
    pub name: &'static str,
    pub fields: &'static [DataFieldSpec],
}

/// Validate a [`DataSpec`]: fields must have unique names and supported types.
///
/// Both public and private fields are legal boundary declarations; private
/// fields are narrowed by their declaring layer's single constructor. The
/// visibility recorded in the spec is checked for membership in the declared
/// visibility set but is not rejected for being private.
pub fn validate_data(spec: &DataSpec) -> Result<(), KernelError> {
    let mut names = BTreeSet::new();
    for field in spec.fields {
        match field.visibility {
            FieldVisibility::Public | FieldVisibility::Private => {}
        }
        if field.type_kind != FieldTypeKind::Supported {
            return Err(KernelError::TypeMismatch {
                subject: spec.name.to_string(),
                detail: format!(
                    "field {} has unsupported boundary type {}",
                    field.name, field.type_name
                ),
            });
        }
        if !names.insert(field.name) {
            return Err(KernelError::TypeMismatch {
                subject: spec.name.to_string(),
                detail: format!("duplicate field {}", field.name),
            });
        }
    }
    Ok(())
}

/// Marker for types allowed to cross a task boundary.
///
/// References, function pointers and floating point types intentionally do not
/// implement this trait.
pub trait BoundaryValue {}

/// Boundary data shape that also exposes its declaration metadata.
pub trait BoundaryData: BoundaryValue {
    const DATA_SPEC: DataSpec;
}

macro_rules! impl_boundary_primitives {
    ($($ty:ty),* $(,)?) => {
        $(impl BoundaryValue for $ty {})*
    };
}

impl_boundary_primitives!(
    (),
    bool,
    char,
    u8,
    u16,
    u32,
    u64,
    u128,
    usize,
    i8,
    i16,
    i32,
    i64,
    i128,
    isize,
    String,
);

impl<T: BoundaryValue> BoundaryValue for Vec<T> {}
impl<T: BoundaryValue> BoundaryValue for Option<T> {}
impl<T: BoundaryValue> BoundaryValue for Box<T> {}
impl<T: BoundaryValue + Ord> BoundaryValue for BTreeSet<T> {}
impl<K: BoundaryValue + Ord, V: BoundaryValue> BoundaryValue for BTreeMap<K, V> {}
impl<T: BoundaryValue, const N: usize> BoundaryValue for [T; N] {}
impl<A: BoundaryValue, B: BoundaryValue> BoundaryValue for (A, B) {}
impl<A: BoundaryValue, B: BoundaryValue, C: BoundaryValue> BoundaryValue for (A, B, C) {}
impl<A: BoundaryValue, B: BoundaryValue, C: BoundaryValue, D: BoundaryValue> BoundaryValue
    for (A, B, C, D)
{
}
impl<A: BoundaryValue, B: BoundaryValue, C: BoundaryValue, D: BoundaryValue, E: BoundaryValue>
    BoundaryValue for (A, B, C, D, E)
{
}
impl<
    A: BoundaryValue,
    B: BoundaryValue,
    C: BoundaryValue,
    D: BoundaryValue,
    E: BoundaryValue,
    F: BoundaryValue,
> BoundaryValue for (A, B, C, D, E, F)
{
}

/// Declare a table-driven task machine.
///
/// ```text
/// machine! {
///     pub example_flow {
///         initial: Start;
///         states { Start, Working }
///         terminal { Done, Rejected }
///         events { Begin, Fail, Finish }
///         open { Working }
///         transitions {
///             Start { Begin => Working }
///             Working {
///                 Fail => Rejected,
///                 Finish => Done,
///             }
///         }
///     }
/// }
/// ```
///
/// The generated module exposes `State`, `Event`, `SPEC`, `NAME`, `step` and
/// compile-time validation through [`validate_machine_const`]. States marked
/// `terminal` have no outgoing transitions. Several events of one state may
/// target the same state. States listed in `open` keep the legacy behaviour of
/// ignoring events they do not list; every other non-terminal state must answer
/// every declared event either with a transition or with an explicit cell in
/// the optional `reject` or `ignore` sections, otherwise compilation fails with
/// a missing-cell violation. Explicit `reject` and `ignore` cells remain
/// `None` in `State::step`; they are never generated as self-loops.
#[macro_export]
macro_rules! machine {
    (
        $(#[$meta:meta])*
        $vis:vis $name:ident {
            initial: $initial:ident;
            states { $($state:ident),* $(,)? }
            terminal { $($terminal:ident),* $(,)? }
            events { $($event:ident),* $(,)? }
            open { $($open:ident),* $(,)? }
            transitions {
                $(
                    $from:ident {
                        $(
                            $on:ident => $to:ident
                        ),* $(,)?
                    }
                )*
            }
            $(
                reject {
                    $(
                        $reject_from:ident {
                            $(
                                $reject_on:ident
                            ),* $(,)?
                        }
                    )*
                }
            )?
            $(
                ignore {
                    $(
                        $ignore_from:ident {
                            $(
                                $ignore_on:ident
                            ),* $(,)?
                        }
                    )*
                }
            )?
        }
    ) => {
        $(#[$meta])*
        #[allow(dead_code)]
        $vis mod $name {
            #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
            pub enum State {
                $($state,)*
                $($terminal,)*
            }

            #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
            pub enum Event {
                $($event,)*
            }

            impl State {
                pub const ALL: &'static [State] = &[
                    $(State::$state,)*
                    $(State::$terminal,)*
                ];

                pub const fn name(self) -> &'static str {
                    match self {
                        $(State::$state => stringify!($state),)*
                        $(State::$terminal => stringify!($terminal),)*
                    }
                }

                /// Follow one declared transition. `None` means the event is not
                /// accepted in this state (ignored or outside the type).
                pub fn step(self, event: Event) -> Option<State> {
                    match (self, event) {
                        $( $( (State::$from, Event::$on) => Some(State::$to), )* )*
                        _ => None,
                    }
                }
            }

            impl Event {
                pub const ALL: &'static [Event] = &[
                    $(Event::$event,)*
                ];

                pub const fn name(self) -> &'static str {
                    match self {
                        $(Event::$event => stringify!($event),)*
                    }
                }
            }

            pub const NAME: &str = stringify!($name);

            pub const SPEC: $crate::MachineSpec = $crate::MachineSpec {
                name: stringify!($name),
                initial: stringify!($initial),
                states: &[
                    $(stringify!($state),)*
                    $(stringify!($terminal),)*
                ],
                terminal: &[$(stringify!($terminal),)*],
                events: &[$(stringify!($event),)*],
                transitions: &[
                    $( $( $crate::Transition {
                        from: stringify!($from),
                        event: stringify!($on),
                        target: stringify!($to),
                    }, )* )*
                    $( $( $( $crate::Transition {
                        from: stringify!($reject_from),
                        event: stringify!($reject_on),
                        target: $crate::REJECT_TARGET,
                    }, )* )* )?
                    $( $( $( $crate::Transition {
                        from: stringify!($ignore_from),
                        event: stringify!($ignore_on),
                        target: $crate::IGNORE_TARGET,
                    }, )* )* )?
                ],
                open: &[$(stringify!($open),)*],
            };

            const _: () = {
                if !$crate::validate_machine_const(&SPEC) {
                    panic!("machine declaration failed kernel validation");
                }
            };
        }
    };
}

/// Classify a rendered field-visibility token list for a generated [`DataSpec`].
#[doc(hidden)]
pub const fn field_visibility(source: &str) -> FieldVisibility {
    if str_eq(source, "pub") {
        FieldVisibility::Public
    } else {
        FieldVisibility::Private
    }
}

/// Build the tuple-struct field list for a generated [`DataSpec`].
#[doc(hidden)]
#[macro_export]
macro_rules! __kernel_tuple_field_specs {
    (
        [$idx:literal $(, $rest_idx:literal)*];
        [$($out:tt)*];
        [ ( $fv:vis $ty:ty ) $(, $($rest_fields:tt)*)? ]
    ) => {
        $crate::__kernel_tuple_field_specs! {
            [$($rest_idx),*];
            [
                $($out)*
                $crate::DataFieldSpec {
                    name: stringify!($idx),
                    visibility: $crate::field_visibility(stringify!($fv)),
                    type_name: stringify!($ty),
                    type_kind: $crate::FieldTypeKind::Supported,
                },
            ];
            [ $($($rest_fields)*)? ]
        }
    };
    (
        [$($idx:literal),*];
        [$($out:tt)*];
        []
    ) => {
        &[ $($out)* ]
    };
}

/// Declare a boundary data shape.
///
/// Named structs may use public or private fields; visibility is preserved in
/// the declaration and recorded in the generated [`DataSpec`]. Tuple structs,
/// unit structs and enums with unit, tuple and struct variants are supported,
/// including generic parameters and simple where-clauses. Attributes and doc
/// comments pass through to the declared item.
///
/// Every field type is checked against the [`BoundaryValue`] marker so
/// references, runtime closures and floating point values cannot cross a
/// boundary. The macro generates no business rules; private fields are
/// narrowed by the declaring layer's own constructor.
#[macro_export]
macro_rules! data {
    // Named struct, public or private fields, optional generics and where-clause.
    (
        $(#[$meta:meta])*
        $vis:vis struct $name:ident $(<$($gen:ident),+ $(,)?>)?
        $(where
            $(
                $wgen:ident : $wfirst:ident $(:: $wfirst_more:ident)*
                $(+ $wextra:ident $(:: $wextra_more:ident)*)*
            ),+ $(,)?
        )?
        {
            $(
                $(#[$field_meta:meta])*
                $field_vis:vis $field:ident : $ty:ty
            ),* $(,)?
        }
    ) => {
        $(#[$meta])*
        $vis struct $name $(<$($gen),+>)?
        $(where $($wgen: $wfirst $(:: $wfirst_more)* $(+ $wextra $(:: $wextra_more)*)*),+)?
        {
            $(
                $(#[$field_meta])*
                $field_vis $field: $ty,
            )*
        }

        impl $(<$($gen: $crate::BoundaryValue),+>)? $crate::BoundaryValue
            for $name $(<$($gen),+>)?
            $(where $($wgen: $wfirst $(:: $wfirst_more)* $(+ $wextra $(:: $wextra_more)*)*),+)?
        {}

        impl $(<$($gen: $crate::BoundaryValue),+>)? $crate::BoundaryData
            for $name $(<$($gen),+>)?
            $(where $($wgen: $wfirst $(:: $wfirst_more)* $(+ $wextra $(:: $wextra_more)*)*),+)?
        {
            const DATA_SPEC: $crate::DataSpec = $crate::DataSpec {
                name: stringify!($name),
                fields: &[
                    $(
                        $crate::DataFieldSpec {
                            name: stringify!($field),
                            visibility: $crate::field_visibility(stringify!($field_vis)),
                            type_name: stringify!($ty),
                            type_kind: $crate::FieldTypeKind::Supported,
                        },
                    )*
                ],
            };
        }

        const _: () = {
            #[allow(dead_code)]
            fn check_boundary_types $(<$($gen: $crate::BoundaryValue),+>)? ()
                $(where $($wgen: $wfirst $(:: $wfirst_more)* $(+ $wextra $(:: $wextra_more)*)*),+)?
            {
                fn assert_boundary<T: $crate::BoundaryValue>() {}
                $( assert_boundary::<$ty>(); )*
            }
        };
    };

    // Tuple struct, public or private fields, optional generics and where-clause.
    (
        $(#[$meta:meta])*
        $vis:vis struct $name:ident $(<$($gen:ident),+ $(,)?>)?
        $(where
            $(
                $wgen:ident : $wfirst:ident $(:: $wfirst_more:ident)*
                $(+ $wextra:ident $(:: $wextra_more:ident)*)*
            ),+ $(,)?
        )?
        (
            $(
                $(#[$field_meta:meta])*
                $field_vis:vis $ty:ty
            ),* $(,)?
        );
    ) => {
        $(#[$meta])*
        $vis struct $name $(<$($gen),+>)?
        $(where $($wgen: $wfirst $(:: $wfirst_more)* $(+ $wextra $(:: $wextra_more)*)*),+)?
        (
            $(
                $(#[$field_meta])*
                $field_vis $ty
            ),*
        );

        impl $(<$($gen: $crate::BoundaryValue),+>)? $crate::BoundaryValue
            for $name $(<$($gen),+>)?
            $(where $($wgen: $wfirst $(:: $wfirst_more)* $(+ $wextra $(:: $wextra_more)*)*),+)?
        {}

        impl $(<$($gen: $crate::BoundaryValue),+>)? $crate::BoundaryData
            for $name $(<$($gen),+>)?
            $(where $($wgen: $wfirst $(:: $wfirst_more)* $(+ $wextra $(:: $wextra_more)*)*),+)?
        {
            const DATA_SPEC: $crate::DataSpec = $crate::DataSpec {
                name: stringify!($name),
                fields: $crate::__kernel_tuple_field_specs! {
                    [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15,
                     16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31];
                    [];
                    [ $( ( $field_vis $ty ) ),* ]
                },
            };
        }

        const _: () = {
            #[allow(dead_code)]
            fn check_boundary_types $(<$($gen: $crate::BoundaryValue),+>)? ()
                $(where $($wgen: $wfirst $(:: $wfirst_more)* $(+ $wextra $(:: $wextra_more)*)*),+)?
            {
                fn assert_boundary<T: $crate::BoundaryValue>() {}
                $( assert_boundary::<$ty>(); )*
            }
        };
    };

    // Unit struct.
    (
        $(#[$meta:meta])*
        $vis:vis struct $name:ident $(<$($gen:ident),+ $(,)?>)?
        $(where
            $(
                $wgen:ident : $wfirst:ident $(:: $wfirst_more:ident)*
                $(+ $wextra:ident $(:: $wextra_more:ident)*)*
            ),+ $(,)?
        )?
        ;
    ) => {
        $(#[$meta])*
        $vis struct $name $(<$($gen),+>)?
        $(where $($wgen: $wfirst $(:: $wfirst_more)* $(+ $wextra $(:: $wextra_more)*)*),+)?;

        impl $(<$($gen: $crate::BoundaryValue),+>)? $crate::BoundaryValue
            for $name $(<$($gen),+>)?
            $(where $($wgen: $wfirst $(:: $wfirst_more)* $(+ $wextra $(:: $wextra_more)*)*),+)?
        {}

        impl $(<$($gen: $crate::BoundaryValue),+>)? $crate::BoundaryData
            for $name $(<$($gen),+>)?
            $(where $($wgen: $wfirst $(:: $wfirst_more)* $(+ $wextra $(:: $wextra_more)*)*),+)?
        {
            const DATA_SPEC: $crate::DataSpec = $crate::DataSpec {
                name: stringify!($name),
                fields: &[],
            };
        }
    };

    // Enum with unit, tuple and struct variants, optional generics/where-clause.
    (
        $(#[$meta:meta])*
        $vis:vis enum $name:ident $(<$($gen:ident),+ $(,)?>)?
        $(where
            $(
                $wgen:ident : $wfirst:ident $(:: $wfirst_more:ident)*
                $(+ $wextra:ident $(:: $wextra_more:ident)*)*
            ),+ $(,)?
        )?
        {
            $(
                $(#[$variant_meta:meta])*
                $variant:ident
                $( (
                    $(
                        $(#[$tuple_meta:meta])*
                        $tuple_ty:ty
                    ),* $(,)?
                ) )?
                $( {
                    $(
                        $(#[$named_meta:meta])*
                        $named_field:ident : $named_ty:ty
                    ),* $(,)?
                } )?
            ),* $(,)?
        }
    ) => {
        $(#[$meta])*
        $vis enum $name $(<$($gen),+>)?
        $(where $($wgen: $wfirst $(:: $wfirst_more)* $(+ $wextra $(:: $wextra_more)*)*),+)?
        {
            $(
                $(#[$variant_meta])*
                $variant
                $( (
                    $(
                        $(#[$tuple_meta])*
                        $tuple_ty
                    ),*
                ) )?
                $( {
                    $(
                        $(#[$named_meta])*
                        $named_field: $named_ty
                    ),*
                } )?
            ),*
        }

        impl $(<$($gen: $crate::BoundaryValue),+>)? $crate::BoundaryValue
            for $name $(<$($gen),+>)?
            $(where $($wgen: $wfirst $(:: $wfirst_more)* $(+ $wextra $(:: $wextra_more)*)*),+)?
        {}

        impl $(<$($gen: $crate::BoundaryValue),+>)? $crate::BoundaryData
            for $name $(<$($gen),+>)?
            $(where $($wgen: $wfirst $(:: $wfirst_more)* $(+ $wextra $(:: $wextra_more)*)*),+)?
        {
            const DATA_SPEC: $crate::DataSpec = $crate::DataSpec {
                name: stringify!($name),
                fields: &[
                    $(
                        $crate::DataFieldSpec {
                            name: stringify!($variant),
                            visibility: $crate::FieldVisibility::Public,
                            type_name: "variant",
                            type_kind: $crate::FieldTypeKind::Supported,
                        },
                    )*
                ],
            };
        }

        const _: () = {
            #[allow(dead_code)]
            fn check_boundary_types $(<$($gen: $crate::BoundaryValue),+>)? ()
                $(where $($wgen: $wfirst $(:: $wfirst_more)* $(+ $wextra $(:: $wextra_more)*)*),+)?
            {
                fn assert_boundary<T: $crate::BoundaryValue>() {}
                $(
                    $(
                        $( assert_boundary::<$tuple_ty>(); )*
                    )?
                    $(
                        $( assert_boundary::<$named_ty>(); )*
                    )?
                )*
            }
        };
    };
}
