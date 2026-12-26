# position-reconcile

`kamino-agent-component-position-reconcile` owns position ownership, deduplication, conflicts, field catalog mapping, and the reconciliation task state machine; it does no I/O. It depends on `kernel`, `data`, and `task-contract`.

## Entries and contracts

- The `reconcile` module exposes the reconciliation task machine/session (`ReconcileSession`, `advance_stage`, `map_fields`, `run_to_terminal`); the state machine is in `src/reconcile/session.rs`.
- Field contracts and gaps: `validate_field_catalog`, `validate_field_contract`, `validate_observation_against_catalog`, `field_requirement_from_contract`, `missing_reason_issue_code`.
- Internal helper and label-mapping rows have been pruned; only observable reconciliation/rejection/gap results are retained.

<!-- study:begin -->

## Branches

| id | branch | behaviour (observable) | trigger (citation) | site | example | notes |
| --- | --- | --- | --- | --- | --- | --- |
| `B01` | Completed arm | value matches `ProcessResult::Completed(result)`; arm yields `result` | `ProcessResult::Completed(result)` | `crates/components/position-reconcile/src/reconcile/mod.rs:70` | a value like `ProcessResult::Completed(result)` | impure ; partial: helper reconcile_task |
| `B02` | Failed arm | value matches `ProcessResult::Refused(_) \| ProcessResult::Unavailable(_) \| ProcessResult::Failed(_)`; panics via unreachable | `ProcessResult::Refused(_) \| ProcessResult::Unavailable(_) \| ProcessResult::Failed(_)` | `crates/components/position-reconcile/src/reconcile/mod.rs:71` | a value like `ProcessResult::Refused(_) \| ProcessResult::Unavailable(_) \|…` | impure ; partial: helper reconcile_task |
| `B45` | catalog page_version guard | when `catalog.page_version != map.page_version` holds; takes this branch and continues with the branch result | `catalog.page_version != map.page_version` | `crates/components/position-reconcile/src/reconcile/mod.rs:223` | input with `catalog.page_version != map.page_version` true | pure |
| `B46` | field verification guard | when `field.verification.status == "pending" && catalog.pending_for(&field.id).is_none()` holds; takes this branch and continues with the branch result | `field.verification.status == "pending" && catalog.pending_for(&field.id).is_none()` | `crates/components/position-reconcile/src/reconcile/mod.rs:238` | input with `field.verification.status == "pending" && catalog.pending_f…` true | impure ; partial: external read field.id,field.verification.status |
| `B47` | missing value | when `let Some(mapping) = map .sections .iter() .find(\|entry\| entry.portfolio_section == sectio…` does not match; takes this branch and continues with the branch result | `let Some(mapping) = map             .sections             .iter()             .find(\|entry\| entry.portfolio_section == section.as_str()) else` | `crates/components/position-reconcile/src/reconcile/mod.rs:253` | input missing `let Some(mapping) = map .sections .iter() .find(\|entry\| ent…` | impure ; partial: helper closure_expression |
| `B48` | page_group_from_str mapping guard | when `page_group_from_str(&mapping.page_group).is_none()` holds; takes this branch and continues with the branch result | `page_group_from_str(&mapping.page_group).is_none()` | `crates/components/position-reconcile/src/reconcile/mod.rs:271` | input with `page_group_from_str(&mapping.page_group).is_none()` true | impure ; partial: external read mapping.page_group |
| `B49` | is_known_catalog_unit field guard | when `!is_known_catalog_unit(&field.unit)` holds; takes this branch and continues with the branch result | `!is_known_catalog_unit(&field.unit)` | `crates/components/position-reconcile/src/reconcile/mod.rs:296` | input with `!is_known_catalog_unit(&field.unit)` true | impure ; partial: helper is_known_catalog_unit |
| `B50` | is_known_source_kind field guard | when `!is_known_source_kind(&field.source.kind)` holds; takes this branch and continues with the branch result | `!is_known_source_kind(&field.source.kind)` | `crates/components/position-reconcile/src/reconcile/mod.rs:305` | input with `!is_known_source_kind(&field.source.kind)` true | impure ; partial: helper is_known_source_kind |
| `B51` | is_known_catalog_group field guard | when `!is_known_catalog_group(&field.group)` holds; takes this branch and continues with the branch result | `!is_known_catalog_group(&field.group)` | `crates/components/position-reconcile/src/reconcile/mod.rs:317` | input with `!is_known_catalog_group(&field.group)` true | impure ; partial: helper is_known_catalog_group |
| `B52` | attributed observation guard | when `attributed(&observation.key, &dataset.target)` holds; takes this branch and continues with the branch result | `attributed(&observation.key, &dataset.target)` | `crates/components/position-reconcile/src/reconcile/mod.rs:339` | input with `attributed(&observation.key, &dataset.target)` true | impure ; partial: external read observation.key |
| `B53` | attributed observation guard | when `attributed(&observation.key, &dataset.target) && !dataset.observations.contains(observation)` holds; state updates: offset += 1 | `attributed(&observation.key, &dataset.target)                 && !dataset.observations.contains(observation)` | `crates/components/position-reconcile/src/reconcile/mod.rs:346` | input with `attributed(&observation.key, &dataset.target) && !dataset.o…` true | impure ; partial: external read observation,observation.key |
| `B115` | None arm | value matches `None`; enters this arm and continues | `None` | `crates/components/position-reconcile/src/reconcile/mod.rs:613` | a value like `None` | pure |
| `B116` | Some arm | value matches `Some(contract)`; enters this arm and continues | `Some(contract)` | `crates/components/position-reconcile/src/reconcile/mod.rs:616` | a value like `Some(contract)` | pure |
| `B117` | contract verification guard | when `contract.verification.status == "pending" \|\| catalog.pending_for(&contract.id).is_some()` holds; takes this branch and continues with the branch result | `contract.verification.status == "pending"                 \|\| catalog.pending_for(&contract.id).is_some()` | `crates/components/position-reconcile/src/reconcile/mod.rs:617` | input with `contract.verification.status == "pending" \|\| catalog.pendin…` true | impure ; partial: external read contract.id,contract.verification.status |
| `B118` | unit_matches_catalog observation guard | when `!unit_matches_catalog(&observation.unit, &contract.unit)` holds; takes this branch and continues with the branch result | `!unit_matches_catalog(&observation.unit, &contract.unit)` | `crates/components/position-reconcile/src/reconcile/mod.rs:634` | input with `!unit_matches_catalog(&observation.unit, &contract.unit)` true | impure ; partial: external read contract.unit |
| `B119` | ObservationValue Missing guard | when `let ObservationValue::Missing(reason) = &observation.value && let Some(code) = missing_reason_issue…` holds; takes this branch and continues with the branch result | `let ObservationValue::Missing(reason) = &observation.value         && let Some(code) = missing_reason_issue_code(*reason)         && !issues.iter().any(\|issue\| issue.code == code)` | `crates/components/position-reconcile/src/reconcile/mod.rs:652` | input with `let ObservationValue::Missing(reason) = &observation.value …` true | impure ; partial: helper closure_expression |
| `B144` | partition partitions guard | when `let Some(partition) = partitions.iter_mut().find(\|partition\| { partition[0].value == observation.va…` holds; takes this branch and continues with the branch result | `let Some(partition) = partitions.iter_mut().find(\|partition\| {                 partition[0].value == observation.value && partition[0].unit == observation.unit             })` | `crates/components/position-reconcile/src/reconcile/mod.rs:926` | input with `let Some(partition) = partitions.iter_mut().find(\|partition…` true | impure ; partial: helper closure_expression |
| `B145` | fallback branch | when no earlier guard holds; takes this branch and continues with the branch result | `!(let Some(partition) = partitions.iter_mut().find(\|partition\| {                 partition[0].value == observation.value && partition[0].unit == observation.unit             }))` | `crates/components/position-reconcile/src/reconcile/mod.rs:930` | input that matches none of the earlier predicates | impure ; partial: helper closure_expression |
| `B146` | field_is_pending field guard | when `!field_is_pending(&field)` holds; takes this branch and continues with the branch result | `!field_is_pending(&field)` | `crates/components/position-reconcile/src/reconcile/mod.rs:939` | input with `!field_is_pending(&field)` true | impure ; partial: external read field |
| `B147` | values_conflict merged guard | when `values_conflict(&merged[i], &merged[j])` holds; takes this branch and continues with the branch result | `values_conflict(&merged[i], &merged[j])` | `crates/components/position-reconcile/src/reconcile/mod.rs:942` | input with `values_conflict(&merged[i], &merged[j])` true | impure ; partial: external read i,j |
| `B149` | "portfolio api" arm | value matches `"portfolio_api"`; arm yields `SourceOrigin::PortfolioApi, "klend_program" => SourceOrigin::KlendProgram, "metrics_api" => SourceO…` | `"portfolio_api"` | `crates/components/position-reconcile/src/reconcile/requirements.rs:11` | a value like `"portfolio_api"` | pure |
| `B150` | "klend program" arm | value matches `"klend_program"`; arm yields `SourceOrigin::KlendProgram, "metrics_api" => SourceOrigin::MetricsApi, "local_settings" => SourceOr…` | `"klend_program"` | `crates/components/position-reconcile/src/reconcile/requirements.rs:12` | a value like `"klend_program"` | pure |
| `B151` | "metrics api" arm | value matches `"metrics_api"`; arm yields `SourceOrigin::MetricsApi, "local_settings" => SourceOrigin::LocalSettings, "host_clock" => SourceOr…` | `"metrics_api"` | `crates/components/position-reconcile/src/reconcile/requirements.rs:13` | a value like `"metrics_api"` | pure |
| `B152` | "local settings" arm | value matches `"local_settings"`; arm yields `SourceOrigin::LocalSettings, "host_clock" => SourceOrigin::HostClock, "evidence_reduction" => Sourc…` | `"local_settings"` | `crates/components/position-reconcile/src/reconcile/requirements.rs:14` | a value like `"local_settings"` | pure |
| `B153` | "host clock" arm | value matches `"host_clock"`; arm yields `SourceOrigin::HostClock, "evidence_reduction" => SourceOrigin::EvidenceReduction` | `"host_clock"` | `crates/components/position-reconcile/src/reconcile/requirements.rs:15` | a value like `"host_clock"` | pure |
| `B154` | "evidence reduction" arm | value matches `"evidence_reduction"`; arm yields `SourceOrigin::EvidenceReduction` | `"evidence_reduction"` | `crates/components/position-reconcile/src/reconcile/requirements.rs:16` | a value like `"evidence_reduction"` | pure |
| `B155` | default arm | value matches `_`; arm yields `SourceOrigin::Contract, }; let requires_metrics = matches!( contract.source.kind.as_str()` | `_` | `crates/components/position-reconcile/src/reconcile/requirements.rs:17` | a value like `_` | pure |
| `B156` | contract verification guard | when `contract.verification.status == "pending"` holds; takes this branch and continues with the branch result | `contract.verification.status == "pending"` | `crates/components/position-reconcile/src/reconcile/requirements.rs:35` | input with `contract.verification.status == "pending"` true | pure |
| `B157` | fallback branch | when no earlier guard holds; takes this branch and continues with the branch result | `!(contract.verification.status == "pending")` | `crates/components/position-reconcile/src/reconcile/requirements.rs:37` | input that matches none of the earlier predicates | pure |
| `B158` | Reconciled arm | value matches `ReconcileTerminal::Reconciled(_)`; arm yields `"Reconciled"` | `ReconcileTerminal::Reconciled(_)` | `crates/components/position-reconcile/src/reconcile/session.rs:35` | a value like `ReconcileTerminal::Reconciled(_)` | state |
| `B159` | ReconciledWithGaps arm | value matches `ReconcileTerminal::ReconciledWithGaps(_)`; arm yields `"ReconciledWithGaps", } }` | `ReconcileTerminal::ReconciledWithGaps(_)` | `crates/components/position-reconcile/src/reconcile/session.rs:36` | a value like `ReconcileTerminal::ReconciledWithGaps(_)` | state |
| `B160` | ReconciledWithGaps arm | value matches `ReconcileTerminal::Reconciled(positions) \| ReconcileTerminal::ReconciledWithGaps(position…`; arm yields `positions, } }` | `ReconcileTerminal::Reconciled(positions)             \| ReconcileTerminal::ReconciledWithGaps(positions)` | `crates/components/position-reconcile/src/reconcile/session.rs:43` | a value like `ReconcileTerminal::Reconciled(positions) \| ReconcileTermina…` | state |
| `B161` | ReconciledWithGaps arm | value matches `ReconcileTerminal::Reconciled(positions) \| ReconcileTerminal::ReconciledWithGaps(position…`; arm yields `positions, } }` | `ReconcileTerminal::Reconciled(positions)             \| ReconcileTerminal::ReconciledWithGaps(positions)` | `crates/components/position-reconcile/src/reconcile/session.rs:51` | a value like `ReconcileTerminal::Reconciled(positions) \| ReconcileTermina…` | state |
| `B162` | terminal is_none | when `self.terminal.is_none()` holds; takes this branch and continues with the branch result | `self.terminal.is_none()` | `crates/components/position-reconcile/src/reconcile/session.rs:138` | input with `self.terminal.is_none()` true | state |
| `B163` | Some arm | value matches `Some(terminal)`; arm yields `ProcessResult::Completed(terminal.into_positions())` | `Some(terminal)` | `crates/components/position-reconcile/src/reconcile/session.rs:149` | a value like `Some(terminal)` | state |
| `B164` | None arm | value matches `None`; arm yields `unreachable!("reconcile session did not reach a terminal state"), } }` | `None` | `crates/components/position-reconcile/src/reconcile/session.rs:150` | a value like `None` | state |
| `B165` | missing value | when `let Some(to) = from.step(event) else` does not match; panics via unreachable | `let Some(to) = from.step(event) else` | `crates/components/position-reconcile/src/reconcile/session.rs:156` | input missing `let Some(to) = from.step(event) else` | impure ; partial: helper step |
| `B166` | Receive arm | value matches `State::Receive`; arm yields `self.advance(Event::Received)` | `State::Receive` | `crates/components/position-reconcile/src/reconcile/session.rs:167` | a value like `State::Receive` | state |
| `B167` | Attribute arm | value matches `State::Attribute`; enters this arm and continues | `State::Attribute` | `crates/components/position-reconcile/src/reconcile/session.rs:168` | a value like `State::Attribute` | state |
| `B168` | Deduplicate arm | value matches `State::Deduplicate`; enters this arm and continues | `State::Deduplicate` | `crates/components/position-reconcile/src/reconcile/session.rs:172` | a value like `State::Deduplicate` | state |
| `B169` | MapFields arm | value matches `State::MapFields`; enters this arm and continues | `State::MapFields` | `crates/components/position-reconcile/src/reconcile/session.rs:176` | a value like `State::MapFields` | state |
| `B170` | Seal arm | value matches `State::Seal`; arm yields `self.seal()` | `State::Seal` | `crates/components/position-reconcile/src/reconcile/session.rs:180` | a value like `State::Seal` | state |
| `B171` | ReconciledWithGaps arm | value matches `State::Reconciled \| State::ReconciledWithGaps`; enters this arm and continues | `State::Reconciled \| State::ReconciledWithGaps` | `crates/components/position-reconcile/src/reconcile/session.rs:181` | a value like `State::Reconciled \| State::ReconciledWithGaps` | state |
| `B172` | has_unique_key observation guard | when `!has_unique_key(&observation.key)` holds; state updates: observation.key = synthetic | `!has_unique_key(&observation.key)` | `crates/components/position-reconcile/src/reconcile/session.rs:193` | input with `!has_unique_key(&observation.key)` true | impure ; partial: external read observation.key |
| `B173` | is_underlying_borrow observation guard | when `is_underlying_borrow(&observation)` holds; takes this branch and continues with the branch result | `is_underlying_borrow(&observation)` | `crates/components/position-reconcile/src/reconcile/session.rs:213` | input with `is_underlying_borrow(&observation)` true | impure ; partial: external read observation |
| `B174` | deduplicated raw_missing_keys guard | when `!deduplicated.raw_missing_keys.contains(&key) && (matches!(key.subject, PositionSubject::UnknownPro…` holds; takes this branch and continues with the branch result | `!deduplicated.raw_missing_keys.contains(&key)                 && (matches!(key.subject, PositionSubject::UnknownProduct(_))                     \|\| key.kind == EquityKind::Unknown)` | `crates/components/position-reconcile/src/reconcile/session.rs:298` | input with `!deduplicated.raw_missing_keys.contains(&key) && (matches!(…` true | impure ; partial: external read key,key.kind |
| `B175` | PositionSubject WithdrawTicket guard | when `let PositionSubject::WithdrawTicket(ticket) = &key.subject` holds; state updates: unlinked = true | `let PositionSubject::WithdrawTicket(ticket) = &key.subject` | `crates/components/position-reconcile/src/reconcile/session.rs:315` | input with `let PositionSubject::WithdrawTicket(ticket) = &key.subject` true | impure ; partial: external read key.subject |
| `B176` | observation field guard | when `observation.field == FieldId::new("withdraw_ticket.vault_or_unlinked") && matches!(&observation.val…` holds; state updates: unlinked = true | `observation.field == FieldId::new("withdraw_ticket.vault_or_unlinked")                         && matches!(&observation.value, ObservationValue::Text(text) if text.eq_ignore_ascii_case("unlinked"))` | `crates/components/position-reconcile/src/reconcile/session.rs:320` | input with `observation.field == FieldId::new("withdraw_ticket.vault_or…` true | impure ; partial: external read observation.field |
| `B177` | observation field guard | when `observation.field == FieldId::new("withdraw_ticket.invalid_flag") && matches!(&observation.value, O…` holds; state updates: expired = true | `observation.field == FieldId::new("withdraw_ticket.invalid_flag")                         && matches!(&observation.value, ObservationValue::Boolean(true))` | `crates/components/position-reconcile/src/reconcile/session.rs:325` | input with `observation.field == FieldId::new("withdraw_ticket.invalid_…` true | impure ; partial: external read observation.field |
| `B178` | unlinked guard | when `unlinked` holds; takes this branch and continues with the branch result | `unlinked` | `crates/components/position-reconcile/src/reconcile/session.rs:331` | input with `unlinked` true | pure |
| `B179` | expired guard | when `expired` holds; takes this branch and continues with the branch result | `expired` | `crates/components/position-reconcile/src/reconcile/session.rs:341` | input with `expired` true | pure |
| `B180` | already_reported guard | when `!already_reported` holds; takes this branch and continues with the branch result | `!already_reported` | `crates/components/position-reconcile/src/reconcile/session.rs:386` | input with `!already_reported` true | pure |
| `B181` | clean guard | when `clean` holds; state updates: self.terminal = Some(ReconcileTerminal::Reconciled(result)) | `clean` | `crates/components/position-reconcile/src/reconcile/session.rs:454` | input with `clean` true | pure |
| `B182` | fallback branch | when no earlier guard holds; state updates: self.terminal = Some(ReconcileTerminal::ReconciledWithGaps(result)) | `!(clean)` | `crates/components/position-reconcile/src/reconcile/session.rs:457` | input that matches none of the earlier predicates | pure |

