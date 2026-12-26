# metrics

`kamino-agent-plugin-metrics` wraps the five real Metrics API endpoints (obligation PnL, vault PnL, vault metrics, liquidity user PnL, strategy metrics), plus source quality, catalog unit matching, pending/not-applicable/missing reasons, and the task state machine. It is query-only, supports only `mainnet-beta`, never fabricates numbers or defaults periods; depends only on `kernel` and `data`.

## Entries and contracts

- Public: `MetricsTask`/`metrics_flow` (`src/task.rs`), `collect_metrics_task`, `classify_metrics_outcome`, `evidence_outcome`; external HTTP port injected by Host (`resolve`/`endpoint_url` in `http_source.rs`).
- Tables retain task classification, collection main flow, and endpoint parsing; deep JSON parsers and per-field translation helpers have been pruned.

<!-- study:begin -->

## Branches

| id | branch | behaviour (observable) | trigger (citation) | site | example | notes |
| --- | --- | --- | --- | --- | --- | --- |
| `B03` | key network guard | when `key.network != Network::MainnetBeta` holds; caller receives `MetricLookup::Failed { stop: StopReason::Unsupported, detail: format!( "metrics source suppo…` | `key.network != Network::MainnetBeta` | `crates/plugins/metrics/src/http_source.rs:79` | input with `key.network != Network::MainnetBeta` true | pure |
| `B04` | missing value | when `let Some(base_url) = self.config.base_url.as_deref() else` does not match; caller receives `MetricLookup::Failed { stop: StopReason::Unsupported, detail: "metrics endpoint base URL is …` | `let Some(base_url) = self.config.base_url.as_deref() else` | `crates/plugins/metrics/src/http_source.rs:88` | input missing `let Some(base_url) = self.config.base_url.as_deref() else` | impure ; partial: helper as_deref |
| `B05` | Endpoint arm | value matches `EndpointResolution::Endpoint(endpoint)`; arm yields `endpoint` | `EndpointResolution::Endpoint(endpoint)` | `crates/plugins/metrics/src/http_source.rs:96` | a value like `EndpointResolution::Endpoint(endpoint)` | impure ; partial: helper endpoint_for |
| `B06` | NotProvided arm | value matches `EndpointResolution::NotProvided(reason)`; caller receives `MetricLookup::NotProvided { reason: reason.to_string(), }` | `EndpointResolution::NotProvided(reason)` | `crates/plugins/metrics/src/http_source.rs:97` | a value like `EndpointResolution::NotProvided(reason)` | impure ; partial: helper endpoint_for |
| `B07` | Ok arm | value matches `Ok(response)`; arm yields `response` | `Ok(response)` | `crates/plugins/metrics/src/http_source.rs:106` | a value like `Ok(response)` | pure |
| `B08` | Timeout) arm | value matches `Err(TransportError::Timeout)`; caller receives `MetricLookup::Failed { stop: StopReason::Timeout, detail: "metrics endpoint request timed ou…` | `Err(TransportError::Timeout)` | `crates/plugins/metrics/src/http_source.rs:107` | a value like `Err(TransportError::Timeout)` | pure |
| `B09` | ConnectionFailed) arm | value matches `Err(TransportError::ConnectionFailed)`; caller receives `MetricLookup::Failed { stop: StopReason::SourceFailed, detail: "metrics endpoint connection …` | `Err(TransportError::ConnectionFailed)` | `crates/plugins/metrics/src/http_source.rs:113` | a value like `Err(TransportError::ConnectionFailed)` | pure |
| `B10` | contains response guard | when `!(200..=299).contains(&response.status)` holds; caller receives `MetricLookup::Failed { stop: status_stop_reason(response.status), detail: format!("metrics e…` | `!(200..=299).contains(&response.status)` | `crates/plugins/metrics/src/http_source.rs:120` | input with `!(200..=299).contains(&response.status)` true | pure |
| `B11` | Object arm | value matches `Ok(root @ Json::Object(_))`; arm yields `root` | `Ok(root @ Json::Object(_))` | `crates/plugins/metrics/src/http_source.rs:127` | a value like `Ok(root @ Json::Object(_))` | impure ; partial: helper parse_json |
| `B12` | Ok arm | value matches `Ok(_)`; caller receives `MetricLookup::Failed { stop: StopReason::SourceFailed, detail: "metrics response root was no…` | `Ok(_)` | `crates/plugins/metrics/src/http_source.rs:128` | a value like `Ok(_)` | impure ; partial: helper parse_json |
| `B13` | Err arm | value matches `Err(_)`; caller receives `MetricLookup::Failed { stop: StopReason::SourceFailed, detail: "metrics response body was no…` | `Err(_)` | `crates/plugins/metrics/src/http_source.rs:134` | a value like `Err(_)` | impure ; partial: helper parse_json |
| `B29` | ObligationPnl arm | value matches `Endpoint::ObligationPnl`; panics via unreachable | `Endpoint::ObligationPnl` | `crates/plugins/metrics/src/http_source.rs:222` | a value like `Endpoint::ObligationPnl` | pure |
| `B30` | missing value | when `let PositionSubject::Obligation(locator) = &key.subject else` does not match; panics via unreachable | `let PositionSubject::Obligation(locator) = &key.subject else` | `crates/plugins/metrics/src/http_source.rs:223` | input missing `let PositionSubject::Obligation(locator) = &key.subject else` | pure |
| `B31` | VaultPnl arm | value matches `Endpoint::VaultPnl`; panics via unreachable | `Endpoint::VaultPnl` | `crates/plugins/metrics/src/http_source.rs:232` | a value like `Endpoint::VaultPnl` | pure |
| `B32` | missing value | when `let PositionSubject::Vault(locator) = &key.subject else` does not match; panics via unreachable | `let PositionSubject::Vault(locator) = &key.subject else` | `crates/plugins/metrics/src/http_source.rs:233` | input missing `let PositionSubject::Vault(locator) = &key.subject else` | pure |
| `B33` | VaultMetrics arm | value matches `Endpoint::VaultMetrics`; panics via unreachable | `Endpoint::VaultMetrics` | `crates/plugins/metrics/src/http_source.rs:242` | a value like `Endpoint::VaultMetrics` | pure |
| `B34` | missing value | when `let PositionSubject::Vault(locator) = &key.subject else` does not match; panics via unreachable | `let PositionSubject::Vault(locator) = &key.subject else` | `crates/plugins/metrics/src/http_source.rs:243` | input missing `let PositionSubject::Vault(locator) = &key.subject else` | pure |
| `B35` | LiquidityPnl arm | value matches `Endpoint::LiquidityPnl`; panics via unreachable | `Endpoint::LiquidityPnl` | `crates/plugins/metrics/src/http_source.rs:251` | a value like `Endpoint::LiquidityPnl` | pure |
| `B36` | missing value | when `let PositionSubject::Strategy(locator) = &key.subject else` does not match; panics via unreachable | `let PositionSubject::Strategy(locator) = &key.subject else` | `crates/plugins/metrics/src/http_source.rs:252` | input missing `let PositionSubject::Strategy(locator) = &key.subject else` | pure |
| `B37` | StrategyMetrics arm | value matches `Endpoint::StrategyMetrics`; panics via unreachable | `Endpoint::StrategyMetrics` | `crates/plugins/metrics/src/http_source.rs:261` | a value like `Endpoint::StrategyMetrics` | pure |
| `B38` | missing value | when `let PositionSubject::Strategy(locator) = &key.subject else` does not match; panics via unreachable | `let PositionSubject::Strategy(locator) = &key.subject else` | `crates/plugins/metrics/src/http_source.rs:262` | input missing `let PositionSubject::Strategy(locator) = &key.subject else` | pure |
| `B226` | duplicate guard | when `duplicate` holds; takes this branch and continues with the branch result | `duplicate` | `crates/plugins/metrics/src/lib.rs:374` | input with `duplicate` true | pure |
| `B227` | Known arm | value matches `FieldAnswer::Known(_)`; arm yields `metrics_read_flow::Event::KnownAnswer` | `FieldAnswer::Known(_)` | `crates/plugins/metrics/src/lib.rs:384` | a value like `FieldAnswer::Known(_)` | impure ; partial: external read outcome.answer |
| `B228` | Partial arm | value matches `FieldAnswer::Partial(_, _)`; arm yields `metrics_read_flow::Event::PartialAnswer` | `FieldAnswer::Partial(_, _)` | `crates/plugins/metrics/src/lib.rs:385` | a value like `FieldAnswer::Partial(_, _)` | impure ; partial: external read outcome.answer |
| `B229` | Undetermined arm | value matches `FieldAnswer::Undetermined(_)`; arm yields `metrics_read_flow::Event::UndeterminedAnswer` | `FieldAnswer::Undetermined(_)` | `crates/plugins/metrics/src/lib.rs:386` | a value like `FieldAnswer::Undetermined(_)` | impure ; partial: external read outcome.answer |
| `B230` | Unavailable arm | value matches `FieldAnswer::Unavailable(_)`; arm yields `metrics_read_flow::Event::UnavailableAnswer, }; flow = advance_state(flow, answer_event); processed…` | `FieldAnswer::Unavailable(_)` | `crates/plugins/metrics/src/lib.rs:387` | a value like `FieldAnswer::Unavailable(_)` | impure ; partial: external read outcome.answer |
| `B231` | Known arm | value matches `FieldAnswer::Known(observation)`; arm yields `observations.push((**observation).clone())` | `FieldAnswer::Known(observation)` | `crates/plugins/metrics/src/lib.rs:407` | a value like `FieldAnswer::Known(observation)` | pure |
| `B232` | Partial arm | value matches `FieldAnswer::Partial(partial_observations, issue)`; enters this arm and continues | `FieldAnswer::Partial(partial_observations, issue)` | `crates/plugins/metrics/src/lib.rs:408` | a value like `FieldAnswer::Partial(partial_observations, issue)` | pure |
| `B233` | Undetermined arm | value matches `FieldAnswer::Unavailable(issue) \| FieldAnswer::Undetermined(issue)`; enters this arm and continues | `FieldAnswer::Unavailable(issue) \| FieldAnswer::Undetermined(issue)` | `crates/plugins/metrics/src/lib.rs:412` | a value like `FieldAnswer::Unavailable(issue) \| FieldAnswer::Undetermined…` | pure |
| `B234` | stop processed guard | when `let Some(stop) = processed.stop` holds; takes this branch and continues with the branch result | `let Some(stop) = processed.stop` | `crates/plugins/metrics/src/lib.rs:418` | input with `let Some(stop) = processed.stop` true | pure |
| `B235` | scope processed guard | when `let Some(scope) = processed.unexamined` holds; takes this branch and continues with the branch result | `let Some(scope) = processed.unexamined` | `crates/plugins/metrics/src/lib.rs:421` | input with `let Some(scope) = processed.unexamined` true | pure |
| `B239` | Timeout arm | value matches `StopReason::Timeout`; arm yields `EvidenceOutcome::TimedOut` | `StopReason::Timeout` | `crates/plugins/metrics/src/lib.rs:483` | a value like `StopReason::Timeout` | pure |
| `B240` | Rejected arm | value matches `StopReason::Rejected`; arm yields `EvidenceOutcome::Rejected` | `StopReason::Rejected` | `crates/plugins/metrics/src/lib.rs:484` | a value like `StopReason::Rejected` | pure |
| `B241` | LimitReached arm | value matches `StopReason::LimitReached`; arm yields `EvidenceOutcome::LimitReached` | `StopReason::LimitReached` | `crates/plugins/metrics/src/lib.rs:485` | a value like `StopReason::LimitReached` | pure |
| `B242` | DuplicateCursor arm | value matches `StopReason::DuplicateCursor`; arm yields `EvidenceOutcome::DuplicateCursor` | `StopReason::DuplicateCursor` | `crates/plugins/metrics/src/lib.rs:486` | a value like `StopReason::DuplicateCursor` | pure |
| `B243` | Unsupported arm | value matches `StopReason::Unsupported`; arm yields `EvidenceOutcome::Unsupported` | `StopReason::Unsupported` | `crates/plugins/metrics/src/lib.rs:487` | a value like `StopReason::Unsupported` | pure |
| `B244` | SourceFailed arm | value matches `StopReason::PaginationInterrupted \| StopReason::SourceFailed`; arm yields `EvidenceOutcome::Failed, } }` | `StopReason::PaginationInterrupted \| StopReason::SourceFailed` | `crates/plugins/metrics/src/lib.rs:488` | a value like `StopReason::PaginationInterrupted \| StopReason::SourceFailed` | pure |
| `B245` | Complete arm | value matches `EvidenceOutcome::Complete`; arm yields `( MetricsResultClass::CompleteAnswers, metrics_read_flow::Event::ReachComplete, )` | `EvidenceOutcome::Complete` | `crates/plugins/metrics/src/lib.rs:497` | a value like `EvidenceOutcome::Complete` | pure |
| `B246` | Partial arm | value matches `EvidenceOutcome::Partial(_)`; arm yields `( MetricsResultClass::PartialAnswers, metrics_read_flow::Event::ReachPartial, )` | `EvidenceOutcome::Partial(_)` | `crates/plugins/metrics/src/lib.rs:501` | a value like `EvidenceOutcome::Partial(_)` | pure |
| `B247` | Unsupported arm | value matches `EvidenceOutcome::Unsupported`; arm yields `( MetricsResultClass::Unsupported, metrics_read_flow::Event::ReachUnsupported, )` | `EvidenceOutcome::Unsupported` | `crates/plugins/metrics/src/lib.rs:505` | a value like `EvidenceOutcome::Unsupported` | pure |
| `B248` | Rejected arm | value matches `EvidenceOutcome::Rejected`; arm yields `( MetricsResultClass::Refused, metrics_read_flow::Event::ReachRefused, )` | `EvidenceOutcome::Rejected` | `crates/plugins/metrics/src/lib.rs:509` | a value like `EvidenceOutcome::Rejected` | pure |
| `B249` | TimedOut arm | value matches `EvidenceOutcome::TimedOut`; arm yields `( MetricsResultClass::UnavailableTimeout, metrics_read_flow::Event::ReachTimeout, )` | `EvidenceOutcome::TimedOut` | `crates/plugins/metrics/src/lib.rs:513` | a value like `EvidenceOutcome::TimedOut` | pure |
| `B250` | LimitReached arm | value matches `EvidenceOutcome::LimitReached`; arm yields `( MetricsResultClass::StoppedByBudget, metrics_read_flow::Event::ReachBudget, )` | `EvidenceOutcome::LimitReached` | `crates/plugins/metrics/src/lib.rs:517` | a value like `EvidenceOutcome::LimitReached` | pure |
| `B251` | DuplicateCursor arm | value matches `EvidenceOutcome::DuplicateCursor`; arm yields `( MetricsResultClass::StoppedDuplicateCursor, metrics_read_flow::Event::ReachDuplicateCursor, )` | `EvidenceOutcome::DuplicateCursor` | `crates/plugins/metrics/src/lib.rs:521` | a value like `EvidenceOutcome::DuplicateCursor` | pure |
| `B252` | Failed arm | value matches `EvidenceOutcome::Failed`; arm yields `( MetricsResultClass::Failed, metrics_read_flow::Event::ReachFailed, )` | `EvidenceOutcome::Failed` | `crates/plugins/metrics/src/lib.rs:525` | a value like `EvidenceOutcome::Failed` | pure |
| `B360` | CompleteAnswers arm | value matches `Self::CompleteAnswers`; arm yields `metrics_read_flow::State::CompleteAnswers` | `Self::CompleteAnswers` | `crates/plugins/metrics/src/task.rs:77` | a value like `Self::CompleteAnswers` | state |
| `B361` | PartialAnswers arm | value matches `Self::PartialAnswers`; arm yields `metrics_read_flow::State::PartialAnswers` | `Self::PartialAnswers` | `crates/plugins/metrics/src/task.rs:78` | a value like `Self::PartialAnswers` | state |
| `B362` | Unsupported arm | value matches `Self::Unsupported`; arm yields `metrics_read_flow::State::Unsupported` | `Self::Unsupported` | `crates/plugins/metrics/src/task.rs:79` | a value like `Self::Unsupported` | state |
| `B363` | Refused arm | value matches `Self::Refused`; arm yields `metrics_read_flow::State::Refused` | `Self::Refused` | `crates/plugins/metrics/src/task.rs:80` | a value like `Self::Refused` | state |
| `B364` | UnavailableTimeout arm | value matches `Self::UnavailableTimeout`; arm yields `metrics_read_flow::State::UnavailableTimeout` | `Self::UnavailableTimeout` | `crates/plugins/metrics/src/task.rs:81` | a value like `Self::UnavailableTimeout` | state |
| `B365` | StoppedByBudget arm | value matches `Self::StoppedByBudget`; arm yields `metrics_read_flow::State::StoppedByBudget` | `Self::StoppedByBudget` | `crates/plugins/metrics/src/task.rs:82` | a value like `Self::StoppedByBudget` | state |
| `B366` | StoppedDuplicateCursor arm | value matches `Self::StoppedDuplicateCursor`; arm yields `metrics_read_flow::State::StoppedDuplicateCursor` | `Self::StoppedDuplicateCursor` | `crates/plugins/metrics/src/task.rs:83` | a value like `Self::StoppedDuplicateCursor` | state |
| `B367` | Failed arm | value matches `Self::Failed`; arm yields `metrics_read_flow::State::Failed, } }` | `Self::Failed` | `crates/plugins/metrics/src/task.rs:84` | a value like `Self::Failed` | state |
| `B368` | CompleteAnswers arm | value matches `metrics_read_flow::State::CompleteAnswers`; arm yields `Some(Self::CompleteAnswers)` | `metrics_read_flow::State::CompleteAnswers` | `crates/plugins/metrics/src/task.rs:90` | a value like `metrics_read_flow::State::CompleteAnswers` | pure |
| `B369` | PartialAnswers arm | value matches `metrics_read_flow::State::PartialAnswers`; arm yields `Some(Self::PartialAnswers)` | `metrics_read_flow::State::PartialAnswers` | `crates/plugins/metrics/src/task.rs:91` | a value like `metrics_read_flow::State::PartialAnswers` | pure |
| `B370` | Unsupported arm | value matches `metrics_read_flow::State::Unsupported`; arm yields `Some(Self::Unsupported)` | `metrics_read_flow::State::Unsupported` | `crates/plugins/metrics/src/task.rs:92` | a value like `metrics_read_flow::State::Unsupported` | pure |
| `B371` | Refused arm | value matches `metrics_read_flow::State::Refused`; arm yields `Some(Self::Refused)` | `metrics_read_flow::State::Refused` | `crates/plugins/metrics/src/task.rs:93` | a value like `metrics_read_flow::State::Refused` | pure |
| `B372` | UnavailableTimeout arm | value matches `metrics_read_flow::State::UnavailableTimeout`; arm yields `Some(Self::UnavailableTimeout)` | `metrics_read_flow::State::UnavailableTimeout` | `crates/plugins/metrics/src/task.rs:94` | a value like `metrics_read_flow::State::UnavailableTimeout` | pure |
| `B373` | StoppedByBudget arm | value matches `metrics_read_flow::State::StoppedByBudget`; arm yields `Some(Self::StoppedByBudget)` | `metrics_read_flow::State::StoppedByBudget` | `crates/plugins/metrics/src/task.rs:95` | a value like `metrics_read_flow::State::StoppedByBudget` | pure |
| `B374` | StoppedDuplicateCursor arm | value matches `metrics_read_flow::State::StoppedDuplicateCursor`; arm yields `Some(Self::StoppedDuplicateCursor)` | `metrics_read_flow::State::StoppedDuplicateCursor` | `crates/plugins/metrics/src/task.rs:96` | a value like `metrics_read_flow::State::StoppedDuplicateCursor` | pure |
| `B375` | Failed arm | value matches `metrics_read_flow::State::Failed`; arm yields `Some(Self::Failed)` | `metrics_read_flow::State::Failed` | `crates/plugins/metrics/src/task.rs:97` | a value like `metrics_read_flow::State::Failed` | pure |
| `B376` | default arm | value matches `_`; arm yields `None, } } }` | `_` | `crates/plugins/metrics/src/task.rs:98` | a value like `_` | pure |

