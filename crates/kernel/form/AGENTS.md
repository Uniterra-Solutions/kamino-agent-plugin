# kernel-form

`kamino-agent-kernel` is the bottom form layer of the five-layer architecture: it provides only the two declarative macros `machine!` and `data!`, form types such as `MachineSpec`/`DataSpec`/`KernelError`, and compile-time validation, containing no product nouns, business states, or I/O. It depends on no workspace crate.

## Entries and contracts

- Macros: `machine!` (table-driven task state machine deriving State/Event/step/spec and compile-time checks), `data!` (bounded data shapes and field visibility).
- Validation: `validate_machine`, `validate_machine_const`, `validate_data`; errors reported by `KernelError`.
- This repository's `machine!` declaration syntax (`initial`/`states`/`terminal`/`events`/`open`/`transitions`) is not the legacy `machine X; table { … }` grammar built into the scanner; the tool reports `machine_tables: 0` in limits and generates no transition-cell rows. State-machine transitions are defined by each crate's `src/task.rs`/`src/*_task.rs` and indexed in the root `AGENTS.md`.

<!-- study:begin -->

## Branches

| id | branch | behaviour (observable) | trigger (citation) | site | example | notes |
| --- | --- | --- | --- | --- | --- | --- |
| `B01` | MissingCell arm | value matches `Self::MissingCell { state, event }`; enters this arm and continues | `Self::MissingCell { state, event }` | `crates/kernel/form/src/lib.rs:171` | a value like `Self::MissingCell { state, event }` | state |
| `B02` | UnreachableState arm | value matches `Self::UnreachableState { state }`; arm yields `write!(f, "unreachable state {state}")` | `Self::UnreachableState { state }` | `crates/kernel/form/src/lib.rs:174` | a value like `Self::UnreachableState { state }` | state |
| `B03` | DuplicateTarget arm | value matches `Self::DuplicateTarget { state, event }`; enters this arm and continues | `Self::DuplicateTarget { state, event }` | `crates/kernel/form/src/lib.rs:175` | a value like `Self::DuplicateTarget { state, event }` | state |
| `B04` | TypeMismatch arm | value matches `Self::TypeMismatch { subject, detail }`; enters this arm and continues | `Self::TypeMismatch { subject, detail }` | `crates/kernel/form/src/lib.rs:178` | a value like `Self::TypeMismatch { subject, detail }` | state |
| `B05` | a len guard | when `a.len() != b.len()` holds; caller receives `false` | `a.len() != b.len()` | `crates/kernel/form/src/lib.rs:212` | input with `a.len() != b.len()` true | pure |
| `B06` | i a | when `i < a.len()` holds; caller receives `false` | `i < a.len()` | `crates/kernel/form/src/lib.rs:216` | input with `i < a.len()` true | pure |
| `B07` | a i guard | when `a[i] != b[i]` holds; caller receives `false` | `a[i] != b[i]` | `crates/kernel/form/src/lib.rs:217` | input with `a[i] != b[i]` true | pure |
| `B08` | i list | when `i < list.len()` holds; caller receives `true` | `i < list.len()` | `crates/kernel/form/src/lib.rs:227` | input with `i < list.len()` true | pure |
| `B09` | str_eq list guard | when `str_eq(list[i], value)` holds; caller receives `true` | `str_eq(list[i], value)` | `crates/kernel/form/src/lib.rs:228` | input with `str_eq(list[i], value)` true | impure ; partial: helper str_eq |
| `B10` | i len | when `i < len` holds; caller receives `true` | `i < len` | `crates/kernel/form/src/lib.rs:238` | input with `i < len` true | pure |
| `B11` | str_eq list guard | when `str_eq(list[i], value)` holds; caller receives `true` | `str_eq(list[i], value)` | `crates/kernel/form/src/lib.rs:239` | input with `str_eq(list[i], value)` true | impure ; partial: helper str_eq |
| `B12` | i spec | when `i < spec.states.len()` holds; caller receives `false` | `i < spec.states.len()` | `crates/kernel/form/src/lib.rs:255` | input with `i < spec.states.len()` true | pure |
| `B13` | j spec | when `j < spec.states.len()` holds; caller receives `false` | `j < spec.states.len()` | `crates/kernel/form/src/lib.rs:257` | input with `j < spec.states.len()` true | impure ; partial: external read j |
| `B14` | str_eq spec guard | when `str_eq(spec.states[i], spec.states[j])` holds; caller receives `false` | `str_eq(spec.states[i], spec.states[j])` | `crates/kernel/form/src/lib.rs:258` | input with `str_eq(spec.states[i], spec.states[j])` true | impure ; partial: external read j |
| `B15` | i spec | when `i < spec.events.len()` holds; caller receives `false` | `i < spec.events.len()` | `crates/kernel/form/src/lib.rs:266` | input with `i < spec.events.len()` true | pure |
| `B16` | j spec | when `j < spec.events.len()` holds; caller receives `false` | `j < spec.events.len()` | `crates/kernel/form/src/lib.rs:268` | input with `j < spec.events.len()` true | impure ; partial: external read j |
| `B17` | str_eq spec guard | when `str_eq(spec.events[i], spec.events[j])` holds; caller receives `false` | `str_eq(spec.events[i], spec.events[j])` | `crates/kernel/form/src/lib.rs:269` | input with `str_eq(spec.events[i], spec.events[j])` true | impure ; partial: external read j |
| `B18` | in_list spec guard | when `!in_list(spec.states, spec.initial)` holds; caller receives `false` | `!in_list(spec.states, spec.initial)` | `crates/kernel/form/src/lib.rs:276` | input with `!in_list(spec.states, spec.initial)` true | impure ; partial: helper in_list |
| `B19` | i spec | when `i < spec.terminal.len()` holds; caller receives `false` | `i < spec.terminal.len()` | `crates/kernel/form/src/lib.rs:281` | input with `i < spec.terminal.len()` true | pure |
| `B20` | in_list spec guard | when `!in_list(spec.states, spec.terminal[i]) \|\| in_list(spec.open, spec.terminal[i])` holds; caller receives `false` | `!in_list(spec.states, spec.terminal[i]) \|\| in_list(spec.open, spec.terminal[i])` | `crates/kernel/form/src/lib.rs:282` | input with `!in_list(spec.states, spec.terminal[i]) \|\| in_list(spec.ope…` true | impure ; partial: helper in_list |
| `B21` | j spec | when `j < spec.terminal.len()` holds; caller receives `false` | `j < spec.terminal.len()` | `crates/kernel/form/src/lib.rs:286` | input with `j < spec.terminal.len()` true | impure ; partial: external read j |
| `B22` | str_eq spec guard | when `str_eq(spec.terminal[i], spec.terminal[j])` holds; caller receives `false` | `str_eq(spec.terminal[i], spec.terminal[j])` | `crates/kernel/form/src/lib.rs:287` | input with `str_eq(spec.terminal[i], spec.terminal[j])` true | impure ; partial: external read j |
| `B23` | i spec | when `i < spec.open.len()` holds; caller receives `false` | `i < spec.open.len()` | `crates/kernel/form/src/lib.rs:295` | input with `i < spec.open.len()` true | pure |
| `B24` | in_list spec guard | when `!in_list(spec.states, spec.open[i]) \|\| in_list(spec.terminal, spec.open[i])` holds; caller receives `false` | `!in_list(spec.states, spec.open[i]) \|\| in_list(spec.terminal, spec.open[i])` | `crates/kernel/form/src/lib.rs:296` | input with `!in_list(spec.states, spec.open[i]) \|\| in_list(spec.termina…` true | impure ; partial: helper in_list |
| `B25` | j spec | when `j < spec.open.len()` holds; caller receives `false` | `j < spec.open.len()` | `crates/kernel/form/src/lib.rs:300` | input with `j < spec.open.len()` true | impure ; partial: external read j |
| `B26` | str_eq spec guard | when `str_eq(spec.open[i], spec.open[j])` holds; caller receives `false` | `str_eq(spec.open[i], spec.open[j])` | `crates/kernel/form/src/lib.rs:301` | input with `str_eq(spec.open[i], spec.open[j])` true | impure ; partial: external read j |
| `B27` | i spec | when `i < spec.transitions.len()` holds; caller receives `false` | `i < spec.transitions.len()` | `crates/kernel/form/src/lib.rs:310` | input with `i < spec.transitions.len()` true | pure |
| `B28` | in_list spec guard | when `!in_list(spec.states, t.from) \|\| !in_list(spec.events, t.event) \|\| !in_list(spec.states, t.target) …` holds; caller receives `false` | `!in_list(spec.states, t.from)             \|\| !in_list(spec.events, t.event)             \|\| !in_list(spec.states, t.target)             \|\| in_list(spec.terminal, t.from)` | `crates/kernel/form/src/lib.rs:312` | input with `!in_list(spec.states, t.from) \|\| !in_list(spec.events, t.ev…` true | impure ; partial: external read t.event,t.from |
| `B29` | j spec | when `j < spec.transitions.len()` holds; caller receives `false` | `j < spec.transitions.len()` | `crates/kernel/form/src/lib.rs:320` | input with `j < spec.transitions.len()` true | pure |
| `B30` | str_eq t guard | when `str_eq(t.from, other.from) && str_eq(t.event, other.event)` holds; caller receives `false` | `str_eq(t.from, other.from) && str_eq(t.event, other.event)` | `crates/kernel/form/src/lib.rs:322` | input with `str_eq(t.from, other.from) && str_eq(t.event, other.event)` true | impure ; partial: external read t.event,t.from |
| `B31` | i spec | when `i < spec.states.len()` holds; caller receives `false` | `i < spec.states.len()` | `crates/kernel/form/src/lib.rs:332` | input with `i < spec.states.len()` true | pure |
| `B32` | in_list spec guard | when `!in_list(spec.terminal, state) && !in_list(spec.open, state)` holds; caller receives `false` | `!in_list(spec.terminal, state) && !in_list(spec.open, state)` | `crates/kernel/form/src/lib.rs:334` | input with `!in_list(spec.terminal, state) && !in_list(spec.open, state)` true | impure ; partial: helper in_list |
| `B33` | e spec | when `e < spec.events.len()` holds; caller receives `false` | `e < spec.events.len()` | `crates/kernel/form/src/lib.rs:336` | input with `e < spec.events.len()` true | pure |
| `B34` | t spec | when `t < spec.transitions.len()` holds; state updates: found = true | `t < spec.transitions.len()` | `crates/kernel/form/src/lib.rs:340` | input with `t < spec.transitions.len()` true | impure ; partial: external read t |
| `B35` | str_eq tr guard | when `str_eq(tr.from, state) && str_eq(tr.event, event)` holds; state updates: found = true | `str_eq(tr.from, state) && str_eq(tr.event, event)` | `crates/kernel/form/src/lib.rs:342` | input with `str_eq(tr.from, state) && str_eq(tr.event, event)` true | impure ; partial: external read tr.event,tr.from |
| `B36` | found guard | when `!found` holds; caller receives `false` | `!found` | `crates/kernel/form/src/lib.rs:348` | input with `!found` true | pure |
| `B37` | spec states guard | when `spec.states.len() > 128` holds; caller receives `false` | `spec.states.len() > 128` | `crates/kernel/form/src/lib.rs:357` | input with `spec.states.len() > 128` true | pure |
| `B38` | t spec | when `t < spec.transitions.len()` holds; state updates: reached[reached_count] = tr.target | `t < spec.transitions.len()` | `crates/kernel/form/src/lib.rs:366` | input with `t < spec.transitions.len()` true | pure |
| `B39` | in_prefix reached guard | when `in_prefix(&reached, reached_count, tr.from) && !in_prefix(&reached, reached_count, tr.target)` holds; state updates: reached[reached_count] = tr.target | `in_prefix(&reached, reached_count, tr.from)                 && !in_prefix(&reached, reached_count, tr.target)` | `crates/kernel/form/src/lib.rs:368` | input with `in_prefix(&reached, reached_count, tr.from) && !in_prefix(&…` true | impure ; partial: helper in_prefix |
| `B40` | changed guard | when `!changed` holds; takes this branch and continues with the branch result | `!changed` | `crates/kernel/form/src/lib.rs:377` | input with `!changed` true | pure |
| `B41` | i spec | when `i < spec.states.len()` holds; caller receives `false` | `i < spec.states.len()` | `crates/kernel/form/src/lib.rs:382` | input with `i < spec.states.len()` true | pure |
| `B42` | in_prefix reached guard | when `!in_prefix(&reached, reached_count, spec.states[i])` holds; caller receives `false` | `!in_prefix(&reached, reached_count, spec.states[i])` | `crates/kernel/form/src/lib.rs:383` | input with `!in_prefix(&reached, reached_count, spec.states[i])` true | impure ; partial: helper in_prefix |
| `B43` | states insert guard | when `!states.insert(*state)` holds; caller receives `Err(KernelError::TypeMismatch { subject: spec.name.to_string(), detail: format!("duplicate s…` | `!states.insert(*state)` | `crates/kernel/form/src/lib.rs:395` | input with `!states.insert(*state)` true | impure ; partial: external read state |
| `B44` | events insert guard | when `!events.insert(*event)` holds; caller receives `Err(KernelError::TypeMismatch { subject: spec.name.to_string(), detail: format!("duplicate e…` | `!events.insert(*event)` | `crates/kernel/form/src/lib.rs:404` | input with `!events.insert(*event)` true | impure ; partial: external read event |
| `B45` | states contains guard | when `!states.contains(spec.initial)` holds; caller receives `Err(KernelError::TypeMismatch { subject: spec.name.to_string(), detail: format!("unknown ini…` | `!states.contains(spec.initial)` | `crates/kernel/form/src/lib.rs:411` | input with `!states.contains(spec.initial)` true | pure |
| `B46` | states contains guard | when `!states.contains(state)` holds; caller receives `Err(KernelError::TypeMismatch { subject: spec.name.to_string(), detail: format!("unknown ter…` | `!states.contains(state)` | `crates/kernel/form/src/lib.rs:419` | input with `!states.contains(state)` true | impure ; partial: external read state |
| `B47` | terminal insert guard | when `!terminal.insert(*state)` holds; caller receives `Err(KernelError::TypeMismatch { subject: spec.name.to_string(), detail: format!("duplicate t…` | `!terminal.insert(*state)` | `crates/kernel/form/src/lib.rs:425` | input with `!terminal.insert(*state)` true | impure ; partial: external read state |
| `B48` | states contains guard | when `!states.contains(state)` holds; caller receives `Err(KernelError::TypeMismatch { subject: spec.name.to_string(), detail: format!("unknown ope…` | `!states.contains(state)` | `crates/kernel/form/src/lib.rs:434` | input with `!states.contains(state)` true | impure ; partial: external read state |
| `B49` | terminal contains guard | when `terminal.contains(state)` holds; caller receives `Err(KernelError::TypeMismatch { subject: spec.name.to_string(), detail: format!("terminal st…` | `terminal.contains(state)` | `crates/kernel/form/src/lib.rs:440` | input with `terminal.contains(state)` true | impure ; partial: external read state |
| `B50` | open insert guard | when `!open.insert(*state)` holds; caller receives `Err(KernelError::TypeMismatch { subject: spec.name.to_string(), detail: format!("duplicate o…` | `!open.insert(*state)` | `crates/kernel/form/src/lib.rs:446` | input with `!open.insert(*state)` true | impure ; partial: external read state |
| `B51` | kind guard | when `kind == "state"` holds; takes this branch and continues with the branch result | `kind == "state"` | `crates/kernel/form/src/lib.rs:456` | input with `kind == "state"` true | impure ; partial: external read kind |
| `B52` | fallback branch | when no earlier guard holds; takes this branch and continues with the branch result | `!(kind == "state")` | `crates/kernel/form/src/lib.rs:456` | input that matches none of the earlier predicates | impure ; partial: external read kind |
| `B53` | pool contains guard | when `!pool.contains(name)` holds; caller receives `Err(KernelError::TypeMismatch { subject: spec.name.to_string(), detail: format!("unknown {ki…` | `!pool.contains(name)` | `crates/kernel/form/src/lib.rs:457` | input with `!pool.contains(name)` true | impure ; partial: external read name |
| `B54` | states contains guard | when `!states.contains(transition.target)` holds; caller receives `Err(KernelError::TypeMismatch { subject: spec.name.to_string(), detail: format!("unknown tar…` | `!states.contains(transition.target)` | `crates/kernel/form/src/lib.rs:464` | input with `!states.contains(transition.target)` true | impure ; partial: external read transition.target |
| `B55` | terminal contains guard | when `terminal.contains(transition.from)` holds; caller receives `Err(KernelError::TypeMismatch { subject: spec.name.to_string(), detail: format!( "terminal s…` | `terminal.contains(transition.from)` | `crates/kernel/form/src/lib.rs:470` | input with `terminal.contains(transition.from)` true | impure ; partial: external read transition.from |
| `B56` | cells insert guard | when `!cells.insert((transition.from, transition.event))` holds; caller receives `Err(KernelError::DuplicateTarget { state: transition.from.to_string(), event: transition.eve…` | `!cells.insert((transition.from, transition.event))` | `crates/kernel/form/src/lib.rs:479` | input with `!cells.insert((transition.from, transition.event))` true | impure ; partial: external read transition.event,transition.from |
| `B57` | terminal contains guard | when `terminal.contains(state) \|\| open.contains(state)` holds; takes this branch and continues with the branch result | `terminal.contains(state) \|\| open.contains(state)` | `crates/kernel/form/src/lib.rs:487` | input with `terminal.contains(state) \|\| open.contains(state)` true | impure ; partial: external read state |
| `B58` | cells contains guard | when `!cells.contains(&(*state, *event))` holds; caller receives `Err(KernelError::MissingCell { state: state.to_string(), event: event.to_string(), })` | `!cells.contains(&(*state, *event))` | `crates/kernel/form/src/lib.rs:491` | input with `!cells.contains(&(*state, *event))` true | impure ; partial: external read event,state |
| `B59` | reached contains guard | when `reached.contains(transition.from) && reached.insert(transition.target)` holds; state updates: changed = true | `reached.contains(transition.from) && reached.insert(transition.target)` | `crates/kernel/form/src/lib.rs:504` | input with `reached.contains(transition.from) && reached.insert(transit…` true | impure ; partial: external read transition.from,transition.target |
| `B60` | changed guard | when `!changed` holds; takes this branch and continues with the branch result | `!changed` | `crates/kernel/form/src/lib.rs:508` | input with `!changed` true | pure |
| `B61` | reached contains guard | when `!reached.contains(state)` holds; caller receives `Err(KernelError::UnreachableState { state: (*state).to_string(), })` | `!reached.contains(state)` | `crates/kernel/form/src/lib.rs:513` | input with `!reached.contains(state)` true | impure ; partial: external read state |
| `B62` | Private arm | value matches `FieldVisibility::Public \| FieldVisibility::Private`; enters this arm and continues | `FieldVisibility::Public \| FieldVisibility::Private` | `crates/kernel/form/src/lib.rs:562` | a value like `FieldVisibility::Public \| FieldVisibility::Private` | impure ; partial: external read field.visibility |
| `B63` | field type_kind guard | when `field.type_kind != FieldTypeKind::Supported` holds; caller receives `Err(KernelError::TypeMismatch { subject: spec.name.to_string(), detail: format!( "field {} h…` | `field.type_kind != FieldTypeKind::Supported` | `crates/kernel/form/src/lib.rs:564` | input with `field.type_kind != FieldTypeKind::Supported` true | impure ; partial: external read field.type_kind |
| `B64` | names insert guard | when `!names.insert(field.name)` holds; caller receives `Err(KernelError::TypeMismatch { subject: spec.name.to_string(), detail: format!("duplicate f…` | `!names.insert(field.name)` | `crates/kernel/form/src/lib.rs:573` | input with `!names.insert(field.name)` true | impure ; partial: external read field.name |
| `B65` | str_eq source guard | when `str_eq(source, "pub")` holds; takes this branch and continues with the branch result | `str_eq(source, "pub")` | `crates/kernel/form/src/lib.rs:775` | input with `str_eq(source, "pub")` true | impure ; partial: helper str_eq |
| `B66` | fallback branch | when no earlier guard holds; takes this branch and continues with the branch result | `!(str_eq(source, "pub"))` | `crates/kernel/form/src/lib.rs:777` | input that matches none of the earlier predicates | impure ; partial: helper str_eq |

