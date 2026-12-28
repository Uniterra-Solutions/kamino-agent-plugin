# host-signer

`uniclaviger-host-signer` (binary `uniclaviger-signer`) is the independent Signer Host: `serve`/`unlock`/`lock`/`status`, separated Unix sign socket (`GetIdentity`/`SignMessage`) and control socket (`Unlock`/`Lock`/`Status`), cached unlock state machine (Locked/Unlocked, idle timeout default 300s 1..=86400, explicit lock/SIGTERM/SIGINT/key-file inode/mtime/size change clears EVP_PKEY), unlock failure count and cooldown (default 5 attempts/30s), peer UID check, 0700/0600 socket permissions and audit; does not depend on CLI Host, does not support OS keychain or hardware wallet (provider `hardware` keeps only enum/error codes and fails closed).

## Entries and contracts

- Binary/commands: `src/main.rs` (`run_serve`/`run_unlock`/`run_lock`/`run_status`); server: `src/server.rs` (`serve`, sign/control connection handling, `unlock_command`/`lock_command`/`status_command`); engine: `src/engine.rs` (`validate`/`unlock`/`sign`/`tick`/`Locked`/`Unlocked` state machine).
- Passphrase is read only from `--passphrase-fd <n>` or `/dev/tty` (echo disabled), sent once over the control socket, never accepted as argv/env/file string; immediately zeroized at both ends and attempts mlock.
- The scanner does not expand this repository's `machine!`; tables retain observable branches of CLI args/startup, connection handling, and engine state transitions.

<!-- study:begin -->

## Branches