## Selection paths

```mermaid
flowchart TD
  E0(["metrics::resolve"])
  P1{"key.network != Network::MainnetBeta<br/>crates/plugins/metrics/src/http_source.rs:79"}
  B03["B03 key network guard"]
  E0 --> P1
  P1 -- "yes" --> B03
  P2{"let Some(base_url) = self.config.base_url.as_deref() else<br/>crates/plugins/metrics/src/http_source.rs:88"}
  B04["B04 missing value"]
  E0 --> P2
  P2 -- "yes" --> B04
  P3{"EndpointResolution::Endpoint(endpoint)<br/>crates/plugins/metrics/src/http_source.rs:96"}
  B05["B05 Endpoint arm"]
  E0 --> P3
  P3 -- "yes" --> B05
  P4{"EndpointResolution::NotProvided(reason)<br/>crates/plugins/metrics/src/http_source.rs:97"}
  B06["B06 NotProvided arm"]
  E0 --> P4
  P4 -- "yes" --> B06
  P5{"Ok(response)<br/>crates/plugins/metrics/src/http_source.rs:106"}
  B07["B07 Ok arm"]
  E0 --> P5
  P5 -- "yes" --> B07
  P6{"Err(TransportError::Timeout)<br/>crates/plugins/metrics/src/http_source.rs:107"}
  B08["B08 Timeout) arm"]
  E0 --> P6
  P6 -- "yes" --> B08
  P7{"Err(TransportError::ConnectionFailed)<br/>crates/plugins/metrics/src/http_source.rs:113"}
  B09["B09 ConnectionFailed) arm"]
  E0 --> P7
  P7 -- "yes" --> B09
  P8{"!(200..=299).contains(&amp;response.status)<br/>crates/plugins/metrics/src/http_source.rs:120"}
  B10["B10 contains response guard"]
  E0 --> P8
  P8 -- "yes" --> B10
  P9{"Ok(root @ Json::Object(_))<br/>crates/plugins/metrics/src/http_source.rs:127"}
  B11["B11 Object arm"]
  E0 --> P9
  P9 -- "yes" --> B11
  P10{"Ok(_)<br/>crates/plugins/metrics/src/http_source.rs:128"}
  B12["B12 Ok arm"]
  E0 --> P10
  P10 -- "yes" --> B12
  P11{"Err(_)<br/>crates/plugins/metrics/src/http_source.rs:134"}
  B13["B13 Err arm"]
  E0 --> P11
  P11 -- "yes" --> B13
```