## Selection paths

```mermaid
flowchart TD
  E0(["form::fmt"])
  P1{"Self::MissingCell &#123; state, event &#125;<br/>crates/kernel/form/src/lib.rs:171"}
  B01["B01 MissingCell arm"]
  E0 --> P1
  P1 -- "yes" --> B01
  P2{"Self::UnreachableState &#123; state &#125;<br/>crates/kernel/form/src/lib.rs:174"}
  B02["B02 UnreachableState arm"]
  E0 --> P2
  P2 -- "yes" --> B02
  P3{"Self::DuplicateTarget &#123; state, event &#125;<br/>crates/kernel/form/src/lib.rs:175"}
  B03["B03 DuplicateTarget arm"]
  E0 --> P3
  P3 -- "yes" --> B03
  P4{"Self::TypeMismatch &#123; subject, detail &#125;<br/>crates/kernel/form/src/lib.rs:178"}
  B04["B04 TypeMismatch arm"]
  E0 --> P4
  P4 -- "yes" --> B04
```

```mermaid
flowchart TD
  E0(["form::str_eq"])
  P1{"a.len() != b.len()<br/>crates/kernel/form/src/lib.rs:212"}
  B05["B05 a len guard"]
  E0 --> P1
  P1 -- "yes" --> B05
  P2{"i &lt; a.len()<br/>crates/kernel/form/src/lib.rs:216"}
  B06["B06 i a"]
  E0 --> P2
  P2 -- "yes" --> B06
  P3{"a&#91;i&#93; != b&#91;i&#93;<br/>crates/kernel/form/src/lib.rs:217"}
  B07["B07 a i guard"]
  E0 --> P3
  P3 -- "yes" --> B07
```

