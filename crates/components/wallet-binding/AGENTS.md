# wallet-binding

`kamino-agent-component-wallet-binding` owns address validation, binding decisions, and the host-facing `BindingTask` task state machine; it does no I/O, and Store reads/writes and confirmations are injected by the Host as results from other tasks. It depends on `kernel`, `data`, and `task-contract`.

## Entries and contracts

- `BindingTask`/`BindingTaskSession`/`BindingTaskInput`/`BindingTaskOutcome`, `AddressValidationTask`, and the `binding_flow` state machine; declarations are in `src/binding_task.rs` `machine!` (the scanner does not expand this DSL; see source and `binding_flow` for transitions).
- Decisions: `decide_binding` (bind/view/unbind, revision conflicts, confirmation requests), `answer_confirmation`, `finish_binding`; error mapping `issue_from_safe_error`.
- Only the task machine and session are public; internal `address`/`binding`/`results` modules are private (compile_fail verified).

<!-- study:begin -->

## Branches

| id | branch | behaviour (observable) | trigger (citation) | site | example | notes |
| --- | --- | --- | --- | --- | --- | --- |
| `B35` | Start arm | value matches `BindingTaskInput::Start(start)`; arm yields `self.start(start)` | `BindingTaskInput::Start(start)` | `crates/components/wallet-binding/src/binding_task.rs:119` | a value like `BindingTaskInput::Start(start)` | pure |
| `B36` | AddressInput arm | value matches `BindingTaskInput::AddressInput(result)`; arm yields `self.on_address_input(result)` | `BindingTaskInput::AddressInput(result)` | `crates/components/wallet-binding/src/binding_task.rs:120` | a value like `BindingTaskInput::AddressInput(result)` | pure |
| `B37` | Validation arm | value matches `BindingTaskInput::Validation(result)`; arm yields `self.on_validation(result)` | `BindingTaskInput::Validation(result)` | `crates/components/wallet-binding/src/binding_task.rs:121` | a value like `BindingTaskInput::Validation(result)` | pure |
| `B38` | Read arm | value matches `BindingTaskInput::Read(result)`; arm yields `self.on_read(result)` | `BindingTaskInput::Read(result)` | `crates/components/wallet-binding/src/binding_task.rs:122` | a value like `BindingTaskInput::Read(result)` | pure |
| `B39` | Confirmation arm | value matches `BindingTaskInput::Confirmation(result)`; arm yields `self.on_confirmation(result)` | `BindingTaskInput::Confirmation(result)` | `crates/components/wallet-binding/src/binding_task.rs:123` | a value like `BindingTaskInput::Confirmation(result)` | pure |
| `B40` | Store arm | value matches `BindingTaskInput::Store(result)`; arm yields `self.on_store(result)` | `BindingTaskInput::Store(result)` | `crates/components/wallet-binding/src/binding_task.rs:124` | a value like `BindingTaskInput::Store(result)` | pure |
| `B41` | Reread arm | value matches `BindingTaskInput::Reread(result)`; arm yields `self.on_reread(result), } }` | `BindingTaskInput::Reread(result)` | `crates/components/wallet-binding/src/binding_task.rs:125` | a value like `BindingTaskInput::Reread(result)` | pure |
| `B42` | Bind arm | value matches `BindingTaskRequest::Bind`; arm yields `CommandKind::Bind` | `BindingTaskRequest::Bind` | `crates/components/wallet-binding/src/binding_task.rs:143` | a value like `BindingTaskRequest::Bind` | pure |
| `B43` | View arm | value matches `BindingTaskRequest::View`; arm yields `CommandKind::ViewBinding` | `BindingTaskRequest::View` | `crates/components/wallet-binding/src/binding_task.rs:144` | a value like `BindingTaskRequest::View` | pure |
| `B44` | Unbind arm | value matches `BindingTaskRequest::Unbind`; arm yields `CommandKind::Unbind, }; match start.request` | `BindingTaskRequest::Unbind` | `crates/components/wallet-binding/src/binding_task.rs:145` | a value like `BindingTaskRequest::Unbind` | pure |
| `B45` | Bind arm | value matches `BindingTaskRequest::Bind`; arm yields `BindingTaskOutcome::AddressInputRequired` | `BindingTaskRequest::Bind` | `crates/components/wallet-binding/src/binding_task.rs:148` | a value like `BindingTaskRequest::Bind` | pure |
| `B46` | Unbind arm | value matches `BindingTaskRequest::View \| BindingTaskRequest::Unbind`; enters this arm and continues | `BindingTaskRequest::View \| BindingTaskRequest::Unbind` | `crates/components/wallet-binding/src/binding_task.rs:149` | a value like `BindingTaskRequest::View \| BindingTaskRequest::Unbind` | pure |
| `B47` | Completed arm | value matches `ProcessResult::Completed(candidate)`; enters this arm and continues | `ProcessResult::Completed(candidate)` | `crates/components/wallet-binding/src/binding_task.rs:157` | a value like `ProcessResult::Completed(candidate)` | pure |
| `B48` | other arm | value matches `other`; enters this arm and continues | `other` | `crates/components/wallet-binding/src/binding_task.rs:160` | a value like `other` | pure |
| `B49` | Completed arm | value matches `ProcessResult::Completed(wallet)`; arm updates: self.intent = Some(BindingIntent::Bind(wallet)) | `ProcessResult::Completed(wallet)` | `crates/components/wallet-binding/src/binding_task.rs:179` | a value like `ProcessResult::Completed(wallet)` | pure |
| `B50` | other arm | value matches `other`; enters this arm and continues | `other` | `crates/components/wallet-binding/src/binding_task.rs:183` | a value like `other` | pure |
| `B51` | ProcessResult Completed guard | when `let ProcessResult::Completed(binding) = &result` holds; state updates: self.known_binding = Some(binding.clone()) | `let ProcessResult::Completed(binding) = &result` | `crates/components/wallet-binding/src/binding_task.rs:198` | input with `let ProcessResult::Completed(binding) = &result` true | pure |
| `B52` | Bind arm | value matches `BindingTaskRequest::Bind`; arm yields `match &self.intent` | `BindingTaskRequest::Bind` | `crates/components/wallet-binding/src/binding_task.rs:202` | a value like `BindingTaskRequest::Bind` | state |
| `B53` | Some arm | value matches `Some(intent)`; arm yields `intent.clone()` | `Some(intent)` | `crates/components/wallet-binding/src/binding_task.rs:203` | a value like `Some(intent)` | state |
| `B54` | None arm | value matches `None`; caller receives `self.report_ready( command, Binding::unbound(Revision::INITIAL), Completeness::Error, vec![i…` | `None` | `crates/components/wallet-binding/src/binding_task.rs:204` | a value like `None` | state |
| `B55` | View arm | value matches `BindingTaskRequest::View`; arm yields `BindingIntent::View` | `BindingTaskRequest::View` | `crates/components/wallet-binding/src/binding_task.rs:218` | a value like `BindingTaskRequest::View` | state |
| `B56` | Unbind arm | value matches `BindingTaskRequest::Unbind`; arm yields `BindingIntent::Unbind, }; let decision = decide_binding(self.scope.clone(), intent, result); self.c…` | `BindingTaskRequest::Unbind` | `crates/components/wallet-binding/src/binding_task.rs:219` | a value like `BindingTaskRequest::Unbind` | state |
| `B57` | missing value | when `let Some(pending) = self.pending.clone() else` does not match; caller receives `self.report_ready( command, Binding::unbound(Revision::INITIAL), Completeness::Error, vec![i…` | `let Some(pending) = self.pending.clone() else` | `crates/components/wallet-binding/src/binding_task.rs:229` | input missing `let Some(pending) = self.pending.clone() else` | state |
| `B58` | SettingError arm | value matches `BindingDecision::Rejected(error) \| BindingDecision::SettingError(error)`; enters this arm and continues | `BindingDecision::Rejected(error) \| BindingDecision::SettingError(error)` | `crates/components/wallet-binding/src/binding_task.rs:246` | a value like `BindingDecision::Rejected(error) \| BindingDecision::Setting…` | pure |
| `B59` | Current arm | value matches `BindingDecision::Current(binding)`; enters this arm and continues | `BindingDecision::Current(binding)` | `crates/components/wallet-binding/src/binding_task.rs:255` | a value like `BindingDecision::Current(binding)` | pure |
| `B60` | AwaitConfirmation arm | value matches `BindingDecision::AwaitConfirmation(pending)`; arm updates: self.pending = Some(pending.clone()) | `BindingDecision::AwaitConfirmation(pending)` | `crates/components/wallet-binding/src/binding_task.rs:259` | a value like `BindingDecision::AwaitConfirmation(pending)` | pure |
| `B61` | pending confirmation guard | when `pending.confirmation.scope != self.scope` holds; caller receives `self.report_ready( command, Binding::unbound(Revision::INITIAL), Completeness::Error, vec![i…` | `pending.confirmation.scope != self.scope` | `crates/components/wallet-binding/src/binding_task.rs:260` | input with `pending.confirmation.scope != self.scope` true | impure ; partial: external read pending.confirmation.scope |
| `B62` | SubmitProposal arm | value matches `BindingDecision::SubmitProposal(proposal)`; arm yields `self.submit_proposal(proposal), } }` | `BindingDecision::SubmitProposal(proposal)` | `crates/components/wallet-binding/src/binding_task.rs:277` | a value like `BindingDecision::SubmitProposal(proposal)` | pure |
| `B63` | contract_ok guard | when `!contract_ok` holds; caller receives `self.report_ready( command, binding, Completeness::Error, vec![issue_from_safe_error(&error)…` | `!contract_ok` | `crates/components/wallet-binding/src/binding_task.rs:287` | input with `!contract_ok` true | pure |
| `B64` | missing value | when `let Some(proposal) = self.proposals.clone() else` does not match; caller receives `self.report_ready( command, Binding::unbound(Revision::INITIAL), Completeness::Error, vec![i…` | `let Some(proposal) = self.proposals.clone() else` | `crates/components/wallet-binding/src/binding_task.rs:310` | input missing `let Some(proposal) = self.proposals.clone() else` | state |
| `B65` | Set arm | value matches `BindingChange::Set(wallet)`; arm yields `BindingState::Bound(wallet.clone())` | `BindingChange::Set(wallet)` | `crates/components/wallet-binding/src/binding_task.rs:325` | a value like `BindingChange::Set(wallet)` | impure ; partial: external read proposal.change |
| `B66` | Clear arm | value matches `BindingChange::Clear`; arm yields `BindingState::Cleared, }, }; let previous_binding = self` | `BindingChange::Clear` | `crates/components/wallet-binding/src/binding_task.rs:326` | a value like `BindingChange::Clear` | impure ; partial: external read proposal.change |
| `B67` | Applied arm | value matches `StoreWriteResult::Applied(revision)`; arm updates: self.known_binding = Some(binding.clone()) | `StoreWriteResult::Applied(revision)` | `crates/components/wallet-binding/src/binding_task.rs:335` | a value like `StoreWriteResult::Applied(revision)` | pure |
| `B68` | Set arm | value matches `BindingChange::Set(wallet)`; arm yields `Binding::bound(revision, wallet.clone())` | `BindingChange::Set(wallet)` | `crates/components/wallet-binding/src/binding_task.rs:337` | a value like `BindingChange::Set(wallet)` | impure ; partial: external read proposal.change |
| `B69` | Clear arm | value matches `BindingChange::Clear`; arm yields `Binding::cleared(revision), }; self.known_binding = Some(binding.clone()); self.report_ready(comman…` | `BindingChange::Clear` | `crates/components/wallet-binding/src/binding_task.rs:338` | a value like `BindingChange::Clear` | impure ; partial: external read proposal.change |
| `B70` | Conflict arm | value matches `StoreWriteResult::Conflict(conflict)`; arm updates: self.reread = Some(RereadContext { command, error, previous_binding, }) | `StoreWriteResult::Conflict(conflict)` | `crates/components/wallet-binding/src/binding_task.rs:343` | a value like `StoreWriteResult::Conflict(conflict)` | pure |
| `B71` | NotSubmitted arm | value matches `StoreWriteResult::NotSubmitted(error)`; arm yields `self.report_ready( command, previous_binding, Completeness::Error` | `StoreWriteResult::NotSubmitted(error)` | `crates/components/wallet-binding/src/binding_task.rs:358` | a value like `StoreWriteResult::NotSubmitted(error)` | pure |
| `B72` | Uncertain arm | value matches `StoreWriteResult::Uncertain(error)`; arm updates: self.reread = Some(RereadContext { command, error, previous_binding, }) | `StoreWriteResult::Uncertain(error)` | `crates/components/wallet-binding/src/binding_task.rs:364` | a value like `StoreWriteResult::Uncertain(error)` | pure |
| `B73` | missing value | when `let Some(context) = self.reread.take() else` does not match; caller receives `self.report_ready( command, Binding::unbound(Revision::INITIAL), Completeness::Error, vec![i…` | `let Some(context) = self.reread.take() else` | `crates/components/wallet-binding/src/binding_task.rs:376` | input missing `let Some(context) = self.reread.take() else` | impure ; partial: helper take |
| `B74` | Completed arm | value matches `ProcessResult::Completed(binding)`; arm updates: self.known_binding = Some(binding.clone()) | `ProcessResult::Completed(binding)` | `crates/components/wallet-binding/src/binding_task.rs:388` | a value like `ProcessResult::Completed(binding)` | pure |
| `B75` | Failed arm | value matches `ProcessResult::Refused(_) \| ProcessResult::Unavailable(_) \| ProcessResult::Failed(_)`; arm yields `context.previous_binding, };` | `ProcessResult::Refused(_)             \| ProcessResult::Unavailable(_)             \| ProcessResult::Failed(_)` | `crates/components/wallet-binding/src/binding_task.rs:392` | a value like `ProcessResult::Refused(_) \| ProcessResult::Unavailable(_) \|…` | pure |
| `B76` | NotConfirmed arm | value matches `SafeErrorCode::InvalidInput \| SafeErrorCode::SensitiveInput \| SafeErrorCode::NotConfirmed`; arm yields `( IssueCode::InvalidInput` | `SafeErrorCode::InvalidInput         \| SafeErrorCode::SensitiveInput         \| SafeErrorCode::NotConfirmed` | `crates/components/wallet-binding/src/results.rs:9` | a value like `SafeErrorCode::InvalidInput \| SafeErrorCode::SensitiveInput…` | pure |
| `B77` | SettingUnreadable arm | value matches `SafeErrorCode::SettingUnreadable`; arm yields `( IssueCode::SettingUnreadable, false, "verify the local binding setting file and permissions"` | `SafeErrorCode::SettingUnreadable` | `crates/components/wallet-binding/src/results.rs:16` | a value like `SafeErrorCode::SettingUnreadable` | pure |
| `B78` | SettingInvalidVersion arm | value matches `SafeErrorCode::SettingInvalidVersion`; arm yields `( IssueCode::SettingInvalidVersion, false, "keep the file intact and use a supported configuration …` | `SafeErrorCode::SettingInvalidVersion` | `crates/components/wallet-binding/src/results.rs:21` | a value like `SafeErrorCode::SettingInvalidVersion` | pure |
| `B79` | SettingCorrupt arm | value matches `SafeErrorCode::SettingCorrupt`; arm yields `( IssueCode::SettingCorrupt, false, "keep the file intact and verify the binding setting content"` | `SafeErrorCode::SettingCorrupt` | `crates/components/wallet-binding/src/results.rs:26` | a value like `SafeErrorCode::SettingCorrupt` | pure |
| `B80` | Unbound arm | value matches `SafeErrorCode::Unbound`; arm yields `(IssueCode::Unbound, false, "bind a public address first")` | `SafeErrorCode::Unbound` | `crates/components/wallet-binding/src/results.rs:31` | a value like `SafeErrorCode::Unbound` | pure |
| `B81` | WriteConflict arm | value matches `SafeErrorCode::WriteConflict`; arm yields `( IssueCode::WriteConflict, true, "view the current binding and confirm the change again"` | `SafeErrorCode::WriteConflict` | `crates/components/wallet-binding/src/results.rs:32` | a value like `SafeErrorCode::WriteConflict` | pure |
| `B82` | WriteNotSubmitted arm | value matches `SafeErrorCode::WriteNotSubmitted`; arm yields `( IssueCode::WriteNotSubmitted, true, "check the local binding setting before retrying"` | `SafeErrorCode::WriteNotSubmitted` | `crates/components/wallet-binding/src/results.rs:37` | a value like `SafeErrorCode::WriteNotSubmitted` | pure |
| `B83` | WriteUncertain arm | value matches `SafeErrorCode::WriteUncertain`; arm yields `( IssueCode::WriteUncertain, false, "check the local binding setting before retrying; do not assume…` | `SafeErrorCode::WriteUncertain` | `crates/components/wallet-binding/src/results.rs:42` | a value like `SafeErrorCode::WriteUncertain` | pure |
| `B84` | UnsupportedSource arm | value matches `SafeErrorCode::UnsupportedSource`; arm yields `( IssueCode::UnsupportedNetwork, false, "verify the network/source mapping"` | `SafeErrorCode::UnsupportedSource` | `crates/components/wallet-binding/src/results.rs:47` | a value like `SafeErrorCode::UnsupportedSource` | pure |
| `B85` | SourceFailed arm | value matches `SafeErrorCode::SourceFailed`; arm yields `(IssueCode::SourceFailed, true, "retry the query")` | `SafeErrorCode::SourceFailed` | `crates/components/wallet-binding/src/results.rs:52` | a value like `SafeErrorCode::SourceFailed` | pure |
| `B86` | TimedOut arm | value matches `SafeErrorCode::TimedOut`; arm yields `(IssueCode::Timeout, true, "retry the query")` | `SafeErrorCode::TimedOut` | `crates/components/wallet-binding/src/results.rs:53` | a value like `SafeErrorCode::TimedOut` | pure |
| `B87` | PendingVerification arm | value matches `SafeErrorCode::PendingVerification`; arm yields `( IssueCode::PendingVerification, false, "verify the field definition against a dated frontend samp…` | `SafeErrorCode::PendingVerification` | `crates/components/wallet-binding/src/results.rs:54` | a value like `SafeErrorCode::PendingVerification` | pure |
| `B88` | OutputFailed arm | value matches `SafeErrorCode::ContractViolation \| SafeErrorCode::OutputFailed`; arm yields `( IssueCode::ContractViolation, false, "discard the mismatched task result and retry"` | `SafeErrorCode::ContractViolation \| SafeErrorCode::OutputFailed` | `crates/components/wallet-binding/src/results.rs:59` | a value like `SafeErrorCode::ContractViolation \| SafeErrorCode::OutputFai…` | pure |
| `B89` | Failed arm | value matches `ProcessResult::Refused(error) \| ProcessResult::Unavailable(error) \| ProcessResult::Failed…`; arm yields `Some(error)` | `ProcessResult::Refused(error)         \| ProcessResult::Unavailable(error)         \| ProcessResult::Failed(error)` | `crates/components/wallet-binding/src/results.rs:77` | a value like `ProcessResult::Refused(error) \| ProcessResult::Unavailable(…` | pure |
| `B90` | Completed arm | value matches `ProcessResult::Completed(_)`; arm yields `None, } }` | `ProcessResult::Completed(_)` | `crates/components/wallet-binding/src/results.rs:80` | a value like `ProcessResult::Completed(_)` | pure |