```mermaid
flowchart TD
  E0(["metrics::endpoint_url"])
  P1{"Endpoint::ObligationPnl<br/>crates/plugins/metrics/src/http_source.rs:222"}
  B29["B29 ObligationPnl arm"]
  E0 --> P1
  P1 -- "yes" --> B29
  P2{"let PositionSubject::Obligation(locator) = &amp;key.subject else<br/>crates/plugins/metrics/src/http_source.rs:223"}
  B30["B30 missing value"]
  E0 --> P2
  P2 -- "yes" --> B30
  P3{"Endpoint::VaultPnl<br/>crates/plugins/metrics/src/http_source.rs:232"}
  B31["B31 VaultPnl arm"]
  E0 --> P3
  P3 -- "yes" --> B31
  P4{"let PositionSubject::Vault(locator) = &amp;key.subject else<br/>crates/plugins/metrics/src/http_source.rs:233"}
  B32["B32 missing value"]
  E0 --> P4
  P4 -- "yes" --> B32
  P5{"Endpoint::VaultMetrics<br/>crates/plugins/metrics/src/http_source.rs:242"}
  B33["B33 VaultMetrics arm"]
  E0 --> P5
  P5 -- "yes" --> B33
  P6{"let PositionSubject::Vault(locator) = &amp;key.subject else<br/>crates/plugins/metrics/src/http_source.rs:243"}
  B34["B34 missing value"]
  E0 --> P6
  P6 -- "yes" --> B34
  P7{"Endpoint::LiquidityPnl<br/>crates/plugins/metrics/src/http_source.rs:251"}
  B35["B35 LiquidityPnl arm"]
  E0 --> P7
  P7 -- "yes" --> B35
  P8{"let PositionSubject::Strategy(locator) = &amp;key.subject else<br/>crates/plugins/metrics/src/http_source.rs:252"}
  B36["B36 missing value"]
  E0 --> P8
  P8 -- "yes" --> B36
  P9{"Endpoint::StrategyMetrics<br/>crates/plugins/metrics/src/http_source.rs:261"}
  B37["B37 StrategyMetrics arm"]
  E0 --> P9
  P9 -- "yes" --> B37
  P10{"let PositionSubject::Strategy(locator) = &amp;key.subject else<br/>crates/plugins/metrics/src/http_source.rs:262"}
  B38["B38 missing value"]
  E0 --> P10
  P10 -- "yes" --> B38
```

