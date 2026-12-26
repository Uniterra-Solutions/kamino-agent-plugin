# portfolio

`kamino-agent-plugin-portfolio` wraps the Portfolio external I/O boundary: a single `GET /portfolio/{wallet}` returns eight sections at once, parses raw JSON, translates each section, preserves partial/failure gaps and issues, and reports via the task state machine (`portfolio_task`). Depends only on `kernel` and `data`.

## Entries and contracts

- Public entries: `PortfolioTask`/`portfolio_flow` (`src/task.rs`), `PortfolioReader`/`HttpPortfolioSource` (`src/reader.rs`, `http.rs`). The HTTP port is injected by Host; plugins do not depend on each other.
- Query path is read-only and supports only `mainnet-beta`; HTTP failure, 404, 429, bad JSON, section errors, and stream-held are preserved as partial or failed gaps and never treated as empty sets.
- Tables retain task outcome classification, reader main flow, and observable branches of wire parsing/section mapping; deep ISO8601/JSON tokenizer helpers have been pruned.

<!-- study:begin -->

## Branches

| id | branch | behaviour (observable) | trigger (citation) | site | example | notes |
| --- | --- | --- | --- | --- | --- | --- |
| `B90` | request sections guard | when `self.request.sections.is_empty()` holds; takes this branch and continues with the branch result | `self.request.sections.is_empty()` | `crates/plugins/portfolio/src/reader.rs:114` | input with `self.request.sections.is_empty()` true | state |
| `B91` | fallback branch | when no earlier guard holds; takes this branch and continues with the branch result | `!(self.request.sections.is_empty())` | `crates/plugins/portfolio/src/reader.rs:116` | input that matches none of the earlier predicates | state |
| `B92` | network Network guard | when `network != Network::MainnetBeta` holds; caller receives `PortfolioTaskOutcome::new(self.flow, evidence)` | `network != Network::MainnetBeta` | `crates/plugins/portfolio/src/reader.rs:127` | input with `network != Network::MainnetBeta` true | pure |
| `B93` | Ok arm | value matches `Ok(response)`; arm yields `response` | `Ok(response)` | `crates/plugins/portfolio/src/reader.rs:180` | a value like `Ok(response)` | impure ; partial: helper send |
| `B94` | Err arm | value matches `Err(error)`; caller receives `self.finish()` | `Err(error)` | `crates/plugins/portfolio/src/reader.rs:181` | a value like `Err(error)` | impure ; partial: helper send |
| `B95` | Timeout arm | value matches `TransportError::Timeout`; arm yields `WireFailure::Timeout` | `TransportError::Timeout` | `crates/plugins/portfolio/src/reader.rs:183` | a value like `TransportError::Timeout` | impure ; partial: external read error |
| `B96` | ConnectionFailed arm | value matches `TransportError::ConnectionFailed`; arm yields `WireFailure::SourceFailed, }; self.fail_all( &requested` | `TransportError::ConnectionFailed` | `crates/plugins/portfolio/src/reader.rs:184` | a value like `TransportError::ConnectionFailed` | impure ; partial: external read error |
| `B97` | response status guard | when `response.status == 404` holds; caller receives `self.finish()` | `response.status == 404` | `crates/plugins/portfolio/src/reader.rs:197` | input with `response.status == 404` true | pure |
| `B98` | contains response guard | when `!(200..=299).contains(&response.status)` holds; caller receives `self.finish()` | `!(200..=299).contains(&response.status)` | `crates/plugins/portfolio/src/reader.rs:207` | input with `!(200..=299).contains(&response.status)` true | pure |
| `B99` | 401 arm | value matches `401 \| 403`; arm yields `WireFailure::Rejected, 408 \| 504 => WireFailure::Timeout, 429 => WireFailure::LimitReached, 400..=4…` | `401 \| 403` | `crates/plugins/portfolio/src/reader.rs:209` | a value like `401 \| 403` | pure |
| `B100` | 408 arm | value matches `408 \| 504`; arm yields `WireFailure::Timeout, 429 => WireFailure::LimitReached, 400..=499 => WireFailure::Rejected` | `408 \| 504` | `crates/plugins/portfolio/src/reader.rs:210` | a value like `408 \| 504` | pure |
| `B101` | 429 arm | value matches `429`; arm yields `WireFailure::LimitReached, 400..=499 => WireFailure::Rejected` | `429` | `crates/plugins/portfolio/src/reader.rs:211` | a value like `429` | pure |
| `B102` | 400.. arm | value matches `400..=499`; arm yields `WireFailure::Rejected` | `400..=499` | `crates/plugins/portfolio/src/reader.rs:212` | a value like `400..=499` | pure |
| `B103` | default arm | value matches `_`; arm yields `WireFailure::SourceFailed, }; self.fail_all( &requested` | `_` | `crates/plugins/portfolio/src/reader.rs:213` | a value like `_` | pure |
| `B104` | Ok arm | value matches `Ok(parsed)`; arm yields `parsed` | `Ok(parsed)` | `crates/plugins/portfolio/src/reader.rs:226` | a value like `Ok(parsed)` | impure ; partial: helper parse_response |
| `B105` | Err arm | value matches `Err(())`; caller receives `self.finish()` | `Err(())` | `crates/plugins/portfolio/src/reader.rs:227` | a value like `Err(())` | impure ; partial: helper parse_response |
| `B150` | CompleteEvidence arm | value matches `Self::CompleteEvidence`; arm yields `portfolio_read_flow::State::CompleteEvidence` | `Self::CompleteEvidence` | `crates/plugins/portfolio/src/task.rs:65` | a value like `Self::CompleteEvidence` | state |
| `B151` | PartialEvidence arm | value matches `Self::PartialEvidence`; arm yields `portfolio_read_flow::State::PartialEvidence` | `Self::PartialEvidence` | `crates/plugins/portfolio/src/task.rs:66` | a value like `Self::PartialEvidence` | state |
| `B152` | Refused arm | value matches `Self::Refused`; arm yields `portfolio_read_flow::State::Refused` | `Self::Refused` | `crates/plugins/portfolio/src/task.rs:67` | a value like `Self::Refused` | state |
| `B153` | UnavailableTimeout arm | value matches `Self::UnavailableTimeout`; arm yields `portfolio_read_flow::State::UnavailableTimeout` | `Self::UnavailableTimeout` | `crates/plugins/portfolio/src/task.rs:68` | a value like `Self::UnavailableTimeout` | state |
| `B154` | Unsupported arm | value matches `Self::Unsupported`; arm yields `portfolio_read_flow::State::Unsupported` | `Self::Unsupported` | `crates/plugins/portfolio/src/task.rs:69` | a value like `Self::Unsupported` | state |
| `B155` | LimitReached arm | value matches `Self::LimitReached`; arm yields `portfolio_read_flow::State::LimitReached` | `Self::LimitReached` | `crates/plugins/portfolio/src/task.rs:70` | a value like `Self::LimitReached` | state |
| `B156` | Failed arm | value matches `Self::Failed`; arm yields `portfolio_read_flow::State::Failed, } }` | `Self::Failed` | `crates/plugins/portfolio/src/task.rs:71` | a value like `Self::Failed` | state |
| `B157` | CompleteEvidence arm | value matches `portfolio_read_flow::State::CompleteEvidence`; arm yields `Some(Self::CompleteEvidence)` | `portfolio_read_flow::State::CompleteEvidence` | `crates/plugins/portfolio/src/task.rs:77` | a value like `portfolio_read_flow::State::CompleteEvidence` | pure |
| `B158` | PartialEvidence arm | value matches `portfolio_read_flow::State::PartialEvidence`; arm yields `Some(Self::PartialEvidence)` | `portfolio_read_flow::State::PartialEvidence` | `crates/plugins/portfolio/src/task.rs:78` | a value like `portfolio_read_flow::State::PartialEvidence` | pure |
| `B159` | Refused arm | value matches `portfolio_read_flow::State::Refused`; arm yields `Some(Self::Refused)` | `portfolio_read_flow::State::Refused` | `crates/plugins/portfolio/src/task.rs:79` | a value like `portfolio_read_flow::State::Refused` | pure |
| `B160` | UnavailableTimeout arm | value matches `portfolio_read_flow::State::UnavailableTimeout`; arm yields `Some(Self::UnavailableTimeout)` | `portfolio_read_flow::State::UnavailableTimeout` | `crates/plugins/portfolio/src/task.rs:80` | a value like `portfolio_read_flow::State::UnavailableTimeout` | pure |
| `B161` | Unsupported arm | value matches `portfolio_read_flow::State::Unsupported`; arm yields `Some(Self::Unsupported)` | `portfolio_read_flow::State::Unsupported` | `crates/plugins/portfolio/src/task.rs:81` | a value like `portfolio_read_flow::State::Unsupported` | pure |
| `B162` | LimitReached arm | value matches `portfolio_read_flow::State::LimitReached`; arm yields `Some(Self::LimitReached)` | `portfolio_read_flow::State::LimitReached` | `crates/plugins/portfolio/src/task.rs:82` | a value like `portfolio_read_flow::State::LimitReached` | pure |
| `B163` | Failed arm | value matches `portfolio_read_flow::State::Failed`; arm yields `Some(Self::Failed)` | `portfolio_read_flow::State::Failed` | `crates/plugins/portfolio/src/task.rs:83` | a value like `portfolio_read_flow::State::Failed` | pure |
| `B164` | default arm | value matches `_`; arm yields `None, } } }` | `_` | `crates/plugins/portfolio/src/task.rs:84` | a value like `_` | pure |
| `B165` | Complete arm | value matches `EvidenceOutcome::Complete`; arm yields `( PortfolioResultClass::CompleteEvidence, portfolio_read_flow::Event::ReachComplete, )` | `EvidenceOutcome::Complete` | `crates/plugins/portfolio/src/task.rs:95` | a value like `EvidenceOutcome::Complete` | pure |
| `B166` | Partial arm | value matches `EvidenceOutcome::Partial(_)`; arm yields `( PortfolioResultClass::PartialEvidence, portfolio_read_flow::Event::ReachPartial, )` | `EvidenceOutcome::Partial(_)` | `crates/plugins/portfolio/src/task.rs:99` | a value like `EvidenceOutcome::Partial(_)` | pure |
| `B167` | Rejected arm | value matches `EvidenceOutcome::Rejected`; arm yields `( PortfolioResultClass::Refused, portfolio_read_flow::Event::ReachRefused, )` | `EvidenceOutcome::Rejected` | `crates/plugins/portfolio/src/task.rs:103` | a value like `EvidenceOutcome::Rejected` | pure |
| `B168` | TimedOut arm | value matches `EvidenceOutcome::TimedOut`; arm yields `( PortfolioResultClass::UnavailableTimeout, portfolio_read_flow::Event::ReachTimeout, )` | `EvidenceOutcome::TimedOut` | `crates/plugins/portfolio/src/task.rs:107` | a value like `EvidenceOutcome::TimedOut` | pure |
| `B169` | Unsupported arm | value matches `EvidenceOutcome::Unsupported`; arm yields `( PortfolioResultClass::Unsupported, portfolio_read_flow::Event::ReachUnsupported, )` | `EvidenceOutcome::Unsupported` | `crates/plugins/portfolio/src/task.rs:111` | a value like `EvidenceOutcome::Unsupported` | pure |
| `B170` | LimitReached arm | value matches `EvidenceOutcome::LimitReached`; arm yields `( PortfolioResultClass::LimitReached, portfolio_read_flow::Event::ReachLimitReached, )` | `EvidenceOutcome::LimitReached` | `crates/plugins/portfolio/src/task.rs:115` | a value like `EvidenceOutcome::LimitReached` | pure |
| `B171` | Failed arm | value matches `EvidenceOutcome::Failed`; arm yields `( PortfolioResultClass::Failed, portfolio_read_flow::Event::ReachFailed, )` | `EvidenceOutcome::Failed` | `crates/plugins/portfolio/src/task.rs:119` | a value like `EvidenceOutcome::Failed` | pure |
| `B172` | default arm | value matches `_`; arm yields `( PortfolioResultClass::Failed, portfolio_read_flow::Event::ReachFailed, )` | `_` | `crates/plugins/portfolio/src/task.rs:123` | a value like `_` | pure |
| `B173` | first first_stop guard | when `let Some(first) = first_stop` holds; caller receives `EvidenceOutcome::Partial(first)` | `let Some(first) = first_stop` | `crates/plugins/portfolio/src/task.rs:137` | input with `let Some(first) = first_stop` true | pure |
| `B174` | had_responded guard | when `had_responded` holds; caller receives `EvidenceOutcome::Partial(first)` | `had_responded` | `crates/plugins/portfolio/src/task.rs:138` | input with `had_responded` true | pure |
| `B175` | all_stops_equal guard | when `all_stops_equal` holds; arm yields `EvidenceOutcome::TimedOut, StopReason::Rejected => EvidenceOutcome::Rejected` | `all_stops_equal` | `crates/plugins/portfolio/src/task.rs:141` | input with `all_stops_equal` true | pure |
| `B176` | Timeout arm | value matches `StopReason::Timeout`; arm yields `EvidenceOutcome::TimedOut` | `StopReason::Timeout` | `crates/plugins/portfolio/src/task.rs:143` | a value like `StopReason::Timeout` | impure ; partial: external read first |
| `B177` | Rejected arm | value matches `StopReason::Rejected`; arm yields `EvidenceOutcome::Rejected` | `StopReason::Rejected` | `crates/plugins/portfolio/src/task.rs:144` | a value like `StopReason::Rejected` | impure ; partial: external read first |
| `B178` | LimitReached arm | value matches `StopReason::LimitReached`; arm yields `EvidenceOutcome::LimitReached` | `StopReason::LimitReached` | `crates/plugins/portfolio/src/task.rs:145` | a value like `StopReason::LimitReached` | impure ; partial: external read first |
| `B179` | Unsupported arm | value matches `StopReason::Unsupported`; arm yields `EvidenceOutcome::Unsupported` | `StopReason::Unsupported` | `crates/plugins/portfolio/src/task.rs:146` | a value like `StopReason::Unsupported` | impure ; partial: external read first |
| `B180` | SourceFailed arm | value matches `StopReason::SourceFailed`; arm yields `EvidenceOutcome::Failed` | `StopReason::SourceFailed` | `crates/plugins/portfolio/src/task.rs:147` | a value like `StopReason::SourceFailed` | impure ; partial: external read first |
| `B181` | default arm | value matches `_`; arm yields `EvidenceOutcome::Partial(first), } } else { EvidenceOutcome::Partial(first)` | `_` | `crates/plugins/portfolio/src/task.rs:148` | a value like `_` | impure ; partial: external read first |
| `B182` | fallback branch | when no earlier guard holds; takes this branch and continues with the branch result | `!(all_stops_equal)` | `crates/plugins/portfolio/src/task.rs:150` | input that matches none of the earlier predicates | pure |
| `B183` | else-if guard | when earlier guards are false and `had_gap_issue` holds; takes this branch and continues with the branch result | `had_gap_issue` | `crates/plugins/portfolio/src/task.rs:153` | input with `had_gap_issue` true | pure |
| `B184` | fallback branch | when no earlier guard holds; takes this branch and continues with the branch result | `!(had_gap_issue)` | `crates/plugins/portfolio/src/task.rs:155` | input that matches none of the earlier predicates | pure |
| `B185` | "lending" arm | value matches `"lending"`; arm yields `Some(PortfolioSection::Lending), "multiply" => Some(PortfolioSection::Multiply), "leverage" => Some…` | `"lending"` | `crates/plugins/portfolio/src/wire.rs:15` | a value like `"lending"` | pure |
| `B186` | "multiply" arm | value matches `"multiply"`; arm yields `Some(PortfolioSection::Multiply), "leverage" => Some(PortfolioSection::Leverage), "earn" => Some(Po…` | `"multiply"` | `crates/plugins/portfolio/src/wire.rs:16` | a value like `"multiply"` | pure |
| `B187` | "leverage" arm | value matches `"leverage"`; arm yields `Some(PortfolioSection::Leverage), "earn" => Some(PortfolioSection::Earn), "privateCredit" => Some(P…` | `"leverage"` | `crates/plugins/portfolio/src/wire.rs:17` | a value like `"leverage"` | pure |
| `B188` | "earn" arm | value matches `"earn"`; arm yields `Some(PortfolioSection::Earn), "privateCredit" => Some(PortfolioSection::PrivateCredit), "liquidity"…` | `"earn"` | `crates/plugins/portfolio/src/wire.rs:18` | a value like `"earn"` | pure |
| `B189` | "privateCredit" arm | value matches `"privateCredit"`; arm yields `Some(PortfolioSection::PrivateCredit), "liquidity" => Some(PortfolioSection::Liquidity), "staking" …` | `"privateCredit"` | `crates/plugins/portfolio/src/wire.rs:19` | a value like `"privateCredit"` | pure |
| `B190` | "liquidity" arm | value matches `"liquidity"`; arm yields `Some(PortfolioSection::Liquidity), "staking" => Some(PortfolioSection::Staking), "withdrawTickets" …` | `"liquidity"` | `crates/plugins/portfolio/src/wire.rs:20` | a value like `"liquidity"` | pure |
| `B191` | "staking" arm | value matches `"staking"`; arm yields `Some(PortfolioSection::Staking), "withdrawTickets" => Some(PortfolioSection::WithdrawTickets)` | `"staking"` | `crates/plugins/portfolio/src/wire.rs:21` | a value like `"staking"` | pure |
| `B192` | "withdrawTickets" arm | value matches `"withdrawTickets"`; arm yields `Some(PortfolioSection::WithdrawTickets)` | `"withdrawTickets"` | `crates/plugins/portfolio/src/wire.rs:22` | a value like `"withdrawTickets"` | pure |
| `B193` | default arm | value matches `_`; arm yields `None, } }` | `_` | `crates/plugins/portfolio/src/wire.rs:23` | a value like `_` | pure |
| `B203` | propagate error | when `json::parse(body).map_err(\|_\| ())?` fails; the error from `json::parse(body).map_err(\|_\| ())` is propagated | `json::parse(body).map_err(\|_\| ())?` | `crates/plugins/portfolio/src/wire.rs:99` | dependency returns Err for `json::parse(body).map_err(\|_\| ())?` | impure ; partial: helper closure_expression |
| `B204` | missing value | when `let Json::Object(root_entries) = &root else` does not match; caller receives `Err(())` | `let Json::Object(root_entries) = &root else` | `crates/plugins/portfolio/src/wire.rs:100` | input missing `let Json::Object(root_entries) = &root else` | pure |
| `B205` | propagate error | when `root.get("timestamp").and_then(Json::as_str).ok_or(())?` fails; the error from `root.get("timestamp").and_then(Json::as_str).ok_or(())` is propagated | `root.get("timestamp").and_then(Json::as_str).ok_or(())?` | `crates/plugins/portfolio/src/wire.rs:103` | dependency returns Err for `root.get("timestamp").and_then(Json::as_str).ok_or(())?` | impure ; partial: helper and_then |
| `B206` | propagate error | when `parse_iso8601(timestamp_text).ok_or(())?` fails; the error from `parse_iso8601(timestamp_text).ok_or(())` is propagated | `parse_iso8601(timestamp_text).ok_or(())?` | `crates/plugins/portfolio/src/wire.rs:104` | dependency returns Err for `parse_iso8601(timestamp_text).ok_or(())?` | impure ; partial: helper ok_or |
| `B207` | propagate error | when `root.get("sections").ok_or(())?` fails; the error from `root.get("sections").ok_or(())` is propagated | `root.get("sections").ok_or(())?` | `crates/plugins/portfolio/src/wire.rs:105` | dependency returns Err for `root.get("sections").ok_or(())?` | impure ; partial: helper ok_or |
| `B208` | missing value | when `let Json::Object(section_entries) = sections_value else` does not match; caller receives `Err(())` | `let Json::Object(section_entries) = sections_value else` | `crates/plugins/portfolio/src/wire.rs:106` | input missing `let Json::Object(section_entries) = sections_value else` | pure |
| `B209` | section section_from_str guard | when `let Some(section) = section_from_str(name)` holds; takes this branch and continues with the branch result | `let Some(section) = section_from_str(name)` | `crates/plugins/portfolio/src/wire.rs:116` | input with `let Some(section) = section_from_str(name)` true | impure ; partial: external read name |
| `B210` | key as_str guard | when `matches!(key.as_str(), "timestamp" \| "sections" \| "wallet")` holds; takes this branch and continues with the branch result | `matches!(key.as_str(), "timestamp" \| "sections" \| "wallet")` | `crates/plugins/portfolio/src/wire.rs:125` | input with `matches!(key.as_str(), "timestamp" \| "sections" \| "wallet")` true | impure ; partial: helper matches! |
| `B211` | section section_from_str guard | when `let Some(section) = section_from_str(key)` holds; arm yields `{ arrays.insert(section, items.to_vec());` | `let Some(section) = section_from_str(key)` | `crates/plugins/portfolio/src/wire.rs:128` | input with `let Some(section) = section_from_str(key)` true | impure ; partial: external read key |
| `B212` | Some arm | value matches `Some(items)`; enters this arm and continues | `Some(items)` | `crates/plugins/portfolio/src/wire.rs:130` | a value like `Some(items)` | impure ; partial: external read value |
| `B213` | None arm | value matches `None`; enters this arm and continues | `None` | `crates/plugins/portfolio/src/wire.rs:133` | a value like `None` | impure ; partial: external read value |
| `B214` | else-if guard | when earlier guards are false and `let Some(items) = value.as_array()` holds; takes this branch and continues with the branch result | `let Some(items) = value.as_array()` | `crates/plugins/portfolio/src/wire.rs:137` | input with `let Some(items) = value.as_array()` true | impure ; partial: external read value |

