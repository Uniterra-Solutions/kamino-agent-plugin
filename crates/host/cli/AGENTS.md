# host-cli

`kamino-agent-host` (binary `kamino-agent`) is the host-layer CLI Host: table-driven Host actor (multiple `machine!` in `host/machine.rs`), sole external clock entry, exclusive shared-setting and preview write authority, reverse-order resource lifecycle, plugin assembly adapters (`RealTaskRunner`, offline/live/`production_d1_b`), and CLI command dispatch (`bind`/`view`/`unbind`/`query`/`positions` plus the four v2 position-management commands). It only coordinates public task contracts, never calls plugin internal helpers, does not read keys, does not link OpenSSL, and does not connect to the signer control socket.

## Entries and contracts

- Binary/CLI: `src/main.rs`, `src/position_cli.rs`; Host flow: `host/mod.rs`, `host/position.rs`, `host/write.rs`, `host/tasks*.rs`, `host/lifecycle.rs`.
- v2 position commands: `deposit-collateral`, `withdraw-collateral`, `repay`, `borrow`. Default/`--simulate-only` only simulate: do not open signer socket, do not send, do not query status; non-allowlisted Scope or stale/Farm restricted plans are `SimulationOnly`, write no preview, no digest/expiresAt, and re-planning into a restricted plan is rejected with `ExecutionDisabled`; the KLend plugin may return `ExecuteAllowed` only for the single verified existing-position Scope market/reserve allowlist, which then uses the same replay/re-simulate/signer/preview gates. `--execute --confirm-digest` authorizes real signing/sending only in the version-reviewed `production_d1_b` constructor; other assemblies return `ExecutionDisabled`. Real mainnet signing/sending is unverified (unsigned simulation only).
- The original four cases' T48 results described in the project brief (unsigned simulation only): withdraw 1000 collateral and deposit 100 liquidity succeeded; deposit 1000 `InsufficientAmount`, repay 1000 `NoDebt`, borrow 1000 `NetValueRemainingTooSmall`.
- Signing boundary: the CLI only calls `GetIdentity`/`SignMessage` through the Unix sign socket; `--signer-socket` takes precedence over `KAMINO_SIGNER_SOCKET` and connects only in execute mode.
- The scanner does not expand this repository's `machine!`; tables retain main branches of CLI parsing, Host dispatch/position flow/simulation/send tracking, pruning some detail helpers.

<!-- study:begin -->

## Branches