```mermaid
flowchart TD
  E0(["form::in_list"])
  P1{"i &lt; list.len()<br/>crates/kernel/form/src/lib.rs:227"}
  B08["B08 i list"]
  E0 --> P1
  P1 -- "yes" --> B08
  P2{"str_eq(list&#91;i&#93;, value)<br/>crates/kernel/form/src/lib.rs:228"}
  B09["B09 str_eq list guard"]
  E0 --> P2
  P2 -- "yes" --> B09
```

```mermaid
flowchart TD
  E0(["form::in_prefix"])
  P1{"i &lt; len<br/>crates/kernel/form/src/lib.rs:238"}
  B10["B10 i len"]
  E0 --> P1
  P1 -- "yes" --> B10
  P2{"str_eq(list&#91;i&#93;, value)<br/>crates/kernel/form/src/lib.rs:239"}
  B11["B11 str_eq list guard"]
  E0 --> P2
  P2 -- "yes" --> B11
```

```mermaid
flowchart TD
  E0(["form::validate_machine_const"])
  P1{"i &lt; spec.states.len()<br/>crates/kernel/form/src/lib.rs:255"}
  B12["B12 i spec"]
  E0 --> P1
  P1 -- "yes" --> B12
  P2{"j &lt; spec.states.len()<br/>crates/kernel/form/src/lib.rs:257"}
  B13["B13 j spec"]
  E0 --> P2
  P2 -- "yes" --> B13
  P3{"str_eq(spec.states&#91;i&#93;, spec.states&#91;j&#93;)<br/>crates/kernel/form/src/lib.rs:258"}
  B14["B14 str_eq spec guard"]
  E0 --> P3
  P3 -- "yes" --> B14
  P4{"i &lt; spec.events.len()<br/>crates/kernel/form/src/lib.rs:266"}
  B15["B15 i spec"]
  E0 --> P4
  P4 -- "yes" --> B15
  P5{"j &lt; spec.events.len()<br/>crates/kernel/form/src/lib.rs:268"}
  B16["B16 j spec"]
  E0 --> P5
  P5 -- "yes" --> B16
  P6{"str_eq(spec.events&#91;i&#93;, spec.events&#91;j&#93;)<br/>crates/kernel/form/src/lib.rs:269"}
  B17["B17 str_eq spec guard"]
  E0 --> P6
  P6 -- "yes" --> B17
  P7{"!in_list(spec.states, spec.initial)<br/>crates/kernel/form/src/lib.rs:276"}
  B18["B18 in_list spec guard"]
  E0 --> P7
  P7 -- "yes" --> B18
  P8{"i &lt; spec.terminal.len()<br/>crates/kernel/form/src/lib.rs:281"}
  B19["B19 i spec"]
  E0 --> P8
  P8 -- "yes" --> B19
  P9{"!in_list(spec.states, spec.terminal&#91;i&#93;) &#124;&#124; in_list(spec.open, spec.terminal&#91;i&#93;)<br/>crates/kernel/form/src/lib.rs:282"}
  B20["B20 in_list spec guard"]
  E0 --> P9
  P9 -- "yes" --> B20
  P10{"j &lt; spec.terminal.len()<br/>crates/kernel/form/src/lib.rs:286"}
  B21["B21 j spec"]
  E0 --> P10
  P10 -- "yes" --> B21
  P11{"str_eq(spec.terminal&#91;i&#93;, spec.terminal&#91;j&#93;)<br/>crates/kernel/form/src/lib.rs:287"}
  B22["B22 str_eq spec guard"]
  E0 --> P11
  P11 -- "yes" --> B22
  P12{"i &lt; spec.open.len()<br/>crates/kernel/form/src/lib.rs:295"}
  B23["B23 i spec"]
  E0 --> P12
  P12 -- "yes" --> B23
  P13{"!in_list(spec.states, spec.open&#91;i&#93;) &#124;&#124; in_list(spec.terminal, spec.open&#91;i&#93;)<br/>crates/kernel/form/src/lib.rs:296"}
  B24["B24 in_list spec guard"]
  E0 --> P13
  P13 -- "yes" --> B24
  P14{"j &lt; spec.open.len()<br/>crates/kernel/form/src/lib.rs:300"}
  B25["B25 j spec"]
  E0 --> P14
  P14 -- "yes" --> B25
  P15{"str_eq(spec.open&#91;i&#93;, spec.open&#91;j&#93;)<br/>crates/kernel/form/src/lib.rs:301"}
  B26["B26 str_eq spec guard"]
  E0 --> P15
  P15 -- "yes" --> B26
  P16{"i &lt; spec.transitions.len()<br/>crates/kernel/form/src/lib.rs:310"}
  B27["B27 i spec"]
  E0 --> P16
  P16 -- "yes" --> B27
  P17{"!in_list(spec.states, t.from) &#124;&#124; !in_list(spec.events, t.event) &#124;&#124; !in_list(spec.states, t.target) &#124;&#124; in_list(spec.terminal, t.from)<br/>crates/kernel/form/src/lib.rs:312"}
  B28["B28 in_list spec guard"]
  E0 --> P17
  P17 -- "yes" --> B28
  P18{"j &lt; spec.transitions.len()<br/>crates/kernel/form/src/lib.rs:320"}
  B29["B29 j spec"]
  E0 --> P18
  P18 -- "yes" --> B29
  P19{"str_eq(t.from, other.from) &amp;&amp; str_eq(t.event, other.event)<br/>crates/kernel/form/src/lib.rs:322"}
  B30["B30 str_eq t guard"]
  E0 --> P19
  P19 -- "yes" --> B30
  P20{"i &lt; spec.states.len()<br/>crates/kernel/form/src/lib.rs:332"}
  B31["B31 i spec"]
  E0 --> P20
  P20 -- "yes" --> B31
  P21{"!in_list(spec.terminal, state) &amp;&amp; !in_list(spec.open, state)<br/>crates/kernel/form/src/lib.rs:334"}
  B32["B32 in_list spec guard"]
  E0 --> P21
  P21 -- "yes" --> B32
  P22{"e &lt; spec.events.len()<br/>crates/kernel/form/src/lib.rs:336"}
  B33["B33 e spec"]
  E0 --> P22
  P22 -- "yes" --> B33
  P23{"t &lt; spec.transitions.len()<br/>crates/kernel/form/src/lib.rs:340"}
  B34["B34 t spec"]
  E0 --> P23
  P23 -- "yes" --> B34
  P24{"str_eq(tr.from, state) &amp;&amp; str_eq(tr.event, event)<br/>crates/kernel/form/src/lib.rs:342"}
  B35["B35 str_eq tr guard"]
  E0 --> P24
  P24 -- "yes" --> B35
  P25{"!found<br/>crates/kernel/form/src/lib.rs:348"}
  B36["B36 found guard"]
  E0 --> P25
  P25 -- "yes" --> B36
  P26{"spec.states.len() &gt; 128<br/>crates/kernel/form/src/lib.rs:357"}
  B37["B37 spec states guard"]
  E0 --> P26
  P26 -- "yes" --> B37
  P27{"t &lt; spec.transitions.len()<br/>crates/kernel/form/src/lib.rs:366"}
  B38["B38 t spec"]
  E0 --> P27
  P27 -- "yes" --> B38
  P28{"in_prefix(&amp;reached, reached_count, tr.from) &amp;&amp; !in_prefix(&amp;reached, reached_count, tr.target)<br/>crates/kernel/form/src/lib.rs:368"}
  B39["B39 in_prefix reached guard"]
  E0 --> P28
  P28 -- "yes" --> B39
  P29{"!changed<br/>crates/kernel/form/src/lib.rs:377"}
  B40["B40 changed guard"]
  E0 --> P29
  P29 -- "yes" --> B40
  P30{"i &lt; spec.states.len()<br/>crates/kernel/form/src/lib.rs:382"}
  B41["B41 i spec"]
  E0 --> P30
  P30 -- "yes" --> B41
  P31{"!in_prefix(&amp;reached, reached_count, spec.states&#91;i&#93;)<br/>crates/kernel/form/src/lib.rs:383"}
  B42["B42 in_prefix reached guard"]
  E0 --> P31
  P31 -- "yes" --> B42
```

