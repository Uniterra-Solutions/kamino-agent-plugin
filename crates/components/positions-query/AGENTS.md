# positions-query

`kamino-agent-component-positions-query` owns the query task state machine, coverage reduction, report sealing, and gap codes; it only consumes replies from sources injected by the Host and does no I/O. It depends on `kernel`, `data`, and `task-contract`.

## Entries and contracts

- `QueryTask`/`QueryTaskSession`/`QueryStart`/`QueryReply`/`query_flow`, state machine in `src/query_task.rs` (`machine!`).
- Session: `start_query`, `accept_reply`, `accept_collect_reply`, `accept_metrics_reply`, `on_collected`, `seal_and_terminal`; gap mapping `issue_from_safe_error`, seal-stage rules in `src/query/seal.rs`.
- Only `query_task` is public; `query`/`results` internal modules are constrained by compile_fail and negative tests.

<!-- study:begin -->

## Branches

| id | branch | behaviour (observable) | trigger (citation) | site | example | notes |
| --- | --- | --- | --- | --- | --- | --- |
| `B236` | Start arm | value matches `QueryTaskInput::Start { start, plan }`; arm yields `self.start(start, plan)` | `QueryTaskInput::Start { start, plan }` | `crates/components/positions-query/src/query_task.rs:81` | a value like `QueryTaskInput::Start { start, plan }` | pure |
| `B237` | Next arm | value matches `QueryTaskInput::Next`; arm yields `self.next()` | `QueryTaskInput::Next` | `crates/components/positions-query/src/query_task.rs:82` | a value like `QueryTaskInput::Next` | pure |
| `B238` | AcceptReply arm | value matches `QueryTaskInput::AcceptReply(reply)`; arm yields `self.accept_reply(reply)` | `QueryTaskInput::AcceptReply(reply)` | `crates/components/positions-query/src/query_task.rs:83` | a value like `QueryTaskInput::AcceptReply(reply)` | pure |
| `B239` | Cancel arm | value matches `QueryTaskInput::Cancel`; arm yields `self.cancel()` | `QueryTaskInput::Cancel` | `crates/components/positions-query/src/query_task.rs:84` | a value like `QueryTaskInput::Cancel` | pure |
| `B240` | RejectDispatch arm | value matches `QueryTaskInput::RejectDispatch(error)`; arm yields `self.reject_dispatch(error)` | `QueryTaskInput::RejectDispatch(error)` | `crates/components/positions-query/src/query_task.rs:85` | a value like `QueryTaskInput::RejectDispatch(error)` | pure |
| `B241` | ObserveIntruder arm | value matches `QueryTaskInput::ObserveIntruder(reply)`; enters this arm and continues | `QueryTaskInput::ObserveIntruder(reply)` | `crates/components/positions-query/src/query_task.rs:86` | a value like `QueryTaskInput::ObserveIntruder(reply)` | pure |
| `B242` | Completed arm | value matches `ProcessResult::Completed(binding)`; arm yields `binding.clone(), ProcessResult::Refused(_) \| ProcessResult::Unavailable(_) \| ProcessResult::Failed(…` | `ProcessResult::Completed(binding)` | `crates/components/positions-query/src/query_task.rs:102` | a value like `ProcessResult::Completed(binding)` | pure |
| `B243` | Failed arm | value matches `ProcessResult::Refused(_) \| ProcessResult::Unavailable(_) \| ProcessResult::Failed(_)`; arm yields `Binding::unbound(Revision::INITIAL), };` | `ProcessResult::Refused(_)             \| ProcessResult::Unavailable(_)             \| ProcessResult::Failed(_)` | `crates/components/positions-query/src/query_task.rs:103` | a value like `ProcessResult::Refused(_) \| ProcessResult::Unavailable(_) \|…` | pure |
| `B244` | Unbound arm | value matches `StartOutcome::Unbound(error)`; enters this arm and continues | `StartOutcome::Unbound(error)` | `crates/components/positions-query/src/query_task.rs:108` | a value like `StartOutcome::Unbound(error)` | impure ; partial: helper start_query |
| `B245` | SettingError arm | value matches `StartOutcome::SettingError(error)`; enters this arm and continues | `StartOutcome::SettingError(error)` | `crates/components/positions-query/src/query_task.rs:120` | a value like `StartOutcome::SettingError(error)` | impure ; partial: helper start_query |
| `B246` | Started arm | value matches `StartOutcome::Started(mut session)`; arm updates: self.pending = session.take_dispatches().into() | `StartOutcome::Started(mut session)` | `crates/components/positions-query/src/query_task.rs:132` | a value like `StartOutcome::Started(mut session)` | impure ; partial: helper start_query |
| `B247` | dispatch pending guard | when `let Some(dispatch) = self.pending.pop_front()` holds; caller receives `QueryTaskOutcome::DispatchRequired(dispatch)` | `let Some(dispatch) = self.pending.pop_front()` | `crates/components/positions-query/src/query_task.rs:141` | input with `let Some(dispatch) = self.pending.pop_front()` true | impure ; partial: helper pop_front |
| `B248` | missing value | when `let Some(session) = self.session.as_ref() else` does not match; caller receives `QueryTaskOutcome::ReportReady(QueryTaskReport { report, contract_errors: vec![error], })` | `let Some(session) = self.session.as_ref() else` | `crates/components/positions-query/src/query_task.rs:144` | input missing `let Some(session) = self.session.as_ref() else` | state |
| `B249` | terminal session guard | when `let Some(terminal) = session.terminal().cloned()` holds; caller receives `match terminal { QueryTerminal::Complete(report) \| QueryTerminal::Partial(report) \| QueryTer…` | `let Some(terminal) = session.terminal().cloned()` | `crates/components/positions-query/src/query_task.rs:157` | input with `let Some(terminal) = session.terminal().cloned()` true | impure ; partial: external read session |
| `B250` | Error arm | value matches `QueryTerminal::Complete(report) \| QueryTerminal::Partial(report) \| QueryTerminal::Error(r…`; arm yields `QueryTaskOutcome::ReportReady(QueryTaskReport { report` | `QueryTerminal::Complete(report)                 \| QueryTerminal::Partial(report)                 \| QueryTerminal::Error(report)` | `crates/components/positions-query/src/query_task.rs:160` | a value like `QueryTerminal::Complete(report) \| QueryTerminal::Partial(re…` | impure ; partial: external read terminal |
| `B251` | Cancelled arm | value matches `QueryTerminal::Cancelled`; arm yields `QueryTaskOutcome::Cancelled { contract_errors: session_errors, }, };` | `QueryTerminal::Cancelled` | `crates/components/positions-query/src/query_task.rs:166` | a value like `QueryTerminal::Cancelled` | impure ; partial: external read terminal |
| `B252` | missing value | when `let Some(session) = self.session.as_mut() else` does not match; caller receives `QueryTaskOutcome::ReportReady(QueryTaskReport { report, contract_errors: vec![error], })` | `let Some(session) = self.session.as_mut() else` | `crates/components/positions-query/src/query_task.rs:190` | input missing `let Some(session) = self.session.as_mut() else` | impure ; partial: helper as_mut |
| `B253` | error origin_violation guard | when `let Some(error) = origin_violation(&reply)` holds; caller receives `QueryTaskOutcome::ReportReady(QueryTaskReport { report, contract_errors, })` | `let Some(error) = origin_violation(&reply)` | `crates/components/positions-query/src/query_task.rs:203` | input with `let Some(error) = origin_violation(&reply)` true | impure ; partial: helper origin_violation |
| `B254` | disposition ReplyDisposition guard | when `disposition != ReplyDisposition::Accepted` holds; caller receives `QueryTaskOutcome::ReportReady(QueryTaskReport { report, contract_errors, })` | `disposition != ReplyDisposition::Accepted` | `crates/components/positions-query/src/query_task.rs:221` | input with `disposition != ReplyDisposition::Accepted` true | pure |
| `B255` | missing value | when `let Some(session) = self.session.as_mut() else` does not match; caller receives `QueryTaskOutcome::Cancelled { contract_errors: Vec::new(), }` | `let Some(session) = self.session.as_mut() else` | `crates/components/positions-query/src/query_task.rs:246` | input missing `let Some(session) = self.session.as_mut() else` | impure ; partial: helper as_mut |
| `B256` | missing value | when `let Some(session) = self.session.as_ref() else` does not match; caller receives `QueryTaskOutcome::ReportReady(QueryTaskReport { report, contract_errors: vec![error], })` | `let Some(session) = self.session.as_ref() else` | `crates/components/positions-query/src/query_task.rs:258` | input missing `let Some(session) = self.session.as_ref() else` | state |
| `B257` | next_step is_empty guard | when `!next_step.is_empty()` holds; state updates: issue.next_step = next_step.to_string() | `!next_step.is_empty()` | `crates/components/positions-query/src/query_task.rs:295` | input with `!next_step.is_empty()` true | pure |
| `B258` | CollectPortfolio arm | value matches `TaskKind::CollectPortfolio`; arm yields `( SourceOrigin::PortfolioApi, "portfolio task returned evidence from an unexpected source type", )` | `TaskKind::CollectPortfolio` | `crates/components/positions-query/src/query_task.rs:323` | a value like `TaskKind::CollectPortfolio` | pure |
| `B259` | CollectKlend arm | value matches `TaskKind::CollectKlend`; arm yields `( SourceOrigin::KlendProgram, "KLend task returned evidence from an unexpected source type", )` | `TaskKind::CollectKlend` | `crates/components/positions-query/src/query_task.rs:327` | a value like `TaskKind::CollectKlend` | pure |
| `B260` | CollectMetrics arm | value matches `TaskKind::CollectMetrics`; arm yields `( SourceOrigin::MetricsApi, "metrics task returned evidence from an unexpected source type", )` | `TaskKind::CollectMetrics` | `crates/components/positions-query/src/query_task.rs:331` | a value like `TaskKind::CollectMetrics` | pure |
| `B261` | default arm | value matches `_`; arm yields `return None, }; if reply.evidence.source.origin != expected.0 { Some(contract_violation(expected.1))` | `_` | `crates/components/positions-query/src/query_task.rs:335` | a value like `_` | pure |
| `B262` | reply evidence guard | when `reply.evidence.source.origin != expected.0` holds; takes this branch and continues with the branch result | `reply.evidence.source.origin != expected.0` | `crates/components/positions-query/src/query_task.rs:337` | input with `reply.evidence.source.origin != expected.0` true | pure |
| `B263` | fallback branch | when no earlier guard holds; takes this branch and continues with the branch result | `!(reply.evidence.source.origin != expected.0)` | `crates/components/positions-query/src/query_task.rs:339` | input that matches none of the earlier predicates | pure |
| `B264` | CollectMetrics arm | value matches `TaskKind::CollectPortfolio \| TaskKind::CollectKlend \| TaskKind::CollectMetrics`; enters this arm and continues | `TaskKind::CollectPortfolio \| TaskKind::CollectKlend \| TaskKind::CollectMetrics` | `crates/components/positions-query/src/query_task.rs:346` | a value like `TaskKind::CollectPortfolio \| TaskKind::CollectKlend \| TaskK…` | pure |
| `B265` | default arm | value matches `_`; arm yields `"external result type is not a dispatched query task and was ignored", } }` | `_` | `crates/components/positions-query/src/query_task.rs:349` | a value like `_` | pure |
| `B266` | NotConfirmed arm | value matches `SafeErrorCode::InvalidInput \| SafeErrorCode::SensitiveInput \| SafeErrorCode::NotConfirmed`; arm yields `( IssueCode::InvalidInput` | `SafeErrorCode::InvalidInput         \| SafeErrorCode::SensitiveInput         \| SafeErrorCode::NotConfirmed` | `crates/components/positions-query/src/results.rs:8` | a value like `SafeErrorCode::InvalidInput \| SafeErrorCode::SensitiveInput…` | pure |
| `B267` | SettingUnreadable arm | value matches `SafeErrorCode::SettingUnreadable`; arm yields `( IssueCode::SettingUnreadable, false, "verify the local binding setting file and permissions"` | `SafeErrorCode::SettingUnreadable` | `crates/components/positions-query/src/results.rs:15` | a value like `SafeErrorCode::SettingUnreadable` | pure |
| `B268` | SettingInvalidVersion arm | value matches `SafeErrorCode::SettingInvalidVersion`; arm yields `( IssueCode::SettingInvalidVersion, false, "keep the file intact and use a supported configuration …` | `SafeErrorCode::SettingInvalidVersion` | `crates/components/positions-query/src/results.rs:20` | a value like `SafeErrorCode::SettingInvalidVersion` | pure |
| `B269` | SettingCorrupt arm | value matches `SafeErrorCode::SettingCorrupt`; arm yields `( IssueCode::SettingCorrupt, false, "keep the file intact and verify the binding setting content"` | `SafeErrorCode::SettingCorrupt` | `crates/components/positions-query/src/results.rs:25` | a value like `SafeErrorCode::SettingCorrupt` | pure |
| `B270` | Unbound arm | value matches `SafeErrorCode::Unbound`; arm yields `(IssueCode::Unbound, false, "bind a public address first")` | `SafeErrorCode::Unbound` | `crates/components/positions-query/src/results.rs:30` | a value like `SafeErrorCode::Unbound` | pure |
| `B271` | WriteConflict arm | value matches `SafeErrorCode::WriteConflict`; arm yields `( IssueCode::WriteConflict, true, "view the current binding and confirm the change again"` | `SafeErrorCode::WriteConflict` | `crates/components/positions-query/src/results.rs:31` | a value like `SafeErrorCode::WriteConflict` | pure |
| `B272` | WriteNotSubmitted arm | value matches `SafeErrorCode::WriteNotSubmitted`; arm yields `( IssueCode::WriteNotSubmitted, true, "check the local binding setting before retrying"` | `SafeErrorCode::WriteNotSubmitted` | `crates/components/positions-query/src/results.rs:36` | a value like `SafeErrorCode::WriteNotSubmitted` | pure |
| `B273` | WriteUncertain arm | value matches `SafeErrorCode::WriteUncertain`; arm yields `( IssueCode::WriteUncertain, false, "check the local binding setting before retrying; do not assume…` | `SafeErrorCode::WriteUncertain` | `crates/components/positions-query/src/results.rs:41` | a value like `SafeErrorCode::WriteUncertain` | pure |
| `B274` | UnsupportedSource arm | value matches `SafeErrorCode::UnsupportedSource`; arm yields `( IssueCode::UnsupportedNetwork, false, "verify the network/source mapping"` | `SafeErrorCode::UnsupportedSource` | `crates/components/positions-query/src/results.rs:46` | a value like `SafeErrorCode::UnsupportedSource` | pure |
| `B275` | SourceFailed arm | value matches `SafeErrorCode::SourceFailed`; arm yields `(IssueCode::SourceFailed, true, "retry the query")` | `SafeErrorCode::SourceFailed` | `crates/components/positions-query/src/results.rs:51` | a value like `SafeErrorCode::SourceFailed` | pure |
| `B276` | TimedOut arm | value matches `SafeErrorCode::TimedOut`; arm yields `(IssueCode::Timeout, true, "retry the query")` | `SafeErrorCode::TimedOut` | `crates/components/positions-query/src/results.rs:52` | a value like `SafeErrorCode::TimedOut` | pure |
| `B277` | PendingVerification arm | value matches `SafeErrorCode::PendingVerification`; arm yields `( IssueCode::PendingVerification, false, "verify the field definition against a dated frontend samp…` | `SafeErrorCode::PendingVerification` | `crates/components/positions-query/src/results.rs:53` | a value like `SafeErrorCode::PendingVerification` | pure |
| `B278` | OutputFailed arm | value matches `SafeErrorCode::ContractViolation \| SafeErrorCode::OutputFailed`; arm yields `( IssueCode::ContractViolation, false, "discard the mismatched task result and retry"` | `SafeErrorCode::ContractViolation \| SafeErrorCode::OutputFailed` | `crates/components/positions-query/src/results.rs:58` | a value like `SafeErrorCode::ContractViolation \| SafeErrorCode::OutputFai…` | pure |