## Selection paths

```mermaid
flowchart TD
  E0(["position-reconcile::reconcile"])
  P1{"ProcessResult::Completed(result)<br/>crates/components/position-reconcile/src/reconcile/mod.rs:70"}
  B01["B01 Completed arm"]
  E0 --> P1
  P1 -- "yes" --> B01
  P2{"ProcessResult::Refused(_) &#124; ProcessResult::Unavailable(_) &#124; ProcessResult::Failed(_)<br/>crates/components/position-reconcile/src/reconcile/mod.rs:71"}
  B02["B02 Failed arm"]
  E0 --> P2
  P2 -- "yes" --> B02
```

```mermaid
flowchart TD
  E0(["position-reconcile::validate_field_catalog"])
  P1{"catalog.page_version != map.page_version<br/>crates/components/position-reconcile/src/reconcile/mod.rs:223"}
  B45["B45 catalog page_version guard"]
  E0 --> P1
  P1 -- "yes" --> B45
  P2{"field.verification.status == &quot;pending&quot; &amp;&amp; catalog.pending_for(&amp;field.id).is_none()<br/>crates/components/position-reconcile/src/reconcile/mod.rs:238"}
  B46["B46 field verification guard"]
  E0 --> P2
  P2 -- "yes" --> B46
  P3{"let Some(mapping) = map .sections .iter() .find(&#124;entry&#124; entry.portfolio_section == section.as_str()) else<br/>crates/components/position-reconcile/src/reconcile/mod.rs:253"}
  B47["B47 missing value"]
  E0 --> P3
  P3 -- "yes" --> B47
  P4{"page_group_from_str(&amp;mapping.page_group).is_none()<br/>crates/components/position-reconcile/src/reconcile/mod.rs:271"}
  B48["B48 page_group_from_str mapping guard"]
  E0 --> P4
  P4 -- "yes" --> B48
```

