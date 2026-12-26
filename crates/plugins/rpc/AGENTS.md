# rpc

`kamino-agent-plugin-rpc` is the generic JSON-RPC and single-endpoint position read plugin: URL validation, bounded HTTP/timeout, base64 encode/decode, JSON-RPC error/HTTP classification and retry stop reasons, KLend account scan (getProgramAccounts + context slot) and single-batch `getMultipleAccounts`, and the `rpc_exchange_flow` task state machine. Depends only on `kernel` and `data`.

## Entries and contracts

- Public: `RpcTask`, `PositionReadEndpoint::parse`, `PositionReadTask`/`PositionBatchTask`, `rpc_exchange_flow` (`src/task.rs`, `machine!`).
- Endpoint rules: accept only http(s), valid host/port, no fragment/embedded credentials/backslash/control characters; only `mainnet-beta` supported; timeout/retry/backoff is scheduled by Host outside the state machine, and plugins return only classification and results.
- Tables retain task classification, exchange main flow, and position read parse/run/scan/batch; deep helpers such as base64/JSON tokenizers have been pruned.

<!-- study:begin -->

## Branches

| id | branch | behaviour (observable) | trigger (citation) | site | example | notes |
| --- | --- | --- | --- | --- | --- | --- |
| `B01` | Ok arm | value matches `Ok(body)`; arm yields `body` | `Ok(body)` | `crates/plugins/rpc/src/exchange.rs:60` | a value like `Ok(body)` | impure ; partial: helper encode_request |
| `B02` | Err arm | value matches `Err(stop)`; arm updates: state = transition(state, rpc_exchange_flow::Event::Send) | `Err(stop)` | `crates/plugins/rpc/src/exchange.rs:61` | a value like `Err(stop)` | impure ; partial: helper encode_request |
| `B03` | stop StopReason guard | when `stop == StopReason::Unsupported` holds; takes this branch and continues with the branch result | `stop == StopReason::Unsupported` | `crates/plugins/rpc/src/exchange.rs:68` | input with `stop == StopReason::Unsupported` true | impure ; partial: external read stop |
| `B04` | fallback branch | when no earlier guard holds; takes this branch and continues with the branch result | `!(stop == StopReason::Unsupported)` | `crates/plugins/rpc/src/exchange.rs:70` | input that matches none of the earlier predicates | impure ; partial: external read stop |
| `B05` | Timeout) arm | value matches `Err(RpcTransportError::Timeout)`; arm updates: state = transition(state, rpc_exchange_flow::Event::TransportTimedOut) | `Err(RpcTransportError::Timeout)` | `crates/plugins/rpc/src/exchange.rs:83` | a value like `Err(RpcTransportError::Timeout)` | impure ; partial: helper post |
| `B06` | ConnectionFailed) arm | value matches `Err(RpcTransportError::ConnectionFailed)`; arm updates: state = transition(state, rpc_exchange_flow::Event::TransportFailed) | `Err(RpcTransportError::ConnectionFailed)` | `crates/plugins/rpc/src/exchange.rs:91` | a value like `Err(RpcTransportError::ConnectionFailed)` | impure ; partial: helper post |
| `B07` | Ok arm | value matches `Ok(response)`; arm updates: state = transition(state, rpc_exchange_flow::Event::Send) | `Ok(response)` | `crates/plugins/rpc/src/exchange.rs:99` | a value like `Ok(response)` | impure ; partial: helper post |
| `B08` | stop classify_http_status guard | when `let Some(stop) = classify_http_status(response.status)` holds; caller receives `finish(state, failure_outcome(class_for_stop(stop), stop))` | `let Some(stop) = classify_http_status(response.status)` | `crates/plugins/rpc/src/exchange.rs:101` | input with `let Some(stop) = classify_http_status(response.status)` true | impure ; partial: external read response.status |
| `B09` | Ok arm | value matches `Ok(parsed)`; arm yields `parsed` | `Ok(parsed)` | `crates/plugins/rpc/src/exchange.rs:108` | a value like `Ok(parsed)` | impure ; partial: external read RPC_ID,response.body |
| `B10` | Err arm | value matches `Err(stop)`; caller receives `finish(state, failure_outcome(class_for_stop(stop), stop))` | `Err(stop)` | `crates/plugins/rpc/src/exchange.rs:109` | a value like `Err(stop)` | impure ; partial: external read RPC_ID,response.body |
| `B11` | Ok arm | value matches `Ok(decoded)`; arm yields `decoded` | `Ok(decoded)` | `crates/plugins/rpc/src/exchange.rs:114` | a value like `Ok(decoded)` | impure ; partial: helper decode_response |
| `B12` | Err arm | value matches `Err(stop)`; caller receives `finish(state, failure_outcome(class_for_stop(stop), stop))` | `Err(stop)` | `crates/plugins/rpc/src/exchange.rs:115` | a value like `Err(stop)` | impure ; partial: helper decode_response |
| `B13` | ProgramAccounts arm | value matches `RpcQuery::ProgramAccounts { cursor, .. }`; arm yields `(cursor.as_deref(), true)` | `RpcQuery::ProgramAccounts { cursor, .. }` | `crates/plugins/rpc/src/exchange.rs:121` | a value like `RpcQuery::ProgramAccounts { cursor, .. }` | pure |
| `B14` | AccountInfo arm | value matches `RpcQuery::AccountInfo { .. }`; arm yields `(None, false), }; let next_cursor = if is_program_accounts { parsed.next_cursor.clone()` | `RpcQuery::AccountInfo { .. }` | `crates/plugins/rpc/src/exchange.rs:122` | a value like `RpcQuery::AccountInfo { .. }` | pure |
| `B15` | is_program_accounts guard | when `is_program_accounts` holds; takes this branch and continues with the branch result | `is_program_accounts` | `crates/plugins/rpc/src/exchange.rs:124` | input with `is_program_accounts` true | impure ; partial: external read is_program_accounts |
| `B16` | fallback branch | when no earlier guard holds; takes this branch and continues with the branch result | `!(is_program_accounts)` | `crates/plugins/rpc/src/exchange.rs:126` | input that matches none of the earlier predicates | impure ; partial: external read is_program_accounts |
| `B17` | parsed truncated guard | when `parsed.truncated` holds; takes this branch and continues with the branch result | `parsed.truncated` | `crates/plugins/rpc/src/exchange.rs:129` | input with `parsed.truncated` true | pure |
| `B18` | else-if guard | when earlier guards are false and `parsed.interrupted` holds; takes this branch and continues with the branch result | `parsed.interrupted` | `crates/plugins/rpc/src/exchange.rs:134` | input with `parsed.interrupted` true | pure |
| `B19` | else-if guard | when earlier guards are false and `decoded.context_slot.is_none()` holds; takes this branch and continues with the branch result | `decoded.context_slot.is_none()` | `crates/plugins/rpc/src/exchange.rs:139` | input with `decoded.context_slot.is_none()` true | pure |
| `B20` | else-if guard | when earlier guards are false and `is_program_accounts && cursor_is_duplicate(requested_cursor, next_cursor.as_deref())` holds; takes this branch and continues with the branch result | `is_program_accounts                     && cursor_is_duplicate(requested_cursor, next_cursor.as_deref())` | `crates/plugins/rpc/src/exchange.rs:141` | input with `is_program_accounts && cursor_is_duplicate(requested_cursor…` true | impure ; partial: external read is_program_accounts |
| `B21` | fallback branch | when no earlier guard holds; takes this branch and continues with the branch result | `!(is_program_accounts                     && cursor_is_duplicate(requested_cursor, next_cursor.as_deref()))` | `crates/plugins/rpc/src/exchange.rs:148` | input that matches none of the earlier predicates | impure ; partial: external read is_program_accounts |
| `B179` | valid_rpc_url trimmed guard | when `!valid_rpc_url(trimmed)` holds; caller receives `Err(PositionReadError::InvalidRpcUrl)` | `!valid_rpc_url(trimmed)` | `crates/plugins/rpc/src/position_read.rs:94` | input with `!valid_rpc_url(trimmed)` true | impure ; partial: helper valid_rpc_url |
| `B180` | lower contains guard | when `lower.contains("devnet") \|\| lower.contains("testnet")` holds; caller receives `Err(PositionReadError::InvalidRpcUrl)` | `lower.contains("devnet") \|\| lower.contains("testnet")` | `crates/plugins/rpc/src/position_read.rs:98` | input with `lower.contains("devnet") \|\| lower.contains("testnet")` true | pure |
| `B201` | validate_endpoint request guard | when `validate_endpoint(request.endpoint().as_str()).is_err()` holds; caller receives `finish( state, failure_outcome( PositionReadResultClass::Refused, PositionReadError::Invalid…` | `validate_endpoint(request.endpoint().as_str()).is_err()` | `crates/plugins/rpc/src/position_read.rs:321` | input with `validate_endpoint(request.endpoint().as_str()).is_err()` true | impure ; partial: helper endpoint |
| `B202` | request network guard | when `request.network() != Network::MainnetBeta` holds; caller receives `finish( state, failure_outcome( PositionReadResultClass::Unsupported, PositionReadError::Uns…` | `request.network() != Network::MainnetBeta` | `crates/plugins/rpc/src/position_read.rs:334` | input with `request.network() != Network::MainnetBeta` true | impure ; partial: helper network |
| `B203` | Ok arm | value matches `Ok(genesis)`; arm yields `genesis` | `Ok(genesis)` | `crates/plugins/rpc/src/position_read.rs:348` | a value like `Ok(genesis)` | impure ; partial: helper endpoint |
| `B204` | Err arm | value matches `Err(failure)`; arm updates: state = step(state, position_read_flow::Event::NetworkStopped) | `Err(failure)` | `crates/plugins/rpc/src/position_read.rs:349` | a value like `Err(failure)` | impure ; partial: helper endpoint |
| `B205` | genesis as_str guard | when `genesis.as_str() != MAINNET_GENESIS_HASH` holds; caller receives `finish( state, failure_outcome( PositionReadResultClass::Unsupported, PositionReadError::Net…` | `genesis.as_str() != MAINNET_GENESIS_HASH` | `crates/plugins/rpc/src/position_read.rs:354` | input with `genesis.as_str() != MAINNET_GENESIS_HASH` true | impure ; partial: external read MAINNET_GENESIS_HASH |
| `B206` | Ok arm | value matches `Ok(scan)`; arm updates: state = step(state, position_read_flow::Event::ScanComplete) | `Ok(scan)` | `crates/plugins/rpc/src/position_read.rs:369` | a value like `Ok(scan)` | impure ; partial: helper scan |
| `B207` | Err arm | value matches `Err(failure)`; arm updates: state = step(state, position_read_flow::Event::ScanStopped) | `Err(failure)` | `crates/plugins/rpc/src/position_read.rs:373` | a value like `Err(failure)` | impure ; partial: helper scan |
| `B208` | Ok arm | value matches `Ok(batch)`; arm updates: state = step(state, position_read_flow::Event::BatchComplete) | `Ok(batch)` | `crates/plugins/rpc/src/position_read.rs:380` | a value like `Ok(batch)` | impure ; partial: helper batch |
| `B209` | Err arm | value matches `Err(failure)`; arm updates: state = step(state, position_read_flow::Event::BatchStopped) | `Err(failure)` | `crates/plugins/rpc/src/position_read.rs:384` | a value like `Err(failure)` | impure ; partial: helper batch |
| `B210` | failure context_slot guard | when `failure.context_slot.is_none()` holds; state updates: failure.context_slot = Some(scan_slot) | `failure.context_slot.is_none()` | `crates/plugins/rpc/src/position_read.rs:387` | input with `failure.context_slot.is_none()` true | pure |
| `B214` | propagate error | when `WalletAddress::parse(request.owner().as_str()) .map(\|wallet\| wallet.bytes()) .map_err(\|_\| { CallFai…` fails; the error from `WalletAddress::parse(request.owner().as_str()) .map(\|wallet…` is propagated | `WalletAddress::parse(request.owner().as_str())             .map(\|wallet\| wallet.bytes())             .map_err(\|_\| {                 CallFailure::new(                     PositionReadResultClass::Refused,                     PositionReadError::InvalidRequest,                 )             })?` | `crates/plugins/rpc/src/position_read.rs:427` | dependency returns Err for `WalletAddress::parse(request.owner().as_str()) .map(\|wallet\| wallet.b…` | impure ; partial: helper closure_expression |
| `B215` | propagate error | when `WalletAddress::parse(request.market().as_str()) .map(\|wallet\| wallet.bytes()) .map_err(\|_\| { CallFa…` fails; the error from `WalletAddress::parse(request.market().as_str()) .map(\|walle…` is propagated | `WalletAddress::parse(request.market().as_str())             .map(\|wallet\| wallet.bytes())             .map_err(\|_\| {                 CallFailure::new(                     PositionReadResultClass::Refused,                     PositionReadError::InvalidRequest,                 )             })?` | `crates/plugins/rpc/src/position_read.rs:435` | dependency returns Err for `WalletAddress::parse(request.market().as_str()) .map(\|wallet\| wallet.…` | impure ; partial: helper closure_expression |
| `B216` | pages MAX_SCAN_PAGES guard | when `pages > MAX_SCAN_PAGES` holds; caller receives `Err(CallFailure::new_with_slot( PositionReadResultClass::StoppedByBudget, PositionReadError:…` | `pages > MAX_SCAN_PAGES` | `crates/plugins/rpc/src/position_read.rs:477` | input with `pages > MAX_SCAN_PAGES` true | impure ; partial: external read MAX_SCAN_PAGES |
| `B217` | current cursor guard | when `let Some(current) = &cursor` holds; takes this branch and continues with the branch result | `let Some(current) = &cursor` | `crates/plugins/rpc/src/position_read.rs:489` | input with `let Some(current) = &cursor` true | pure |
| `B218` | floor request guard | when `let Some(floor) = request.min_context_slot()` holds; takes this branch and continues with the branch result | `let Some(floor) = request.min_context_slot()` | `crates/plugins/rpc/src/position_read.rs:492` | input with `let Some(floor) = request.min_context_slot()` true | impure ; partial: helper min_context_slot |
| `B219` | propagate error | when `self.call( request.endpoint().as_str(), "getProgramAccounts", json!([KLEND_PROGRAM_ID, Value::Objec…` fails; the error from `self.call( request.endpoint().as_str(), "getProgramAccounts…` is propagated | `self.call(                 request.endpoint().as_str(),                 "getProgramAccounts",                 json!([KLEND_PROGRAM_ID, Value::Object(config)]),             )?` | `crates/plugins/rpc/src/position_read.rs:495` | dependency returns Err for `self.call( request.endpoint().as_str(), "getProgramAccounts", json!([…` | impure ; partial: helper call |
| `B220` | propagate error | when `reply.result.as_object().ok_or_else(malformed)?` fails; the error from `reply.result.as_object().ok_or_else(malformed)` is propagated | `reply.result.as_object().ok_or_else(malformed)?` | `crates/plugins/rpc/src/position_read.rs:500` | dependency returns Err for `reply.result.as_object().ok_or_else(malformed)?` | impure ; partial: external read malformed |
| `B221` | propagate error | when `reply.root.as_object().ok_or_else(malformed)?` fails; the error from `reply.root.as_object().ok_or_else(malformed)` is propagated | `reply.root.as_object().ok_or_else(malformed)?` | `crates/plugins/rpc/src/position_read.rs:501` | dependency returns Err for `reply.root.as_object().ok_or_else(malformed)?` | impure ; partial: external read malformed |
| `B222` | propagate error | when `read_flag(&maps, INTERRUPTED_KEYS)?` fails; the error from `read_flag(&maps, INTERRUPTED_KEYS)` is propagated | `read_flag(&maps, INTERRUPTED_KEYS)?` | `crates/plugins/rpc/src/position_read.rs:503` | dependency returns Err for `read_flag(&maps, INTERRUPTED_KEYS)?` | impure ; partial: external read INTERRUPTED_KEYS |
| `B223` | propagate error | when `read_flag(&maps, INTERRUPTED_KEYS)?` fails; the error from `read_flag(&maps, INTERRUPTED_KEYS)` is propagated | `read_flag(&maps, INTERRUPTED_KEYS)?` | `crates/plugins/rpc/src/position_read.rs:503` | dependency returns Err for `read_flag(&maps, INTERRUPTED_KEYS)?` | impure ; partial: external read INTERRUPTED_KEYS |
| `B224` | propagate error | when `read_flag(&maps, TRUNCATED_KEYS)?` fails; the error from `read_flag(&maps, TRUNCATED_KEYS)` is propagated | `read_flag(&maps, TRUNCATED_KEYS)?` | `crates/plugins/rpc/src/position_read.rs:510` | dependency returns Err for `read_flag(&maps, TRUNCATED_KEYS)?` | impure ; partial: external read TRUNCATED_KEYS |
| `B225` | propagate error | when `read_flag(&maps, TRUNCATED_KEYS)?` fails; the error from `read_flag(&maps, TRUNCATED_KEYS)` is propagated | `read_flag(&maps, TRUNCATED_KEYS)?` | `crates/plugins/rpc/src/position_read.rs:510` | dependency returns Err for `read_flag(&maps, TRUNCATED_KEYS)?` | impure ; partial: external read TRUNCATED_KEYS |
| `B226` | propagate error | when `read_cursor(&maps)?` fails; the error from `read_cursor(&maps)` is propagated | `read_cursor(&maps)?` | `crates/plugins/rpc/src/position_read.rs:517` | dependency returns Err for `read_cursor(&maps)?` | impure ; partial: helper read_cursor |
| `B227` | propagate error | when `extract_context_slot(&reply.result)?.ok_or_else(\|\| { CallFailure::new_with_slot( PositionReadResult…` fails; the error from `extract_context_slot(&reply.result)?.ok_or_else(\|\| { CallFa…` is propagated | `extract_context_slot(&reply.result)?.ok_or_else(\|\| {                 CallFailure::new_with_slot(                     PositionReadResultClass::Failed,                     PositionReadError::SlotMissing,                     scan_slot,                 )             })?` | `crates/plugins/rpc/src/position_read.rs:518` | dependency returns Err for `extract_context_slot(&reply.result)?.ok_or_else(\|\| { CallFailure::new…` | impure ; partial: helper closure_expression |
| `B228` | propagate error | when `extract_context_slot(&reply.result)?` fails; the error from `extract_context_slot(&reply.result)` is propagated | `extract_context_slot(&reply.result)?` | `crates/plugins/rpc/src/position_read.rs:518` | dependency returns Err for `extract_context_slot(&reply.result)?` | impure ; partial: helper extract_context_slot |
| `B229` | None arm | value matches `None`; arm updates: scan_slot = Some(slot) | `None` | `crates/plugins/rpc/src/position_read.rs:526` | a value like `None` | pure |
| `B230` | floor request guard | when `let Some(floor) = request.min_context_slot() && slot < floor` holds; caller receives `Err(CallFailure::new_with_slot( PositionReadResultClass::Failed, PositionReadError::SlotBelo…` | `let Some(floor) = request.min_context_slot()                         && slot < floor` | `crates/plugins/rpc/src/position_read.rs:527` | input with `let Some(floor) = request.min_context_slot() && slot < floor` true | impure ; partial: external read floor,slot |
| `B231` | Some arm | value matches `Some(existing) if existing != slot`; caller receives `Err(CallFailure::new_with_slot( PositionReadResultClass::Failed, PositionReadError::SlotMism…` | `Some(existing) if existing != slot` | `crates/plugins/rpc/src/position_read.rs:538` | a value like `Some(existing) if existing != slot` | impure ; partial: external read slot |
| `B232` | Some arm | value matches `Some(_)`; enters this arm and continues | `Some(_)` | `crates/plugins/rpc/src/position_read.rs:545` | a value like `Some(_)` | pure |
| `B233` | propagate error | when `result_object .get("value") .and_then(Value::as_array) .ok_or_else(malformed)?` fails; the error from `result_object .get("value") .and_then(Value::as_array) .ok_…` is propagated | `result_object                 .get("value")                 .and_then(Value::as_array)                 .ok_or_else(malformed)?` | `crates/plugins/rpc/src/position_read.rs:548` | dependency returns Err for `result_object .get("value") .and_then(Value::as_array) .ok_or_else(ma…` | impure ; partial: external read malformed |
| `B234` | propagate error | when `entry.as_object().ok_or_else(malformed)?` fails; the error from `entry.as_object().ok_or_else(malformed)` is propagated | `entry.as_object().ok_or_else(malformed)?` | `crates/plugins/rpc/src/position_read.rs:553` | dependency returns Err for `entry.as_object().ok_or_else(malformed)?` | impure ; partial: external read entry,malformed |
| `B235` | propagate error | when `object .get("pubkey") .and_then(Value::as_str) .ok_or_else(malformed)?` fails; the error from `object .get("pubkey") .and_then(Value::as_str) .ok_or_else(…` is propagated | `object                     .get("pubkey")                     .and_then(Value::as_str)                     .ok_or_else(malformed)?` | `crates/plugins/rpc/src/position_read.rs:554` | dependency returns Err for `object .get("pubkey") .and_then(Value::as_str) .ok_or_else(malformed)?` | impure ; partial: external read malformed |
| `B236` | propagate error | when `parse_account_id(pubkey)?` fails; the error from `parse_account_id(pubkey)` is propagated | `parse_account_id(pubkey)?` | `crates/plugins/rpc/src/position_read.rs:558` | dependency returns Err for `parse_account_id(pubkey)?` | impure ; partial: helper parse_account_id |
| `B237` | seen_addresses insert guard | when `!seen_addresses.insert(address.clone())` holds; caller receives `Err(CallFailure::new_with_slot( PositionReadResultClass::Failed, PositionReadError::Duplicat…` | `!seen_addresses.insert(address.clone())` | `crates/plugins/rpc/src/position_read.rs:559` | input with `!seen_addresses.insert(address.clone())` true | impure ; partial: helper insert |
| `B238` | propagate error | when `object.get("account").ok_or_else(malformed)?` fails; the error from `object.get("account").ok_or_else(malformed)` is propagated | `object.get("account").ok_or_else(malformed)?` | `crates/plugins/rpc/src/position_read.rs:566` | dependency returns Err for `object.get("account").ok_or_else(malformed)?` | impure ; partial: external read malformed |
| `B239` | propagate error | when `decode_account_object(account_value, address, Some(slot))?` fails; the error from `decode_account_object(account_value, address, Some(slot))` is propagated | `decode_account_object(account_value, address, Some(slot))?` | `crates/plugins/rpc/src/position_read.rs:567` | dependency returns Err for `decode_account_object(account_value, address, Some(slot))?` | impure ; partial: external read slot |
| `B240` | account owner guard | when `account.owner.as_str() != KLEND_PROGRAM_ID \|\| account.data.len() < 96 \|\| account.data[..8] != OBLIG…` holds; caller receives `Err(CallFailure::new_with_slot( PositionReadResultClass::Failed, PositionReadError::AccountM…` | `account.owner.as_str() != KLEND_PROGRAM_ID                     \|\| account.data.len() < 96                     \|\| account.data[..8] != OBLIGATION_DISCRIMINATOR                     \|\| account.data[32..64] != market_bytes                     \|\| account.data[64..96] != owner_bytes` | `crates/plugins/rpc/src/position_read.rs:568` | input with `account.owner.as_str() != KLEND_PROGRAM_ID \|\| account.data.…` true | impure ; partial: external read KLEND_PROGRAM_ID,OBLIGATION_DISCRIMINATOR |
| `B241` | None arm | value matches `None`; arm yields `break` | `None` | `crates/plugins/rpc/src/position_read.rs:584` | a value like `None` | pure |
| `B242` | Some arm | value matches `Some(next)`; arm updates: cursor = Some(next) | `Some(next)` | `crates/plugins/rpc/src/position_read.rs:585` | a value like `Some(next)` | pure |
| `B243` | next is_empty guard | when `next.is_empty() \|\| cursor.as_deref() == Some(next.as_str()) \|\| !seen_cursors.insert(next.clone())` holds; caller receives `Err(CallFailure::new_with_slot( PositionReadResultClass::StoppedDuplicateCursor, PositionRea…` | `next.is_empty()                         \|\| cursor.as_deref() == Some(next.as_str())                         \|\| !seen_cursors.insert(next.clone())` | `crates/plugins/rpc/src/position_read.rs:586` | input with `next.is_empty() \|\| cursor.as_deref() == Some(next.as_str())…` true | impure ; partial: external read next |
| `B244` | pages MAX_SCAN_PAGES guard | when `pages >= MAX_SCAN_PAGES` holds; caller receives `Err(CallFailure::new_with_slot( PositionReadResultClass::StoppedByBudget, PositionReadError:…` | `pages >= MAX_SCAN_PAGES` | `crates/plugins/rpc/src/position_read.rs:596` | input with `pages >= MAX_SCAN_PAGES` true | impure ; partial: external read MAX_SCAN_PAGES |
| `B245` | propagate error | when `scan_slot.ok_or_else(\|\| { CallFailure::new( PositionReadResultClass::Failed, PositionReadError::Slo…` fails; the error from `scan_slot.ok_or_else(\|\| { CallFailure::new( PositionReadRes…` is propagated | `scan_slot.ok_or_else(\|\| {             CallFailure::new(                 PositionReadResultClass::Failed,                 PositionReadError::SlotMissing,             )         })?` | `crates/plugins/rpc/src/position_read.rs:607` | dependency returns Err for `scan_slot.ok_or_else(\|\| { CallFailure::new( PositionReadResultClass::…` | impure ; partial: helper closure_expression |
| `B246` | Completed arm | value matches `PositionTaskResult::Completed(evidence)`; arm yields `evidence` | `PositionTaskResult::Completed(evidence)` | `crates/plugins/rpc/src/position_read.rs:629` | a value like `PositionTaskResult::Completed(evidence)` | impure ; partial: external read KLEND_PROGRAM_ID |
| `B247` | Failed arm | value matches `PositionTaskResult::Failed(failure)`; caller receives `Err(CallFailure::from_position( PositionReadResultClass::Failed, PositionReadError::Malforme…` | `PositionTaskResult::Failed(failure)` | `crates/plugins/rpc/src/position_read.rs:630` | a value like `PositionTaskResult::Failed(failure)` | impure ; partial: external read KLEND_PROGRAM_ID |
| `B248` | propagate error | when `self.call( request.endpoint().as_str(), "getMultipleAccounts", json!([ addresses, { "encoding": "ba…` fails; the error from `self.call( request.endpoint().as_str(), "getMultipleAccount…` is propagated | `self.call(             request.endpoint().as_str(),             "getMultipleAccounts",             json!([                 addresses,                 {                     "encoding": "base64",                     "commitment": "confirmed",                     "minContextSlot": floor.get(),                 }             ]),         )?` | `crates/plugins/rpc/src/position_read.rs:656` | dependency returns Err for `self.call( request.endpoint().as_str(), "getMultipleAccounts", json!(…` | impure ; partial: helper call |
| `B249` | propagate error | when `reply.result.as_object().ok_or_else(malformed)?` fails; the error from `reply.result.as_object().ok_or_else(malformed)` is propagated | `reply.result.as_object().ok_or_else(malformed)?` | `crates/plugins/rpc/src/position_read.rs:668` | dependency returns Err for `reply.result.as_object().ok_or_else(malformed)?` | impure ; partial: external read malformed |
| `B250` | propagate error | when `extract_context_slot(&reply.result)?.ok_or_else(\|\| { CallFailure::new_with_slot( PositionReadResult…` fails; the error from `extract_context_slot(&reply.result)?.ok_or_else(\|\| { CallFa…` is propagated | `extract_context_slot(&reply.result)?.ok_or_else(\|\| {             CallFailure::new_with_slot(                 PositionReadResultClass::Failed,                 PositionReadError::SlotMissing,                 Some(scan_slot),             )         })?` | `crates/plugins/rpc/src/position_read.rs:669` | dependency returns Err for `extract_context_slot(&reply.result)?.ok_or_else(\|\| { CallFailure::new…` | impure ; partial: helper closure_expression |
| `B251` | propagate error | when `extract_context_slot(&reply.result)?` fails; the error from `extract_context_slot(&reply.result)` is propagated | `extract_context_slot(&reply.result)?` | `crates/plugins/rpc/src/position_read.rs:669` | dependency returns Err for `extract_context_slot(&reply.result)?` | impure ; partial: helper extract_context_slot |
| `B252` | slot floor guard | when `slot < floor` holds; caller receives `Err(CallFailure::new_with_slot( PositionReadResultClass::Failed, PositionReadError::SlotBelo…` | `slot < floor` | `crates/plugins/rpc/src/position_read.rs:676` | input with `slot < floor` true | pure |
| `B253` | propagate error | when `result_object .get("value") .and_then(Value::as_array) .ok_or_else(malformed)?` fails; the error from `result_object .get("value") .and_then(Value::as_array) .ok_…` is propagated | `result_object             .get("value")             .and_then(Value::as_array)             .ok_or_else(malformed)?` | `crates/plugins/rpc/src/position_read.rs:683` | dependency returns Err for `result_object .get("value") .and_then(Value::as_array) .ok_or_else(ma…` | impure ; partial: external read malformed |
| `B254` | values len guard | when `values.len() != request.demand.addresses().len()` holds; caller receives `Err(CallFailure::new_with_slot( PositionReadResultClass::Failed, PositionReadError::AccountM…` | `values.len() != request.demand.addresses().len()` | `crates/plugins/rpc/src/position_read.rs:687` | input with `values.len() != request.demand.addresses().len()` true | impure ; partial: helper addresses |
| `B255` | value is_null guard | when `value.is_null()` holds; takes this branch and continues with the branch result | `value.is_null()` | `crates/plugins/rpc/src/position_read.rs:697` | input with `value.is_null()` true | impure ; partial: external read value |
| `B256` | propagate error | when `ObservedAccountEntry::absent(address.clone()).map_err(\|_\| { CallFailure::new_with_slot( PositionRea…` fails; the error from `ObservedAccountEntry::absent(address.clone()).map_err(\|_\| {…` is propagated | `ObservedAccountEntry::absent(address.clone()).map_err(\|_\| {                     CallFailure::new_with_slot(                         PositionReadResultClass::Failed,                         PositionReadError::MalformedResponse,                         Some(slot),                     )                 })?` | `crates/plugins/rpc/src/position_read.rs:698` | dependency returns Err for `ObservedAccountEntry::absent(address.clone()).map_err(\|_\| { CallFailu…` | impure ; partial: external read address |
| `B257` | propagate error | when `decode_account_object(value, address.clone(), Some(slot))?` fails; the error from `decode_account_object(value, address.clone(), Some(slot))` is propagated | `decode_account_object(value, address.clone(), Some(slot))?` | `crates/plugins/rpc/src/position_read.rs:712` | dependency returns Err for `decode_account_object(value, address.clone(), Some(slot))?` | impure ; partial: external read address,value |
| `B258` | propagate error | when `PositionAccountSnapshot::with_executable( account.address.clone(), account.owner.clone(), account.l…` fails; the error from `PositionAccountSnapshot::with_executable( account.address.c…` is propagated | `PositionAccountSnapshot::with_executable(                 account.address.clone(),                 account.owner.clone(),                 account.lamports,                 account.executable,                 account.data.clone(),             )             .map_err(\|_\| {                 CallFailure::new_with_slot(                     PositionReadResultClass::Failed,                     PositionReadError::MalformedResponse,                     Some(slot),                 )             })?` | `crates/plugins/rpc/src/position_read.rs:713` | dependency returns Err for `PositionAccountSnapshot::with_executable( account.address.clone(), ac…` | impure ; partial: helper closure_expression |
| `B259` | propagate error | when `ObservedAccountEntry::new(address.clone(), ObservedAccount::Present(snapshot)) .map_err(\|_\| { CallF…` fails; the error from `ObservedAccountEntry::new(address.clone(), ObservedAccount:…` is propagated | `ObservedAccountEntry::new(address.clone(), ObservedAccount::Present(snapshot))                     .map_err(\|_\| {                         CallFailure::new_with_slot(                             PositionReadResultClass::Failed,                             PositionReadError::MalformedResponse,                             Some(slot),                         )                     })?` | `crates/plugins/rpc/src/position_read.rs:728` | dependency returns Err for `ObservedAccountEntry::new(address.clone(), ObservedAccount::Present(s…` | impure ; partial: external read address |
| `B260` | Completed arm | value matches `PositionTaskResult::Completed(batch)`; arm yields `batch` | `PositionTaskResult::Completed(batch)` | `crates/plugins/rpc/src/position_read.rs:752` | a value like `PositionTaskResult::Completed(batch)` | impure ; partial: helper from_result |
| `B261` | Failed arm | value matches `PositionTaskResult::Failed(failure)`; caller receives `Err(CallFailure::from_position( PositionReadResultClass::Failed, PositionReadError::Malforme…` | `PositionTaskResult::Failed(failure)` | `crates/plugins/rpc/src/position_read.rs:753` | a value like `PositionTaskResult::Failed(failure)` | impure ; partial: helper from_result |
| `B268` | validate_endpoint endpoint guard | when `validate_endpoint(endpoint.as_str()).is_err()` holds; caller receives `batch_finish( state, batch_failure_outcome( PositionReadResultClass::Refused, PositionReadEr…` | `validate_endpoint(endpoint.as_str()).is_err()` | `crates/plugins/rpc/src/position_read.rs:864` | input with `validate_endpoint(endpoint.as_str()).is_err()` true | impure ; partial: helper validate_endpoint |
| `B269` | demand addresses guard | when `input.demand().addresses().len() > MAX_BATCH_ACCOUNTS` holds; caller receives `batch_finish( state, batch_failure_outcome( PositionReadResultClass::Unsupported, PositionRe…` | `input.demand().addresses().len() > MAX_BATCH_ACCOUNTS` | `crates/plugins/rpc/src/position_read.rs:876` | input with `input.demand().addresses().len() > MAX_BATCH_ACCOUNTS` true | impure ; partial: external read MAX_BATCH_ACCOUNTS |
| `B270` | Ok arm | value matches `Ok(reply)`; arm updates: state = batch_step(state, position_batch_flow::Event::Send) | `Ok(reply)` | `crates/plugins/rpc/src/position_read.rs:909` | a value like `Ok(reply)` | impure ; partial: helper call_rpc |
| `B271` | Err arm | value matches `Err(failure)`; arm updates: state = batch_step(state, receiving_event) | `Err(failure)` | `crates/plugins/rpc/src/position_read.rs:913` | a value like `Err(failure)` | impure ; partial: helper call_rpc |
| `B272` | TransportTimeout arm | value matches `( PositionReadResultClass::UnavailableTimeout, PositionReadError::TransportTimeout, )`; arm yields `position_batch_flow::Event::TransportTimedOut` | `(                         PositionReadResultClass::UnavailableTimeout,                         PositionReadError::TransportTimeout,                     )` | `crates/plugins/rpc/src/position_read.rs:915` | a value like `( PositionReadResultClass::UnavailableTimeout, PositionRead…` | impure ; partial: external read failure.class,failure.error |
| `B273` | TransportFailed) arm | value matches `(_, PositionReadError::TransportFailed)`; enters this arm and continues | `(_, PositionReadError::TransportFailed)` | `crates/plugins/rpc/src/position_read.rs:919` | a value like `(_, PositionReadError::TransportFailed)` | impure ; partial: external read failure.class,failure.error |
| `B274` | default arm | value matches `_`; arm yields `position_batch_flow::Event::Send, }; state = batch_step(state, receiving_event); state = batch_step…` | `_` | `crates/plugins/rpc/src/position_read.rs:922` | a value like `_` | impure ; partial: external read failure.class,failure.error |
| `B275` | Ok arm | value matches `Ok((batch, slot))`; arm updates: state = batch_step(state, position_batch_flow::Event::Receive) | `Ok((batch, slot))` | `crates/plugins/rpc/src/position_read.rs:932` | a value like `Ok((batch, slot))` | impure ; partial: helper decode_batch_reply |
| `B276` | Err arm | value matches `Err(failure)`; arm updates: state = batch_step(state, batch_decoding_event(failure.class)) | `Err(failure)` | `crates/plugins/rpc/src/position_read.rs:946` | a value like `Err(failure)` | impure ; partial: helper decode_batch_reply |
| `B435` | Complete arm | value matches `Self::Complete`; arm yields `rpc_exchange_flow::State::Complete` | `Self::Complete` | `crates/plugins/rpc/src/task.rs:76` | a value like `Self::Complete` | state |
| `B436` | UnavailableTimeout arm | value matches `Self::UnavailableTimeout`; arm yields `rpc_exchange_flow::State::UnavailableTimeout` | `Self::UnavailableTimeout` | `crates/plugins/rpc/src/task.rs:77` | a value like `Self::UnavailableTimeout` | state |
| `B437` | Refused arm | value matches `Self::Refused`; arm yields `rpc_exchange_flow::State::Refused` | `Self::Refused` | `crates/plugins/rpc/src/task.rs:78` | a value like `Self::Refused` | state |
| `B438` | StoppedByBudget arm | value matches `Self::StoppedByBudget`; arm yields `rpc_exchange_flow::State::StoppedByBudget` | `Self::StoppedByBudget` | `crates/plugins/rpc/src/task.rs:79` | a value like `Self::StoppedByBudget` | state |
| `B439` | StoppedDuplicateCursor arm | value matches `Self::StoppedDuplicateCursor`; arm yields `rpc_exchange_flow::State::StoppedDuplicateCursor` | `Self::StoppedDuplicateCursor` | `crates/plugins/rpc/src/task.rs:80` | a value like `Self::StoppedDuplicateCursor` | state |
| `B440` | Failed arm | value matches `Self::Failed`; arm yields `rpc_exchange_flow::State::Failed` | `Self::Failed` | `crates/plugins/rpc/src/task.rs:81` | a value like `Self::Failed` | state |
| `B441` | Unsupported arm | value matches `Self::Unsupported`; arm yields `rpc_exchange_flow::State::Unsupported, } }` | `Self::Unsupported` | `crates/plugins/rpc/src/task.rs:82` | a value like `Self::Unsupported` | state |
| `B442` | Complete arm | value matches `rpc_exchange_flow::State::Complete`; arm yields `Some(Self::Complete)` | `rpc_exchange_flow::State::Complete` | `crates/plugins/rpc/src/task.rs:88` | a value like `rpc_exchange_flow::State::Complete` | pure |
| `B443` | UnavailableTimeout arm | value matches `rpc_exchange_flow::State::UnavailableTimeout`; arm yields `Some(Self::UnavailableTimeout)` | `rpc_exchange_flow::State::UnavailableTimeout` | `crates/plugins/rpc/src/task.rs:89` | a value like `rpc_exchange_flow::State::UnavailableTimeout` | pure |
| `B444` | Refused arm | value matches `rpc_exchange_flow::State::Refused`; arm yields `Some(Self::Refused)` | `rpc_exchange_flow::State::Refused` | `crates/plugins/rpc/src/task.rs:90` | a value like `rpc_exchange_flow::State::Refused` | pure |
| `B445` | StoppedByBudget arm | value matches `rpc_exchange_flow::State::StoppedByBudget`; arm yields `Some(Self::StoppedByBudget)` | `rpc_exchange_flow::State::StoppedByBudget` | `crates/plugins/rpc/src/task.rs:91` | a value like `rpc_exchange_flow::State::StoppedByBudget` | pure |
| `B446` | StoppedDuplicateCursor arm | value matches `rpc_exchange_flow::State::StoppedDuplicateCursor`; arm yields `Some(Self::StoppedDuplicateCursor)` | `rpc_exchange_flow::State::StoppedDuplicateCursor` | `crates/plugins/rpc/src/task.rs:92` | a value like `rpc_exchange_flow::State::StoppedDuplicateCursor` | pure |
| `B447` | Failed arm | value matches `rpc_exchange_flow::State::Failed`; arm yields `Some(Self::Failed)` | `rpc_exchange_flow::State::Failed` | `crates/plugins/rpc/src/task.rs:93` | a value like `rpc_exchange_flow::State::Failed` | pure |
| `B448` | Unsupported arm | value matches `rpc_exchange_flow::State::Unsupported`; arm yields `Some(Self::Unsupported)` | `rpc_exchange_flow::State::Unsupported` | `crates/plugins/rpc/src/task.rs:94` | a value like `rpc_exchange_flow::State::Unsupported` | pure |
| `B449` | default arm | value matches `_`; arm yields `None, } } }` | `_` | `crates/plugins/rpc/src/task.rs:95` | a value like `_` | pure |
| `B450` | Complete arm | value matches `Self::Complete`; arm yields `position_read_flow::State::Complete` | `Self::Complete` | `crates/plugins/rpc/src/task.rs:250` | a value like `Self::Complete` | state |
| `B451` | UnavailableTimeout arm | value matches `Self::UnavailableTimeout`; arm yields `position_read_flow::State::Unavailable` | `Self::UnavailableTimeout` | `crates/plugins/rpc/src/task.rs:251` | a value like `Self::UnavailableTimeout` | state |
| `B452` | Refused arm | value matches `Self::Refused`; arm yields `position_read_flow::State::Refused` | `Self::Refused` | `crates/plugins/rpc/src/task.rs:252` | a value like `Self::Refused` | state |
| `B453` | StoppedByBudget arm | value matches `Self::StoppedByBudget`; arm yields `position_read_flow::State::StoppedByBudget` | `Self::StoppedByBudget` | `crates/plugins/rpc/src/task.rs:253` | a value like `Self::StoppedByBudget` | state |
| `B454` | StoppedDuplicateCursor arm | value matches `Self::StoppedDuplicateCursor`; arm yields `position_read_flow::State::StoppedDuplicateCursor` | `Self::StoppedDuplicateCursor` | `crates/plugins/rpc/src/task.rs:254` | a value like `Self::StoppedDuplicateCursor` | state |
| `B455` | Failed arm | value matches `Self::Failed`; arm yields `position_read_flow::State::Failed` | `Self::Failed` | `crates/plugins/rpc/src/task.rs:255` | a value like `Self::Failed` | state |
| `B456` | Unsupported arm | value matches `Self::Unsupported`; arm yields `position_read_flow::State::Unsupported, } }` | `Self::Unsupported` | `crates/plugins/rpc/src/task.rs:256` | a value like `Self::Unsupported` | state |
| `B457` | Complete arm | value matches `position_read_flow::State::Complete`; arm yields `Some(Self::Complete)` | `position_read_flow::State::Complete` | `crates/plugins/rpc/src/task.rs:262` | a value like `position_read_flow::State::Complete` | pure |
| `B458` | Unavailable arm | value matches `position_read_flow::State::Unavailable`; arm yields `Some(Self::UnavailableTimeout)` | `position_read_flow::State::Unavailable` | `crates/plugins/rpc/src/task.rs:263` | a value like `position_read_flow::State::Unavailable` | pure |
| `B459` | Refused arm | value matches `position_read_flow::State::Refused`; arm yields `Some(Self::Refused)` | `position_read_flow::State::Refused` | `crates/plugins/rpc/src/task.rs:264` | a value like `position_read_flow::State::Refused` | pure |
| `B460` | StoppedByBudget arm | value matches `position_read_flow::State::StoppedByBudget`; arm yields `Some(Self::StoppedByBudget)` | `position_read_flow::State::StoppedByBudget` | `crates/plugins/rpc/src/task.rs:265` | a value like `position_read_flow::State::StoppedByBudget` | pure |
| `B461` | StoppedDuplicateCursor arm | value matches `position_read_flow::State::StoppedDuplicateCursor`; arm yields `Some(Self::StoppedDuplicateCursor)` | `position_read_flow::State::StoppedDuplicateCursor` | `crates/plugins/rpc/src/task.rs:266` | a value like `position_read_flow::State::StoppedDuplicateCursor` | pure |
| `B462` | Failed arm | value matches `position_read_flow::State::Failed`; arm yields `Some(Self::Failed)` | `position_read_flow::State::Failed` | `crates/plugins/rpc/src/task.rs:267` | a value like `position_read_flow::State::Failed` | pure |
| `B463` | Unsupported arm | value matches `position_read_flow::State::Unsupported`; arm yields `Some(Self::Unsupported)` | `position_read_flow::State::Unsupported` | `crates/plugins/rpc/src/task.rs:268` | a value like `position_read_flow::State::Unsupported` | pure |
| `B464` | default arm | value matches `_`; arm yields `None, } } }` | `_` | `crates/plugins/rpc/src/task.rs:269` | a value like `_` | pure |