```mermaid
flowchart TD
  E0(["metrics::collect_metrics_task"])
  P1{"duplicate<br/>crates/plugins/metrics/src/lib.rs:374"}
  B226["B226 duplicate guard"]
  E0 --> P1
  P1 -- "yes" --> B226
  P2{"FieldAnswer::Known(_)<br/>crates/plugins/metrics/src/lib.rs:384"}
  B227["B227 Known arm"]
  E0 --> P2
  P2 -- "yes" --> B227
  P3{"FieldAnswer::Partial(_, _)<br/>crates/plugins/metrics/src/lib.rs:385"}
  B228["B228 Partial arm"]
  E0 --> P3
  P3 -- "yes" --> B228
  P4{"FieldAnswer::Undetermined(_)<br/>crates/plugins/metrics/src/lib.rs:386"}
  B229["B229 Undetermined arm"]
  E0 --> P4
  P4 -- "yes" --> B229
  P5{"FieldAnswer::Unavailable(_)<br/>crates/plugins/metrics/src/lib.rs:387"}
  B230["B230 Unavailable arm"]
  E0 --> P5
  P5 -- "yes" --> B230
  P6{"FieldAnswer::Known(observation)<br/>crates/plugins/metrics/src/lib.rs:407"}
  B231["B231 Known arm"]
  E0 --> P6
  P6 -- "yes" --> B231
  P7{"FieldAnswer::Partial(partial_observations, issue)<br/>crates/plugins/metrics/src/lib.rs:408"}
  B232["B232 Partial arm"]
  E0 --> P7
  P7 -- "yes" --> B232
  P8{"FieldAnswer::Unavailable(issue) &#124; FieldAnswer::Undetermined(issue)<br/>crates/plugins/metrics/src/lib.rs:412"}
  B233["B233 Undetermined arm"]
  E0 --> P8
  P8 -- "yes" --> B233
  P9{"let Some(stop) = processed.stop<br/>crates/plugins/metrics/src/lib.rs:418"}
  B234["B234 stop processed guard"]
  E0 --> P9
  P9 -- "yes" --> B234
  P10{"let Some(scope) = processed.unexamined<br/>crates/plugins/metrics/src/lib.rs:421"}
  B235["B235 scope processed guard"]
  E0 --> P10
  P10 -- "yes" --> B235
```

```mermaid
flowchart TD
  E0(["metrics::evidence_outcome"])
  P1{"StopReason::Timeout<br/>crates/plugins/metrics/src/lib.rs:483"}
  B239["B239 Timeout arm"]
  E0 --> P1
  P1 -- "yes" --> B239
  P2{"StopReason::Rejected<br/>crates/plugins/metrics/src/lib.rs:484"}
  B240["B240 Rejected arm"]
  E0 --> P2
  P2 -- "yes" --> B240
  P3{"StopReason::LimitReached<br/>crates/plugins/metrics/src/lib.rs:485"}
  B241["B241 LimitReached arm"]
  E0 --> P3
  P3 -- "yes" --> B241
  P4{"StopReason::DuplicateCursor<br/>crates/plugins/metrics/src/lib.rs:486"}
  B242["B242 DuplicateCursor arm"]
  E0 --> P4
  P4 -- "yes" --> B242
  P5{"StopReason::Unsupported<br/>crates/plugins/metrics/src/lib.rs:487"}
  B243["B243 Unsupported arm"]
  E0 --> P5
  P5 -- "yes" --> B243
  P6{"StopReason::PaginationInterrupted &#124; StopReason::SourceFailed<br/>crates/plugins/metrics/src/lib.rs:488"}
  B244["B244 SourceFailed arm"]
  E0 --> P6
  P6 -- "yes" --> B244
```