```mermaid
flowchart TD
  E0(["position-reconcile::validate_field_contract"])
  P1{"!is_known_catalog_unit(&amp;field.unit)<br/>crates/components/position-reconcile/src/reconcile/mod.rs:296"}
  B49["B49 is_known_catalog_unit field guard"]
  E0 --> P1
  P1 -- "yes" --> B49
  P2{"!is_known_source_kind(&amp;field.source.kind)<br/>crates/components/position-reconcile/src/reconcile/mod.rs:305"}
  B50["B50 is_known_source_kind field guard"]
  E0 --> P2
  P2 -- "yes" --> B50
  P3{"!is_known_catalog_group(&amp;field.group)<br/>crates/components/position-reconcile/src/reconcile/mod.rs:317"}
  B51["B51 is_known_catalog_group field guard"]
  E0 --> P3
  P3 -- "yes" --> B51
```

```mermaid
flowchart TD
  E0(["position-reconcile::attributed_observations"])
  P1{"attributed(&amp;observation.key, &amp;dataset.target)<br/>crates/components/position-reconcile/src/reconcile/mod.rs:339"}
  B52["B52 attributed observation guard"]
  E0 --> P1
  P1 -- "yes" --> B52
  P2{"attributed(&amp;observation.key, &amp;dataset.target) &amp;&amp; !dataset.observations.contains(observation)<br/>crates/components/position-reconcile/src/reconcile/mod.rs:346"}
  B53["B53 attributed observation guard"]
  E0 --> P2
  P2 -- "yes" --> B53
```