## Selection paths

```mermaid
flowchart TD
  E0(["portfolio::run"])
  P1{"self.request.sections.is_empty()<br/>crates/plugins/portfolio/src/reader.rs:114"}
  B90["B90 request sections guard"]
  E0 --> P1
  P1 -- "yes" --> B90
  P2{"!(self.request.sections.is_empty())<br/>crates/plugins/portfolio/src/reader.rs:116"}
  B91["B91 fallback branch"]
  E0 --> P2
  P2 -- "yes" --> B91
  P3{"network != Network::MainnetBeta<br/>crates/plugins/portfolio/src/reader.rs:127"}
  B92["B92 network Network guard"]
  E0 --> P3
  P3 -- "yes" --> B92
  P4{"Ok(response)<br/>crates/plugins/portfolio/src/reader.rs:180"}
  B93["B93 Ok arm"]
  E0 --> P4
  P4 -- "yes" --> B93
  P5{"Err(error)<br/>crates/plugins/portfolio/src/reader.rs:181"}
  B94["B94 Err arm"]
  E0 --> P5
  P5 -- "yes" --> B94
  P6{"TransportError::Timeout<br/>crates/plugins/portfolio/src/reader.rs:183"}
  B95["B95 Timeout arm"]
  E0 --> P6
  P6 -- "yes" --> B95
  P7{"TransportError::ConnectionFailed<br/>crates/plugins/portfolio/src/reader.rs:184"}
  B96["B96 ConnectionFailed arm"]
  E0 --> P7
  P7 -- "yes" --> B96
  P8{"response.status == 404<br/>crates/plugins/portfolio/src/reader.rs:197"}
  B97["B97 response status guard"]
  E0 --> P8
  P8 -- "yes" --> B97
  P9{"!(200..=299).contains(&amp;response.status)<br/>crates/plugins/portfolio/src/reader.rs:207"}
  B98["B98 contains response guard"]
  E0 --> P9
  P9 -- "yes" --> B98
  P10{"401 &#124; 403<br/>crates/plugins/portfolio/src/reader.rs:209"}
  B99["B99 401 arm"]
  E0 --> P10
  P10 -- "yes" --> B99
  P11{"408 &#124; 504<br/>crates/plugins/portfolio/src/reader.rs:210"}
  B100["B100 408 arm"]
  E0 --> P11
  P11 -- "yes" --> B100
  P12{"429<br/>crates/plugins/portfolio/src/reader.rs:211"}
  B101["B101 429 arm"]
  E0 --> P12
  P12 -- "yes" --> B101
  P13{"400..=499<br/>crates/plugins/portfolio/src/reader.rs:212"}
  B102["B102 400.. arm"]
  E0 --> P13
  P13 -- "yes" --> B102
  P14{"_<br/>crates/plugins/portfolio/src/reader.rs:213"}
  B103["B103 default arm"]
  E0 --> P14
  P14 -- "yes" --> B103
  P15{"Ok(parsed)<br/>crates/plugins/portfolio/src/reader.rs:226"}
  B104["B104 Ok arm"]
  E0 --> P15
  P15 -- "yes" --> B104
  P16{"Err(())<br/>crates/plugins/portfolio/src/reader.rs:227"}
  B105["B105 Err arm"]
  E0 --> P16
  P16 -- "yes" --> B105
```