| id | branch | behaviour (observable) | trigger (citation) | site | example | notes |
| --- | --- | --- | --- | --- | --- | --- |
| `B37` | UnbindRoute arm | value matches `host_command_flow::State::BindRoute \| host_command_flow::State::ViewRoute \| host_command_…`; arm updates: run.report = Some(report.report) | `host_command_flow::State::BindRoute             \| host_command_flow::State::ViewRoute             \| host_command_flow::State::UnbindRoute` | `crates/host/cli/src/host/mod.rs:876` | a value like `host_command_flow::State::BindRoute \| host_command_flow::St…` | pure |
| `B38` | BindRoute arm | value matches `host_command_flow::State::BindRoute`; arm yields `BindingTaskRequest::Bind` | `host_command_flow::State::BindRoute` | `crates/host/cli/src/host/mod.rs:880` | a value like `host_command_flow::State::BindRoute` | pure |
| `B39` | ViewRoute arm | value matches `host_command_flow::State::ViewRoute`; arm yields `BindingTaskRequest::View` | `host_command_flow::State::ViewRoute` | `crates/host/cli/src/host/mod.rs:881` | a value like `host_command_flow::State::ViewRoute` | pure |
| `B40` | UnbindRoute arm | value matches `host_command_flow::State::UnbindRoute`; arm yields `BindingTaskRequest::Unbind` | `host_command_flow::State::UnbindRoute` | `crates/host/cli/src/host/mod.rs:882` | a value like `host_command_flow::State::UnbindRoute` | pure |
| `B41` | default arm | value matches `_`; arm yields `unreachable!("binding route is exhaustive"), }; run.lifecycle.acquire("binding-task"); let report =…` | `_` | `crates/host/cli/src/host/mod.rs:883` | a value like `_` | pure |
| `B42` | QueryRoute arm | value matches `host_command_flow::State::QueryRoute`; arm updates: run.report = Some(report.report) | `host_command_flow::State::QueryRoute` | `crates/host/cli/src/host/mod.rs:891` | a value like `host_command_flow::State::QueryRoute` | pure |
| `B43` | Cancelled arm | value matches `QueryFlowOutcome::Cancelled`; caller receives `HostOutcome::from_run(&run, HostStatus::Cancelled)` | `QueryFlowOutcome::Cancelled` | `crates/host/cli/src/host/mod.rs:894` | a value like `QueryFlowOutcome::Cancelled` | impure ; partial: helper run_query_flow |
| `B44` | Report arm | value matches `QueryFlowOutcome::Report(report)`; arm updates: run.report = Some(report.report) | `QueryFlowOutcome::Report(report)` | `crates/host/cli/src/host/mod.rs:898` | a value like `QueryFlowOutcome::Report(report)` | impure ; partial: helper run_query_flow |
| `B45` | Received arm | value matches `host_command_flow::State::Received`; panics via unreachable | `host_command_flow::State::Received` | `crates/host/cli/src/host/mod.rs:904` | a value like `host_command_flow::State::Received` | pure |
| `B46` | Reported arm | value matches `host_output_flow::State::Reported`; arm yields `HostStatus::Reported` | `host_output_flow::State::Reported` | `crates/host/cli/src/host/mod.rs:911` | a value like `host_output_flow::State::Reported` | pure |
| `B47` | OutputFailed arm | value matches `host_output_flow::State::OutputFailed`; arm yields `HostStatus::OutputFailed` | `host_output_flow::State::OutputFailed` | `crates/host/cli/src/host/mod.rs:912` | a value like `host_output_flow::State::OutputFailed` | pure |
| `B48` | default arm | value matches `_`; arm yields `unreachable!("output flow only ends in a terminal state"), }; HostOutcome::from_run(&run, host_stat…` | `_` | `crates/host/cli/src/host/mod.rs:913` | a value like `_` | pure |
| `B129` | PlanPosition arm | value matches `PositionTaskRequirement::PlanPosition`; arm yields `self.plan_position(request, task, state, run)` | `PositionTaskRequirement::PlanPosition` | `crates/host/cli/src/host/position.rs:509` | a value like `PositionTaskRequirement::PlanPosition` | pure |
| `B130` | LoadOriginalPreview arm | value matches `PositionTaskRequirement::LoadOriginalPreview { digest }`; arm updates: state.preview_record = Some(record.clone()) | `PositionTaskRequirement::LoadOriginalPreview { digest }` | `crates/host/cli/src/host/position.rs:510` | a value like `PositionTaskRequirement::LoadOriginalPreview { digest }` | pure |
| `B131` | Ok arm | value matches `Ok(record)`; arm updates: state.preview_record = Some(record.clone()) | `Ok(record)` | `crates/host/cli/src/host/position.rs:519` | a value like `Ok(record)` | pure |
| `B132` | Err arm | value matches `Err(error)`; arm yields `PositionTaskResult::Failed(PositionFailure::new(error)), }; task.load_original_result(result, run.n…` | `Err(error)` | `crates/host/cli/src/host/position.rs:523` | a value like `Err(error)` | pure |
| `B133` | CompilePositionPlan arm | value matches `PositionTaskRequirement::CompilePositionPlan`; arm yields `self.compile_position(task, state, run)` | `PositionTaskRequirement::CompilePositionPlan` | `crates/host/cli/src/host/position.rs:527` | a value like `PositionTaskRequirement::CompilePositionPlan` | pure |
| `B134` | SimulatePositionTransaction arm | value matches `PositionTaskRequirement::SimulatePositionTransaction`; enters this arm and continues | `PositionTaskRequirement::SimulatePositionTransaction` | `crates/host/cli/src/host/position.rs:528` | a value like `PositionTaskRequirement::SimulatePositionTransaction` | pure |
| `B135` | StorePreview arm | value matches `PositionTaskRequirement::StorePreview { record }`; arm updates: state.preview_record = Some(record) | `PositionTaskRequirement::StorePreview { record }` | `crates/host/cli/src/host/position.rs:531` | a value like `PositionTaskRequirement::StorePreview { record }` | pure |
| `B136` | Completed arm | value matches `ProcessResult::Completed(record)`; arm updates: state.preview_record = Some(record) | `ProcessResult::Completed(record)` | `crates/host/cli/src/host/position.rs:537` | a value like `ProcessResult::Completed(record)` | pure |
| `B137` | Failed arm | value matches `ProcessResult::Refused(_) \| ProcessResult::Unavailable(_) \| ProcessResult::Failed(_)`; arm yields `task.preview_unavailable(run.now), }` | `ProcessResult::Refused(_)                     \| ProcessResult::Unavailable(_)                     \| ProcessResult::Failed(_)` | `crates/host/cli/src/host/position.rs:541` | a value like `ProcessResult::Refused(_) \| ProcessResult::Unavailable(_) \|…` | pure |
| `B138` | CheckSignerIdentity arm | value matches `PositionTaskRequirement::CheckSignerIdentity`; enters this arm and continues | `PositionTaskRequirement::CheckSignerIdentity` | `crates/host/cli/src/host/position.rs:546` | a value like `PositionTaskRequirement::CheckSignerIdentity` | pure |
| `B139` | Ok arm | value matches `Ok(key)`; arm yields `PositionTaskResult::Completed(key)` | `Ok(key)` | `crates/host/cli/src/host/position.rs:551` | a value like `Ok(key)` | impure ; partial: external read descriptor |
| `B140` | Err arm | value matches `Err(error)`; arm yields `PositionTaskResult::Failed(PositionFailure::new(error)), }; task.signer_identity_result(run.now, re…` | `Err(error)` | `crates/host/cli/src/host/position.rs:552` | a value like `Err(error)` | impure ; partial: external read descriptor |
| `B141` | ClaimPreview arm | value matches `PositionTaskRequirement::ClaimPreview { digest, expected_revision, }`; arm updates: state.preview_record = Some(record) | `PositionTaskRequirement::ClaimPreview {                 digest,                 expected_revision,             }` | `crates/host/cli/src/host/position.rs:556` | a value like `PositionTaskRequirement::ClaimPreview { digest, expected_re…` | pure |
| `B142` | Ok arm | value matches `Ok(record)`; arm updates: state.preview_record = Some(record) | `Ok(record)` | `crates/host/cli/src/host/position.rs:571` | a value like `Ok(record)` | pure |
| `B143` | Err arm | value matches `Err(error)`; arm yields `task.claim_failed(run.now, PositionFailure::new(error)), } }` | `Err(error)` | `crates/host/cli/src/host/position.rs:575` | a value like `Err(error)` | pure |
| `B144` | PrepareSignRequest arm | value matches `PositionTaskRequirement::PrepareSignRequest`; enters this arm and continues | `PositionTaskRequirement::PrepareSignRequest` | `crates/host/cli/src/host/position.rs:578` | a value like `PositionTaskRequirement::PrepareSignRequest` | pure |
| `B145` | PersistFrozenSignature arm | value matches `PositionTaskRequirement::PersistFrozenSignature { signature }`; enters this arm and continues | `PositionTaskRequirement::PersistFrozenSignature { signature }` | `crates/host/cli/src/host/position.rs:581` | a value like `PositionTaskRequirement::PersistFrozenSignature { signature…` | pure |
| `B146` | BroadcastFrozenTransaction arm | value matches `PositionTaskRequirement::BroadcastFrozenTransaction`; enters this arm and continues | `PositionTaskRequirement::BroadcastFrozenTransaction` | `crates/host/cli/src/host/position.rs:584` | a value like `PositionTaskRequirement::BroadcastFrozenTransaction` | pure |
| `B147` | propagate error | when `state .signed_transaction .clone() .ok_or_else(\|\| contract_error())?` fails; the error from `state .signed_transaction .clone() .ok_or_else(\|\| contract_…` is propagated | `state                     .signed_transaction                     .clone()                     .ok_or_else(\|\| contract_error())?` | `crates/host/cli/src/host/position.rs:585` | dependency returns Err for `state .signed_transaction .clone() .ok_or_else(\|\| contract_error())?` | impure ; partial: helper closure_expression |
| `B148` | DuplicateAccepted arm | value matches `Ok(SendOutcome::Accepted { signature }) \| Ok(SendOutcome::DuplicateAccepted { signature })`; enters this arm and continues | `Ok(SendOutcome::Accepted { signature })                     \| Ok(SendOutcome::DuplicateAccepted { signature })` | `crates/host/cli/src/host/position.rs:592` | a value like `Ok(SendOutcome::Accepted { signature }) \| Ok(SendOutcome::D…` | impure ; partial: external read descriptor,signed |
| `B149` | Rejected arm | value matches `Ok(SendOutcome::Rejected { code })`; enters this arm and continues | `Ok(SendOutcome::Rejected { code })` | `crates/host/cli/src/host/position.rs:596` | a value like `Ok(SendOutcome::Rejected { code })` | impure ; partial: external read descriptor,signed |
| `B150` | Err arm | value matches `Err(_)`; arm yields `task.broadcast_ambiguous(run.now), } }` | `Err(_)` | `crates/host/cli/src/host/position.rs:599` | a value like `Err(_)` | impure ; partial: external read descriptor,signed |
| `B151` | ResendFrozenTransaction arm | value matches `PositionTaskRequirement::ResendFrozenTransaction`; enters this arm and continues | `PositionTaskRequirement::ResendFrozenTransaction` | `crates/host/cli/src/host/position.rs:602` | a value like `PositionTaskRequirement::ResendFrozenTransaction` | pure |
| `B152` | propagate error | when `state .signed_transaction .clone() .ok_or_else(\|\| contract_error())?` fails; the error from `state .signed_transaction .clone() .ok_or_else(\|\| contract_…` is propagated | `state                     .signed_transaction                     .clone()                     .ok_or_else(\|\| contract_error())?` | `crates/host/cli/src/host/position.rs:603` | dependency returns Err for `state .signed_transaction .clone() .ok_or_else(\|\| contract_error())?` | impure ; partial: helper closure_expression |
| `B153` | Ok arm | value matches `Ok(_)`; arm yields `task.status_absent(run.now)` | `Ok(_)` | `crates/host/cli/src/host/position.rs:610` | a value like `Ok(_)` | impure ; partial: external read descriptor |
| `B154` | Err arm | value matches `Err(error)`; arm yields `task.status_unresolved(error, run.now), } }` | `Err(error)` | `crates/host/cli/src/host/position.rs:611` | a value like `Err(error)` | impure ; partial: external read descriptor |
| `B155` | CheckSignatureStatus arm | value matches `PositionTaskRequirement::CheckSignatureStatus { signature }`; enters this arm and continues | `PositionTaskRequirement::CheckSignatureStatus { signature }` | `crates/host/cli/src/host/position.rs:614` | a value like `PositionTaskRequirement::CheckSignatureStatus { signature }` | pure |
| `B156` | Confirmed) arm | value matches `Ok(PositionStatus::Confirmed)`; enters this arm and continues | `Ok(PositionStatus::Confirmed)` | `crates/host/cli/src/host/position.rs:618` | a value like `Ok(PositionStatus::Confirmed)` | impure ; partial: external read signature |
| `B157` | Failed) arm | value matches `Ok(PositionStatus::Failed)`; arm yields `task.status_failed( PositionError::Write { code: WriteErrorCode::SubmitRejected, }` | `Ok(PositionStatus::Failed)` | `crates/host/cli/src/host/position.rs:621` | a value like `Ok(PositionStatus::Failed)` | impure ; partial: external read signature |
| `B158` | Unknown) arm | value matches `Ok(PositionStatus::Unknown)`; arm yields `task.status_unresolved( PositionError::Write { code: WriteErrorCode::SubmitUnknown, }` | `Ok(PositionStatus::Unknown)` | `crates/host/cli/src/host/position.rs:627` | a value like `Ok(PositionStatus::Unknown)` | impure ; partial: external read signature |
| `B159` | Ok arm | value matches `Ok(_)`; arm yields `Err(contract_error())` | `Ok(_)` | `crates/host/cli/src/host/position.rs:633` | a value like `Ok(_)` | impure ; partial: external read signature |
| `B160` | Err arm | value matches `Err(error)`; arm yields `task.status_unresolved(error, run.now), } } }` | `Err(error)` | `crates/host/cli/src/host/position.rs:634` | a value like `Err(error)` | impure ; partial: external read signature |
| `B182` | propagate error | when `state.plan.clone().ok_or_else(\|\| contract_error())?` fails; the error from `state.plan.clone().ok_or_else(\|\| contract_error())` is propagated | `state.plan.clone().ok_or_else(\|\| contract_error())?` | `crates/host/cli/src/host/position.rs:774` | dependency returns Err for `state.plan.clone().ok_or_else(\|\| contract_error())?` | impure ; partial: helper closure_expression |
| `B183` | propagate error | when `state.message.clone().ok_or_else(\|\| contract_error())?` fails; the error from `state.message.clone().ok_or_else(\|\| contract_error())` is propagated | `state.message.clone().ok_or_else(\|\| contract_error())?` | `crates/host/cli/src/host/position.rs:775` | dependency returns Err for `state.message.clone().ok_or_else(\|\| contract_error())?` | impure ; partial: helper closure_expression |
| `B184` | propagate error | when `state.digest.ok_or_else(\|\| contract_error())?` fails; the error from `state.digest.ok_or_else(\|\| contract_error())` is propagated | `state.digest.ok_or_else(\|\| contract_error())?` | `crates/host/cli/src/host/position.rs:776` | dependency returns Err for `state.digest.ok_or_else(\|\| contract_error())?` | impure ; partial: helper closure_expression |
| `B185` | propagate error | when `state.snapshot.clone().ok_or_else(\|\| contract_error())?` fails; the error from `state.snapshot.clone().ok_or_else(\|\| contract_error())` is propagated | `state.snapshot.clone().ok_or_else(\|\| contract_error())?` | `crates/host/cli/src/host/position.rs:777` | dependency returns Err for `state.snapshot.clone().ok_or_else(\|\| contract_error())?` | impure ; partial: helper closure_expression |
| `B186` | propagate error | when `state .blockhash_context_slot .ok_or_else(\|\| contract_error())?` fails; the error from `state .blockhash_context_slot .ok_or_else(\|\| contract_error…` is propagated | `state             .blockhash_context_slot             .ok_or_else(\|\| contract_error())?` | `crates/host/cli/src/host/position.rs:778` | dependency returns Err for `state .blockhash_context_slot .ok_or_else(\|\| contract_error())?` | impure ; partial: helper closure_expression |
| `B187` | Completed arm | value matches `PositionTaskResult::Completed(request)`; arm yields `request` | `PositionTaskResult::Completed(request)` | `crates/host/cli/src/host/position.rs:790` | a value like `PositionTaskResult::Completed(request)` | impure ; partial: helper simulation_post_accounts |
| `B188` | Failed arm | value matches `PositionTaskResult::Failed(failure)`; arm yields `return task.pre_simulation_failed(failure), }; let config = match self.transports.tx_config()` | `PositionTaskResult::Failed(failure)` | `crates/host/cli/src/host/position.rs:791` | a value like `PositionTaskResult::Failed(failure)` | impure ; partial: helper simulation_post_accounts |
| `B189` | Ok arm | value matches `Ok(config)`; arm yields `config` | `Ok(config)` | `crates/host/cli/src/host/position.rs:794` | a value like `Ok(config)` | impure ; partial: helper tx_config |
| `B190` | Err arm | value matches `Err(error)`; caller receives `task.pre_simulation_failed(PositionFailure::new(error))` | `Err(error)` | `crates/host/cli/src/host/position.rs:795` | a value like `Err(error)` | impure ; partial: helper tx_config |
| `B191` | Completed arm | value matches `PositionTaskResult::Completed(fee)`; arm yields `fee` | `PositionTaskResult::Completed(fee)` | `crates/host/cli/src/host/position.rs:806` | a value like `PositionTaskResult::Completed(fee)` | pure |
| `B192` | Failed arm | value matches `PositionTaskResult::Failed(failure)`; arm yields `return task.pre_simulation_failed(failure), }; let mut measured_rent: u64 = 0;` | `PositionTaskResult::Failed(failure)` | `crates/host/cli/src/host/position.rs:807` | a value like `PositionTaskResult::Failed(failure)` | pure |
| `B193` | Ok arm | value matches `Ok(lamports)`; arm yields `lamports` | `Ok(lamports)` | `crates/host/cli/src/host/position.rs:818` | a value like `Ok(lamports)` | pure |
| `B194` | Err arm | value matches `Err(error)`; caller receives `task.pre_simulation_failed(PositionFailure::new(map_tx_error(error)))` | `Err(error)` | `crates/host/cli/src/host/position.rs:819` | a value like `Err(error)` | pure |
| `B195` | Some arm | value matches `Some(value)`; arm yields `value` | `Some(value)` | `crates/host/cli/src/host/position.rs:824` | a value like `Some(value)` | pure |
| `B196` | None arm | value matches `None`; caller receives `task.pre_simulation_failed(PositionFailure::new( PositionError::Write { code: WriteErrorCode…` | `None` | `crates/host/cli/src/host/position.rs:825` | a value like `None` | pure |
| `B197` | error PositionPolicySession guard | when `let Err(error) = PositionPolicySession::validate_measured_limits(&plan, fee_lamports, measured_rent)` holds; caller receives `task.pre_simulation_failed(PositionFailure::new(error))` | `let Err(error) =             PositionPolicySession::validate_measured_limits(&plan, fee_lamports, measured_rent)` | `crates/host/cli/src/host/position.rs:834` | input with `let Err(error) = PositionPolicySession::validate_measured_l…` true | impure ; partial: helper validate_measured_limits |
| `B198` | measured_rent plan guard | when `measured_rent != plan.total_rent_lamports()` holds; caller receives `task.pre_simulation_failed(PositionFailure::new(PositionError::Write { code: WriteErrorCode:…` | `measured_rent != plan.total_rent_lamports()` | `crates/host/cli/src/host/position.rs:839` | input with `measured_rent != plan.total_rent_lamports()` true | impure ; partial: helper total_rent_lamports |
| `B199` | Completed arm | value matches `PositionTaskResult::Completed(receipt)`; arm yields `self.planner.validate_simulation( descriptor, &plan, &snapshot` | `PositionTaskResult::Completed(receipt)` | `crates/host/cli/src/host/position.rs:857` | a value like `PositionTaskResult::Completed(receipt)` | pure |
| `B200` | Failed arm | value matches `PositionTaskResult::Failed(failure)`; arm yields `PositionTaskResult::Failed(failure), }; run.leave(); match validated` | `PositionTaskResult::Failed(failure)` | `crates/host/cli/src/host/position.rs:865` | a value like `PositionTaskResult::Failed(failure)` | pure |
| `B201` | Completed arm | value matches `PositionTaskResult::Completed(receipt)`; enters this arm and continues | `PositionTaskResult::Completed(receipt)` | `crates/host/cli/src/host/position.rs:869` | a value like `PositionTaskResult::Completed(receipt)` | pure |
| `B202` | request mode guard | when `request.mode().is_execute()` holds; takes this branch and continues with the branch result | `request.mode().is_execute()` | `crates/host/cli/src/host/position.rs:870` | input with `request.mode().is_execute()` true | impure ; partial: helper is_execute |
| `B203` | fallback branch | when no earlier guard holds; takes this branch and continues with the branch result | `!(request.mode().is_execute())` | `crates/host/cli/src/host/position.rs:872` | input that matches none of the earlier predicates | impure ; partial: helper is_execute |
| `B204` | Failed arm | value matches `PositionTaskResult::Failed(failure)`; enters this arm and continues | `PositionTaskResult::Failed(failure)` | `crates/host/cli/src/host/position.rs:877` | a value like `PositionTaskResult::Failed(failure)` | pure |
| `B205` | request mode guard | when `request.mode().is_execute()` holds; takes this branch and continues with the branch result | `request.mode().is_execute()` | `crates/host/cli/src/host/position.rs:878` | input with `request.mode().is_execute()` true | impure ; partial: helper is_execute |
| `B206` | fallback branch | when no earlier guard holds; takes this branch and continues with the branch result | `!(request.mode().is_execute())` | `crates/host/cli/src/host/position.rs:880` | input that matches none of the earlier predicates | impure ; partial: helper is_execute |
| `B446` | task SubmitTransactionTask guard | when `task != SubmitTransactionTask::descriptor()` holds; caller receives `Ok(SendOutcome::Rejected { code: WriteErrorCode::ContractViolation, })` | `task != SubmitTransactionTask::descriptor()` | `crates/host/cli/src/host/tasks/execution.rs:436` | input with `task != SubmitTransactionTask::descriptor()` true | impure ; partial: helper descriptor |
| `B447` | broadcast_started frozen guard | when `state.broadcast_started \|\| state.frozen.as_ref() != Some(signed) \|\| state.final_status.is_some()` holds; caller receives `Ok(SendOutcome::Rejected { code: WriteErrorCode::ContractViolation, })` | `state.broadcast_started         \|\| state.frozen.as_ref() != Some(signed)         \|\| state.final_status.is_some()` | `crates/host/cli/src/host/tasks/execution.rs:441` | input with `state.broadcast_started \|\| state.frozen.as_ref() != Some(si…` true | impure ; partial: helper Some |
| `B448` | frozen_record_ok guard | when `!frozen_record_ok` holds; caller receives `Ok(SendOutcome::Rejected { code: WriteErrorCode::ContractViolation, })` | `!frozen_record_ok` | `crates/host/cli/src/host/tasks/execution.rs:455` | input with `!frozen_record_ok` true | pure |
| `B449` | Ok arm | value matches `Ok(config)`; arm yields `config` | `Ok(config)` | `crates/host/cli/src/host/tasks/execution.rs:461` | a value like `Ok(config)` | impure ; partial: helper map_tx_config |
| `B450` | Err arm | value matches `Err(_)`; caller receives `Ok(SendOutcome::Rejected { code: WriteErrorCode::ContractViolation, })` | `Err(_)` | `crates/host/cli/src/host/tasks/execution.rs:462` | a value like `Err(_)` | impure ; partial: helper map_tx_config |
| `B451` | Rejected arm | value matches `Ok(SendOutcome::Rejected { code })`; enters this arm and continues | `Ok(SendOutcome::Rejected { code })` | `crates/host/cli/src/host/tasks/execution.rs:471` | a value like `Ok(SendOutcome::Rejected { code })` | impure ; partial: helper into_result |
| `B452` | DuplicateAccepted arm | value matches `Ok(outcome @ SendOutcome::Accepted { .. }) \| Ok(outcome @ SendOutcome::DuplicateAccepted …`; enters this arm and continues | `Ok(outcome @ SendOutcome::Accepted { .. })         \| Ok(outcome @ SendOutcome::DuplicateAccepted { .. })` | `crates/host/cli/src/host/tasks/execution.rs:475` | a value like `Ok(outcome @ SendOutcome::Accepted { .. }) \| Ok(outcome @ S…` | impure ; partial: helper into_result |
| `B453` | Err arm | value matches `Err(error)`; arm updates: state.contradictory_send_response = true | `Err(error)` | `crates/host/cli/src/host/tasks/execution.rs:480` | a value like `Err(error)` | impure ; partial: helper into_result |
| `B454` | error TxSubmitError guard | when `error == TxSubmitError::SignatureMismatch` holds; state updates: state.contradictory_send_response = true | `error == TxSubmitError::SignatureMismatch` | `crates/host/cli/src/host/tasks/execution.rs:481` | input with `error == TxSubmitError::SignatureMismatch` true | impure ; partial: external read error |
| `B463` | task CheckPositionSignatureStatusTask g… | when `task != CheckPositionSignatureStatusTask::descriptor()` holds; caller receives `Err(contract())` | `task != CheckPositionSignatureStatusTask::descriptor()` | `crates/host/cli/src/host/tasks/execution.rs:553` | input with `task != CheckPositionSignatureStatusTask::descriptor()` true | impure ; partial: helper descriptor |
| `B464` | status final_status guard | when `let Some(status) = state.final_status` holds; caller receives `Ok(status)` | `let Some(status) = state.final_status` | `crates/host/cli/src/host/tasks/execution.rs:556` | input with `let Some(status) = state.final_status` true | pure |
| `B465` | broadcast_started guard | when `!state.broadcast_started` holds; caller receives `Err(contract())` | `!state.broadcast_started` | `crates/host/cli/src/host/tasks/execution.rs:559` | input with `!state.broadcast_started` true | pure |
| `B466` | missing value | when `let Some(frozen) = state.frozen.clone() else` does not match; caller receives `Err(contract())` | `let Some(frozen) = state.frozen.clone() else` | `crates/host/cli/src/host/tasks/execution.rs:562` | input missing `let Some(frozen) = state.frozen.clone() else` | pure |
| `B467` | frozen signature guard | when `frozen.signature() != *signature` holds; caller receives `Err(contract())` | `frozen.signature() != *signature` | `crates/host/cli/src/host/tasks/execution.rs:565` | input with `frozen.signature() != *signature` true | impure ; partial: external read frozen |
| `B468` | propagate error | when `map_tx_config(write_rpc_url)?` fails; the error from `map_tx_config(write_rpc_url)` is propagated | `map_tx_config(write_rpc_url)?` | `crates/host/cli/src/host/tasks/execution.rs:568` | dependency returns Err for `map_tx_config(write_rpc_url)?` | impure ; partial: helper map_tx_config |
| `B469` | attempts status_attempts guard | when `attempts >= state.status_attempts` holds; takes this branch and continues with the branch result | `attempts >= state.status_attempts` | `crates/host/cli/src/host/tasks/execution.rs:572` | input with `attempts >= state.status_attempts` true | pure |
| `B470` | Ok arm | value matches `Ok(statuses)`; arm yields `statuses` | `Ok(statuses)` | `crates/host/cli/src/host/tasks/execution.rs:580` | a value like `Ok(statuses)` | impure ; partial: helper get_signature_statuses |
| `B471` | Err arm | value matches `Err(_)`; arm yields `break PositionStatus::Unknown, }; let Some(status) = statuses.statuses.into_iter().next() else { br…` | `Err(_)` | `crates/host/cli/src/host/tasks/execution.rs:581` | a value like `Err(_)` | impure ; partial: helper get_signature_statuses |
| `B472` | missing value | when `let Some(status) = statuses.statuses.into_iter().next() else` does not match; takes this branch and continues with the branch result | `let Some(status) = statuses.statuses.into_iter().next() else` | `crates/host/cli/src/host/tasks/execution.rs:583` | input missing `let Some(status) = statuses.statuses.into_iter().next() else` | impure ; partial: helper into_iter |
| `B473` | Finalized arm | value matches `SignatureStatus::Confirmed { slot, .. } \| SignatureStatus::Finalized { slot, .. }`; arm updates: confirmed_slot = Some(slot) | `SignatureStatus::Confirmed { slot, .. } \| SignatureStatus::Finalized { slot, .. }` | `crates/host/cli/src/host/tasks/execution.rs:587` | a value like `SignatureStatus::Confirmed { slot, .. } \| SignatureStatus::…` | impure ; partial: external read status |
| `B474` | Failed arm | value matches `SignatureStatus::Failed { .. }`; arm yields `break PositionStatus::Failed` | `SignatureStatus::Failed { .. }` | `crates/host/cli/src/host/tasks/execution.rs:591` | a value like `SignatureStatus::Failed { .. }` | impure ; partial: external read status |
| `B475` | Processed arm | value matches `SignatureStatus::Processed { .. }`; enters this arm and continues | `SignatureStatus::Processed { .. }` | `crates/host/cli/src/host/tasks/execution.rs:592` | a value like `SignatureStatus::Processed { .. }` | impure ; partial: external read status |
| `B476` | NotFound arm | value matches `SignatureStatus::NotFound`; arm updates: state.resends += 1 | `SignatureStatus::NotFound` | `crates/host/cli/src/host/tasks/execution.rs:596` | a value like `SignatureStatus::NotFound` | impure ; partial: external read status |
| `B477` | contradictory_send_response resends gua… | when `state.contradictory_send_response \|\| state.resends >= state.resend_limit` holds; takes this branch and continues with the branch result | `state.contradictory_send_response \|\| state.resends >= state.resend_limit` | `crates/host/cli/src/host/tasks/execution.rs:597` | input with `state.contradictory_send_response \|\| state.resends >= state…` true | pure |
| `B478` | Unknown arm | value matches `SignatureStatus::Unknown { .. }`; arm yields `break PositionStatus::Unknown, } }; state.final_status = Some(outcome);` | `SignatureStatus::Unknown { .. }` | `crates/host/cli/src/host/tasks/execution.rs:608` | a value like `SignatureStatus::Unknown { .. }` | impure ; partial: external read status |
| `B503` | emit_report report guard | when `self.emit_report(&report, request.mode, &mut run)` holds; takes this branch and continues with the branch result | `self.emit_report(&report, request.mode, &mut run)` | `crates/host/cli/src/host/write.rs:285` | input with `self.emit_report(&report, request.mode, &mut run)` true | impure ; partial: helper emit_report |
| `B504` | fallback branch | when no earlier guard holds; takes this branch and continues with the branch result | `!(self.emit_report(&report, request.mode, &mut run))` | `crates/host/cli/src/host/write.rs:287` | input that matches none of the earlier predicates | impure ; partial: helper emit_report |
| `B511` | trimmed is_empty guard | when `trimmed.is_empty()` holds; takes this branch and continues with the branch result | `trimmed.is_empty()` | `crates/host/cli/src/main.rs:30` | input with `trimmed.is_empty()` true | pure |
| `B512` | fallback branch | when no earlier guard holds; takes this branch and continues with the branch result | `!(trimmed.is_empty())` | `crates/host/cli/src/main.rs:32` | input that matches none of the earlier predicates | pure |
| `B513` | url rpc_url guard | when `let Some(url) = rpc_url` holds; state updates: config = config.with_rpc_url(url) | `let Some(url) = rpc_url` | `crates/host/cli/src/main.rs:51` | input with `let Some(url) = rpc_url` true | pure |
| `B514` | url portfolio_url guard | when `let Some(url) = portfolio_url` holds; state updates: config = config.with_portfolio_url(url) | `let Some(url) = portfolio_url` | `crates/host/cli/src/main.rs:54` | input with `let Some(url) = portfolio_url` true | pure |
| `B515` | url metrics_url guard | when `let Some(url) = metrics_url` holds; state updates: config = config.with_metrics_url(url) | `let Some(url) = metrics_url` | `crates/host/cli/src/main.rs:57` | input with `let Some(url) = metrics_url` true | pure |
| `B516` | missing value | when `let Some(socket_text) = choose_override(flag, env_lookup("KAMINO_SIGNER_SOCKET")) else` does not match; caller receives `Ok(config)` | `let Some(socket_text) = choose_override(flag, env_lookup("KAMINO_SIGNER_SOCKET")) else` | `crates/host/cli/src/main.rs:68` | input missing `let Some(socket_text) = choose_override(flag, env_lookup("K…` | impure ; partial: helper choose_override |
| `B517` | propagate error | when `kamino_agent_data::write::SignerSocketPath::parse(&socket_text) .map_err(\|_\| "invalid signer socket…` fails; the error from `kamino_agent_data::write::SignerSocketPath::parse(&socket_t…` is propagated | `kamino_agent_data::write::SignerSocketPath::parse(&socket_text)         .map_err(\|_\| "invalid signer socket path")?` | `crates/host/cli/src/main.rs:71` | dependency returns Err for `kamino_agent_data::write::SignerSocketPath::parse(&socket_text) .map_…` | impure ; partial: external read socket_text |
| `B518` | propagate error | when `WalletAddress::parse(value).map_err(\|_\| "invalid account address")?` fails; the error from `WalletAddress::parse(value).map_err(\|_\| "invalid account ad…` is propagated | `WalletAddress::parse(value).map_err(\|_\| "invalid account address")?` | `crates/host/cli/src/main.rs:81` | dependency returns Err for `WalletAddress::parse(value).map_err(\|_\| "invalid account address")?` | impure ; partial: helper closure_expression |
| `B519` | position_cli is_position_invocation gua… | when `position_cli::is_position_invocation(&position_args)` holds; caller receives `Ok(position_cli::run_from_env())` | `position_cli::is_position_invocation(&position_args)` | `crates/host/cli/src/main.rs:87` | input with `position_cli::is_position_invocation(&position_args)` true | impure ; partial: helper is_position_invocation |
| `B520` | arg args | when `let Some(arg) = args.next()` holds; caller receives `Err("missing network name")` | `let Some(arg) = args.next()` | `crates/host/cli/src/main.rs:109` | input with `let Some(arg) = args.next()` true | impure ; partial: helper next |
| `B521` | "--json" arm | value matches `"--json"`; arm yields `json = true, "--version" \| "-V" \| "version" => show_version = true, "--network" => { let Some(value…` | `"--json"` | `crates/host/cli/src/main.rs:111` | a value like `"--json"` | impure ; partial: external read arg |
| `B522` | "--version" arm | value matches `"--version" \| "-V" \| "version"`; arm yields `show_version = true, "--network" => { let Some(value) = args.next() else { return Err("missing netw…` | `"--version" \| "-V" \| "version"` | `crates/host/cli/src/main.rs:112` | a value like `"--version" \| "-V" \| "version"` | impure ; partial: external read arg |
| `B523` | "--network" arm | value matches `"--network"`; arm updates: network = Network::from_str(&value).map_err(\|_\| "unsupported network name")? | `"--network"` | `crates/host/cli/src/main.rs:113` | a value like `"--network"` | impure ; partial: external read arg |
| `B524` | missing value | when `let Some(value) = args.next() else` does not match; caller receives `Err("missing network name")` | `let Some(value) = args.next() else` | `crates/host/cli/src/main.rs:114` | input missing `let Some(value) = args.next() else` | impure ; partial: helper next |
| `B525` | propagate error | when `Network::from_str(&value).map_err(\|_\| "unsupported network name")?` fails; the error from `Network::from_str(&value).map_err(\|_\| "unsupported network …` is propagated | `Network::from_str(&value).map_err(\|_\| "unsupported network name")?` | `crates/host/cli/src/main.rs:117` | dependency returns Err for `Network::from_str(&value).map_err(\|_\| "unsupported network name")?` | impure ; partial: external read value |
| `B526` | "--config" arm | value matches `"--config"`; arm updates: config_id = value | `"--config"` | `crates/host/cli/src/main.rs:119` | a value like `"--config"` | impure ; partial: external read arg |
| `B527` | missing value | when `let Some(value) = args.next() else` does not match; caller receives `Err("missing configuration id")` | `let Some(value) = args.next() else` | `crates/host/cli/src/main.rs:120` | input missing `let Some(value) = args.next() else` | impure ; partial: helper next |
| `B528` | value is_empty guard | when `value.is_empty()` holds; caller receives `Err("configuration id must not be empty")` | `value.is_empty()` | `crates/host/cli/src/main.rs:123` | input with `value.is_empty()` true | impure ; partial: external read value |
| `B529` | "--rpc-url" arm | value matches `"--rpc-url"`; arm updates: rpc_url = Some(value) | `"--rpc-url"` | `crates/host/cli/src/main.rs:128` | a value like `"--rpc-url"` | impure ; partial: external read arg |
| `B530` | missing value | when `let Some(value) = args.next() else` does not match; caller receives `Err("missing mainnet RPC endpoint")` | `let Some(value) = args.next() else` | `crates/host/cli/src/main.rs:129` | input missing `let Some(value) = args.next() else` | impure ; partial: helper next |
| `B531` | "--portfolio-url" arm | value matches `"--portfolio-url"`; arm updates: portfolio_url = Some(value) | `"--portfolio-url"` | `crates/host/cli/src/main.rs:134` | a value like `"--portfolio-url"` | impure ; partial: external read arg |
| `B532` | missing value | when `let Some(value) = args.next() else` does not match; caller receives `Err("missing mainnet portfolio API endpoint")` | `let Some(value) = args.next() else` | `crates/host/cli/src/main.rs:135` | input missing `let Some(value) = args.next() else` | impure ; partial: helper next |
| `B533` | "--metrics-url" arm | value matches `"--metrics-url"`; arm updates: metrics_url = Some(value) | `"--metrics-url"` | `crates/host/cli/src/main.rs:140` | a value like `"--metrics-url"` | impure ; partial: external read arg |
| `B534` | missing value | when `let Some(value) = args.next() else` does not match; caller receives `Err("missing mainnet metrics API endpoint")` | `let Some(value) = args.next() else` | `crates/host/cli/src/main.rs:141` | input missing `let Some(value) = args.next() else` | impure ; partial: helper next |
| `B535` | "--signer-socket" arm | value matches `"--signer-socket"`; arm updates: signer_socket = Some(value) | `"--signer-socket"` | `crates/host/cli/src/main.rs:146` | a value like `"--signer-socket"` | impure ; partial: external read arg |
| `B536` | missing value | when `let Some(value) = args.next() else` does not match; caller receives `Err("missing signer socket path")` | `let Some(value) = args.next() else` | `crates/host/cli/src/main.rs:147` | input missing `let Some(value) = args.next() else` | impure ; partial: helper next |
| `B537` | "--market" arm | value matches `"--market"`; arm updates: market = Some(value) | `"--market"` | `crates/host/cli/src/main.rs:153` | a value like `"--market"` | impure ; partial: external read arg |
| `B538` | missing value | when `let Some(value) = args.next() else` does not match; caller receives `Err("missing market account")` | `let Some(value) = args.next() else` | `crates/host/cli/src/main.rs:154` | input missing `let Some(value) = args.next() else` | impure ; partial: helper next |
| `B539` | "--obligation" arm | value matches `"--obligation"`; arm updates: obligation = Some(value) | `"--obligation"` | `crates/host/cli/src/main.rs:160` | a value like `"--obligation"` | impure ; partial: external read arg |
| `B540` | missing value | when `let Some(value) = args.next() else` does not match; caller receives `Err("missing obligation account")` | `let Some(value) = args.next() else` | `crates/host/cli/src/main.rs:161` | input missing `let Some(value) = args.next() else` | impure ; partial: helper next |
| `B541` | "--reserve" arm | value matches `"--reserve"`; arm updates: reserve = Some(value) | `"--reserve"` | `crates/host/cli/src/main.rs:167` | a value like `"--reserve"` | impure ; partial: external read arg |
| `B542` | missing value | when `let Some(value) = args.next() else` does not match; caller receives `Err("missing reserve account")` | `let Some(value) = args.next() else` | `crates/host/cli/src/main.rs:168` | input missing `let Some(value) = args.next() else` | impure ; partial: helper next |
| `B543` | "--liquidity-base-units" arm | value matches `"--liquidity-base-units"`; arm updates: liquidity_base_units = Some(value) | `"--liquidity-base-units"` | `crates/host/cli/src/main.rs:174` | a value like `"--liquidity-base-units"` | impure ; partial: external read arg |
| `B544` | missing value | when `let Some(value) = args.next() else` does not match; caller receives `Err("missing liquidity base units")` | `let Some(value) = args.next() else` | `crates/host/cli/src/main.rs:175` | input missing `let Some(value) = args.next() else` | impure ; partial: helper next |
| `B545` | "--collateral-base-units" arm | value matches `"--collateral-base-units"`; arm updates: collateral_base_units = Some(value) | `"--collateral-base-units"` | `crates/host/cli/src/main.rs:181` | a value like `"--collateral-base-units"` | impure ; partial: external read arg |
| `B546` | missing value | when `let Some(value) = args.next() else` does not match; caller receives `Err("missing collateral base units")` | `let Some(value) = args.next() else` | `crates/host/cli/src/main.rs:182` | input missing `let Some(value) = args.next() else` | impure ; partial: helper next |
| `B547` | "--all" arm | value matches `"--all"`; arm updates: all_collateral = true | `"--all"` | `crates/host/cli/src/main.rs:188` | a value like `"--all"` | impure ; partial: external read arg |
| `B548` | "--wallet" arm | value matches `"--wallet"`; arm updates: wallet = Some(value) | `"--wallet"` | `crates/host/cli/src/main.rs:192` | a value like `"--wallet"` | impure ; partial: external read arg |
| `B549` | missing value | when `let Some(value) = args.next() else` does not match; caller receives `Err("missing wallet address")` | `let Some(value) = args.next() else` | `crates/host/cli/src/main.rs:193` | input missing `let Some(value) = args.next() else` | impure ; partial: helper next |
| `B550` | "--confirm-digest" arm | value matches `"--confirm-digest"`; arm updates: confirm_digest = Some(value) | `"--confirm-digest"` | `crates/host/cli/src/main.rs:199` | a value like `"--confirm-digest"` | impure ; partial: external read arg |
| `B551` | missing value | when `let Some(value) = args.next() else` does not match; caller receives `Err("missing confirmation digest")` | `let Some(value) = args.next() else` | `crates/host/cli/src/main.rs:200` | input missing `let Some(value) = args.next() else` | impure ; partial: helper next |
| `B552` | "--help" arm | value matches `"--help" \| "-h" \| "help"`; caller receives `Ok(ExitCode::SUCCESS)` | `"--help" \| "-h" \| "help"` | `crates/host/cli/src/main.rs:206` | a value like `"--help" \| "-h" \| "help"` | impure ; partial: external read arg |
| `B553` | pattern arm | value matches `_ if arg.starts_with('-')`; caller receives `Err("unsupported option")` | `_ if arg.starts_with('-')` | `crates/host/cli/src/main.rs:210` | a value like `_ if arg.starts_with('-')` | impure ; partial: external read arg |
| `B554` | default arm | value matches `_`; arm updates: command = Some(arg) | `_` | `crates/host/cli/src/main.rs:213` | a value like `_` | impure ; partial: external read arg |
| `B555` | command is_some guard | when `command.is_some()` holds; caller receives `Err("unexpected extra argument")` | `command.is_some()` | `crates/host/cli/src/main.rs:214` | input with `command.is_some()` true | impure ; partial: external read command |
| `B556` | show_version guard | when `show_version` holds; caller receives `Ok(ExitCode::SUCCESS)` | `show_version` | `crates/host/cli/src/main.rs:223` | input with `show_version` true | pure |
| `B557` | missing value | when `let Some(command) = command else` does not match; caller receives `Ok(ExitCode::from(2))` | `let Some(command) = command else` | `crates/host/cli/src/main.rs:228` | input missing `let Some(command) = command else` | impure ; partial: external read command |
| `B558` | propagate error | when `LocalStore::at_default_location().map_err(\|_\| "local setting location is unavailable")?` fails; the error from `LocalStore::at_default_location().map_err(\|_\| "local settin…` is propagated | `LocalStore::at_default_location().map_err(\|_\| "local setting location is unavailable")?` | `crates/host/cli/src/main.rs:234` | dependency returns Err for `LocalStore::at_default_location().map_err(\|_\| "local setting location…` | impure ; partial: helper at_default_location |
| `B559` | json guard | when `json` holds; takes this branch and continues with the branch result | `json` | `crates/host/cli/src/main.rs:238` | input with `json` true | pure |
| `B560` | fallback branch | when no earlier guard holds; takes this branch and continues with the branch result | `!(json)` | `crates/host/cli/src/main.rs:240` | input that matches none of the earlier predicates | pure |
| `B561` | "deposit-collateral" arm | value matches `"deposit-collateral"`; arm yields `Some(WriteOperation::DepositCollateral), "withdraw-collateral" => Some(WriteOperation::WithdrawColl…` | `"deposit-collateral"` | `crates/host/cli/src/main.rs:247` | a value like `"deposit-collateral"` | impure ; partial: external read command |
| `B562` | "withdraw-collateral" arm | value matches `"withdraw-collateral"`; arm yields `Some(WriteOperation::WithdrawCollateral)` | `"withdraw-collateral"` | `crates/host/cli/src/main.rs:248` | a value like `"withdraw-collateral"` | impure ; partial: external read command |
| `B563` | default arm | value matches `_`; arm yields `None, }; if let Some(operation) = operation { let market = parse_account(market.as_deref().ok_or("m…` | `_` | `crates/host/cli/src/main.rs:249` | a value like `_` | impure ; partial: external read command |
| `B564` | operation guard | when `let Some(operation) = operation` holds; caller receives `Err("deposit-collateral accepts only --liquidity-base-units")` | `let Some(operation) = operation` | `crates/host/cli/src/main.rs:251` | input with `let Some(operation) = operation` true | pure |
| `B565` | propagate error | when `parse_account(market.as_deref().ok_or("missing --market")?)?` fails; the error from `parse_account(market.as_deref().ok_or("missing --market")?)` is propagated | `parse_account(market.as_deref().ok_or("missing --market")?)?` | `crates/host/cli/src/main.rs:252` | dependency returns Err for `parse_account(market.as_deref().ok_or("missing --market")?)?` | impure ; partial: helper as_deref |
| `B566` | propagate error | when `market.as_deref().ok_or("missing --market")?` fails; the error from `market.as_deref().ok_or("missing --market")` is propagated | `market.as_deref().ok_or("missing --market")?` | `crates/host/cli/src/main.rs:252` | dependency returns Err for `market.as_deref().ok_or("missing --market")?` | impure ; partial: helper as_deref |
| `B567` | propagate error | when `parse_account(reserve.as_deref().ok_or("missing --reserve")?)?` fails; the error from `parse_account(reserve.as_deref().ok_or("missing --reserve")…` is propagated | `parse_account(reserve.as_deref().ok_or("missing --reserve")?)?` | `crates/host/cli/src/main.rs:253` | dependency returns Err for `parse_account(reserve.as_deref().ok_or("missing --reserve")?)?` | impure ; partial: helper as_deref |
| `B568` | propagate error | when `reserve.as_deref().ok_or("missing --reserve")?` fails; the error from `reserve.as_deref().ok_or("missing --reserve")` is propagated | `reserve.as_deref().ok_or("missing --reserve")?` | `crates/host/cli/src/main.rs:253` | dependency returns Err for `reserve.as_deref().ok_or("missing --reserve")?` | impure ; partial: helper as_deref |
| `B569` | propagate error | when `obligation.as_deref().map(parse_account).transpose()?` fails; the error from `obligation.as_deref().map(parse_account).transpose()` is propagated | `obligation.as_deref().map(parse_account).transpose()?` | `crates/host/cli/src/main.rs:254` | dependency returns Err for `obligation.as_deref().map(parse_account).transpose()?` | impure ; partial: external read parse_account |
| `B570` | propagate error | when `wallet .as_deref() .map(\|value\| WalletAddress::parse(value).map_err(\|_\| "invalid wallet address")) …` fails; the error from `wallet .as_deref() .map(\|value\| WalletAddress::parse(value)…` is propagated | `wallet             .as_deref()             .map(\|value\| WalletAddress::parse(value).map_err(\|_\| "invalid wallet address"))             .transpose()?` | `crates/host/cli/src/main.rs:255` | dependency returns Err for `wallet .as_deref() .map(\|value\| WalletAddress::parse(value).map_err(\|…` | impure ; partial: helper as_deref |
| `B571` | propagate error | when `confirm_digest .as_deref() .map(ConfirmationDigest::parse_hex) .transpose() .map_err(\|_\| "invalid c…` fails; the error from `confirm_digest .as_deref() .map(ConfirmationDigest::parse_h…` is propagated | `confirm_digest             .as_deref()             .map(ConfirmationDigest::parse_hex)             .transpose()             .map_err(\|_\| "invalid confirmation digest")?` | `crates/host/cli/src/main.rs:259` | dependency returns Err for `confirm_digest .as_deref() .map(ConfirmationDigest::parse_hex) .trans…` | impure ; partial: helper as_deref |
| `B572` | DepositCollateral arm | value matches `WriteOperation::DepositCollateral`; caller receives `Err("deposit-collateral accepts only --liquidity-base-units")` | `WriteOperation::DepositCollateral` | `crates/host/cli/src/main.rs:265` | a value like `WriteOperation::DepositCollateral` | pure |
| `B573` | collateral_base_units is_some guard | when `collateral_base_units.is_some() \|\| all_collateral` holds; caller receives `Err("deposit-collateral accepts only --liquidity-base-units")` | `collateral_base_units.is_some() \|\| all_collateral` | `crates/host/cli/src/main.rs:266` | input with `collateral_base_units.is_some() \|\| all_collateral` true | pure |
| `B574` | Some arm | value matches `Some(text)`; arm yields `text .parse::<u64>() .map_err(\|_\| "invalid liquidity base units")?` | `Some(text)` | `crates/host/cli/src/main.rs:270` | a value like `Some(text)` | pure |
| `B575` | propagate error | when `text .parse::<u64>() .map_err(\|_\| "invalid liquidity base units")?` fails; the error from `text .parse::<u64>() .map_err(\|_\| "invalid liquidity base u…` is propagated | `text                         .parse::<u64>()                         .map_err(\|_\| "invalid liquidity base units")?` | `crates/host/cli/src/main.rs:270` | dependency returns Err for `text .parse::<u64>() .map_err(\|_\| "invalid liquidity base units")?` | impure ; partial: external read text |
| `B576` | None arm | value matches `None`; arm yields `0, }; AmountSpec::LiquidityBaseUnits(value) }` | `None` | `crates/host/cli/src/main.rs:273` | a value like `None` | pure |
| `B577` | WithdrawCollateral arm | value matches `WriteOperation::WithdrawCollateral`; caller receives `Err( "withdraw-collateral accepts only --collateral-base-units or --all", )` | `WriteOperation::WithdrawCollateral` | `crates/host/cli/src/main.rs:277` | a value like `WriteOperation::WithdrawCollateral` | pure |
| `B578` | liquidity_base_units is_some guard | when `liquidity_base_units.is_some()` holds; caller receives `Err( "withdraw-collateral accepts only --collateral-base-units or --all", )` | `liquidity_base_units.is_some()` | `crates/host/cli/src/main.rs:278` | input with `liquidity_base_units.is_some()` true | pure |
| `B579` | pattern arm | value matches `(Some(_), true)`; caller receives `Err("use either --collateral-base-units or --all")` | `(Some(_), true)` | `crates/host/cli/src/main.rs:284` | a value like `(Some(_), true)` | pure |
| `B580` | pattern arm | value matches `(Some(text), false)`; enters this arm and continues | `(Some(text), false)` | `crates/host/cli/src/main.rs:287` | a value like `(Some(text), false)` | pure |
| `B581` | propagate error | when `text .parse::<u64>() .map_err(\|_\| "invalid collateral base units")?` fails; the error from `text .parse::<u64>() .map_err(\|_\| "invalid collateral base …` is propagated | `text                             .parse::<u64>()                             .map_err(\|_\| "invalid collateral base units")?` | `crates/host/cli/src/main.rs:288` | dependency returns Err for `text .parse::<u64>() .map_err(\|_\| "invalid collateral base units")?` | impure ; partial: external read text |
| `B582` | pattern arm | value matches `(None, true)`; arm yields `AmountSpec::AllCollateral, (None, false) => AmountSpec::CollateralBaseUnits(0), } }` | `(None, true)` | `crates/host/cli/src/main.rs:293` | a value like `(None, true)` | pure |
| `B583` | pattern arm | value matches `(None, false)`; arm yields `AmountSpec::CollateralBaseUnits(0), } } };` | `(None, false)` | `crates/host/cli/src/main.rs:294` | a value like `(None, false)` | pure |
| `B584` | propagate error | when `apply_signer_socket(config, signer_socket, \|key\| std::env::var(key).ok())?` fails; the error from `apply_signer_socket(config, signer_socket, \|key\| std::env::…` is propagated | `apply_signer_socket(config, signer_socket, \|key\| std::env::var(key).ok())?` | `crates/host/cli/src/main.rs:298` | dependency returns Err for `apply_signer_socket(config, signer_socket, \|key\| std::env::var(key).o…` | impure ; partial: helper apply_signer_socket |
| `B585` | Reported arm | value matches `HostStatus::Reported`; enters this arm and continues | `HostStatus::Reported` | `crates/host/cli/src/main.rs:319` | a value like `HostStatus::Reported` | impure ; partial: external read outcome.status |
| `B588` | default arm | value matches `_`; arm yields `1, }; return Ok(ExitCode::from(code)); }` | `_` | `crates/host/cli/src/main.rs:328` | a value like `_` | impure ; partial: external read outcome.status |
| `B589` | write_flags_used guard | when `write_flags_used` holds; caller receives `Err("unsupported option")` | `write_flags_used` | `crates/host/cli/src/main.rs:333` | input with `write_flags_used` true | pure |
| `B590` | "bind" arm | value matches `"bind"`; arm yields `HostCommand::Bind, "view" \| "show" => HostCommand::View, "unbind" \| "clear" => HostCommand::Unbind,…` | `"bind"` | `crates/host/cli/src/main.rs:337` | a value like `"bind"` | pure |
| `B591` | "view" arm | value matches `"view" \| "show"`; arm yields `HostCommand::View, "unbind" \| "clear" => HostCommand::Unbind, "query" \| "positions" => HostCommand:…` | `"view" \| "show"` | `crates/host/cli/src/main.rs:338` | a value like `"view" \| "show"` | pure |
| `B592` | "unbind" arm | value matches `"unbind" \| "clear"`; arm yields `HostCommand::Unbind, "query" \| "positions" => HostCommand::Query` | `"unbind" \| "clear"` | `crates/host/cli/src/main.rs:339` | a value like `"unbind" \| "clear"` | pure |
| `B593` | "query" arm | value matches `"query" \| "positions"`; arm yields `HostCommand::Query` | `"query" \| "positions"` | `crates/host/cli/src/main.rs:340` | a value like `"query" \| "positions"` | pure |
| `B594` | default arm | value matches `_`; arm yields `return Err("unsupported command"), }; let mut tasks = RealTaskRunner::live(store, &config);` | `_` | `crates/host/cli/src/main.rs:341` | a value like `_` | pure |
| `B595` | Reported arm | value matches `kamino_agent_host::HostStatus::Reported`; arm yields `match outcome.report` | `kamino_agent_host::HostStatus::Reported` | `crates/host/cli/src/main.rs:359` | a value like `kamino_agent_host::HostStatus::Reported` | pure |
| `B596` | Error arm | value matches `Some(report) if report.status == Completeness::Error`; arm yields `1` | `Some(report) if report.status == Completeness::Error` | `crates/host/cli/src/main.rs:360` | a value like `Some(report) if report.status == Completeness::Error` | pure |
| `B597` | default arm | value matches `_`; arm yields `0, }` | `_` | `crates/host/cli/src/main.rs:361` | a value like `_` | pure |
| `B598` | default arm | value matches `_`; arm yields `1, }; Ok(ExitCode::from(code)) }` | `_` | `crates/host/cli/src/main.rs:363` | a value like `_` | pure |
| `B599` | argv first guard | when `argv.first().is_some_and(\|arg\| arg == "help") \|\| argv.iter().any(\|arg\| arg == "--help" \|\| arg == "-…` holds; caller receives `ParsedCli::Help` | `argv.first().is_some_and(\|arg\| arg == "help")         \|\| argv.iter().any(\|arg\| arg == "--help" \|\| arg == "-h")` | `crates/host/cli/src/position_cli.rs:150` | input with `argv.first().is_some_and(\|arg\| arg == "help") \|\| argv.iter(…` true | impure ; partial: helper closure_expression |
| `B600` | index argv | when `index < argv.len()` holds; caller receives `ParsedCli::Syntax("duplicate option")` | `index < argv.len()` | `crates/host/cli/src/position_cli.rs:159` | input with `index < argv.len()` true | pure |
| `B601` | arg signer guard | when `arg == "--signer-socket"` holds; caller receives `ParsedCli::Syntax("duplicate option")` | `arg == "--signer-socket"` | `crates/host/cli/src/position_cli.rs:161` | input with `arg == "--signer-socket"` true | pure |
| `B602` | flag_socket is_some guard | when `flag_socket.is_some()` holds; caller receives `ParsedCli::Syntax("duplicate option")` | `flag_socket.is_some()` | `crates/host/cli/src/position_cli.rs:162` | input with `flag_socket.is_some()` true | pure |
| `B603` | missing value | when `let Some(value) = argv.get(index + 1) else` does not match; caller receives `ParsedCli::Syntax("missing signer socket path")` | `let Some(value) = argv.get(index + 1) else` | `crates/host/cli/src/position_cli.rs:165` | input missing `let Some(value) = argv.get(index + 1) else` | pure |
| `B604` | Ok arm | value matches `Ok(socket)`; arm yields `flag_socket = Some(socket)` | `Ok(socket)` | `crates/host/cli/src/position_cli.rs:169` | a value like `Ok(socket)` | impure ; partial: external read value |
| `B605` | Err arm | value matches `Err(_)`; arm yields `return ParsedCli::Syntax("invalid signer socket path"), } index += 2; continue;` | `Err(_)` | `crates/host/cli/src/position_cli.rs:170` | a value like `Err(_)` | impure ; partial: external read value |
| `B606` | option_takes_value arg guard | when `option_takes_value(arg) && index < argv.len()` holds; state updates: index += 1 | `option_takes_value(arg) && index < argv.len()` | `crates/host/cli/src/position_cli.rs:177` | input with `option_takes_value(arg) && index < argv.len()` true | impure ; partial: helper option_takes_value |
| `B607` | Help arm | value matches `PositionParseOutcome::Help`; arm yields `return ParsedCli::Help` | `PositionParseOutcome::Help` | `crates/host/cli/src/position_cli.rs:184` | a value like `PositionParseOutcome::Help` | impure ; partial: helper parse_position_argv |
| `B608` | Syntax arm | value matches `PositionParseOutcome::Syntax(error)`; arm yields `return ParsedCli::Syntax(error.message())` | `PositionParseOutcome::Syntax(error)` | `crates/host/cli/src/position_cli.rs:185` | a value like `PositionParseOutcome::Syntax(error)` | impure ; partial: helper parse_position_argv |
| `B609` | Parsed arm | value matches `PositionParseOutcome::Parsed(parsed)`; arm yields `parsed, }; let endpoint = match PositionReadEndpoint::parse(parsed.rpc_url())` | `PositionParseOutcome::Parsed(parsed)` | `crates/host/cli/src/position_cli.rs:186` | a value like `PositionParseOutcome::Parsed(parsed)` | impure ; partial: helper parse_position_argv |
| `B610` | Ok arm | value matches `Ok(endpoint)`; arm yields `endpoint` | `Ok(endpoint)` | `crates/host/cli/src/position_cli.rs:189` | a value like `Ok(endpoint)` | impure ; partial: helper parse |
| `B611` | Err arm | value matches `Err(_)`; arm yields `return ParsedCli::Syntax("invalid mainnet RPC endpoint"), }; let signer_socket = if parsed.request(…` | `Err(_)` | `crates/host/cli/src/position_cli.rs:190` | a value like `Err(_)` | impure ; partial: helper parse |
| `B612` | parsed request guard | when `parsed.request().mode().is_execute()` holds; caller receives `ParsedCli::Syntax("invalid signer socket path")` | `parsed.request().mode().is_execute()` | `crates/host/cli/src/position_cli.rs:192` | input with `parsed.request().mode().is_execute()` true | impure ; partial: helper is_execute |
| `B613` | Some arm | value matches `Some(socket)`; arm yields `Some(socket)` | `Some(socket)` | `crates/host/cli/src/position_cli.rs:194` | a value like `Some(socket)` | pure |
| `B614` | None arm | value matches `None`; arm yields `match env_signer_socket .map(str::trim) .filter(\|value\| !value.is_empty())` | `None` | `crates/host/cli/src/position_cli.rs:195` | a value like `None` | pure |
| `B615` | Some arm | value matches `Some(text)`; arm yields `match SignerSocketPath::parse(text)` | `Some(text)` | `crates/host/cli/src/position_cli.rs:199` | a value like `Some(text)` | impure ; partial: helper closure_expression |
| `B616` | Ok arm | value matches `Ok(socket)`; arm yields `Some(socket)` | `Ok(socket)` | `crates/host/cli/src/position_cli.rs:200` | a value like `Ok(socket)` | impure ; partial: external read text |
| `B617` | Err arm | value matches `Err(_)`; arm yields `return ParsedCli::Syntax("invalid signer socket path"), }` | `Err(_)` | `crates/host/cli/src/position_cli.rs:201` | a value like `Err(_)` | impure ; partial: external read text |
| `B618` | None arm | value matches `None`; arm yields `None, }, } } else` | `None` | `crates/host/cli/src/position_cli.rs:203` | a value like `None` | impure ; partial: helper closure_expression |
| `B619` | fallback branch | when no earlier guard holds; takes this branch and continues with the branch result | `!(parsed.request().mode().is_execute())` | `crates/host/cli/src/position_cli.rs:206` | input that matches none of the earlier predicates | impure ; partial: helper is_execute |