```mermaid
flowchart TD
  E0(["position-reconcile::validate_observation_against_catalog"])
  P1{"None<br/>crates/components/position-reconcile/src/reconcile/mod.rs:613"}
  B115["B115 None arm"]
  E0 --> P1
  P1 -- "yes" --> B115
  P2{"Some(contract)<br/>crates/components/position-reconcile/src/reconcile/mod.rs:616"}
  B116["B116 Some arm"]
  E0 --> P2
  P2 -- "yes" --> B116
  P3{"contract.verification.status == &quot;pending&quot; &#124;&#124; catalog.pending_for(&amp;contract.id).is_some()<br/>crates/components/position-reconcile/src/reconcile/mod.rs:617"}
  B117["B117 contract verification guard"]
  E0 --> P3
  P3 -- "yes" --> B117
  P4{"!unit_matches_catalog(&amp;observation.unit, &amp;contract.unit)<br/>crates/components/position-reconcile/src/reconcile/mod.rs:634"}
  B118["B118 unit_matches_catalog observation guard"]
  E0 --> P4
  P4 -- "yes" --> B118
  P5{"let ObservationValue::Missing(reason) = &amp;observation.value &amp;&amp; let Some(code) = missing_reason_issue_code(*reason) &amp;&amp; !issues.iter().any(&#124;issue&#124; issue.code == code)<br/>crates/components/position-reconcile/src/reconcile/mod.rs:652"}
  B119["B119 ObservationValue Missing guard"]
  E0 --> P5
  P5 -- "yes" --> B119
```