| id | branch | behaviour (observable) | trigger (citation) | site | example | notes |
| --- | --- | --- | --- | --- | --- | --- |
| `B12` | sign_socket as_str guard | when `self.sign_socket.as_str() == self.control_socket.as_str()` holds; caller receives `Err(WriteErrorCode::ContractViolation)` | `self.sign_socket.as_str() == self.control_socket.as_str()` | `crates/host/signer/src/engine.rs:188` | input with `self.sign_socket.as_str() == self.control_socket.as_str()` true | state |
| `B13` | key_path is_absolute guard | when `!self.key_path.is_absolute() \|\| self.key_path.to_string_lossy().contains('\0')` holds; caller receives `Err(WriteErrorCode::ContractViolation)` | `!self.key_path.is_absolute() \|\| self.key_path.to_string_lossy().contains('\0')` | `crates/host/signer/src/engine.rs:191` | input with `!self.key_path.is_absolute() \|\| self.key_path.to_string_los…` true | impure ; partial: helper is_absolute |
| `B14` | provider SignerProvider guard | when `self.provider != SignerProvider::OpenSsl` holds; caller receives `Err(WriteErrorCode::HardwareSignerUnavailable)` | `self.provider != SignerProvider::OpenSsl` | `crates/host/signer/src/engine.rs:194` | input with `self.provider != SignerProvider::OpenSsl` true | state |
| `B15` | MIN_IDLE_TIMEOUT_SECS MAX_IDLE_TIMEOUT_… | when `!(MIN_IDLE_TIMEOUT_SECS..=MAX_IDLE_TIMEOUT_SECS).contains(&self.idle_timeout_secs) \|\| !(MIN_MAX_FRA…` holds; caller receives `Err(WriteErrorCode::ContractViolation)` | `!(MIN_IDLE_TIMEOUT_SECS..=MAX_IDLE_TIMEOUT_SECS).contains(&self.idle_timeout_secs)             \|\| !(MIN_MAX_FRAME_BYTES..=MAX_MAX_FRAME_BYTES).contains(&self.max_frame_bytes)             \|\| !(MIN_MAX_UNLOCK_ATTEMPTS..=MAX_MAX_UNLOCK_ATTEMPTS)                 .contains(&self.max_unlock_attempts)             \|\| !(MIN_COOLDOWN_SECS..=MAX_COOLDOWN_SECS).contains(&self.cooldown_secs)             \|\| !(MIN_SOCKET_TIMEOUT_SECS..=MAX_SOCKET_TIMEOUT_SECS)                 .contains(&self.socket_timeout_secs)` | `crates/host/signer/src/engine.rs:197` | input with `!(MIN_IDLE_TIMEOUT_SECS..=MAX_IDLE_TIMEOUT_SECS).contains(&…` true | impure ; partial: external read MAX_COOLDOWN_SECS,MAX_IDLE_TIMEOUT_SECS |
| `B24` | signer_unlock_flow State guard | when `self.state != signer_unlock_flow::State::Unlocked` holds; caller receives `false` | `self.state != signer_unlock_flow::State::Unlocked` | `crates/host/signer/src/engine.rs:396` | input with `self.state != signer_unlock_flow::State::Unlocked` true | state |
| `B25` | Ok arm | value matches `Ok(current) if current == self.key_snapshot`; enters this arm and continues | `Ok(current) if current == self.key_snapshot` | `crates/host/signer/src/engine.rs:400` | a value like `Ok(current) if current == self.key_snapshot` | impure ; partial: helper key_file_snapshot |
| `B26` | default arm | value matches `_`; caller receives `true` | `_` | `crates/host/signer/src/engine.rs:401` | a value like `_` | impure ; partial: helper key_file_snapshot |
| `B27` | idle_deadline_ms is_some_and guard | when `self .idle_deadline_ms .is_some_and(\|deadline\| now_ms >= deadline)` holds; caller receives `true` | `self             .idle_deadline_ms             .is_some_and(\|deadline\| now_ms >= deadline)` | `crates/host/signer/src/engine.rs:406` | input with `self .idle_deadline_ms .is_some_and(\|deadline\| now_ms >= de…` true | impure ; partial: helper closure_expression |
| `B28` | cooldown_until cooldown_until_ms guard | when `let Some(cooldown_until) = self.cooldown_until_ms` holds; caller receives `ControlResponse::Error(WriteErrorCode::TooManyUnlockAttempts)` | `let Some(cooldown_until) = self.cooldown_until_ms` | `crates/host/signer/src/engine.rs:418` | input with `let Some(cooldown_until) = self.cooldown_until_ms` true | state |
| `B29` | now_ms cooldown_until guard | when `now_ms < cooldown_until` holds; caller receives `ControlResponse::Error(WriteErrorCode::TooManyUnlockAttempts)` | `now_ms < cooldown_until` | `crates/host/signer/src/engine.rs:419` | input with `now_ms < cooldown_until` true | impure ; partial: external read cooldown_until |
| `B30` | signer_unlock_flow State guard | when `self.state == signer_unlock_flow::State::Unlocked` holds; caller receives `ControlResponse::Unlocked` | `self.state == signer_unlock_flow::State::Unlocked` | `crates/host/signer/src/engine.rs:431` | input with `self.state == signer_unlock_flow::State::Unlocked` true | state |
| `B31` | Ok arm | value matches `Ok(key)`; arm updates: self.key_snapshot = key.snapshot().clone() | `Ok(key)` | `crates/host/signer/src/engine.rs:443` | a value like `Ok(key)` | impure ; partial: helper key_path |
| `B32` | Err arm | value matches `Err(code)`; arm updates: self.failed_unlock_attempts = self.failed_unlock_attempts.saturating_add(1) | `Err(code)` | `crates/host/signer/src/engine.rs:455` | a value like `Err(code)` | impure ; partial: helper key_path |
| `B33` | failed_unlock_attempts config guard | when `self.failed_unlock_attempts >= self.config.max_unlock_attempts` holds; state updates: self.cooldown_until_ms = Some(now_ms.saturating_add(self.config.cooldown_ms())) | `self.failed_unlock_attempts >= self.config.max_unlock_attempts` | `crates/host/signer/src/engine.rs:459` | input with `self.failed_unlock_attempts >= self.config.max_unlock_attem…` true | state |
| `B34` | signer_unlock_flow State guard | when `self.state != signer_unlock_flow::State::Unlocked` holds; caller receives `SignerResponse::Error(WriteErrorCode::SignerLocked)` | `self.state != signer_unlock_flow::State::Unlocked` | `crates/host/signer/src/engine.rs:473` | input with `self.state != signer_unlock_flow::State::Unlocked` true | state |
| `B35` | config provider guard | when `self.config.provider != SignerProvider::OpenSsl` holds; caller receives `SignerResponse::Error(code)` | `self.config.provider != SignerProvider::OpenSsl` | `crates/host/signer/src/engine.rs:481` | input with `self.config.provider != SignerProvider::OpenSsl` true | state |
| `B36` | config provider guard | when `self.config.provider == SignerProvider::Hardware` holds; takes this branch and continues with the branch result | `self.config.provider == SignerProvider::Hardware` | `crates/host/signer/src/engine.rs:482` | input with `self.config.provider == SignerProvider::Hardware` true | state |
| `B37` | fallback branch | when no earlier guard holds; takes this branch and continues with the branch result | `!(self.config.provider == SignerProvider::Hardware)` | `crates/host/signer/src/engine.rs:484` | input that matches none of the earlier predicates | state |
| `B38` | request network guard | when `request.network() != Network::MainnetBeta` holds; caller receives `SignerResponse::Error(WriteErrorCode::UnsupportedNetwork)` | `request.network() != Network::MainnetBeta` | `crates/host/signer/src/engine.rs:497` | input with `request.network() != Network::MainnetBeta` true | impure ; partial: helper network |
| `B39` | request message_bytes guard | when `request.message_bytes().is_empty() \|\| request.message_bytes().len() > MAX_TRANSACTION_BYTES \|\| requ…` holds; caller receives `SignerResponse::Error(WriteErrorCode::ContractViolation)` | `request.message_bytes().is_empty()             \|\| request.message_bytes().len() > MAX_TRANSACTION_BYTES             \|\| request.request_id().0.is_empty()             \|\| request.context().is_empty()` | `crates/host/signer/src/engine.rs:505` | input with `request.message_bytes().is_empty() \|\| request.message_bytes…` true | impure ; partial: external read MAX_TRANSACTION_BYTES |
| `B40` | request message_digest guard | when `request.message_digest().bytes() != expected` holds; caller receives `SignerResponse::Error(WriteErrorCode::ContractViolation)` | `request.message_digest().bytes() != expected` | `crates/host/signer/src/engine.rs:520` | input with `request.message_digest().bytes() != expected` true | impure ; partial: helper bytes |
| `B41` | missing value | when `let Some(key) = self.unlocked.as_ref() else` does not match; caller receives `SignerResponse::Error(WriteErrorCode::SignerLocked)` | `let Some(key) = self.unlocked.as_ref() else` | `crates/host/signer/src/engine.rs:528` | input missing `let Some(key) = self.unlocked.as_ref() else` | state |
| `B42` | Ok arm | value matches `Ok(signature)`; arm yields `signature` | `Ok(signature)` | `crates/host/signer/src/engine.rs:538` | a value like `Ok(signature)` | impure ; partial: external read key |
| `B43` | Err arm | value matches `Err(code)`; caller receives `SignerResponse::Error(code)` | `Err(code)` | `crates/host/signer/src/engine.rs:539` | a value like `Err(code)` | impure ; partial: external read key |
| `B44` | Ok arm | value matches `Ok(signed)`; arm yields `signed` | `Ok(signed)` | `crates/host/signer/src/engine.rs:556` | a value like `Ok(signed)` | impure ; partial: external read key |
| `B45` | Err arm | value matches `Err(_)`; caller receives `SignerResponse::Error(WriteErrorCode::ContractViolation)` | `Err(_)` | `crates/host/signer/src/engine.rs:557` | a value like `Err(_)` | impure ; partial: external read key |
| `B95` | index args | when `index < args.len()` holds; caller receives `Err(WriteErrorCode::ContractViolation)` | `index < args.len()` | `crates/host/signer/src/main.rs:112` | input with `index < args.len()` true | pure |
| `B96` | "--socket" arm | value matches `"--socket"`; arm updates: socket = Some(parse_socket(&value)?) | `"--socket"` | `crates/host/signer/src/main.rs:114` | a value like `"--socket"` | pure |
| `B97` | socket is_some guard | when `socket.is_some()` holds; caller receives `Err(WriteErrorCode::ContractViolation)` | `socket.is_some()` | `crates/host/signer/src/main.rs:115` | input with `socket.is_some()` true | pure |
| `B98` | propagate error | when `parse_socket_flag("socket", args, &mut index)?` fails; the error from `parse_socket_flag("socket", args, &mut index)` is propagated | `parse_socket_flag("socket", args, &mut index)?` | `crates/host/signer/src/main.rs:118` | dependency returns Err for `parse_socket_flag("socket", args, &mut index)?` | impure ; partial: helper parse_socket_flag |
| `B99` | propagate error | when `parse_socket(&value)?` fails; the error from `parse_socket(&value)` is propagated | `parse_socket(&value)?` | `crates/host/signer/src/main.rs:119` | dependency returns Err for `parse_socket(&value)?` | impure ; partial: external read value |
| `B100` | "--control-socket" arm | value matches `"--control-socket"`; arm updates: control_socket = Some(parse_socket(&value)?) | `"--control-socket"` | `crates/host/signer/src/main.rs:121` | a value like `"--control-socket"` | pure |
| `B101` | control_socket is_some guard | when `control_socket.is_some()` holds; caller receives `Err(WriteErrorCode::ContractViolation)` | `control_socket.is_some()` | `crates/host/signer/src/main.rs:122` | input with `control_socket.is_some()` true | pure |
| `B102` | propagate error | when `parse_socket_flag("control-socket", args, &mut index)?` fails; the error from `parse_socket_flag("control-socket", args, &mut index)` is propagated | `parse_socket_flag("control-socket", args, &mut index)?` | `crates/host/signer/src/main.rs:125` | dependency returns Err for `parse_socket_flag("control-socket", args, &mut index)?` | impure ; partial: helper parse_socket_flag |
| `B103` | propagate error | when `parse_socket(&value)?` fails; the error from `parse_socket(&value)` is propagated | `parse_socket(&value)?` | `crates/host/signer/src/main.rs:126` | dependency returns Err for `parse_socket(&value)?` | impure ; partial: external read value |
| `B104` | "--key" arm | value matches `"--key"`; arm updates: key = Some(PathBuf::from(value)) | `"--key"` | `crates/host/signer/src/main.rs:128` | a value like `"--key"` | pure |
| `B105` | key is_some guard | when `key.is_some()` holds; caller receives `Err(WriteErrorCode::ContractViolation)` | `key.is_some()` | `crates/host/signer/src/main.rs:129` | input with `key.is_some()` true | pure |
| `B106` | propagate error | when `parse_socket_flag("key", args, &mut index)?` fails; the error from `parse_socket_flag("key", args, &mut index)` is propagated | `parse_socket_flag("key", args, &mut index)?` | `crates/host/signer/src/main.rs:132` | dependency returns Err for `parse_socket_flag("key", args, &mut index)?` | impure ; partial: helper parse_socket_flag |
| `B107` | "--public-key" arm | value matches `"--public-key"`; arm updates: public_key = Some(parse_public_key(&value)?) | `"--public-key"` | `crates/host/signer/src/main.rs:135` | a value like `"--public-key"` | pure |
| `B108` | public_key is_some guard | when `public_key.is_some()` holds; caller receives `Err(WriteErrorCode::ContractViolation)` | `public_key.is_some()` | `crates/host/signer/src/main.rs:136` | input with `public_key.is_some()` true | pure |
| `B109` | propagate error | when `parse_socket_flag("public-key", args, &mut index)?` fails; the error from `parse_socket_flag("public-key", args, &mut index)` is propagated | `parse_socket_flag("public-key", args, &mut index)?` | `crates/host/signer/src/main.rs:139` | dependency returns Err for `parse_socket_flag("public-key", args, &mut index)?` | impure ; partial: helper parse_socket_flag |
| `B110` | propagate error | when `parse_public_key(&value)?` fails; the error from `parse_public_key(&value)` is propagated | `parse_public_key(&value)?` | `crates/host/signer/src/main.rs:140` | dependency returns Err for `parse_public_key(&value)?` | impure ; partial: external read value |
| `B111` | "--idle-timeout" arm | value matches `"--idle-timeout"`; arm updates: idle_timeout = Some(parse_u64(&value)?) | `"--idle-timeout"` | `crates/host/signer/src/main.rs:142` | a value like `"--idle-timeout"` | pure |
| `B112` | idle_timeout is_some guard | when `idle_timeout.is_some()` holds; caller receives `Err(WriteErrorCode::ContractViolation)` | `idle_timeout.is_some()` | `crates/host/signer/src/main.rs:143` | input with `idle_timeout.is_some()` true | pure |
| `B113` | propagate error | when `parse_socket_flag("idle-timeout", args, &mut index)?` fails; the error from `parse_socket_flag("idle-timeout", args, &mut index)` is propagated | `parse_socket_flag("idle-timeout", args, &mut index)?` | `crates/host/signer/src/main.rs:146` | dependency returns Err for `parse_socket_flag("idle-timeout", args, &mut index)?` | impure ; partial: helper parse_socket_flag |
| `B114` | propagate error | when `parse_u64(&value)?` fails; the error from `parse_u64(&value)` is propagated | `parse_u64(&value)?` | `crates/host/signer/src/main.rs:147` | dependency returns Err for `parse_u64(&value)?` | impure ; partial: external read value |
| `B115` | "--provider" arm | value matches `"--provider"`; arm updates: provider = Some(parse_provider(&value)?) | `"--provider"` | `crates/host/signer/src/main.rs:149` | a value like `"--provider"` | pure |
| `B116` | provider is_some guard | when `provider.is_some()` holds; caller receives `Err(WriteErrorCode::ContractViolation)` | `provider.is_some()` | `crates/host/signer/src/main.rs:150` | input with `provider.is_some()` true | pure |
| `B117` | propagate error | when `parse_socket_flag("provider", args, &mut index)?` fails; the error from `parse_socket_flag("provider", args, &mut index)` is propagated | `parse_socket_flag("provider", args, &mut index)?` | `crates/host/signer/src/main.rs:153` | dependency returns Err for `parse_socket_flag("provider", args, &mut index)?` | impure ; partial: helper parse_socket_flag |
| `B118` | propagate error | when `parse_provider(&value)?` fails; the error from `parse_provider(&value)` is propagated | `parse_provider(&value)?` | `crates/host/signer/src/main.rs:154` | dependency returns Err for `parse_provider(&value)?` | impure ; partial: external read value |
| `B119` | "--openssl-path" arm | value matches `"--openssl-path"`; arm updates: openssl_path = Some(PathBuf::from(value)) | `"--openssl-path"` | `crates/host/signer/src/main.rs:156` | a value like `"--openssl-path"` | pure |
| `B120` | openssl_path is_some guard | when `openssl_path.is_some()` holds; caller receives `Err(WriteErrorCode::ContractViolation)` | `openssl_path.is_some()` | `crates/host/signer/src/main.rs:157` | input with `openssl_path.is_some()` true | pure |
| `B121` | propagate error | when `parse_socket_flag("openssl-path", args, &mut index)?` fails; the error from `parse_socket_flag("openssl-path", args, &mut index)` is propagated | `parse_socket_flag("openssl-path", args, &mut index)?` | `crates/host/signer/src/main.rs:160` | dependency returns Err for `parse_socket_flag("openssl-path", args, &mut index)?` | impure ; partial: helper parse_socket_flag |
| `B122` | "--max-frame-bytes" arm | value matches `"--max-frame-bytes"`; arm updates: max_frame_bytes = Some(parse_u32(&value)?) | `"--max-frame-bytes"` | `crates/host/signer/src/main.rs:163` | a value like `"--max-frame-bytes"` | pure |
| `B123` | max_frame_bytes is_some guard | when `max_frame_bytes.is_some()` holds; caller receives `Err(WriteErrorCode::ContractViolation)` | `max_frame_bytes.is_some()` | `crates/host/signer/src/main.rs:164` | input with `max_frame_bytes.is_some()` true | pure |
| `B124` | propagate error | when `parse_socket_flag("max-frame-bytes", args, &mut index)?` fails; the error from `parse_socket_flag("max-frame-bytes", args, &mut index)` is propagated | `parse_socket_flag("max-frame-bytes", args, &mut index)?` | `crates/host/signer/src/main.rs:167` | dependency returns Err for `parse_socket_flag("max-frame-bytes", args, &mut index)?` | impure ; partial: helper parse_socket_flag |
| `B125` | propagate error | when `parse_u32(&value)?` fails; the error from `parse_u32(&value)` is propagated | `parse_u32(&value)?` | `crates/host/signer/src/main.rs:168` | dependency returns Err for `parse_u32(&value)?` | impure ; partial: external read value |
| `B126` | "--max-unlock-attempts" arm | value matches `"--max-unlock-attempts"`; arm updates: max_unlock_attempts = Some(parse_u32(&value)?) | `"--max-unlock-attempts"` | `crates/host/signer/src/main.rs:170` | a value like `"--max-unlock-attempts"` | pure |
| `B127` | max_unlock_attempts is_some guard | when `max_unlock_attempts.is_some()` holds; caller receives `Err(WriteErrorCode::ContractViolation)` | `max_unlock_attempts.is_some()` | `crates/host/signer/src/main.rs:171` | input with `max_unlock_attempts.is_some()` true | pure |
| `B128` | propagate error | when `parse_socket_flag("max-unlock-attempts", args, &mut index)?` fails; the error from `parse_socket_flag("max-unlock-attempts", args, &mut index)` is propagated | `parse_socket_flag("max-unlock-attempts", args, &mut index)?` | `crates/host/signer/src/main.rs:174` | dependency returns Err for `parse_socket_flag("max-unlock-attempts", args, &mut index)?` | impure ; partial: helper parse_socket_flag |
| `B129` | propagate error | when `parse_u32(&value)?` fails; the error from `parse_u32(&value)` is propagated | `parse_u32(&value)?` | `crates/host/signer/src/main.rs:175` | dependency returns Err for `parse_u32(&value)?` | impure ; partial: external read value |
| `B130` | "--cooldown-secs" arm | value matches `"--cooldown-secs"`; arm updates: cooldown_secs = Some(parse_u64(&value)?) | `"--cooldown-secs"` | `crates/host/signer/src/main.rs:177` | a value like `"--cooldown-secs"` | pure |
| `B131` | cooldown_secs is_some guard | when `cooldown_secs.is_some()` holds; caller receives `Err(WriteErrorCode::ContractViolation)` | `cooldown_secs.is_some()` | `crates/host/signer/src/main.rs:178` | input with `cooldown_secs.is_some()` true | pure |
| `B132` | propagate error | when `parse_socket_flag("cooldown-secs", args, &mut index)?` fails; the error from `parse_socket_flag("cooldown-secs", args, &mut index)` is propagated | `parse_socket_flag("cooldown-secs", args, &mut index)?` | `crates/host/signer/src/main.rs:181` | dependency returns Err for `parse_socket_flag("cooldown-secs", args, &mut index)?` | impure ; partial: helper parse_socket_flag |
| `B133` | propagate error | when `parse_u64(&value)?` fails; the error from `parse_u64(&value)` is propagated | `parse_u64(&value)?` | `crates/host/signer/src/main.rs:182` | dependency returns Err for `parse_u64(&value)?` | impure ; partial: external read value |
| `B134` | "--socket-timeout-secs" arm | value matches `"--socket-timeout-secs"`; arm updates: socket_timeout_secs = Some(parse_u64(&value)?) | `"--socket-timeout-secs"` | `crates/host/signer/src/main.rs:184` | a value like `"--socket-timeout-secs"` | pure |
| `B135` | socket_timeout_secs is_some guard | when `socket_timeout_secs.is_some()` holds; caller receives `Err(WriteErrorCode::ContractViolation)` | `socket_timeout_secs.is_some()` | `crates/host/signer/src/main.rs:185` | input with `socket_timeout_secs.is_some()` true | pure |
| `B136` | propagate error | when `parse_socket_flag("socket-timeout-secs", args, &mut index)?` fails; the error from `parse_socket_flag("socket-timeout-secs", args, &mut index)` is propagated | `parse_socket_flag("socket-timeout-secs", args, &mut index)?` | `crates/host/signer/src/main.rs:188` | dependency returns Err for `parse_socket_flag("socket-timeout-secs", args, &mut index)?` | impure ; partial: helper parse_socket_flag |
| `B137` | propagate error | when `parse_u64(&value)?` fails; the error from `parse_u64(&value)` is propagated | `parse_u64(&value)?` | `crates/host/signer/src/main.rs:189` | dependency returns Err for `parse_u64(&value)?` | impure ; partial: helper parse_u64 |
| `B138` | default arm | value matches `_`; arm yields `return Err(WriteErrorCode::ContractViolation), } index += 1; }` | `_` | `crates/host/signer/src/main.rs:191` | a value like `_` | pure |
| `B139` | propagate error | when `socket.ok_or(WriteErrorCode::ContractViolation)?` fails; the error from `socket.ok_or(WriteErrorCode::ContractViolation)` is propagated | `socket.ok_or(WriteErrorCode::ContractViolation)?` | `crates/host/signer/src/main.rs:197` | dependency returns Err for `socket.ok_or(WriteErrorCode::ContractViolation)?` | impure ; partial: helper ok_or |
| `B140` | propagate error | when `control_socket.ok_or(WriteErrorCode::ContractViolation)?` fails; the error from `control_socket.ok_or(WriteErrorCode::ContractViolation)` is propagated | `control_socket.ok_or(WriteErrorCode::ContractViolation)?` | `crates/host/signer/src/main.rs:198` | dependency returns Err for `control_socket.ok_or(WriteErrorCode::ContractViolation)?` | impure ; partial: helper ok_or |
| `B141` | propagate error | when `key.ok_or(WriteErrorCode::ContractViolation)?` fails; the error from `key.ok_or(WriteErrorCode::ContractViolation)` is propagated | `key.ok_or(WriteErrorCode::ContractViolation)?` | `crates/host/signer/src/main.rs:199` | dependency returns Err for `key.ok_or(WriteErrorCode::ContractViolation)?` | impure ; partial: helper ok_or |
| `B142` | propagate error | when `public_key.ok_or(WriteErrorCode::ContractViolation)?` fails; the error from `public_key.ok_or(WriteErrorCode::ContractViolation)` is propagated | `public_key.ok_or(WriteErrorCode::ContractViolation)?` | `crates/host/signer/src/main.rs:200` | dependency returns Err for `public_key.ok_or(WriteErrorCode::ContractViolation)?` | impure ; partial: helper ok_or |
| `B143` | seconds idle_timeout guard | when `let Some(seconds) = idle_timeout` holds; state updates: config = config.with_idle_timeout_secs(seconds)? | `let Some(seconds) = idle_timeout` | `crates/host/signer/src/main.rs:202` | input with `let Some(seconds) = idle_timeout` true | pure |
| `B144` | propagate error | when `config.with_idle_timeout_secs(seconds)?` fails; the error from `config.with_idle_timeout_secs(seconds)` is propagated | `config.with_idle_timeout_secs(seconds)?` | `crates/host/signer/src/main.rs:203` | dependency returns Err for `config.with_idle_timeout_secs(seconds)?` | impure ; partial: external read seconds |
| `B145` | value provider guard | when `let Some(value) = provider` holds; state updates: config = config.with_provider(value)? | `let Some(value) = provider` | `crates/host/signer/src/main.rs:205` | input with `let Some(value) = provider` true | pure |
| `B146` | propagate error | when `config.with_provider(value)?` fails; the error from `config.with_provider(value)` is propagated | `config.with_provider(value)?` | `crates/host/signer/src/main.rs:206` | dependency returns Err for `config.with_provider(value)?` | impure ; partial: helper with_provider |
| `B147` | openssl_path is_some guard | when `openssl_path.is_some()` holds; caller receives `Err(WriteErrorCode::ContractViolation)` | `openssl_path.is_some()` | `crates/host/signer/src/main.rs:208` | input with `openssl_path.is_some()` true | pure |
| `B148` | propagate error | when `config.with_openssl_path(openssl_path)?` fails; the error from `config.with_openssl_path(openssl_path)` is propagated | `config.with_openssl_path(openssl_path)?` | `crates/host/signer/src/main.rs:209` | dependency returns Err for `config.with_openssl_path(openssl_path)?` | impure ; partial: helper with_openssl_path |
| `B149` | path config guard | when `let Some(path) = config.openssl_path().and_then(\|path\| path.to_str())` holds; caller receives `Err(WriteErrorCode::ContractViolation)` | `let Some(path) = config.openssl_path().and_then(\|path\| path.to_str())` | `crates/host/signer/src/main.rs:210` | input with `let Some(path) = config.openssl_path().and_then(\|path\| path…` true | impure ; partial: helper and_then |
| `B150` | path is_empty guard | when `path.is_empty() \|\| path.contains('\0')` holds; caller receives `Err(WriteErrorCode::ContractViolation)` | `path.is_empty() \|\| path.contains('\0')` | `crates/host/signer/src/main.rs:212` | input with `path.is_empty() \|\| path.contains('\0')` true | impure ; partial: external read path |
| `B151` | bytes max_frame_bytes guard | when `let Some(bytes) = max_frame_bytes` holds; state updates: config = config.with_max_frame_bytes(bytes)? | `let Some(bytes) = max_frame_bytes` | `crates/host/signer/src/main.rs:217` | input with `let Some(bytes) = max_frame_bytes` true | pure |
| `B152` | propagate error | when `config.with_max_frame_bytes(bytes)?` fails; the error from `config.with_max_frame_bytes(bytes)` is propagated | `config.with_max_frame_bytes(bytes)?` | `crates/host/signer/src/main.rs:218` | dependency returns Err for `config.with_max_frame_bytes(bytes)?` | impure ; partial: external read bytes |
| `B153` | attempts max_unlock_attempts guard | when `let Some(attempts) = max_unlock_attempts` holds; state updates: config = config.with_max_unlock_attempts(attempts)? | `let Some(attempts) = max_unlock_attempts` | `crates/host/signer/src/main.rs:220` | input with `let Some(attempts) = max_unlock_attempts` true | pure |
| `B154` | propagate error | when `config.with_max_unlock_attempts(attempts)?` fails; the error from `config.with_max_unlock_attempts(attempts)` is propagated | `config.with_max_unlock_attempts(attempts)?` | `crates/host/signer/src/main.rs:221` | dependency returns Err for `config.with_max_unlock_attempts(attempts)?` | impure ; partial: external read attempts |
| `B155` | seconds cooldown_secs guard | when `let Some(seconds) = cooldown_secs` holds; state updates: config = config.with_cooldown_secs(seconds)? | `let Some(seconds) = cooldown_secs` | `crates/host/signer/src/main.rs:223` | input with `let Some(seconds) = cooldown_secs` true | pure |
| `B156` | propagate error | when `config.with_cooldown_secs(seconds)?` fails; the error from `config.with_cooldown_secs(seconds)` is propagated | `config.with_cooldown_secs(seconds)?` | `crates/host/signer/src/main.rs:224` | dependency returns Err for `config.with_cooldown_secs(seconds)?` | impure ; partial: external read seconds |
| `B157` | seconds socket_timeout_secs guard | when `let Some(seconds) = socket_timeout_secs` holds; state updates: config = config.with_socket_timeout_secs(seconds)? | `let Some(seconds) = socket_timeout_secs` | `crates/host/signer/src/main.rs:226` | input with `let Some(seconds) = socket_timeout_secs` true | pure |
| `B158` | propagate error | when `config.with_socket_timeout_secs(seconds)?` fails; the error from `config.with_socket_timeout_secs(seconds)` is propagated | `config.with_socket_timeout_secs(seconds)?` | `crates/host/signer/src/main.rs:227` | dependency returns Err for `config.with_socket_timeout_secs(seconds)?` | impure ; partial: external read seconds |
| `B159` | index args | when `index < args.len()` holds; caller receives `Err(WriteErrorCode::ContractViolation)` | `index < args.len()` | `crates/host/signer/src/main.rs:236` | input with `index < args.len()` true | pure |
| `B160` | "--control-socket" arm | value matches `"--control-socket"`; arm updates: control_socket = Some(parse_socket(&value)?) | `"--control-socket"` | `crates/host/signer/src/main.rs:238` | a value like `"--control-socket"` | pure |
| `B161` | control_socket is_some guard | when `control_socket.is_some()` holds; caller receives `Err(WriteErrorCode::ContractViolation)` | `control_socket.is_some()` | `crates/host/signer/src/main.rs:239` | input with `control_socket.is_some()` true | pure |
| `B162` | propagate error | when `parse_socket_flag("control-socket", args, &mut index)?` fails; the error from `parse_socket_flag("control-socket", args, &mut index)` is propagated | `parse_socket_flag("control-socket", args, &mut index)?` | `crates/host/signer/src/main.rs:242` | dependency returns Err for `parse_socket_flag("control-socket", args, &mut index)?` | impure ; partial: helper parse_socket_flag |
| `B163` | propagate error | when `parse_socket(&value)?` fails; the error from `parse_socket(&value)` is propagated | `parse_socket(&value)?` | `crates/host/signer/src/main.rs:243` | dependency returns Err for `parse_socket(&value)?` | impure ; partial: external read value |
| `B164` | "--passphrase-fd" arm | value matches `"--passphrase-fd"`; arm updates: passphrase_fd = Some(parse_i32_nonneg(&value)?) | `"--passphrase-fd"` | `crates/host/signer/src/main.rs:245` | a value like `"--passphrase-fd"` | pure |
| `B165` | passphrase_fd is_some guard | when `passphrase_fd.is_some()` holds; caller receives `Err(WriteErrorCode::ContractViolation)` | `passphrase_fd.is_some()` | `crates/host/signer/src/main.rs:246` | input with `passphrase_fd.is_some()` true | pure |
| `B166` | propagate error | when `parse_socket_flag("passphrase-fd", args, &mut index)?` fails; the error from `parse_socket_flag("passphrase-fd", args, &mut index)` is propagated | `parse_socket_flag("passphrase-fd", args, &mut index)?` | `crates/host/signer/src/main.rs:249` | dependency returns Err for `parse_socket_flag("passphrase-fd", args, &mut index)?` | impure ; partial: helper parse_socket_flag |
| `B167` | propagate error | when `parse_i32_nonneg(&value)?` fails; the error from `parse_i32_nonneg(&value)` is propagated | `parse_i32_nonneg(&value)?` | `crates/host/signer/src/main.rs:250` | dependency returns Err for `parse_i32_nonneg(&value)?` | impure ; partial: helper parse_i32_nonneg |
| `B168` | default arm | value matches `_`; arm yields `return Err(WriteErrorCode::ContractViolation), } index += 1; }` | `_` | `crates/host/signer/src/main.rs:252` | a value like `_` | pure |
| `B169` | propagate error | when `control_socket.ok_or(WriteErrorCode::ContractViolation)?` fails; the error from `control_socket.ok_or(WriteErrorCode::ContractViolation)` is propagated | `control_socket.ok_or(WriteErrorCode::ContractViolation)?` | `crates/host/signer/src/main.rs:256` | dependency returns Err for `control_socket.ok_or(WriteErrorCode::ContractViolation)?` | impure ; partial: helper ok_or |
| `B170` | propagate error | when `unlock_command(&socket, passphrase_fd)?` fails; the error from `unlock_command(&socket, passphrase_fd)` is propagated | `unlock_command(&socket, passphrase_fd)?` | `crates/host/signer/src/main.rs:257` | dependency returns Err for `unlock_command(&socket, passphrase_fd)?` | impure ; partial: helper unlock_command |
| `B171` | Unlocked arm | value matches `ControlResponse::Unlocked`; enters this arm and continues | `ControlResponse::Unlocked` | `crates/host/signer/src/main.rs:258` | a value like `ControlResponse::Unlocked` | impure ; partial: helper unlock_command |
| `B172` | Error arm | value matches `ControlResponse::Error(code)`; arm yields `Err(code)` | `ControlResponse::Error(code)` | `crates/host/signer/src/main.rs:262` | a value like `ControlResponse::Error(code)` | impure ; partial: helper unlock_command |
| `B173` | default arm | value matches `_`; arm yields `Err(WriteErrorCode::ContractViolation), } }` | `_` | `crates/host/signer/src/main.rs:263` | a value like `_` | impure ; partial: helper unlock_command |
| `B174` | propagate error | when `parse_control_socket_only(args)?` fails; the error from `parse_control_socket_only(args)` is propagated | `parse_control_socket_only(args)?` | `crates/host/signer/src/main.rs:268` | dependency returns Err for `parse_control_socket_only(args)?` | impure ; partial: helper parse_control_socket_only |
| `B175` | propagate error | when `lock_command(&socket)?` fails; the error from `lock_command(&socket)` is propagated | `lock_command(&socket)?` | `crates/host/signer/src/main.rs:269` | dependency returns Err for `lock_command(&socket)?` | impure ; partial: helper lock_command |
| `B176` | Locked arm | value matches `ControlResponse::Locked`; enters this arm and continues | `ControlResponse::Locked` | `crates/host/signer/src/main.rs:270` | a value like `ControlResponse::Locked` | impure ; partial: helper lock_command |
| `B177` | Error arm | value matches `ControlResponse::Error(code)`; arm yields `Err(code)` | `ControlResponse::Error(code)` | `crates/host/signer/src/main.rs:274` | a value like `ControlResponse::Error(code)` | impure ; partial: helper lock_command |
| `B178` | default arm | value matches `_`; arm yields `Err(WriteErrorCode::ContractViolation), } }` | `_` | `crates/host/signer/src/main.rs:275` | a value like `_` | impure ; partial: helper lock_command |
| `B179` | propagate error | when `parse_control_socket_only(args)?` fails; the error from `parse_control_socket_only(args)` is propagated | `parse_control_socket_only(args)?` | `crates/host/signer/src/main.rs:280` | dependency returns Err for `parse_control_socket_only(args)?` | impure ; partial: helper parse_control_socket_only |
| `B180` | propagate error | when `status_command(&socket)?` fails; the error from `status_command(&socket)` is propagated | `status_command(&socket)?` | `crates/host/signer/src/main.rs:281` | dependency returns Err for `status_command(&socket)?` | impure ; partial: helper status_command |
| `B181` | Status arm | value matches `ControlResponse::Status { locked }`; enters this arm and continues | `ControlResponse::Status { locked }` | `crates/host/signer/src/main.rs:282` | a value like `ControlResponse::Status { locked }` | impure ; partial: helper status_command |
| `B182` | Error arm | value matches `ControlResponse::Error(code)`; arm yields `Err(code)` | `ControlResponse::Error(code)` | `crates/host/signer/src/main.rs:286` | a value like `ControlResponse::Error(code)` | impure ; partial: helper status_command |
| `B183` | default arm | value matches `_`; arm yields `Err(WriteErrorCode::ContractViolation), } }` | `_` | `crates/host/signer/src/main.rs:287` | a value like `_` | impure ; partial: helper status_command |
| `B184` | propagate error | when `std::env::args_os() .skip(1) .map(\|argument\| { argument .into_string() .map_err(\|_\| WriteErrorCode:…` fails; the error from `std::env::args_os() .skip(1) .map(\|argument\| { argument .in…` is propagated | `std::env::args_os()         .skip(1)         .map(\|argument\| {             argument                 .into_string()                 .map_err(\|_\| WriteErrorCode::ContractViolation)         })         .collect::<Result<_, _>>()?` | `crates/host/signer/src/main.rs:292` | dependency returns Err for `std::env::args_os() .skip(1) .map(\|argument\| { argument .into_string(…` | impure ; partial: helper args_os |
| `B185` | raw is_empty guard | when `raw.is_empty()` holds; caller receives `Ok(())` | `raw.is_empty()` | `crates/host/signer/src/main.rs:300` | input with `raw.is_empty()` true | pure |
| `B186` | raw iter guard | when `raw.iter().any(\|argument\| argument == "--version")` holds; caller receives `Ok(())` | `raw.iter().any(\|argument\| argument == "--version")` | `crates/host/signer/src/main.rs:304` | input with `raw.iter().any(\|argument\| argument == "--version")` true | impure ; partial: helper closure_expression |
| `B187` | raw iter guard | when `raw .iter() .any(\|argument\| argument == "--help" \|\| argument == "-h")` holds; caller receives `Ok(())` | `raw         .iter()         .any(\|argument\| argument == "--help" \|\| argument == "-h")` | `crates/host/signer/src/main.rs:312` | input with `raw .iter() .any(\|argument\| argument == "--help" \|\| argumen…` true | impure ; partial: helper closure_expression |
| `B188` | "serve" arm | value matches `"serve"`; arm yields `run_serve(rest), "unlock" => run_unlock(rest), "lock" => run_lock(rest), "status" => run_status(res…` | `"serve"` | `crates/host/signer/src/main.rs:322` | a value like `"serve"` | pure |
| `B189` | "unlock" arm | value matches `"unlock"`; arm yields `run_unlock(rest), "lock" => run_lock(rest), "status" => run_status(rest)` | `"unlock"` | `crates/host/signer/src/main.rs:323` | a value like `"unlock"` | pure |
| `B190` | "lock" arm | value matches `"lock"`; arm yields `run_lock(rest), "status" => run_status(rest)` | `"lock"` | `crates/host/signer/src/main.rs:324` | a value like `"lock"` | pure |
| `B191` | "status" arm | value matches `"status"`; arm yields `run_status(rest)` | `"status"` | `crates/host/signer/src/main.rs:325` | a value like `"status"` | pure |
| `B192` | default arm | value matches `_`; arm yields `Err(WriteErrorCode::ContractViolation), } }` | `_` | `crates/host/signer/src/main.rs:326` | a value like `_` | pure |
| `B237` | propagate error | when `config.validate()?` fails; the error from `config.validate()` is propagated | `config.validate()?` | `crates/host/signer/src/server.rs:368` | dependency returns Err for `config.validate()?` | impure ; partial: helper validate |
| `B238` | config provider guard | when `config.provider() != SignerProvider::OpenSsl` holds; caller receives `Err(WriteErrorCode::HardwareSignerUnavailable)` | `config.provider() != SignerProvider::OpenSsl` | `crates/host/signer/src/server.rs:369` | input with `config.provider() != SignerProvider::OpenSsl` true | impure ; partial: helper provider |
| `B239` | propagate error | when `harden_process()?` fails; the error from `harden_process()` is propagated | `harden_process()?` | `crates/host/signer/src/server.rs:372` | dependency returns Err for `harden_process()?` | impure ; partial: helper harden_process |
| `B240` | propagate error | when `ensure_private_dir(Path::new(&sign_socket))?` fails; the error from `ensure_private_dir(Path::new(&sign_socket))` is propagated | `ensure_private_dir(Path::new(&sign_socket))?` | `crates/host/signer/src/server.rs:377` | dependency returns Err for `ensure_private_dir(Path::new(&sign_socket))?` | impure ; partial: helper ensure_private_dir |
| `B241` | propagate error | when `ensure_private_dir(Path::new(&control_socket))?` fails; the error from `ensure_private_dir(Path::new(&control_socket))` is propagated | `ensure_private_dir(Path::new(&control_socket))?` | `crates/host/signer/src/server.rs:378` | dependency returns Err for `ensure_private_dir(Path::new(&control_socket))?` | impure ; partial: helper ensure_private_dir |
| `B242` | propagate error | when `SignerEngine::new(config.clone(), 0)?` fails; the error from `SignerEngine::new(config.clone(), 0)` is propagated | `SignerEngine::new(config.clone(), 0)?` | `crates/host/signer/src/server.rs:380` | dependency returns Err for `SignerEngine::new(config.clone(), 0)?` | impure ; partial: helper new |
| `B243` | propagate error | when `bind_private_socket(Path::new(&sign_socket))?` fails; the error from `bind_private_socket(Path::new(&sign_socket))` is propagated | `bind_private_socket(Path::new(&sign_socket))?` | `crates/host/signer/src/server.rs:381` | dependency returns Err for `bind_private_socket(Path::new(&sign_socket))?` | impure ; partial: helper bind_private_socket |
| `B244` | Ok arm | value matches `Ok(listener)`; arm yields `listener` | `Ok(listener)` | `crates/host/signer/src/server.rs:383` | a value like `Ok(listener)` | impure ; partial: helper bind_private_socket |
| `B245` | Err arm | value matches `Err(error)`; caller receives `Err(error)` | `Err(error)` | `crates/host/signer/src/server.rs:384` | a value like `Err(error)` | impure ; partial: helper bind_private_socket |
| `B246` | signal_received guard | when `signal_received()` holds; takes this branch and continues with the branch result | `signal_received()` | `crates/host/signer/src/server.rs:406` | input with `signal_received()` true | impure ; partial: helper signal_received |
| `B247` | Some arm | value matches `Some(deadline) if !engine.is_locked()`; enters this arm and continues | `Some(deadline) if !engine.is_locked()` | `crates/host/signer/src/server.rs:412` | a value like `Some(deadline) if !engine.is_locked()` | impure ; partial: helper idle_deadline_ms |
| `B248` | default arm | value matches `_`; arm yields `100, }; let (sign_ready, control_ready) = PollSet::wait(sign_fd, control_fd, timeout_ms.max(1))?; l…` | `_` | `crates/host/signer/src/server.rs:416` | a value like `_` | impure ; partial: helper idle_deadline_ms |
| `B249` | propagate error | when `PollSet::wait(sign_fd, control_fd, timeout_ms.max(1))?` fails; the error from `PollSet::wait(sign_fd, control_fd, timeout_ms.max(1))` is propagated | `PollSet::wait(sign_fd, control_fd, timeout_ms.max(1))?` | `crates/host/signer/src/server.rs:418` | dependency returns Err for `PollSet::wait(sign_fd, control_fd, timeout_ms.max(1))?` | impure ; partial: helper wait |
| `B250` | sign_ready guard | when `sign_ready` holds; arm yields `{` | `sign_ready` | `crates/host/signer/src/server.rs:420` | input with `sign_ready` true | pure |
| `B251` | Ok arm | value matches `Ok((stream, _))`; enters this arm and continues | `Ok((stream, _))` | `crates/host/signer/src/server.rs:423` | a value like `Ok((stream, _))` | impure ; partial: helper accept |
| `B252` | peer_uid stream guard | when `peer_uid(&stream) != Some(effective_uid())` holds; takes this branch and continues with the branch result | `peer_uid(&stream) != Some(effective_uid())` | `crates/host/signer/src/server.rs:424` | input with `peer_uid(&stream) != Some(effective_uid())` true | impure ; partial: external read stream |
| `B253` | stream set_nonblocking guard | when `stream.set_nonblocking(false).is_err()` holds; takes this branch and continues with the branch result | `stream.set_nonblocking(false).is_err()` | `crates/host/signer/src/server.rs:430` | input with `stream.set_nonblocking(false).is_err()` true | impure ; partial: external read stream |
| `B254` | WouldBlock arm | value matches `Err(error) if error.kind() == std::io::ErrorKind::WouldBlock`; arm yields `break` | `Err(error) if error.kind() == std::io::ErrorKind::WouldBlock` | `crates/host/signer/src/server.rs:436` | a value like `Err(error) if error.kind() == std::io::ErrorKind::WouldBlock` | impure ; partial: helper accept |
| `B255` | Interrupted arm | value matches `Err(error) if error.kind() == std::io::ErrorKind::Interrupted`; arm yields `continue` | `Err(error) if error.kind() == std::io::ErrorKind::Interrupted` | `crates/host/signer/src/server.rs:437` | a value like `Err(error) if error.kind() == std::io::ErrorKind::Interrupt…` | impure ; partial: helper accept |
| `B256` | Err arm | value matches `Err(_)`; arm yields `break, } } }` | `Err(_)` | `crates/host/signer/src/server.rs:438` | a value like `Err(_)` | impure ; partial: helper accept |
| `B257` | control_ready guard | when `control_ready` holds; arm yields `{` | `control_ready` | `crates/host/signer/src/server.rs:442` | input with `control_ready` true | impure ; partial: external read control_ready |
| `B258` | Ok arm | value matches `Ok((stream, _))`; enters this arm and continues | `Ok((stream, _))` | `crates/host/signer/src/server.rs:445` | a value like `Ok((stream, _))` | impure ; partial: helper accept |
| `B259` | peer_uid stream guard | when `peer_uid(&stream) != Some(effective_uid())` holds; takes this branch and continues with the branch result | `peer_uid(&stream) != Some(effective_uid())` | `crates/host/signer/src/server.rs:446` | input with `peer_uid(&stream) != Some(effective_uid())` true | impure ; partial: external read stream |
| `B260` | stream set_nonblocking guard | when `stream.set_nonblocking(false).is_err()` holds; takes this branch and continues with the branch result | `stream.set_nonblocking(false).is_err()` | `crates/host/signer/src/server.rs:450` | input with `stream.set_nonblocking(false).is_err()` true | impure ; partial: external read stream |
| `B261` | WouldBlock arm | value matches `Err(error) if error.kind() == std::io::ErrorKind::WouldBlock`; arm yields `break` | `Err(error) if error.kind() == std::io::ErrorKind::WouldBlock` | `crates/host/signer/src/server.rs:456` | a value like `Err(error) if error.kind() == std::io::ErrorKind::WouldBlock` | impure ; partial: helper accept |
| `B262` | Interrupted arm | value matches `Err(error) if error.kind() == std::io::ErrorKind::Interrupted`; arm yields `continue` | `Err(error) if error.kind() == std::io::ErrorKind::Interrupted` | `crates/host/signer/src/server.rs:457` | a value like `Err(error) if error.kind() == std::io::ErrorKind::Interrupt…` | impure ; partial: helper accept |
| `B263` | Err arm | value matches `Err(_)`; arm yields `break, } } }` | `Err(_)` | `crates/host/signer/src/server.rs:458` | a value like `Err(_)` | impure ; partial: helper accept |
| `B276` | Some arm | value matches `Some(fd)`; arm yields `read_passphrase_from_fd(fd)?` | `Some(fd)` | `crates/host/signer/src/server.rs:526` | a value like `Some(fd)` | pure |
| `B277` | propagate error | when `read_passphrase_from_fd(fd)?` fails; the error from `read_passphrase_from_fd(fd)` is propagated | `read_passphrase_from_fd(fd)?` | `crates/host/signer/src/server.rs:526` | dependency returns Err for `read_passphrase_from_fd(fd)?` | impure ; partial: external read fd |
| `B278` | None arm | value matches `None`; arm yields `read_passphrase_from_tty()?, }; let passphrase = PassphraseBytes::from_bytes(&raw).map_err(\|_\| Writ…` | `None` | `crates/host/signer/src/server.rs:527` | a value like `None` | pure |
| `B279` | propagate error | when `read_passphrase_from_tty()?` fails; the error from `read_passphrase_from_tty()` is propagated | `read_passphrase_from_tty()?` | `crates/host/signer/src/server.rs:527` | dependency returns Err for `read_passphrase_from_tty()?` | impure ; partial: helper read_passphrase_from_tty |
| `B280` | propagate error | when `PassphraseBytes::from_bytes(&raw).map_err(\|_\| WriteErrorCode::UnlockFailed)?` fails; the error from `PassphraseBytes::from_bytes(&raw).map_err(\|_\| WriteErrorCod…` is propagated | `PassphraseBytes::from_bytes(&raw).map_err(\|_\| WriteErrorCode::UnlockFailed)?` | `crates/host/signer/src/server.rs:529` | dependency returns Err for `PassphraseBytes::from_bytes(&raw).map_err(\|_\| WriteErrorCode::UnlockF…` | impure ; partial: helper closure_expression |
| `B281` | propagate error | when `send_unlock(control_socket, passphrase)?` fails; the error from `send_unlock(control_socket, passphrase)` is propagated | `send_unlock(control_socket, passphrase)?` | `crates/host/signer/src/server.rs:532` | dependency returns Err for `send_unlock(control_socket, passphrase)?` | impure ; partial: helper send_unlock |
| `B283` | propagate error | when `control_roundtrip(control_socket, CONTROL_KIND_LOCK, &[])?` fails; the error from `control_roundtrip(control_socket, CONTROL_KIND_LOCK, &[])` is propagated | `control_roundtrip(control_socket, CONTROL_KIND_LOCK, &[])?` | `crates/host/signer/src/server.rs:549` | dependency returns Err for `control_roundtrip(control_socket, CONTROL_KIND_LOCK, &[])?` | impure ; partial: external read CONTROL_KIND_LOCK |
| `B284` | propagate error | when `control_roundtrip(control_socket, CONTROL_KIND_STATUS, &[])?` fails; the error from `control_roundtrip(control_socket, CONTROL_KIND_STATUS, &[])` is propagated | `control_roundtrip(control_socket, CONTROL_KIND_STATUS, &[])?` | `crates/host/signer/src/server.rs:557` | dependency returns Err for `control_roundtrip(control_socket, CONTROL_KIND_STATUS, &[])?` | impure ; partial: external read CONTROL_KIND_STATUS |