```mermaid
flowchart TD
  E0(["metrics::classify_metrics_outcome"])
  P1{"EvidenceOutcome::Complete<br/>crates/plugins/metrics/src/lib.rs:497"}
  B245["B245 Complete arm"]
  E0 --> P1
  P1 -- "yes" --> B245
  P2{"EvidenceOutcome::Partial(_)<br/>crates/plugins/metrics/src/lib.rs:501"}
  B246["B246 Partial arm"]
  E0 --> P2
  P2 -- "yes" --> B246
  P3{"EvidenceOutcome::Unsupported<br/>crates/plugins/metrics/src/lib.rs:505"}
  B247["B247 Unsupported arm"]
  E0 --> P3
  P3 -- "yes" --> B247
  P4{"EvidenceOutcome::Rejected<br/>crates/plugins/metrics/src/lib.rs:509"}
  B248["B248 Rejected arm"]
  E0 --> P4
  P4 -- "yes" --> B248
  P5{"EvidenceOutcome::TimedOut<br/>crates/plugins/metrics/src/lib.rs:513"}
  B249["B249 TimedOut arm"]
  E0 --> P5
  P5 -- "yes" --> B249
  P6{"EvidenceOutcome::LimitReached<br/>crates/plugins/metrics/src/lib.rs:517"}
  B250["B250 LimitReached arm"]
  E0 --> P6
  P6 -- "yes" --> B250
  P7{"EvidenceOutcome::DuplicateCursor<br/>crates/plugins/metrics/src/lib.rs:521"}
  B251["B251 DuplicateCursor arm"]
  E0 --> P7
  P7 -- "yes" --> B251
  P8{"EvidenceOutcome::Failed<br/>crates/plugins/metrics/src/lib.rs:525"}
  B252["B252 Failed arm"]
  E0 --> P8
  P8 -- "yes" --> B252
```

```mermaid
flowchart TD
  E0(["metrics::terminal_state"])
  P1{"Self::CompleteAnswers<br/>crates/plugins/metrics/src/task.rs:77"}
  B360["B360 CompleteAnswers arm"]
  E0 --> P1
  P1 -- "yes" --> B360
  P2{"Self::PartialAnswers<br/>crates/plugins/metrics/src/task.rs:78"}
  B361["B361 PartialAnswers arm"]
  E0 --> P2
  P2 -- "yes" --> B361
  P3{"Self::Unsupported<br/>crates/plugins/metrics/src/task.rs:79"}
  B362["B362 Unsupported arm"]
  E0 --> P3
  P3 -- "yes" --> B362
  P4{"Self::Refused<br/>crates/plugins/metrics/src/task.rs:80"}
  B363["B363 Refused arm"]
  E0 --> P4
  P4 -- "yes" --> B363
  P5{"Self::UnavailableTimeout<br/>crates/plugins/metrics/src/task.rs:81"}
  B364["B364 UnavailableTimeout arm"]
  E0 --> P5
  P5 -- "yes" --> B364
  P6{"Self::StoppedByBudget<br/>crates/plugins/metrics/src/task.rs:82"}
  B365["B365 StoppedByBudget arm"]
  E0 --> P6
  P6 -- "yes" --> B365
  P7{"Self::StoppedDuplicateCursor<br/>crates/plugins/metrics/src/task.rs:83"}
  B366["B366 StoppedDuplicateCursor arm"]
  E0 --> P7
  P7 -- "yes" --> B366
  P8{"Self::Failed<br/>crates/plugins/metrics/src/task.rs:84"}
  B367["B367 Failed arm"]
  E0 --> P8
  P8 -- "yes" --> B367
```

```mermaid
flowchart TD
  E0(["metrics::from_terminal"])
  P1{"metrics_read_flow::State::CompleteAnswers<br/>crates/plugins/metrics/src/task.rs:90"}
  B368["B368 CompleteAnswers arm"]
  E0 --> P1
  P1 -- "yes" --> B368
  P2{"metrics_read_flow::State::PartialAnswers<br/>crates/plugins/metrics/src/task.rs:91"}
  B369["B369 PartialAnswers arm"]
  E0 --> P2
  P2 -- "yes" --> B369
  P3{"metrics_read_flow::State::Unsupported<br/>crates/plugins/metrics/src/task.rs:92"}
  B370["B370 Unsupported arm"]
  E0 --> P3
  P3 -- "yes" --> B370
  P4{"metrics_read_flow::State::Refused<br/>crates/plugins/metrics/src/task.rs:93"}
  B371["B371 Refused arm"]
  E0 --> P4
  P4 -- "yes" --> B371
  P5{"metrics_read_flow::State::UnavailableTimeout<br/>crates/plugins/metrics/src/task.rs:94"}
  B372["B372 UnavailableTimeout arm"]
  E0 --> P5
  P5 -- "yes" --> B372
  P6{"metrics_read_flow::State::StoppedByBudget<br/>crates/plugins/metrics/src/task.rs:95"}
  B373["B373 StoppedByBudget arm"]
  E0 --> P6
  P6 -- "yes" --> B373
  P7{"metrics_read_flow::State::StoppedDuplicateCursor<br/>crates/plugins/metrics/src/task.rs:96"}
  B374["B374 StoppedDuplicateCursor arm"]
  E0 --> P7
  P7 -- "yes" --> B374
  P8{"metrics_read_flow::State::Failed<br/>crates/plugins/metrics/src/task.rs:97"}
  B375["B375 Failed arm"]
  E0 --> P8
  P8 -- "yes" --> B375
  P9{"_<br/>crates/plugins/metrics/src/task.rs:98"}
  B376["B376 default arm"]
  E0 --> P9
  P9 -- "yes" --> B376
```