```mermaid
flowchart TD
  E0(["position-reconcile::canonicalize_record_observations"])
  P1{"let Some(partition) = partitions.iter_mut().find(&#124;partition&#124; &#123; partition&#91;0&#93;.value == observation.value &amp;&amp; partition&#91;0&#93;.unit == observation.unit &#125;)<br/>crates/components/position-reconcile/src/reconcile/mod.rs:926"}
  B144["B144 partition partitions guard"]
  E0 --> P1
  P1 -- "yes" --> B144
  P2{"!(let Some(partition) = partitions.iter_mut().find(&#124;partition&#124; &#123; partition&#91;0&#93;.value == observation.value &amp;&amp; partition&#91;0&#93;.unit == observation.unit &#125;))<br/>crates/components/position-reconcile/src/reconcile/mod.rs:930"}
  B145["B145 fallback branch"]
  E0 --> P2
  P2 -- "yes" --> B145
  P3{"!field_is_pending(&amp;field)<br/>crates/components/position-reconcile/src/reconcile/mod.rs:939"}
  B146["B146 field_is_pending field guard"]
  E0 --> P3
  P3 -- "yes" --> B146
  P4{"values_conflict(&amp;merged&#91;i&#93;, &amp;merged&#91;j&#93;)<br/>crates/components/position-reconcile/src/reconcile/mod.rs:942"}
  B147["B147 values_conflict merged guard"]
  E0 --> P4
  P4 -- "yes" --> B147
```

```mermaid
flowchart TD
  E0(["position-reconcile::field_requirement_from_contract"])
  P1{"&quot;portfolio_api&quot;<br/>crates/components/position-reconcile/src/reconcile/requirements.rs:11"}
  B149["B149 &quot;portfolio api&quot; arm"]
  E0 --> P1
  P1 -- "yes" --> B149
  P2{"&quot;klend_program&quot;<br/>crates/components/position-reconcile/src/reconcile/requirements.rs:12"}
  B150["B150 &quot;klend program&quot; arm"]
  E0 --> P2
  P2 -- "yes" --> B150
  P3{"&quot;metrics_api&quot;<br/>crates/components/position-reconcile/src/reconcile/requirements.rs:13"}
  B151["B151 &quot;metrics api&quot; arm"]
  E0 --> P3
  P3 -- "yes" --> B151
  P4{"&quot;local_settings&quot;<br/>crates/components/position-reconcile/src/reconcile/requirements.rs:14"}
  B152["B152 &quot;local settings&quot; arm"]
  E0 --> P4
  P4 -- "yes" --> B152
  P5{"&quot;host_clock&quot;<br/>crates/components/position-reconcile/src/reconcile/requirements.rs:15"}
  B153["B153 &quot;host clock&quot; arm"]
  E0 --> P5
  P5 -- "yes" --> B153
  P6{"&quot;evidence_reduction&quot;<br/>crates/components/position-reconcile/src/reconcile/requirements.rs:16"}
  B154["B154 &quot;evidence reduction&quot; arm"]
  E0 --> P6
  P6 -- "yes" --> B154
  P7{"_<br/>crates/components/position-reconcile/src/reconcile/requirements.rs:17"}
  B155["B155 default arm"]
  E0 --> P7
  P7 -- "yes" --> B155
  P8{"contract.verification.status == &quot;pending&quot;<br/>crates/components/position-reconcile/src/reconcile/requirements.rs:35"}
  B156["B156 contract verification guard"]
  E0 --> P8
  P8 -- "yes" --> B156
  P9{"!(contract.verification.status == &quot;pending&quot;)<br/>crates/components/position-reconcile/src/reconcile/requirements.rs:37"}
  B157["B157 fallback branch"]
  E0 --> P9
  P9 -- "yes" --> B157
```

```mermaid
flowchart TD
  E0(["position-reconcile::state_name"])
  P1{"ReconcileTerminal::Reconciled(_)<br/>crates/components/position-reconcile/src/reconcile/session.rs:35"}
  B158["B158 Reconciled arm"]
  E0 --> P1
  P1 -- "yes" --> B158
  P2{"ReconcileTerminal::ReconciledWithGaps(_)<br/>crates/components/position-reconcile/src/reconcile/session.rs:36"}
  B159["B159 ReconciledWithGaps arm"]
  E0 --> P2
  P2 -- "yes" --> B159
```

```mermaid
flowchart TD
  E0(["position-reconcile::positions"])
  P1{"ReconcileTerminal::Reconciled(positions) &#124; ReconcileTerminal::ReconciledWithGaps(positions)<br/>crates/components/position-reconcile/src/reconcile/session.rs:43"}
  B160["B160 ReconciledWithGaps arm"]
  E0 --> P1
  P1 -- "yes" --> B160
```

```mermaid
flowchart TD
  E0(["position-reconcile::into_positions"])
  P1{"ReconcileTerminal::Reconciled(positions) &#124; ReconcileTerminal::ReconciledWithGaps(positions)<br/>crates/components/position-reconcile/src/reconcile/session.rs:51"}
  B161["B161 ReconciledWithGaps arm"]
  E0 --> P1
  P1 -- "yes" --> B161
```

```mermaid
flowchart TD
  E0(["position-reconcile::run_to_terminal"])
  P1{"self.terminal.is_none()<br/>crates/components/position-reconcile/src/reconcile/session.rs:138"}
  B162["B162 terminal is_none"]
  E0 --> P1
  P1 -- "yes" --> B162
```