## Selection paths

```mermaid
flowchart TD
  E0(["positions-query::advance"])
  P1{"QueryTaskInput::Start &#123; start, plan &#125;<br/>crates/components/positions-query/src/query_task.rs:81"}
  B236["B236 Start arm"]
  E0 --> P1
  P1 -- "yes" --> B236
  P2{"QueryTaskInput::Next<br/>crates/components/positions-query/src/query_task.rs:82"}
  B237["B237 Next arm"]
  E0 --> P2
  P2 -- "yes" --> B237
  P3{"QueryTaskInput::AcceptReply(reply)<br/>crates/components/positions-query/src/query_task.rs:83"}
  B238["B238 AcceptReply arm"]
  E0 --> P3
  P3 -- "yes" --> B238
  P4{"QueryTaskInput::Cancel<br/>crates/components/positions-query/src/query_task.rs:84"}
  B239["B239 Cancel arm"]
  E0 --> P4
  P4 -- "yes" --> B239
  P5{"QueryTaskInput::RejectDispatch(error)<br/>crates/components/positions-query/src/query_task.rs:85"}
  B240["B240 RejectDispatch arm"]
  E0 --> P5
  P5 -- "yes" --> B240
  P6{"QueryTaskInput::ObserveIntruder(reply)<br/>crates/components/positions-query/src/query_task.rs:86"}
  B241["B241 ObserveIntruder arm"]
  E0 --> P6
  P6 -- "yes" --> B241
```