## Selection paths

```mermaid
flowchart TD
  E0(["rpc::run"])
  P1{"Ok(body)<br/>crates/plugins/rpc/src/exchange.rs:60"}
  B01["B01 Ok arm"]
  E0 --> P1
  P1 -- "yes" --> B01
  P2{"Err(stop)<br/>crates/plugins/rpc/src/exchange.rs:61"}
  B02["B02 Err arm"]
  E0 --> P2
  P2 -- "yes" --> B02
  P3{"stop == StopReason::Unsupported<br/>crates/plugins/rpc/src/exchange.rs:68"}
  B03["B03 stop StopReason guard"]
  E0 --> P3
  P3 -- "yes" --> B03
  P4{"!(stop == StopReason::Unsupported)<br/>crates/plugins/rpc/src/exchange.rs:70"}
  B04["B04 fallback branch"]
  E0 --> P4
  P4 -- "yes" --> B04
  P5{"Err(RpcTransportError::Timeout)<br/>crates/plugins/rpc/src/exchange.rs:83"}
  B05["B05 Timeout) arm"]
  E0 --> P5
  P5 -- "yes" --> B05
  P6{"Err(RpcTransportError::ConnectionFailed)<br/>crates/plugins/rpc/src/exchange.rs:91"}
  B06["B06 ConnectionFailed) arm"]
  E0 --> P6
  P6 -- "yes" --> B06
  P7{"Ok(response)<br/>crates/plugins/rpc/src/exchange.rs:99"}
  B07["B07 Ok arm"]
  E0 --> P7
  P7 -- "yes" --> B07
  P8{"let Some(stop) = classify_http_status(response.status)<br/>crates/plugins/rpc/src/exchange.rs:101"}
  B08["B08 stop classify_http_status guard"]
  E0 --> P8
  P8 -- "yes" --> B08
  P9{"Ok(parsed)<br/>crates/plugins/rpc/src/exchange.rs:108"}
  B09["B09 Ok arm"]
  E0 --> P9
  P9 -- "yes" --> B09
  P10{"Err(stop)<br/>crates/plugins/rpc/src/exchange.rs:109"}
  B10["B10 Err arm"]
  E0 --> P10
  P10 -- "yes" --> B10
  P11{"Ok(decoded)<br/>crates/plugins/rpc/src/exchange.rs:114"}
  B11["B11 Ok arm"]
  E0 --> P11
  P11 -- "yes" --> B11
  P12{"Err(stop)<br/>crates/plugins/rpc/src/exchange.rs:115"}
  B12["B12 Err arm"]
  E0 --> P12
  P12 -- "yes" --> B12
  P13{"RpcQuery::ProgramAccounts &#123; cursor, .. &#125;<br/>crates/plugins/rpc/src/exchange.rs:121"}
  B13["B13 ProgramAccounts arm"]
  E0 --> P13
  P13 -- "yes" --> B13
  P14{"RpcQuery::AccountInfo &#123; .. &#125;<br/>crates/plugins/rpc/src/exchange.rs:122"}
  B14["B14 AccountInfo arm"]
  E0 --> P14
  P14 -- "yes" --> B14
  P15{"is_program_accounts<br/>crates/plugins/rpc/src/exchange.rs:124"}
  B15["B15 is_program_accounts guard"]
  E0 --> P15
  P15 -- "yes" --> B15
  P16{"!(is_program_accounts)<br/>crates/plugins/rpc/src/exchange.rs:126"}
  B16["B16 fallback branch"]
  E0 --> P16
  P16 -- "yes" --> B16
  P17{"parsed.truncated<br/>crates/plugins/rpc/src/exchange.rs:129"}
  B17["B17 parsed truncated guard"]
  E0 --> P17
  P17 -- "yes" --> B17
  P18{"parsed.interrupted<br/>crates/plugins/rpc/src/exchange.rs:134"}
  B18["B18 else-if guard"]
  E0 --> P18
  P18 -- "yes" --> B18
  P19{"decoded.context_slot.is_none()<br/>crates/plugins/rpc/src/exchange.rs:139"}
  B19["B19 else-if guard"]
  E0 --> P19
  P19 -- "yes" --> B19
  P20{"is_program_accounts &amp;&amp; cursor_is_duplicate(requested_cursor, next_cursor.as_deref())<br/>crates/plugins/rpc/src/exchange.rs:141"}
  B20["B20 else-if guard"]
  E0 --> P20
  P20 -- "yes" --> B20
  P21{"!(is_program_accounts &amp;&amp; cursor_is_duplicate(requested_cursor, next_cursor.as_deref()))<br/>crates/plugins/rpc/src/exchange.rs:148"}
  B21["B21 fallback branch"]
  E0 --> P21
  P21 -- "yes" --> B21
  P22{"validate_endpoint(request.endpoint().as_str()).is_err()<br/>crates/plugins/rpc/src/position_read.rs:321"}
  B201["B201 validate_endpoint request guard"]
  E0 --> P22
  P22 -- "yes" --> B201
  P23{"request.network() != Network::MainnetBeta<br/>crates/plugins/rpc/src/position_read.rs:334"}
  B202["B202 request network guard"]
  E0 --> P23
  P23 -- "yes" --> B202
  P24{"Ok(genesis)<br/>crates/plugins/rpc/src/position_read.rs:348"}
  B203["B203 Ok arm"]
  E0 --> P24
  P24 -- "yes" --> B203
  P25{"Err(failure)<br/>crates/plugins/rpc/src/position_read.rs:349"}
  B204["B204 Err arm"]
  E0 --> P25
  P25 -- "yes" --> B204
  P26{"genesis.as_str() != MAINNET_GENESIS_HASH<br/>crates/plugins/rpc/src/position_read.rs:354"}
  B205["B205 genesis as_str guard"]
  E0 --> P26
  P26 -- "yes" --> B205
  P27{"Ok(scan)<br/>crates/plugins/rpc/src/position_read.rs:369"}
  B206["B206 Ok arm"]
  E0 --> P27
  P27 -- "yes" --> B206
  P28{"Err(failure)<br/>crates/plugins/rpc/src/position_read.rs:373"}
  B207["B207 Err arm"]
  E0 --> P28
  P28 -- "yes" --> B207
  P29{"Ok(batch)<br/>crates/plugins/rpc/src/position_read.rs:380"}
  B208["B208 Ok arm"]
  E0 --> P29
  P29 -- "yes" --> B208
  P30{"Err(failure)<br/>crates/plugins/rpc/src/position_read.rs:384"}
  B209["B209 Err arm"]
  E0 --> P30
  P30 -- "yes" --> B209
  P31{"failure.context_slot.is_none()<br/>crates/plugins/rpc/src/position_read.rs:387"}
  B210["B210 failure context_slot guard"]
  E0 --> P31
  P31 -- "yes" --> B210
  P32{"validate_endpoint(endpoint.as_str()).is_err()<br/>crates/plugins/rpc/src/position_read.rs:864"}
  B268["B268 validate_endpoint endpoint guard"]
  E0 --> P32
  P32 -- "yes" --> B268
  P33{"input.demand().addresses().len() &gt; MAX_BATCH_ACCOUNTS<br/>crates/plugins/rpc/src/position_read.rs:876"}
  B269["B269 demand addresses guard"]
  E0 --> P33
  P33 -- "yes" --> B269
  P34{"Ok(reply)<br/>crates/plugins/rpc/src/position_read.rs:909"}
  B270["B270 Ok arm"]
  E0 --> P34
  P34 -- "yes" --> B270
  P35{"Err(failure)<br/>crates/plugins/rpc/src/position_read.rs:913"}
  B271["B271 Err arm"]
  E0 --> P35
  P35 -- "yes" --> B271
  P36{"( PositionReadResultClass::UnavailableTimeout, PositionReadError::TransportTimeout, )<br/>crates/plugins/rpc/src/position_read.rs:915"}
  B272["B272 TransportTimeout arm"]
  E0 --> P36
  P36 -- "yes" --> B272
  P37{"(_, PositionReadError::TransportFailed)<br/>crates/plugins/rpc/src/position_read.rs:919"}
  B273["B273 TransportFailed) arm"]
  E0 --> P37
  P37 -- "yes" --> B273
  P38{"_<br/>crates/plugins/rpc/src/position_read.rs:922"}
  B274["B274 default arm"]
  E0 --> P38
  P38 -- "yes" --> B274
  P39{"Ok((batch, slot))<br/>crates/plugins/rpc/src/position_read.rs:932"}
  B275["B275 Ok arm"]
  E0 --> P39
  P39 -- "yes" --> B275
  P40{"Err(failure)<br/>crates/plugins/rpc/src/position_read.rs:946"}
  B276["B276 Err arm"]
  E0 --> P40
  P40 -- "yes" --> B276
```