```mermaid
flowchart TD
  E0(["portfolio::terminal_state"])
  P1{"Self::CompleteEvidence<br/>crates/plugins/portfolio/src/task.rs:65"}
  B150["B150 CompleteEvidence arm"]
  E0 --> P1
  P1 -- "yes" --> B150
  P2{"Self::PartialEvidence<br/>crates/plugins/portfolio/src/task.rs:66"}
  B151["B151 PartialEvidence arm"]
  E0 --> P2
  P2 -- "yes" --> B151
  P3{"Self::Refused<br/>crates/plugins/portfolio/src/task.rs:67"}
  B152["B152 Refused arm"]
  E0 --> P3
  P3 -- "yes" --> B152
  P4{"Self::UnavailableTimeout<br/>crates/plugins/portfolio/src/task.rs:68"}
  B153["B153 UnavailableTimeout arm"]
  E0 --> P4
  P4 -- "yes" --> B153
  P5{"Self::Unsupported<br/>crates/plugins/portfolio/src/task.rs:69"}
  B154["B154 Unsupported arm"]
  E0 --> P5
  P5 -- "yes" --> B154
  P6{"Self::LimitReached<br/>crates/plugins/portfolio/src/task.rs:70"}
  B155["B155 LimitReached arm"]
  E0 --> P6
  P6 -- "yes" --> B155
  P7{"Self::Failed<br/>crates/plugins/portfolio/src/task.rs:71"}
  B156["B156 Failed arm"]
  E0 --> P7
  P7 -- "yes" --> B156
```