## Selection paths

```mermaid
flowchart TD
  E0(["cli::run"])
  P1{"host_command_flow::State::BindRoute &#124; host_command_flow::State::ViewRoute &#124; host_command_flow::State::UnbindRoute<br/>crates/host/cli/src/host/mod.rs:876"}
  B37["B37 UnbindRoute arm"]
  E0 --> P1
  P1 -- "yes" --> B37
  P2{"host_command_flow::State::BindRoute<br/>crates/host/cli/src/host/mod.rs:880"}
  B38["B38 BindRoute arm"]
  E0 --> P2
  P2 -- "yes" --> B38
  P3{"host_command_flow::State::ViewRoute<br/>crates/host/cli/src/host/mod.rs:881"}
  B39["B39 ViewRoute arm"]
  E0 --> P3
  P3 -- "yes" --> B39
  P4{"host_command_flow::State::UnbindRoute<br/>crates/host/cli/src/host/mod.rs:882"}
  B40["B40 UnbindRoute arm"]
  E0 --> P4
  P4 -- "yes" --> B40
  P5{"_<br/>crates/host/cli/src/host/mod.rs:883"}
  B41["B41 default arm"]
  E0 --> P5
  P5 -- "yes" --> B41
  P6{"host_command_flow::State::QueryRoute<br/>crates/host/cli/src/host/mod.rs:891"}
  B42["B42 QueryRoute arm"]
  E0 --> P6
  P6 -- "yes" --> B42
  P7{"QueryFlowOutcome::Cancelled<br/>crates/host/cli/src/host/mod.rs:894"}
  B43["B43 Cancelled arm"]
  E0 --> P7
  P7 -- "yes" --> B43
  P8{"QueryFlowOutcome::Report(report)<br/>crates/host/cli/src/host/mod.rs:898"}
  B44["B44 Report arm"]
  E0 --> P8
  P8 -- "yes" --> B44
  P9{"host_command_flow::State::Received<br/>crates/host/cli/src/host/mod.rs:904"}
  B45["B45 Received arm"]
  E0 --> P9
  P9 -- "yes" --> B45
  P10{"host_output_flow::State::Reported<br/>crates/host/cli/src/host/mod.rs:911"}
  B46["B46 Reported arm"]
  E0 --> P10
  P10 -- "yes" --> B46
  P11{"host_output_flow::State::OutputFailed<br/>crates/host/cli/src/host/mod.rs:912"}
  B47["B47 OutputFailed arm"]
  E0 --> P11
  P11 -- "yes" --> B47
  P12{"_<br/>crates/host/cli/src/host/mod.rs:913"}
  B48["B48 default arm"]
  E0 --> P12
  P12 -- "yes" --> B48
  P13{"position_cli::is_position_invocation(&amp;position_args)<br/>crates/host/cli/src/main.rs:87"}
  B519["B519 position_cli is_position_invocation gua…"]
  E0 --> P13
  P13 -- "yes" --> B519
  P14{"let Some(arg) = args.next()<br/>crates/host/cli/src/main.rs:109"}
  B520["B520 arg args"]
  E0 --> P14
  P14 -- "yes" --> B520
  P15{"&quot;--json&quot;<br/>crates/host/cli/src/main.rs:111"}
  B521["B521 &quot;--json&quot; arm"]
  E0 --> P15
  P15 -- "yes" --> B521
  P16{"&quot;--version&quot; &#124; &quot;-V&quot; &#124; &quot;version&quot;<br/>crates/host/cli/src/main.rs:112"}
  B522["B522 &quot;--version&quot; arm"]
  E0 --> P16
  P16 -- "yes" --> B522
  P17{"&quot;--network&quot;<br/>crates/host/cli/src/main.rs:113"}
  B523["B523 &quot;--network&quot; arm"]
  E0 --> P17
  P17 -- "yes" --> B523
  P18{"let Some(value) = args.next() else<br/>crates/host/cli/src/main.rs:114"}
  B524["B524 missing value"]
  E0 --> P18
  P18 -- "yes" --> B524
  P19{"Network::from_str(&amp;value).map_err(&#124;_&#124; &quot;unsupported network name&quot;)?<br/>crates/host/cli/src/main.rs:117"}
  B525["B525 propagate error"]
  E0 --> P19
  P19 -- "yes" --> B525
  P20{"&quot;--config&quot;<br/>crates/host/cli/src/main.rs:119"}
  B526["B526 &quot;--config&quot; arm"]
  E0 --> P20
  P20 -- "yes" --> B526
  P21{"let Some(value) = args.next() else<br/>crates/host/cli/src/main.rs:120"}
  B527["B527 missing value"]
  E0 --> P21
  P21 -- "yes" --> B527
  P22{"value.is_empty()<br/>crates/host/cli/src/main.rs:123"}
  B528["B528 value is_empty guard"]
  E0 --> P22
  P22 -- "yes" --> B528
  P23{"&quot;--rpc-url&quot;<br/>crates/host/cli/src/main.rs:128"}
  B529["B529 &quot;--rpc-url&quot; arm"]
  E0 --> P23
  P23 -- "yes" --> B529
  P24{"let Some(value) = args.next() else<br/>crates/host/cli/src/main.rs:129"}
  B530["B530 missing value"]
  E0 --> P24
  P24 -- "yes" --> B530
  P25{"&quot;--portfolio-url&quot;<br/>crates/host/cli/src/main.rs:134"}
  B531["B531 &quot;--portfolio-url&quot; arm"]
  E0 --> P25
  P25 -- "yes" --> B531
  P26{"let Some(value) = args.next() else<br/>crates/host/cli/src/main.rs:135"}
  B532["B532 missing value"]
  E0 --> P26
  P26 -- "yes" --> B532
  P27{"&quot;--metrics-url&quot;<br/>crates/host/cli/src/main.rs:140"}
  B533["B533 &quot;--metrics-url&quot; arm"]
  E0 --> P27
  P27 -- "yes" --> B533
  P28{"let Some(value) = args.next() else<br/>crates/host/cli/src/main.rs:141"}
  B534["B534 missing value"]
  E0 --> P28
  P28 -- "yes" --> B534
  P29{"&quot;--signer-socket&quot;<br/>crates/host/cli/src/main.rs:146"}
  B535["B535 &quot;--signer-socket&quot; arm"]
  E0 --> P29
  P29 -- "yes" --> B535
  P30{"let Some(value) = args.next() else<br/>crates/host/cli/src/main.rs:147"}
  B536["B536 missing value"]
  E0 --> P30
  P30 -- "yes" --> B536
  P31{"&quot;--market&quot;<br/>crates/host/cli/src/main.rs:153"}
  B537["B537 &quot;--market&quot; arm"]
  E0 --> P31
  P31 -- "yes" --> B537
  P32{"let Some(value) = args.next() else<br/>crates/host/cli/src/main.rs:154"}
  B538["B538 missing value"]
  E0 --> P32
  P32 -- "yes" --> B538
  P33{"&quot;--obligation&quot;<br/>crates/host/cli/src/main.rs:160"}
  B539["B539 &quot;--obligation&quot; arm"]
  E0 --> P33
  P33 -- "yes" --> B539
  P34{"let Some(value) = args.next() else<br/>crates/host/cli/src/main.rs:161"}
  B540["B540 missing value"]
  E0 --> P34
  P34 -- "yes" --> B540
  P35{"&quot;--reserve&quot;<br/>crates/host/cli/src/main.rs:167"}
  B541["B541 &quot;--reserve&quot; arm"]
  E0 --> P35
  P35 -- "yes" --> B541
  P36{"let Some(value) = args.next() else<br/>crates/host/cli/src/main.rs:168"}
  B542["B542 missing value"]
  E0 --> P36
  P36 -- "yes" --> B542
  P37{"&quot;--liquidity-base-units&quot;<br/>crates/host/cli/src/main.rs:174"}
  B543["B543 &quot;--liquidity-base-units&quot; arm"]
  E0 --> P37
  P37 -- "yes" --> B543
  P38{"let Some(value) = args.next() else<br/>crates/host/cli/src/main.rs:175"}
  B544["B544 missing value"]
  E0 --> P38
  P38 -- "yes" --> B544
  P39{"&quot;--collateral-base-units&quot;<br/>crates/host/cli/src/main.rs:181"}
  B545["B545 &quot;--collateral-base-units&quot; arm"]
  E0 --> P39
  P39 -- "yes" --> B545
  P40{"let Some(value) = args.next() else<br/>crates/host/cli/src/main.rs:182"}
  B546["B546 missing value"]
  E0 --> P40
  P40 -- "yes" --> B546
  P41{"&quot;--all&quot;<br/>crates/host/cli/src/main.rs:188"}
  B547["B547 &quot;--all&quot; arm"]
  E0 --> P41
  P41 -- "yes" --> B547
  P42{"&quot;--wallet&quot;<br/>crates/host/cli/src/main.rs:192"}
  B548["B548 &quot;--wallet&quot; arm"]
  E0 --> P42
  P42 -- "yes" --> B548
  P43{"let Some(value) = args.next() else<br/>crates/host/cli/src/main.rs:193"}
  B549["B549 missing value"]
  E0 --> P43
  P43 -- "yes" --> B549
  P44{"&quot;--confirm-digest&quot;<br/>crates/host/cli/src/main.rs:199"}
  B550["B550 &quot;--confirm-digest&quot; arm"]
  E0 --> P44
  P44 -- "yes" --> B550
  P45{"let Some(value) = args.next() else<br/>crates/host/cli/src/main.rs:200"}
  B551["B551 missing value"]
  E0 --> P45
  P45 -- "yes" --> B551
  P46{"&quot;--help&quot; &#124; &quot;-h&quot; &#124; &quot;help&quot;<br/>crates/host/cli/src/main.rs:206"}
  B552["B552 &quot;--help&quot; arm"]
  E0 --> P46
  P46 -- "yes" --> B552
  P47{"_ if arg.starts_with('-')<br/>crates/host/cli/src/main.rs:210"}
  B553["B553 pattern arm"]
  E0 --> P47
  P47 -- "yes" --> B553
  P48{"_<br/>crates/host/cli/src/main.rs:213"}
  B554["B554 default arm"]
  E0 --> P48
  P48 -- "yes" --> B554
  P49{"command.is_some()<br/>crates/host/cli/src/main.rs:214"}
  B555["B555 command is_some guard"]
  E0 --> P49
  P49 -- "yes" --> B555
  P50{"show_version<br/>crates/host/cli/src/main.rs:223"}
  B556["B556 show_version guard"]
  E0 --> P50
  P50 -- "yes" --> B556
  P51{"let Some(command) = command else<br/>crates/host/cli/src/main.rs:228"}
  B557["B557 missing value"]
  E0 --> P51
  P51 -- "yes" --> B557
  P52{"LocalStore::at_default_location().map_err(&#124;_&#124; &quot;local setting location is unavailable&quot;)?<br/>crates/host/cli/src/main.rs:234"}
  B558["B558 propagate error"]
  E0 --> P52
  P52 -- "yes" --> B558
  P53{"json<br/>crates/host/cli/src/main.rs:238"}
  B559["B559 json guard"]
  E0 --> P53
  P53 -- "yes" --> B559
  P54{"!(json)<br/>crates/host/cli/src/main.rs:240"}
  B560["B560 fallback branch"]
  E0 --> P54
  P54 -- "yes" --> B560
  P55{"&quot;deposit-collateral&quot;<br/>crates/host/cli/src/main.rs:247"}
  B561["B561 &quot;deposit-collateral&quot; arm"]
  E0 --> P55
  P55 -- "yes" --> B561
  P56{"&quot;withdraw-collateral&quot;<br/>crates/host/cli/src/main.rs:248"}
  B562["B562 &quot;withdraw-collateral&quot; arm"]
  E0 --> P56
  P56 -- "yes" --> B562
  P57{"_<br/>crates/host/cli/src/main.rs:249"}
  B563["B563 default arm"]
  E0 --> P57
  P57 -- "yes" --> B563
  P58{"let Some(operation) = operation<br/>crates/host/cli/src/main.rs:251"}
  B564["B564 operation guard"]
  E0 --> P58
  P58 -- "yes" --> B564
  P59{"parse_account(market.as_deref().ok_or(&quot;missing --market&quot;)?)?<br/>crates/host/cli/src/main.rs:252"}
  B565["B565 propagate error"]
  E0 --> P59
  P59 -- "yes" --> B565
  P60{"market.as_deref().ok_or(&quot;missing --market&quot;)?<br/>crates/host/cli/src/main.rs:252"}
  B566["B566 propagate error"]
  E0 --> P60
  P60 -- "yes" --> B566
  P61{"parse_account(reserve.as_deref().ok_or(&quot;missing --reserve&quot;)?)?<br/>crates/host/cli/src/main.rs:253"}
  B567["B567 propagate error"]
  E0 --> P61
  P61 -- "yes" --> B567
  P62{"reserve.as_deref().ok_or(&quot;missing --reserve&quot;)?<br/>crates/host/cli/src/main.rs:253"}
  B568["B568 propagate error"]
  E0 --> P62
  P62 -- "yes" --> B568
  P63{"obligation.as_deref().map(parse_account).transpose()?<br/>crates/host/cli/src/main.rs:254"}
  B569["B569 propagate error"]
  E0 --> P63
  P63 -- "yes" --> B569
  P64{"wallet .as_deref() .map(&#124;value&#124; WalletAddress::parse(value).map_err(&#124;_&#124; &quot;invalid wallet address&quot;)) .transpose()?<br/>crates/host/cli/src/main.rs:255"}
  B570["B570 propagate error"]
  E0 --> P64
  P64 -- "yes" --> B570
  P65{"confirm_digest .as_deref() .map(ConfirmationDigest::parse_hex) .transpose() .map_err(&#124;_&#124; &quot;invalid confirmation digest&quot;)?<br/>crates/host/cli/src/main.rs:259"}
  B571["B571 propagate error"]
  E0 --> P65
  P65 -- "yes" --> B571
  P66{"WriteOperation::DepositCollateral<br/>crates/host/cli/src/main.rs:265"}
  B572["B572 DepositCollateral arm"]
  E0 --> P66
  P66 -- "yes" --> B572
  P67{"collateral_base_units.is_some() &#124;&#124; all_collateral<br/>crates/host/cli/src/main.rs:266"}
  B573["B573 collateral_base_units is_some guard"]
  E0 --> P67
  P67 -- "yes" --> B573
  P68{"Some(text)<br/>crates/host/cli/src/main.rs:270"}
  B574["B574 Some arm"]
  E0 --> P68
  P68 -- "yes" --> B574
  P69{"text .parse::&lt;u64&gt;() .map_err(&#124;_&#124; &quot;invalid liquidity base units&quot;)?<br/>crates/host/cli/src/main.rs:270"}
  B575["B575 propagate error"]
  E0 --> P69
  P69 -- "yes" --> B575
  P70{"None<br/>crates/host/cli/src/main.rs:273"}
  B576["B576 None arm"]
  E0 --> P70
  P70 -- "yes" --> B576
  P71{"WriteOperation::WithdrawCollateral<br/>crates/host/cli/src/main.rs:277"}
  B577["B577 WithdrawCollateral arm"]
  E0 --> P71
  P71 -- "yes" --> B577
  P72{"liquidity_base_units.is_some()<br/>crates/host/cli/src/main.rs:278"}
  B578["B578 liquidity_base_units is_some guard"]
  E0 --> P72
  P72 -- "yes" --> B578
  P73{"(Some(_), true)<br/>crates/host/cli/src/main.rs:284"}
  B579["B579 pattern arm"]
  E0 --> P73
  P73 -- "yes" --> B579
  P74{"(Some(text), false)<br/>crates/host/cli/src/main.rs:287"}
  B580["B580 pattern arm"]
  E0 --> P74
  P74 -- "yes" --> B580
  P75{"text .parse::&lt;u64&gt;() .map_err(&#124;_&#124; &quot;invalid collateral base units&quot;)?<br/>crates/host/cli/src/main.rs:288"}
  B581["B581 propagate error"]
  E0 --> P75
  P75 -- "yes" --> B581
  P76{"(None, true)<br/>crates/host/cli/src/main.rs:293"}
  B582["B582 pattern arm"]
  E0 --> P76
  P76 -- "yes" --> B582
  P77{"(None, false)<br/>crates/host/cli/src/main.rs:294"}
  B583["B583 pattern arm"]
  E0 --> P77
  P77 -- "yes" --> B583
  P78{"apply_signer_socket(config, signer_socket, &#124;key&#124; std::env::var(key).ok())?<br/>crates/host/cli/src/main.rs:298"}
  B584["B584 propagate error"]
  E0 --> P78
  P78 -- "yes" --> B584
  P79{"HostStatus::Reported<br/>crates/host/cli/src/main.rs:319"}
  B585["B585 Reported arm"]
  E0 --> P79
  P79 -- "yes" --> B585
  P80{"_<br/>crates/host/cli/src/main.rs:328"}
  B588["B588 default arm"]
  E0 --> P80
  P80 -- "yes" --> B588
  P81{"write_flags_used<br/>crates/host/cli/src/main.rs:333"}
  B589["B589 write_flags_used guard"]
  E0 --> P81
  P81 -- "yes" --> B589
  P82{"&quot;bind&quot;<br/>crates/host/cli/src/main.rs:337"}
  B590["B590 &quot;bind&quot; arm"]
  E0 --> P82
  P82 -- "yes" --> B590
  P83{"&quot;view&quot; &#124; &quot;show&quot;<br/>crates/host/cli/src/main.rs:338"}
  B591["B591 &quot;view&quot; arm"]
  E0 --> P83
  P83 -- "yes" --> B591
  P84{"&quot;unbind&quot; &#124; &quot;clear&quot;<br/>crates/host/cli/src/main.rs:339"}
  B592["B592 &quot;unbind&quot; arm"]
  E0 --> P84
  P84 -- "yes" --> B592
  P85{"&quot;query&quot; &#124; &quot;positions&quot;<br/>crates/host/cli/src/main.rs:340"}
  B593["B593 &quot;query&quot; arm"]
  E0 --> P85
  P85 -- "yes" --> B593
  P86{"_<br/>crates/host/cli/src/main.rs:341"}
  B594["B594 default arm"]
  E0 --> P86
  P86 -- "yes" --> B594
  P87{"kamino_agent_host::HostStatus::Reported<br/>crates/host/cli/src/main.rs:359"}
  B595["B595 Reported arm"]
  E0 --> P87
  P87 -- "yes" --> B595
  P88{"Some(report) if report.status == Completeness::Error<br/>crates/host/cli/src/main.rs:360"}
  B596["B596 Error arm"]
  E0 --> P88
  P88 -- "yes" --> B596
  P89{"_<br/>crates/host/cli/src/main.rs:361"}
  B597["B597 default arm"]
  E0 --> P89
  P89 -- "yes" --> B597
  P90{"_<br/>crates/host/cli/src/main.rs:363"}
  B598["B598 default arm"]
  E0 --> P90
  P90 -- "yes" --> B598
```