```mermaid
flowchart TD
  E0(["rpc::parse"])
  P1{"!valid_rpc_url(trimmed)<br/>crates/plugins/rpc/src/position_read.rs:94"}
  B179["B179 valid_rpc_url trimmed guard"]
  E0 --> P1
  P1 -- "yes" --> B179
  P2{"lower.contains(&quot;devnet&quot;) &#124;&#124; lower.contains(&quot;testnet&quot;)<br/>crates/plugins/rpc/src/position_read.rs:98"}
  B180["B180 lower contains guard"]
  E0 --> P2
  P2 -- "yes" --> B180
```

```mermaid
flowchart TD
  E0(["rpc::scan"])
  P1{"WalletAddress::parse(request.owner().as_str()) .map(&#124;wallet&#124; wallet.bytes()) .map_err(&#124;_&#124; &#123; CallFailure::new( PositionReadResultClass::Refused, PositionReadError::InvalidRequest, ) &#125;)?<br/>crates/plugins/rpc/src/position_read.rs:427"}
  B214["B214 propagate error"]
  E0 --> P1
  P1 -- "yes" --> B214
  P2{"WalletAddress::parse(request.market().as_str()) .map(&#124;wallet&#124; wallet.bytes()) .map_err(&#124;_&#124; &#123; CallFailure::new( PositionReadResultClass::Refused, PositionReadError::InvalidRequest, ) &#125;)?<br/>crates/plugins/rpc/src/position_read.rs:435"}
  B215["B215 propagate error"]
  E0 --> P2
  P2 -- "yes" --> B215
  P3{"pages &gt; MAX_SCAN_PAGES<br/>crates/plugins/rpc/src/position_read.rs:477"}
  B216["B216 pages MAX_SCAN_PAGES guard"]
  E0 --> P3
  P3 -- "yes" --> B216
  P4{"let Some(current) = &amp;cursor<br/>crates/plugins/rpc/src/position_read.rs:489"}
  B217["B217 current cursor guard"]
  E0 --> P4
  P4 -- "yes" --> B217
  P5{"let Some(floor) = request.min_context_slot()<br/>crates/plugins/rpc/src/position_read.rs:492"}
  B218["B218 floor request guard"]
  E0 --> P5
  P5 -- "yes" --> B218
  P6{"self.call( request.endpoint().as_str(), &quot;getProgramAccounts&quot;, json!(&#91;KLEND_PROGRAM_ID, Value::Object(config)&#93;), )?<br/>crates/plugins/rpc/src/position_read.rs:495"}
  B219["B219 propagate error"]
  E0 --> P6
  P6 -- "yes" --> B219
  P7{"reply.result.as_object().ok_or_else(malformed)?<br/>crates/plugins/rpc/src/position_read.rs:500"}
  B220["B220 propagate error"]
  E0 --> P7
  P7 -- "yes" --> B220
  P8{"reply.root.as_object().ok_or_else(malformed)?<br/>crates/plugins/rpc/src/position_read.rs:501"}
  B221["B221 propagate error"]
  E0 --> P8
  P8 -- "yes" --> B221
  P9{"read_flag(&amp;maps, INTERRUPTED_KEYS)?<br/>crates/plugins/rpc/src/position_read.rs:503"}
  B222["B222 propagate error"]
  E0 --> P9
  P9 -- "yes" --> B222
  P10{"read_flag(&amp;maps, INTERRUPTED_KEYS)?<br/>crates/plugins/rpc/src/position_read.rs:503"}
  B223["B223 propagate error"]
  E0 --> P10
  P10 -- "yes" --> B223
  P11{"read_flag(&amp;maps, TRUNCATED_KEYS)?<br/>crates/plugins/rpc/src/position_read.rs:510"}
  B224["B224 propagate error"]
  E0 --> P11
  P11 -- "yes" --> B224
  P12{"read_flag(&amp;maps, TRUNCATED_KEYS)?<br/>crates/plugins/rpc/src/position_read.rs:510"}
  B225["B225 propagate error"]
  E0 --> P12
  P12 -- "yes" --> B225
  P13{"read_cursor(&amp;maps)?<br/>crates/plugins/rpc/src/position_read.rs:517"}
  B226["B226 propagate error"]
  E0 --> P13
  P13 -- "yes" --> B226
  P14{"extract_context_slot(&amp;reply.result)?.ok_or_else(&#124;&#124; &#123; CallFailure::new_with_slot( PositionReadResultClass::Failed, PositionReadError::SlotMissing, scan_slot, ) &#125;)?<br/>crates/plugins/rpc/src/position_read.rs:518"}
  B227["B227 propagate error"]
  E0 --> P14
  P14 -- "yes" --> B227
  P15{"extract_context_slot(&amp;reply.result)?<br/>crates/plugins/rpc/src/position_read.rs:518"}
  B228["B228 propagate error"]
  E0 --> P15
  P15 -- "yes" --> B228
  P16{"None<br/>crates/plugins/rpc/src/position_read.rs:526"}
  B229["B229 None arm"]
  E0 --> P16
  P16 -- "yes" --> B229
  P17{"let Some(floor) = request.min_context_slot() &amp;&amp; slot &lt; floor<br/>crates/plugins/rpc/src/position_read.rs:527"}
  B230["B230 floor request guard"]
  E0 --> P17
  P17 -- "yes" --> B230
  P18{"Some(existing) if existing != slot<br/>crates/plugins/rpc/src/position_read.rs:538"}
  B231["B231 Some arm"]
  E0 --> P18
  P18 -- "yes" --> B231
  P19{"Some(_)<br/>crates/plugins/rpc/src/position_read.rs:545"}
  B232["B232 Some arm"]
  E0 --> P19
  P19 -- "yes" --> B232
  P20{"result_object .get(&quot;value&quot;) .and_then(Value::as_array) .ok_or_else(malformed)?<br/>crates/plugins/rpc/src/position_read.rs:548"}
  B233["B233 propagate error"]
  E0 --> P20
  P20 -- "yes" --> B233
  P21{"entry.as_object().ok_or_else(malformed)?<br/>crates/plugins/rpc/src/position_read.rs:553"}
  B234["B234 propagate error"]
  E0 --> P21
  P21 -- "yes" --> B234
  P22{"object .get(&quot;pubkey&quot;) .and_then(Value::as_str) .ok_or_else(malformed)?<br/>crates/plugins/rpc/src/position_read.rs:554"}
  B235["B235 propagate error"]
  E0 --> P22
  P22 -- "yes" --> B235
  P23{"parse_account_id(pubkey)?<br/>crates/plugins/rpc/src/position_read.rs:558"}
  B236["B236 propagate error"]
  E0 --> P23
  P23 -- "yes" --> B236
  P24{"!seen_addresses.insert(address.clone())<br/>crates/plugins/rpc/src/position_read.rs:559"}
  B237["B237 seen_addresses insert guard"]
  E0 --> P24
  P24 -- "yes" --> B237
  P25{"object.get(&quot;account&quot;).ok_or_else(malformed)?<br/>crates/plugins/rpc/src/position_read.rs:566"}
  B238["B238 propagate error"]
  E0 --> P25
  P25 -- "yes" --> B238
  P26{"decode_account_object(account_value, address, Some(slot))?<br/>crates/plugins/rpc/src/position_read.rs:567"}
  B239["B239 propagate error"]
  E0 --> P26
  P26 -- "yes" --> B239
  P27{"account.owner.as_str() != KLEND_PROGRAM_ID &#124;&#124; account.data.len() &lt; 96 &#124;&#124; account.data&#91;..8&#93; != OBLIGATION_DISCRIMINATOR &#124;&#124; account.data&#91;32..64&#93; != market_bytes &#124;&#124; account.data&#91;64..96&#93; != owner_bytes<br/>crates/plugins/rpc/src/position_read.rs:568"}
  B240["B240 account owner guard"]
  E0 --> P27
  P27 -- "yes" --> B240
  P28{"None<br/>crates/plugins/rpc/src/position_read.rs:584"}
  B241["B241 None arm"]
  E0 --> P28
  P28 -- "yes" --> B241
  P29{"Some(next)<br/>crates/plugins/rpc/src/position_read.rs:585"}
  B242["B242 Some arm"]
  E0 --> P29
  P29 -- "yes" --> B242
  P30{"next.is_empty() &#124;&#124; cursor.as_deref() == Some(next.as_str()) &#124;&#124; !seen_cursors.insert(next.clone())<br/>crates/plugins/rpc/src/position_read.rs:586"}
  B243["B243 next is_empty guard"]
  E0 --> P30
  P30 -- "yes" --> B243
  P31{"pages &gt;= MAX_SCAN_PAGES<br/>crates/plugins/rpc/src/position_read.rs:596"}
  B244["B244 pages MAX_SCAN_PAGES guard"]
  E0 --> P31
  P31 -- "yes" --> B244
  P32{"scan_slot.ok_or_else(&#124;&#124; &#123; CallFailure::new( PositionReadResultClass::Failed, PositionReadError::SlotMissing, ) &#125;)?<br/>crates/plugins/rpc/src/position_read.rs:607"}
  B245["B245 propagate error"]
  E0 --> P32
  P32 -- "yes" --> B245
  P33{"PositionTaskResult::Completed(evidence)<br/>crates/plugins/rpc/src/position_read.rs:629"}
  B246["B246 Completed arm"]
  E0 --> P33
  P33 -- "yes" --> B246
  P34{"PositionTaskResult::Failed(failure)<br/>crates/plugins/rpc/src/position_read.rs:630"}
  B247["B247 Failed arm"]
  E0 --> P34
  P34 -- "yes" --> B247
```