```mermaid
flowchart TD
  E0(["positions-query::start"])
  P1{"ProcessResult::Completed(binding)<br/>crates/components/positions-query/src/query_task.rs:102"}
  B242["B242 Completed arm"]
  E0 --> P1
  P1 -- "yes" --> B242
  P2{"ProcessResult::Refused(_) &#124; ProcessResult::Unavailable(_) &#124; ProcessResult::Failed(_)<br/>crates/components/positions-query/src/query_task.rs:103"}
  B243["B243 Failed arm"]
  E0 --> P2
  P2 -- "yes" --> B243
  P3{"StartOutcome::Unbound(error)<br/>crates/components/positions-query/src/query_task.rs:108"}
  B244["B244 Unbound arm"]
  E0 --> P3
  P3 -- "yes" --> B244
  P4{"StartOutcome::SettingError(error)<br/>crates/components/positions-query/src/query_task.rs:120"}
  B245["B245 SettingError arm"]
  E0 --> P4
  P4 -- "yes" --> B245
  P5{"StartOutcome::Started(mut session)<br/>crates/components/positions-query/src/query_task.rs:132"}
  B246["B246 Started arm"]
  E0 --> P5
  P5 -- "yes" --> B246
```

```mermaid
flowchart TD
  E0(["positions-query::next"])
  P1{"let Some(dispatch) = self.pending.pop_front()<br/>crates/components/positions-query/src/query_task.rs:141"}
  B247["B247 dispatch pending guard"]
  E0 --> P1
  P1 -- "yes" --> B247
  P2{"let Some(session) = self.session.as_ref() else<br/>crates/components/positions-query/src/query_task.rs:144"}
  B248["B248 missing value"]
  E0 --> P2
  P2 -- "yes" --> B248
  P3{"let Some(terminal) = session.terminal().cloned()<br/>crates/components/positions-query/src/query_task.rs:157"}
  B249["B249 terminal session guard"]
  E0 --> P3
  P3 -- "yes" --> B249
  P4{"QueryTerminal::Complete(report) &#124; QueryTerminal::Partial(report) &#124; QueryTerminal::Error(report)<br/>crates/components/positions-query/src/query_task.rs:160"}
  B250["B250 Error arm"]
  E0 --> P4
  P4 -- "yes" --> B250
  P5{"QueryTerminal::Cancelled<br/>crates/components/positions-query/src/query_task.rs:166"}
  B251["B251 Cancelled arm"]
  E0 --> P5
  P5 -- "yes" --> B251
```

