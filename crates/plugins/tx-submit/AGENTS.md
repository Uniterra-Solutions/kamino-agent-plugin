# tx-submit

`kamino-agent-plugin-tx-submit` wraps Solana RPC transaction calls: `getLatestBlockhash`, `getFeeForMessage`, `getBalance`, `getMinimumBalanceForRentExemption`, `simulateTransaction`, `sendTransaction` (only frozen signed bytes, including up to two same-bytes resends), `getSignatureStatuses` (including `searchTransactionHistory`), block height, and complete error/status classification; includes the `tx_submit_flow` task state machine. Depends only on `kernel` and `data`.

## Entries and contracts

- Public: `TxSubmitTask` (simulate/send/resend/status/fee/rent/balance/block height), `PositionRpcTask`, `TxSubmitConfig`, `TxSubmitError`, `tx_submit_flow` (`src/task.rs`, `machine!`).
- Rules: transaction sending recognizes only the local signature and frozen bytes; `processed` is never treated as filled; only `confirmed`/`finalized` with `err=null` is confirmed; definite send rejection is rejected and unknown is unknown; network fee/rent caps and all response shapes fail closed.
- Tables retain public task methods, position flow, and state-machine classification; deep RPC text-parsing helpers have been pruned.
<!-- study:begin -->

## Branches