```mermaid
flowchart TD
  E0(["rpc::batch"])
  P1{"self.call( request.endpoint().as_str(), &quot;getMultipleAccounts&quot;, json!(&#91; addresses, &#123; &quot;encoding&quot;: &quot;base64&quot;, &quot;commitment&quot;: &quot;confirmed&quot;, &quot;minContextSlot&quot;: floor.get(), &#125; &#93;), )?<br/>crates/plugins/rpc/src/position_read.rs:656"}
  B248["B248 propagate error"]
  E0 --> P1
  P1 -- "yes" --> B248
  P2{"reply.result.as_object().ok_or_else(malformed)?<br/>crates/plugins/rpc/src/position_read.rs:668"}
  B249["B249 propagate error"]
  E0 --> P2
  P2 -- "yes" --> B249
  P3{"extract_context_slot(&amp;reply.result)?.ok_or_else(&#124;&#124; &#123; CallFailure::new_with_slot( PositionReadResultClass::Failed, PositionReadError::SlotMissing, Some(scan_slot), ) &#125;)?<br/>crates/plugins/rpc/src/position_read.rs:669"}
  B250["B250 propagate error"]
  E0 --> P3
  P3 -- "yes" --> B250
  P4{"extract_context_slot(&amp;reply.result)?<br/>crates/plugins/rpc/src/position_read.rs:669"}
  B251["B251 propagate error"]
  E0 --> P4
  P4 -- "yes" --> B251
  P5{"slot &lt; floor<br/>crates/plugins/rpc/src/position_read.rs:676"}
  B252["B252 slot floor guard"]
  E0 --> P5
  P5 -- "yes" --> B252
  P6{"result_object .get(&quot;value&quot;) .and_then(Value::as_array) .ok_or_else(malformed)?<br/>crates/plugins/rpc/src/position_read.rs:683"}
  B253["B253 propagate error"]
  E0 --> P6
  P6 -- "yes" --> B253
  P7{"values.len() != request.demand.addresses().len()<br/>crates/plugins/rpc/src/position_read.rs:687"}
  B254["B254 values len guard"]
  E0 --> P7
  P7 -- "yes" --> B254
  P8{"value.is_null()<br/>crates/plugins/rpc/src/position_read.rs:697"}
  B255["B255 value is_null guard"]
  E0 --> P8
  P8 -- "yes" --> B255
  P9{"ObservedAccountEntry::absent(address.clone()).map_err(&#124;_&#124; &#123; CallFailure::new_with_slot( PositionReadResultClass::Failed, PositionReadError::MalformedResponse, Some(slot), ) &#125;)?<br/>crates/plugins/rpc/src/position_read.rs:698"}
  B256["B256 propagate error"]
  E0 --> P9
  P9 -- "yes" --> B256
  P10{"decode_account_object(value, address.clone(), Some(slot))?<br/>crates/plugins/rpc/src/position_read.rs:712"}
  B257["B257 propagate error"]
  E0 --> P10
  P10 -- "yes" --> B257
  P11{"PositionAccountSnapshot::with_executable( account.address.clone(), account.owner.clone(), account.lamports, account.executable, account.data.clone(), ) .map_err(&#124;_&#124; &#123; CallFailure::new_with_slot( PositionReadResultClass::Failed, PositionReadError::MalformedResponse, Some(slot), ) &#125;)?<br/>crates/plugins/rpc/src/position_read.rs:713"}
  B258["B258 propagate error"]
  E0 --> P11
  P11 -- "yes" --> B258
  P12{"ObservedAccountEntry::new(address.clone(), ObservedAccount::Present(snapshot)) .map_err(&#124;_&#124; &#123; CallFailure::new_with_slot( PositionReadResultClass::Failed, PositionReadError::MalformedResponse, Some(slot), ) &#125;)?<br/>crates/plugins/rpc/src/position_read.rs:728"}
  B259["B259 propagate error"]
  E0 --> P12
  P12 -- "yes" --> B259
  P13{"PositionTaskResult::Completed(batch)<br/>crates/plugins/rpc/src/position_read.rs:752"}
  B260["B260 Completed arm"]
  E0 --> P13
  P13 -- "yes" --> B260
  P14{"PositionTaskResult::Failed(failure)<br/>crates/plugins/rpc/src/position_read.rs:753"}
  B261["B261 Failed arm"]
  E0 --> P14
  P14 -- "yes" --> B261
```