```mermaid
flowchart TD
  E0(["position-reconcile::into_result"])
  P1{"Some(terminal)<br/>crates/components/position-reconcile/src/reconcile/session.rs:149"}
  B163["B163 Some arm"]
  E0 --> P1
  P1 -- "yes" --> B163
  P2{"None<br/>crates/components/position-reconcile/src/reconcile/session.rs:150"}
  B164["B164 None arm"]
  E0 --> P2
  P2 -- "yes" --> B164
```

```mermaid
flowchart TD
  E0(["position-reconcile::advance"])
  P1{"let Some(to) = from.step(event) else<br/>crates/components/position-reconcile/src/reconcile/session.rs:156"}
  B165["B165 missing value"]
  E0 --> P1
  P1 -- "yes" --> B165
```

```mermaid
flowchart TD
  E0(["position-reconcile::advance_stage"])
  P1{"State::Receive<br/>crates/components/position-reconcile/src/reconcile/session.rs:167"}
  B166["B166 Receive arm"]
  E0 --> P1
  P1 -- "yes" --> B166
  P2{"State::Attribute<br/>crates/components/position-reconcile/src/reconcile/session.rs:168"}
  B167["B167 Attribute arm"]
  E0 --> P2
  P2 -- "yes" --> B167
  P3{"State::Deduplicate<br/>crates/components/position-reconcile/src/reconcile/session.rs:172"}
  B168["B168 Deduplicate arm"]
  E0 --> P3
  P3 -- "yes" --> B168
  P4{"State::MapFields<br/>crates/components/position-reconcile/src/reconcile/session.rs:176"}
  B169["B169 MapFields arm"]
  E0 --> P4
  P4 -- "yes" --> B169
  P5{"State::Seal<br/>crates/components/position-reconcile/src/reconcile/session.rs:180"}
  B170["B170 Seal arm"]
  E0 --> P5
  P5 -- "yes" --> B170
  P6{"State::Reconciled &#124; State::ReconciledWithGaps<br/>crates/components/position-reconcile/src/reconcile/session.rs:181"}
  B171["B171 ReconciledWithGaps arm"]
  E0 --> P6
  P6 -- "yes" --> B171
```

```mermaid
flowchart TD
  E0(["position-reconcile::attribute"])
  P1{"!has_unique_key(&amp;observation.key)<br/>crates/components/position-reconcile/src/reconcile/session.rs:193"}
  B172["B172 has_unique_key observation guard"]
  E0 --> P1
  P1 -- "yes" --> B172
  P2{"is_underlying_borrow(&amp;observation)<br/>crates/components/position-reconcile/src/reconcile/session.rs:213"}
  B173["B173 is_underlying_borrow observation guard"]
  E0 --> P2
  P2 -- "yes" --> B173
```

```mermaid
flowchart TD
  E0(["position-reconcile::map_fields"])
  P1{"!deduplicated.raw_missing_keys.contains(&amp;key) &amp;&amp; (matches!(key.subject, PositionSubject::UnknownProduct(_)) &#124;&#124; key.kind == EquityKind::Unknown)<br/>crates/components/position-reconcile/src/reconcile/session.rs:298"}
  B174["B174 deduplicated raw_missing_keys guard"]
  E0 --> P1
  P1 -- "yes" --> B174
  P2{"let PositionSubject::WithdrawTicket(ticket) = &amp;key.subject<br/>crates/components/position-reconcile/src/reconcile/session.rs:315"}
  B175["B175 PositionSubject WithdrawTicket guard"]
  E0 --> P2
  P2 -- "yes" --> B175
  P3{"observation.field == FieldId::new(&quot;withdraw_ticket.vault_or_unlinked&quot;) &amp;&amp; matches!(&amp;observation.value, ObservationValue::Text(text) if text.eq_ignore_ascii_case(&quot;unlinked&quot;))<br/>crates/components/position-reconcile/src/reconcile/session.rs:320"}
  B176["B176 observation field guard"]
  E0 --> P3
  P3 -- "yes" --> B176
  P4{"observation.field == FieldId::new(&quot;withdraw_ticket.invalid_flag&quot;) &amp;&amp; matches!(&amp;observation.value, ObservationValue::Boolean(true))<br/>crates/components/position-reconcile/src/reconcile/session.rs:325"}
  B177["B177 observation field guard"]
  E0 --> P4
  P4 -- "yes" --> B177
  P5{"unlinked<br/>crates/components/position-reconcile/src/reconcile/session.rs:331"}
  B178["B178 unlinked guard"]
  E0 --> P5
  P5 -- "yes" --> B178
  P6{"expired<br/>crates/components/position-reconcile/src/reconcile/session.rs:341"}
  B179["B179 expired guard"]
  E0 --> P6
  P6 -- "yes" --> B179
  P7{"!already_reported<br/>crates/components/position-reconcile/src/reconcile/session.rs:386"}
  B180["B180 already_reported guard"]
  E0 --> P7
  P7 -- "yes" --> B180
```

```mermaid
flowchart TD
  E0(["position-reconcile::seal"])
  P1{"clean<br/>crates/components/position-reconcile/src/reconcile/session.rs:454"}
  B181["B181 clean guard"]
  E0 --> P1
  P1 -- "yes" --> B181
  P2{"!(clean)<br/>crates/components/position-reconcile/src/reconcile/session.rs:457"}
  B182["B182 fallback branch"]
  E0 --> P2
  P2 -- "yes" --> B182
```

<!-- retired: B03, B04, B05, B06, B07, B08, B09, B10, B11, B12, B13, B14, B15, B16, B17, B18, B19, B20, B21, B22, B23, B24, B25, B26, B27, B28, B29, B30, B31, B32, B33, B34, B35, B36, B37, B38, B39, B40, B41, B42, B43, B44, B54, B55, B56, B57, B58, B59, B60, B61, B62, B63, B64, B65, B66, B67, B68, B69, B70, B71, B72, B73, B74, B75, B76, B77, B78, B79, B80, B81, B82, B83, B84, B85, B86, B87, B88, B89, B90, B91, B92, B93, B94, B95, B96, B97, B98, B99, B100, B101, B102, B103, B104, B105, B106, B107, B108, B109, B110, B111, B112, B113, B114, B120, B121, B122, B123, B124, B125, B126, B127, B128, B129, B130, B131, B132, B133, B134, B135, B136, B137, B138, B139, B140, B141, B142, B143, B148, B183, B184, B185, B186, B187, B188, B189, B190, B191, B192, B193, B194, B195 -->