<!-- retired: B01, B02, B14, B15, B16, B17, B18, B19, B20, B21, B22, B23, B24, B25, B26, B27, B28, B39, B40, B41, B42, B43, B44, B45, B46, B47, B48, B49, B50, B51, B52, B53, B54, B55, B56, B57, B58, B59, B60, B61, B62, B63, B64, B65, B66, B67, B68, B69, B70, B71, B72, B73, B74, B75, B76, B77, B78, B79, B80, B81, B82, B83, B84, B85, B86, B87, B88, B89, B90, B91, B92, B93, B94, B95, B96, B97, B98, B99, B100, B101, B102, B103, B104, B105, B106, B107, B108, B109, B110, B111, B112, B113, B114, B115, B116, B117, B118, B119, B120, B121, B122, B123, B124, B125, B126, B127, B128, B129, B130, B131, B132, B133, B134, B135, B136, B137, B138, B139, B140, B141, B142, B143, B144, B145, B146, B147, B148, B149, B150, B151, B152, B153, B154, B155, B156, B157, B158, B159, B160, B161, B162, B163, B164, B165, B166, B167, B168, B169, B170, B171, B172, B173, B174, B175, B176, B177, B178, B179, B180, B181, B182, B183, B184, B185, B186, B187, B188, B189, B190, B191, B192, B193, B194, B195, B196, B197, B198, B199, B200, B201, B202, B203, B204, B205, B206, B207, B208, B209, B210, B211, B212, B213, B214, B215, B216, B217, B218, B219, B220, B221, B222, B223, B224, B225, B236, B237, B238, B253, B254, B255, B256, B257, B258, B259, B260, B261, B262, B263, B264, B265, B266, B267, B268, B269, B270, B271, B272, B273, B274, B275, B276, B277, B278, B279, B280, B281, B282, B283, B284, B285, B286, B287, B288, B289, B290, B291, B292, B293, B294, B295, B296, B297, B298, B299, B300, B301, B302, B303, B304, B305, B306, B307, B308, B309, B310, B311, B312, B313, B314, B315, B316, B317, B318, B319, B320, B321, B322, B323, B324, B325, B326, B327, B328, B329, B330, B331, B332, B333, B334, B335, B336, B337, B338, B339, B340, B341, B342, B343, B344, B345, B346, B347, B348, B349, B350, B351, B352, B353, B354, B355, B356, B357, B358, B359 -->