## Selection paths

```mermaid
flowchart TD
  E0(["wallet-binding::advance"])
  P1{"BindingTaskInput::Start(start)<br/>crates/components/wallet-binding/src/binding_task.rs:119"}
  B35["B35 Start arm"]
  E0 --> P1
  P1 -- "yes" --> B35
  P2{"BindingTaskInput::AddressInput(result)<br/>crates/components/wallet-binding/src/binding_task.rs:120"}
  B36["B36 AddressInput arm"]
  E0 --> P2
  P2 -- "yes" --> B36
  P3{"BindingTaskInput::Validation(result)<br/>crates/components/wallet-binding/src/binding_task.rs:121"}
  B37["B37 Validation arm"]
  E0 --> P3
  P3 -- "yes" --> B37
  P4{"BindingTaskInput::Read(result)<br/>crates/components/wallet-binding/src/binding_task.rs:122"}
  B38["B38 Read arm"]
  E0 --> P4
  P4 -- "yes" --> B38
  P5{"BindingTaskInput::Confirmation(result)<br/>crates/components/wallet-binding/src/binding_task.rs:123"}
  B39["B39 Confirmation arm"]
  E0 --> P5
  P5 -- "yes" --> B39
  P6{"BindingTaskInput::Store(result)<br/>crates/components/wallet-binding/src/binding_task.rs:124"}
  B40["B40 Store arm"]
  E0 --> P6
  P6 -- "yes" --> B40
  P7{"BindingTaskInput::Reread(result)<br/>crates/components/wallet-binding/src/binding_task.rs:125"}
  B41["B41 Reread arm"]
  E0 --> P7
  P7 -- "yes" --> B41
```