<!-- branch-map: {"version":1,"mode":"e2579070777b78a540581eeb","ignored":["0164a731f7cac27a7751b5b6","05cba94ab2f7ffa37458324f","0627cf940a41780e1dc5539b","079ce27ab9f91484cd6f696d","08d8ed985a4b39e7a7e1e5e2","09ce551668a697773424a6bf","09d614941b914cc8d3cc3c80","0c66698539393546cb6c58de","102027037aa8b9681140232e","10240732224cfdb9929af343","105160a7b9f9dbca7ae68b82","12a2ff259e81b0fe39560e7a","13400451e949419751941bb9","153f79283bb63562db0f8fcd","17965b69cb2f5f0bcc4cd545","19c6fa98f92ad88d2ff9868c","1be659ede16ae8c640d738c1","1bec1f6a4a60f8fda3a91dd7","1d91d7960c6f5f4ee6181744","1eefadfe9de00a5a1b118136","26ecb57344899f2b259fb3ee","2db4afa75573f9fae1be3e95","30462b0f4c6caa170f47351f","3cb6f9c0f4e2f8c173c4fb21","3cc65b8afac13d4c699cb8cc","3cce899312f2a815f9ec7849","3d450488fabed0d1522b10a2","3f44034819b4952ff79f017f","3fca34bfb11bce9798593b37","415af5280fba34d1a9981385","418f8152be15a9b75ffbb081","4348e8f947e0ee5ce6099a60","43dffadcee832939ed5a3281","444ae8b6dc79ee805001943a","46efc79c0f7bb979dd006737","471bdbd0dfe46f7e2a5b3a82","4992a1a573abbbdcf2b1408c","52ad9bd5c445f5b61807a141","54466e37ad2cc27f173de533","572498ed378966884e7ad90a","58613301f5c08ed3c0151f16","599b4e042ad36ef8006c357f","5b31acc26c572686550e83fd","5dd3e4a12d3707bbcc3e377d","5fcb33b6845ef743d09a620d","634fdf6349f0df33ec762da3","644acdc6111b0afd1ce51317","64dd3b22946845e7206da670","67231e68f6211947dd85ce04","6caf70b9fe2c2abbf05589ed","6d7e4bf90a41120e5e34892f","6dc4f3f0690230180718d0d5","6fe66a8d19331aff4727bff9","700ae47ed0b4fe03fb2068da","7198e48c5ded5b6e387c2f25","72f17cff384fd799650eecfe","7491051702de879cf9adb8b5","778bc27e1ce8ec9dbabbb046","79a81adcc23b1733c74ae666","7b000cdf20d9e594bc28940a","7ccdcb7e8bb1f0c1421c6977","80b83046a79f510bd64cc7b2","8131fbc0196f016766d48eed","813bfa19b37d302276240a32","820a0a58b8e67f38b87b8e56","843a1c0da756ed94d5cf17d8","865683cb54f77b2e01163e72","88cca02470a428cccd278098","8c33a2b4be55818f4cb25cc4","8cb3d2cf860e7ec6e9493bcb","8d385a10de78362352cd5089","8dd87dcc19bb020bd467fdcf","8ed7ac6fda2e764efe5082eb","8eff63a4223d5f4423b91d06","9015c4ed5ce05ad7c1db2cf0","9416930a297e46be548bf8b1","94ed3b4f58cf79b47b30829f","95abb0817c3f25f977b193b7","9962d754cada0120b273c23b","9a317876a3ce2ce08e45fdf6","9b7647c09930571f27c70fd1","9f7b4692614f98abd8affa2e","a5cdb0e2615db709f9a1b8ac","a7b4cef15c30383ce089d870","a849b7b68d2be9afbe16ecbb","a93cbe8e45cd4f181b1e0da9","a993d4b32531272c8585720b","ac45178be496ccd54aab14d3","acf8b2127ebaab329c37863f","acfbb4deb8108eff8e61a18a","ada9af62759639e995d771cc","afe2f3f01485226c47c8fd73","b07132d214c90366590b86fd","b07cbd2685ae81549edcb030","b100e0578630f8abfd5a644f","b35b72f7087fcbb43055d2ea","b41a76321a89cb714ca1995e","b4e5fc0768234db188f8ecb8","b5375f05b6fcf0d6a98a890f","b5ae0b897a1f560b43d165bd","b95ab3b6b69e8b049a2bb55a","c209d251532307b739dec9c2","c2d36bfc17fe0f6e140186b3","c44ba62c3e492d8c4f67ddc0","c4d3cfed79f60f31a40af85a","c6e5555da5a9ea952fae32f8","c89ae894d4cc56d13df4c2b2","ca8f9561c983863702277010","cf59a0e625eca1a56b4304c2","d3c110ff261ff33d59f03083","d3ed522ae67e0b5fa6fe7db7","d6a2e8ca2a76cd003c32c099","d7bb7fc6bd52fd82a171edcf","d7dd41ffb02a0f36e66bcfcc","dafeb1f7f5c9c9f71c9c38f4","dba39adff146651804c5b35f","dd7ce1a2c531a9145cdea756","de1ed7d4e3b1d94876d9ad57","df77c38ea513056408108bbb","dfdbd7950525ca0a6a224766","e018d76a494aaa9c31985e61","e55b5653867dcce96b6fd99e","e61fe01529b709991054612a","e68490a0bad6e499273cde1b","e78ade60c12cd796ab8a9ba6","e9208c79a5ad56b1b439c88b","e92bc629f09b7e2e18949b7c","e9b8f38d94b8b8ff80c68667","ea3de5a132e3af9f663a0679","ea515ec29de2c6be711f55a1","ec321ec9b346bd91daae44b0","ec83944ff93e691deebc0785","f01518bab5f210b5522629e5","f331626a2204b4626176a1b6","f6028ebc2d63a40631a6a6e8","f6a8f7d2b85db97d9430a6b8","f6edbe32d3bf2ab32b65d277","f99c9d25268558594a09121d","fac1d133c9fabdb3aa7f4503","fc6e79c5d7030cb53fed17eb","fede594b624c305c6483e62a"],"rows":{"B01":["9a0e018cdb09c336989a3c58","54c263d229a045a94b2c8207"],"B02":["9a0e018cdb09c336989a3c58","d472bb12febc5d44fb49e537"],"B45":["2cea2d40c62e5274efb278f9","a56522235ac87b8d9de9d1fb"],"B46":["2cea2d40c62e5274efb278f9","e6699c2a8769cc6849d89d39"],"B47":["515a76f530817ad51c2b724e","4fbfa2fe0210dade3fb1a984"],"B48":["2cea2d40c62e5274efb278f9","cf6c3e6f13483426a7076705"],"B49":["243b2b9bbc87295af8f9c9c1","4860a329e4c9f59105cb47e2"],"B50":["243b2b9bbc87295af8f9c9c1","836403adffe646f0d9575e2c"],"B51":["243b2b9bbc87295af8f9c9c1","497c9677f40ebe0f4942a9f6"],"B52":["248cafb0d9bb7717112f38d9","2f668c7b0da8de8ed490f8be"],"B53":["248cafb0d9bb7717112f38d9","a21437114829aa15c66a342f"],"B115":["2b85108ec642c3845310587f","9d237fdd321017af3d587c5a"],"B116":["2b85108ec642c3845310587f","bba794e6fed66d99dad90fcc"],"B117":["8780ce283c8dc087ff7b01b8","948c15a787ddac300ebdde90"],"B118":["8780ce283c8dc087ff7b01b8","415a359cc64300fbd08d1a8d"],"B119":["8780ce283c8dc087ff7b01b8","88f1949a3ece4be177ffd544"],"B144":["01dc5246e4678871e1dc4bd5","aaab79b3a19f2690f78b138a"],"B145":["4fe69eb7b5043ff7828ed80e","3e1a5a210f8dd3089ee0f571"],"B146":["01dc5246e4678871e1dc4bd5","c7d66b101a2caf578ac288fb"],"B147":["01dc5246e4678871e1dc4bd5","f292314036fdd3849c216bbc"],"B149":["f8fcb4edc669d7292425756d","5beb2fdb23b3753170d8a839"],"B150":["f8fcb4edc669d7292425756d","1fa05fb51c867f8e5d4e1355"],"B151":["f8fcb4edc669d7292425756d","cb38347fd1e9ccd8bcb10776"],"B152":["f8fcb4edc669d7292425756d","98211bc6809417656b26e118"],"B153":["f8fcb4edc669d7292425756d","a0cc32c8aa6bd23e94fc335b"],"B154":["f8fcb4edc669d7292425756d","a0170d6b745495193b753e8b"],"B155":["f8fcb4edc669d7292425756d","4c87bcadd9e35ffcf529b5ef"],"B156":["b1fa8b55c86f3fbcd116cdb3","abf6f1ff48fc421b440df4f3"],"B157":["4c2cf0aa0a9f734e9307940d","fdda2373bd352d3c332b6d91"],"B158":["1f06b6857ac1680987d734d8","175d3f424cd7e01066bd38fa"],"B159":["1f06b6857ac1680987d734d8","25a5298e7f7d8e2cbc52605e"],"B160":["76b0759a5044f6d6b1d9589d","28243eeb69426e58b02d0cf5"],"B161":["88d05825251dee1ad4884b8b","28243eeb69426e58b02d0cf5"],"B162":["58884beeffab8ff2c575ecac","ef6d9767caff3f729cd74c42"],"B163":["6e4ee157a63b6cc26ecbbe7e","4095c76ce33f915b736643e1"],"B164":["6e4ee157a63b6cc26ecbbe7e","7a7006755aa9f4d3716535d5"],"B165":["80ae7b692b580ca3cc309cb8","5b5ffba7299951446aa0e0fd"],"B166":["764c9c6c32a92d2b18c0e98d","5d5c73b91c5ac07f4c8b5c36"],"B167":["764c9c6c32a92d2b18c0e98d","a5cad0332e01f5234f0a4cb1"],"B168":["764c9c6c32a92d2b18c0e98d","95dea7f7beaddafd703a8a31"],"B169":["764c9c6c32a92d2b18c0e98d","2d68f19c218af2df27b3bf5d"],"B170":["764c9c6c32a92d2b18c0e98d","627f5993e983287f8ea8b0f4"],"B171":["764c9c6c32a92d2b18c0e98d","7ea1dc24178eb510027a8954"],"B172":["72a13f4551a6f8dbdabe3a4b","95c11cfbdf51766c3e6d7af2"],"B173":["72a13f4551a6f8dbdabe3a4b","69d922b4b44bff3717fad3af"],"B174":["4599068ee97f2be75f7aaea1","c03c61cbdb4483d685d7b70d"],"B175":["4599068ee97f2be75f7aaea1","9f211727bc2b7f6ee5c6b701"],"B176":["4599068ee97f2be75f7aaea1","e29d748e9e7034665ec3905d"],"B177":["4599068ee97f2be75f7aaea1","08689cd50d493719b7d9c22b"],"B178":["4599068ee97f2be75f7aaea1","c5444350a69419bf1fae098f"],"B179":["4599068ee97f2be75f7aaea1","fcfb609fef06e5fce7dea6b1"],"B180":["4599068ee97f2be75f7aaea1","7c8f296cc27d0be32349c87d"],"B181":["9750a6c44d037c17e06f2269","98da10cf03711deb452ab2a3"],"B182":["3dbcf6913c191ded8866e6ef","3434836f8f2f6f57d0380cb9"]}} -->
<!-- generated: 3cbaca444ece0ea7c6f96d0691fc12ff3de83b0b @ 2026-12-26 -->
<!-- study:end -->