<!-- branch-map: {"version":1,"mode":"e1378d190de8fd47d83ec53e","ignored":["005d8425cc7d666a7bcf7bc4","00f1dd3d65935f0a353916a0","00f3057d88451effa5f9ce73","0124b16afd868435ceafab82","02b30e2be9fdece3d4e6de35","02c0dff1717754d1542c21d8","033a6b8d78546694ecfb4267","037a3864a591f82202a74e2a","046ca1be1b3a672967edf84e","04fb2026f999cd7273ff270d","0558e329e50b4df4db9c4af1","05bc40d650aec8cfc673fd39","05bf6362ec50c9c773a4da89","0629654114856833b6d26cd7","06dba318183a41ed561d8c2b","07ba670d7a6b3a2db9099ab4","08c419c63a8010c4cb4c2c23","098ae6f4dec4028607189613","09a1725e3c4379966a8dfe8e","0aee1d2257b91609c921ad45","0b6c29667b7699fd11db634e","0b926ebe97a38e015042d6d6","0c5623955f36e8dcc8a6a4ac","0d0319a5fc0c0d924d281ebb","0dfca02bf137e05c65b7e8b7","0ee3568fadd5fad98169584c","11c5a19817ce9a1e2a0f17d7","147601a67494914b984cade1","14e94e34f3c618e35c3ef201","152ead8b6fd1373650ba6988","15aee47f5efaec581f11b5b6","16342ec9d335c6f2d75b6211","16704506f1d3af58efd5b1f3","177f059660909d2a9ed7b9c3","18d5fd59cf892ba26dac994f","18de01a9e1c293115442b2eb","18e3845031a2bb5f866acb7b","192f43b0b39068dde04101dc","1961ab2eec59e37b30717474","1b1e4fc67db0783effe070d4","1b66fc640b76293a76a2007b","1cb03ab5d4c876a6bf5c93f7","1ce5587d230f9afda333c1a1","1ec2446dedfeebee3d9cad3c","203d5a0042dc260ef009dc43","2115c271af2bbe1e57fbd157","2165adac70373747db990a9f","224ea82b462d776c04a45075","228a9d1e9997289d5d7eec0f","256c664ac25d656f412fbc57","25727a8d49e605f25df54664","27da5b6662a39ee96deefea9","28ad4139024917ff69118773","2af889254b6294fb085996d0","2aff4bafff91ba9ef01eb385","2b184e0230af95a66076c43f","2d05fb95faf3e000fb88c731","2e43ebe4f4c75c3f14fa6c52","320621c1a352ae2ca6d262aa","3345aac1100bdc4f99d1bcd9","3426d7e524edaacbbf34beab","34eb38fe4d4e1bba28a535d4","352ac54b1584485e06b87ff4","35e749a2986563b93e31f552","35ef83bc1baff314d87bc77b","36860cfbb802670e86c54960","3794dfa401355f5fab1eeeec","39234f94b0cfe9c049f18988","399bca6488fdad4b1abc0aae","3a393259ac03d2233f798407","3b6f8fa5d69c5404c150b4b3","3bdeb944fce2bdb4fb1a8f93","3bfecd2c146cbf041427ce68","3c93f6d7f691812781fb9e9b","3c9ba1e72afedf2c26211652","3cababc29a9d73e1c321126c","3d0d78b756e45f4e58bd415f","3d1f44262d8f845da492ca30","3df96377016f58ae8bf621ee","3e06c37f9f8f1a1243befce7","3ebd17c91cbd022133ad0e47","3eeefb7707ec131996b15ed8","3f71d52095cda5c1de16b282","3f983bb1d3aa6ea09ef6e149","3fc114f1cfd1122c277cbf6e","4005c300f57bb32151dd31b4","423c5ad8394d547f78332855","4298d7e6523af168a475369a","435c0f206fdcfbcea8d70536","43bc1c33df3f324040267905","44aee9af220c0bc071ca222c","45b30852d47b39641acb16ae","463adfa839363421ad087889","4713b70b90d8769b37063b1a","47c9b760faabb485a9718c51","4a0e6786ea784aed1d563aef","4ab74d3629b88d87365c722e","4b390ca8714eb84b744d631e","4b3d1921e4984886d565fd18","4bd2ac533adb655c0e4cda4f","4c0a50ae359bde859d9d568d","4c8af5e387e0dab844f12d76","4d4e2c862679ac70ae2f0616","4db4d0d697e8d04599b14da4","4e2e61129cc390a36b50d578","50be5bce937d9b9cba39a003","5204943c5e3971005c2d7f97","581925cf9fc172a3879c389c","583e6ca785275a8a5b35e752","5959739589f29c97c4275071","5971e68ebe1ffa3b99afa937","5a451db66fb25351536e6a07","5b2a2b516bb85e2f8807b9ca","5b67e9349e5fa49fac1ccc6e","5ca1974068cf4974c402f6ee","5dbbab15861fdba5fc348e07","5e49169353ef42eb088b28ca","5e5b8baf266852c9a315a113","5e7185b112048afc101c81ca","5f1d83c78f6a794dc954869e","60a55700195b012699f41250","60ec66fe578f19a2a47df2a5","61f79745f2d206f1a117ecac","63080f32a177dadcbb8e2a0f","64dcaa38898c383b716876db","658973f593a5569c8eb6ee26","66d23f980930588dce9e8f0d","66ff7ca1b61393c6090c6ff3","694089ec02d58b0d4143a40f","69dd499e3c1f5c39dadd381c","6a89eb1767912840cd1da07a","6b24b28a9f18afc44aef995d","6b86ad9942c92b270ee6b334","6be4bb85b6c10f9ac6a58734","6c1e9188ef8b99006cb4e7ea","6c53a5036de4186163962e77","6d34f1cfe0a342f0a3b2ef1b","6e10333ca07fcc7b4f5bb71c","6e165d61ffd6c5c2bab6bb22","6e3452d33eac5a3d17761d3d","6ecc5501fcc1c49f18cf338d","70481468efabd93ee7f2def1","7294fde6285ebf112fa8f469","72ab7063128859e1da9f1ba8","72ac872a9c7f40560a02b647","733671680367c3692cb03b61","73e58f3b0e2db05f0c4dad17","749602c761a551258f4d8d97","75037a9842d6d7e6e7c1210f","754096d6a5154628ce9dbac0","75e873885145e398e439d046","7637317a2d02e0c89c8a4003","767ee92e38ab2d1052e553c8","7697c39bca5a2114572ca9bd","77710fc28c9c2f3bb6f8d1ce","78b6211773ddd31c38accb19","790dacae10eab4cb102024ed","7aaca6c033d7e89851dab3a3","7ad3cc633e43645f5812acfe","7b0203eafb0c38e8283d7b5f","7b066e2195b576e2dbe2fe00","7b9d57b831f7688ad5472228","7c3d085af0c773f4497f2465","7c4902e6bda522f78e47b303","7eadd8bf6413f6ebd41c122d","7f0bc34e28ca3fe67760e390","8011040495304279d31ca6b1","801efc3b1fd683f6a3373970","806daea5426ae88435ad4fc3","81588859e7735c60aa9838ac","81e03cadf5bbcdb6eac0a6fb","8217a6296e62db3b766ea6ea","8343317fd7f322576d57d052","85c18733673ec1c097a1c27a","870ea459c4c994004521d477","883b3cbb56f33fb89c8df268","89fdd2bfdac1e9298719bb2d","8b1d4bb933e1c103e1a86b35","8c51453962ac4ec9da56bb7b","8cd2580f5eef46c202a5c573","8d5d1864621ac056d5c3c7f0","8edabbb4d4c8bead58e95f50","8fd70007870b424fabfd26ed","90138270b9f816d894744818","907e6ffe0a3a1269deb0f18e","90f2f28fa1d49348602baceb","91789b3684d630e40a5bf6cc","917fce2f57927ff2a0ae1f73","91d44b5295a0c3dd8e0bd254","9303b0430d3c9413b292944f","93840cefa1979855233199ff","93abb28c87b999e290d548bb","93b4541ab1411c6df4b74e87","9406332647c92a087d23bac2","9524808e40b5e8b25cb67bd8","95604c8db21119328c8d1c6a","95fa9c632fb1692d913ac5f0","9619fafe51ddbc1aa7619248","96696fb45924ac930bb07a31","97842c91041944d3e481efea","986d7dd1feedb1d187f6a7af","993d8ea4f7e649422da15d74","9942a617676fcbc25073f8f5","9a5cf363ac1af515c725f818","9a8ed726d61c1617c8c1929f","9ab3c6f737b3aea43aec6300","9b348f6154fd3d4bae9f30ed","9b3ed3ab51beecb0c83bf389","9bbd8b8a38d88c7e83917324","9c89e123752fb5688bff9047","9d46f625332f4bdcd2a55678","9e58faa2e78675806be25909","9f5dd2e833d0afc32474fd68","9f61aeb71c88ecee96b62bc2","a03302aedf7324100e3c5d14","a0ce2f90be6ed9f5afa97cfa","a0ef05000674b3686175b76e","a20ce57c6f84af0a1cc0c84a","a2f1a3a5d765be7f7099ca5f","a2facf2200b7789e7d9e49c7","a37c023f65a3544c45daf3a0","a47ede58a5c213ded2e60031","a4c07070ae0cfe8bc25351f3","a6342b674847d74d21ac1848","a82d06a62b8466cfcc0ce8f5","a98dd53aaebedc8ac8923e2c","aa8b278d232bf5d985d38807","ab57c727b2dce7c116f474c6","abb42cd504d53f2432dd91e1","ac666627314b87a0370994ff","ae4791e02f2b0d412a5474bd","ae6174943dcf33a689865bc2","af3a164351e77eae6679758b","afded4d7cd48234147d3881f","b00cd3a3102078058b5cd309","b03e660589569cfffa0cb1bd","b15653e85727a88a5fb72d3a","b1cb724989d3a0834fe53566","b34eb53b1c0abfc27c2f659b","b3c5d2db252cddaee41017e2","b3e5aaef14bd499d682aa645","b462f30bdba82077270dbb94","b71e5d89e11741cf835a3279","b78f651cc1aea0980b024b86","b7998b76f5b5a9285af58b89","b7a2d270bd84d0c3028ace7d","b9678f61b544d04abc34eb7b","b9eb0128828b184d8b53894b","bb248b3e7e122a756782bca8","bc27bc01b6d1f0043c54d615","bc3603d3590a5698309bfed8","bcc0480d0efef6c060a1e636","bd6a2bff786266e59c8c2d2e","be6e46c16556a5eb8ca6a309","bea2af35b90d06ef83eec3ab","bea3e10c11b396e4dcfe4ef6","bf39933fdb465d32ce026e09","bf9a0c13beebf875b3a9db11","c00887fdbc3fd6f13cbf8686","c143ca3c77125c48260c937e","c2bb4ede9d6758ccf352b58c","c4b70c449f8fa0ca269d6a19","c4e641104780af15a065e3b1","c5894059763d9d361a8021c3","c5c820c4bb4d7af6e91b1449","c65cc4db9c5e13883d7a4868","c66b6cf6a8ef1a1b73aa51c9","c6ca5101e8641a98e43d0e5f","c79fb87ed0c8e3b9070336e6","c9d75f4e74577a09906c982f","cc23b9cbf8969e20a3268003","ce9546ca2e14c465a9d6ae49","ceb5f6b992ae7f7ba5447295","cfa4a5fbf294caacefd45fc4","d03b0679ee420281edd068df","d146ba2149009a5795768f97","d39b710cb6ee07cf5843b1b5","d401c2d88ee40e4fe738c4f9","d4e9a2776ae3314f366e8c40","d50448d85c5dad247ceb4800","d72756170bb522a6b9525e0c","d7699fbceba9dde1578ebe43","d8d8bc083562777f89858f21","da06e600322141ac836ab3ad","da381ac5a584487b77929951","dd0fd4131e12457a5940c693","dd1026281163398504b28c97","dd948137933f5284c0feb83d","de3bd80b4dacde5cfa166878","e067e341fbbf2f3131332459","e096c465d3a1524115f406c5","e156bda14e9fb156917a8902","e1d745644c643b104dfc56d5","e23ae4e6dfb5e6d4eb05088c","e2bd2c17f49ff1f1ea34b878","e53537d2bafaa4652bf33432","e70ff3e480ed0515a50240a0","e86a7c975123f3d6f07570c2","e88e4c01fa446f388310aabf","e9f048b3ffac6b2c1b819926","eaf61c3a39ac4da7b3aeba8c","ec43dd8aa43fc6a42703f0e5","eea1043af0af01dfa0ca49a0","ef7e9bf1767857e769e68ce5","f1cf3a1d23f95cdbdc9fc352","f59bc2636c05fcfde289b21b","f76874392a8f088a51d1fac6","f8950000bc371b0b9cfc0553","f92b9f41b770d3b08cb36199","f9a365311fec0b9e7b96fbb4","fb5d006c295f9e6eb2c27cf5","fc34e7930049ca582ade4da7","fe6b92099e5caba28ee3631a","ffc526fede29d5ba07327e0c"],"rows":{"B03":["41efd3fb803882ad06cb4a2e","3c84bba4691087a03f9df90c"],"B04":["1ae4fea215e3c59ccea0b440","8022c110e66c71a0a666885b"],"B05":["e1047feb693fe056b7942ead","8d2f7571a27de430fa38bd14"],"B06":["e1047feb693fe056b7942ead","15a589616693717fbea06390"],"B07":["e1047feb693fe056b7942ead","e8a712c81b6717f1f14cae9d"],"B08":["e1047feb693fe056b7942ead","eaed6eb1a404b2a5b6a84f03"],"B09":["e1047feb693fe056b7942ead","d80df4fade5b0f61ee599c35"],"B10":["41efd3fb803882ad06cb4a2e","14f0a8edc3a60a190991363a"],"B11":["e1047feb693fe056b7942ead","3d66fc06e9a3d90baf37dbe5"],"B12":["e1047feb693fe056b7942ead","e09cdf2e800a7e94f66276ab"],"B13":["e1047feb693fe056b7942ead","0742cec3c129c82abd2d155b"],"B29":["1fbe5409c11e59e6c72297e5","22d0330916d2e31932156918"],"B30":["d7c9df9ef714f14c3d320a90","fcd51348ad2b176bbb722f0b"],"B31":["1fbe5409c11e59e6c72297e5","9c71a3fa930b971b19fa7efe"],"B32":["d7c9df9ef714f14c3d320a90","a5b8b7aaac2f5142b063d447"],"B33":["1fbe5409c11e59e6c72297e5","a96b392637d4ee39e359a924"],"B34":["d7c9df9ef714f14c3d320a90","3b10691065e001bd460542be"],"B35":["1fbe5409c11e59e6c72297e5","0f10d8673a88cd4cf8c979cb"],"B36":["d7c9df9ef714f14c3d320a90","50e48f50e58892b3c89b950d"],"B37":["1fbe5409c11e59e6c72297e5","ae317d56352e0dc0d8949a1b"],"B38":["d7c9df9ef714f14c3d320a90","f303dc1c14d12453b86d7f47"],"B226":["f0d4aca2a64836ac50d213a7","783a5a6c92d6b04f03851938"],"B227":["c61caff6187e05c6ce6cea7b","bee29cc6b0141d6bb4295523"],"B228":["c61caff6187e05c6ce6cea7b","3e3af06d3dcf59a1cea6587c"],"B229":["c61caff6187e05c6ce6cea7b","b37d6ede37668f9f927fc507"],"B230":["c61caff6187e05c6ce6cea7b","cbd663fcfaa959eeb658b92f"],"B231":["c61caff6187e05c6ce6cea7b","2424b58d43d0de0f72e282e0"],"B232":["c61caff6187e05c6ce6cea7b","c3c6356594895d47b129fac8"],"B233":["c61caff6187e05c6ce6cea7b","048f831cd6e71b3b8f96034f"],"B234":["f0d4aca2a64836ac50d213a7","607df2d01532452955d8b54f"],"B235":["f0d4aca2a64836ac50d213a7","ef6e28a6bb2ff6dc39c78d33"],"B239":["5b2476f5c39836216d1f0b8b","a2330307b7dfc7b8f19dad41"],"B240":["5b2476f5c39836216d1f0b8b","cb49705225d8c549710d1212"],"B241":["5b2476f5c39836216d1f0b8b","5404ff6e879b088e06a21b9b"],"B242":["5b2476f5c39836216d1f0b8b","6ae126b2ce7929b2848aa8c1"],"B243":["5b2476f5c39836216d1f0b8b","0dee790ebfb8ebdd225af28b"],"B244":["5b2476f5c39836216d1f0b8b","a6a4600bf58bdf96817a51fa"],"B245":["6162c1f869518a15c52b0be7","ea88236e01347deba1b6fede"],"B246":["6162c1f869518a15c52b0be7","7fc1b408231bf591e0f53bec"],"B247":["6162c1f869518a15c52b0be7","b82bae8b7440ac12cd7a0635"],"B248":["6162c1f869518a15c52b0be7","dcd91ce43b49cead2dabe6ea"],"B249":["6162c1f869518a15c52b0be7","fe6b525f963f912b096439d3"],"B250":["6162c1f869518a15c52b0be7","01fa101220be088d4fb722c7"],"B251":["6162c1f869518a15c52b0be7","80fab1e827e9766f9d0e0dce"],"B252":["6162c1f869518a15c52b0be7","508cced296190eb8825c1a77"],"B360":["bba14c7d329f863e85e5a5c8","aff9cb9443937050bad68114"],"B361":["bba14c7d329f863e85e5a5c8","c7bdeed696ed7bbd74b9a0f2"],"B362":["bba14c7d329f863e85e5a5c8","39012fa6140682ee4606c1d6"],"B363":["bba14c7d329f863e85e5a5c8","54fe3cec063724efff838db4"],"B364":["bba14c7d329f863e85e5a5c8","6ab811faa83c9d336a80149b"],"B365":["bba14c7d329f863e85e5a5c8","a3a99489ea2ae1fafecff202"],"B366":["bba14c7d329f863e85e5a5c8","baf5a5ebf18d8be7a557173b"],"B367":["bba14c7d329f863e85e5a5c8","111ac2fb08dcf3177c36d83f"],"B368":["11d6067de8cd0b3e6b49a4d9","53761737e29a45f7dfe39265"],"B369":["11d6067de8cd0b3e6b49a4d9","b1c1b21def51077d41d9a73b"],"B370":["11d6067de8cd0b3e6b49a4d9","aca646d85efa2a61505dfeda"],"B371":["11d6067de8cd0b3e6b49a4d9","aebc398c6a28ac1218aa908a"],"B372":["11d6067de8cd0b3e6b49a4d9","fdcac24f4a34b5c1bdd8ff94"],"B373":["11d6067de8cd0b3e6b49a4d9","b4bd701c6497ac8a1fbc2ad3"],"B374":["11d6067de8cd0b3e6b49a4d9","8c4bc2bc344a90bf9e007bac"],"B375":["11d6067de8cd0b3e6b49a4d9","51b54f13ede92ab8c3cb663f"],"B376":["11d6067de8cd0b3e6b49a4d9","c6681f0ba473009277d784e2"]}} -->
<!-- generated: 3cbaca444ece0ea7c6f96d0691fc12ff3de83b0b @ 2026-12-26 -->
<!-- study:end -->