```mermaid
flowchart TD
  E0(["wallet-binding::start"])
  P1{"BindingTaskRequest::Bind<br/>crates/components/wallet-binding/src/binding_task.rs:143"}
  B42["B42 Bind arm"]
  E0 --> P1
  P1 -- "yes" --> B42
  P2{"BindingTaskRequest::View<br/>crates/components/wallet-binding/src/binding_task.rs:144"}
  B43["B43 View arm"]
  E0 --> P2
  P2 -- "yes" --> B43
  P3{"BindingTaskRequest::Unbind<br/>crates/components/wallet-binding/src/binding_task.rs:145"}
  B44["B44 Unbind arm"]
  E0 --> P3
  P3 -- "yes" --> B44
  P4{"BindingTaskRequest::Bind<br/>crates/components/wallet-binding/src/binding_task.rs:148"}
  B45["B45 Bind arm"]
  E0 --> P4
  P4 -- "yes" --> B45
  P5{"BindingTaskRequest::View &#124; BindingTaskRequest::Unbind<br/>crates/components/wallet-binding/src/binding_task.rs:149"}
  B46["B46 Unbind arm"]
  E0 --> P5
  P5 -- "yes" --> B46
```

```mermaid
flowchart TD
  E0(["wallet-binding::on_address_input"])
  P1{"ProcessResult::Completed(candidate)<br/>crates/components/wallet-binding/src/binding_task.rs:157"}
  B47["B47 Completed arm"]
  E0 --> P1
  P1 -- "yes" --> B47
  P2{"other<br/>crates/components/wallet-binding/src/binding_task.rs:160"}
  B48["B48 other arm"]
  E0 --> P2
  P2 -- "yes" --> B48
```