| id | branch | behaviour (observable) | trigger (citation) | site | example | notes |
| --- | --- | --- | --- | --- | --- | --- |
| `B01` | Processed arm | value matches `Self::Processed`; arm yields `"processed"` | `Self::Processed` | `crates/plugins/tx-submit/src/lib.rs:94` | a value like `Self::Processed` | state |
| `B02` | Confirmed arm | value matches `Self::Confirmed`; arm yields `"confirmed"` | `Self::Confirmed` | `crates/plugins/tx-submit/src/lib.rs:95` | a value like `Self::Confirmed` | state |
| `B03` | Finalized arm | value matches `Self::Finalized`; arm yields `"finalized", } } }` | `Self::Finalized` | `crates/plugins/tx-submit/src/lib.rs:96` | a value like `Self::Finalized` | state |
| `B04` | rpc_url is_empty guard | when `rpc_url.is_empty() \|\| rpc_url.len() > 2048 \|\| rpc_url.chars().any(char::is_whitespace) \|\| !(rpc_url…` holds; caller receives `Err(SafeError::new( SafeErrorCode::InvalidInput, "invalid rpc endpoint", ))` | `rpc_url.is_empty()             \|\| rpc_url.len() > 2048             \|\| rpc_url.chars().any(char::is_whitespace)             \|\| !(rpc_url.starts_with("http://") \|\| rpc_url.starts_with("https://"))` | `crates/plugins/tx-submit/src/lib.rs:152` | input with `rpc_url.is_empty() \|\| rpc_url.len() > 2048 \|\| rpc_url.chars…` true | impure ; partial: helper chars |
| `B05` | UnsupportedNetwork arm | value matches `Self::UnsupportedNetwork`; arm yields `"UnsupportedNetwork"` | `Self::UnsupportedNetwork` | `crates/plugins/tx-submit/src/lib.rs:207` | a value like `Self::UnsupportedNetwork` | state |
| `B06` | InvalidRequest arm | value matches `Self::InvalidRequest`; arm yields `"InvalidRequest"` | `Self::InvalidRequest` | `crates/plugins/tx-submit/src/lib.rs:208` | a value like `Self::InvalidRequest` | state |
| `B07` | Timeout arm | value matches `Self::Timeout`; arm yields `"Timeout"` | `Self::Timeout` | `crates/plugins/tx-submit/src/lib.rs:209` | a value like `Self::Timeout` | state |
| `B08` | ConnectionFailed arm | value matches `Self::ConnectionFailed`; arm yields `"ConnectionFailed"` | `Self::ConnectionFailed` | `crates/plugins/tx-submit/src/lib.rs:210` | a value like `Self::ConnectionFailed` | state |
| `B09` | ConnectionReset arm | value matches `Self::ConnectionReset`; arm yields `"ConnectionReset"` | `Self::ConnectionReset` | `crates/plugins/tx-submit/src/lib.rs:211` | a value like `Self::ConnectionReset` | state |
| `B10` | RateLimited arm | value matches `Self::RateLimited`; arm yields `"RateLimited"` | `Self::RateLimited` | `crates/plugins/tx-submit/src/lib.rs:212` | a value like `Self::RateLimited` | state |
| `B11` | ServerError arm | value matches `Self::ServerError`; arm yields `"ServerError"` | `Self::ServerError` | `crates/plugins/tx-submit/src/lib.rs:213` | a value like `Self::ServerError` | state |
| `B12` | HttpRejected arm | value matches `Self::HttpRejected { .. }`; arm yields `"HttpRejected"` | `Self::HttpRejected { .. }` | `crates/plugins/tx-submit/src/lib.rs:214` | a value like `Self::HttpRejected { .. }` | state |
| `B13` | JsonRpcError arm | value matches `Self::JsonRpcError { .. }`; arm yields `"JsonRpcError"` | `Self::JsonRpcError { .. }` | `crates/plugins/tx-submit/src/lib.rs:215` | a value like `Self::JsonRpcError { .. }` | state |
| `B14` | MalformedResponse arm | value matches `Self::MalformedResponse`; arm yields `"MalformedResponse"` | `Self::MalformedResponse` | `crates/plugins/tx-submit/src/lib.rs:216` | a value like `Self::MalformedResponse` | state |
| `B15` | BlockhashExpired arm | value matches `Self::BlockhashExpired`; arm yields `"BlockhashExpired"` | `Self::BlockhashExpired` | `crates/plugins/tx-submit/src/lib.rs:217` | a value like `Self::BlockhashExpired` | state |
| `B16` | FeeUnavailable arm | value matches `Self::FeeUnavailable`; arm yields `"FeeUnavailable"` | `Self::FeeUnavailable` | `crates/plugins/tx-submit/src/lib.rs:218` | a value like `Self::FeeUnavailable` | state |
| `B17` | FeeExceeded arm | value matches `Self::FeeExceeded`; arm yields `"FeeExceeded"` | `Self::FeeExceeded` | `crates/plugins/tx-submit/src/lib.rs:219` | a value like `Self::FeeExceeded` | state |
| `B18` | RentExceeded arm | value matches `Self::RentExceeded`; arm yields `"RentExceeded"` | `Self::RentExceeded` | `crates/plugins/tx-submit/src/lib.rs:220` | a value like `Self::RentExceeded` | state |
| `B19` | ResendMismatch arm | value matches `Self::ResendMismatch`; arm yields `"ResendMismatch"` | `Self::ResendMismatch` | `crates/plugins/tx-submit/src/lib.rs:221` | a value like `Self::ResendMismatch` | state |
| `B20` | RetryLimitExceeded arm | value matches `Self::RetryLimitExceeded`; arm yields `"RetryLimitExceeded"` | `Self::RetryLimitExceeded` | `crates/plugins/tx-submit/src/lib.rs:222` | a value like `Self::RetryLimitExceeded` | state |
| `B21` | SignatureMismatch arm | value matches `Self::SignatureMismatch`; arm yields `"SignatureMismatch", } }` | `Self::SignatureMismatch` | `crates/plugins/tx-submit/src/lib.rs:223` | a value like `Self::SignatureMismatch` | state |
| `B22` | UnsupportedNetwork arm | value matches `Self::UnsupportedNetwork`; arm yields `WriteErrorCode::UnsupportedNetwork` | `Self::UnsupportedNetwork` | `crates/plugins/tx-submit/src/lib.rs:229` | a value like `Self::UnsupportedNetwork` | state |
| `B23` | BlockhashExpired arm | value matches `Self::BlockhashExpired`; arm yields `WriteErrorCode::BlockhashExpired` | `Self::BlockhashExpired` | `crates/plugins/tx-submit/src/lib.rs:230` | a value like `Self::BlockhashExpired` | state |
| `B24` | SignatureMismatch arm | value matches `Self::SignatureMismatch`; arm yields `WriteErrorCode::SignerIdentityMismatch` | `Self::SignatureMismatch` | `crates/plugins/tx-submit/src/lib.rs:231` | a value like `Self::SignatureMismatch` | state |
| `B25` | FeeUnavailable arm | value matches `Self::InvalidRequest \| Self::ResendMismatch \| Self::FeeUnavailable`; enters this arm and continues | `Self::InvalidRequest \| Self::ResendMismatch \| Self::FeeUnavailable` | `crates/plugins/tx-submit/src/lib.rs:232` | a value like `Self::InvalidRequest \| Self::ResendMismatch \| Self::FeeUnav…` | state |
| `B26` | RentExceeded arm | value matches `Self::FeeExceeded \| Self::RentExceeded`; arm yields `WriteErrorCode::BoundsExceeded` | `Self::FeeExceeded \| Self::RentExceeded` | `crates/plugins/tx-submit/src/lib.rs:235` | a value like `Self::FeeExceeded \| Self::RentExceeded` | state |
| `B27` | RetryLimitExceeded arm | value matches `Self::RetryLimitExceeded`; arm yields `WriteErrorCode::SubmitUnknown, Self::Timeout \| Self::ConnectionFailed \| Self::ConnectionReset` | `Self::RetryLimitExceeded` | `crates/plugins/tx-submit/src/lib.rs:236` | a value like `Self::RetryLimitExceeded` | state |
| `B28` | MalformedResponse arm | value matches `Self::Timeout \| Self::ConnectionFailed \| Self::ConnectionReset \| Self::RateLimited \| Self…`; enters this arm and continues | `Self::Timeout             \| Self::ConnectionFailed             \| Self::ConnectionReset             \| Self::RateLimited             \| Self::ServerError             \| Self::HttpRejected { .. }             \| Self::JsonRpcError { .. }             \| Self::MalformedResponse` | `crates/plugins/tx-submit/src/lib.rs:237` | a value like `Self::Timeout \| Self::ConnectionFailed \| Self::ConnectionRe…` | state |
| `B29` | UnsupportedNetwork arm | value matches `Self::UnsupportedNetwork`; arm yields `SafeErrorCode::UnsupportedSource` | `Self::UnsupportedNetwork` | `crates/plugins/tx-submit/src/lib.rs:250` | a value like `Self::UnsupportedNetwork` | state |
| `B30` | Timeout arm | value matches `Self::Timeout`; arm yields `SafeErrorCode::TimedOut, Self::InvalidRequest \| Self::ResendMismatch \| Self::FeeExceeded` | `Self::Timeout` | `crates/plugins/tx-submit/src/lib.rs:251` | a value like `Self::Timeout` | state |
| `B31` | RetryLimitExceeded arm | value matches `Self::InvalidRequest \| Self::ResendMismatch \| Self::FeeExceeded \| Self::RentExceeded \| Se…`; enters this arm and continues | `Self::InvalidRequest             \| Self::ResendMismatch             \| Self::FeeExceeded             \| Self::RentExceeded             \| Self::RetryLimitExceeded` | `crates/plugins/tx-submit/src/lib.rs:252` | a value like `Self::InvalidRequest \| Self::ResendMismatch \| Self::FeeExce…` | state |
| `B32` | default arm | value matches `_`; arm yields `SafeErrorCode::SourceFailed, }; ProcessResult::Failed(SafeError::new(code, self.as_str())) }` | `_` | `crates/plugins/tx-submit/src/lib.rs:257` | a value like `_` | state |
| `B34` | config network guard | when `self.config.network() != Network::MainnetBeta` holds; caller receives `rpc::unsupported_outcome()` | `self.config.network() != Network::MainnetBeta` | `crates/plugins/tx-submit/src/lib.rs:411` | input with `self.config.network() != Network::MainnetBeta` true | impure ; partial: helper network |
| `B35` | require_frozen guard | when `require_frozen` holds; caller receives `rpc::local_failure(TxSubmitError::ResendMismatch)` | `require_frozen` | `crates/plugins/tx-submit/src/lib.rs:414` | input with `require_frozen` true | pure |
| `B36` | frozen as_ref guard | when `self.frozen.as_ref() != Some(signed)` holds; caller receives `rpc::local_failure(TxSubmitError::ResendMismatch)` | `self.frozen.as_ref() != Some(signed)` | `crates/plugins/tx-submit/src/lib.rs:415` | input with `self.frozen.as_ref() != Some(signed)` true | impure ; partial: helper Some |
| `B37` | fallback branch | when no earlier guard holds; caller receives `rpc::local_failure(TxSubmitError::ResendMismatch)` | `!(require_frozen)` | `crates/plugins/tx-submit/src/lib.rs:418` | input that matches none of the earlier predicates | pure |
| `B38` | Some arm | value matches `Some(frozen) if frozen != signed`; caller receives `rpc::local_failure(TxSubmitError::ResendMismatch)` | `Some(frozen) if frozen != signed` | `crates/plugins/tx-submit/src/lib.rs:420` | a value like `Some(frozen) if frozen != signed` | state |
| `B39` | None arm | value matches `None`; arm yields `self.frozen = Some(signed.clone())` | `None` | `crates/plugins/tx-submit/src/lib.rs:423` | a value like `None` | state |
| `B40` | Some arm | value matches `Some(_)`; enters this arm and continues | `Some(_)` | `crates/plugins/tx-submit/src/lib.rs:424` | a value like `Some(_)` | state |
| `B55` | batch_slot get guard | when `batch_slot.get() == 0 \|\| blockhash_context_slot.get() == 0` holds; caller receives `PositionTaskResult::Failed(PositionFailure::new(PositionError::from_write( kamino_agent_data…` | `batch_slot.get() == 0 \|\| blockhash_context_slot.get() == 0` | `crates/plugins/tx-submit/src/position.rs:113` | input with `batch_slot.get() == 0 \|\| blockhash_context_slot.get() == 0` true | pure |
| `B56` | slot selection_review_slot guard | when `let Some(slot) = selection_review_slot && slot.get() == 0` holds; caller receives `PositionTaskResult::Failed(PositionFailure::new(PositionError::from_write( kamino_agent_data…` | `let Some(slot) = selection_review_slot             && slot.get() == 0` | `crates/plugins/tx-submit/src/position.rs:118` | input with `let Some(slot) = selection_review_slot && slot.get() == 0` true | impure ; partial: external read slot |
| `B66` | min_context_slot get guard | when `min_context_slot.get() == 0` holds; caller receives `PositionTaskResult::Failed(position_failure(TxSubmitError::InvalidRequest))` | `min_context_slot.get() == 0` | `crates/plugins/tx-submit/src/position.rs:235` | input with `min_context_slot.get() == 0` true | pure |
| `B86` | Completed arm | value matches `PositionTaskResult::Completed(floor)`; arm yields `floor` | `PositionTaskResult::Completed(floor)` | `crates/plugins/tx-submit/src/position.rs:430` | a value like `PositionTaskResult::Completed(floor)` | impure ; partial: helper latest_context_floor |
| `B87` | Failed arm | value matches `PositionTaskResult::Failed(failure)`; caller receives `PositionTaskResult::Failed(failure)` | `PositionTaskResult::Failed(failure)` | `crates/plugins/tx-submit/src/position.rs:431` | a value like `PositionTaskResult::Failed(failure)` | impure ; partial: helper latest_context_floor |
| `B88` | config network guard | when `self.config.network() != Network::MainnetBeta` holds; caller receives `rpc::unsupported_outcome()` | `self.config.network() != Network::MainnetBeta` | `crates/plugins/tx-submit/src/position.rs:442` | input with `self.config.network() != Network::MainnetBeta` true | impure ; partial: helper network |
| `B89` | None arm | value matches `None`; arm updates: self.frozen = Some(FrozenSubmission { signed: signed.clone(), resends: 0, }) | `None` | `crates/plugins/tx-submit/src/position.rs:446` | a value like `None` | state |
| `B90` | Some arm | value matches `Some(frozen) if frozen.signed != *signed`; caller receives `rpc::local_failure(TxSubmitError::ResendMismatch)` | `Some(frozen) if frozen.signed != *signed` | `crates/plugins/tx-submit/src/position.rs:452` | a value like `Some(frozen) if frozen.signed != *signed` | state |
| `B91` | Some arm | value matches `Some(frozen)`; arm updates: frozen.resends += 1 | `Some(frozen)` | `crates/plugins/tx-submit/src/position.rs:455` | a value like `Some(frozen)` | state |
| `B92` | frozen resends guard | when `frozen.resends >= MAX_RESENDS` holds; caller receives `rpc::local_failure(TxSubmitError::RetryLimitExceeded)` | `frozen.resends >= MAX_RESENDS` | `crates/plugins/tx-submit/src/position.rs:456` | input with `frozen.resends >= MAX_RESENDS` true | impure ; partial: external read MAX_RESENDS,frozen.resends |
| `B93` | config network guard | when `self.config.network() != Network::MainnetBeta` holds; caller receives `rpc::unsupported_outcome()` | `self.config.network() != Network::MainnetBeta` | `crates/plugins/tx-submit/src/position.rs:469` | input with `self.config.network() != Network::MainnetBeta` true | impure ; partial: helper network |
| `B94` | Some arm | value matches `Some(frozen) if frozen.signed == *signed`; arm updates: frozen.resends += 1 | `Some(frozen) if frozen.signed == *signed` | `crates/plugins/tx-submit/src/position.rs:473` | a value like `Some(frozen) if frozen.signed == *signed` | state |
| `B95` | frozen resends guard | when `frozen.resends >= MAX_RESENDS` holds; caller receives `rpc::local_failure(TxSubmitError::RetryLimitExceeded)` | `frozen.resends >= MAX_RESENDS` | `crates/plugins/tx-submit/src/position.rs:474` | input with `frozen.resends >= MAX_RESENDS` true | impure ; partial: external read MAX_RESENDS,frozen.resends |
| `B96` | default arm | value matches `_`; arm yields `return rpc::local_failure(TxSubmitError::ResendMismatch), } self.post_send(signed) }` | `_` | `crates/plugins/tx-submit/src/position.rs:479` | a value like `_` | state |
| `B99` | Finalized arm | value matches `SignatureStatus::Confirmed { .. } \| SignatureStatus::Finalized { .. }`; enters this arm and continues | `SignatureStatus::Confirmed { .. } \| SignatureStatus::Finalized { .. }` | `crates/plugins/tx-submit/src/position.rs:544` | a value like `SignatureStatus::Confirmed { .. } \| SignatureStatus::Finali…` | pure |
| `B100` | Failed arm | value matches `SignatureStatus::Failed { .. }`; arm yields `PositionStatus::Failed, SignatureStatus::Processed { .. } \| SignatureStatus::NotFound \| SignatureSt…` | `SignatureStatus::Failed { .. }` | `crates/plugins/tx-submit/src/position.rs:547` | a value like `SignatureStatus::Failed { .. }` | pure |
| `B101` | Unknown arm | value matches `SignatureStatus::Processed { .. } \| SignatureStatus::NotFound \| SignatureStatus::Unknown …`; arm yields `PositionStatus::Unknown, }` | `SignatureStatus::Processed { .. }         \| SignatureStatus::NotFound         \| SignatureStatus::Unknown { .. }` | `crates/plugins/tx-submit/src/position.rs:548` | a value like `SignatureStatus::Processed { .. } \| SignatureStatus::NotFou…` | pure |
| `B262` | Complete arm | value matches `Self::Complete`; arm yields `tx_submit_flow::State::Complete` | `Self::Complete` | `crates/plugins/tx-submit/src/task.rs:88` | a value like `Self::Complete` | state |
| `B263` | UnsupportedNetwork arm | value matches `Self::UnsupportedNetwork`; arm yields `tx_submit_flow::State::UnsupportedNetwork` | `Self::UnsupportedNetwork` | `crates/plugins/tx-submit/src/task.rs:89` | a value like `Self::UnsupportedNetwork` | state |
| `B264` | RateLimited arm | value matches `Self::RateLimited`; arm yields `tx_submit_flow::State::RateLimited` | `Self::RateLimited` | `crates/plugins/tx-submit/src/task.rs:90` | a value like `Self::RateLimited` | state |
| `B265` | ServerError arm | value matches `Self::ServerError`; arm yields `tx_submit_flow::State::ServerError` | `Self::ServerError` | `crates/plugins/tx-submit/src/task.rs:91` | a value like `Self::ServerError` | state |
| `B266` | TimedOut arm | value matches `Self::TimedOut`; arm yields `tx_submit_flow::State::TimedOut` | `Self::TimedOut` | `crates/plugins/tx-submit/src/task.rs:92` | a value like `Self::TimedOut` | state |
| `B267` | ConnectionFailed arm | value matches `Self::ConnectionFailed`; arm yields `tx_submit_flow::State::ConnectionFailed` | `Self::ConnectionFailed` | `crates/plugins/tx-submit/src/task.rs:93` | a value like `Self::ConnectionFailed` | state |
| `B268` | ConnectionReset arm | value matches `Self::ConnectionReset`; arm yields `tx_submit_flow::State::ConnectionReset` | `Self::ConnectionReset` | `crates/plugins/tx-submit/src/task.rs:94` | a value like `Self::ConnectionReset` | state |
| `B269` | Refused arm | value matches `Self::Refused`; arm yields `tx_submit_flow::State::Refused` | `Self::Refused` | `crates/plugins/tx-submit/src/task.rs:95` | a value like `Self::Refused` | state |
| `B270` | Malformed arm | value matches `Self::Malformed`; arm yields `tx_submit_flow::State::Malformed` | `Self::Malformed` | `crates/plugins/tx-submit/src/task.rs:96` | a value like `Self::Malformed` | state |
| `B271` | Failed arm | value matches `Self::Failed`; arm yields `tx_submit_flow::State::Failed, } }` | `Self::Failed` | `crates/plugins/tx-submit/src/task.rs:97` | a value like `Self::Failed` | state |
| `B272` | Complete arm | value matches `tx_submit_flow::State::Complete`; arm yields `Some(Self::Complete)` | `tx_submit_flow::State::Complete` | `crates/plugins/tx-submit/src/task.rs:103` | a value like `tx_submit_flow::State::Complete` | pure |
| `B273` | UnsupportedNetwork arm | value matches `tx_submit_flow::State::UnsupportedNetwork`; arm yields `Some(Self::UnsupportedNetwork)` | `tx_submit_flow::State::UnsupportedNetwork` | `crates/plugins/tx-submit/src/task.rs:104` | a value like `tx_submit_flow::State::UnsupportedNetwork` | pure |
| `B274` | RateLimited arm | value matches `tx_submit_flow::State::RateLimited`; arm yields `Some(Self::RateLimited)` | `tx_submit_flow::State::RateLimited` | `crates/plugins/tx-submit/src/task.rs:105` | a value like `tx_submit_flow::State::RateLimited` | pure |
| `B275` | ServerError arm | value matches `tx_submit_flow::State::ServerError`; arm yields `Some(Self::ServerError)` | `tx_submit_flow::State::ServerError` | `crates/plugins/tx-submit/src/task.rs:106` | a value like `tx_submit_flow::State::ServerError` | pure |
| `B276` | TimedOut arm | value matches `tx_submit_flow::State::TimedOut`; arm yields `Some(Self::TimedOut)` | `tx_submit_flow::State::TimedOut` | `crates/plugins/tx-submit/src/task.rs:107` | a value like `tx_submit_flow::State::TimedOut` | pure |
| `B277` | ConnectionFailed arm | value matches `tx_submit_flow::State::ConnectionFailed`; arm yields `Some(Self::ConnectionFailed)` | `tx_submit_flow::State::ConnectionFailed` | `crates/plugins/tx-submit/src/task.rs:108` | a value like `tx_submit_flow::State::ConnectionFailed` | pure |
| `B278` | ConnectionReset arm | value matches `tx_submit_flow::State::ConnectionReset`; arm yields `Some(Self::ConnectionReset)` | `tx_submit_flow::State::ConnectionReset` | `crates/plugins/tx-submit/src/task.rs:109` | a value like `tx_submit_flow::State::ConnectionReset` | pure |
| `B279` | Refused arm | value matches `tx_submit_flow::State::Refused`; arm yields `Some(Self::Refused)` | `tx_submit_flow::State::Refused` | `crates/plugins/tx-submit/src/task.rs:110` | a value like `tx_submit_flow::State::Refused` | pure |
| `B280` | Malformed arm | value matches `tx_submit_flow::State::Malformed`; arm yields `Some(Self::Malformed)` | `tx_submit_flow::State::Malformed` | `crates/plugins/tx-submit/src/task.rs:111` | a value like `tx_submit_flow::State::Malformed` | pure |
| `B281` | Failed arm | value matches `tx_submit_flow::State::Failed`; arm yields `Some(Self::Failed)` | `tx_submit_flow::State::Failed` | `crates/plugins/tx-submit/src/task.rs:112` | a value like `tx_submit_flow::State::Failed` | pure |
| `B282` | default arm | value matches `_`; arm yields `None, } } }` | `_` | `crates/plugins/tx-submit/src/task.rs:113` | a value like `_` | pure |
| `B283` | pattern arm | value matches `(Some(result), _)`; arm yields `Ok(result), (None, Some(error)) => Err(error), (None, None) => Err(TxSubmitError::MalformedResponse…` | `(Some(result), _)` | `crates/plugins/tx-submit/src/task.rs:131` | a value like `(Some(result), _)` | state |
| `B284` | pattern arm | value matches `(None, Some(error))`; arm yields `Err(error), (None, None) => Err(TxSubmitError::MalformedResponse), } }` | `(None, Some(error))` | `crates/plugins/tx-submit/src/task.rs:132` | a value like `(None, Some(error))` | state |
| `B285` | pattern arm | value matches `(None, None)`; arm yields `Err(TxSubmitError::MalformedResponse), } }` | `(None, None)` | `crates/plugins/tx-submit/src/task.rs:133` | a value like `(None, None)` | state |
| `B286` | pattern arm | value matches `(Some(result), _)`; arm yields `ProcessResult::Completed(result), (None, Some(error)) => error.into_process_result(), (None, None) …` | `(Some(result), _)` | `crates/plugins/tx-submit/src/task.rs:139` | a value like `(Some(result), _)` | state |
| `B287` | pattern arm | value matches `(None, Some(error))`; arm yields `error.into_process_result(), (None, None) => TxSubmitError::MalformedResponse.into_process_result()…` | `(None, Some(error))` | `crates/plugins/tx-submit/src/task.rs:140` | a value like `(None, Some(error))` | state |
| `B288` | pattern arm | value matches `(None, None)`; arm yields `TxSubmitError::MalformedResponse.into_process_result(), } } }` | `(None, None)` | `crates/plugins/tx-submit/src/task.rs:141` | a value like `(None, None)` | state |