```mermaid
flowchart TD
  E0(["cli::dispatch_requirement"])
  P1{"PositionTaskRequirement::PlanPosition<br/>crates/host/cli/src/host/position.rs:509"}
  B129["B129 PlanPosition arm"]
  E0 --> P1
  P1 -- "yes" --> B129
  P2{"PositionTaskRequirement::LoadOriginalPreview &#123; digest &#125;<br/>crates/host/cli/src/host/position.rs:510"}
  B130["B130 LoadOriginalPreview arm"]
  E0 --> P2
  P2 -- "yes" --> B130
  P3{"Ok(record)<br/>crates/host/cli/src/host/position.rs:519"}
  B131["B131 Ok arm"]
  E0 --> P3
  P3 -- "yes" --> B131
  P4{"Err(error)<br/>crates/host/cli/src/host/position.rs:523"}
  B132["B132 Err arm"]
  E0 --> P4
  P4 -- "yes" --> B132
  P5{"PositionTaskRequirement::CompilePositionPlan<br/>crates/host/cli/src/host/position.rs:527"}
  B133["B133 CompilePositionPlan arm"]
  E0 --> P5
  P5 -- "yes" --> B133
  P6{"PositionTaskRequirement::SimulatePositionTransaction<br/>crates/host/cli/src/host/position.rs:528"}
  B134["B134 SimulatePositionTransaction arm"]
  E0 --> P6
  P6 -- "yes" --> B134
  P7{"PositionTaskRequirement::StorePreview &#123; record &#125;<br/>crates/host/cli/src/host/position.rs:531"}
  B135["B135 StorePreview arm"]
  E0 --> P7
  P7 -- "yes" --> B135
  P8{"ProcessResult::Completed(record)<br/>crates/host/cli/src/host/position.rs:537"}
  B136["B136 Completed arm"]
  E0 --> P8
  P8 -- "yes" --> B136
  P9{"ProcessResult::Refused(_) &#124; ProcessResult::Unavailable(_) &#124; ProcessResult::Failed(_)<br/>crates/host/cli/src/host/position.rs:541"}
  B137["B137 Failed arm"]
  E0 --> P9
  P9 -- "yes" --> B137
  P10{"PositionTaskRequirement::CheckSignerIdentity<br/>crates/host/cli/src/host/position.rs:546"}
  B138["B138 CheckSignerIdentity arm"]
  E0 --> P10
  P10 -- "yes" --> B138
  P11{"Ok(key)<br/>crates/host/cli/src/host/position.rs:551"}
  B139["B139 Ok arm"]
  E0 --> P11
  P11 -- "yes" --> B139
  P12{"Err(error)<br/>crates/host/cli/src/host/position.rs:552"}
  B140["B140 Err arm"]
  E0 --> P12
  P12 -- "yes" --> B140
  P13{"PositionTaskRequirement::ClaimPreview &#123; digest, expected_revision, &#125;<br/>crates/host/cli/src/host/position.rs:556"}
  B141["B141 ClaimPreview arm"]
  E0 --> P13
  P13 -- "yes" --> B141
  P14{"Ok(record)<br/>crates/host/cli/src/host/position.rs:571"}
  B142["B142 Ok arm"]
  E0 --> P14
  P14 -- "yes" --> B142
  P15{"Err(error)<br/>crates/host/cli/src/host/position.rs:575"}
  B143["B143 Err arm"]
  E0 --> P15
  P15 -- "yes" --> B143
  P16{"PositionTaskRequirement::PrepareSignRequest<br/>crates/host/cli/src/host/position.rs:578"}
  B144["B144 PrepareSignRequest arm"]
  E0 --> P16
  P16 -- "yes" --> B144
  P17{"PositionTaskRequirement::PersistFrozenSignature &#123; signature &#125;<br/>crates/host/cli/src/host/position.rs:581"}
  B145["B145 PersistFrozenSignature arm"]
  E0 --> P17
  P17 -- "yes" --> B145
  P18{"PositionTaskRequirement::BroadcastFrozenTransaction<br/>crates/host/cli/src/host/position.rs:584"}
  B146["B146 BroadcastFrozenTransaction arm"]
  E0 --> P18
  P18 -- "yes" --> B146
  P19{"state .signed_transaction .clone() .ok_or_else(&#124;&#124; contract_error())?<br/>crates/host/cli/src/host/position.rs:585"}
  B147["B147 propagate error"]
  E0 --> P19
  P19 -- "yes" --> B147
  P20{"Ok(SendOutcome::Accepted &#123; signature &#125;) &#124; Ok(SendOutcome::DuplicateAccepted &#123; signature &#125;)<br/>crates/host/cli/src/host/position.rs:592"}
  B148["B148 DuplicateAccepted arm"]
  E0 --> P20
  P20 -- "yes" --> B148
  P21{"Ok(SendOutcome::Rejected &#123; code &#125;)<br/>crates/host/cli/src/host/position.rs:596"}
  B149["B149 Rejected arm"]
  E0 --> P21
  P21 -- "yes" --> B149
  P22{"Err(_)<br/>crates/host/cli/src/host/position.rs:599"}
  B150["B150 Err arm"]
  E0 --> P22
  P22 -- "yes" --> B150
  P23{"PositionTaskRequirement::ResendFrozenTransaction<br/>crates/host/cli/src/host/position.rs:602"}
  B151["B151 ResendFrozenTransaction arm"]
  E0 --> P23
  P23 -- "yes" --> B151
  P24{"state .signed_transaction .clone() .ok_or_else(&#124;&#124; contract_error())?<br/>crates/host/cli/src/host/position.rs:603"}
  B152["B152 propagate error"]
  E0 --> P24
  P24 -- "yes" --> B152
  P25{"Ok(_)<br/>crates/host/cli/src/host/position.rs:610"}
  B153["B153 Ok arm"]
  E0 --> P25
  P25 -- "yes" --> B153
  P26{"Err(error)<br/>crates/host/cli/src/host/position.rs:611"}
  B154["B154 Err arm"]
  E0 --> P26
  P26 -- "yes" --> B154
  P27{"PositionTaskRequirement::CheckSignatureStatus &#123; signature &#125;<br/>crates/host/cli/src/host/position.rs:614"}
  B155["B155 CheckSignatureStatus arm"]
  E0 --> P27
  P27 -- "yes" --> B155
  P28{"Ok(PositionStatus::Confirmed)<br/>crates/host/cli/src/host/position.rs:618"}
  B156["B156 Confirmed) arm"]
  E0 --> P28
  P28 -- "yes" --> B156
  P29{"Ok(PositionStatus::Failed)<br/>crates/host/cli/src/host/position.rs:621"}
  B157["B157 Failed) arm"]
  E0 --> P29
  P29 -- "yes" --> B157
  P30{"Ok(PositionStatus::Unknown)<br/>crates/host/cli/src/host/position.rs:627"}
  B158["B158 Unknown) arm"]
  E0 --> P30
  P30 -- "yes" --> B158
  P31{"Ok(_)<br/>crates/host/cli/src/host/position.rs:633"}
  B159["B159 Ok arm"]
  E0 --> P31
  P31 -- "yes" --> B159
  P32{"Err(error)<br/>crates/host/cli/src/host/position.rs:634"}
  B160["B160 Err arm"]
  E0 --> P32
  P32 -- "yes" --> B160
```