```mermaid
flowchart TD
  E0(["positions-query::accept_reply"])
  P1{"let Some(session) = self.session.as_mut() else<br/>crates/components/positions-query/src/query_task.rs:190"}
  B252["B252 missing value"]
  E0 --> P1
  P1 -- "yes" --> B252
  P2{"let Some(error) = origin_violation(&amp;reply)<br/>crates/components/positions-query/src/query_task.rs:203"}
  B253["B253 error origin_violation guard"]
  E0 --> P2
  P2 -- "yes" --> B253
  P3{"disposition != ReplyDisposition::Accepted<br/>crates/components/positions-query/src/query_task.rs:221"}
  B254["B254 disposition ReplyDisposition guard"]
  E0 --> P3
  P3 -- "yes" --> B254
```

```mermaid
flowchart TD
  E0(["positions-query::cancel"])
  P1{"let Some(session) = self.session.as_mut() else<br/>crates/components/positions-query/src/query_task.rs:246"}
  B255["B255 missing value"]
  E0 --> P1
  P1 -- "yes" --> B255
```

```mermaid
flowchart TD
  E0(["positions-query::reject_dispatch"])
  P1{"let Some(session) = self.session.as_ref() else<br/>crates/components/positions-query/src/query_task.rs:258"}
  B256["B256 missing value"]
  E0 --> P1
  P1 -- "yes" --> B256
```