## Selection paths

```mermaid
flowchart TD
  E0(["tx-submit::as_str"])
  P1{"Self::Processed<br/>crates/plugins/tx-submit/src/lib.rs:94"}
  B01["B01 Processed arm"]
  E0 --> P1
  P1 -- "yes" --> B01
  P2{"Self::Confirmed<br/>crates/plugins/tx-submit/src/lib.rs:95"}
  B02["B02 Confirmed arm"]
  E0 --> P2
  P2 -- "yes" --> B02
  P3{"Self::Finalized<br/>crates/plugins/tx-submit/src/lib.rs:96"}
  B03["B03 Finalized arm"]
  E0 --> P3
  P3 -- "yes" --> B03
  P4{"Self::UnsupportedNetwork<br/>crates/plugins/tx-submit/src/lib.rs:207"}
  B05["B05 UnsupportedNetwork arm"]
  E0 --> P4
  P4 -- "yes" --> B05
  P5{"Self::InvalidRequest<br/>crates/plugins/tx-submit/src/lib.rs:208"}
  B06["B06 InvalidRequest arm"]
  E0 --> P5
  P5 -- "yes" --> B06
  P6{"Self::Timeout<br/>crates/plugins/tx-submit/src/lib.rs:209"}
  B07["B07 Timeout arm"]
  E0 --> P6
  P6 -- "yes" --> B07
  P7{"Self::ConnectionFailed<br/>crates/plugins/tx-submit/src/lib.rs:210"}
  B08["B08 ConnectionFailed arm"]
  E0 --> P7
  P7 -- "yes" --> B08
  P8{"Self::ConnectionReset<br/>crates/plugins/tx-submit/src/lib.rs:211"}
  B09["B09 ConnectionReset arm"]
  E0 --> P8
  P8 -- "yes" --> B09
  P9{"Self::RateLimited<br/>crates/plugins/tx-submit/src/lib.rs:212"}
  B10["B10 RateLimited arm"]
  E0 --> P9
  P9 -- "yes" --> B10
  P10{"Self::ServerError<br/>crates/plugins/tx-submit/src/lib.rs:213"}
  B11["B11 ServerError arm"]
  E0 --> P10
  P10 -- "yes" --> B11
  P11{"Self::HttpRejected &#123; .. &#125;<br/>crates/plugins/tx-submit/src/lib.rs:214"}
  B12["B12 HttpRejected arm"]
  E0 --> P11
  P11 -- "yes" --> B12
  P12{"Self::JsonRpcError &#123; .. &#125;<br/>crates/plugins/tx-submit/src/lib.rs:215"}
  B13["B13 JsonRpcError arm"]
  E0 --> P12
  P12 -- "yes" --> B13
  P13{"Self::MalformedResponse<br/>crates/plugins/tx-submit/src/lib.rs:216"}
  B14["B14 MalformedResponse arm"]
  E0 --> P13
  P13 -- "yes" --> B14
  P14{"Self::BlockhashExpired<br/>crates/plugins/tx-submit/src/lib.rs:217"}
  B15["B15 BlockhashExpired arm"]
  E0 --> P14
  P14 -- "yes" --> B15
  P15{"Self::FeeUnavailable<br/>crates/plugins/tx-submit/src/lib.rs:218"}
  B16["B16 FeeUnavailable arm"]
  E0 --> P15
  P15 -- "yes" --> B16
  P16{"Self::FeeExceeded<br/>crates/plugins/tx-submit/src/lib.rs:219"}
  B17["B17 FeeExceeded arm"]
  E0 --> P16
  P16 -- "yes" --> B17
  P17{"Self::RentExceeded<br/>crates/plugins/tx-submit/src/lib.rs:220"}
  B18["B18 RentExceeded arm"]
  E0 --> P17
  P17 -- "yes" --> B18
  P18{"Self::ResendMismatch<br/>crates/plugins/tx-submit/src/lib.rs:221"}
  B19["B19 ResendMismatch arm"]
  E0 --> P18
  P18 -- "yes" --> B19
  P19{"Self::RetryLimitExceeded<br/>crates/plugins/tx-submit/src/lib.rs:222"}
  B20["B20 RetryLimitExceeded arm"]
  E0 --> P19
  P19 -- "yes" --> B20
  P20{"Self::SignatureMismatch<br/>crates/plugins/tx-submit/src/lib.rs:223"}
  B21["B21 SignatureMismatch arm"]
  E0 --> P20
  P20 -- "yes" --> B21
```