```mermaid
flowchart TD
  E0(["cli::simulate_position"])
  P1{"state.plan.clone().ok_or_else(&#124;&#124; contract_error())?<br/>crates/host/cli/src/host/position.rs:774"}
  B182["B182 propagate error"]
  E0 --> P1
  P1 -- "yes" --> B182
  P2{"state.message.clone().ok_or_else(&#124;&#124; contract_error())?<br/>crates/host/cli/src/host/position.rs:775"}
  B183["B183 propagate error"]
  E0 --> P2
  P2 -- "yes" --> B183
  P3{"state.digest.ok_or_else(&#124;&#124; contract_error())?<br/>crates/host/cli/src/host/position.rs:776"}
  B184["B184 propagate error"]
  E0 --> P3
  P3 -- "yes" --> B184
  P4{"state.snapshot.clone().ok_or_else(&#124;&#124; contract_error())?<br/>crates/host/cli/src/host/position.rs:777"}
  B185["B185 propagate error"]
  E0 --> P4
  P4 -- "yes" --> B185
  P5{"state .blockhash_context_slot .ok_or_else(&#124;&#124; contract_error())?<br/>crates/host/cli/src/host/position.rs:778"}
  B186["B186 propagate error"]
  E0 --> P5
  P5 -- "yes" --> B186
  P6{"PositionTaskResult::Completed(request)<br/>crates/host/cli/src/host/position.rs:790"}
  B187["B187 Completed arm"]
  E0 --> P6
  P6 -- "yes" --> B187
  P7{"PositionTaskResult::Failed(failure)<br/>crates/host/cli/src/host/position.rs:791"}
  B188["B188 Failed arm"]
  E0 --> P7
  P7 -- "yes" --> B188
  P8{"Ok(config)<br/>crates/host/cli/src/host/position.rs:794"}
  B189["B189 Ok arm"]
  E0 --> P8
  P8 -- "yes" --> B189
  P9{"Err(error)<br/>crates/host/cli/src/host/position.rs:795"}
  B190["B190 Err arm"]
  E0 --> P9
  P9 -- "yes" --> B190
  P10{"PositionTaskResult::Completed(fee)<br/>crates/host/cli/src/host/position.rs:806"}
  B191["B191 Completed arm"]
  E0 --> P10
  P10 -- "yes" --> B191
  P11{"PositionTaskResult::Failed(failure)<br/>crates/host/cli/src/host/position.rs:807"}
  B192["B192 Failed arm"]
  E0 --> P11
  P11 -- "yes" --> B192
  P12{"Ok(lamports)<br/>crates/host/cli/src/host/position.rs:818"}
  B193["B193 Ok arm"]
  E0 --> P12
  P12 -- "yes" --> B193
  P13{"Err(error)<br/>crates/host/cli/src/host/position.rs:819"}
  B194["B194 Err arm"]
  E0 --> P13
  P13 -- "yes" --> B194
  P14{"Some(value)<br/>crates/host/cli/src/host/position.rs:824"}
  B195["B195 Some arm"]
  E0 --> P14
  P14 -- "yes" --> B195
  P15{"None<br/>crates/host/cli/src/host/position.rs:825"}
  B196["B196 None arm"]
  E0 --> P15
  P15 -- "yes" --> B196
  P16{"let Err(error) = PositionPolicySession::validate_measured_limits(&amp;plan, fee_lamports, measured_rent)<br/>crates/host/cli/src/host/position.rs:834"}
  B197["B197 error PositionPolicySession guard"]
  E0 --> P16
  P16 -- "yes" --> B197
  P17{"measured_rent != plan.total_rent_lamports()<br/>crates/host/cli/src/host/position.rs:839"}
  B198["B198 measured_rent plan guard"]
  E0 --> P17
  P17 -- "yes" --> B198
  P18{"PositionTaskResult::Completed(receipt)<br/>crates/host/cli/src/host/position.rs:857"}
  B199["B199 Completed arm"]
  E0 --> P18
  P18 -- "yes" --> B199
  P19{"PositionTaskResult::Failed(failure)<br/>crates/host/cli/src/host/position.rs:865"}
  B200["B200 Failed arm"]
  E0 --> P19
  P19 -- "yes" --> B200
  P20{"PositionTaskResult::Completed(receipt)<br/>crates/host/cli/src/host/position.rs:869"}
  B201["B201 Completed arm"]
  E0 --> P20
  P20 -- "yes" --> B201
  P21{"request.mode().is_execute()<br/>crates/host/cli/src/host/position.rs:870"}
  B202["B202 request mode guard"]
  E0 --> P21
  P21 -- "yes" --> B202
  P22{"!(request.mode().is_execute())<br/>crates/host/cli/src/host/position.rs:872"}
  B203["B203 fallback branch"]
  E0 --> P22
  P22 -- "yes" --> B203
  P23{"PositionTaskResult::Failed(failure)<br/>crates/host/cli/src/host/position.rs:877"}
  B204["B204 Failed arm"]
  E0 --> P23
  P23 -- "yes" --> B204
  P24{"request.mode().is_execute()<br/>crates/host/cli/src/host/position.rs:878"}
  B205["B205 request mode guard"]
  E0 --> P24
  P24 -- "yes" --> B205
  P25{"!(request.mode().is_execute())<br/>crates/host/cli/src/host/position.rs:880"}
  B206["B206 fallback branch"]
  E0 --> P25
  P25 -- "yes" --> B206
```