## Selection paths

```mermaid
flowchart TD
  E0(["signer::validate"])
  P1{"self.sign_socket.as_str() == self.control_socket.as_str()<br/>crates/host/signer/src/engine.rs:188"}
  B12["B12 sign_socket as_str guard"]
  E0 --> P1
  P1 -- "yes" --> B12
  P2{"!self.key_path.is_absolute() &#124;&#124; self.key_path.to_string_lossy().contains('\0')<br/>crates/host/signer/src/engine.rs:191"}
  B13["B13 key_path is_absolute guard"]
  E0 --> P2
  P2 -- "yes" --> B13
  P3{"self.provider != SignerProvider::OpenSsl<br/>crates/host/signer/src/engine.rs:194"}
  B14["B14 provider SignerProvider guard"]
  E0 --> P3
  P3 -- "yes" --> B14
  P4{"!(MIN_IDLE_TIMEOUT_SECS..=MAX_IDLE_TIMEOUT_SECS).contains(&amp;self.idle_timeout_secs) &#124;&#124; !(MIN_MAX_FRAME_BYTES..=MAX_MAX_FRAME_BYTES).contains(&amp;self.max_frame_bytes) &#124;&#124; !(MIN_MAX_UNLOCK_ATTEMPTS..=MAX_MAX_UNLOCK_ATTEMPTS) .contains(&amp;self.max_unlock_attempts) &#124;&#124; !(MIN_COOLDOWN_SECS..=MAX_COOLDOWN_SECS).contains(&amp;self.cooldown_secs) &#124;&#124; !(MIN_SOCKET_TIMEOUT_SECS..=MAX_SOCKET_TIMEOUT_SECS) .contains(&amp;self.socket_timeout_secs)<br/>crates/host/signer/src/engine.rs:197"}
  B15["B15 MIN_IDLE_TIMEOUT_SECS MAX_IDLE_TIMEOUT_…"]
  E0 --> P4
  P4 -- "yes" --> B15
```