```mermaid
flowchart TD
  E0(["wallet-binding::on_validation"])
  P1{"ProcessResult::Completed(wallet)<br/>crates/components/wallet-binding/src/binding_task.rs:179"}
  B49["B49 Completed arm"]
  E0 --> P1
  P1 -- "yes" --> B49
  P2{"other<br/>crates/components/wallet-binding/src/binding_task.rs:183"}
  B50["B50 other arm"]
  E0 --> P2
  P2 -- "yes" --> B50
```

```mermaid
flowchart TD
  E0(["wallet-binding::on_read"])
  P1{"let ProcessResult::Completed(binding) = &amp;result<br/>crates/components/wallet-binding/src/binding_task.rs:198"}
  B51["B51 ProcessResult Completed guard"]
  E0 --> P1
  P1 -- "yes" --> B51
  P2{"BindingTaskRequest::Bind<br/>crates/components/wallet-binding/src/binding_task.rs:202"}
  B52["B52 Bind arm"]
  E0 --> P2
  P2 -- "yes" --> B52
  P3{"Some(intent)<br/>crates/components/wallet-binding/src/binding_task.rs:203"}
  B53["B53 Some arm"]
  E0 --> P3
  P3 -- "yes" --> B53
  P4{"None<br/>crates/components/wallet-binding/src/binding_task.rs:204"}
  B54["B54 None arm"]
  E0 --> P4
  P4 -- "yes" --> B54
  P5{"BindingTaskRequest::View<br/>crates/components/wallet-binding/src/binding_task.rs:218"}
  B55["B55 View arm"]
  E0 --> P5
  P5 -- "yes" --> B55
  P6{"BindingTaskRequest::Unbind<br/>crates/components/wallet-binding/src/binding_task.rs:219"}
  B56["B56 Unbind arm"]
  E0 --> P6
  P6 -- "yes" --> B56
```