```mermaid
flowchart TD
  E0(["cli::broadcast"])
  P1{"task != SubmitTransactionTask::descriptor()<br/>crates/host/cli/src/host/tasks/execution.rs:436"}
  B446["B446 task SubmitTransactionTask guard"]
  E0 --> P1
  P1 -- "yes" --> B446
  P2{"state.broadcast_started &#124;&#124; state.frozen.as_ref() != Some(signed) &#124;&#124; state.final_status.is_some()<br/>crates/host/cli/src/host/tasks/execution.rs:441"}
  B447["B447 broadcast_started frozen guard"]
  E0 --> P2
  P2 -- "yes" --> B447
  P3{"!frozen_record_ok<br/>crates/host/cli/src/host/tasks/execution.rs:455"}
  B448["B448 frozen_record_ok guard"]
  E0 --> P3
  P3 -- "yes" --> B448
  P4{"Ok(config)<br/>crates/host/cli/src/host/tasks/execution.rs:461"}
  B449["B449 Ok arm"]
  E0 --> P4
  P4 -- "yes" --> B449
  P5{"Err(_)<br/>crates/host/cli/src/host/tasks/execution.rs:462"}
  B450["B450 Err arm"]
  E0 --> P5
  P5 -- "yes" --> B450
  P6{"Ok(SendOutcome::Rejected &#123; code &#125;)<br/>crates/host/cli/src/host/tasks/execution.rs:471"}
  B451["B451 Rejected arm"]
  E0 --> P6
  P6 -- "yes" --> B451
  P7{"Ok(outcome @ SendOutcome::Accepted &#123; .. &#125;) &#124; Ok(outcome @ SendOutcome::DuplicateAccepted &#123; .. &#125;)<br/>crates/host/cli/src/host/tasks/execution.rs:475"}
  B452["B452 DuplicateAccepted arm"]
  E0 --> P7
  P7 -- "yes" --> B452
  P8{"Err(error)<br/>crates/host/cli/src/host/tasks/execution.rs:480"}
  B453["B453 Err arm"]
  E0 --> P8
  P8 -- "yes" --> B453
  P9{"error == TxSubmitError::SignatureMismatch<br/>crates/host/cli/src/host/tasks/execution.rs:481"}
  B454["B454 error TxSubmitError guard"]
  E0 --> P9
  P9 -- "yes" --> B454
```

```mermaid
flowchart TD
  E0(["cli::signature_status"])
  P1{"task != CheckPositionSignatureStatusTask::descriptor()<br/>crates/host/cli/src/host/tasks/execution.rs:553"}
  B463["B463 task CheckPositionSignatureStatusTask g…"]
  E0 --> P1
  P1 -- "yes" --> B463
  P2{"let Some(status) = state.final_status<br/>crates/host/cli/src/host/tasks/execution.rs:556"}
  B464["B464 status final_status guard"]
  E0 --> P2
  P2 -- "yes" --> B464
  P3{"!state.broadcast_started<br/>crates/host/cli/src/host/tasks/execution.rs:559"}
  B465["B465 broadcast_started guard"]
  E0 --> P3
  P3 -- "yes" --> B465
  P4{"let Some(frozen) = state.frozen.clone() else<br/>crates/host/cli/src/host/tasks/execution.rs:562"}
  B466["B466 missing value"]
  E0 --> P4
  P4 -- "yes" --> B466
  P5{"frozen.signature() != *signature<br/>crates/host/cli/src/host/tasks/execution.rs:565"}
  B467["B467 frozen signature guard"]
  E0 --> P5
  P5 -- "yes" --> B467
  P6{"map_tx_config(write_rpc_url)?<br/>crates/host/cli/src/host/tasks/execution.rs:568"}
  B468["B468 propagate error"]
  E0 --> P6
  P6 -- "yes" --> B468
  P7{"attempts &gt;= state.status_attempts<br/>crates/host/cli/src/host/tasks/execution.rs:572"}
  B469["B469 attempts status_attempts guard"]
  E0 --> P7
  P7 -- "yes" --> B469
  P8{"Ok(statuses)<br/>crates/host/cli/src/host/tasks/execution.rs:580"}
  B470["B470 Ok arm"]
  E0 --> P8
  P8 -- "yes" --> B470
  P9{"Err(_)<br/>crates/host/cli/src/host/tasks/execution.rs:581"}
  B471["B471 Err arm"]
  E0 --> P9
  P9 -- "yes" --> B471
  P10{"let Some(status) = statuses.statuses.into_iter().next() else<br/>crates/host/cli/src/host/tasks/execution.rs:583"}
  B472["B472 missing value"]
  E0 --> P10
  P10 -- "yes" --> B472
  P11{"SignatureStatus::Confirmed &#123; slot, .. &#125; &#124; SignatureStatus::Finalized &#123; slot, .. &#125;<br/>crates/host/cli/src/host/tasks/execution.rs:587"}
  B473["B473 Finalized arm"]
  E0 --> P11
  P11 -- "yes" --> B473
  P12{"SignatureStatus::Failed &#123; .. &#125;<br/>crates/host/cli/src/host/tasks/execution.rs:591"}
  B474["B474 Failed arm"]
  E0 --> P12
  P12 -- "yes" --> B474
  P13{"SignatureStatus::Processed &#123; .. &#125;<br/>crates/host/cli/src/host/tasks/execution.rs:592"}
  B475["B475 Processed arm"]
  E0 --> P13
  P13 -- "yes" --> B475
  P14{"SignatureStatus::NotFound<br/>crates/host/cli/src/host/tasks/execution.rs:596"}
  B476["B476 NotFound arm"]
  E0 --> P14
  P14 -- "yes" --> B476
  P15{"state.contradictory_send_response &#124;&#124; state.resends &gt;= state.resend_limit<br/>crates/host/cli/src/host/tasks/execution.rs:597"}
  B477["B477 contradictory_send_response resends gua…"]
  E0 --> P15
  P15 -- "yes" --> B477
  P16{"SignatureStatus::Unknown &#123; .. &#125;<br/>crates/host/cli/src/host/tasks/execution.rs:608"}
  B478["B478 Unknown arm"]
  E0 --> P16
  P16 -- "yes" --> B478
```

```mermaid
flowchart TD
  E0(["cli::run_write"])
  P1{"self.emit_report(&amp;report, request.mode, &amp;mut run)<br/>crates/host/cli/src/host/write.rs:285"}
  B503["B503 emit_report report guard"]
  E0 --> P1
  P1 -- "yes" --> B503
  P2{"!(self.emit_report(&amp;report, request.mode, &amp;mut run))<br/>crates/host/cli/src/host/write.rs:287"}
  B504["B504 fallback branch"]
  E0 --> P2
  P2 -- "yes" --> B504
```

```mermaid
flowchart TD
  E0(["cli::non_blank"])
  P1{"trimmed.is_empty()<br/>crates/host/cli/src/main.rs:30"}
  B511["B511 trimmed is_empty guard"]
  E0 --> P1
  P1 -- "yes" --> B511
  P2{"!(trimmed.is_empty())<br/>crates/host/cli/src/main.rs:32"}
  B512["B512 fallback branch"]
  E0 --> P2
  P2 -- "yes" --> B512
```

```mermaid
flowchart TD
  E0(["cli::build_config"])
  P1{"let Some(url) = rpc_url<br/>crates/host/cli/src/main.rs:51"}
  B513["B513 url rpc_url guard"]
  E0 --> P1
  P1 -- "yes" --> B513
  P2{"let Some(url) = portfolio_url<br/>crates/host/cli/src/main.rs:54"}
  B514["B514 url portfolio_url guard"]
  E0 --> P2
  P2 -- "yes" --> B514
  P3{"let Some(url) = metrics_url<br/>crates/host/cli/src/main.rs:57"}
  B515["B515 url metrics_url guard"]
  E0 --> P3
  P3 -- "yes" --> B515
```

```mermaid
flowchart TD
  E0(["cli::apply_signer_socket"])
  P1{"let Some(socket_text) = choose_override(flag, env_lookup(&quot;KAMINO_SIGNER_SOCKET&quot;)) else<br/>crates/host/cli/src/main.rs:68"}
  B516["B516 missing value"]
  E0 --> P1
  P1 -- "yes" --> B516
  P2{"kamino_agent_data::write::SignerSocketPath::parse(&amp;socket_text) .map_err(&#124;_&#124; &quot;invalid signer socket path&quot;)?<br/>crates/host/cli/src/main.rs:71"}
  B517["B517 propagate error"]
  E0 --> P2
  P2 -- "yes" --> B517
```

```mermaid
flowchart TD
  E0(["cli::parse_account"])
  P1{"WalletAddress::parse(value).map_err(&#124;_&#124; &quot;invalid account address&quot;)?<br/>crates/host/cli/src/main.rs:81"}
  B518["B518 propagate error"]
  E0 --> P1
  P1 -- "yes" --> B518
```

```mermaid
flowchart TD
  E0(["cli::parse_invocation"])
  P1{"argv.first().is_some_and(&#124;arg&#124; arg == &quot;help&quot;) &#124;&#124; argv.iter().any(&#124;arg&#124; arg == &quot;--help&quot; &#124;&#124; arg == &quot;-h&quot;)<br/>crates/host/cli/src/position_cli.rs:150"}
  B599["B599 argv first guard"]
  E0 --> P1
  P1 -- "yes" --> B599
  P2{"index &lt; argv.len()<br/>crates/host/cli/src/position_cli.rs:159"}
  B600["B600 index argv"]
  E0 --> P2
  P2 -- "yes" --> B600
  P3{"arg == &quot;--signer-socket&quot;<br/>crates/host/cli/src/position_cli.rs:161"}
  B601["B601 arg signer guard"]
  E0 --> P3
  P3 -- "yes" --> B601
  P4{"flag_socket.is_some()<br/>crates/host/cli/src/position_cli.rs:162"}
  B602["B602 flag_socket is_some guard"]
  E0 --> P4
  P4 -- "yes" --> B602
  P5{"let Some(value) = argv.get(index + 1) else<br/>crates/host/cli/src/position_cli.rs:165"}
  B603["B603 missing value"]
  E0 --> P5
  P5 -- "yes" --> B603
  P6{"Ok(socket)<br/>crates/host/cli/src/position_cli.rs:169"}
  B604["B604 Ok arm"]
  E0 --> P6
  P6 -- "yes" --> B604
  P7{"Err(_)<br/>crates/host/cli/src/position_cli.rs:170"}
  B605["B605 Err arm"]
  E0 --> P7
  P7 -- "yes" --> B605
  P8{"option_takes_value(arg) &amp;&amp; index &lt; argv.len()<br/>crates/host/cli/src/position_cli.rs:177"}
  B606["B606 option_takes_value arg guard"]
  E0 --> P8
  P8 -- "yes" --> B606
  P9{"PositionParseOutcome::Help<br/>crates/host/cli/src/position_cli.rs:184"}
  B607["B607 Help arm"]
  E0 --> P9
  P9 -- "yes" --> B607
  P10{"PositionParseOutcome::Syntax(error)<br/>crates/host/cli/src/position_cli.rs:185"}
  B608["B608 Syntax arm"]
  E0 --> P10
  P10 -- "yes" --> B608
  P11{"PositionParseOutcome::Parsed(parsed)<br/>crates/host/cli/src/position_cli.rs:186"}
  B609["B609 Parsed arm"]
  E0 --> P11
  P11 -- "yes" --> B609
  P12{"Ok(endpoint)<br/>crates/host/cli/src/position_cli.rs:189"}
  B610["B610 Ok arm"]
  E0 --> P12
  P12 -- "yes" --> B610
  P13{"Err(_)<br/>crates/host/cli/src/position_cli.rs:190"}
  B611["B611 Err arm"]
  E0 --> P13
  P13 -- "yes" --> B611
  P14{"parsed.request().mode().is_execute()<br/>crates/host/cli/src/position_cli.rs:192"}
  B612["B612 parsed request guard"]
  E0 --> P14
  P14 -- "yes" --> B612
  P15{"Some(socket)<br/>crates/host/cli/src/position_cli.rs:194"}
  B613["B613 Some arm"]
  E0 --> P15
  P15 -- "yes" --> B613
  P16{"None<br/>crates/host/cli/src/position_cli.rs:195"}
  B614["B614 None arm"]
  E0 --> P16
  P16 -- "yes" --> B614
  P17{"Some(text)<br/>crates/host/cli/src/position_cli.rs:199"}
  B615["B615 Some arm"]
  E0 --> P17
  P17 -- "yes" --> B615
  P18{"Ok(socket)<br/>crates/host/cli/src/position_cli.rs:200"}
  B616["B616 Ok arm"]
  E0 --> P18
  P18 -- "yes" --> B616
  P19{"Err(_)<br/>crates/host/cli/src/position_cli.rs:201"}
  B617["B617 Err arm"]
  E0 --> P19
  P19 -- "yes" --> B617
  P20{"None<br/>crates/host/cli/src/position_cli.rs:203"}
  B618["B618 None arm"]
  E0 --> P20
  P20 -- "yes" --> B618
  P21{"!(parsed.request().mode().is_execute())<br/>crates/host/cli/src/position_cli.rs:206"}
  B619["B619 fallback branch"]
  E0 --> P21
  P21 -- "yes" --> B619
```

<!-- retired: B01, B02, B03, B04, B05, B06, B07, B08, B09, B10, B11, B12, B13, B14, B15, B16, B17, B18, B19, B20, B21, B22, B23, B24, B25, B26, B27, B28, B29, B30, B31, B32, B33, B34, B35, B36, B49, B50, B51, B52, B53, B54, B55, B56, B57, B58, B59, B60, B61, B62, B63, B64, B65, B66, B67, B68, B69, B70, B71, B72, B73, B74, B75, B76, B77, B78, B79, B80, B81, B82, B83, B84, B85, B86, B87, B88, B89, B90, B91, B92, B93, B94, B95, B96, B97, B98, B99, B100, B101, B102, B103, B104, B105, B106, B107, B108, B109, B110, B111, B112, B113, B114, B115, B116, B117, B118, B119, B120, B121, B122, B123, B124, B125, B126, B127, B128, B161, B162, B163, B164, B165, B166, B167, B168, B169, B170, B171, B172, B173, B174, B175, B176, B177, B178, B179, B180, B181, B207, B208, B209, B210, B211, B212, B213, B214, B215, B216, B217, B218, B219, B220, B221, B222, B223, B224, B225, B226, B227, B228, B229, B230, B231, B232, B233, B234, B235, B236, B237, B238, B239, B240, B241, B242, B243, B244, B245, B246, B247, B248, B249, B250, B251, B252, B253, B254, B255, B256, B257, B258, B259, B260, B261, B262, B263, B264, B265, B266, B267, B268, B269, B270, B271, B272, B273, B274, B275, B276, B277, B278, B279, B280, B281, B282, B283, B284, B285, B286, B287, B288, B289, B290, B291, B292, B293, B294, B295, B296, B297, B298, B299, B300, B301, B302, B303, B304, B305, B306, B307, B308, B309, B310, B311, B312, B313, B314, B315, B316, B317, B318, B319, B320, B321, B322, B323, B324, B325, B326, B327, B328, B329, B330, B331, B332, B333, B334, B335, B336, B337, B338, B339, B340, B341, B342, B343, B344, B345, B346, B347, B348, B349, B350, B351, B352, B353, B354, B355, B356, B357, B358, B359, B360, B361, B362, B363, B364, B365, B366, B367, B368, B369, B370, B371, B372, B373, B374, B375, B376, B377, B378, B379, B380, B381, B382, B383, B384, B385, B386, B387, B388, B389, B390, B391, B392, B393, B394, B395, B396, B397, B398, B399, B400, B401, B402, B403, B404, B405, B406, B407, B408, B409, B410, B411, B412, B413, B414, B415, B416, B417, B418, B419, B420, B421, B422, B423, B424, B425, B426, B427, B428, B429, B430, B431, B432, B433, B434, B435, B436, B437, B438, B439, B440, B441, B442, B443, B444, B445, B455, B456, B457, B458, B459, B460, B461, B462, B479, B480, B481, B482, B483, B484, B485, B486, B487, B488, B489, B490, B491, B492, B493, B494, B495, B496, B497, B498, B499, B500, B501, B502, B505, B506, B507, B508, B509, B510, B586, B587, B620, B621, B622, B623, B624, B625, B626, B627, B628, B629, B630, B631, B632, B633, B634, B635, B636, B637, B638, B639, B640, B641, B642, B643, B644, B645, B646, B647, B648, B649, B650, B651, B652, B653, B654 -->