```mermaid
flowchart TD
  E0(["signer::tick"])
  P1{"self.state != signer_unlock_flow::State::Unlocked<br/>crates/host/signer/src/engine.rs:396"}
  B24["B24 signer_unlock_flow State guard"]
  E0 --> P1
  P1 -- "yes" --> B24
  P2{"Ok(current) if current == self.key_snapshot<br/>crates/host/signer/src/engine.rs:400"}
  B25["B25 Ok arm"]
  E0 --> P2
  P2 -- "yes" --> B25
  P3{"_<br/>crates/host/signer/src/engine.rs:401"}
  B26["B26 default arm"]
  E0 --> P3
  P3 -- "yes" --> B26
  P4{"self .idle_deadline_ms .is_some_and(&#124;deadline&#124; now_ms &gt;= deadline)<br/>crates/host/signer/src/engine.rs:406"}
  B27["B27 idle_deadline_ms is_some_and guard"]
  E0 --> P4
  P4 -- "yes" --> B27
```

```mermaid
flowchart TD
  E0(["signer::unlock"])
  P1{"let Some(cooldown_until) = self.cooldown_until_ms<br/>crates/host/signer/src/engine.rs:418"}
  B28["B28 cooldown_until cooldown_until_ms guard"]
  E0 --> P1
  P1 -- "yes" --> B28
  P2{"now_ms &lt; cooldown_until<br/>crates/host/signer/src/engine.rs:419"}
  B29["B29 now_ms cooldown_until guard"]
  E0 --> P2
  P2 -- "yes" --> B29
  P3{"self.state == signer_unlock_flow::State::Unlocked<br/>crates/host/signer/src/engine.rs:431"}
  B30["B30 signer_unlock_flow State guard"]
  E0 --> P3
  P3 -- "yes" --> B30
  P4{"Ok(key)<br/>crates/host/signer/src/engine.rs:443"}
  B31["B31 Ok arm"]
  E0 --> P4
  P4 -- "yes" --> B31
  P5{"Err(code)<br/>crates/host/signer/src/engine.rs:455"}
  B32["B32 Err arm"]
  E0 --> P5
  P5 -- "yes" --> B32
  P6{"self.failed_unlock_attempts &gt;= self.config.max_unlock_attempts<br/>crates/host/signer/src/engine.rs:459"}
  B33["B33 failed_unlock_attempts config guard"]
  E0 --> P6
  P6 -- "yes" --> B33
```