```mermaid
flowchart TD
  E0(["portfolio::from_terminal"])
  P1{"portfolio_read_flow::State::CompleteEvidence<br/>crates/plugins/portfolio/src/task.rs:77"}
  B157["B157 CompleteEvidence arm"]
  E0 --> P1
  P1 -- "yes" --> B157
  P2{"portfolio_read_flow::State::PartialEvidence<br/>crates/plugins/portfolio/src/task.rs:78"}
  B158["B158 PartialEvidence arm"]
  E0 --> P2
  P2 -- "yes" --> B158
  P3{"portfolio_read_flow::State::Refused<br/>crates/plugins/portfolio/src/task.rs:79"}
  B159["B159 Refused arm"]
  E0 --> P3
  P3 -- "yes" --> B159
  P4{"portfolio_read_flow::State::UnavailableTimeout<br/>crates/plugins/portfolio/src/task.rs:80"}
  B160["B160 UnavailableTimeout arm"]
  E0 --> P4
  P4 -- "yes" --> B160
  P5{"portfolio_read_flow::State::Unsupported<br/>crates/plugins/portfolio/src/task.rs:81"}
  B161["B161 Unsupported arm"]
  E0 --> P5
  P5 -- "yes" --> B161
  P6{"portfolio_read_flow::State::LimitReached<br/>crates/plugins/portfolio/src/task.rs:82"}
  B162["B162 LimitReached arm"]
  E0 --> P6
  P6 -- "yes" --> B162
  P7{"portfolio_read_flow::State::Failed<br/>crates/plugins/portfolio/src/task.rs:83"}
  B163["B163 Failed arm"]
  E0 --> P7
  P7 -- "yes" --> B163
  P8{"_<br/>crates/plugins/portfolio/src/task.rs:84"}
  B164["B164 default arm"]
  E0 --> P8
  P8 -- "yes" --> B164
```

```mermaid
flowchart TD
  E0(["portfolio::classify_portfolio_outcome"])
  P1{"EvidenceOutcome::Complete<br/>crates/plugins/portfolio/src/task.rs:95"}
  B165["B165 Complete arm"]
  E0 --> P1
  P1 -- "yes" --> B165
  P2{"EvidenceOutcome::Partial(_)<br/>crates/plugins/portfolio/src/task.rs:99"}
  B166["B166 Partial arm"]
  E0 --> P2
  P2 -- "yes" --> B166
  P3{"EvidenceOutcome::Rejected<br/>crates/plugins/portfolio/src/task.rs:103"}
  B167["B167 Rejected arm"]
  E0 --> P3
  P3 -- "yes" --> B167
  P4{"EvidenceOutcome::TimedOut<br/>crates/plugins/portfolio/src/task.rs:107"}
  B168["B168 TimedOut arm"]
  E0 --> P4
  P4 -- "yes" --> B168
  P5{"EvidenceOutcome::Unsupported<br/>crates/plugins/portfolio/src/task.rs:111"}
  B169["B169 Unsupported arm"]
  E0 --> P5
  P5 -- "yes" --> B169
  P6{"EvidenceOutcome::LimitReached<br/>crates/plugins/portfolio/src/task.rs:115"}
  B170["B170 LimitReached arm"]
  E0 --> P6
  P6 -- "yes" --> B170
  P7{"EvidenceOutcome::Failed<br/>crates/plugins/portfolio/src/task.rs:119"}
  B171["B171 Failed arm"]
  E0 --> P7
  P7 -- "yes" --> B171
  P8{"_<br/>crates/plugins/portfolio/src/task.rs:123"}
  B172["B172 default arm"]
  E0 --> P8
  P8 -- "yes" --> B172
```