```mermaid
flowchart TD
  E0(["tx-submit::new"])
  P1{"rpc_url.is_empty() &#124;&#124; rpc_url.len() &gt; 2048 &#124;&#124; rpc_url.chars().any(char::is_whitespace) &#124;&#124; !(rpc_url.starts_with(&quot;http://&quot;) &#124;&#124; rpc_url.starts_with(&quot;https://&quot;))<br/>crates/plugins/tx-submit/src/lib.rs:152"}
  B04["B04 rpc_url is_empty guard"]
  E0 --> P1
  P1 -- "yes" --> B04
```

```mermaid
flowchart TD
  E0(["tx-submit::write_error_code"])
  P1{"Self::UnsupportedNetwork<br/>crates/plugins/tx-submit/src/lib.rs:229"}
  B22["B22 UnsupportedNetwork arm"]
  E0 --> P1
  P1 -- "yes" --> B22
  P2{"Self::BlockhashExpired<br/>crates/plugins/tx-submit/src/lib.rs:230"}
  B23["B23 BlockhashExpired arm"]
  E0 --> P2
  P2 -- "yes" --> B23
  P3{"Self::SignatureMismatch<br/>crates/plugins/tx-submit/src/lib.rs:231"}
  B24["B24 SignatureMismatch arm"]
  E0 --> P3
  P3 -- "yes" --> B24
  P4{"Self::InvalidRequest &#124; Self::ResendMismatch &#124; Self::FeeUnavailable<br/>crates/plugins/tx-submit/src/lib.rs:232"}
  B25["B25 FeeUnavailable arm"]
  E0 --> P4
  P4 -- "yes" --> B25
  P5{"Self::FeeExceeded &#124; Self::RentExceeded<br/>crates/plugins/tx-submit/src/lib.rs:235"}
  B26["B26 RentExceeded arm"]
  E0 --> P5
  P5 -- "yes" --> B26
  P6{"Self::RetryLimitExceeded<br/>crates/plugins/tx-submit/src/lib.rs:236"}
  B27["B27 RetryLimitExceeded arm"]
  E0 --> P6
  P6 -- "yes" --> B27
  P7{"Self::Timeout &#124; Self::ConnectionFailed &#124; Self::ConnectionReset &#124; Self::RateLimited &#124; Self::ServerError &#124; Self::HttpRejected &#123; .. &#125; &#124; Self::JsonRpcError &#123; .. &#125; &#124; Self::MalformedResponse<br/>crates/plugins/tx-submit/src/lib.rs:237"}
  B28["B28 MalformedResponse arm"]
  E0 --> P7
  P7 -- "yes" --> B28
```