```mermaid
flowchart TD
  E0(["signer::sign"])
  P1{"self.state != signer_unlock_flow::State::Unlocked<br/>crates/host/signer/src/engine.rs:473"}
  B34["B34 signer_unlock_flow State guard"]
  E0 --> P1
  P1 -- "yes" --> B34
  P2{"self.config.provider != SignerProvider::OpenSsl<br/>crates/host/signer/src/engine.rs:481"}
  B35["B35 config provider guard"]
  E0 --> P2
  P2 -- "yes" --> B35
  P3{"self.config.provider == SignerProvider::Hardware<br/>crates/host/signer/src/engine.rs:482"}
  B36["B36 config provider guard"]
  E0 --> P3
  P3 -- "yes" --> B36
  P4{"!(self.config.provider == SignerProvider::Hardware)<br/>crates/host/signer/src/engine.rs:484"}
  B37["B37 fallback branch"]
  E0 --> P4
  P4 -- "yes" --> B37
  P5{"request.network() != Network::MainnetBeta<br/>crates/host/signer/src/engine.rs:497"}
  B38["B38 request network guard"]
  E0 --> P5
  P5 -- "yes" --> B38
  P6{"request.message_bytes().is_empty() &#124;&#124; request.message_bytes().len() &gt; MAX_TRANSACTION_BYTES &#124;&#124; request.request_id().0.is_empty() &#124;&#124; request.context().is_empty()<br/>crates/host/signer/src/engine.rs:505"}
  B39["B39 request message_bytes guard"]
  E0 --> P6
  P6 -- "yes" --> B39
  P7{"request.message_digest().bytes() != expected<br/>crates/host/signer/src/engine.rs:520"}
  B40["B40 request message_digest guard"]
  E0 --> P7
  P7 -- "yes" --> B40
  P8{"let Some(key) = self.unlocked.as_ref() else<br/>crates/host/signer/src/engine.rs:528"}
  B41["B41 missing value"]
  E0 --> P8
  P8 -- "yes" --> B41
  P9{"Ok(signature)<br/>crates/host/signer/src/engine.rs:538"}
  B42["B42 Ok arm"]
  E0 --> P9
  P9 -- "yes" --> B42
  P10{"Err(code)<br/>crates/host/signer/src/engine.rs:539"}
  B43["B43 Err arm"]
  E0 --> P10
  P10 -- "yes" --> B43
  P11{"Ok(signed)<br/>crates/host/signer/src/engine.rs:556"}
  B44["B44 Ok arm"]
  E0 --> P11
  P11 -- "yes" --> B44
  P12{"Err(_)<br/>crates/host/signer/src/engine.rs:557"}
  B45["B45 Err arm"]
  E0 --> P12
  P12 -- "yes" --> B45
```

```mermaid
flowchart TD
  E0(["signer::run_serve"])
  P1{"index &lt; args.len()<br/>crates/host/signer/src/main.rs:112"}
  B95["B95 index args"]
  E0 --> P1
  P1 -- "yes" --> B95
  P2{"&quot;--socket&quot;<br/>crates/host/signer/src/main.rs:114"}
  B96["B96 &quot;--socket&quot; arm"]
  E0 --> P2
  P2 -- "yes" --> B96
  P3{"socket.is_some()<br/>crates/host/signer/src/main.rs:115"}
  B97["B97 socket is_some guard"]
  E0 --> P3
  P3 -- "yes" --> B97
  P4{"parse_socket_flag(&quot;socket&quot;, args, &amp;mut index)?<br/>crates/host/signer/src/main.rs:118"}
  B98["B98 propagate error"]
  E0 --> P4
  P4 -- "yes" --> B98
  P5{"parse_socket(&amp;value)?<br/>crates/host/signer/src/main.rs:119"}
  B99["B99 propagate error"]
  E0 --> P5
  P5 -- "yes" --> B99
  P6{"&quot;--control-socket&quot;<br/>crates/host/signer/src/main.rs:121"}
  B100["B100 &quot;--control-socket&quot; arm"]
  E0 --> P6
  P6 -- "yes" --> B100
  P7{"control_socket.is_some()<br/>crates/host/signer/src/main.rs:122"}
  B101["B101 control_socket is_some guard"]
  E0 --> P7
  P7 -- "yes" --> B101
  P8{"parse_socket_flag(&quot;control-socket&quot;, args, &amp;mut index)?<br/>crates/host/signer/src/main.rs:125"}
  B102["B102 propagate error"]
  E0 --> P8
  P8 -- "yes" --> B102
  P9{"parse_socket(&amp;value)?<br/>crates/host/signer/src/main.rs:126"}
  B103["B103 propagate error"]
  E0 --> P9
  P9 -- "yes" --> B103
  P10{"&quot;--key&quot;<br/>crates/host/signer/src/main.rs:128"}
  B104["B104 &quot;--key&quot; arm"]
  E0 --> P10
  P10 -- "yes" --> B104
  P11{"key.is_some()<br/>crates/host/signer/src/main.rs:129"}
  B105["B105 key is_some guard"]
  E0 --> P11
  P11 -- "yes" --> B105
  P12{"parse_socket_flag(&quot;key&quot;, args, &amp;mut index)?<br/>crates/host/signer/src/main.rs:132"}
  B106["B106 propagate error"]
  E0 --> P12
  P12 -- "yes" --> B106
  P13{"&quot;--public-key&quot;<br/>crates/host/signer/src/main.rs:135"}
  B107["B107 &quot;--public-key&quot; arm"]
  E0 --> P13
  P13 -- "yes" --> B107
  P14{"public_key.is_some()<br/>crates/host/signer/src/main.rs:136"}
  B108["B108 public_key is_some guard"]
  E0 --> P14
  P14 -- "yes" --> B108
  P15{"parse_socket_flag(&quot;public-key&quot;, args, &amp;mut index)?<br/>crates/host/signer/src/main.rs:139"}
  B109["B109 propagate error"]
  E0 --> P15
  P15 -- "yes" --> B109
  P16{"parse_public_key(&amp;value)?<br/>crates/host/signer/src/main.rs:140"}
  B110["B110 propagate error"]
  E0 --> P16
  P16 -- "yes" --> B110
  P17{"&quot;--idle-timeout&quot;<br/>crates/host/signer/src/main.rs:142"}
  B111["B111 &quot;--idle-timeout&quot; arm"]
  E0 --> P17
  P17 -- "yes" --> B111
  P18{"idle_timeout.is_some()<br/>crates/host/signer/src/main.rs:143"}
  B112["B112 idle_timeout is_some guard"]
  E0 --> P18
  P18 -- "yes" --> B112
  P19{"parse_socket_flag(&quot;idle-timeout&quot;, args, &amp;mut index)?<br/>crates/host/signer/src/main.rs:146"}
  B113["B113 propagate error"]
  E0 --> P19
  P19 -- "yes" --> B113
  P20{"parse_u64(&amp;value)?<br/>crates/host/signer/src/main.rs:147"}
  B114["B114 propagate error"]
  E0 --> P20
  P20 -- "yes" --> B114
  P21{"&quot;--provider&quot;<br/>crates/host/signer/src/main.rs:149"}
  B115["B115 &quot;--provider&quot; arm"]
  E0 --> P21
  P21 -- "yes" --> B115
  P22{"provider.is_some()<br/>crates/host/signer/src/main.rs:150"}
  B116["B116 provider is_some guard"]
  E0 --> P22
  P22 -- "yes" --> B116
  P23{"parse_socket_flag(&quot;provider&quot;, args, &amp;mut index)?<br/>crates/host/signer/src/main.rs:153"}
  B117["B117 propagate error"]
  E0 --> P23
  P23 -- "yes" --> B117
  P24{"parse_provider(&amp;value)?<br/>crates/host/signer/src/main.rs:154"}
  B118["B118 propagate error"]
  E0 --> P24
  P24 -- "yes" --> B118
  P25{"&quot;--openssl-path&quot;<br/>crates/host/signer/src/main.rs:156"}
  B119["B119 &quot;--openssl-path&quot; arm"]
  E0 --> P25
  P25 -- "yes" --> B119
  P26{"openssl_path.is_some()<br/>crates/host/signer/src/main.rs:157"}
  B120["B120 openssl_path is_some guard"]
  E0 --> P26
  P26 -- "yes" --> B120
  P27{"parse_socket_flag(&quot;openssl-path&quot;, args, &amp;mut index)?<br/>crates/host/signer/src/main.rs:160"}
  B121["B121 propagate error"]
  E0 --> P27
  P27 -- "yes" --> B121
  P28{"&quot;--max-frame-bytes&quot;<br/>crates/host/signer/src/main.rs:163"}
  B122["B122 &quot;--max-frame-bytes&quot; arm"]
  E0 --> P28
  P28 -- "yes" --> B122
  P29{"max_frame_bytes.is_some()<br/>crates/host/signer/src/main.rs:164"}
  B123["B123 max_frame_bytes is_some guard"]
  E0 --> P29
  P29 -- "yes" --> B123
  P30{"parse_socket_flag(&quot;max-frame-bytes&quot;, args, &amp;mut index)?<br/>crates/host/signer/src/main.rs:167"}
  B124["B124 propagate error"]
  E0 --> P30
  P30 -- "yes" --> B124
  P31{"parse_u32(&amp;value)?<br/>crates/host/signer/src/main.rs:168"}
  B125["B125 propagate error"]
  E0 --> P31
  P31 -- "yes" --> B125
  P32{"&quot;--max-unlock-attempts&quot;<br/>crates/host/signer/src/main.rs:170"}
  B126["B126 &quot;--max-unlock-attempts&quot; arm"]
  E0 --> P32
  P32 -- "yes" --> B126
  P33{"max_unlock_attempts.is_some()<br/>crates/host/signer/src/main.rs:171"}
  B127["B127 max_unlock_attempts is_some guard"]
  E0 --> P33
  P33 -- "yes" --> B127
  P34{"parse_socket_flag(&quot;max-unlock-attempts&quot;, args, &amp;mut index)?<br/>crates/host/signer/src/main.rs:174"}
  B128["B128 propagate error"]
  E0 --> P34
  P34 -- "yes" --> B128
  P35{"parse_u32(&amp;value)?<br/>crates/host/signer/src/main.rs:175"}
  B129["B129 propagate error"]
  E0 --> P35
  P35 -- "yes" --> B129
  P36{"&quot;--cooldown-secs&quot;<br/>crates/host/signer/src/main.rs:177"}
  B130["B130 &quot;--cooldown-secs&quot; arm"]
  E0 --> P36
  P36 -- "yes" --> B130
  P37{"cooldown_secs.is_some()<br/>crates/host/signer/src/main.rs:178"}
  B131["B131 cooldown_secs is_some guard"]
  E0 --> P37
  P37 -- "yes" --> B131
  P38{"parse_socket_flag(&quot;cooldown-secs&quot;, args, &amp;mut index)?<br/>crates/host/signer/src/main.rs:181"}
  B132["B132 propagate error"]
  E0 --> P38
  P38 -- "yes" --> B132
  P39{"parse_u64(&amp;value)?<br/>crates/host/signer/src/main.rs:182"}
  B133["B133 propagate error"]
  E0 --> P39
  P39 -- "yes" --> B133
  P40{"&quot;--socket-timeout-secs&quot;<br/>crates/host/signer/src/main.rs:184"}
  B134["B134 &quot;--socket-timeout-secs&quot; arm"]
  E0 --> P40
  P40 -- "yes" --> B134
  P41{"socket_timeout_secs.is_some()<br/>crates/host/signer/src/main.rs:185"}
  B135["B135 socket_timeout_secs is_some guard"]
  E0 --> P41
  P41 -- "yes" --> B135
  P42{"parse_socket_flag(&quot;socket-timeout-secs&quot;, args, &amp;mut index)?<br/>crates/host/signer/src/main.rs:188"}
  B136["B136 propagate error"]
  E0 --> P42
  P42 -- "yes" --> B136
  P43{"parse_u64(&amp;value)?<br/>crates/host/signer/src/main.rs:189"}
  B137["B137 propagate error"]
  E0 --> P43
  P43 -- "yes" --> B137
  P44{"_<br/>crates/host/signer/src/main.rs:191"}
  B138["B138 default arm"]
  E0 --> P44
  P44 -- "yes" --> B138
  P45{"socket.ok_or(WriteErrorCode::ContractViolation)?<br/>crates/host/signer/src/main.rs:197"}
  B139["B139 propagate error"]
  E0 --> P45
  P45 -- "yes" --> B139
  P46{"control_socket.ok_or(WriteErrorCode::ContractViolation)?<br/>crates/host/signer/src/main.rs:198"}
  B140["B140 propagate error"]
  E0 --> P46
  P46 -- "yes" --> B140
  P47{"key.ok_or(WriteErrorCode::ContractViolation)?<br/>crates/host/signer/src/main.rs:199"}
  B141["B141 propagate error"]
  E0 --> P47
  P47 -- "yes" --> B141
  P48{"public_key.ok_or(WriteErrorCode::ContractViolation)?<br/>crates/host/signer/src/main.rs:200"}
  B142["B142 propagate error"]
  E0 --> P48
  P48 -- "yes" --> B142
  P49{"let Some(seconds) = idle_timeout<br/>crates/host/signer/src/main.rs:202"}
  B143["B143 seconds idle_timeout guard"]
  E0 --> P49
  P49 -- "yes" --> B143
  P50{"config.with_idle_timeout_secs(seconds)?<br/>crates/host/signer/src/main.rs:203"}
  B144["B144 propagate error"]
  E0 --> P50
  P50 -- "yes" --> B144
  P51{"let Some(value) = provider<br/>crates/host/signer/src/main.rs:205"}
  B145["B145 value provider guard"]
  E0 --> P51
  P51 -- "yes" --> B145
  P52{"config.with_provider(value)?<br/>crates/host/signer/src/main.rs:206"}
  B146["B146 propagate error"]
  E0 --> P52
  P52 -- "yes" --> B146
  P53{"openssl_path.is_some()<br/>crates/host/signer/src/main.rs:208"}
  B147["B147 openssl_path is_some guard"]
  E0 --> P53
  P53 -- "yes" --> B147
  P54{"config.with_openssl_path(openssl_path)?<br/>crates/host/signer/src/main.rs:209"}
  B148["B148 propagate error"]
  E0 --> P54
  P54 -- "yes" --> B148
  P55{"let Some(path) = config.openssl_path().and_then(&#124;path&#124; path.to_str())<br/>crates/host/signer/src/main.rs:210"}
  B149["B149 path config guard"]
  E0 --> P55
  P55 -- "yes" --> B149
  P56{"path.is_empty() &#124;&#124; path.contains('\0')<br/>crates/host/signer/src/main.rs:212"}
  B150["B150 path is_empty guard"]
  E0 --> P56
  P56 -- "yes" --> B150
  P57{"let Some(bytes) = max_frame_bytes<br/>crates/host/signer/src/main.rs:217"}
  B151["B151 bytes max_frame_bytes guard"]
  E0 --> P57
  P57 -- "yes" --> B151
  P58{"config.with_max_frame_bytes(bytes)?<br/>crates/host/signer/src/main.rs:218"}
  B152["B152 propagate error"]
  E0 --> P58
  P58 -- "yes" --> B152
  P59{"let Some(attempts) = max_unlock_attempts<br/>crates/host/signer/src/main.rs:220"}
  B153["B153 attempts max_unlock_attempts guard"]
  E0 --> P59
  P59 -- "yes" --> B153
  P60{"config.with_max_unlock_attempts(attempts)?<br/>crates/host/signer/src/main.rs:221"}
  B154["B154 propagate error"]
  E0 --> P60
  P60 -- "yes" --> B154
  P61{"let Some(seconds) = cooldown_secs<br/>crates/host/signer/src/main.rs:223"}
  B155["B155 seconds cooldown_secs guard"]
  E0 --> P61
  P61 -- "yes" --> B155
  P62{"config.with_cooldown_secs(seconds)?<br/>crates/host/signer/src/main.rs:224"}
  B156["B156 propagate error"]
  E0 --> P62
  P62 -- "yes" --> B156
  P63{"let Some(seconds) = socket_timeout_secs<br/>crates/host/signer/src/main.rs:226"}
  B157["B157 seconds socket_timeout_secs guard"]
  E0 --> P63
  P63 -- "yes" --> B157
  P64{"config.with_socket_timeout_secs(seconds)?<br/>crates/host/signer/src/main.rs:227"}
  B158["B158 propagate error"]
  E0 --> P64
  P64 -- "yes" --> B158
```