```mermaid
flowchart TD
  E0(["rpc::terminal_state"])
  P1{"Self::Complete<br/>crates/plugins/rpc/src/task.rs:76"}
  B435["B435 Complete arm"]
  E0 --> P1
  P1 -- "yes" --> B435
  P2{"Self::UnavailableTimeout<br/>crates/plugins/rpc/src/task.rs:77"}
  B436["B436 UnavailableTimeout arm"]
  E0 --> P2
  P2 -- "yes" --> B436
  P3{"Self::Refused<br/>crates/plugins/rpc/src/task.rs:78"}
  B437["B437 Refused arm"]
  E0 --> P3
  P3 -- "yes" --> B437
  P4{"Self::StoppedByBudget<br/>crates/plugins/rpc/src/task.rs:79"}
  B438["B438 StoppedByBudget arm"]
  E0 --> P4
  P4 -- "yes" --> B438
  P5{"Self::StoppedDuplicateCursor<br/>crates/plugins/rpc/src/task.rs:80"}
  B439["B439 StoppedDuplicateCursor arm"]
  E0 --> P5
  P5 -- "yes" --> B439
  P6{"Self::Failed<br/>crates/plugins/rpc/src/task.rs:81"}
  B440["B440 Failed arm"]
  E0 --> P6
  P6 -- "yes" --> B440
  P7{"Self::Unsupported<br/>crates/plugins/rpc/src/task.rs:82"}
  B441["B441 Unsupported arm"]
  E0 --> P7
  P7 -- "yes" --> B441
  P8{"Self::Complete<br/>crates/plugins/rpc/src/task.rs:250"}
  B450["B450 Complete arm"]
  E0 --> P8
  P8 -- "yes" --> B450
  P9{"Self::UnavailableTimeout<br/>crates/plugins/rpc/src/task.rs:251"}
  B451["B451 UnavailableTimeout arm"]
  E0 --> P9
  P9 -- "yes" --> B451
  P10{"Self::Refused<br/>crates/plugins/rpc/src/task.rs:252"}
  B452["B452 Refused arm"]
  E0 --> P10
  P10 -- "yes" --> B452
  P11{"Self::StoppedByBudget<br/>crates/plugins/rpc/src/task.rs:253"}
  B453["B453 StoppedByBudget arm"]
  E0 --> P11
  P11 -- "yes" --> B453
  P12{"Self::StoppedDuplicateCursor<br/>crates/plugins/rpc/src/task.rs:254"}
  B454["B454 StoppedDuplicateCursor arm"]
  E0 --> P12
  P12 -- "yes" --> B454
  P13{"Self::Failed<br/>crates/plugins/rpc/src/task.rs:255"}
  B455["B455 Failed arm"]
  E0 --> P13
  P13 -- "yes" --> B455
  P14{"Self::Unsupported<br/>crates/plugins/rpc/src/task.rs:256"}
  B456["B456 Unsupported arm"]
  E0 --> P14
  P14 -- "yes" --> B456
```