```mermaid
flowchart TD
  E0(["tx-submit::into_process_result"])
  P1{"Self::UnsupportedNetwork<br/>crates/plugins/tx-submit/src/lib.rs:250"}
  B29["B29 UnsupportedNetwork arm"]
  E0 --> P1
  P1 -- "yes" --> B29
  P2{"Self::Timeout<br/>crates/plugins/tx-submit/src/lib.rs:251"}
  B30["B30 Timeout arm"]
  E0 --> P2
  P2 -- "yes" --> B30
  P3{"Self::InvalidRequest &#124; Self::ResendMismatch &#124; Self::FeeExceeded &#124; Self::RentExceeded &#124; Self::RetryLimitExceeded<br/>crates/plugins/tx-submit/src/lib.rs:252"}
  B31["B31 RetryLimitExceeded arm"]
  E0 --> P3
  P3 -- "yes" --> B31
  P4{"_<br/>crates/plugins/tx-submit/src/lib.rs:257"}
  B32["B32 default arm"]
  E0 --> P4
  P4 -- "yes" --> B32
  P5{"(Some(result), _)<br/>crates/plugins/tx-submit/src/task.rs:139"}
  B286["B286 pattern arm"]
  E0 --> P5
  P5 -- "yes" --> B286
  P6{"(None, Some(error))<br/>crates/plugins/tx-submit/src/task.rs:140"}
  B287["B287 pattern arm"]
  E0 --> P6
  P6 -- "yes" --> B287
  P7{"(None, None)<br/>crates/plugins/tx-submit/src/task.rs:141"}
  B288["B288 pattern arm"]
  E0 --> P7
  P7 -- "yes" --> B288
```

```mermaid
flowchart TD
  E0(["tx-submit::send_internal"])
  P1{"self.config.network() != Network::MainnetBeta<br/>crates/plugins/tx-submit/src/lib.rs:411"}
  B34["B34 config network guard"]
  E0 --> P1
  P1 -- "yes" --> B34
  P2{"require_frozen<br/>crates/plugins/tx-submit/src/lib.rs:414"}
  B35["B35 require_frozen guard"]
  E0 --> P2
  P2 -- "yes" --> B35
  P3{"self.frozen.as_ref() != Some(signed)<br/>crates/plugins/tx-submit/src/lib.rs:415"}
  B36["B36 frozen as_ref guard"]
  E0 --> P3
  P3 -- "yes" --> B36
  P4{"!(require_frozen)<br/>crates/plugins/tx-submit/src/lib.rs:418"}
  B37["B37 fallback branch"]
  E0 --> P4
  P4 -- "yes" --> B37
  P5{"Some(frozen) if frozen != signed<br/>crates/plugins/tx-submit/src/lib.rs:420"}
  B38["B38 Some arm"]
  E0 --> P5
  P5 -- "yes" --> B38
  P6{"None<br/>crates/plugins/tx-submit/src/lib.rs:423"}
  B39["B39 None arm"]
  E0 --> P6
  P6 -- "yes" --> B39
  P7{"Some(_)<br/>crates/plugins/tx-submit/src/lib.rs:424"}
  B40["B40 Some arm"]
  E0 --> P7
  P7 -- "yes" --> B40
```

```mermaid
flowchart TD
  E0(["tx-submit::latest_context_floor"])
  P1{"batch_slot.get() == 0 &#124;&#124; blockhash_context_slot.get() == 0<br/>crates/plugins/tx-submit/src/position.rs:113"}
  B55["B55 batch_slot get guard"]
  E0 --> P1
  P1 -- "yes" --> B55
  P2{"let Some(slot) = selection_review_slot &amp;&amp; slot.get() == 0<br/>crates/plugins/tx-submit/src/position.rs:118"}
  B56["B56 slot selection_review_slot guard"]
  E0 --> P2
  P2 -- "yes" --> B56
```

```mermaid
flowchart TD
  E0(["tx-submit::quote_position_fee_at"])
  P1{"min_context_slot.get() == 0<br/>crates/plugins/tx-submit/src/position.rs:235"}
  B66["B66 min_context_slot get guard"]
  E0 --> P1
  P1 -- "yes" --> B66
```

```mermaid
flowchart TD
  E0(["tx-submit::simulate_position_transaction_with_context"])
  P1{"PositionTaskResult::Completed(floor)<br/>crates/plugins/tx-submit/src/position.rs:430"}
  B86["B86 Completed arm"]
  E0 --> P1
  P1 -- "yes" --> B86
  P2{"PositionTaskResult::Failed(failure)<br/>crates/plugins/tx-submit/src/position.rs:431"}
  B87["B87 Failed arm"]
  E0 --> P2
  P2 -- "yes" --> B87
```

```mermaid
flowchart TD
  E0(["tx-submit::send_frozen_transaction"])
  P1{"self.config.network() != Network::MainnetBeta<br/>crates/plugins/tx-submit/src/position.rs:442"}
  B88["B88 config network guard"]
  E0 --> P1
  P1 -- "yes" --> B88
  P2{"None<br/>crates/plugins/tx-submit/src/position.rs:446"}
  B89["B89 None arm"]
  E0 --> P2
  P2 -- "yes" --> B89
  P3{"Some(frozen) if frozen.signed != *signed<br/>crates/plugins/tx-submit/src/position.rs:452"}
  B90["B90 Some arm"]
  E0 --> P3
  P3 -- "yes" --> B90
  P4{"Some(frozen)<br/>crates/plugins/tx-submit/src/position.rs:455"}
  B91["B91 Some arm"]
  E0 --> P4
  P4 -- "yes" --> B91
  P5{"frozen.resends &gt;= MAX_RESENDS<br/>crates/plugins/tx-submit/src/position.rs:456"}
  B92["B92 frozen resends guard"]
  E0 --> P5
  P5 -- "yes" --> B92
```

```mermaid
flowchart TD
  E0(["tx-submit::resend_frozen_transaction"])
  P1{"self.config.network() != Network::MainnetBeta<br/>crates/plugins/tx-submit/src/position.rs:469"}
  B93["B93 config network guard"]
  E0 --> P1
  P1 -- "yes" --> B93
  P2{"Some(frozen) if frozen.signed == *signed<br/>crates/plugins/tx-submit/src/position.rs:473"}
  B94["B94 Some arm"]
  E0 --> P2
  P2 -- "yes" --> B94
  P3{"frozen.resends &gt;= MAX_RESENDS<br/>crates/plugins/tx-submit/src/position.rs:474"}
  B95["B95 frozen resends guard"]
  E0 --> P3
  P3 -- "yes" --> B95
  P4{"_<br/>crates/plugins/tx-submit/src/position.rs:479"}
  B96["B96 default arm"]
  E0 --> P4
  P4 -- "yes" --> B96
```