```mermaid
flowchart TD
  E0(["portfolio::aggregate_portfolio_outcome"])
  P1{"let Some(first) = first_stop<br/>crates/plugins/portfolio/src/task.rs:137"}
  B173["B173 first first_stop guard"]
  E0 --> P1
  P1 -- "yes" --> B173
  P2{"had_responded<br/>crates/plugins/portfolio/src/task.rs:138"}
  B174["B174 had_responded guard"]
  E0 --> P2
  P2 -- "yes" --> B174
  P3{"all_stops_equal<br/>crates/plugins/portfolio/src/task.rs:141"}
  B175["B175 all_stops_equal guard"]
  E0 --> P3
  P3 -- "yes" --> B175
  P4{"StopReason::Timeout<br/>crates/plugins/portfolio/src/task.rs:143"}
  B176["B176 Timeout arm"]
  E0 --> P4
  P4 -- "yes" --> B176
  P5{"StopReason::Rejected<br/>crates/plugins/portfolio/src/task.rs:144"}
  B177["B177 Rejected arm"]
  E0 --> P5
  P5 -- "yes" --> B177
  P6{"StopReason::LimitReached<br/>crates/plugins/portfolio/src/task.rs:145"}
  B178["B178 LimitReached arm"]
  E0 --> P6
  P6 -- "yes" --> B178
  P7{"StopReason::Unsupported<br/>crates/plugins/portfolio/src/task.rs:146"}
  B179["B179 Unsupported arm"]
  E0 --> P7
  P7 -- "yes" --> B179
  P8{"StopReason::SourceFailed<br/>crates/plugins/portfolio/src/task.rs:147"}
  B180["B180 SourceFailed arm"]
  E0 --> P8
  P8 -- "yes" --> B180
  P9{"_<br/>crates/plugins/portfolio/src/task.rs:148"}
  B181["B181 default arm"]
  E0 --> P9
  P9 -- "yes" --> B181
  P10{"!(all_stops_equal)<br/>crates/plugins/portfolio/src/task.rs:150"}
  B182["B182 fallback branch"]
  E0 --> P10
  P10 -- "yes" --> B182
  P11{"had_gap_issue<br/>crates/plugins/portfolio/src/task.rs:153"}
  B183["B183 else-if guard"]
  E0 --> P11
  P11 -- "yes" --> B183
  P12{"!(had_gap_issue)<br/>crates/plugins/portfolio/src/task.rs:155"}
  B184["B184 fallback branch"]
  E0 --> P12
  P12 -- "yes" --> B184
```

```mermaid
flowchart TD
  E0(["portfolio::section_from_str"])
  P1{"&quot;lending&quot;<br/>crates/plugins/portfolio/src/wire.rs:15"}
  B185["B185 &quot;lending&quot; arm"]
  E0 --> P1
  P1 -- "yes" --> B185
  P2{"&quot;multiply&quot;<br/>crates/plugins/portfolio/src/wire.rs:16"}
  B186["B186 &quot;multiply&quot; arm"]
  E0 --> P2
  P2 -- "yes" --> B186
  P3{"&quot;leverage&quot;<br/>crates/plugins/portfolio/src/wire.rs:17"}
  B187["B187 &quot;leverage&quot; arm"]
  E0 --> P3
  P3 -- "yes" --> B187
  P4{"&quot;earn&quot;<br/>crates/plugins/portfolio/src/wire.rs:18"}
  B188["B188 &quot;earn&quot; arm"]
  E0 --> P4
  P4 -- "yes" --> B188
  P5{"&quot;privateCredit&quot;<br/>crates/plugins/portfolio/src/wire.rs:19"}
  B189["B189 &quot;privateCredit&quot; arm"]
  E0 --> P5
  P5 -- "yes" --> B189
  P6{"&quot;liquidity&quot;<br/>crates/plugins/portfolio/src/wire.rs:20"}
  B190["B190 &quot;liquidity&quot; arm"]
  E0 --> P6
  P6 -- "yes" --> B190
  P7{"&quot;staking&quot;<br/>crates/plugins/portfolio/src/wire.rs:21"}
  B191["B191 &quot;staking&quot; arm"]
  E0 --> P7
  P7 -- "yes" --> B191
  P8{"&quot;withdrawTickets&quot;<br/>crates/plugins/portfolio/src/wire.rs:22"}
  B192["B192 &quot;withdrawTickets&quot; arm"]
  E0 --> P8
  P8 -- "yes" --> B192
  P9{"_<br/>crates/plugins/portfolio/src/wire.rs:23"}
  B193["B193 default arm"]
  E0 --> P9
  P9 -- "yes" --> B193
```

```mermaid
flowchart TD
  E0(["portfolio::parse_response"])
  P1{"json::parse(body).map_err(&#124;_&#124; ())?<br/>crates/plugins/portfolio/src/wire.rs:99"}
  B203["B203 propagate error"]
  E0 --> P1
  P1 -- "yes" --> B203
  P2{"let Json::Object(root_entries) = &amp;root else<br/>crates/plugins/portfolio/src/wire.rs:100"}
  B204["B204 missing value"]
  E0 --> P2
  P2 -- "yes" --> B204
  P3{"root.get(&quot;timestamp&quot;).and_then(Json::as_str).ok_or(())?<br/>crates/plugins/portfolio/src/wire.rs:103"}
  B205["B205 propagate error"]
  E0 --> P3
  P3 -- "yes" --> B205
  P4{"parse_iso8601(timestamp_text).ok_or(())?<br/>crates/plugins/portfolio/src/wire.rs:104"}
  B206["B206 propagate error"]
  E0 --> P4
  P4 -- "yes" --> B206
  P5{"root.get(&quot;sections&quot;).ok_or(())?<br/>crates/plugins/portfolio/src/wire.rs:105"}
  B207["B207 propagate error"]
  E0 --> P5
  P5 -- "yes" --> B207
  P6{"let Json::Object(section_entries) = sections_value else<br/>crates/plugins/portfolio/src/wire.rs:106"}
  B208["B208 missing value"]
  E0 --> P6
  P6 -- "yes" --> B208
  P7{"let Some(section) = section_from_str(name)<br/>crates/plugins/portfolio/src/wire.rs:116"}
  B209["B209 section section_from_str guard"]
  E0 --> P7
  P7 -- "yes" --> B209
  P8{"matches!(key.as_str(), &quot;timestamp&quot; &#124; &quot;sections&quot; &#124; &quot;wallet&quot;)<br/>crates/plugins/portfolio/src/wire.rs:125"}
  B210["B210 key as_str guard"]
  E0 --> P8
  P8 -- "yes" --> B210
  P9{"let Some(section) = section_from_str(key)<br/>crates/plugins/portfolio/src/wire.rs:128"}
  B211["B211 section section_from_str guard"]
  E0 --> P9
  P9 -- "yes" --> B211
  P10{"Some(items)<br/>crates/plugins/portfolio/src/wire.rs:130"}
  B212["B212 Some arm"]
  E0 --> P10
  P10 -- "yes" --> B212
  P11{"None<br/>crates/plugins/portfolio/src/wire.rs:133"}
  B213["B213 None arm"]
  E0 --> P11
  P11 -- "yes" --> B213
  P12{"let Some(items) = value.as_array()<br/>crates/plugins/portfolio/src/wire.rs:137"}
  B214["B214 else-if guard"]
  E0 --> P12
  P12 -- "yes" --> B214
```

<!-- retired: B01, B02, B03, B04, B05, B06, B07, B08, B09, B10, B11, B12, B13, B14, B15, B16, B17, B18, B19, B20, B21, B22, B23, B24, B25, B26, B27, B28, B29, B30, B31, B32, B33, B34, B35, B36, B37, B38, B39, B40, B41, B42, B43, B44, B45, B46, B47, B48, B49, B50, B51, B52, B53, B54, B55, B56, B57, B58, B59, B60, B61, B62, B63, B64, B65, B66, B67, B68, B69, B70, B71, B72, B73, B74, B75, B76, B77, B78, B79, B80, B81, B82, B83, B84, B85, B86, B87, B88, B89, B106, B107, B108, B109, B110, B111, B112, B113, B114, B115, B116, B117, B118, B119, B120, B121, B122, B123, B124, B125, B126, B127, B128, B129, B130, B131, B132, B133, B134, B135, B136, B137, B138, B139, B140, B141, B142, B143, B144, B145, B146, B147, B148, B149, B194, B195, B196, B197, B198, B199, B200, B201, B202, B215, B216, B217, B218, B219, B220, B221, B222, B223, B224, B225, B226, B227, B228, B229, B230, B231, B232, B233, B234, B235, B236, B237, B238, B239, B240, B241, B242, B243, B244, B245, B246, B247, B248, B249, B250, B251, B252, B253, B254, B255, B256, B257, B258, B259, B260, B261, B262, B263, B264, B265, B266, B267, B268, B269, B270, B271, B272, B273, B274, B275, B276, B277, B278, B279, B280, B281, B282, B283, B284, B285, B286, B287, B288, B289, B290, B291, B292, B293, B294, B295, B296, B297, B298, B299, B300, B301, B302, B303, B304, B305, B306, B307, B308, B309, B310, B311, B312, B313, B314, B315, B316, B317, B318, B319, B320, B321, B322, B323, B324, B325, B326, B327, B328, B329, B330, B331, B332, B333, B334, B335, B336, B337, B338, B339, B340, B341, B342, B343, B344, B345, B346, B347, B348, B349, B350, B351, B352, B353, B354, B355, B356, B357, B358, B359, B360, B361, B362, B363, B364, B365, B366, B367, B368, B369, B370, B371, B372, B373, B374, B375, B376, B377, B378, B379, B380, B381, B382, B383, B384, B385, B386, B387, B388, B389, B390, B391, B392, B393, B394, B395, B396, B397, B398, B399, B400, B401, B402, B403, B404, B405, B406, B407, B408, B409, B410, B411, B412, B413, B414, B415, B416, B417, B418, B419, B420, B421, B422, B423, B424, B425, B426, B427, B428, B429, B430, B431, B432, B433 -->