```mermaid
flowchart TD
  E0(["positions-query::error_report"])
  P1{"!next_step.is_empty()<br/>crates/components/positions-query/src/query_task.rs:295"}
  B257["B257 next_step is_empty guard"]
  E0 --> P1
  P1 -- "yes" --> B257
```

```mermaid
flowchart TD
  E0(["positions-query::origin_violation"])
  P1{"TaskKind::CollectPortfolio<br/>crates/components/positions-query/src/query_task.rs:323"}
  B258["B258 CollectPortfolio arm"]
  E0 --> P1
  P1 -- "yes" --> B258
  P2{"TaskKind::CollectKlend<br/>crates/components/positions-query/src/query_task.rs:327"}
  B259["B259 CollectKlend arm"]
  E0 --> P2
  P2 -- "yes" --> B259
  P3{"TaskKind::CollectMetrics<br/>crates/components/positions-query/src/query_task.rs:331"}
  B260["B260 CollectMetrics arm"]
  E0 --> P3
  P3 -- "yes" --> B260
  P4{"_<br/>crates/components/positions-query/src/query_task.rs:335"}
  B261["B261 default arm"]
  E0 --> P4
  P4 -- "yes" --> B261
  P5{"reply.evidence.source.origin != expected.0<br/>crates/components/positions-query/src/query_task.rs:337"}
  B262["B262 reply evidence guard"]
  E0 --> P5
  P5 -- "yes" --> B262
  P6{"!(reply.evidence.source.origin != expected.0)<br/>crates/components/positions-query/src/query_task.rs:339"}
  B263["B263 fallback branch"]
  E0 --> P6
  P6 -- "yes" --> B263
```

```mermaid
flowchart TD
  E0(["positions-query::intruder_message"])
  P1{"TaskKind::CollectPortfolio &#124; TaskKind::CollectKlend &#124; TaskKind::CollectMetrics<br/>crates/components/positions-query/src/query_task.rs:346"}
  B264["B264 CollectMetrics arm"]
  E0 --> P1
  P1 -- "yes" --> B264
  P2{"_<br/>crates/components/positions-query/src/query_task.rs:349"}
  B265["B265 default arm"]
  E0 --> P2
  P2 -- "yes" --> B265
```

```mermaid
flowchart TD
  E0(["positions-query::issue_from_safe_error"])
  P1{"SafeErrorCode::InvalidInput &#124; SafeErrorCode::SensitiveInput &#124; SafeErrorCode::NotConfirmed<br/>crates/components/positions-query/src/results.rs:8"}
  B266["B266 NotConfirmed arm"]
  E0 --> P1
  P1 -- "yes" --> B266
  P2{"SafeErrorCode::SettingUnreadable<br/>crates/components/positions-query/src/results.rs:15"}
  B267["B267 SettingUnreadable arm"]
  E0 --> P2
  P2 -- "yes" --> B267
  P3{"SafeErrorCode::SettingInvalidVersion<br/>crates/components/positions-query/src/results.rs:20"}
  B268["B268 SettingInvalidVersion arm"]
  E0 --> P3
  P3 -- "yes" --> B268
  P4{"SafeErrorCode::SettingCorrupt<br/>crates/components/positions-query/src/results.rs:25"}
  B269["B269 SettingCorrupt arm"]
  E0 --> P4
  P4 -- "yes" --> B269
  P5{"SafeErrorCode::Unbound<br/>crates/components/positions-query/src/results.rs:30"}
  B270["B270 Unbound arm"]
  E0 --> P5
  P5 -- "yes" --> B270
  P6{"SafeErrorCode::WriteConflict<br/>crates/components/positions-query/src/results.rs:31"}
  B271["B271 WriteConflict arm"]
  E0 --> P6
  P6 -- "yes" --> B271
  P7{"SafeErrorCode::WriteNotSubmitted<br/>crates/components/positions-query/src/results.rs:36"}
  B272["B272 WriteNotSubmitted arm"]
  E0 --> P7
  P7 -- "yes" --> B272
  P8{"SafeErrorCode::WriteUncertain<br/>crates/components/positions-query/src/results.rs:41"}
  B273["B273 WriteUncertain arm"]
  E0 --> P8
  P8 -- "yes" --> B273
  P9{"SafeErrorCode::UnsupportedSource<br/>crates/components/positions-query/src/results.rs:46"}
  B274["B274 UnsupportedSource arm"]
  E0 --> P9
  P9 -- "yes" --> B274
  P10{"SafeErrorCode::SourceFailed<br/>crates/components/positions-query/src/results.rs:51"}
  B275["B275 SourceFailed arm"]
  E0 --> P10
  P10 -- "yes" --> B275
  P11{"SafeErrorCode::TimedOut<br/>crates/components/positions-query/src/results.rs:52"}
  B276["B276 TimedOut arm"]
  E0 --> P11
  P11 -- "yes" --> B276
  P12{"SafeErrorCode::PendingVerification<br/>crates/components/positions-query/src/results.rs:53"}
  B277["B277 PendingVerification arm"]
  E0 --> P12
  P12 -- "yes" --> B277
  P13{"SafeErrorCode::ContractViolation &#124; SafeErrorCode::OutputFailed<br/>crates/components/positions-query/src/results.rs:58"}
  B278["B278 OutputFailed arm"]
  E0 --> P13
  P13 -- "yes" --> B278
```