```mermaid
flowchart TD
  E0(["form::validate_machine"])
  P1{"!states.insert(*state)<br/>crates/kernel/form/src/lib.rs:395"}
  B43["B43 states insert guard"]
  E0 --> P1
  P1 -- "yes" --> B43
  P2{"!events.insert(*event)<br/>crates/kernel/form/src/lib.rs:404"}
  B44["B44 events insert guard"]
  E0 --> P2
  P2 -- "yes" --> B44
  P3{"!states.contains(spec.initial)<br/>crates/kernel/form/src/lib.rs:411"}
  B45["B45 states contains guard"]
  E0 --> P3
  P3 -- "yes" --> B45
  P4{"!states.contains(state)<br/>crates/kernel/form/src/lib.rs:419"}
  B46["B46 states contains guard"]
  E0 --> P4
  P4 -- "yes" --> B46
  P5{"!terminal.insert(*state)<br/>crates/kernel/form/src/lib.rs:425"}
  B47["B47 terminal insert guard"]
  E0 --> P5
  P5 -- "yes" --> B47
  P6{"!states.contains(state)<br/>crates/kernel/form/src/lib.rs:434"}
  B48["B48 states contains guard"]
  E0 --> P6
  P6 -- "yes" --> B48
  P7{"terminal.contains(state)<br/>crates/kernel/form/src/lib.rs:440"}
  B49["B49 terminal contains guard"]
  E0 --> P7
  P7 -- "yes" --> B49
  P8{"!open.insert(*state)<br/>crates/kernel/form/src/lib.rs:446"}
  B50["B50 open insert guard"]
  E0 --> P8
  P8 -- "yes" --> B50
  P9{"kind == &quot;state&quot;<br/>crates/kernel/form/src/lib.rs:456"}
  B51["B51 kind guard"]
  E0 --> P9
  P9 -- "yes" --> B51
  P10{"!(kind == &quot;state&quot;)<br/>crates/kernel/form/src/lib.rs:456"}
  B52["B52 fallback branch"]
  E0 --> P10
  P10 -- "yes" --> B52
  P11{"!pool.contains(name)<br/>crates/kernel/form/src/lib.rs:457"}
  B53["B53 pool contains guard"]
  E0 --> P11
  P11 -- "yes" --> B53
  P12{"!states.contains(transition.target)<br/>crates/kernel/form/src/lib.rs:464"}
  B54["B54 states contains guard"]
  E0 --> P12
  P12 -- "yes" --> B54
  P13{"terminal.contains(transition.from)<br/>crates/kernel/form/src/lib.rs:470"}
  B55["B55 terminal contains guard"]
  E0 --> P13
  P13 -- "yes" --> B55
  P14{"!cells.insert((transition.from, transition.event))<br/>crates/kernel/form/src/lib.rs:479"}
  B56["B56 cells insert guard"]
  E0 --> P14
  P14 -- "yes" --> B56
  P15{"terminal.contains(state) &#124;&#124; open.contains(state)<br/>crates/kernel/form/src/lib.rs:487"}
  B57["B57 terminal contains guard"]
  E0 --> P15
  P15 -- "yes" --> B57
  P16{"!cells.contains(&amp;(*state, *event))<br/>crates/kernel/form/src/lib.rs:491"}
  B58["B58 cells contains guard"]
  E0 --> P16
  P16 -- "yes" --> B58
  P17{"reached.contains(transition.from) &amp;&amp; reached.insert(transition.target)<br/>crates/kernel/form/src/lib.rs:504"}
  B59["B59 reached contains guard"]
  E0 --> P17
  P17 -- "yes" --> B59
  P18{"!changed<br/>crates/kernel/form/src/lib.rs:508"}
  B60["B60 changed guard"]
  E0 --> P18
  P18 -- "yes" --> B60
  P19{"!reached.contains(state)<br/>crates/kernel/form/src/lib.rs:513"}
  B61["B61 reached contains guard"]
  E0 --> P19
  P19 -- "yes" --> B61
```