```mermaid
flowchart TD
  E0(["wallet-binding::on_confirmation"])
  P1{"let Some(pending) = self.pending.clone() else<br/>crates/components/wallet-binding/src/binding_task.rs:229"}
  B57["B57 missing value"]
  E0 --> P1
  P1 -- "yes" --> B57
```

```mermaid
flowchart TD
  E0(["wallet-binding::continue_decision"])
  P1{"BindingDecision::Rejected(error) &#124; BindingDecision::SettingError(error)<br/>crates/components/wallet-binding/src/binding_task.rs:246"}
  B58["B58 SettingError arm"]
  E0 --> P1
  P1 -- "yes" --> B58
  P2{"BindingDecision::Current(binding)<br/>crates/components/wallet-binding/src/binding_task.rs:255"}
  B59["B59 Current arm"]
  E0 --> P2
  P2 -- "yes" --> B59
  P3{"BindingDecision::AwaitConfirmation(pending)<br/>crates/components/wallet-binding/src/binding_task.rs:259"}
  B60["B60 AwaitConfirmation arm"]
  E0 --> P3
  P3 -- "yes" --> B60
  P4{"pending.confirmation.scope != self.scope<br/>crates/components/wallet-binding/src/binding_task.rs:260"}
  B61["B61 pending confirmation guard"]
  E0 --> P4
  P4 -- "yes" --> B61
  P5{"BindingDecision::SubmitProposal(proposal)<br/>crates/components/wallet-binding/src/binding_task.rs:277"}
  B62["B62 SubmitProposal arm"]
  E0 --> P5
  P5 -- "yes" --> B62
```