```mermaid
flowchart TD
  E0(["tx-submit::classify_position_status"])
  P1{"SignatureStatus::Confirmed &#123; .. &#125; &#124; SignatureStatus::Finalized &#123; .. &#125;<br/>crates/plugins/tx-submit/src/position.rs:544"}
  B99["B99 Finalized arm"]
  E0 --> P1
  P1 -- "yes" --> B99
  P2{"SignatureStatus::Failed &#123; .. &#125;<br/>crates/plugins/tx-submit/src/position.rs:547"}
  B100["B100 Failed arm"]
  E0 --> P2
  P2 -- "yes" --> B100
  P3{"SignatureStatus::Processed &#123; .. &#125; &#124; SignatureStatus::NotFound &#124; SignatureStatus::Unknown &#123; .. &#125;<br/>crates/plugins/tx-submit/src/position.rs:548"}
  B101["B101 Unknown arm"]
  E0 --> P3
  P3 -- "yes" --> B101
```

```mermaid
flowchart TD
  E0(["tx-submit::terminal_state"])
  P1{"Self::Complete<br/>crates/plugins/tx-submit/src/task.rs:88"}
  B262["B262 Complete arm"]
  E0 --> P1
  P1 -- "yes" --> B262
  P2{"Self::UnsupportedNetwork<br/>crates/plugins/tx-submit/src/task.rs:89"}
  B263["B263 UnsupportedNetwork arm"]
  E0 --> P2
  P2 -- "yes" --> B263
  P3{"Self::RateLimited<br/>crates/plugins/tx-submit/src/task.rs:90"}
  B264["B264 RateLimited arm"]
  E0 --> P3
  P3 -- "yes" --> B264
  P4{"Self::ServerError<br/>crates/plugins/tx-submit/src/task.rs:91"}
  B265["B265 ServerError arm"]
  E0 --> P4
  P4 -- "yes" --> B265
  P5{"Self::TimedOut<br/>crates/plugins/tx-submit/src/task.rs:92"}
  B266["B266 TimedOut arm"]
  E0 --> P5
  P5 -- "yes" --> B266
  P6{"Self::ConnectionFailed<br/>crates/plugins/tx-submit/src/task.rs:93"}
  B267["B267 ConnectionFailed arm"]
  E0 --> P6
  P6 -- "yes" --> B267
  P7{"Self::ConnectionReset<br/>crates/plugins/tx-submit/src/task.rs:94"}
  B268["B268 ConnectionReset arm"]
  E0 --> P7
  P7 -- "yes" --> B268
  P8{"Self::Refused<br/>crates/plugins/tx-submit/src/task.rs:95"}
  B269["B269 Refused arm"]
  E0 --> P8
  P8 -- "yes" --> B269
  P9{"Self::Malformed<br/>crates/plugins/tx-submit/src/task.rs:96"}
  B270["B270 Malformed arm"]
  E0 --> P9
  P9 -- "yes" --> B270
  P10{"Self::Failed<br/>crates/plugins/tx-submit/src/task.rs:97"}
  B271["B271 Failed arm"]
  E0 --> P10
  P10 -- "yes" --> B271
```

```mermaid
flowchart TD
  E0(["tx-submit::from_terminal"])
  P1{"tx_submit_flow::State::Complete<br/>crates/plugins/tx-submit/src/task.rs:103"}
  B272["B272 Complete arm"]
  E0 --> P1
  P1 -- "yes" --> B272
  P2{"tx_submit_flow::State::UnsupportedNetwork<br/>crates/plugins/tx-submit/src/task.rs:104"}
  B273["B273 UnsupportedNetwork arm"]
  E0 --> P2
  P2 -- "yes" --> B273
  P3{"tx_submit_flow::State::RateLimited<br/>crates/plugins/tx-submit/src/task.rs:105"}
  B274["B274 RateLimited arm"]
  E0 --> P3
  P3 -- "yes" --> B274
  P4{"tx_submit_flow::State::ServerError<br/>crates/plugins/tx-submit/src/task.rs:106"}
  B275["B275 ServerError arm"]
  E0 --> P4
  P4 -- "yes" --> B275
  P5{"tx_submit_flow::State::TimedOut<br/>crates/plugins/tx-submit/src/task.rs:107"}
  B276["B276 TimedOut arm"]
  E0 --> P5
  P5 -- "yes" --> B276
  P6{"tx_submit_flow::State::ConnectionFailed<br/>crates/plugins/tx-submit/src/task.rs:108"}
  B277["B277 ConnectionFailed arm"]
  E0 --> P6
  P6 -- "yes" --> B277
  P7{"tx_submit_flow::State::ConnectionReset<br/>crates/plugins/tx-submit/src/task.rs:109"}
  B278["B278 ConnectionReset arm"]
  E0 --> P7
  P7 -- "yes" --> B278
  P8{"tx_submit_flow::State::Refused<br/>crates/plugins/tx-submit/src/task.rs:110"}
  B279["B279 Refused arm"]
  E0 --> P8
  P8 -- "yes" --> B279
  P9{"tx_submit_flow::State::Malformed<br/>crates/plugins/tx-submit/src/task.rs:111"}
  B280["B280 Malformed arm"]
  E0 --> P9
  P9 -- "yes" --> B280
  P10{"tx_submit_flow::State::Failed<br/>crates/plugins/tx-submit/src/task.rs:112"}
  B281["B281 Failed arm"]
  E0 --> P10
  P10 -- "yes" --> B281
  P11{"_<br/>crates/plugins/tx-submit/src/task.rs:113"}
  B282["B282 default arm"]
  E0 --> P11
  P11 -- "yes" --> B282
```

```mermaid
flowchart TD
  E0(["tx-submit::into_result"])
  P1{"(Some(result), _)<br/>crates/plugins/tx-submit/src/task.rs:131"}
  B283["B283 pattern arm"]
  E0 --> P1
  P1 -- "yes" --> B283
  P2{"(None, Some(error))<br/>crates/plugins/tx-submit/src/task.rs:132"}
  B284["B284 pattern arm"]
  E0 --> P2
  P2 -- "yes" --> B284
  P3{"(None, None)<br/>crates/plugins/tx-submit/src/task.rs:133"}
  B285["B285 pattern arm"]
  E0 --> P3
  P3 -- "yes" --> B285
```

<!-- retired: B33, B41, B42, B43, B44, B45, B46, B47, B48, B49, B50, B51, B52, B53, B54, B57, B58, B59, B60, B61, B62, B63, B64, B65, B67, B68, B69, B70, B71, B72, B73, B74, B75, B76, B77, B78, B79, B80, B81, B82, B83, B84, B85, B97, B98, B102, B103, B104, B105, B106, B107, B108, B109, B110, B111, B112, B113, B114, B115, B116, B117, B118, B119, B120, B121, B122, B123, B124, B125, B126, B127, B128, B129, B130, B131, B132, B133, B134, B135, B136, B137, B138, B139, B140, B141, B142, B143, B144, B145, B146, B147, B148, B149, B150, B151, B152, B153, B154, B155, B156, B157, B158, B159, B160, B161, B162, B163, B164, B165, B166, B167, B168, B169, B170, B171, B172, B173, B174, B175, B176, B177, B178, B179, B180, B181, B182, B183, B184, B185, B186, B187, B188, B189, B190, B191, B192, B193, B194, B195, B196, B197, B198, B199, B200, B201, B202, B203, B204, B205, B206, B207, B208, B209, B210, B211, B212, B213, B214, B215, B216, B217, B218, B219, B220, B221, B222, B223, B224, B225, B226, B227, B228, B229, B230, B231, B232, B233, B234, B235, B236, B237, B238, B239, B240, B241, B242, B243, B244, B245, B246, B247, B248, B249, B250, B251, B252, B253, B254, B255, B256, B257, B258, B259, B260, B261, B289, B290, B291, B292, B293, B294, B295 -->