```mermaid
flowchart TD
  E0(["form::validate_data"])
  P1{"FieldVisibility::Public &#124; FieldVisibility::Private<br/>crates/kernel/form/src/lib.rs:562"}
  B62["B62 Private arm"]
  E0 --> P1
  P1 -- "yes" --> B62
  P2{"field.type_kind != FieldTypeKind::Supported<br/>crates/kernel/form/src/lib.rs:564"}
  B63["B63 field type_kind guard"]
  E0 --> P2
  P2 -- "yes" --> B63
  P3{"!names.insert(field.name)<br/>crates/kernel/form/src/lib.rs:573"}
  B64["B64 names insert guard"]
  E0 --> P3
  P3 -- "yes" --> B64
```

```mermaid
flowchart TD
  E0(["form::field_visibility"])
  P1{"str_eq(source, &quot;pub&quot;)<br/>crates/kernel/form/src/lib.rs:775"}
  B65["B65 str_eq source guard"]
  E0 --> P1
  P1 -- "yes" --> B65
  P2{"!(str_eq(source, &quot;pub&quot;))<br/>crates/kernel/form/src/lib.rs:777"}
  B66["B66 fallback branch"]
  E0 --> P2
  P2 -- "yes" --> B66
```

<!-- branch-map: {"version":1,"mode":"1557a0fceca23b2a5aec593a","ignored":[],"rows":{"B01":["bc0a493115aedaf8e97c7cd0","9014247577dde6fa7804ca43"],"B02":["bc0a493115aedaf8e97c7cd0","546692bee0d16b822d5df8e5"],"B03":["bc0a493115aedaf8e97c7cd0","f558ffc3367c464065c17926"],"B04":["bc0a493115aedaf8e97c7cd0","1f471916d0f8de738e468b69"],"B05":["7a140d3ff67352ce6bdf6c31","a40e521154196619fcc6e648"],"B06":["6bc94c2aa1d9cd5360bfb8a9","3e41b173716770b9a67c40c7"],"B07":["7a140d3ff67352ce6bdf6c31","a85924cd670eb139721b973d"],"B08":["767faf61b1210382fe750e6a","57fc09046f6ddbb7d9fa1273"],"B09":["c2ce86c529cd0472e4fc4647","c998af18dcd5f9aa8e831d3b"],"B10":["cec22ce00445d079466da360","bcb7c81a50690f7bd037e1cf"],"B11":["19c82d38310659612c863d0e","4fe7f794e67b5e4cd33d8e28"],"B12":["b544957282368a5fcc6ede3f","49fcfaac7ba8245b0f11b9ee"],"B13":["b544957282368a5fcc6ede3f","035681768db5f75f5642402a"],"B14":["c924542006a6c0752f34023f","3cfdee4e5dc9fa81b8264b73"],"B15":["b544957282368a5fcc6ede3f","26aad2423912b2786f088096"],"B16":["b544957282368a5fcc6ede3f","01eb105eec62b77bb6fea338"],"B17":["c924542006a6c0752f34023f","d03f31312e14dadc7b170c29"],"B18":["c924542006a6c0752f34023f","7e7f315bc0b5dd542630d9a2"],"B19":["b544957282368a5fcc6ede3f","6ba6246d824723b8fadd9b4e"],"B20":["c924542006a6c0752f34023f","52bcf26b4da802e4cd7dc8b8"],"B21":["b544957282368a5fcc6ede3f","66a2d4058fa42249f16f5068"],"B22":["c924542006a6c0752f34023f","04bc44fcd0533a01d71d4461"],"B23":["b544957282368a5fcc6ede3f","55dfdd3f83d5c7e18f1c362e"],"B24":["c924542006a6c0752f34023f","7b76be08f3bb2b54afc6ede6"],"B25":["b544957282368a5fcc6ede3f","248f5ec1ebb3c1dfadb86184"],"B26":["c924542006a6c0752f34023f","e22ca0085d91f3ccfadeb2a6"],"B27":["b544957282368a5fcc6ede3f","32fc4ad47823a8c58fde5347"],"B28":["c924542006a6c0752f34023f","19c68d65d77b4d8491393460"],"B29":["b544957282368a5fcc6ede3f","d60a2583bffd89c6591c1359"],"B30":["c924542006a6c0752f34023f","771c15f347825e4067247d57"],"B31":["b544957282368a5fcc6ede3f","885f27eb5ed047533426e6b8"],"B32":["c924542006a6c0752f34023f","907b553d0fb0e56ccd47a981"],"B33":["b544957282368a5fcc6ede3f","12e1c621e3e74b95c6d06eed"],"B34":["b544957282368a5fcc6ede3f","f285efc1468e17fde8315da6"],"B35":["c924542006a6c0752f34023f","d3c1c96b39decc77904a9ff2"],"B36":["c924542006a6c0752f34023f","364c291a083d2ea40d940914"],"B37":["c924542006a6c0752f34023f","57b0ea86bca6af3a271cdf43"],"B38":["b544957282368a5fcc6ede3f","497d9a9162da3f98cdc0d48b"],"B39":["c924542006a6c0752f34023f","cff2d9e3d487ebad03191fc7"],"B40":["c924542006a6c0752f34023f","5c50420e260950a039192984"],"B41":["b544957282368a5fcc6ede3f","0fa8fa854fc92c7bfc0f24bf"],"B42":["c924542006a6c0752f34023f","ba5b94bd2cfbb7231ef662d7"],"B43":["40295baa6faaf34acf2e74ba","6b5f2f998e7899d31e6db4bb"],"B44":["40295baa6faaf34acf2e74ba","c45465b78dad9f2607b9adef"],"B45":["40295baa6faaf34acf2e74ba","c1458d67fd932a743b7cc9ab"],"B46":["40295baa6faaf34acf2e74ba","30a4cdbd48d891ddc339e224"],"B47":["40295baa6faaf34acf2e74ba","f30939c9e9f7f3bc72349f2b"],"B48":["40295baa6faaf34acf2e74ba","80e43fd386e517843a6beaa6"],"B49":["40295baa6faaf34acf2e74ba","7e89e44044f61f735621c849"],"B50":["40295baa6faaf34acf2e74ba","2b26b7412751693a2e7fdff5"],"B51":["40295baa6faaf34acf2e74ba","453cc13e5dcfcccbccc88a29"],"B52":["8316659ccfe930482bd1b6f4","81b20deb6df05cfbfb180721"],"B53":["40295baa6faaf34acf2e74ba","531c7600aeb2e17de05af8d0"],"B54":["40295baa6faaf34acf2e74ba","c68c1d57ab02b0b20f9b605a"],"B55":["40295baa6faaf34acf2e74ba","8abac6bbae5d064851cbd840"],"B56":["40295baa6faaf34acf2e74ba","a9bab0c3628b557b68f65894"],"B57":["40295baa6faaf34acf2e74ba","76677c063992ec5a5443f7a2"],"B58":["40295baa6faaf34acf2e74ba","b399f2a5c36f84f4bdd521b3"],"B59":["40295baa6faaf34acf2e74ba","b40060a41bd5177cf66a743c"],"B60":["40295baa6faaf34acf2e74ba","5c50420e260950a039192984"],"B61":["40295baa6faaf34acf2e74ba","060192b2ded8fe4217791545"],"B62":["bb67ce309cd29dca66c6f724","9ab5ca788380dd6b1acff649"],"B63":["89831322c71c91367bcce68b","52e588ab0b14899647a94d4c"],"B64":["89831322c71c91367bcce68b","d17ffcb2f5542b62eb94cd7f"],"B65":["1f39828450af3a815d56fd22","f31c65168b3dda450aa01eae"],"B66":["ad162f9710821df4ba662b69","34449f692fcc095d27a7f258"]}} -->
<!-- generated: 3cbaca444ece0ea7c6f96d0691fc12ff3de83b0b @ 2026-12-26 -->
<!-- study:end -->