```mermaid
flowchart TD
  E0(["wallet-binding::submit_proposal"])
  P1{"!contract_ok<br/>crates/components/wallet-binding/src/binding_task.rs:287"}
  B63["B63 contract_ok guard"]
  E0 --> P1
  P1 -- "yes" --> B63
```

```mermaid
flowchart TD
  E0(["wallet-binding::on_store"])
  P1{"let Some(proposal) = self.proposals.clone() else<br/>crates/components/wallet-binding/src/binding_task.rs:310"}
  B64["B64 missing value"]
  E0 --> P1
  P1 -- "yes" --> B64
  P2{"BindingChange::Set(wallet)<br/>crates/components/wallet-binding/src/binding_task.rs:325"}
  B65["B65 Set arm"]
  E0 --> P2
  P2 -- "yes" --> B65
  P3{"BindingChange::Clear<br/>crates/components/wallet-binding/src/binding_task.rs:326"}
  B66["B66 Clear arm"]
  E0 --> P3
  P3 -- "yes" --> B66
  P4{"StoreWriteResult::Applied(revision)<br/>crates/components/wallet-binding/src/binding_task.rs:335"}
  B67["B67 Applied arm"]
  E0 --> P4
  P4 -- "yes" --> B67
  P5{"BindingChange::Set(wallet)<br/>crates/components/wallet-binding/src/binding_task.rs:337"}
  B68["B68 Set arm"]
  E0 --> P5
  P5 -- "yes" --> B68
  P6{"BindingChange::Clear<br/>crates/components/wallet-binding/src/binding_task.rs:338"}
  B69["B69 Clear arm"]
  E0 --> P6
  P6 -- "yes" --> B69
  P7{"StoreWriteResult::Conflict(conflict)<br/>crates/components/wallet-binding/src/binding_task.rs:343"}
  B70["B70 Conflict arm"]
  E0 --> P7
  P7 -- "yes" --> B70
  P8{"StoreWriteResult::NotSubmitted(error)<br/>crates/components/wallet-binding/src/binding_task.rs:358"}
  B71["B71 NotSubmitted arm"]
  E0 --> P8
  P8 -- "yes" --> B71
  P9{"StoreWriteResult::Uncertain(error)<br/>crates/components/wallet-binding/src/binding_task.rs:364"}
  B72["B72 Uncertain arm"]
  E0 --> P9
  P9 -- "yes" --> B72
```

```mermaid
flowchart TD
  E0(["wallet-binding::on_reread"])
  P1{"let Some(context) = self.reread.take() else<br/>crates/components/wallet-binding/src/binding_task.rs:376"}
  B73["B73 missing value"]
  E0 --> P1
  P1 -- "yes" --> B73
  P2{"ProcessResult::Completed(binding)<br/>crates/components/wallet-binding/src/binding_task.rs:388"}
  B74["B74 Completed arm"]
  E0 --> P2
  P2 -- "yes" --> B74
  P3{"ProcessResult::Refused(_) &#124; ProcessResult::Unavailable(_) &#124; ProcessResult::Failed(_)<br/>crates/components/wallet-binding/src/binding_task.rs:392"}
  B75["B75 Failed arm"]
  E0 --> P3
  P3 -- "yes" --> B75
```