```mermaid
flowchart TD
  E0(["signer::run_unlock"])
  P1{"index &lt; args.len()<br/>crates/host/signer/src/main.rs:236"}
  B159["B159 index args"]
  E0 --> P1
  P1 -- "yes" --> B159
  P2{"&quot;--control-socket&quot;<br/>crates/host/signer/src/main.rs:238"}
  B160["B160 &quot;--control-socket&quot; arm"]
  E0 --> P2
  P2 -- "yes" --> B160
  P3{"control_socket.is_some()<br/>crates/host/signer/src/main.rs:239"}
  B161["B161 control_socket is_some guard"]
  E0 --> P3
  P3 -- "yes" --> B161
  P4{"parse_socket_flag(&quot;control-socket&quot;, args, &amp;mut index)?<br/>crates/host/signer/src/main.rs:242"}
  B162["B162 propagate error"]
  E0 --> P4
  P4 -- "yes" --> B162
  P5{"parse_socket(&amp;value)?<br/>crates/host/signer/src/main.rs:243"}
  B163["B163 propagate error"]
  E0 --> P5
  P5 -- "yes" --> B163
  P6{"&quot;--passphrase-fd&quot;<br/>crates/host/signer/src/main.rs:245"}
  B164["B164 &quot;--passphrase-fd&quot; arm"]
  E0 --> P6
  P6 -- "yes" --> B164
  P7{"passphrase_fd.is_some()<br/>crates/host/signer/src/main.rs:246"}
  B165["B165 passphrase_fd is_some guard"]
  E0 --> P7
  P7 -- "yes" --> B165
  P8{"parse_socket_flag(&quot;passphrase-fd&quot;, args, &amp;mut index)?<br/>crates/host/signer/src/main.rs:249"}
  B166["B166 propagate error"]
  E0 --> P8
  P8 -- "yes" --> B166
  P9{"parse_i32_nonneg(&amp;value)?<br/>crates/host/signer/src/main.rs:250"}
  B167["B167 propagate error"]
  E0 --> P9
  P9 -- "yes" --> B167
  P10{"_<br/>crates/host/signer/src/main.rs:252"}
  B168["B168 default arm"]
  E0 --> P10
  P10 -- "yes" --> B168
  P11{"control_socket.ok_or(WriteErrorCode::ContractViolation)?<br/>crates/host/signer/src/main.rs:256"}
  B169["B169 propagate error"]
  E0 --> P11
  P11 -- "yes" --> B169
  P12{"unlock_command(&amp;socket, passphrase_fd)?<br/>crates/host/signer/src/main.rs:257"}
  B170["B170 propagate error"]
  E0 --> P12
  P12 -- "yes" --> B170
  P13{"ControlResponse::Unlocked<br/>crates/host/signer/src/main.rs:258"}
  B171["B171 Unlocked arm"]
  E0 --> P13
  P13 -- "yes" --> B171
  P14{"ControlResponse::Error(code)<br/>crates/host/signer/src/main.rs:262"}
  B172["B172 Error arm"]
  E0 --> P14
  P14 -- "yes" --> B172
  P15{"_<br/>crates/host/signer/src/main.rs:263"}
  B173["B173 default arm"]
  E0 --> P15
  P15 -- "yes" --> B173
```

```mermaid
flowchart TD
  E0(["signer::run_lock"])
  P1{"parse_control_socket_only(args)?<br/>crates/host/signer/src/main.rs:268"}
  B174["B174 propagate error"]
  E0 --> P1
  P1 -- "yes" --> B174
  P2{"lock_command(&amp;socket)?<br/>crates/host/signer/src/main.rs:269"}
  B175["B175 propagate error"]
  E0 --> P2
  P2 -- "yes" --> B175
  P3{"ControlResponse::Locked<br/>crates/host/signer/src/main.rs:270"}
  B176["B176 Locked arm"]
  E0 --> P3
  P3 -- "yes" --> B176
  P4{"ControlResponse::Error(code)<br/>crates/host/signer/src/main.rs:274"}
  B177["B177 Error arm"]
  E0 --> P4
  P4 -- "yes" --> B177
  P5{"_<br/>crates/host/signer/src/main.rs:275"}
  B178["B178 default arm"]
  E0 --> P5
  P5 -- "yes" --> B178
```

```mermaid
flowchart TD
  E0(["signer::run_status"])
  P1{"parse_control_socket_only(args)?<br/>crates/host/signer/src/main.rs:280"}
  B179["B179 propagate error"]
  E0 --> P1
  P1 -- "yes" --> B179
  P2{"status_command(&amp;socket)?<br/>crates/host/signer/src/main.rs:281"}
  B180["B180 propagate error"]
  E0 --> P2
  P2 -- "yes" --> B180
  P3{"ControlResponse::Status &#123; locked &#125;<br/>crates/host/signer/src/main.rs:282"}
  B181["B181 Status arm"]
  E0 --> P3
  P3 -- "yes" --> B181
  P4{"ControlResponse::Error(code)<br/>crates/host/signer/src/main.rs:286"}
  B182["B182 Error arm"]
  E0 --> P4
  P4 -- "yes" --> B182
  P5{"_<br/>crates/host/signer/src/main.rs:287"}
  B183["B183 default arm"]
  E0 --> P5
  P5 -- "yes" --> B183
```

```mermaid
flowchart TD
  E0(["signer::run"])
  P1{"std::env::args_os() .skip(1) .map(&#124;argument&#124; &#123; argument .into_string() .map_err(&#124;_&#124; WriteErrorCode::ContractViolation) &#125;) .collect::&lt;Result&lt;_, _&gt;&gt;()?<br/>crates/host/signer/src/main.rs:292"}
  B184["B184 propagate error"]
  E0 --> P1
  P1 -- "yes" --> B184
  P2{"raw.is_empty()<br/>crates/host/signer/src/main.rs:300"}
  B185["B185 raw is_empty guard"]
  E0 --> P2
  P2 -- "yes" --> B185
  P3{"raw.iter().any(&#124;argument&#124; argument == &quot;--version&quot;)<br/>crates/host/signer/src/main.rs:304"}
  B186["B186 raw iter guard"]
  E0 --> P3
  P3 -- "yes" --> B186
  P4{"raw .iter() .any(&#124;argument&#124; argument == &quot;--help&quot; &#124;&#124; argument == &quot;-h&quot;)<br/>crates/host/signer/src/main.rs:312"}
  B187["B187 raw iter guard"]
  E0 --> P4
  P4 -- "yes" --> B187
  P5{"&quot;serve&quot;<br/>crates/host/signer/src/main.rs:322"}
  B188["B188 &quot;serve&quot; arm"]
  E0 --> P5
  P5 -- "yes" --> B188
  P6{"&quot;unlock&quot;<br/>crates/host/signer/src/main.rs:323"}
  B189["B189 &quot;unlock&quot; arm"]
  E0 --> P6
  P6 -- "yes" --> B189
  P7{"&quot;lock&quot;<br/>crates/host/signer/src/main.rs:324"}
  B190["B190 &quot;lock&quot; arm"]
  E0 --> P7
  P7 -- "yes" --> B190
  P8{"&quot;status&quot;<br/>crates/host/signer/src/main.rs:325"}
  B191["B191 &quot;status&quot; arm"]
  E0 --> P8
  P8 -- "yes" --> B191
  P9{"_<br/>crates/host/signer/src/main.rs:326"}
  B192["B192 default arm"]
  E0 --> P9
  P9 -- "yes" --> B192
```