<!-- retired: B01, B02, B03, B04, B05, B06, B07, B08, B09, B10, B11, B12, B13, B14, B15, B16, B17, B18, B19, B20, B21, B22, B23, B24, B25, B26, B27, B28, B29, B30, B31, B32, B33, B34, B35, B36, B37, B38, B39, B40, B41, B42, B43, B44, B45, B46, B47, B48, B49, B50, B51, B52, B53, B54, B55, B56, B57, B58, B59, B60, B61, B62, B63, B64, B65, B66, B67, B68, B69, B70, B71, B72, B73, B74, B75, B76, B77, B78, B79, B80, B81, B82, B83, B84, B85, B86, B87, B88, B89, B90, B91, B92, B93, B94, B95, B96, B97, B98, B99, B100, B101, B102, B103, B104, B105, B106, B107, B108, B109, B110, B111, B112, B113, B114, B115, B116, B117, B118, B119, B120, B121, B122, B123, B124, B125, B126, B127, B128, B129, B130, B131, B132, B133, B134, B135, B136, B137, B138, B139, B140, B141, B142, B143, B144, B145, B146, B147, B148, B149, B150, B151, B152, B153, B154, B155, B156, B157, B158, B159, B160, B161, B162, B163, B164, B165, B166, B167, B168, B169, B170, B171, B172, B173, B174, B175, B176, B177, B178, B179, B180, B181, B182, B183, B184, B185, B186, B187, B188, B189, B190, B191, B192, B193, B194, B195, B196, B197, B198, B199, B200, B201, B202, B203, B204, B205, B206, B207, B208, B209, B210, B211, B212, B213, B214, B215, B216, B217, B218, B219, B220, B221, B222, B223, B224, B225, B226, B227, B228, B229, B230, B231, B232, B233, B234, B235 -->