```mermaid
flowchart TD
  E0(["rpc::from_terminal"])
  P1{"rpc_exchange_flow::State::Complete<br/>crates/plugins/rpc/src/task.rs:88"}
  B442["B442 Complete arm"]
  E0 --> P1
  P1 -- "yes" --> B442
  P2{"rpc_exchange_flow::State::UnavailableTimeout<br/>crates/plugins/rpc/src/task.rs:89"}
  B443["B443 UnavailableTimeout arm"]
  E0 --> P2
  P2 -- "yes" --> B443
  P3{"rpc_exchange_flow::State::Refused<br/>crates/plugins/rpc/src/task.rs:90"}
  B444["B444 Refused arm"]
  E0 --> P3
  P3 -- "yes" --> B444
  P4{"rpc_exchange_flow::State::StoppedByBudget<br/>crates/plugins/rpc/src/task.rs:91"}
  B445["B445 StoppedByBudget arm"]
  E0 --> P4
  P4 -- "yes" --> B445
  P5{"rpc_exchange_flow::State::StoppedDuplicateCursor<br/>crates/plugins/rpc/src/task.rs:92"}
  B446["B446 StoppedDuplicateCursor arm"]
  E0 --> P5
  P5 -- "yes" --> B446
  P6{"rpc_exchange_flow::State::Failed<br/>crates/plugins/rpc/src/task.rs:93"}
  B447["B447 Failed arm"]
  E0 --> P6
  P6 -- "yes" --> B447
  P7{"rpc_exchange_flow::State::Unsupported<br/>crates/plugins/rpc/src/task.rs:94"}
  B448["B448 Unsupported arm"]
  E0 --> P7
  P7 -- "yes" --> B448
  P8{"_<br/>crates/plugins/rpc/src/task.rs:95"}
  B449["B449 default arm"]
  E0 --> P8
  P8 -- "yes" --> B449
  P9{"position_read_flow::State::Complete<br/>crates/plugins/rpc/src/task.rs:262"}
  B457["B457 Complete arm"]
  E0 --> P9
  P9 -- "yes" --> B457
  P10{"position_read_flow::State::Unavailable<br/>crates/plugins/rpc/src/task.rs:263"}
  B458["B458 Unavailable arm"]
  E0 --> P10
  P10 -- "yes" --> B458
  P11{"position_read_flow::State::Refused<br/>crates/plugins/rpc/src/task.rs:264"}
  B459["B459 Refused arm"]
  E0 --> P11
  P11 -- "yes" --> B459
  P12{"position_read_flow::State::StoppedByBudget<br/>crates/plugins/rpc/src/task.rs:265"}
  B460["B460 StoppedByBudget arm"]
  E0 --> P12
  P12 -- "yes" --> B460
  P13{"position_read_flow::State::StoppedDuplicateCursor<br/>crates/plugins/rpc/src/task.rs:266"}
  B461["B461 StoppedDuplicateCursor arm"]
  E0 --> P13
  P13 -- "yes" --> B461
  P14{"position_read_flow::State::Failed<br/>crates/plugins/rpc/src/task.rs:267"}
  B462["B462 Failed arm"]
  E0 --> P14
  P14 -- "yes" --> B462
  P15{"position_read_flow::State::Unsupported<br/>crates/plugins/rpc/src/task.rs:268"}
  B463["B463 Unsupported arm"]
  E0 --> P15
  P15 -- "yes" --> B463
  P16{"_<br/>crates/plugins/rpc/src/task.rs:269"}
  B464["B464 default arm"]
  E0 --> P16
  P16 -- "yes" --> B464
```

<!-- retired: B22, B23, B24, B25, B26, B27, B28, B29, B30, B31, B32, B33, B34, B35, B36, B37, B38, B39, B40, B41, B42, B43, B44, B45, B46, B47, B48, B49, B50, B51, B52, B53, B54, B55, B56, B57, B58, B59, B60, B61, B62, B63, B64, B65, B66, B67, B68, B69, B70, B71, B72, B73, B74, B75, B76, B77, B78, B79, B80, B81, B82, B83, B84, B85, B86, B87, B88, B89, B90, B91, B92, B93, B94, B95, B96, B97, B98, B99, B100, B101, B102, B103, B104, B105, B106, B107, B108, B109, B110, B111, B112, B113, B114, B115, B116, B117, B118, B119, B120, B121, B122, B123, B124, B125, B126, B127, B128, B129, B130, B131, B132, B133, B134, B135, B136, B137, B138, B139, B140, B141, B142, B143, B144, B145, B146, B147, B148, B149, B150, B151, B152, B153, B154, B155, B156, B157, B158, B159, B160, B161, B162, B163, B164, B165, B166, B167, B168, B169, B170, B171, B172, B173, B174, B175, B176, B177, B178, B181, B182, B183, B184, B185, B186, B187, B188, B189, B190, B191, B192, B193, B194, B195, B196, B197, B198, B199, B200, B211, B212, B213, B262, B263, B264, B265, B266, B267, B277, B278, B279, B280, B281, B282, B283, B284, B285, B286, B287, B288, B289, B290, B291, B292, B293, B294, B295, B296, B297, B298, B299, B300, B301, B302, B303, B304, B305, B306, B307, B308, B309, B310, B311, B312, B313, B314, B315, B316, B317, B318, B319, B320, B321, B322, B323, B324, B325, B326, B327, B328, B329, B330, B331, B332, B333, B334, B335, B336, B337, B338, B339, B340, B341, B342, B343, B344, B345, B346, B347, B348, B349, B350, B351, B352, B353, B354, B355, B356, B357, B358, B359, B360, B361, B362, B363, B364, B365, B366, B367, B368, B369, B370, B371, B372, B373, B374, B375, B376, B377, B378, B379, B380, B381, B382, B383, B384, B385, B386, B387, B388, B389, B390, B391, B392, B393, B394, B395, B396, B397, B398, B399, B400, B401, B402, B403, B404, B405, B406, B407, B408, B409, B410, B411, B412, B413, B414, B415, B416, B417, B418, B419, B420, B421, B422, B423, B424, B425, B426, B427, B428, B429, B430, B431, B432, B433, B434 -->