```mermaid
flowchart TD
  E0(["signer::serve"])
  P1{"config.validate()?<br/>crates/host/signer/src/server.rs:368"}
  B237["B237 propagate error"]
  E0 --> P1
  P1 -- "yes" --> B237
  P2{"config.provider() != SignerProvider::OpenSsl<br/>crates/host/signer/src/server.rs:369"}
  B238["B238 config provider guard"]
  E0 --> P2
  P2 -- "yes" --> B238
  P3{"harden_process()?<br/>crates/host/signer/src/server.rs:372"}
  B239["B239 propagate error"]
  E0 --> P3
  P3 -- "yes" --> B239
  P4{"ensure_private_dir(Path::new(&amp;sign_socket))?<br/>crates/host/signer/src/server.rs:377"}
  B240["B240 propagate error"]
  E0 --> P4
  P4 -- "yes" --> B240
  P5{"ensure_private_dir(Path::new(&amp;control_socket))?<br/>crates/host/signer/src/server.rs:378"}
  B241["B241 propagate error"]
  E0 --> P5
  P5 -- "yes" --> B241
  P6{"SignerEngine::new(config.clone(), 0)?<br/>crates/host/signer/src/server.rs:380"}
  B242["B242 propagate error"]
  E0 --> P6
  P6 -- "yes" --> B242
  P7{"bind_private_socket(Path::new(&amp;sign_socket))?<br/>crates/host/signer/src/server.rs:381"}
  B243["B243 propagate error"]
  E0 --> P7
  P7 -- "yes" --> B243
  P8{"Ok(listener)<br/>crates/host/signer/src/server.rs:383"}
  B244["B244 Ok arm"]
  E0 --> P8
  P8 -- "yes" --> B244
  P9{"Err(error)<br/>crates/host/signer/src/server.rs:384"}
  B245["B245 Err arm"]
  E0 --> P9
  P9 -- "yes" --> B245
  P10{"signal_received()<br/>crates/host/signer/src/server.rs:406"}
  B246["B246 signal_received guard"]
  E0 --> P10
  P10 -- "yes" --> B246
  P11{"Some(deadline) if !engine.is_locked()<br/>crates/host/signer/src/server.rs:412"}
  B247["B247 Some arm"]
  E0 --> P11
  P11 -- "yes" --> B247
  P12{"_<br/>crates/host/signer/src/server.rs:416"}
  B248["B248 default arm"]
  E0 --> P12
  P12 -- "yes" --> B248
  P13{"PollSet::wait(sign_fd, control_fd, timeout_ms.max(1))?<br/>crates/host/signer/src/server.rs:418"}
  B249["B249 propagate error"]
  E0 --> P13
  P13 -- "yes" --> B249
  P14{"sign_ready<br/>crates/host/signer/src/server.rs:420"}
  B250["B250 sign_ready guard"]
  E0 --> P14
  P14 -- "yes" --> B250
  P15{"Ok((stream, _))<br/>crates/host/signer/src/server.rs:423"}
  B251["B251 Ok arm"]
  E0 --> P15
  P15 -- "yes" --> B251
  P16{"peer_uid(&amp;stream) != Some(effective_uid())<br/>crates/host/signer/src/server.rs:424"}
  B252["B252 peer_uid stream guard"]
  E0 --> P16
  P16 -- "yes" --> B252
  P17{"stream.set_nonblocking(false).is_err()<br/>crates/host/signer/src/server.rs:430"}
  B253["B253 stream set_nonblocking guard"]
  E0 --> P17
  P17 -- "yes" --> B253
  P18{"Err(error) if error.kind() == std::io::ErrorKind::WouldBlock<br/>crates/host/signer/src/server.rs:436"}
  B254["B254 WouldBlock arm"]
  E0 --> P18
  P18 -- "yes" --> B254
  P19{"Err(error) if error.kind() == std::io::ErrorKind::Interrupted<br/>crates/host/signer/src/server.rs:437"}
  B255["B255 Interrupted arm"]
  E0 --> P19
  P19 -- "yes" --> B255
  P20{"Err(_)<br/>crates/host/signer/src/server.rs:438"}
  B256["B256 Err arm"]
  E0 --> P20
  P20 -- "yes" --> B256
  P21{"control_ready<br/>crates/host/signer/src/server.rs:442"}
  B257["B257 control_ready guard"]
  E0 --> P21
  P21 -- "yes" --> B257
  P22{"Ok((stream, _))<br/>crates/host/signer/src/server.rs:445"}
  B258["B258 Ok arm"]
  E0 --> P22
  P22 -- "yes" --> B258
  P23{"peer_uid(&amp;stream) != Some(effective_uid())<br/>crates/host/signer/src/server.rs:446"}
  B259["B259 peer_uid stream guard"]
  E0 --> P23
  P23 -- "yes" --> B259
  P24{"stream.set_nonblocking(false).is_err()<br/>crates/host/signer/src/server.rs:450"}
  B260["B260 stream set_nonblocking guard"]
  E0 --> P24
  P24 -- "yes" --> B260
  P25{"Err(error) if error.kind() == std::io::ErrorKind::WouldBlock<br/>crates/host/signer/src/server.rs:456"}
  B261["B261 WouldBlock arm"]
  E0 --> P25
  P25 -- "yes" --> B261
  P26{"Err(error) if error.kind() == std::io::ErrorKind::Interrupted<br/>crates/host/signer/src/server.rs:457"}
  B262["B262 Interrupted arm"]
  E0 --> P26
  P26 -- "yes" --> B262
  P27{"Err(_)<br/>crates/host/signer/src/server.rs:458"}
  B263["B263 Err arm"]
  E0 --> P27
  P27 -- "yes" --> B263
```

```mermaid
flowchart TD
  E0(["signer::unlock_command"])
  P1{"Some(fd)<br/>crates/host/signer/src/server.rs:526"}
  B276["B276 Some arm"]
  E0 --> P1
  P1 -- "yes" --> B276
  P2{"read_passphrase_from_fd(fd)?<br/>crates/host/signer/src/server.rs:526"}
  B277["B277 propagate error"]
  E0 --> P2
  P2 -- "yes" --> B277
  P3{"None<br/>crates/host/signer/src/server.rs:527"}
  B278["B278 None arm"]
  E0 --> P3
  P3 -- "yes" --> B278
  P4{"read_passphrase_from_tty()?<br/>crates/host/signer/src/server.rs:527"}
  B279["B279 propagate error"]
  E0 --> P4
  P4 -- "yes" --> B279
  P5{"PassphraseBytes::from_bytes(&amp;raw).map_err(&#124;_&#124; WriteErrorCode::UnlockFailed)?<br/>crates/host/signer/src/server.rs:529"}
  B280["B280 propagate error"]
  E0 --> P5
  P5 -- "yes" --> B280
  P6{"send_unlock(control_socket, passphrase)?<br/>crates/host/signer/src/server.rs:532"}
  B281["B281 propagate error"]
  E0 --> P6
  P6 -- "yes" --> B281
```

```mermaid
flowchart TD
  E0(["signer::lock_command"])
  P1{"control_roundtrip(control_socket, CONTROL_KIND_LOCK, &amp;&#91;&#93;)?<br/>crates/host/signer/src/server.rs:549"}
  B283["B283 propagate error"]
  E0 --> P1
  P1 -- "yes" --> B283
```

```mermaid
flowchart TD
  E0(["signer::status_command"])
  P1{"control_roundtrip(control_socket, CONTROL_KIND_STATUS, &amp;&#91;&#93;)?<br/>crates/host/signer/src/server.rs:557"}
  B284["B284 propagate error"]
  E0 --> P1
  P1 -- "yes" --> B284
```

<!-- retired: B01, B02, B03, B04, B05, B06, B07, B08, B09, B10, B11, B16, B17, B18, B19, B20, B21, B22, B23, B46, B47, B48, B49, B50, B51, B52, B53, B54, B55, B56, B57, B58, B59, B60, B61, B62, B63, B64, B65, B66, B67, B68, B69, B70, B71, B72, B73, B74, B75, B76, B77, B78, B79, B80, B81, B82, B83, B84, B85, B86, B87, B88, B89, B90, B91, B92, B93, B94, B193, B194, B195, B196, B197, B198, B199, B200, B201, B202, B203, B204, B205, B206, B207, B208, B209, B210, B211, B212, B213, B214, B215, B216, B217, B218, B219, B220, B221, B222, B223, B224, B225, B226, B227, B228, B229, B230, B231, B232, B233, B234, B235, B236, B264, B265, B266, B267, B268, B269, B270, B271, B272, B273, B274, B275, B282 -->