<!-- branch-map: {"version":1,"mode":"bf07b14175912f82d682bd92","ignored":["0012776b91ad1912e0f038db","00ac651aa3a557da50d3d768","00ffbdd52b6c25846e0f71a6","027581dd3e2a43192166c7c6","02a5e3cb71dae03a38bf0627","030c86c635acc46232932371","0371b2e35464cab386124e5d","03acc9343ab3d613db3b7120","04923fd3ae7dce38f09e6fd6","04a3f8bf6b29c14f67e9fc06","04b44a88284fa3f645123a32","04fc0b5d262fa94bf63edab9","05549898c47a206f3f954f10","058a80474b3bb68e055c08d7","05dbe7ea3bcf3a9026166a77","06340b5e51ee6087f0f88a5b","06642e56dc2adfc9163db2b1","0718b2f7caff5d11db12ef66","08bea40ccf462adfcaab45e2","09b3560ea042f3dc5fb0a79c","09f57166afd5cbb513d03e9a","0a0b9600ce916502b21a5a0c","0a12454d9b42b0aeff5b7a06","0a85880cca573419a19f3f86","0a8642d8b799271e40699e16","0b9d66ce34671834f940a1e4","0bd44192345d407fa040f81c","0c5936afa78be2b078749548","0ce430e918c60cb58e76ecdc","0d0b31a354a10f75d072f6a7","0e4b685008d1f9550cd8bbc2","0e72f31b1b1d32a3fd0d9876","0ed1c0bc0a0c41d2638be711","0ef30a31cf97aa35cea61748","0f8093d26689bbce8510dce6","0fc3faea38a43b35e5232b58","101e1873cf93dd2ab4eebc4a","1076802bc1f0c6d1e1236e34","10df01bbd709cabb72e45eb6","12ba2c99a2d96f521951637d","12c43dc2be4dc8a07c2f8fdb","1329d3b7c851d42af303197a","13b99cbce7a9228ca8ef07b6","13f68af4efe879d0ae2c9f05","1401ea1e6e4d168280a62c54","1469f6d9a8b456933931da2b","160d28c97c8152409e6c2bf1","1789eaf071d909cde3663b4d","17d95429dc2733d6dfe688dc","1810aa4ff4a0aa1dc9fa9890","19d04dc181617bab53014b28","1a57f288e0aa4dd51f47614d","1adb46385e4010e1c34a0fd6","1c4c351eb78be3b3c20c8c29","1c8425594cd4c818d9d7a6cb","1e1630015bb1c9380683f9d4","1ed32fc665031daa67a3b78a","1f258165304b08d7932513ad","1f7c00359dac05b6c642e254","20c00cb78fa2a103d41d31f0","210b9ff579a43eede7549238","2118615efae65ec22ba7e8c3","23daa5435c5e16f580d03fe8","23fa491c1b08554462484c9f","2453e3160eaf98fd77e90294","246aa3978cab1bb5b66c7ba2","246e5bc21da873033f0416f6","24e170f46b41324fba16e838","2553ebafee40ef7e3ba978da","268a6d6bd2e7512ecd4bb708","275d2c0bbaab88ae5136e573","277ce433faacc83626b000b9","27b4b4bf28db85ea81340c4e","2875c1cb7d92a123c55fe314","2971cbf77d45659620f3be38","29de6f7d15228742da47b10a","29f3e0bd706ca8a925d168be","2a2cc91e5fe16111051dab00","2bbf566ea95a462815080415","2d97f4a0654b357c188ce101","2df77d4aa644d8c1c0ebb8e9","2e37ab0eacc0a3d346b48818","2e52d4f37a46fb0f660aab14","2ee54076394d27abc7d55297","308b81c8a830ad7ee38f359f","30a0b3db8fa00d19d8d87ad3","313ac77fddc9d12773796252","31ab7f974fc3664a8a858015","327a369d14f9008de40bd76f","32beb0899f5c8bcc6974cf6d","32cf47dff46362cd968099ac","33497b7e51380b89feb09679","34cdff0e1f40909592166c06","35267c128dc59ca5c878a435","353ee8731895695173e56e05","35b4fb366cbb66282718defe","3658ed8ee1f421ac8173f18a","3686b6da0327a2c353273954","36a4ff1a02b9d73c41528dff","3719d6fa6ca6683d16d0ede2","372ac163a8fc4d4ddbe5ea46","37640d9b20da5c81616dad54","37e433ab591c5cf2cc95093a","38778848edcc1c7d684b021b","389d7a482667d2cd65a836d5","39feee62d921793ed8ab6e42","3a2130b47188cd44c2729d0a","3b6df0335be1bf91703cadba","3cdd692bd15d93be488bdc3a","3cde135ecf058ad930b038e5","3dc56a283f2120ad45a26415","3ec3a4be229c0574dc30c6a3","3fe6f82c27d083061a32a9be","407609178336d7498113f329","41eecbf3627862ea9314b4c7","421d4c55785988d0fd048274","42ac59b6dcc89816b01e0661","42b83290ccdf0d5b637323ee","42cfaf392a2e3d4e390c3a2a","435d06441daf1700c2ff4264","4439b4d2fa1f36cec7d98071","448e149aef0b3107c5e1d0bd","44abb8550b83cbd7ae7f0014","451586c297561fbb6561e3a2","451586c297561fbb6561e3a2","452d251a705217b6d82e0c11","45305984153f1ce8501064ee","4628526d00b978fd5afb3c1b","467f613833877376f2d089e0","46add1e8d61b0f69b9369048","46fcbd239739438954aeaf29","487f1d2537d06bd9674ba999","48a068160270e83176acd679","497274874607022b823ade82","49920f118704637374c6fcf0","4a4b8ff0a9665b7072ad8be1","4a941b2cfa0e07b37a98ba0d","4ac82cdd53c73e8845f35619","4af5c221a3c9ac29caf8ef0c","4bdd65121aab3c792d4ba3b1","4cf19b2b48cbd561a53cfa35","4d947d0243e9dc98b329c9c0","4e82997584d7351c711b72e9","4eb3984633e5a6c27cd1a6b4","5012a84f2d735662ec52ba7b","51374bf4e96546fc2716251c","524834b06e563f9922de7ddc","525d6771fb18f2f8ea27669d","52db43816709047627d2fbb0","53c2d23c8b50073908bd1909","53fcb5f4a5d0ea72db2323c5","546c9f702b57463ce1d3739e","548987a63a11c143bb2b443e","549a2091777cc73afb01932f","55174c830313dd1f92638760","557076817761ee3e30427ef2","5652e11d3057431c674eebee","56c206d2da16c2a3b88d7ebc","56e048cda69d35fa81eab371","57c2c680180b411bba15fb12","583a8390ede76af7d2b0cf20","58a69f9c590a04a4f72d230c","58f0094b0927e0b2387bcc64","590f68fddd9e4d61bf26d399","595bb96b4ffea7ef8784772c","597ed0edf36eedadb708b8f4","5abc80c96f06b4d00dbc7019","5aec2e983e4804e605c71bf4","5afac2fc362d87a2c06948db","5c0509286c4cd4576e8cdea1","5c548995d203a182fe4bd063","5c5cbb6509cad6d96ba75c1f","5d1f0a9e209cd416210ac160","5f6d1fa7cde8bd6f2de01f07","614e812928f53328c1daa33b","61bd9d9325f3c1ff2022469c","62648d6053c0666a367441c9","637d31725354b768b0c71bf9","63d38d64745eb1d2f24177dc","64caaadec3497d4f1c210f93","656d4c0b802691caa93cdd4e","65759755c85174e28b7df96f","658466b9fc06d4062bf595b2","66d09ba5245dcd13c21162a8","672e5f78830149efc57e0878","68b698281a0e8581f2d1617b","68e750308752a6a7494d3b45","6903ed70b998b1d4b971cd30","695f24e3ab990a2cb4cee3c0","699a2f291f018bc825a93004","6a1fa0ecdb31366549948f0a","6ac9e0a2adffff72cf82dfbe","6b19af413e0aef11d3ffd6e1","6b6bfe0734c479bc35c8678b","6bd63909756aab51fa2912f6","6bf732e31f987b396acade5f","6c44a11b6addfa3c7373f862","6c6b2d1dbcb7c46208419c6f","6c7bd5841f3e7be7798058f8","6d2082ca89ab959539f1f85d","6d7401013fecf7193d23e58e","6dc2af39863f9d7771e4cf65","6f31a86e6fe459c02b67e53c","6fb1805c9b37ee5ebc37774e","702abdfedde640a353004b7a","70b36370385632d60343b4e5","711f97ab6b9d3449c4b87340","7142dcf76c76abfaf5103b31","71a1ec489d55801f620bc014","71da754a0512d8882ca2f137","7260f9be0aba0fecaaff607b","72865c19516d72a0b276e6b4","73fd3dfe414cd6d70641c111","7491c034cc34a9de473cd208","75a106851027edfc7226ca77","75f140a96495bd3f79499176","765d063035e5553b0c29b93e","7817f1e5cadb93104e7283da","78a8fea5282703ee038ecc88","79363364b2c38c8ba1f1c043","7985cf141cd076960635efa5","7af4c5a59461e1e9bec4e90a","7b48f7d67ff4adc6d3cfa939","7cd198f15d5e6ebc21378242","7d64cb7ba30c0089bd0787dc","7d72c1d927d6ce8c1017f5b1","7dc2f0a774b0e4606d5884a7","7e053748f0c27dbcd11d2f66","7e0af0daf1d99a809b2b7865","7f205c619eb586359fc0c5f3","808795f19418ffe5954fa450","81bb0aa46df1b400f5303088","8218d477be7fbfbe78cfa27b","828250aa2d91ba363d8b584a","83aca6d5f5ddf22aa61eb286","83e7f8ec2b401fec8017a94d","857431d327a8dbe3bcc87e81","85db1d3160ef2c53b69f01f4","8619f4aca62ca4c94c86f222","872efa4c665738eb01a82efc","87886aad4df543551bbeda3d","8836dbf94c940b0ce373bdb2","88472247285fb4e4b5afe2cf","8862c28e1dfcd4545a374346","88e24a1d50558e95b279d037","891813f4deb07bcd212add24","898ef709122e8b5d7183b9ea","89a58b727110601bfb018674","89cb69188f760c33de410753","8a2fc64bf114e27bb4d4f469","8ae0b77e5e31ea3f0942949a","8cf9cc1a8a3a5c828ec6d86c","8cfa776e38bee304b512f740","8d13cd2875d61a82fc680c7c","908ee187085e64990527cea7","909c156fec9a2b744f4fcc02","92c8103ac28e86c92789bbca","9338fd574eef806079703230","93952ce03ca91c76df4200cb","93eb13391de1eefc2aed327e","940d6cff9bf6175d000ff1f0","947a3e575a8a4238608acb01","949d26ab872fdc271f9a29e9","94e9909d739e37781081e301","954f329eca758e6475743f85","95d5476d93637570807d2557","9612ca69a96de5053d0dfc19","97d334dc04485f38e827f00a","986ee622e884eedbae00b482","992ae0474fbf82284c7e0de7","9933a7d9f4db069cb565995e","995b5259d328a50e50bb7fba","999ad3261f901976984b5f2a","99e3821f3505dcaf407fe64e","99f0d2995bfb7cba0c5c58af","9a488fe373a3aa1eb3aed42a","9a8f34030ca5168e93bd7f4d","9b1f953899d5363d20b806c4","9b589ea98621c8a5b2da90be","9b5a58b4c27b043015f60f46","9b88c13d850e987beaef59f3","9bce7a98a2f2e9e410ccd50f","9c7663ed02c7fee50ba8464b","9cc8982d75ef0ed1134c39ca","9d81ad5c21d02b13727bd76f","9d95af09b29beab219f9be84","9dfc2cdb307cee6f9ffea9d5","9ee614e5461e96879472ec43","9f8536db3875380783945de7","a04f838c276521b3ef2e13e0","a0ebf5b337c3c6360e8edaef","a1f1dd0444511de0ca1acc30","a1f804f5e0e8b840257681eb","a2b18e785ea99ad6a6aa54f4","a42b1a69fcada16ec50102e1","a4a3163f4854d42fdac67dda","a4ef4b0a46e85510afb0dd78","a5bad805c0ad4083e62448ef","a5c1eb61633ccfb1431ea437","a5e7f432dd9d7ee7fb452f38","a7dcfeef21271107216e29df","a999ddd34bf0258e32fc8969","aa103b3fdd3f58fa3922fbbe","ab71cdb517f751b51da4ad4b","aded51bf9cf625f91dee99c3","ae4b8702cba4d7d358d9d281","af0b2744d0e38d9e22b4180a","af916c703a597aabced1fd7b","afdf21e1ab0d09b80a5d7b01","b17b5fa482c76e45854c2606","b2585b66d34d566d61be6405","b37aac276951f5df5827f00c","b39edc772a6cfc0750401582","b3f41259a39f495996ab2d21","b43293b90baf34ca107bfd2f","b56ce14610a6411c717959d4","b57c814c3e1ab22b337072cd","b686d4ae45d5b6170980d2e6","b72cc1296656152faf3ab042","b73dc896d75c412d5c6835a7","b7e005192523887aa527d605","b84f523d04b6f283862bbd25","b952fdf49c08eca01675b099","b9ba7054e74a85bfc6f79270","b9e5177f8f6f6a2c02cba875","ba0b3963517c95b4ad97e627","ba86b8f0944225aaee3ffdad","bb529361cd63b1b89254ad0b","bcfa601ed5762e59d14261f2","bcfd940d1a807166920a0aa0","bd022cdda8670f14a3db2563","beaba1a65380e0d78a05d334","bee8e7fe18b2dc12b4cb6d5f","bf377110d2c2f58ca7df4e7c","bf40f67cded314047680067b","c0366879dd52bed246aef670","c0aced761a094ccf896e6f3f","c0c097456c7bdacc366f9097","c0de6c78025ac13e43058bd8","c105bca1ff5e7c8479bef522","c11936929f69765672dab6a1","c2ad86f05590823afc50b784","c2ba30ec1b36fa947531dc33","c3a3f6e0293cf6cf16c698be","c4d374b24f8e9bc9e0e6fe97","c6cd9988dbf195263e563b28","c7afdcb281c2643518370d79","c8123d463552263f2fa40470","c86f75d1da540b27582ececa","c8dc74908078a1f64533f0cb","c8e27727b9ed0216c22c60f8","c93b522f1002d30603a93e45","ca8e1648f4c7e099e3a10e72","ca8ee9d68aeb2e0e4c374581","cad4b3bf0b43d6ea4060fc91","caee44bbce9fc8fcecf39e13","caf76bab02e6fa49aca9b7d5","cb03f1d1af22c4ad64d710fb","cc3c0e34b27414bbe7ed94c4","ccbdee6a85b9974dbb5d2e16","ccfc22c41d3956d918151e75","cd3c4aaf2a979c3ceadc056d","cd41c81d7f257ee3eaa0f35b","cd5d9d183b8405f4630da1e0","ce2b74ddcdc96bece9eaf42b","ce3ff656632aec8ac28dede6","ce589b54280047c9d04ac050","ceedbc0ddf09fb4e33854181","cf427df8c253d302313dae1c","cf84ff9c29767ad1297d56f9","cfa557f066edbf4e1f6e991c","d00ec8ecf194827ef0c289b5","d0581c7a80e9e2566baa3122","d05ae06c1cb859226a733fae","d0aa06f3071bcd15e7f538b0","d16a895edf2d01857bee5575","d1acb3693eb6c8703c2e13c0","d20159b819becd744aa0bc9e","d28002a06a62fa1a2285414a","d282175cde7c7e27826d60ec","d298d34d33b0efb10c72afc8","d3ecf7b7a558df6d20b464af","d408d3994c63dc0ef8a298d3","d413cfe647f947add9b6a160","d45856bbbadf058a44acade6","d588386e501b5ffd8c811e6a","d5f08271ee5cbad6fabb4248","d65475e2f835b61c5577b05e","d787306e032d17e9c7081b33","d7a8397884f9a2f84ceb4c5a","d80e52a2c9e614a371331d7a","d950bfbaa9266fc22094e2e1","d9fe29146279293c9843bc97","daa9e520ae8981c09a6ad02e","dac18f8c443a8ec647eca188","dacfca00bab6e3e21bd73b77","dae85f2d75c2ce601c5d2282","dbde85d4c770643b370e703f","dc0afddec3485fa367e02e4e","dc0b4c656f409e71b99cf3b1","dc94fef938b257416de32da3","dd11517ee815a5cc936b1d9a","de7e585b59bb637d4e5fb81a","df1a76138da99a07992e00d4","df587618d645cec5e2a350cf","df936e42f9c4836676af3e17","e13ef960f02d6388ead7b79c","e1c58999ab215fa914cf8d00","e2217033967a6bf8b87b2e06","e34ad1f11b86f76c8fb5e5e1","e4205947911fd58fdd4f7686","e428a98a54cef02ed5e11539","e50ed4b704cf189c639bc0a6","e6547d7becfa0e00f9e3eda2","e67d9424c0f7a652f39e5b82","e75a1cbb149b1ce03382d757","e8a17de72f4b61d17908a0af","e8e21770fa3fa2c983a2098e","e8e47d3ca506334bbf29a78d","eab3523336cd0a510f3b58a0","ebc6b5b25ac601b553867e55","ec942f438114d92a7ad2adcc","ecf0676d4662c11fa9e92468","efdc15ad5eedd1ef987ddd73","f0671a1014980b10cf8a14c6","f17e83d7d81f59ee5b26252a","f204cea283bdba71d221aae9","f2ab63869c752b7856669b28","f3415cf07f792e903800ab1e","f3e51cef19972a3c0c614968","f4a257a9aacf3c717e105305","f4fa49f3f865babce23d9493","f5ea703e15f6848f528c8397","f6e6856ecc5bed91fc5c2dd2","f7123525dd16ffc4b41d8a95","f9432ac36635b0040746b136","f982b0a996e87c7ea3c34682","f9cb98518196ebf681d682d8","fa4cb23dfb523d5577119f7b","fb0cd1dfc6c20f978dd3056e","fb461a49a54560ada133af04","fc660f5f43491f4e7c92806d","fc77a75a9e4337fe263b1e8c","fc8fb0eb03e3fb8f911c2ebb","fcea5e44f66aec1746b33df2","fcf63ab4040b515b23f6feef","fd4875dd7bdc6dc280fc6c5d","fd5de859bb1919112e3199d6","fefdb336a002bfa8216fbdd4","ff116b764e9bcff9c3689876","ff88f4df60e58a1a1ab2035a"],"rows":{"B37":["181ab98991d83d9d11a9b591","938438b7acfc55b66d362221"],"B38":["181ab98991d83d9d11a9b591","1adc114fb0b2467d91f80184"],"B39":["181ab98991d83d9d11a9b591","b70a5fda7d93eb87a7b9509d"],"B40":["181ab98991d83d9d11a9b591","83ea6cf68202b99bebaa71cf"],"B41":["181ab98991d83d9d11a9b591","d5283c35f10ce1dacae93a8b"],"B42":["181ab98991d83d9d11a9b591","15dfe3fd33fd7ce4c1fca506"],"B43":["181ab98991d83d9d11a9b591","b70c890c2b8177e7680d6e55"],"B44":["181ab98991d83d9d11a9b591","e679e7ad00cbd1b2ef227f79"],"B45":["181ab98991d83d9d11a9b591","db308e67d224aaa433ea9d7c"],"B46":["181ab98991d83d9d11a9b591","46f688cf1478f2b20363bffe"],"B47":["181ab98991d83d9d11a9b591","b947870fd2b1ac4abe9900f4"],"B48":["181ab98991d83d9d11a9b591","bd4bd80c66cc1b234bb8f87b"],"B129":["ebb24730c40ff7d2fa0c4bc4","38ed489533439425ce82487c"],"B130":["ebb24730c40ff7d2fa0c4bc4","b53c0aaa9d39760d303b1e6f"],"B131":["ebb24730c40ff7d2fa0c4bc4","6d58846554e4cd5f3d96f2e4"],"B132":["ebb24730c40ff7d2fa0c4bc4","dfe51c51d43a628c78efb2d7"],"B133":["ebb24730c40ff7d2fa0c4bc4","f9547bf36ec29bae7dbfadee"],"B134":["ebb24730c40ff7d2fa0c4bc4","a91997a643c5a0f02e0be79c"],"B135":["ebb24730c40ff7d2fa0c4bc4","33f164a5a6432a0716f6d15b"],"B136":["ebb24730c40ff7d2fa0c4bc4","68d3b73ea3c319b4d94c63cb"],"B137":["ebb24730c40ff7d2fa0c4bc4","8249528ecc1a80085edc1e08"],"B138":["ebb24730c40ff7d2fa0c4bc4","1a8154626f8447cdac0987af"],"B139":["ebb24730c40ff7d2fa0c4bc4","720d94a34b815553f0f8a617"],"B140":["ebb24730c40ff7d2fa0c4bc4","e0d1f14c3e38fa9a297676e3"],"B141":["ebb24730c40ff7d2fa0c4bc4","2909b58a6212db64710a8b5e"],"B142":["ebb24730c40ff7d2fa0c4bc4","fb4690e6a14827ed49676f26"],"B143":["ebb24730c40ff7d2fa0c4bc4","4ee5ffe87b6ec5a6c4d9d06f"],"B144":["ebb24730c40ff7d2fa0c4bc4","638c9bb9571ae38087b8f527"],"B145":["ebb24730c40ff7d2fa0c4bc4","0bcd56c24c6aedcf65ec1475"],"B146":["ebb24730c40ff7d2fa0c4bc4","fe01cb1de8a012bb310e6e11"],"B147":["b7beacbf3dcb4c1c9ce0a7e1","e0020bc7750094f65c02c411"],"B148":["ebb24730c40ff7d2fa0c4bc4","ae9570d30d7dc084f26132f0"],"B149":["ebb24730c40ff7d2fa0c4bc4","3f2de39fc6c02f630a288cb3"],"B150":["ebb24730c40ff7d2fa0c4bc4","09fed0261c4357abe3508994"],"B151":["ebb24730c40ff7d2fa0c4bc4","09a6f1c1eafb8f7e6e445d34"],"B152":["b7beacbf3dcb4c1c9ce0a7e1","2f21f5a92c6d47b456ae730d"],"B153":["ebb24730c40ff7d2fa0c4bc4","b959e6ede93192b1a1e92612"],"B154":["ebb24730c40ff7d2fa0c4bc4","78e4fd10e94a7c448675807b"],"B155":["ebb24730c40ff7d2fa0c4bc4","fb56cdfc8fa91f273382d4e0"],"B156":["ebb24730c40ff7d2fa0c4bc4","8ca592a55f054d62240625ea"],"B157":["ebb24730c40ff7d2fa0c4bc4","756451248a488a729802f4ec"],"B158":["ebb24730c40ff7d2fa0c4bc4","ec1794e31af7810af86000ac"],"B159":["ebb24730c40ff7d2fa0c4bc4","e97e23f80024ad968ebbd38c"],"B160":["ebb24730c40ff7d2fa0c4bc4","dcff21fba1465180ccd7451a"],"B182":["88f70df03bf7b088a9527be2","a2db9941681fe8bb641ab792"],"B183":["88f70df03bf7b088a9527be2","a1087719349d55d143a0e9f9"],"B184":["88f70df03bf7b088a9527be2","b85b9f08a29c8a073025ae77"],"B185":["88f70df03bf7b088a9527be2","3ff55f7ab055f9fa84ff6436"],"B186":["88f70df03bf7b088a9527be2","7c9cf9aaf6c0f06d81d4804b"],"B187":["7ca5b08852439c9912105169","2b41a0a2cfe9a8fc1bffc201"],"B188":["7ca5b08852439c9912105169","6b73a1c533bd6856134416d5"],"B189":["7ca5b08852439c9912105169","5afa93931d720b6679969b69"],"B190":["7ca5b08852439c9912105169","d78c23f41faa882695c75e2e"],"B191":["7ca5b08852439c9912105169","34608240f0bef4ed19a0663e"],"B192":["7ca5b08852439c9912105169","4a51da161c89cc52e47f0caf"],"B193":["7ca5b08852439c9912105169","7aa40b2cd5c913446ec55183"],"B194":["7ca5b08852439c9912105169","d0abbf48aa0ee98edbe4fe72"],"B195":["7ca5b08852439c9912105169","6b744742edd6ca87229709d0"],"B196":["7ca5b08852439c9912105169","df4d5a62b3b92ade0060f751"],"B197":["1baeeb82b445c844d7c94d9f","0e943e9a5f5e5c119ad4c265"],"B198":["1baeeb82b445c844d7c94d9f","87d303da8cc3a0c4ad4ba8c3"],"B199":["7ca5b08852439c9912105169","6da8520be4913ae2c461bc7e"],"B200":["7ca5b08852439c9912105169","485213288b4961c987758b82"],"B201":["7ca5b08852439c9912105169","9fae3417019b9ee93b7e8f8c"],"B202":["1baeeb82b445c844d7c94d9f","443b9aac7ab9c2a05140ba77"],"B203":["928c8828224f976de1584058","2796318e6269ccb51a32cef6"],"B204":["7ca5b08852439c9912105169","32185172204c41da4789791c"],"B205":["1baeeb82b445c844d7c94d9f","6773de9c2f4e2ea00715888d"],"B206":["928c8828224f976de1584058","4c91dc985b0cf360061bba3f"],"B446":["94a16ae8443482e67bdfbcbe","1739aff4ddec9cdd9a62764e"],"B447":["94a16ae8443482e67bdfbcbe","2e1c68feb007c7377b1e6042"],"B448":["94a16ae8443482e67bdfbcbe","848839b7c550934f53771270"],"B449":["c07ea88b0018903637e29d96","8691a3e6dfb82fea9448a05e"],"B450":["c07ea88b0018903637e29d96","eeb961d428dfb74c8d7f0d2a"],"B451":["c07ea88b0018903637e29d96","9778f55dd5c4a3c4e2afbf43"],"B452":["c07ea88b0018903637e29d96","8cc334a120e192c0f217fc93"],"B453":["c07ea88b0018903637e29d96","b5cd681e8f08a940504c6b96"],"B454":["94a16ae8443482e67bdfbcbe","7e504ed7589c70b8f2c14134"],"B463":["a4d49c886e469377aff003dc","e2fd13e45b4d80d10de3f854"],"B464":["a4d49c886e469377aff003dc","e8bac2e0aed47cb1741ed72a"],"B465":["a4d49c886e469377aff003dc","b273ff984959b418fea840ee"],"B466":["30e0eeedfd56e1f2a317e32c","185687c38a6417a8db5df4db"],"B467":["a4d49c886e469377aff003dc","e718d62f953eea008dbb528c"],"B468":["921ae1e8492a4acb549eda62","2572a16b4fd2d31526538c24"],"B469":["a4d49c886e469377aff003dc","3d70c2e79386fa28e76d2c8e"],"B470":["22d1bcb7c9349833ca7c37d2","298fee21c897c576588f37e6"],"B471":["22d1bcb7c9349833ca7c37d2","27e0044148fa467803b05b74"],"B472":["30e0eeedfd56e1f2a317e32c","ce3d0bc2e061f1a5c4221244"],"B473":["22d1bcb7c9349833ca7c37d2","723bdc092649a8e5b9a7de05"],"B474":["22d1bcb7c9349833ca7c37d2","df7bddd1daf8d1c193c788aa"],"B475":["22d1bcb7c9349833ca7c37d2","14b0539d3ee4db97297bb834"],"B476":["22d1bcb7c9349833ca7c37d2","b905785b7c0d6c8e207a482e"],"B477":["a4d49c886e469377aff003dc","d652ae079662fd8919d0d2cc"],"B478":["22d1bcb7c9349833ca7c37d2","11a674d02c24a4ffc9189529"],"B503":["2e3ff4c9b6a365b2190f60bf","8527539b044d82b2eb454abc"],"B504":["4a55ce5bb954adc13c0240d6","1c777654ee9ad234c52719c5"],"B511":["7c00d1787b342e4c9abbae7a","5cdeb03ad0f24e12ad351104"],"B512":["d2e3257ccec0945d34354363","a7c149627008bc8750deb218"],"B513":["df6cc419b7a0132b4a588a34","3ac62376af0d7e6a21f3c96d"],"B514":["df6cc419b7a0132b4a588a34","1ddc625f249077b6c9b960c7"],"B515":["df6cc419b7a0132b4a588a34","87572a9daa7b75a05b106bf8"],"B516":["8d5b32326b635876e3fc0085","9399ccad8baade75b00f8855"],"B517":["23a9c1ec9b267d273d2db9ea","045dda4cfa062f7dfd04add4"],"B518":["c7d1d8aa95d7cd0c21f18a83","ad12604b7ba115d97d37a5b0"],"B519":["d1766385a67e347d445434a9","cd2ec447bf57fe31255cfa05"],"B520":["716e8dcb2d546ebae9795b7a","ddd18c030b69588c2a6d698e"],"B521":["5640ae1543c454951be36b28","becc583817a10486bf6deb17"],"B522":["5640ae1543c454951be36b28","6a19228695d23e8c8b5a85a7"],"B523":["5640ae1543c454951be36b28","dc8b6eec987553144cf8eddb"],"B524":["12fade2b1e10b2e25d80b201","14ae8934af5f95c16a6c81b1"],"B525":["5d4278370153bb746d6c920d","01ebe132868b4496b5b0ab43"],"B526":["5640ae1543c454951be36b28","549de284f3ccd05f8e95864d"],"B527":["12fade2b1e10b2e25d80b201","ccc0fd387c665ebd2d1154bf"],"B528":["d1766385a67e347d445434a9","0e8e20bfa06a11b327c11a36"],"B529":["5640ae1543c454951be36b28","bf91845388a7ca2b3b34b3e2"],"B530":["12fade2b1e10b2e25d80b201","b8101626d63b49c026313ee0"],"B531":["5640ae1543c454951be36b28","2ee9849652a0c508903d9b4f"],"B532":["12fade2b1e10b2e25d80b201","6fbe5040237885c24029834d"],"B533":["5640ae1543c454951be36b28","f7714cdfec6daa45f6ce6d82"],"B534":["12fade2b1e10b2e25d80b201","3d3324f84d7e4070a6556a9a"],"B535":["5640ae1543c454951be36b28","6b1d7597ceaaa3da0b5a044f"],"B536":["12fade2b1e10b2e25d80b201","46ea367c15e872bd5465f182"],"B537":["5640ae1543c454951be36b28","624ffb6506bbafa1837700f5"],"B538":["12fade2b1e10b2e25d80b201","871c5526f855359288385fd7"],"B539":["5640ae1543c454951be36b28","52f511bc78e11035009b4827"],"B540":["12fade2b1e10b2e25d80b201","965671b92c99b344f6f32a8b"],"B541":["5640ae1543c454951be36b28","d70fff04e2666e41f6cd92d4"],"B542":["12fade2b1e10b2e25d80b201","61d41b4fc22e77e227f59fdc"],"B543":["5640ae1543c454951be36b28","2e868faeed295c3b661a8313"],"B544":["12fade2b1e10b2e25d80b201","63e64699acf62d0b25fe16aa"],"B545":["5640ae1543c454951be36b28","e670dc14924eb362d37d1dac"],"B546":["12fade2b1e10b2e25d80b201","f62b28afa0107e74d8a9056a"],"B547":["5640ae1543c454951be36b28","b236587e3e04f8167b26ce3e"],"B548":["5640ae1543c454951be36b28","4827252227c9518b976f8655"],"B549":["12fade2b1e10b2e25d80b201","ca78e75b655bf9d74185e4ee"],"B550":["5640ae1543c454951be36b28","9382591ef5c4cfe5abf7deec"],"B551":["12fade2b1e10b2e25d80b201","b107aee684a39f6023b3e3e1"],"B552":["5640ae1543c454951be36b28","7f82f8aebe5696fb0535d9ce"],"B553":["5640ae1543c454951be36b28","ed3785f47a282783c5b54e95"],"B554":["5640ae1543c454951be36b28","68c24f8476f1f4f95b37ef76"],"B555":["d1766385a67e347d445434a9","6410dca273de05f6a4d4ecb8"],"B556":["d1766385a67e347d445434a9","077a103a8f9aa721900de1d1"],"B557":["12fade2b1e10b2e25d80b201","b9a63f809e12036ca43d2135"],"B558":["5d4278370153bb746d6c920d","3775fc72501b5dbf13ea5d52"],"B559":["d1766385a67e347d445434a9","19681d3f4485ccf81763d284"],"B560":["75e1159ebb1dd4b69d5d710c","fc1f33bdde15c33319ebebf9"],"B561":["5640ae1543c454951be36b28","7cccfdc44b80bf168a04642c"],"B562":["5640ae1543c454951be36b28","56a083843348242652c589ff"],"B563":["5640ae1543c454951be36b28","ea72988cf9180d70f8baa0d3"],"B564":["d1766385a67e347d445434a9","85ed192a820ef5eaeb59d528"],"B565":["5d4278370153bb746d6c920d","a835b64bb65e640f27a8c681"],"B566":["5d4278370153bb746d6c920d","6f1d37b091c2431e4c465657"],"B567":["5d4278370153bb746d6c920d","b93769cb48f30634deeabfb2"],"B568":["5d4278370153bb746d6c920d","694356bb778e1cf4e95d87b8"],"B569":["5d4278370153bb746d6c920d","f4c55d2ba79ef78d0c38f07f"],"B570":["5d4278370153bb746d6c920d","767090cf244e2ee937e6859f"],"B571":["5d4278370153bb746d6c920d","41b1a1c259bb64929353c4f8"],"B572":["5640ae1543c454951be36b28","9377c8b39410fc9adbac5f40"],"B573":["d1766385a67e347d445434a9","19ff92cbdea394e70f756ef4"],"B574":["5640ae1543c454951be36b28","9f76cdbc44d7712700a501ac"],"B575":["5d4278370153bb746d6c920d","4c93cb243cd884d7cd27fa14"],"B576":["5640ae1543c454951be36b28","f930e4123ad750a1e2d57a35"],"B577":["5640ae1543c454951be36b28","0ecd52de900fdb6529a27330"],"B578":["d1766385a67e347d445434a9","73ae2ee02019af08cb646bf5"],"B579":["5640ae1543c454951be36b28","87e49f3440a1c2521fb89109"],"B580":["5640ae1543c454951be36b28","abc82669539d8341fd17a324"],"B581":["5d4278370153bb746d6c920d","f4a167b9d64cab35eee68902"],"B582":["5640ae1543c454951be36b28","bbca9db43fb4276a8ce5cc7c"],"B583":["5640ae1543c454951be36b28","cfc2a41ddc73b94dfc238e3d"],"B584":["5d4278370153bb746d6c920d","d1821e6c615727ab4bffe6ac"],"B585":["5640ae1543c454951be36b28","89e1108f8448b4acd7debf68"],"B588":["5640ae1543c454951be36b28","4ae511a291f46499eb2fb945"],"B589":["d1766385a67e347d445434a9","926404c19873f0e5422e2b89"],"B590":["5640ae1543c454951be36b28","0e40e94bccd177713fa51ba2"],"B591":["5640ae1543c454951be36b28","ce486b7745516f340b237331"],"B592":["5640ae1543c454951be36b28","1f8456b50560c25816430525"],"B593":["5640ae1543c454951be36b28","23e29c5c1b1adf077f312a0e"],"B594":["5640ae1543c454951be36b28","d5cff563997831650b99a94e"],"B595":["5640ae1543c454951be36b28","bb857cd72fcca003d21d3da6"],"B596":["5640ae1543c454951be36b28","8447592bfa17d63a9c64eab4"],"B597":["5640ae1543c454951be36b28","ec20caaaaa7affbc0e6e94d1"],"B598":["5640ae1543c454951be36b28","c7b54875ff97bf23edb4a941"],"B599":["aa15f1b21cfffcd44665abb5","401d8a21d6099e471a86c7e2"],"B600":["d2854aab867aa108128b60f2","ce770da2407951b39fa37c06"],"B601":["aa15f1b21cfffcd44665abb5","738c3c84af80d72269fac1e6"],"B602":["aa15f1b21cfffcd44665abb5","ea5d31394cfb634ed8947634"],"B603":["416363748f2d5914627a6d88","245fd1646bd9ccae1cfd673b"],"B604":["b9856a0bcab8ecf2f581e780","8b41ff04dc7fe80a08899811"],"B605":["b9856a0bcab8ecf2f581e780","e98bbccdca3398a545875bf4"],"B606":["aa15f1b21cfffcd44665abb5","c3e6b07e730a167afe7c86e6"],"B607":["b9856a0bcab8ecf2f581e780","587dd930f4791b79397c78fa"],"B608":["b9856a0bcab8ecf2f581e780","ddf4d9112c278b530440bbf3"],"B609":["b9856a0bcab8ecf2f581e780","f4b69aeffc2c1931b8affe32"],"B610":["b9856a0bcab8ecf2f581e780","c4bc75f7034f53684623e620"],"B611":["b9856a0bcab8ecf2f581e780","48eacb7d8a3a6a23949962f8"],"B612":["aa15f1b21cfffcd44665abb5","f51431afb275687c9c70e94d"],"B613":["b9856a0bcab8ecf2f581e780","ab80749ecb12a37169e55ebf"],"B614":["b9856a0bcab8ecf2f581e780","56bbef5a73b6c357ba3f4af2"],"B615":["b9856a0bcab8ecf2f581e780","4ae5ed85377d15af24cc4c44"],"B616":["b9856a0bcab8ecf2f581e780","2548eb04e5f61b0e4f245dc9"],"B617":["b9856a0bcab8ecf2f581e780","f348b37e134fb25ce579aabf"],"B618":["b9856a0bcab8ecf2f581e780","fedf9ca2fc32205532b6f0d8"],"B619":["4dcfd7c0fd1cef6124367ca4","9ceafcc07f2024a2f0c52aea"]}} -->
<!-- generated: 3cbaca444ece0ea7c6f96d0691fc12ff3de83b0b @ 2026-12-26 -->
<!-- study:end -->