<!-- branch-map: {"version":1,"mode":"3ce806bd75b54c050d711dfd","ignored":["00cbec88f2b4176dfd798619","013604427b2d810116e0fd8a","01474674b26f023198d355b3","01678646fb6ad6624e05e928","04c7dc8bd1ced324634eb53b","04ee14f1b960440e94d3c62a","0538519b0f5a550559a2a260","071b1aa4d676506a833b9c0d","07aa45bb14878f4c10e74a1c","087c6d287614f99bde08b912","0948095cb8cddcfd383d0c16","0a73023da71795b4a0a1c0ef","0a85ff3d94ae26ac1f91e63f","0a9c12432566466750e9d5d3","0ab356060762c64a904ed3d4","0c0891bb0ce8102f8e7fc902","0c3723d609ece22886f906a8","0c9590387cd341c9b975731a","0feb0d8fc694bad7910da679","15a7b84cdafac1c69ce86650","15ce067001d9ed6619594a6d","164b3697f07cea9f4501972d","18b2861ede1f9293b23ef095","19206442d179c8f15ca16820","1d4650c87d21acb6434c0a61","1f0751a13e6d14ca5a4e3312","200206f74022915d2d762de6","20a68b22b9ebb3d83a763c86","2280f010e4f86cf1258ce34b","23d568d2089a0b583c0936db","27dbeab6d12359de769c49c2","290da1d79e425505fcb86ad7","2cc403e0c6a68dfb7bfd03d0","2ce280d6d34ceb26e6695944","2e22a6f4fc62c1a3be7bdf43","2f3d3b4e532887539cfce4c3","2f4290893a3f3e29606b8af5","302008a6a160e272609410e9","30be5a181593451f55b8492c","30d5a2e2643b58b7eabb7a38","30fb4729fc8e4ba2603d7a11","31728fb100fa806bcd3cdb16","38ecff86de0a94b0d065c6a9","38fbf44c4bccbed2f118176d","3909ce53ca9aae95f8ccecf5","39ef73b2329db0538e244aae","3c237d48f8c56c57a8c90280","3e566b457c6d3ee2d17a3e49","3f4ce92b3d30a5329e4569c9","3f73a99c711abca40017ff7e","40b83bc4d331b380248570c9","412918877d97f696fb8c69f3","41f109159b069ff90a941b0d","42855b4dc83b03b8bb6fcec3","43d84618ebb12951969e51b1","44a1db3ab227bafa8b649912","4531df50474cdea0f6f4d38c","454af303dc70326a6016f80f","4642f293aff0d2da87c6817f","476c1c6251e07b4c6c2cc311","48096042c80b450e6e8162f5","4842bf32c0bf11d6c6671e07","4a7524c842a964dc93154d4d","4b05559349e57172a05d3ebf","4bbf6933727461e01c378fc9","4dcf62672b268c85c0d137ba","4f3a5de663d5d012bf265a14","5766ffaadb2c8c65a46715bb","58c2b188081063514b6f4b61","59a5854750d1ecbf0e85ac53","59bd6a0ab44e8ec7cdc746a2","5a13d610dc39fbafeeb75316","5a85001e5f01b92d4a01cd88","5bc6585a438415c35dfb640d","5bf6fbccf17b5f65b9b58d23","5c567e8aec45c95f98f1d89d","5c895f4109ceffc3f22e57c7","5cc590911f07de33fd2a6ba8","5df8c0b3c5442fe64640ceb8","5dfe5a903e1e0a3ab1007272","5e3763824138c3f8f6c6f5a2","5ebab3705b0463cb624677cf","60da75506af59a6384cac724","613be5237ee25453e03e4825","618fb437e9700465ec7f0d43","6435f38cfa1eefa08963e4ae","6575cba0e46dcd2ea80efb31","6645f065c9f092951aaa67bd","667dde3ed9eb7cd0e6eb0fca","66cf643ff244e253d51dade6","6737928635b67f5f90a125a3","692624137a1981477a8872d9","6a8489b30b2faa0cd14dffdb","6b5a0d793d071436ff4a702d","6ba1fff46a3c5f58f295239a","6e53b7a7c6b264f50afc7858","6ee71badb0cbf18ef95416bf","6f34695f4b2f49d80e2e9c22","6f455c4ff2d69a9f6fd876a1","75078c25fc102e1443d201cf","763ba605c3c0897f8d0d8c9f","766e57cc1055ab13ae17cd20","76835dd9cd6e34f35e258ffc","769a0f8a4428c938a602156f","76aa5c0e84ecdaba6199b142","790dffb9c9c9c9a7bf8da268","7a3cac8ecf531a44bcbd8dee","7af5bd3066bb819f3de0f86c","7b25df8c9460fb0cae0f74a9","7ef9fcd641f69bcc1af83425","7f191b5250bbbc12f54ee684","821e548748172e87f4536c34","82d6abe17d2e9fd6090a454c","8321424aebefe934ed7a25bc","8340126e99caf5f3455e2e53","86a263448987b22d48622b43","8733fb4f2b1c343d8efd7e6f","88b71f9398ee89703365334c","8ac089214eaee5bcba587715","8b06b1dee54ad0178ce303bf","8bad3848ce6f3ebbee28e2f6","8e1d9a8612cc063956ef8c12","8f9924da00c027511c053459","914bb1a59997e8b765455b44","9264889adadd6fc33b18adff","92820726735478e84dd50209","934261d0a03ec695514ba168","93f71f156cfe3e20e7677881","96ee902a90370e17a2317eda","9779c6dd052d20a59f862050","98e8bb15c2611dfbdb7f64f5","993d479f59b9d09f817f4adc","9aff06ceb191e43084aabbe8","9be248d1fc7f327f39052c39","9c8c1809f9d4cb47295efb0e","9cc7b0e5c0f29002866f787a","9d98c5abcb14f1f6d26cb179","9da5e09380c0161aac40e5b0","9dd9bfbe805267d660f3e51c","9e6e26dacc39fecc700c6969","9f003f1deeefa5bb08e35087","9fcfcb6f3cd88db7c6ff95af","a2908c1019394338940b4e82","a38b668ba73eec5e107fb23e","a3e18b0045fd45b4abc54b0c","a414a10d522879df82b76bf1","a41bba096e849c87722b0faf","a5d8409c7f18c3f66114770c","a8392d3a7e08b2b0aededc20","a892d82f899b538b24ac9482","a9c1969ec1496a52745c8a97","abfc6a09ccab61d3212a7551","ac77daa484973e8aaad2c94d","ad1b7af4ab37a5b6c6623b4a","ae3076256670de37bca5b53d","aed9b080ea0ce41ac168e4be","af2e629c3fa17378b8b347e3","af79a88c03c712d196ee03a1","af949a4324e8bcf42b0252d8","afb1c6fe6a891ee0a9c775eb","b0852e05c20e7e4e95498179","b1ea3729a472d664b7cf2185","b29ac6291ae7e93501fb96dc","b4019d12c8a8241e8cd69ef5","b4045fdad4d4f1d8bf6796ac","b4fa5b236af0de90991b7f0d","b73fa27970fea39e6e2ae368","b793ac0df3a722620d7fe77b","b7b14143e38cb37927c099fa","bc1325d377ea35aa4b103167","bcda06ec72380f7c67fc5ce6","bf1904f48450133cca976ed6","c09e5ea1deabe74490d7303c","c382e513280d2109082e0e6c","c537a0084af6e026191d0b63","c593d72352a85e337637f7b7","c594ea43c1679ceca65a3fd0","c5ee6e1b029ad31cd3d08f13","c647596478597ec84269b296","c6e0ec987cc707602e5c36e8","c84201f630fdd9eaa0e63998","c9838834ae949dc426f2a39b","c9f78125042f94c2c453d40f","cc63af6703f1b3d9d71c7f8f","ccc01f4b4e477acd2c43a7d0","cf0531596603ae8d958a8de3","cfb073d2f2ab8036332f0db3","d0181d66c5f29d197af1fa60","d2052afd60cc1d92d3e10c5e","d22609d4255ae13cf4a59f97","d30666a29f2ed35b63e845b2","d3242da499421b5caf6d1338","d3b9a721dc526164a2952c99","d3fe7b2ba571d089105e918a","d5520874759cabf68b8de160","d5b46120a915d1c9cb7e707f","d5b670699286a5f75c2d7eb3","d697e2616baaafb44136a771","d759fe49697d1bddc9635f94","dbe6704cc613c628eaea7233","dc21a0835524e60b983cd4a2","dd438137362f02e6870dad4b","ddce61b044816f012caa4ab9","deb21df978fa63ab516f5abb","decb18e2151176c085f90110","df6abe005d64a84849fe43f2","e0a7b4512b95c5252afd8e1c","e38e5fc9a0fd6601abd41c92","e450f3354b9d8234f94ea5df","e45bef0f53a095453d97d87e","e5360d569c541183e36a3037","e643737645fe8585b3a4e272","e652c65472304e1b35ee6872","e80ec2ff0d93a2483b32c444","e83bb229a2276e0a9ed0c358","e86df3e1281363bf8ac2f673","e896fc1b269580cd0bcc5e10","e9fb9efcb2f20e5312074926","eaafd5db6c14ea6a78811154","eb316d7d039dc3341a56b2ef","ee24f21b4a975520c8374e6e","ee3fe5e5f919cd14bf3b1b40","ef46023db2dd43108f9c8043","f041d1b4138299b76e78f80c","f0d8104ccfa173565be3049c","f0db4809f1486e298bb3a234","f744dab1c2902f000d1f124f","f7e9682485a72dcb740b937d","f91d9f10dbee5b2ea7515d30","f93fa6e33c3af4918e12e9ce","fa8517e530ec3b73ff22421c","fbd665d06e66a9c329fad203","fc47b411bd8add8e18cfee97","fee9a37dc993a2132802d285","ff3ba439691897fd99e6f35b"],"rows":{"B236":["ff6d9feda4582bf487a51ec6","b47a4e5597bfca5299c3f1a8"],"B237":["ff6d9feda4582bf487a51ec6","bdff73888a121c9e83baca82"],"B238":["ff6d9feda4582bf487a51ec6","bbdcb433e4aff9456f9ee559"],"B239":["ff6d9feda4582bf487a51ec6","a6899621da2ab6b134351f1b"],"B240":["ff6d9feda4582bf487a51ec6","c4228ff08b2020bf8f8ea905"],"B241":["ff6d9feda4582bf487a51ec6","930abc5e6c1b24bea2f95c30"],"B242":["3108a3d3672e07a9cc93ebcb","acf1bc8d3688560ba05312cd"],"B243":["3108a3d3672e07a9cc93ebcb","8d07b3d02022bd388189b33e"],"B244":["3108a3d3672e07a9cc93ebcb","288fb43fcd85313c799a7b78"],"B245":["3108a3d3672e07a9cc93ebcb","822a66789062e7f08e6b158c"],"B246":["3108a3d3672e07a9cc93ebcb","b60e401f1ce18e181053a01d"],"B247":["08561a5c2c846fd0720897d6","2e825c14ac22de5e51efcbaa"],"B248":["fa7ac9823e505e015468d137","7e5d50615d9dddd81f62abc2"],"B249":["08561a5c2c846fd0720897d6","fba68c4d52fb9d45045f71a9"],"B250":["5fb4f49b2f15b5d3e200e905","fc3b59761e6835b53232a7f9"],"B251":["5fb4f49b2f15b5d3e200e905","fcdd6c26b24cd9c71bba7c0e"],"B252":["ac543f46aa6d722ec17c6987","e37d12537ceac0d14497772a"],"B253":["7028cd5bda2b60df28c0931a","d4361cdf350a5ea3b6c9d7df"],"B254":["7028cd5bda2b60df28c0931a","eca5596ec6b4442227d46797"],"B255":["956f2ba09cb422e8c0af5b71","26b35901fa1b85deaaeb7612"],"B256":["402884ccf2b9dd69c4f5c899","58f4dce527ebc0db85bfeb01"],"B257":["8b74213b161924666c102093","0cdd83074069ee1ed29118b8"],"B258":["366202f25cae0b9152c6c67c","b4e146e5a484c7ae79b4081b"],"B259":["366202f25cae0b9152c6c67c","c3c0798ebed0368a69611fe5"],"B260":["366202f25cae0b9152c6c67c","3f16ce89b2814dcc7e2baee3"],"B261":["366202f25cae0b9152c6c67c","8c58b2cf195b723b26f59e9a"],"B262":["a977fdf4d0308dbcdce59377","81f75f7d23742b05eca2190d"],"B263":["ee8deb8f0ac9b5f654ad7157","e17e3fb3cabcbda3fce2696d"],"B264":["74710e8ed77f309aca7bf37a","a525d222fc9eeb2ed96e4cd5"],"B265":["74710e8ed77f309aca7bf37a","baf968b31bc260585e96221a"],"B266":["2ed4a250d794c8e519a84b20","c7600f1608e964015fc5def9"],"B267":["2ed4a250d794c8e519a84b20","857a208484b3f805c25f2553"],"B268":["2ed4a250d794c8e519a84b20","1823b5cb8f5eba1139e65cbe"],"B269":["2ed4a250d794c8e519a84b20","b961da92456cd926eadc592e"],"B270":["2ed4a250d794c8e519a84b20","79c0356d6d0ca37ea48b18f5"],"B271":["2ed4a250d794c8e519a84b20","1fee31a2038cd4df89db6e0b"],"B272":["2ed4a250d794c8e519a84b20","baa8c39b1d3afdd17b1f596d"],"B273":["2ed4a250d794c8e519a84b20","5aeed8f8f1140d192cc7dde6"],"B274":["2ed4a250d794c8e519a84b20","255b51c4997a8f377c3bf8b0"],"B275":["2ed4a250d794c8e519a84b20","d46ec6e603fa4178ed434001"],"B276":["2ed4a250d794c8e519a84b20","3821cf3ab464ca31c212254e"],"B277":["2ed4a250d794c8e519a84b20","9324a7058515573d881efe3e"],"B278":["2ed4a250d794c8e519a84b20","b863313fc2d3e5c8103733e9"]}} -->
<!-- generated: 3cbaca444ece0ea7c6f96d0691fc12ff3de83b0b @ 2026-12-26 -->
<!-- study:end -->