```mermaid
flowchart TD
  E0(["wallet-binding::issue_from_safe_error"])
  P1{"SafeErrorCode::InvalidInput &#124; SafeErrorCode::SensitiveInput &#124; SafeErrorCode::NotConfirmed<br/>crates/components/wallet-binding/src/results.rs:9"}
  B76["B76 NotConfirmed arm"]
  E0 --> P1
  P1 -- "yes" --> B76
  P2{"SafeErrorCode::SettingUnreadable<br/>crates/components/wallet-binding/src/results.rs:16"}
  B77["B77 SettingUnreadable arm"]
  E0 --> P2
  P2 -- "yes" --> B77
  P3{"SafeErrorCode::SettingInvalidVersion<br/>crates/components/wallet-binding/src/results.rs:21"}
  B78["B78 SettingInvalidVersion arm"]
  E0 --> P3
  P3 -- "yes" --> B78
  P4{"SafeErrorCode::SettingCorrupt<br/>crates/components/wallet-binding/src/results.rs:26"}
  B79["B79 SettingCorrupt arm"]
  E0 --> P4
  P4 -- "yes" --> B79
  P5{"SafeErrorCode::Unbound<br/>crates/components/wallet-binding/src/results.rs:31"}
  B80["B80 Unbound arm"]
  E0 --> P5
  P5 -- "yes" --> B80
  P6{"SafeErrorCode::WriteConflict<br/>crates/components/wallet-binding/src/results.rs:32"}
  B81["B81 WriteConflict arm"]
  E0 --> P6
  P6 -- "yes" --> B81
  P7{"SafeErrorCode::WriteNotSubmitted<br/>crates/components/wallet-binding/src/results.rs:37"}
  B82["B82 WriteNotSubmitted arm"]
  E0 --> P7
  P7 -- "yes" --> B82
  P8{"SafeErrorCode::WriteUncertain<br/>crates/components/wallet-binding/src/results.rs:42"}
  B83["B83 WriteUncertain arm"]
  E0 --> P8
  P8 -- "yes" --> B83
  P9{"SafeErrorCode::UnsupportedSource<br/>crates/components/wallet-binding/src/results.rs:47"}
  B84["B84 UnsupportedSource arm"]
  E0 --> P9
  P9 -- "yes" --> B84
  P10{"SafeErrorCode::SourceFailed<br/>crates/components/wallet-binding/src/results.rs:52"}
  B85["B85 SourceFailed arm"]
  E0 --> P10
  P10 -- "yes" --> B85
  P11{"SafeErrorCode::TimedOut<br/>crates/components/wallet-binding/src/results.rs:53"}
  B86["B86 TimedOut arm"]
  E0 --> P11
  P11 -- "yes" --> B86
  P12{"SafeErrorCode::PendingVerification<br/>crates/components/wallet-binding/src/results.rs:54"}
  B87["B87 PendingVerification arm"]
  E0 --> P12
  P12 -- "yes" --> B87
  P13{"SafeErrorCode::ContractViolation &#124; SafeErrorCode::OutputFailed<br/>crates/components/wallet-binding/src/results.rs:59"}
  B88["B88 OutputFailed arm"]
  E0 --> P13
  P13 -- "yes" --> B88
```

```mermaid
flowchart TD
  E0(["wallet-binding::process_result_error"])
  P1{"ProcessResult::Refused(error) &#124; ProcessResult::Unavailable(error) &#124; ProcessResult::Failed(error)<br/>crates/components/wallet-binding/src/results.rs:77"}
  B89["B89 Failed arm"]
  E0 --> P1
  P1 -- "yes" --> B89
  P2{"ProcessResult::Completed(_)<br/>crates/components/wallet-binding/src/results.rs:80"}
  B90["B90 Completed arm"]
  E0 --> P2
  P2 -- "yes" --> B90
```

<!-- retired: B01, B02, B03, B04, B05, B06, B07, B08, B09, B10, B11, B12, B13, B14, B15, B16, B17, B18, B19, B20, B21, B22, B23, B24, B25, B26, B27, B28, B29, B30, B31, B32, B33, B34 -->