<!-- branch-map: {"version":1,"mode":"6c218ec49ceb3497e0c0fe25","ignored":["0164e2211d6243defb61450d","0259950e2e0bbbad1048b6dd","025c4204c05a92909aa96a47","025e0dfdd10adf832101a515","038f27669eb99cc4638b8096","0392a1230677252157b2c3df","04102146a491e34b4acd981f","057ca90b5c4765d34d5baaa4","05ae29a5c4653273985e7516","05c70ace33d439f4600e8989","06ecee08005c5b0c1a84f642","076094272c143f6d24872b5f","07f3b5077816808f9d3d0147","0a99e311dd783add964108c6","0bbf05fb380a6970a53df561","0be39b19820bdea2c1d3569a","0c06c1f57f9563ae097074cf","0c261b1379031b7ddef8b7a9","0d3a17cbb438b76ca15c0318","0ea83c38a1ddc558225dae19","0edd5ff5f9ae0a77c5c3710e","0fc00ec719d930b448e31a23","1065f16763931d779bfbc8ee","10aa1b00df6ab756e0d088a8","115e86135194770d57546378","115e86135194770d57546378","115e86135194770d57546378","1205727b7e8e8def7d8a2572","1243e05a85cd57b682286e5e","12a05fbb8a2d4e09fa31cecf","1306d57018fc4432bacc69d6","13a5793a587f344bb69bf47c","13dd4bf8fe77f63e964411d6","13fb9e9bc93202c5f47d6a78","1457211f0bfabba9e5887658","153bc38a3493b0d954bf56c2","1561750c8823ac457bf56b3e","169e503fb8cc0ea079fec1ce","1703e57a8d3d9a774bd28ef6","1775811306d5d6475169bfc6","17a738a1661ab412a0a117cf","18843e0751253202ba9279bc","18d930b0be3de6e3c7f9a04c","1a0051c4c108ffa67d5e3a24","1a17f939c67295da87209d31","1b717b0d60413ee95d7dcda4","1c617c27eb5775f2295798b0","1d15a7f4ea9aa1aed051d0d5","1e154b53ac651a5f143b1ccf","1ef3911a3c385c505de0ab8c","1f1c61a571636e55e902650d","203ce394ad6d51607fdb03d7","21225238896e0111538f4b26","21c631c69e7a7889816507db","21d058153a1597e8d55965e7","21d058153a1597e8d55965e7","21d058153a1597e8d55965e7","2280eb8ca6c0124ab417691b","2352c502171912619795427b","23d38b5744197fd150a46be2","246fc6c257da10a5f3d39cc5","24f31bfa0d68a3a51243cf5e","25cc8614f5916702879a4a31","27365e61e8a725f569376c67","27dd4328af70920d9b8fe030","282d7594f8d4229862ee1832","28a1e2a8f5aa39c030c4bde1","28e80a109ad6471959468818","2a849593a312c698050419aa","2b5689273dbd89aead4c854d","2cb7c45c7731b525ffc35047","2d69e9f50ad6a120c15cbd89","2deabbb890b8e88836501886","2fda5b75ffe024c8129caaef","2ff927161b34c690637403f4","31457640ed484e375c5255cc","3216cfaae366ae3a41680b4e","32fcc087476f4ffc7738c535","33683bf8d030c8f9383f5e51","3405749582666a23b9985cf5","3419e01523c2fe833836de72","34bf6aaa7883eb959adb4507","3517ad9595298afaf5ab0913","358b7833f0a48870057336a5","35951a52f063c689f07284b3","36aa68f0c3b08261d4701b99","36eff088f2480cb2bc7e9eac","36f35b076813635564c179e0","38b51b59c3fcc6c0f3e84cc3","39bd7fc36fa457ae4b6afd69","3b68ad4d87fe7a0dcab35ff7","3bd9187e620a0a85f0dc99d9","3c19316440104be03b81ad95","3cd7523d6bb319467a1efae9","3d72216daa05f3a3607f84c5","3e822022d065a4daa7b4671b","3eb1c851a9f74c7ec207ee24","3ee84e77a6fb7bc6a3af1d46","3f8478ee0a975df309ae8e6c","40b0ebd40d4b43ab646aa5f5","412833b664d8c563ef31cbb6","439f7470bf1f3f92cb488e3b","43c94955f16a78095eefdd8f","448490d9c56ec92de7c391a1","4537c760eb4ccf95f53d2c9d","45e2e9711ef08d868f50c483","46ea93fa1f6478be621bd712","4782d12930ea341596f232cd","491c6c3d9bd83b8320a28c27","4926904783b0c6ac3c2c2b13","49c94372f4fdd4695da73eb7","4a0dd252af0cf07dbe64d06b","4b0cf54f31e3a277e5dd6712","4b3c28f0d135be108bedbe6d","4c5bc0e0b5a30844d577c88e","4d12a0c3bc4a1ae4f29b3344","4dbd3718b0be548fa1407f8b","4f724f5e8af728f2f2261026","4fa948dc436be4439f715572","4fe5c23a41414fae39f2df3d","5013888fdf71fc2b0e469f74","5058e551548bbb8d1b17c40d","5065a89aa18c1600d566840a","50b87607dc9683ec32bdecc3","50c495b2af8cb136e4a8bf06","50cd9752b4415a78451e20a6","50f19904a25206a404b2de09","514e23af09b8f9f3fc68d7a5","522c25b27cdf847cd63df750","5354dd410e01d89e097590c2","53fdf575a3fc7d35333d0ed6","56f1a37bc246f1885e04e50f","571d004032cee786dd4536e8","585798ab137a9879a49fb392","595bcdd3793f797224409165","5b64548bb92f1db5afb01cea","5cfc556387f74aee98369671","5d81c3e75b55e04e23ec8d4d","5e0562f1eef8253f92449519","5e2afc23b1e47bffb3d652a8","5e9154f28c7e282ae16d086d","5f9198863695a5ef28cb2314","6219389b63f51487693c014e","636c0e0b0529763d3e21c357","6443e920f265a5ca8e20bd38","654e479082add9dd58702fe2","663196eeea7bc78e55b4432a","67e1316bb03ae1c05b31728a","67fb2dd84923b34ffb95485c","683c7fdc9aa6dea635d1522a","68972888d8663a43ae2c1de9","6a1554826fda33182ed7c2d8","6a27933cb81ab900267e4736","6a38d73aa2fcca82d271036e","6b67aac4bad0168a6714a441","6ba38c1884fa2df0eea38f49","6cb5d9139bd052480c05708b","6d9c82d29da10293e6cd3fbf","6de00c53c1f8c1e04985d2ac","6f4e70d0a556f1b3ba3ddcf2","6f93de3810ec8fb01c917c2c","708947a0ce0e6cb3a1b51e1d","70907a13046e5e3e14af471e","70ef51a2e5838ff413c148ee","7102ee6ba58860e811bfc115","739e7d790a915f68294973ae","73be4d41ac303ceb8fcc7d69","75149dad5dfc95b23cfcded6","75de2f2133752985359d26ca","7611af095a1b59fd6fe68edd","76493f948b94d20dac45f89f","78753aef6916e5fcb306d2bf","79ae9f7ef8681d17a5cb52db","79e54e45f44fa5c7faee970c","7a2d871d0c8334ca5b3a9049","7a561be0796b15fa9f4d7140","7b0b707815ce6be737249e3a","7c289df27da0e4b5ef61599c","7e7fb4060de68c4fbe380916","7e8a9d055fc03d014cb5406d","804fbc583f4a079869facc09","80ae4da813c48c31379030a9","81c38db1aea5e768c8a7730c","82b5e809ee10897c0f09bf30","82ef631167090662d0586788","8316b466d6b403905add553c","848ddcedf200afe518befcaa","84d5a66ba50a39955058fc1f","86584720dbeaf96ac528da1f","887ab302bb173e4b825edc55","88b00b34569ebc63ae012928","88bdcae037814a877d9dccb1","89b4c43192002907619594ef","8a927b51458a41bb4d4466bf","8aecc01ca71dfc6b697c744f","8bc880bfedc9449dc18b57b7","8c0171964e2913b57e13b12d","8cac8faa095e1207a827c008","8d18269f72b45b13953c038e","8e5889b94b8a637cda65aaa3","8eadc2798836cd9e28392ac7","8eae842d6b17ff0f7c5f639e","8f25c63a9640563ad8c73355","8f9b8f2e58e3955fe9a589c8","9039fcadc6ddce2e74af28fb","908f7677729c759139137ccf","912921d9f3fefd74cc516cc9","9190728a7e7b34c6fb2bbec6","931ad8234e00d834e43f7803","9404c7c262da40a34dc06c5d","9411fee934ddc1dc32b541ed","947242efb90e19d89d99ee14","94a2d0cdd3c674399ab5ca0e","975e9fb62595c2d42c061dbf","9763504c1f3a59073205591c","981a1bd81a8ff573da377c20","9939edc9428bb1423812ed16","9947db69a185f036f30d9586","9c25bb450d7037d81274433d","9c48551f3849609fb404fff8","9c668a8aa1355c8295f92059","9e4fcca59ac16810ac372fac","9f0c0a515d697d3cf61beed8","9fce4bcebc92e8fa3a82cba8","a0e87d9128a36a4c2cf68096","a0e87d9128a36a4c2cf68096","a0e87d9128a36a4c2cf68096","a18bd414da670c5385ebb862","a1a120a9b40b4895cfadc50c","a1d7aa2e73f0d8d9a5c99ae9","a1e9043414ddd351b1942156","a315e02edbfe243a6565fc7c","a350ed57cdce1adfabb10204","a4481e64c250373bbc06a141","a4ec8c0954ca3ae977231f44","a4ec8c0954ca3ae977231f44","a4ec8c0954ca3ae977231f44","a57282b41e09b08fb9bfc712","a5b611f0872c73788d41a563","a6c26daf608a27b47a5fcedf","a722bf00b54915f062c114b7","a760a5e982a965b5d06f53f7","a7bd1bf937c0cdd5f4ab79aa","a8fcfdc3f732898f3fa7d21a","a941335e0a76ab3343e36e72","a9add6b155eb63fe647071a4","a9b3c7db65b22093de236fb4","aa02f2e6d7d22be254fd9342","aa25c53bfeea5660ee62ad51","aa374a7827524211f4c6c2d5","aa6dfd69d536e4333eb7f0df","aa8a8c7c7de13ba78de58f0a","aa9bc8c6fb6d46d2dff8a684","aaadc2c085c6b56954ff2ec1","aaf63ba717ec1853b455bfc1","ac08dff7ead3de9e525f744b","ac4f61430baf2838121cfb30","ac969cf9405662dd782a5b7c","ad8c9ba41116bc875cf04088","ae28a4cba9eb4e12004cf88a","ae6c29a1726232ed398e5e58","ae7ebf44358a016599fa0216","aec8b3f6016b0c9b39588a60","af1d3ec9b29760cce7fdc0fc","af807a7403c48c1d2cf0f090","b03cdf3036532ca77ee6486f","b12d717d83403b1357241ea7","b2f1038c5800646ae46b19f5","b324e4ed2785d8e314dc1b0d","b48c9f3d168253d336a15b74","b62aac87a51f8c3fc3fc48eb","b6a85d5f374aa0331e8b6d3a","b70dc09cacb25588d7accd6e","b70e399c657f6736dec8c9d7","b83d2a0a0f1508b94432e0b7","b96413161335f76f0c8c9381","ba4e809b3de3fed93a1b54ff","ba5df031ec1585e6e75f65d2","bb0e47fb093666d08a3f2454","bb80a92c0f26b381f05c785b","bb82d55611d3b02cdeae6aa4","bb937aa11c8490828753fa9e","bd25db44a541fb1e5287ecce","bd31b35338119fbe604dab5f","bdfd8477a45e9a18333933d8","be161f3699c9784d3d21f84d","be69cc058c082504b7ff8cf3","beb1228146525373efe99a9a","c0cdc889c8b371ff0486f600","c1b55bd710313728fb42ee84","c23e375a65210c0d9c8551b4","c27c9786e6dfafd35bbf39ea","c2d47e8b390c8e34ee1a620f","c32fe60c3389d4fddf86274a","c3d513e6bc142a316c877b37","c3ee2c0a5c5cbb4a453d8bad","c5d49524c9a6a57c622484af","c7a24d31117e78c67c5c572e","c7ff8fb9f208667ca8fb8b8b","caae66d350813421664ba465","cb98e971f11cf0cf92ba200c","cb9943267b06684fd9ef14d1","ce10b150da6dd4da7c69e486","ce4acf899ba0324cfae2b170","ceeedf62e88fb8f918bac911","d007b548020a7522d80bb6ee","d04b1f80bc2802fb62d3fe0c","d284fd00ba4a8c2a00cd3143","d40fe0f76c17f8055bcb67be","d51413f97a4f066a5c1bc0a4","d56bb7e74a5bce21f54fb484","d6a67bd8c301baf0c1cccb3a","d6ba69e94d3e115526664acb","d6e97efaddf191ab0b54de9b","d78f8ddb706c8b3ba050d010","d7d365b777e81db7b072072f","dc877f1fb373df1fbfd0d560","de20c5c32bb502d5bc8131f0","e062adcd4b022f3cdaa2750c","e09eba82d76f950a7f63db40","e09ff994c0ea21a32198e77e","e12a80b24166e2cb25d4938d","e35808a600e19c37782d12ca","e37efee732b009da7c553830","e469072cfa3d8f8715147a51","e49160d2cd927d9bbfe4135e","e5255e9fa01fabbb6efdd65b","e53df9e17de91e141570474a","e822a0f7eaa2173314a9e397","e836402af3c17aab6fad716e","eb7440934b387a14da1d6264","edf480188bf749f52b9b20ea","ee07dea1583a784fd46e201f","ee5c9fabbe08683684c8b576","efbae50104816e1fabbe16a2","f02fbcb82dbe0e29414402bc","f0381a1ee49c795679c6969c","f17baae859d085f58b7bb763","f1971a93bd9f621b05f0c41f","f2e878765796fda786f103f4","f30b11b213920ae8f6a6de4c","f30c4e5cf5d82a6ab56dcb46","f33a2f2bdee1aa54dcd87cd7","f3a7d2783560ac3a7ba355a8","f3ae6dfb1091d8030263ed9d","f562ce721cdc4505e40608be","f566b102bbe6a4ba9919edb6","f59876de95ee290060ba5cb1","f59b004e20fde4bb17b388ba","f6b8ea8733e62e229e1a2f5e","f7e0266e86592132bcc53d15","f814737e367e9b78c1a95eb4","f94c4328f927b235028b23a2","f9c69d3c8ef172eb722d0cec","f9ce55c9240d8c2336c2c3ae","f9f5540749fa8ec93a23140e","fc2082b1bc21a8382e7b7906","fca0c3874363a23b828b51cc","fd92959b1a7e1423ef6e4410","fee2b5683f77e6a3afa2c0ce","ffafc227e15a9ebb73ec600e"],"rows":{"B90":["498004feb500aeb21f736d5c","abd23d8548a4515466baaec1"],"B91":["d4021280874b2b5f75a89e60","4b56b627a3bce8065972410e"],"B92":["498004feb500aeb21f736d5c","ba554a2dd1cd7d1f90751760"],"B93":["0f2b683536e961c4e0389c9d","7d014ae1b7e0962fcff2e70e"],"B94":["0f2b683536e961c4e0389c9d","76cd9d392ff78c162eb2d6bb"],"B95":["0f2b683536e961c4e0389c9d","bddb05efd390d6bafab079c6"],"B96":["0f2b683536e961c4e0389c9d","16f64335d4a22cfd9d225609"],"B97":["498004feb500aeb21f736d5c","cf6d9d7297e8f56d7e63c04c"],"B98":["498004feb500aeb21f736d5c","70763d66061e742d0d5f78d4"],"B99":["0f2b683536e961c4e0389c9d","11d144704ba5574b8e1f5197"],"B100":["0f2b683536e961c4e0389c9d","8e2c223a9794717e056b1e80"],"B101":["0f2b683536e961c4e0389c9d","2d814eeae369049c9db81a8b"],"B102":["0f2b683536e961c4e0389c9d","094ffb1cc130c59ccbb07a0f"],"B103":["0f2b683536e961c4e0389c9d","48165efb149e42a83eab9cc0"],"B104":["0f2b683536e961c4e0389c9d","2cffbecfccdf0147e72b9183"],"B105":["0f2b683536e961c4e0389c9d","f039c208882ed10f920ec8f2"],"B150":["93f21c8d0ca753e620721110","9f1d30df9e0eccccf7ceef54"],"B151":["93f21c8d0ca753e620721110","a72653ebb7e557148e61ad63"],"B152":["93f21c8d0ca753e620721110","b34f9015e425682ad30d7f43"],"B153":["93f21c8d0ca753e620721110","a452dd8ce6cbe3216ff1eeec"],"B154":["93f21c8d0ca753e620721110","cd137eddc78b2e5fdef9173d"],"B155":["93f21c8d0ca753e620721110","4509dc0207b8bc5722ae0325"],"B156":["93f21c8d0ca753e620721110","2d096f7c554fd21f210faba1"],"B157":["7955eea7d5416538cf30b74a","5675bd4e0369c4530a3bbc46"],"B158":["7955eea7d5416538cf30b74a","481776a78ae048481852b7b0"],"B159":["7955eea7d5416538cf30b74a","eb4796cacf3ff3cd13c6404e"],"B160":["7955eea7d5416538cf30b74a","dcbee4d6e51ee646ba493559"],"B161":["7955eea7d5416538cf30b74a","8636b62ba8da5be7c23d42db"],"B162":["7955eea7d5416538cf30b74a","261d9240d5d9e0088a8dfeb1"],"B163":["7955eea7d5416538cf30b74a","a53e2bfc27ec163d122a90bd"],"B164":["7955eea7d5416538cf30b74a","0c3d25edd451b542be7742f0"],"B165":["e8eface1b732b7f285c26c78","1b8b41e0f34b9817104e1f03"],"B166":["e8eface1b732b7f285c26c78","782ac7a4b7f2fb876c6ca72c"],"B167":["e8eface1b732b7f285c26c78","e01aabf071287128c61b4a38"],"B168":["e8eface1b732b7f285c26c78","7723e5840e9254995a13affb"],"B169":["e8eface1b732b7f285c26c78","e3f16409499a7d16483d09dd"],"B170":["e8eface1b732b7f285c26c78","f5169478bbe96c2e4ceb252c"],"B171":["e8eface1b732b7f285c26c78","238493bea6bde7ad6a91a822"],"B172":["e8eface1b732b7f285c26c78","d1610a156ffe55023f34d1ac"],"B173":["02e18ed480765be5ccf4631b","b62a6e6deb904eaeca51ce1c"],"B174":["02e18ed480765be5ccf4631b","b90db87fe7b900290eeb48ea"],"B175":["02e18ed480765be5ccf4631b","484c64a1a27d76affe1843e2"],"B176":["c5492cf9d10aff690f779566","50a8415485fdcc11338f1c47"],"B177":["c5492cf9d10aff690f779566","0511429123d6afd95b5a7930"],"B178":["c5492cf9d10aff690f779566","13b21e27cb97ebe82bd459a7"],"B179":["c5492cf9d10aff690f779566","5e9469078e290a64d790f9ff"],"B180":["c5492cf9d10aff690f779566","155201677fcc19fdd681acfc"],"B181":["c5492cf9d10aff690f779566","80236afef4502d59d1f8aa13"],"B182":["413d47d95234d8421665c060","fc28ca07a4bdcf9007062c13"],"B183":["48ef486b6c3796b8f8494506","6bb6f43b70a5a6c179291193"],"B184":["413d47d95234d8421665c060","784eb7e1da4aba5f7c5001a4"],"B185":["241e6bcb0d7d25cf69971240","49a8581cb46a05c7f1e6a0b2"],"B186":["241e6bcb0d7d25cf69971240","7ba57fd3bc6f8967e6153e7f"],"B187":["241e6bcb0d7d25cf69971240","99f8cbe6a803169e7ed6a38a"],"B188":["241e6bcb0d7d25cf69971240","7664fc0bf9f48a7b2c1e9c1a"],"B189":["241e6bcb0d7d25cf69971240","0b3bcd06bd4ee46f6b2bd1fb"],"B190":["241e6bcb0d7d25cf69971240","119dc96a3733929f41ffcf1e"],"B191":["241e6bcb0d7d25cf69971240","ead6c20e6ef20495a3f54407"],"B192":["241e6bcb0d7d25cf69971240","bfeb5b6765f795d25ebf0845"],"B193":["241e6bcb0d7d25cf69971240","d4e77bf08905a95bd08166a4"],"B203":["ecfd5e1b3c471a09269b910e","3df63439a1c9dffe8c877d8a"],"B204":["dc45d2a7828e4af14c5089e3","9663a9ae35ea7c2aedfe3fb7"],"B205":["ecfd5e1b3c471a09269b910e","33da56c7da62717be84ff941"],"B206":["ecfd5e1b3c471a09269b910e","77510814e7a7aa5c73016132"],"B207":["ecfd5e1b3c471a09269b910e","ec579c838cc10e9c8aeae745"],"B208":["dc45d2a7828e4af14c5089e3","bec48b15fdbd457b1d308b84"],"B209":["ed7060e9e77f16ec87214b58","8974fa4b82ba8976854ca899"],"B210":["ed7060e9e77f16ec87214b58","4901973d174c1f43766d1ba7"],"B211":["ed7060e9e77f16ec87214b58","e746289ec770015359611888"],"B212":["49a30ce651bcacbcf888afc2","7aea251e295810608ed43c28"],"B213":["49a30ce651bcacbcf888afc2","764d6dcbc19c0e83d2caa2ca"],"B214":["2aa2f5f81fde96cd051263d5","479cf353bbfdc010f6946cae"]}} -->
<!-- generated: 3cbaca444ece0ea7c6f96d0691fc12ff3de83b0b @ 2026-12-26 -->
<!-- study:end -->