<!-- branch-map: {"version":1,"mode":"b54e711dd2e06b9f767db8ed","ignored":["00fdbf2799abc74af6110bf8","04c5b2b054a2ce7e67355de6","0550e109dfe09b02316a1bf8","07811bb995bc9ae6cb87ae0b","0851d5a90450d0199e111f0f","08e6078e0819ba34cd6c3196","09c856e9ac1b69d792c49c04","0ba762b8af786b9286e89339","0cfcb8c83d46ed499d52efc5","1061e471da6852a264592f09","10b6f040e78fbe24316f8428","11520885a5bb889337f627b2","1263ee833129029b2a6d2a35","12942cc33ed9df961dd6228d","146d0ec8438de86922f47c53","14c5fbf2549895a097ad347a","181f4096b44f781684ee068e","1dee1a7b116dac37b1c57a76","23978e0ff5b4983cbfd3d5ab","25d04ca904f0e1c68457f1c3","2b0aa02bd122a6f1e09d331c","2c3a23cdcfd166872119da66","2d68f37982c51a8f91364a2e","2d785060a36b7322a8866aeb","2de1f2d1f8a62d0622dd6791","2e934e350608c17b33a1108f","329a1bb35cebaddac6b4eb9d","34f39cb8ae07abd20bc2a51b","3604fc1586525325fd7e69dc","38a4f36b2629dcd90236fa1a","397c4f724c7dffc34dd6d36d","3ccd799416e0509a127d1e7f","3cf714556e1584956a8eedb7","4176a862f91b03f3dd668529","47a61ed25ab315dd63fe925d","47b10ef1dca42e7cc5904e1f","47e35ba1855fbb629f1fa4b3","4a494044e0f9bbd8dbb96ebd","4a637d2aec5e52cbfa15e024","4aa3287e66dcf09ada24b711","537d4cc44a7dc00cf45b5d15","53e9dc28f6e5a551f88676d6","548a772215d39eec47e03eb9","5527a89c342c029eca1399c2","552ba324b9d980c41b49f0fb","57284361ec691ec8644068ea","59a15489d9da3327e900c6a4","5b69af6331f11dc585602f2a","5c329a0c535345068ba8b2c1","5da8d68c12028dc6c92c35a4","5e58c4261eb0e06e7b6698c8","5f8b629fb83843b555f84060","5fdbff6df305c84f02178354","612953a044f8b95c6519dbf1","61f914ce6062c8e4fba5ac36","624b5cd90a8aec1db113f15e","66cd2123950db7d82a0e1e34","672ef43a3858ade7e39a16af","687a11d0b812a1be5d73bcdf","6ac1882d672d5c94ac33d3fb","6aef153fd36bc416d3cdbf16","6bbb1e6d1fea7d43a3f5e1a4","71b64a997c7037ff1aa84d18","7467251246391117947a7abf","7937846879807e4120cb6dfe","7bc6cf1eeb6bf0259c461477","7c1c60fb57de74c1734b795a","7f53e267a24da28ba313a2ef","8329eeeef3379ead70f8739b","864455c809ae503ee6391edb","878c69063a441615cbb8d9ee","8aa7b82b3a02934a79cc770b","8bd6fb47401369a5863b54fe","8d44e215d702b54dd562ded9","8e0c1a1a3bbbb757f494f599","93718c57fd5a1b212e6af7f8","93a91b9d4444df7da46da647","9ac662437b9815a251f07f02","9b2cad00adbaf72c0ccb98bd","9c78d544de3ca89645eb55b4","9d711295a7608f773d890c8d","a1d7ba3dba87866b2e894470","a5e7f45d1e87fd87d59a422e","a701834b111122a87e1bcbdd","a804b9a5683485448c86c430","acfe1964c5fdc022e5627532","ad9ec6fc81ce43bc1a98afc9","b1632d8f6cabcc48d9126769","b31de510ab3ee1ea4374c594","b4ae65810d3ab368757b63f2","b660d5caa8255d2ba930d208","be3228783d73083c25be3612","bf27f32917437d50a6759ba6","bf886db78786ea7a3754f779","c106f7a2ae24f1bb1ea21636","c213f4020fea4db852ebc9cd","c230809461e09c9ac47729f5","c3bf36de11c06d82f897e3f1","c7bba5f060aa6078d63c8ec3","cd62482438f2311c1f65dcd7","d052846586a965127d10ffdb","d05d22e24788fbb2d99213d4","d161c1f381f71fcb22643337","d2d1a67825653089e3d3fc2c","d542042bd6637c7433b61af9","d794eb6d9c576e2308abaed1","dd7da996cb6bbe452ad6f91c","ddb5b3b0f58375ad3e0a5844","e03f778b31d361add9b9ef26","e0adb28ef3b03280231e9bd9","e2b1666fd5f3342decf7ed8f","e330458951ca81f3622b2b10","e6bc32e6e83eba47d5d5da28","e88acfb571bd6b7ed96b1a9e","eb1c26b93b1e35fc5b465804","ecebf8d6e011db94171719a6","ed91b13a0afc5a2ebf62ddb6","f03477d7a7a3a30f49cc2f76","f0c66c4e6b3991ec01ea2b59","f484bb8ad73402abc8f05057","f612807caa0683030107c96d","fa7ecfbe18bd18634bc45975","fb1f0d28a1e8c8be32fdd54a","fc1fc59c110934d225ee3281","fc322baa9a8627a02df9f826"],"rows":{"B12":["a1fbab5247d6c5fa35bbd7a8","370a23841a6b37af417b5e1c"],"B13":["a1fbab5247d6c5fa35bbd7a8","7f911bbd7a17a9d1167cea8f"],"B14":["a1fbab5247d6c5fa35bbd7a8","e09bc78414db81a1423841ec"],"B15":["a1fbab5247d6c5fa35bbd7a8","ccab8b5990fd2ff7dfc7f282"],"B24":["784d7c5377e4964a20ab475c","623201c0ad04f98a8db46379"],"B25":["28789744246ee76c3227adb8","d8c08eeb511c0165af370f42"],"B26":["28789744246ee76c3227adb8","4ca0dd183915920c1741e370"],"B27":["784d7c5377e4964a20ab475c","077d7c0f134b592cdcd7f323"],"B28":["8a095c8e5723172889b29ac6","a8dcbbcefa9bbb49a306da30"],"B29":["8a095c8e5723172889b29ac6","f6e344d49b475fd9cf775d52"],"B30":["8a095c8e5723172889b29ac6","7992df4083c6df0bec84a9cd"],"B31":["ce807ae761582ba12f66e432","cb9b9cf202199d5c5e855cc0"],"B32":["ce807ae761582ba12f66e432","b82212053bf051917fca547d"],"B33":["8a095c8e5723172889b29ac6","ee68c5ab1d3fb64dc03aaf6c"],"B34":["3444e2e7473df1aee3ba359a","42580269c26cf7062bbd15db"],"B35":["3444e2e7473df1aee3ba359a","6d8dea1f3ecdf94451e7dc80"],"B36":["3444e2e7473df1aee3ba359a","b95f5b3bfa7710c7d199cf81"],"B37":["b6838afb593feaf5cc7ef1b0","df2a6d15ad136191b7438bed"],"B38":["3444e2e7473df1aee3ba359a","c468b5f7b07dba7d27c48451"],"B39":["3444e2e7473df1aee3ba359a","ec208716c93701a08c623f78"],"B40":["3444e2e7473df1aee3ba359a","541371fd832090745305d053"],"B41":["1e1f42bc9976b4aed1ba5032","8d80b496bf8f1de798efe523"],"B42":["847f6c52c8d727ae193d4b3a","93eac44f8c1efc7bb40854ea"],"B43":["847f6c52c8d727ae193d4b3a","4b1e002e8cf4ee2155abf203"],"B44":["847f6c52c8d727ae193d4b3a","41a10e5955254dfb083939e3"],"B45":["847f6c52c8d727ae193d4b3a","2976c0f48e0b50d927b82064"],"B95":["b094c6768d2ef0eaf315dc61","325afd25453236552e112b38"],"B96":["ea7113fa44691380e414a9a6","ab9f2b5bd8e459b6e37cf718"],"B97":["c3e9631c08a58bdce050a40a","c6a6b9eb56a93dff1343851e"],"B98":["3e26c9c4954ad84bef6c2e61","254048f5000010fda074b98d"],"B99":["3e26c9c4954ad84bef6c2e61","cc7713058d17387c042d658d"],"B100":["ea7113fa44691380e414a9a6","7f76293121f764ffa132f060"],"B101":["c3e9631c08a58bdce050a40a","bf340936aa1f5975a65bf6d7"],"B102":["3e26c9c4954ad84bef6c2e61","1674b8a3845c0a6fbb70c571"],"B103":["3e26c9c4954ad84bef6c2e61","a29c6040242a64e9e9a2ebd6"],"B104":["ea7113fa44691380e414a9a6","dbcfefc9f53fd296882f00bc"],"B105":["c3e9631c08a58bdce050a40a","182ac19a2ced515fbc9090f0"],"B106":["3e26c9c4954ad84bef6c2e61","a4f04f347318092673d819ca"],"B107":["ea7113fa44691380e414a9a6","d9aa8b2738c98e7c84b6f5cb"],"B108":["c3e9631c08a58bdce050a40a","90a8ab9e5ca87627894478e5"],"B109":["3e26c9c4954ad84bef6c2e61","6efa65cbc28f75269547a07a"],"B110":["3e26c9c4954ad84bef6c2e61","9a0ab02d1a8bda2f61dfabc5"],"B111":["ea7113fa44691380e414a9a6","9a41562153f5d989e420c48f"],"B112":["c3e9631c08a58bdce050a40a","9a0b6956a785a6bef3ecf9c8"],"B113":["3e26c9c4954ad84bef6c2e61","99dae3bc26892a3425099e3e"],"B114":["3e26c9c4954ad84bef6c2e61","f5682333325878aa3bd899b5"],"B115":["ea7113fa44691380e414a9a6","08279fbfa864ef36f9d06f6c"],"B116":["c3e9631c08a58bdce050a40a","718fbca31841bb6820eda2ef"],"B117":["3e26c9c4954ad84bef6c2e61","eb4e3359fc024be8187db54b"],"B118":["3e26c9c4954ad84bef6c2e61","8d7eaa122a1ee5d3cdee318d"],"B119":["ea7113fa44691380e414a9a6","ba8be4296e8e804e9ee6e90d"],"B120":["c3e9631c08a58bdce050a40a","9cdd7ce7081c5c5533b4e374"],"B121":["3e26c9c4954ad84bef6c2e61","c1b0ded1c29fa086fa8a061b"],"B122":["ea7113fa44691380e414a9a6","4e75026c1cf96d1e1ea10ee9"],"B123":["c3e9631c08a58bdce050a40a","5c46e3114aa0f893924252f1"],"B124":["3e26c9c4954ad84bef6c2e61","a5c669923f6c044be7e34da5"],"B125":["3e26c9c4954ad84bef6c2e61","f6f15dc4930f2eb05b83ee4e"],"B126":["ea7113fa44691380e414a9a6","cc345d80968c11ea72c9c3f9"],"B127":["c3e9631c08a58bdce050a40a","2ab0e86207ea64579aa57712"],"B128":["3e26c9c4954ad84bef6c2e61","65924969ff4c76ae02c53de9"],"B129":["3e26c9c4954ad84bef6c2e61","8753d62f1529ddef0ef48423"],"B130":["ea7113fa44691380e414a9a6","aed4f297bb9fbb1b9b84e9af"],"B131":["c3e9631c08a58bdce050a40a","550cf84754ce28ead89360c7"],"B132":["3e26c9c4954ad84bef6c2e61","a425fe4b182d3c861c72f17a"],"B133":["3e26c9c4954ad84bef6c2e61","edf644ff2b4e62e2dbbe5ffd"],"B134":["ea7113fa44691380e414a9a6","af3a845acd92b67340023cd6"],"B135":["c3e9631c08a58bdce050a40a","b2741254a1d914728ff25241"],"B136":["3e26c9c4954ad84bef6c2e61","d43a50d941fd71258250b9c1"],"B137":["3e26c9c4954ad84bef6c2e61","600235a348f9f64e1aa51f6d"],"B138":["ea7113fa44691380e414a9a6","bbc74c7d13c59a02df670769"],"B139":["3e26c9c4954ad84bef6c2e61","d9590356ed47d3553d47b86f"],"B140":["3e26c9c4954ad84bef6c2e61","26fb9d6363406471f374639b"],"B141":["3e26c9c4954ad84bef6c2e61","5d31403d1b4149768c43c5d2"],"B142":["3e26c9c4954ad84bef6c2e61","0b733472c9e4fb3d1bdded09"],"B143":["c3e9631c08a58bdce050a40a","eca9b5350276674b5c803317"],"B144":["3e26c9c4954ad84bef6c2e61","75e26bfc5dd9645080725125"],"B145":["c3e9631c08a58bdce050a40a","0b3455a8d66ddaa7480525e5"],"B146":["3e26c9c4954ad84bef6c2e61","7f2aacc7d01aa0e00ca33c1f"],"B147":["c3e9631c08a58bdce050a40a","e26f442762a2bd406112a6cb"],"B148":["3e26c9c4954ad84bef6c2e61","80c9052dcab8c9990ade8033"],"B149":["c3e9631c08a58bdce050a40a","0e280cebaa49a2b6ec0abd76"],"B150":["c3e9631c08a58bdce050a40a","43f161ca8e9f0ba871ad127a"],"B151":["c3e9631c08a58bdce050a40a","adb519f5f01252b68781c4d3"],"B152":["3e26c9c4954ad84bef6c2e61","a1e277acccd89ab906f61adb"],"B153":["c3e9631c08a58bdce050a40a","1e3e9f92cf7214d94f097ec5"],"B154":["3e26c9c4954ad84bef6c2e61","4460f04c011199546ed76bdd"],"B155":["c3e9631c08a58bdce050a40a","7becdb710f7d214a9941becd"],"B156":["3e26c9c4954ad84bef6c2e61","bd6ab5312150d3e912e6cb40"],"B157":["c3e9631c08a58bdce050a40a","8c3f04916841efdea97e1519"],"B158":["3e26c9c4954ad84bef6c2e61","d6f1e8de07a7efb4da90a6f7"],"B159":["1c212808bcfca11d72ad6628","e5413621acfa90fe655f65be"],"B160":["e81b6cbe23ac522d8f710997","da6fdac3355cbf74b6db1b8f"],"B161":["f176d986e32e26da2adf4b34","bf340936aa1f5975a65bf6d7"],"B162":["b4f42f315d4708285b05a205","1674b8a3845c0a6fbb70c571"],"B163":["b4f42f315d4708285b05a205","a29c6040242a64e9e9a2ebd6"],"B164":["e81b6cbe23ac522d8f710997","5bd32f52bd8a4c7dc142be3b"],"B165":["f176d986e32e26da2adf4b34","9567b30fde444b7c93f8fe55"],"B166":["b4f42f315d4708285b05a205","da0d51a19d8c454983470f43"],"B167":["b4f42f315d4708285b05a205","d371126a831106d04c0ed3d4"],"B168":["e81b6cbe23ac522d8f710997","c5cd66c779626f9dce658244"],"B169":["b4f42f315d4708285b05a205","26fb9d6363406471f374639b"],"B170":["b4f42f315d4708285b05a205","b0d62aeb9cb360b814115a04"],"B171":["e81b6cbe23ac522d8f710997","3153f415c67a54ffcd744fda"],"B172":["e81b6cbe23ac522d8f710997","86c9077dc9cb0f45aaca4709"],"B173":["e81b6cbe23ac522d8f710997","05c3c7322bca6e2607e93dc3"],"B174":["6ec0ba7a6c9506ab92064a27","a683e567cc861f9df37a6cab"],"B175":["6ec0ba7a6c9506ab92064a27","dab0ecefa0cd521a057080d3"],"B176":["d1be4c19d1501077088887f3","248a56e1542cb26373e4ae03"],"B177":["d1be4c19d1501077088887f3","a688e349b21d6d0dcf0eac51"],"B178":["d1be4c19d1501077088887f3","9a90debc48238264565b3c2f"],"B179":["17ccfc1318feeea9a18b7feb","a683e567cc861f9df37a6cab"],"B180":["17ccfc1318feeea9a18b7feb","af4e72658184cfb440092e44"],"B181":["b7e4a4a2bbad6cb2fae7e276","c9a6cdee07bf22ced6f7197f"],"B182":["b7e4a4a2bbad6cb2fae7e276","7772ad67205e464e2aeadc0f"],"B183":["b7e4a4a2bbad6cb2fae7e276","93e77c51f8839e0e102beb64"],"B184":["d1e638c53cef3aec8653f4ce","ac72c53451731f788a2fd68e"],"B185":["a9b258a9c0f802a365e360f5","27ac24297a2740ec87136098"],"B186":["a9b258a9c0f802a365e360f5","a5e1f4d8d4e2f3245dbf3001"],"B187":["a9b258a9c0f802a365e360f5","64d4592c64d61737fc1a7b59"],"B188":["8ddd55c337a0ac49e2d00667","586c0ad1234b73c7d985e318"],"B189":["8ddd55c337a0ac49e2d00667","33263d16c4bcb518cf178688"],"B190":["8ddd55c337a0ac49e2d00667","2405564a761aaee4018e840a"],"B191":["8ddd55c337a0ac49e2d00667","1bccdfc2f46b9bc4b0499a57"],"B192":["8ddd55c337a0ac49e2d00667","1c675934f795f05977298bd2"],"B237":["ea2a60f23235c5108cd7c884","de41f5efd41795a56ce2f4d5"],"B238":["c882c2af70b5b958c5b40a36","2b36ec4e05cb0c271b9dfc7f"],"B239":["ea2a60f23235c5108cd7c884","3d5b35a596b6e53041924cdc"],"B240":["ea2a60f23235c5108cd7c884","71f76f4d03ec5bab4e2fed71"],"B241":["ea2a60f23235c5108cd7c884","f4cf4539a9b657e5c3fe8ebd"],"B242":["ea2a60f23235c5108cd7c884","a4f784568823675e32a08f49"],"B243":["ea2a60f23235c5108cd7c884","2861a7309d11749ff08e207f"],"B244":["8556731bf291e24c7c86e118","5ce357fa721974dde9ec1ac2"],"B245":["8556731bf291e24c7c86e118","58ab1870dcf61cc26879cffa"],"B246":["c882c2af70b5b958c5b40a36","dc22bd3a6fa8dbdf5d97e522"],"B247":["8556731bf291e24c7c86e118","470793b980b271d674bd55a6"],"B248":["8556731bf291e24c7c86e118","edcdcb2349bfb7b56e6f7da7"],"B249":["ea2a60f23235c5108cd7c884","14c3ad055824206e1b04cc0c"],"B250":["c882c2af70b5b958c5b40a36","c93710fcab8a5fc4a0335438"],"B251":["8556731bf291e24c7c86e118","a023cbee06cf91f84cd85e0b"],"B252":["c882c2af70b5b958c5b40a36","210817161a14fedbed63c618"],"B253":["c882c2af70b5b958c5b40a36","451c4c790ff6b66ed61eb9ab"],"B254":["8556731bf291e24c7c86e118","bf7e5c7f30a3db7a5c2a7b7d"],"B255":["8556731bf291e24c7c86e118","9971f0f31fbe1f15aeabe5e6"],"B256":["8556731bf291e24c7c86e118","0f646ee295927ad2c1b35c20"],"B257":["c882c2af70b5b958c5b40a36","57c43753585ad8b35e799072"],"B258":["8556731bf291e24c7c86e118","bc878a5a8de6117721f0dd42"],"B259":["c882c2af70b5b958c5b40a36","38f7e3f0ab56477b87dd7c9a"],"B260":["c882c2af70b5b958c5b40a36","0db2386aa7fab5b323a6589a"],"B261":["8556731bf291e24c7c86e118","649776c4ac9d549bb623641f"],"B262":["8556731bf291e24c7c86e118","dfdced9c4accd9e608babbf7"],"B263":["8556731bf291e24c7c86e118","ad4753201cbcdcfb291197d6"],"B276":["16b311120de71115a57455a6","bc969e64f64cb321f2109ecf"],"B277":["91e910049f1c699b6cff63e4","2890fe4aecbc5e69deb5f049"],"B278":["16b311120de71115a57455a6","c0f3f97b3aa467446b3aa94d"],"B279":["91e910049f1c699b6cff63e4","f9ba00fe55dacd1e0d4265d5"],"B280":["91e910049f1c699b6cff63e4","4da927fc759a76f69e27c210"],"B281":["91e910049f1c699b6cff63e4","b511a309957017213af93f15"],"B283":["ebf30dd29ab7ea68dd9cd6d2","13b3b03b063d672241322b01"],"B284":["69c587edce3e5a2af17b5831","7b77174ad232bbf2003d8161"]}} -->
<!-- generated: 3cbaca444ece0ea7c6f96d0691fc12ff3de83b0b @ 2026-12-26 -->
<!-- study:end -->