<!-- branch-map: {"version":1,"mode":"f5e0c87f4c5176bf2c0d1e77","ignored":["01f3aeda09e5a65cac6ac26e","026879277163c719292c5589","0377320d10d98409e69d860c","03cfc1b84b9d675311f248ee","03df196299487503aebe6e37","040180d10fbdba5c8cc267f7","05a56a8864a973c54d118b4f","086605258109ac31dbb7b3af","08930f660572d3939b7a9583","0d477afde17543d6d064fdc7","0dafbc90910a8d1805265beb","0ede4abaf19369f3a6116290","14ab9f012ed292f5ca6cb0f5","14e89eed9f05deba4440c58e","1527049fb62886d1af04ec28","152f3bc84484df94e333e48c","159cb70878468ce5598d4175","18ba3a68cfed9ce1d4c27b61","1a7a2cf29973479bbe7e2a8a","1ba6d1fd386739b6f7029bfa","1ea440bbe1c8088b3d8be52c","1fba07ccca32d6ccec5a0ca8","20ef35c2000012d3bd700746","2398d059982032b1e69686a5","23f1c7e25e4b53c225b9da20","2460b449ab9c3c647a4f31f2","2737b5da056b7514137215d7","27956647f1a792135a409756","295e10d6708731d9ffe3a731","29cdb8873cf73c8827ab27ec","2a27a0baa89846756b61c520","2ca692865d017389f4be8e31","2d6d1405176b616bd5b15807","2fa170494c2f8e7f650e3179","315056a23a5b29966508e46d","351c430b7fe7414e05b9c4c4","3839a2b6594f8bdae561c9ea","3a2d45bcc8c3f0f4b4e7ea6f","3ae7b1e0556cb886ccf7b8e1","3b84cef80ad352c2e558e77f","3b9cc6efa1d04e7b309be05c","3c76e3e0d3b3fef79b52a28a","3c773cb809dd227a09fa1b0d","3d3ce362fb8059e243ffa0ff","3e9f69bc388695de0f6b9dd9","3ec7647bba52c330c7a26d46","3eecbe0feb3e8db0a8d9226e","405690cbdfc5dc959b624f9d","41b06d9ac55634a80caf630f","42f2ad57a5143552a5238090","431d40ccf0b84053c68e4daf","437359aa4ca3e80720a2a0f5","458f00c9c41540768ec4f23c","462a27fc1229d6adbf1795f0","47c338fb36425ceaf378e437","47e8330fdd79f68f175259f6","488fe2a495cfe0dc9d9f247c","48b6673bf08db3e0534ac2b9","4968f72240d87c6814c80b59","4a230ef21771e30cdb68db78","4ac56ab851ae1291a8e3d354","4e0234c8567f47ba65948745","4fc1e98658fd6d4b5230f343","4ff3dfc9d2488c603e94a1ed","4ffa4623dccba0b487f940b1","51b3c5db8e18e11ddec35208","5276bfb06edb9fe6123d4b0d","530746b0694b9806f24c0c84","535d7c8e5f3fec94893bc487","571763938d3cbe886b27872c","572e9fdbcc1f19847ad8b92a","585d293a056b088f9161886a","58f18a40038b5736bea63057","58fd3f9768e72a1893f50bc5","5d4a1a766909947aa6c087f3","5e9e80f4c51cc17ea0cc8f84","607128f1a1f53b4f10e4d490","60d19f3270b5bdcdd5f19b3b","632b274c3f3facac4bd54282","6355b949cb1d9539d20e5ba6","65844bfc9aa14e15f8879f55","6701a66530e48399dfddbcba","6cce1509febbcf07886cdfb7","6d91d151f83738a79e69adc8","6dfa27dae133ac1dfa4f6beb","6ec2b22b2ed9858f393ff8ee","6f881b94499e8fd31c913f38","71b570ba719327fa56dfbfc9","739780f15614e3c32a104991","73ce269e7b1b1d501b659d5c","742611bd34ec047b7d98caa2","7593760662ab7aef9093f4f4","78b81ad00c658641995e7dda","7a2e353dcc513ee5aea8b22f","7a957d0a66545e7cf7ee39ae","7bc6f04542b7a2e1a53c70e9","7c9a1fcbf97ed3247a5c39b3","7d55ce104c4e0d4d3653b99f","7d79a79827caa6c72f4aafb7","7eca60c440d0cdf89cba58b6","7fe6b7f455872abb8d2157f7","7fefcdfcbf3d23872c4e9b9a","840d7d3fb79c7a18439b62db","84c9d602a6403100f4d95e71","851cdd2b13007808778c33e2","855bf91601837919d5f814a4","8765e0d61514bc10f9323777","891a5313f6df539e64465748","8a25ed8c2412230db48c83b5","8a586bb348c3184c3e61aa1a","8c9648e90ae60e2f3aea142b","8f298ba2372dfb6ab923b932","910a1e29a60f2058199912ef","91d17d7d2e5a1a61d75f364d","9287617ddfcca098bfc9a787","9300100093c238be7f11449d","935ddbcdc50cefc17abf772c","94551b19b00d599ed9375dba","966c00fd169b343f5b18a877","96cd32d9ee1d51f022933795","97b2354cfc89c69415990135","9963c75aabfd502cd2aba47d","9edca7c5e69c6d2a7cd0f9e3","a07d900b682fa5390825bcd0","a22bd72c6eb547439154b66c","a365d5ff82cb980c122004d7","a3927c55f2ac4e9fa355dfb7","a3a6618403929952dcd6e565","a51a0144f3b70ca12652646b","a52cce881999e6ad5b060fb0","a606c268ab35cfdd087edbef","a6d949dbb2b4f08cf78b3ef5","a80c0c9c2a01889192ca3a53","a849fdeaef87d6d317b2e253","aa5f25784efaf4c4fbd0a9dc","ac3b0b5665ae16a40d4ff101","ac6f08f5f7ce85ca584087c1","ad0c97bfeadf9b03560f2ce0","ae3564474c49f770c4db400c","ae365a616049382e874e13d2","ae50b5efab60cd41e343fbe6","aea817c7c76169365c1c61f4","af140712980b78d38f20215b","b2919cb7b092752515a57877","b3e1efd27cf06e0e0fef176d","b42062ff6cb830f51ae12207","b44c1003e6e1750d6fb4fa8b","b5ac0249d55b1315eb740218","b6f8dc1705cb5f676b056958","b818d137b1351ecd69f01ecc","b9472097cf49390d4c620689","ba31a0aad99b457218eb26d6","bb401d60640141fe6a9efd0f","bc9fdc9d8b7a877594201741","bca0ccd8cf93d07dd9a810cd","bd2f6f0f40d3699c1c2c277e","bf0534df416cb4e72a54a650","c0f3623625c6daae871c1202","c17b8e0e05a4b03882416461","c584e852cc2a886c39f722be","c6a89609c9a7a93e319b0658","c6bb764968833de3f5b97762","c7a2ef52c746ca690ef5174f","c7af00e976047f97adf44fcd","c80f37ce19e019558e3c671e","c91e62b784063f3dd2386c13","cbe653468aac0bb23534e093","ce1a5173f058c9589b44097e","cf48597abe0a1a11406a9aa0","cf5916dd6765337cd72a70c9","d016e86423494dddbb4d1786","d0c49f5a3982452119e51fec","d2a0cb0967db1d92e4ef7a99","d2b1b1aecdce19cc7f35e968","d2dd21827ace968195fc029a","d43863a65cd3c95d7c164b76","d6bffd662006fe7c140156d8","d6c3fa0375aa8952ce63b539","d6d5af7222539e28ac6f878e","d723138e6ad5892714f6ab36","d8300cbae31a360958ad1cdd","d8fd2da3b4303994e4f52b62","dacab144f78b2454efa0fd22","db28363b2f75de09568a9a89","de34ed219d62d504dcfdcf57","dff12ba8b693c6a3523fa865","e0d05d093866256bbc83b810","e1481363d2238b24494e1a1b","e252e9ff200791cd5af96c42","e7fe768a4989a83e04e2655b","e8c3cdd8cd33f0328d1e6518","e94173644b6674dfd0293ac0","ea214c87eb13fd3ddcf035ff","ee129fd94e1c1ab6e8b9b003","eecc5bc44e1d48f77c9b239d","ef3396ad7abfa5276f335f94","ef5ebaf1964c18de7acfa5f0","f0a8526129fce7b209700970","f0b0b47b8c18f1a0e0064f75","f2bddc3df847336947a83750","f2da7edf3ee3a6942ba9d1e3","f2eacb22d9baa9de645d9b48","f2f62f5e63b81a3f4aa1fa2c","f72837f6114cd51ee648dda0","f8147b0a1952e1cf9160d157","f8c81fbe794caa5102eed00a","f8d0f31cafe78c641b6aca72","f935f0ce128a19ebb2d76477","fd1710bad9751b262727400b","fddc28d8345a760a37133269","fe09a8fef5bdcc1c7dd03986","ff31c7d2aae0f978b44dd62e"],"rows":{"B01":["05784d600614bce81f1fccfc","edec8bd1c6b5eb3cabc88074"],"B02":["05784d600614bce81f1fccfc","c25154b6f60aacffe479d934"],"B03":["05784d600614bce81f1fccfc","7e9010651dd0017cf6c32931"],"B04":["5b23e556f034169b4123af75","a7fe7c0828fa933cc43b9978"],"B05":["a8969ca7be0bac080b173738","07afe2900a441b9c3a71e91e"],"B06":["a8969ca7be0bac080b173738","4e868ae79e4dfaa7056c5ee9"],"B07":["a8969ca7be0bac080b173738","cc56d3777b68c8b453211a86"],"B08":["a8969ca7be0bac080b173738","b8e6fcaddf883a5ba12f5945"],"B09":["a8969ca7be0bac080b173738","3b2d1bd3a6a978992c26a09d"],"B10":["a8969ca7be0bac080b173738","f8e852b6d2a50d892bd5c0ed"],"B11":["a8969ca7be0bac080b173738","33f2794b311883581803e67b"],"B12":["a8969ca7be0bac080b173738","1fb506e3cec2e09604a5e740"],"B13":["a8969ca7be0bac080b173738","980ea144b64f3edad8ed2ccb"],"B14":["a8969ca7be0bac080b173738","1cd6656df472cae37f7bfd09"],"B15":["a8969ca7be0bac080b173738","de260b088b38aa44b6b21631"],"B16":["a8969ca7be0bac080b173738","ea7cac672f1e8562e3904730"],"B17":["a8969ca7be0bac080b173738","8af3639b647e43db989ff39c"],"B18":["a8969ca7be0bac080b173738","e4e468dacf1f05fbcd849001"],"B19":["a8969ca7be0bac080b173738","d06d6d1e2f8c9e5beb0443bb"],"B20":["a8969ca7be0bac080b173738","7dca5d6747d2131ab118e970"],"B21":["a8969ca7be0bac080b173738","df8e1ce9897f32ce867c2f3b"],"B22":["cc7094b051e6114e65fb1b68","f71b42896294e4c851172f98"],"B23":["cc7094b051e6114e65fb1b68","28d01c92b7d7595ad4f97dc5"],"B24":["cc7094b051e6114e65fb1b68","e26724d1231b3818032d3dcc"],"B25":["cc7094b051e6114e65fb1b68","b1da760d5f0601e5572ac4a1"],"B26":["cc7094b051e6114e65fb1b68","713660b367bddfe8a63d6466"],"B27":["cc7094b051e6114e65fb1b68","d90a57acbd68e347eaa33887"],"B28":["cc7094b051e6114e65fb1b68","640d21938483c52c3720b1bb"],"B29":["9ca4e7c447fa68e4f9d2d850","27e4f52a8bfd9014d3349097"],"B30":["9ca4e7c447fa68e4f9d2d850","4c1f0c146c1cae1955526687"],"B31":["9ca4e7c447fa68e4f9d2d850","79b8c1a0f932a88ac677cafc"],"B32":["9ca4e7c447fa68e4f9d2d850","931bb5eaf7c7c4d2581254de"],"B34":["ac6d7e070d759bdfda157d26","94db6f80ba178f4b540f5ac3"],"B35":["ac6d7e070d759bdfda157d26","25b6e09cedd0be2ba2b6503a"],"B36":["ac6d7e070d759bdfda157d26","d0010a21b1d8f441e09ab20a"],"B37":["723dfd37c6ac29aa04bf0ded","556f2d493fb88ccd1590dce0"],"B38":["b7a75b7d770ff9d5fa05a2c6","4b479759aca6ddc7a0ccb670"],"B39":["b7a75b7d770ff9d5fa05a2c6","291da318e8408eb7f2c5b705"],"B40":["b7a75b7d770ff9d5fa05a2c6","fd09a969366a05c367476c12"],"B55":["f463c1e4fdd9824f7d0c046b","965b5a4a2e2c2b7f6a5b6a68"],"B56":["f463c1e4fdd9824f7d0c046b","949a2ef3d3577fb8e0c0fea5"],"B66":["baa015ff37df6985cacbd309","90af6c058a0c6fc5666d9019"],"B86":["afe7be454d6af7de1d093593","45d4ecac8038924b5f392afe"],"B87":["afe7be454d6af7de1d093593","ee34c29ae293f15f26dea99a"],"B88":["17545da399c4905719e7ccb3","94db6f80ba178f4b540f5ac3"],"B89":["9658284a6fe8cce1e7fefdb4","ab66214a3aee3442aaaf8cb4"],"B90":["9658284a6fe8cce1e7fefdb4","5666e247e0ec61cc1b7545b3"],"B91":["9658284a6fe8cce1e7fefdb4","c37afe14bb9f0d0afe9f10fa"],"B92":["17545da399c4905719e7ccb3","3e41d20bf9ec5e247d889800"],"B93":["91bae9c777d5805a64371fe5","94db6f80ba178f4b540f5ac3"],"B94":["1c16bb281971fe82eee554fa","cd1f5c9ef5b91d05dad7d246"],"B95":["91bae9c777d5805a64371fe5","80c3232ece3d2afcc5df641f"],"B96":["1c16bb281971fe82eee554fa","5a28e890c64f879315e6ef7f"],"B99":["f2684862da57f138c04a44b1","ed91b51a4924af9b69f789d6"],"B100":["f2684862da57f138c04a44b1","f83567a2740dc44325fedf25"],"B101":["f2684862da57f138c04a44b1","7bef2effdffff3a6c720838f"],"B262":["11b7f154b5c81a3a5e9a404c","62c2ddcdbc703cd0c9682cae"],"B263":["11b7f154b5c81a3a5e9a404c","106ec3722c7e14b99319d530"],"B264":["11b7f154b5c81a3a5e9a404c","42a5a827ad0d87b16b0dd0f2"],"B265":["11b7f154b5c81a3a5e9a404c","917a8aaa392c638dac2d1f48"],"B266":["11b7f154b5c81a3a5e9a404c","4645ac3f3a75c1c480466bcd"],"B267":["11b7f154b5c81a3a5e9a404c","16ae6e9a02976d41a21869a9"],"B268":["11b7f154b5c81a3a5e9a404c","8673d2b6f14d8801a52d60cb"],"B269":["11b7f154b5c81a3a5e9a404c","fefccd971b53c5ebbf6738cc"],"B270":["11b7f154b5c81a3a5e9a404c","46e377e706fe6eb617fafab1"],"B271":["11b7f154b5c81a3a5e9a404c","59905eed335bd4a1c3760f6d"],"B272":["2adf874d23e78d4aab3590a2","ce3307395593e7c9e6ef2900"],"B273":["2adf874d23e78d4aab3590a2","475b487865940d1d8089a0a1"],"B274":["2adf874d23e78d4aab3590a2","e1c429ced60811fc946d7125"],"B275":["2adf874d23e78d4aab3590a2","25b6a3f5e52616f7c7319ad7"],"B276":["2adf874d23e78d4aab3590a2","5898373d74a238870502a8f9"],"B277":["2adf874d23e78d4aab3590a2","6393ba94f155e8ecfdb90d3a"],"B278":["2adf874d23e78d4aab3590a2","79c7d40f09767cb1d344b896"],"B279":["2adf874d23e78d4aab3590a2","4075d19c16a09a772c1df7b2"],"B280":["2adf874d23e78d4aab3590a2","f718332509c10a8be8c7be38"],"B281":["2adf874d23e78d4aab3590a2","e8ee25231e7a344c192eacaa"],"B282":["2adf874d23e78d4aab3590a2","dc458306d4ed347138320650"],"B283":["419959e38a05d21dff2c7ba8","0d9260c175df7f5f059f1694"],"B284":["419959e38a05d21dff2c7ba8","d221864a22cada9b7de61a46"],"B285":["419959e38a05d21dff2c7ba8","b216893a99242001c9d070be"],"B286":["70427f0830f4fff77fd87704","9552791b2b935e135b73008e"],"B287":["70427f0830f4fff77fd87704","80559d96b11e7655f0352baf"],"B288":["70427f0830f4fff77fd87704","a26fca25e241302c9b0c9e97"]}} -->
<!-- generated: 3cbaca444ece0ea7c6f96d0691fc12ff3de83b0b @ 2026-12-26 -->
<!-- study:end -->