<!-- branch-map: {"version":1,"mode":"84e2b784dfa72e3e8902ebfe","ignored":["015e7cc1f70fcdd712346365","0175f619feda5d27003bc003","0190c11ab91236c10454e1cf","02342d8af1a9f37a0c97dc34","0254396c5d028d2f3712d502","0279c3a5084ac251ad48bc13","027ee05df2b1a9151f5f890d","03242caddc18451dde5ea2df","0381e0b5c0541a0f8b8f7e2e","06f51ba75f89bf366142a600","073513f6f1b70171dc9c0ebb","07798a73b76be9be321fe554","07ea72b6385b969434cad9c8","08711ac424429d1ad1996f1d","08f3d8e33501adcd8d819b9c","0abbb745a538ce7a3ea028da","0ad66926f863d23d4f90618c","0b186b639b47ebe0db4c29b8","0b885b79ea2771abfd593877","0c25fa0302f80f6f2ca5ab5f","0c9bed89b4692486e66abf3e","0caae0497ebc5b8c0360f75e","0ce81223a1aac2d8683dcaa1","0d3ba2d6368b9e89678cf9eb","0d546a6608ff73e184969719","0dc2a07a3f3a3a7823120511","0e0b758b871bdede726faa76","0ec31bc2e4b817d7a94c1b61","0fc258a6e207b0f4840241e3","1143b896ae53d54a1e791207","11b70c15e2749dbae3d8e754","11dc9dac443667e428ee7670","11f9c9e2ff87b6c09a99c879","12eef386a023990805e97345","158f443613e9ee21f792cc22","171fc587ab783ca3f9898f37","17bdcfde74d5deeda1eb8f5a","18381285c2c2727f153c3a2f","184b6ed640d880e0465f71e7","189c7251af26352812aafcbd","18d5eb81bff6b4491bdd17ec","1a5fb7e78f71c34ee6fc32db","1b02bd524961cbeeb1cc78e3","1b50e23bfe280d4d4eeca017","1bbaa01d23f959e6e17e0ffc","1d9f84747ff3b5d90996e487","1e24a0e19b7d7ea136e4ff48","1eee4dc34d5689f7432029d5","1efc53fdd0bba65124dacc8d","1efd824a3ad2b60bc6f5e705","1f6a4766eb917d91efdc538b","21aaaeb11be3b9eb9f1c2107","21c0893dc3785f87e25622e9","222c799ecf9abe2ae67f888d","230f7943a84b76088140326b","23d0ffd016af2f8ab40f7e3f","2603f7a9556167073be9f80e","2606cdaa080d1a7beed93d5b","2696a69494731d88c84bada9","26d9928de0f84d373b00352e","26dd2c4aa3512334c56f7744","26eda8412fb1ed67a11b5856","273971cff7d5128c8ef05362","2787c6e5df579b7b48cf4202","2880bdbfe7d7390d99822651","295e30ac150ed4d4fa1bbd44","2979c63a92bb7c6343c43ca1","298812452840953d716ffd8d","29c0472600178931a13f2f65","2ba6d719b49195af834d44eb","2beb8480276b8299029e3c58","2cbe8da6c9f0f97f240c8a35","2fe4f78d970fe7bbee81db6e","30acb8e4ea020cfefdeb3ffe","319db0aadf0eb1fe02b327d4","31bbdfa67623252eb2be2c09","321ce1fbcdf65b14dea8b4d2","3264cbedebf4893186bc9e35","337afe21e6518c168afd26e1","33c4956078c2070245c0c6ce","34d7498ffed7b53a88e06c6e","36b416094c51feffc8c53428","36d90a58f37682f41ceba4d3","3765615c70627fb451b79fc9","3783411a1541e998aaf9e161","37fe73e44b0409a2489807a0","38131cfd76908782b689deb5","38d40ab80eaedd0917e3cdb2","38f5e5c62e7577bc147b5ff8","3a923ef6f4d37f7d8f1e24d8","3c28d0e9d9e76c2fe6ce2d0b","3d189628b9cdf9f8d372a263","3d31f1f68b29f6274c81fe22","3f149590fab15d54508bee16","3f4beaf5ea924971f62fea1d","4020addf432f6bb34d8fb4df","40573b200dbcb31f18d90d5f","410f8a94430833423a0a96ab","414a0259f048944f34fb70b8","42d2f48a11b6ce916b1e71ed","42f1b74ffde59257c9696b41","43edbb22018b0602d6022d9f","44f16ce38e4076a1a59c6fb0","450fbb249cbe4f2aa13b969c","453d6e0368066948b09f8175","45943b4e81ff9472c21ffafc","4871d4ed25c33ad663de1ebf","493d866c3a2ee41ac5796e87","4969011ba8e4170692876f09","4970f8e39db21d47a3788cc1","4ad528a2be646badf53a782e","4b090f30b69b285c4e4c12e8","4b3ef23c9a9bdd14f7013992","4b691e309cf8ac5db2bdb8b1","4bd21fb163dd5dc1fd903823","4e6a26bc0d19d69ff37fca99","4ee983b4f7f8fb6332d2281f","4f0d27de947107476d7e120d","4faed121723594ca8b1d63d7","5014f549a9f569c00fbcf0d6","511c42bfffd53e831966a385","51a4210984d337e1318b9375","52ccfcc36f52154672086a72","52cd7429fb86950bb7c3e6f2","5316123b123f7014b835c4e8","5369fb664677015d529fe90f","548327a33bab98e021b82d8b","552809114531bb6cfa734f0b","56384bb67cd5234a0412ea04","5763466f03b8d2e32c200980","57b04e589266ab5755381110","586f128330dfa011563d8d44","591151d215624a02525d37ef","59c41494d611040ae6544450","5a80bf8976cb39fdca1da9f5","5a849236cd32076662f87f65","5adcfbc66c5853d8fc352d34","5d25da28b44bb569144b30dc","5d8b0cfb94ad09cbf41b89c1","5eae1d0ebe6610479ab9bf11","5efb47a6f6447de8015caaf0","600c57b889b8764f21a31093","62d7fc268f4341eac719e72e","6305f2ced3ef041f4a53db56","6373071873deebe28528fc54","64048bc564c50352d8c1fc61","6478e83887547186797389c1","6601de47a30e7aabfb5c953c","662b99149b9122dd4fcebcca","664fbf1d77172a506b66dacf","668eae2d5b299d14a6f343e5","66e6a4e9853f8360031c3012","674728c2ded84ae053fdb4e0","693b6dcb6915d8dac6d2f77c","698f01ba7f93f612a2d2c351","6a1ab126f8ad8a990ad36b82","6a43f85efa82780e88852dda","6b5e3a0181c02bc91e281388","6caf6ac7f0e093a7faabab02","6e70bcce43f4f25e5382aa10","6e79f82c1b912befd7e29c87","6f52a037f2f4e57cede5b13d","6fb610c02f6654a573e17a98","70183147aa154c83c3267d11","701c818bb470e80ceee731c7","712e95277999622c1a68328d","719d018dbeb5f63b34d9d1bb","72e69d2e339d2d0bea70f320","72f01c72e2033729fd209b44","730413ca8049e64b25e8f83a","759d83cd742028e17f1e678a","76fe1e8c7180d61ad43e2132","77704a059d3d0e32ceab3a1b","780073b8a19bba1283706f0e","7aab30138844d54138c3ef69","7f84f167371405a64264e1d6","8015aab6a71ba002aa3c4959","8038558153093f1c53380d0e","8182a230619125e89929cc3c","820080e7ba0640ec98ab11bf","8288ba5a9ec7c63d66695e93","82c247bfea383ca3697d6a08","839c6e6d81342a10cf45d019","8445f817cd7b01ed550b391b","84ee680eaf5417d1944b64d5","852c787c5eade34e2a497830","859b7c5e16a64e0ac5b730bd","88a5ad053673eb10317e41b9","88e51cc6942d3bbb03be0413","89b87f869cf40521428aaedb","8b72acecbe238576766ef378","8bcc34af29ba393bca0ad1c1","8ce3d78bee8c9dc74fb80b9e","8df2a01b34c20f34ed077613","8f330515b28adbae3efc65fb","90fa3040eac61bfd59ac34c7","91410ab263f3f474feb4fbf1","91721057b86a1ca2b0f060e3","92406158a842268e3b9a9c67","92b778ceea2f87dc3eeff856","92e9327a6f66d60af71c2f94","93998147e19530e3edd168cd","93bf546cf8b07ac970342595","962a7fd48e4758088c42d838","963604ee9e08ea9044b42112","966ae203d2889d7fc65313e6","98247a99925bfef891fd7a63","983a97a3f17e023fa17f98cb","98864b4f75ce2ca09e17a826","9988ec16973a00d5b1390fe3","99b39bd18afc5176f86fc8bf","9ae09ca87c1b8a1fed637fb9","9b778ca84e7f797fc2511f81","9bc37c97e47a9377ca3c484a","9fb8ed48cea5677189744eb4","a00aeeb46665e07b66df22ac","a0eb5cfadd99d8b95d8a082c","a1f52726fed700fa523f8c2d","a2bb34edef8079b2a8e86f59","a34276b51bdcf45cd9114d18","a3852432dc681e04396d09a8","a559ac37072cc9511c6593f4","a6b5b27883d0a90fd15bf2af","a6fb2bc936556e0b0a8ce4b6","a77011871fb595aed7183719","a7b3fd8d445c11f9c254b87d","a7ecb8546bb05599955f9b36","a85fdb16f18ac206d9aa0583","a9cd12c9560f528a631de57a","aa87884f8ca61d1764a4e8a0","ac4df88f7077345d140d8a8f","ad17937d154b7923befb01a5","ad29c3d4b5e4f26dabcd577b","af723a4230db5afa82b34f63","b02ab4150e91c348a0ca0d34","b0f263680440076478c37d67","b16aaa07ece64b99c159322c","b224c8d5f86d99a640866117","b2258914493b67c8f5f4fd6a","b2d7e53df7dd11e4260f4337","b4a065fdfd791f3a9b5858f9","b4a99ce48856f6a57d8abd90","b4b2695291d59df9f6fc784b","b53a43c7e2c18d3245fab6b4","b7966abf23470b26b29af85d","b7fdab1bba8966ff9167e01b","b83fbc46568e2943d32a1140","b88e7d98d0647ee6f4354f81","b8d5a0df5c9b1865695d3865","b99b4b6d48a71065a2ae512e","b9c5322ad9dae050c9e637f5","b9d58db3501c02119e65143d","bba20d78d0d889447f76e013","bbfb1e604f15492927d6065c","bc25a7fed051d05e3056c07b","bca689cdde5d7b5483eccf0e","bda5bbe3d327f1c386ec6db9","bde013acdf1227a611ab5ffd","bedf8e04b1ad176f06c9d97c","beee2d2201fa5774f402fd1d","bf27caf66a9490765823ca8b","bf45b9e7ad577e046668407e","bf80e8b24495dfb40fc7ff80","c15ab54ecd17566d02f07da8","c388935e26644d5abdbbb96a","c401e1894dafab95c12fb212","c443db9248ee2242600c691d","c50d19d62cc823f41f880cc3","c726aad77365d0dc5b340975","c8cf382950a49bba1094e37d","c8f429ae9e4654b20e695bfc","ca084524a19e72822d0660ba","ca6df2bb6baba9cea0b56784","cb0eaa4308ae0a6c87556eb3","cb3837f9af099247e19d2329","cb8d41ee5eea79a3b6616733","cbb56cb682c5b619371b9644","cce79b9dbf317adf6f6a9eab","cd6023648eeda8a4b55d478f","cdfb622e4fb39d8f310ade88","cf5d1ef405477c532bd22ee8","cf95b1773438f0d01d0fbc4d","cfbc2e27c23d48709d1454b5","cfeb051b7cf92042cbee8668","d0e5860a5c29ba88b51e2ace","d2351b9f88212f37146c2eb0","d4f35f9fba2ebdf85046ccea","d510f51a70b4fb818c7ca420","d612dd4fa173dd78d216c37c","d6649aae9fb719002b654765","d6a69cdaa41dba910c09d1ac","d83ffd935029b7376d778208","d86a5b213066934351815b7c","d888b85c7121fb1488af8a78","d9fcb5afeadbdfa18b98d6ca","da62b572b384b556098c0aa8","db0db57b67ce3f283a1e4766","db58d23807a080bc2c3b9371","db7c9aafb49ab32d57cdb4f3","dc60b7f7cd6440e6bb1ce437","dc6f5c1936e5bb498e0614b2","dcf0f1f69eb587cd3aa17239","df46d25e52b499ff17a0c36b","e1e3bc87590b3d46832efebf","e1e5e680a5ff0db86910e113","e2491a655501789fa55a8c17","e2aef306fe1f1d58b958d1d1","e2e431550a97aa007bdb7134","e38745d1f87aff876740d51c","e3d7805ee145b3e637d8eca0","e4739b4bf3f45f1ab4955564","e49cb14ca43e19dc7728a5f3","e60af4ddb975dad3d84cc837","e61a0ac76dc0f0e46e28a862","e677e353c181f75f00ddbcf1","e6b3471c5f4b198efb35b43f","e6ec1a695eff590b6fd0d65c","e816df6604a722edf0109e41","e85aa2240569acdb9f443bf2","e9c3acbc4e74bde7f08e3839","eadd7fd4a6aab330f04435de","eb06ac1bf80dcffdd18b4fdb","ecefdfbe9e6f73fd8e859376","ede512995a68a40a203dee2c","eef48b145c49510f67e41f86","f1d91d12e249aa14f3a9ce9a","f31d1bc1d5c88b4739a4a11a","f4362781196b53b8cee5e02c","f488e5bb9ce3dd649236e82a","f588847ff23cc91747cdaf6c","f5b3c64bbcf48f279a4d760a","f69df8df5e41651943f81a01","f6d393588040ad8af621cc76","f74c748aa1b1eb50cd551bd4","f75649117c24e3d2c56d8b26","f76e3e3505b04e288fbac430","f8b865def9121eda69040b49","f90655903f1e056861edfb6a","f94caa904f1cbbdf4f4d0bd3","faed91d400c9d20f7a0f053b","fd5f5bbe64e2b3aca5bd98e8","fe09445c7e5bc05b903eaec3","ff102508402aeb4fbfe3a2e6","ffd6ba4fe6d55a22ccd76007"],"rows":{"B01":["2319c1bf2649cae473e26da0","a5b261a177bca2d2ae4b0884"],"B02":["2319c1bf2649cae473e26da0","b246a7af512ecfa149fb1570"],"B03":["4326e4024772046c2f7b4fb8","5ad52a66ba0f0108f24e9888"],"B04":["5be1b7f9836fd4b68da1d4b7","3e8a3e96d5d26654792b3f00"],"B05":["2319c1bf2649cae473e26da0","ab4a1d875e7587da86bf2cae"],"B06":["2319c1bf2649cae473e26da0","c3d24b1b45378a784b9634ed"],"B07":["2319c1bf2649cae473e26da0","585f0d16882a3a6ee79960dc"],"B08":["4326e4024772046c2f7b4fb8","80f6a1ceaf0cf78ca95ee84a"],"B09":["2319c1bf2649cae473e26da0","99a7f8859ca4b7690bd643bf"],"B10":["2319c1bf2649cae473e26da0","6ee41215668dcc6b21943ef4"],"B11":["2319c1bf2649cae473e26da0","7dbf45c045c55c8eaaeca9e6"],"B12":["2319c1bf2649cae473e26da0","e2b673c02c1016082ab0c0f0"],"B13":["2319c1bf2649cae473e26da0","ab08eefdb8d250502347aad4"],"B14":["2319c1bf2649cae473e26da0","b4311d74276693c1e783f13b"],"B15":["4326e4024772046c2f7b4fb8","d1963aca43230ea76c5414b5"],"B16":["5be1b7f9836fd4b68da1d4b7","80bfbec179847e016cb511b7"],"B17":["4326e4024772046c2f7b4fb8","f244d79d6695518402a86243"],"B18":["3f6152342a7a18713edd4437","0063eee3bde5bc96c216baa0"],"B19":["3f6152342a7a18713edd4437","af20d53c910f11c71772afb1"],"B20":["3f6152342a7a18713edd4437","2b3e3cc8a3efef0757efcf6e"],"B21":["5be1b7f9836fd4b68da1d4b7","9c1c26c831c4866a7e862436"],"B179":["bb14df23d287437ea2076ea6","f2d7b77f2294fca03b35f0d5"],"B180":["bb14df23d287437ea2076ea6","b10082512ad30b63cc3284b8"],"B201":["3f5ba4772726118f7f1eef3a","2983372240a5f6da1bbc2de0"],"B202":["3f5ba4772726118f7f1eef3a","ceea5c401fb4ae9b22f8062b"],"B203":["70870c940ad5ae87be0c71bc","05f64e7a03c181b4a6fb0d59"],"B204":["70870c940ad5ae87be0c71bc","00b52605159ecf4a4750769d"],"B205":["3f5ba4772726118f7f1eef3a","e97daf6779c917bb8b71e8ad"],"B206":["70870c940ad5ae87be0c71bc","902b25d789df2d61cb4b9065"],"B207":["70870c940ad5ae87be0c71bc","d146c18f56f71d2c68c8f3ea"],"B208":["70870c940ad5ae87be0c71bc","b45205504cef542932d789c2"],"B209":["70870c940ad5ae87be0c71bc","838da4b615bd7633f5680d18"],"B210":["3f5ba4772726118f7f1eef3a","e4a032bf054748ca87140034"],"B214":["44356f5a2aff86c6531dd166","07fdbee52db38a0264cb578c"],"B215":["44356f5a2aff86c6531dd166","c41f2612728daa482ff5fcca"],"B216":["8040506b24c9cef97928eac3","1e16c3f65f9817ac2372b89f"],"B217":["8040506b24c9cef97928eac3","6f663887632219f250cb9a1b"],"B218":["8040506b24c9cef97928eac3","28094b569927a73befc2c950"],"B219":["44356f5a2aff86c6531dd166","1c71274809e67884fc87a9a3"],"B220":["44356f5a2aff86c6531dd166","4617625eddced2d57f31b5c6"],"B221":["44356f5a2aff86c6531dd166","0493852eede7ed5324465bc9"],"B222":["8040506b24c9cef97928eac3","f441295eafee8d1383a9e6fd"],"B223":["44356f5a2aff86c6531dd166","92819023ad36a9f8b08e7774"],"B224":["8040506b24c9cef97928eac3","47ed204bdf60acb0b441aca2"],"B225":["44356f5a2aff86c6531dd166","f5703ef4b518a504ab15546b"],"B226":["44356f5a2aff86c6531dd166","6791a64cde8c7d351798416e"],"B227":["44356f5a2aff86c6531dd166","afabd6a6dd4fe06716e9162b"],"B228":["44356f5a2aff86c6531dd166","8068e31cc6741f876bdab0ca"],"B229":["d9663d28e319e89f55d63192","c71fd84fc0f88014b1763b03"],"B230":["8040506b24c9cef97928eac3","560b6567ab3a6afc8c7a03c5"],"B231":["d9663d28e319e89f55d63192","055d7397aeca248dc05f2c0a"],"B232":["d9663d28e319e89f55d63192","8ad6cb955703d2eb4af35b1f"],"B233":["44356f5a2aff86c6531dd166","800ddfd2a58e51ad2751cdb2"],"B234":["44356f5a2aff86c6531dd166","544e980960c96523f1cbd7db"],"B235":["44356f5a2aff86c6531dd166","a1cab080229cd336cac35007"],"B236":["44356f5a2aff86c6531dd166","ca9f9c9aa53688f3c98df594"],"B237":["8040506b24c9cef97928eac3","a3db176c94e0ae353912aa0c"],"B238":["44356f5a2aff86c6531dd166","eead298dd07d386b4f50d345"],"B239":["44356f5a2aff86c6531dd166","a7c75a86d4fdd8504828302c"],"B240":["8040506b24c9cef97928eac3","fa55ee8ef361220bc780e49a"],"B241":["d9663d28e319e89f55d63192","c403cffac014a07be649b4dd"],"B242":["d9663d28e319e89f55d63192","942e4417524216e1ec43d3e8"],"B243":["8040506b24c9cef97928eac3","81190d954d69452b9836050f"],"B244":["8040506b24c9cef97928eac3","e5dbdcff807e1e7b4ea05ab1"],"B245":["44356f5a2aff86c6531dd166","bd31d1da83a1b88f176ce5c0"],"B246":["d9663d28e319e89f55d63192","c8275ed16171bc3d55b0ef9c"],"B247":["d9663d28e319e89f55d63192","0fbdc2ceaddf442cfdea046c"],"B248":["fc475ecbbc014f0548bd9534","d2b23bb282e97529df3d45af"],"B249":["fc475ecbbc014f0548bd9534","4617625eddced2d57f31b5c6"],"B250":["fc475ecbbc014f0548bd9534","ce0c04f1dcf6dc40ef15437c"],"B251":["fc475ecbbc014f0548bd9534","8068e31cc6741f876bdab0ca"],"B252":["e10a933ef2e1cecd483d021a","818fd7ac64c754483bfa05fa"],"B253":["fc475ecbbc014f0548bd9534","7f26fbbaea78bca07e3aa23b"],"B254":["e10a933ef2e1cecd483d021a","b33732b51f625aadb83470a4"],"B255":["e10a933ef2e1cecd483d021a","d86897693698129ad1eb4a69"],"B256":["fc475ecbbc014f0548bd9534","de86c2624bd1981cd98caced"],"B257":["fc475ecbbc014f0548bd9534","23a472eb791be6aafc060739"],"B258":["fc475ecbbc014f0548bd9534","54201d42d376d1aac211a752"],"B259":["fc475ecbbc014f0548bd9534","288bdfca680f2909d59c2603"],"B260":["d370eca96498ea243d149012","dc1906c2e4eecdece916f663"],"B261":["d370eca96498ea243d149012","b10223d991ffc1be85a4b077"],"B268":["e48c55dbe564213b0953e770","6da0fbba7c9fb7de5ffee64f"],"B269":["e48c55dbe564213b0953e770","25dedaf5fa61f38c3018823c"],"B270":["329d9d7199f2f5d50c7b5abd","a519017556929b31db3280c5"],"B271":["329d9d7199f2f5d50c7b5abd","ea005b0899d6b54d9c8f8da2"],"B272":["329d9d7199f2f5d50c7b5abd","9f7b92d2102a51ec4c2feb3b"],"B273":["329d9d7199f2f5d50c7b5abd","fcfbf26be4d35d2fd8db602e"],"B274":["329d9d7199f2f5d50c7b5abd","0aca03954af2cb3d6d19e1b1"],"B275":["329d9d7199f2f5d50c7b5abd","3b5a2614690eb2b6e7b1f47c"],"B276":["329d9d7199f2f5d50c7b5abd","7c70c746ead290441a7366d6"],"B435":["61ddd46eec46f9bcf2f6a5c3","9cfc2fb92bcdfd06ec3ac4bd"],"B436":["61ddd46eec46f9bcf2f6a5c3","97fe9ce0fdf44238a0498f41"],"B437":["61ddd46eec46f9bcf2f6a5c3","53edf5cf95f21b3847c092d3"],"B438":["61ddd46eec46f9bcf2f6a5c3","a313872d5c3795266cf82de4"],"B439":["61ddd46eec46f9bcf2f6a5c3","23c03440e010da6a0b8b82a2"],"B440":["61ddd46eec46f9bcf2f6a5c3","6296e816b057ce567bd0a08c"],"B441":["61ddd46eec46f9bcf2f6a5c3","3edb3a37582d5e9f61d09e7e"],"B442":["02705eb3a81edf795e9e1148","33cb19657a8c5a11a37e993d"],"B443":["02705eb3a81edf795e9e1148","56c68e4aa54066ea72ffc9a2"],"B444":["02705eb3a81edf795e9e1148","8d52f8b5a4acb732f3f57f66"],"B445":["02705eb3a81edf795e9e1148","037fff7e616f243b48a04766"],"B446":["02705eb3a81edf795e9e1148","654f27f21679204c09a7f4af"],"B447":["02705eb3a81edf795e9e1148","a972ed4acf18dbc23320f039"],"B448":["02705eb3a81edf795e9e1148","5bf340f1ad4eb76d04c8ddd4"],"B449":["02705eb3a81edf795e9e1148","7b95a09aa9519fef2ab77080"],"B450":["c6bdcc9320f20d329ab2ca3f","bfd2177741f5b73c28ba832a"],"B451":["c6bdcc9320f20d329ab2ca3f","53cd40c893da2a0194c64ab4"],"B452":["c6bdcc9320f20d329ab2ca3f","0bfb26e52e46080c03145191"],"B453":["c6bdcc9320f20d329ab2ca3f","929bf325ed8bd5de15eb3901"],"B454":["c6bdcc9320f20d329ab2ca3f","fff74fdcbd8e89e6440bfdf9"],"B455":["c6bdcc9320f20d329ab2ca3f","7e1c639a6e8d3d7a5d7deb02"],"B456":["c6bdcc9320f20d329ab2ca3f","3db9f4ef15cad8e33a13ce3e"],"B457":["451f1337e1c4062040384a4e","c190205f7972a97690d25df5"],"B458":["451f1337e1c4062040384a4e","ac4d2a203465d4900dcbcafe"],"B459":["451f1337e1c4062040384a4e","7c6502287647f9654ead34eb"],"B460":["451f1337e1c4062040384a4e","6d34ebd6d48f86dd88ac5e40"],"B461":["451f1337e1c4062040384a4e","7ca6fc9be3277eea152f33a5"],"B462":["451f1337e1c4062040384a4e","80c7d913e73971b165113c7a"],"B463":["451f1337e1c4062040384a4e","bd287dd9d2a6ee3e6348e28e"],"B464":["451f1337e1c4062040384a4e","0f0cded900a9ee5750e26389"]}} -->
<!-- generated: 3cbaca444ece0ea7c6f96d0691fc12ff3de83b0b @ 2026-12-26 -->
<!-- study:end -->