<!-- branch-map: {"version":1,"mode":"d282e1581f0f7e8104f96025","ignored":["01c739b35f56211c5b3d2e91","031988e6478a93137c0d17a3","03e7f09272a4fa696e3c0a04","048c1f2933c65fd13be2472a","0b29f02851814b6376566f3c","273fba21a869e730387871bd","2ed669c31d21bf9eacecf5e6","32cbee6a48853f57b9e35d08","3e799cbd8d5d299e34823203","534ead9cf11a527e72b4d811","582405f1cf5b978a12b8a0c3","58ad240e05489a88e21a58ab","5b9ceb8854293fc2665d84b0","5df76b5562e2676608328cd1","60cef372c6ac79df301ac6c5","7a8260e3229a4c35fedd0c7b","7ed248739bc1d604327e3719","895ea8f409f463464b0d8408","8ee9362782657095136ed116","90595bb8bac8832421bb5315","9698b3d9ccbc99d8ff4b398f","97dd1b76bbe7c10deafd0e8b","a846822979c26f4848be12c3","b695e2183fa61b375e93de45","be755583dd94fea620a2a9b5","c2f3d0c910d502cea7680a31","cd81eb6a6b7459b15c6eccfb","cfc47dcd70ebfb0cfc682aa5","d177d53cd0b23fa61007f449","dd5bc9afbe0a89f30d9d8791","e4828648202a13d904e25f70","eb09195c8330030ba1933aad","efb0c24f59334bada420cfaa","f573f83a78597c8010cdf566"],"rows":{"B35":["c50ee586bd5dd15914852838","35ad9849fbdb44f70e8e1084"],"B36":["c50ee586bd5dd15914852838","5698ae9c160d762f239dba2d"],"B37":["c50ee586bd5dd15914852838","14e3a3a9aa7dd883714064a2"],"B38":["c50ee586bd5dd15914852838","7cb93505ed58bea1045360a4"],"B39":["c50ee586bd5dd15914852838","4fd0dc77f41064c39f77ad4e"],"B40":["c50ee586bd5dd15914852838","0971816de7c5cec6475b0157"],"B41":["c50ee586bd5dd15914852838","ea42ea639348437930a211ed"],"B42":["7c96e33d411016831d7388ac","0ad63d02767ff2dad8a62780"],"B43":["7c96e33d411016831d7388ac","5d78b8a69601e1ce76b5d58b"],"B44":["7c96e33d411016831d7388ac","1da6a304bc1461a3f3fe387e"],"B45":["7c96e33d411016831d7388ac","b00e003eb75be737f9a8e61b"],"B46":["7c96e33d411016831d7388ac","322ca4223c683a335b66de0f"],"B47":["af0ed41312faaa160f2bae0a","0c207d7f5a7877b5a4919720"],"B48":["af0ed41312faaa160f2bae0a","a24a35b0af726cd67f8b3dfb"],"B49":["8a3d7e30f406515846d931a4","5c87d323870e64ab6b36e996"],"B50":["8a3d7e30f406515846d931a4","f09939ce934f3f9464739820"],"B51":["d95f466047acd6a3b342cc07","7c030dcb0de6933eb5cf99ac"],"B52":["d1665a94bc7e4c0e4c69db36","a56267850a897f775117fa7a"],"B53":["d1665a94bc7e4c0e4c69db36","bd58d23ceba07b1581c7a48e"],"B54":["d1665a94bc7e4c0e4c69db36","4f60374b7a09e9092f8464b3"],"B55":["d1665a94bc7e4c0e4c69db36","6096a77bce981851fd54ae7a"],"B56":["d1665a94bc7e4c0e4c69db36","e5918f707457359ecce0e811"],"B57":["16814dcf22bf952996f0aa00","e5cedc8bf3e547f38c54ea16"],"B58":["ec107967bca80b528a35019b","46b2abce5c4f0492f4108ef1"],"B59":["ec107967bca80b528a35019b","1aa10bce01c2c596408f6d76"],"B60":["ec107967bca80b528a35019b","6beeedcf2de3696ca8f8fd99"],"B61":["f424cfdc0c4db01fb34afbf6","72115f4d08ba598d424c565b"],"B62":["ec107967bca80b528a35019b","55b5e4536d127551e0fb4d05"],"B63":["adb90c9a484be48f55016589","56099240fbef2d3d04cfdd4b"],"B64":["7b74b0f69126ffe740255a09","fbe2e4188ea0202bcfc3b611"],"B65":["f7f5d7e61ec0305b904f581e","b9459a1d84607b227d1f3263"],"B66":["f7f5d7e61ec0305b904f581e","97122e4a0663d41e8db8b56a"],"B67":["f7f5d7e61ec0305b904f581e","1fee88f3b0cc287b8c1428ef"],"B68":["f7f5d7e61ec0305b904f581e","20b4d91a26dcbf2027df05aa"],"B69":["f7f5d7e61ec0305b904f581e","093016a99f9af3ea98d6b19c"],"B70":["f7f5d7e61ec0305b904f581e","77d4f257049c397f5ffba3b0"],"B71":["f7f5d7e61ec0305b904f581e","0a24b422864cd40e21e6261d"],"B72":["f7f5d7e61ec0305b904f581e","546785fdb14a226df2bcf11c"],"B73":["62db72bb4ecc367214c24568","bcd18c7d877904f611fbe021"],"B74":["71c07019366562cd381cec76","84fbc8aa1f267c7c15429744"],"B75":["71c07019366562cd381cec76","f464a6ce42078a37b3de4b1a"],"B76":["8987cb6bfdcc9174789c5fbb","c7600f1608e964015fc5def9"],"B77":["8987cb6bfdcc9174789c5fbb","857a208484b3f805c25f2553"],"B78":["8987cb6bfdcc9174789c5fbb","1823b5cb8f5eba1139e65cbe"],"B79":["8987cb6bfdcc9174789c5fbb","b961da92456cd926eadc592e"],"B80":["8987cb6bfdcc9174789c5fbb","79c0356d6d0ca37ea48b18f5"],"B81":["8987cb6bfdcc9174789c5fbb","1fee31a2038cd4df89db6e0b"],"B82":["8987cb6bfdcc9174789c5fbb","baa8c39b1d3afdd17b1f596d"],"B83":["8987cb6bfdcc9174789c5fbb","5aeed8f8f1140d192cc7dde6"],"B84":["8987cb6bfdcc9174789c5fbb","255b51c4997a8f377c3bf8b0"],"B85":["8987cb6bfdcc9174789c5fbb","d46ec6e603fa4178ed434001"],"B86":["8987cb6bfdcc9174789c5fbb","3821cf3ab464ca31c212254e"],"B87":["8987cb6bfdcc9174789c5fbb","9324a7058515573d881efe3e"],"B88":["8987cb6bfdcc9174789c5fbb","b863313fc2d3e5c8103733e9"],"B89":["1f7ad2dd222729030b629412","81b63c40be40aef1680a2842"],"B90":["1f7ad2dd222729030b629412","5ce17507d645d642f45e65ce"]}} -->
<!-- generated: 3cbaca444ece0ea7c6f96d0691fc12ff3de83b0b @ 2026-12-26 -->
<!-- study:end -->
