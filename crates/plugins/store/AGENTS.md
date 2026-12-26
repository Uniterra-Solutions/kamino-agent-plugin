# store

`kamino-agent-plugin-store` manages local persistence: read-only config `config-v2`, cross-process exclusive lock and revision-guarded conditional writes for shared settings, `position-previews/v2/<digest>.json` preview records (0700 directory, 0600 file, symlink/owner checks, atomic rename + fsync, revision CAS, load/claim/record signature one-time states), and the store task state machine. It does not depend on host or other plugins; depends only on `kernel`, `data`, and `task-contract`.

## Entries and contracts

- Public: `LocalStore` (`new`, `at_default_location`), `StoreReadTask`/`StoreWriteTask`, `PreviewStoreTask` (`run`/`create`/`load`/`claim`/`record_signature`/`outcome`), `store_write_flow` (`src/task.rs`, `machine!`).
- Security: digest accepts only canonical hex; expired, consumed, corrupt, revision conflict, and clock regression are rejected; `unknown` records are retained for status lookup even beyond TTL.
- Tables retain conditional write, preview CAS/validation, and task classification; detail file-path/error helpers are partially pruned.

<!-- study:begin -->

## Branches

| id | branch | behaviour (observable) | trigger (citation) | site | example | notes |
| --- | --- | --- | --- | --- | --- | --- |
| `B01` | propagate error | when `default_config_root()?` fails; the error from `default_config_root()` is propagated | `default_config_root()?` | `crates/plugins/store/src/lib.rs:148` | dependency returns Err for `default_config_root()?` | impure ; partial: helper default_config_root |
| `B02` | Ok arm | value matches `Ok(bytes)`; arm yields `decode_setting(scope, &bytes)` | `Ok(bytes)` | `crates/plugins/store/src/lib.rs:172` | a value like `Ok(bytes)` | impure ; partial: helper read |
| `B03` | NotFound arm | value matches `Err(error) if error.kind() == io::ErrorKind::NotFound`; enters this arm and continues | `Err(error) if error.kind() == io::ErrorKind::NotFound` | `crates/plugins/store/src/lib.rs:173` | a value like `Err(error) if error.kind() == io::ErrorKind::NotFound` | impure ; partial: helper kind |
| `B04` | Err arm | value matches `Err(_)`; arm yields `Err(SafeError::new( SafeErrorCode::SettingUnreadable, SETTING_UNREADABLE, ))` | `Err(_)` | `crates/plugins/store/src/lib.rs:176` | a value like `Err(_)` | impure ; partial: helper read |
| `B05` | create_private_dir dir guard | when `create_private_dir(&dir).is_err()` holds; caller receives `StoreTaskOutcome::new( flow, StoreWriteResult::NotSubmitted(SafeError::new( SafeErrorCode::W…` | `create_private_dir(&dir).is_err()` | `crates/plugins/store/src/lib.rs:188` | input with `create_private_dir(&dir).is_err()` true | impure ; partial: helper create_private_dir |
| `B06` | Ok arm | value matches `Ok(lock)`; arm updates: flow = advance_state(flow, store_write_flow::Event::LockAcquired) | `Ok(lock)` | `crates/plugins/store/src/lib.rs:200` | a value like `Ok(lock)` | impure ; partial: helper acquire_lock |
| `B07` | Err arm | value matches `Err(_)`; arm updates: flow = advance_state(flow, store_write_flow::Event::LockFailed) | `Err(_)` | `crates/plugins/store/src/lib.rs:204` | a value like `Err(_)` | impure ; partial: helper acquire_lock |
| `B08` | Ok arm | value matches `Ok(binding)`; arm updates: flow = advance_state(flow, store_write_flow::Event::VersionRead) | `Ok(binding)` | `crates/plugins/store/src/lib.rs:217` | a value like `Ok(binding)` | impure ; partial: helper read_binding |
| `B09` | Err arm | value matches `Err(error)`; arm updates: flow = advance_state(flow, store_write_flow::Event::VersionReadFailed) | `Err(error)` | `crates/plugins/store/src/lib.rs:221` | a value like `Err(error)` | impure ; partial: helper read_binding |
| `B10` | NoOp arm | value matches `ConditionalWritePlan::NoOp(revision)`; arm updates: flow = advance_state(flow, store_write_flow::Event::UnchangedNoop) | `ConditionalWritePlan::NoOp(revision)` | `crates/plugins/store/src/lib.rs:227` | a value like `ConditionalWritePlan::NoOp(revision)` | impure ; partial: helper plan_conditional_write |
| `B11` | Conflict arm | value matches `ConditionalWritePlan::Conflict(conflict)`; arm updates: flow = advance_state(flow, store_write_flow::Event::RevisionConflict) | `ConditionalWritePlan::Conflict(conflict)` | `crates/plugins/store/src/lib.rs:231` | a value like `ConditionalWritePlan::Conflict(conflict)` | impure ; partial: helper plan_conditional_write |
| `B12` | Write arm | value matches `ConditionalWritePlan::Write(next)`; arm updates: flow = advance_state(flow, store_write_flow::Event::RevisionCurrent) | `ConditionalWritePlan::Write(next)` | `crates/plugins/store/src/lib.rs:235` | a value like `ConditionalWritePlan::Write(next)` | impure ; partial: helper plan_conditional_write |
| `B13` | Set arm | value matches `kamino_agent_data::contracts::BindingChange::Set(_)`; enters this arm and continues | `kamino_agent_data::contracts::BindingChange::Set(_)` | `crates/plugins/store/src/lib.rs:241` | a value like `kamino_agent_data::contracts::BindingChange::Set(_)` | pure |
| `B14` | Clear arm | value matches `kamino_agent_data::contracts::BindingChange::Clear`; enters this arm and continues | `kamino_agent_data::contracts::BindingChange::Clear` | `crates/plugins/store/src/lib.rs:244` | a value like `kamino_agent_data::contracts::BindingChange::Clear` | pure |
| `B15` | Ok arm | value matches `Ok(bytes)`; arm updates: flow = advance_state(flow, store_write_flow::Event::Encoded) | `Ok(bytes)` | `crates/plugins/store/src/lib.rs:250` | a value like `Ok(bytes)` | impure ; partial: helper encode_binding_config |
| `B16` | Err arm | value matches `Err(error)`; arm updates: flow = advance_state(flow, store_write_flow::Event::EncodeFailed) | `Err(error)` | `crates/plugins/store/src/lib.rs:254` | a value like `Err(error)` | impure ; partial: helper encode_binding_config |
| `B22` | Some arm | value matches `Some(next)`; arm yields `next` | `Some(next)` | `crates/plugins/store/src/lib.rs:362` | a value like `Some(next)` | impure ; partial: helper step |
| `B23` | None arm | value matches `None`; arm yields `unreachable!("store_read_flow declares the begin cell"), }; let result = match self.store.read_bind…` | `None` | `crates/plugins/store/src/lib.rs:363` | a value like `None` | impure ; partial: helper step |
| `B24` | Ok arm | value matches `Ok(binding)`; arm updates: flow = flow .step(store_read_flow::Event::ReadOk) .expect("store_read_flow declares read … | `Ok(binding)` | `crates/plugins/store/src/lib.rs:366` | a value like `Ok(binding)` | impure ; partial: helper read_binding |
| `B25` | Err arm | value matches `Err(error)`; arm updates: flow = flow .step(store_read_flow::Event::ReadFailed) .expect("store_read_flow declares r… | `Err(error)` | `crates/plugins/store/src/lib.rs:372` | a value like `Err(error)` | impure ; partial: helper read_binding |
| `B45` | Ok arm | value matches `Ok(Some(dir))`; arm yields `dir` | `Ok(Some(dir))` | `crates/plugins/store/src/preview.rs:109` | a value like `Ok(Some(dir))` | impure ; partial: helper existing_namespace |
| `B46` | Ok arm | value matches `Ok(None)`; arm yields `return unavailable(PREVIEW_UNAVAILABLE)` | `Ok(None)` | `crates/plugins/store/src/preview.rs:110` | a value like `Ok(None)` | impure ; partial: helper existing_namespace |
| `B47` | Err arm | value matches `Err(fault)`; arm yields `return process_fault(fault), }; let _lock = match acquire_preview_lock(&dir)` | `Err(fault)` | `crates/plugins/store/src/preview.rs:111` | a value like `Err(fault)` | impure ; partial: helper existing_namespace |
| `B48` | Ok arm | value matches `Ok(lock)`; arm yields `lock` | `Ok(lock)` | `crates/plugins/store/src/preview.rs:114` | a value like `Ok(lock)` | impure ; partial: helper acquire_preview_lock |
| `B49` | Err arm | value matches `Err(fault)`; arm yields `return process_fault(fault), }; let record = match read_record(&dir, digest)` | `Err(fault)` | `crates/plugins/store/src/preview.rs:115` | a value like `Err(fault)` | impure ; partial: helper acquire_preview_lock |
| `B50` | Ok arm | value matches `Ok(Some(record))`; arm yields `record` | `Ok(Some(record))` | `crates/plugins/store/src/preview.rs:118` | a value like `Ok(Some(record))` | impure ; partial: helper read_record |
| `B51` | Ok arm | value matches `Ok(None)`; arm yields `return unavailable(PREVIEW_UNAVAILABLE)` | `Ok(None)` | `crates/plugins/store/src/preview.rs:119` | a value like `Ok(None)` | impure ; partial: helper read_record |
| `B52` | Err arm | value matches `Err(fault)`; arm yields `return process_fault(fault), }; if now < record.issued_at() { return refused(SafeErrorCode::Contrac…` | `Err(fault)` | `crates/plugins/store/src/preview.rs:120` | a value like `Err(fault)` | impure ; partial: helper read_record |
| `B53` | now record guard | when `now < record.issued_at()` holds; caller receives `refused(SafeErrorCode::ContractViolation, PREVIEW_BACKWARDS)` | `now < record.issued_at()` | `crates/plugins/store/src/preview.rs:122` | input with `now < record.issued_at()` true | impure ; partial: helper issued_at |
| `B54` | now record guard | when `now >= record.expires_at()` holds; caller receives `ProcessResult::Completed(record)` | `now >= record.expires_at()` | `crates/plugins/store/src/preview.rs:125` | input with `now >= record.expires_at()` true | impure ; partial: helper expires_at |
| `B55` | record PreviewState guard | when `matches!(record.state(), PreviewState::Unknown { .. })` holds; caller receives `ProcessResult::Completed(record)` | `matches!(record.state(), PreviewState::Unknown { .. })` | `crates/plugins/store/src/preview.rs:126` | input with `matches!(record.state(), PreviewState::Unknown { .. })` true | impure ; partial: helper matches! |
| `B69` | Ok arm | value matches `Ok(dir)`; arm yields `dir` | `Ok(dir)` | `crates/plugins/store/src/preview.rs:279` | a value like `Ok(dir)` | impure ; partial: helper ensure_preview_namespace |
| `B70` | Err arm | value matches `Err(fault)`; arm yields `return process_write_setup_fault(fault), }; let _lock = match acquire_preview_lock(&dir)` | `Err(fault)` | `crates/plugins/store/src/preview.rs:280` | a value like `Err(fault)` | impure ; partial: helper ensure_preview_namespace |
| `B71` | Ok arm | value matches `Ok(lock)`; arm yields `lock` | `Ok(lock)` | `crates/plugins/store/src/preview.rs:283` | a value like `Ok(lock)` | impure ; partial: helper acquire_preview_lock |
| `B72` | Err arm | value matches `Err(fault)`; arm yields `return process_write_setup_fault(fault), }; let current = match read_record(&dir, digest)` | `Err(fault)` | `crates/plugins/store/src/preview.rs:284` | a value like `Err(fault)` | impure ; partial: helper acquire_preview_lock |
| `B73` | Ok arm | value matches `Ok(current)`; arm yields `current` | `Ok(current)` | `crates/plugins/store/src/preview.rs:287` | a value like `Ok(current)` | impure ; partial: helper read_record |
| `B74` | Err arm | value matches `Err(fault)`; arm yields `return process_fault(fault), }; let proposed = match prepare(current.as_ref())` | `Err(fault)` | `crates/plugins/store/src/preview.rs:288` | a value like `Err(fault)` | impure ; partial: helper read_record |
| `B75` | Ok arm | value matches `Ok(proposed)`; arm yields `proposed` | `Ok(proposed)` | `crates/plugins/store/src/preview.rs:291` | a value like `Ok(proposed)` | impure ; partial: helper prepare |
| `B76` | SettingUnreadable arm | value matches `Err(error) if error.code == SafeErrorCode::SettingUnreadable`; caller receives `ProcessResult::Unavailable(error)` | `Err(error) if error.code == SafeErrorCode::SettingUnreadable` | `crates/plugins/store/src/preview.rs:292` | a value like `Err(error) if error.code == SafeErrorCode::SettingUnreadable` | impure ; partial: helper prepare |
| `B77` | Err arm | value matches `Err(error)`; arm yields `return ProcessResult::Refused(error), }; let next = match validate_change(current.as_ref(), propose…` | `Err(error)` | `crates/plugins/store/src/preview.rs:295` | a value like `Err(error)` | impure ; partial: helper prepare |
| `B78` | Ok arm | value matches `Ok(next)`; arm yields `next` | `Ok(next)` | `crates/plugins/store/src/preview.rs:299` | a value like `Ok(next)` | impure ; partial: helper validate_change |
| `B79` | Err arm | value matches `Err(error)`; arm yields `return ProcessResult::Refused(error), }; let bytes = match encode_preview_record(&next)` | `Err(error)` | `crates/plugins/store/src/preview.rs:300` | a value like `Err(error)` | impure ; partial: helper validate_change |
| `B80` | Ok arm | value matches `Ok(bytes)`; arm yields `bytes` | `Ok(bytes)` | `crates/plugins/store/src/preview.rs:303` | a value like `Ok(bytes)` | impure ; partial: helper encode_preview_record |
| `B81` | Err arm | value matches `Err(error)`; arm yields `return ProcessResult::Refused(error), }; let create_only = current.is_none(); match write_record_at…` | `Err(error)` | `crates/plugins/store/src/preview.rs:304` | a value like `Err(error)` | impure ; partial: helper encode_preview_record |
| `B82` | Ok arm | value matches `Ok(())`; arm yields `ProcessResult::Completed(next)` | `Ok(())` | `crates/plugins/store/src/preview.rs:308` | a value like `Ok(())` | impure ; partial: helper write_record_atomic |
| `B83` | Exists) arm | value matches `Err(WriteFault::Exists)`; arm yields `refused(SafeErrorCode::WriteConflict, PREVIEW_EXISTS)` | `Err(WriteFault::Exists)` | `crates/plugins/store/src/preview.rs:309` | a value like `Err(WriteFault::Exists)` | impure ; partial: helper write_record_atomic |
| `B84` | NotPersisted) arm | value matches `Err(WriteFault::NotPersisted)`; arm yields `ProcessResult::Failed(SafeError::new( SafeErrorCode::WriteNotSubmitted, PREVIEW_NOT_PERSISTED, ))` | `Err(WriteFault::NotPersisted)` | `crates/plugins/store/src/preview.rs:310` | a value like `Err(WriteFault::NotPersisted)` | impure ; partial: helper write_record_atomic |
| `B85` | Uncertain) arm | value matches `Err(WriteFault::Uncertain)`; arm yields `ProcessResult::Unavailable(SafeError::new( SafeErrorCode::WriteUncertain, PREVIEW_UNCERTAIN, ))` | `Err(WriteFault::Uncertain)` | `crates/plugins/store/src/preview.rs:314` | a value like `Err(WriteFault::Uncertain)` | impure ; partial: helper write_record_atomic |
| `B97` | proposed digest guard | when `proposed.digest() != digest` holds; caller receives `Err(SafeError::new( SafeErrorCode::ContractViolation, PREVIEW_INVALID_RECORD, ))` | `proposed.digest() != digest` | `crates/plugins/store/src/preview.rs:376` | input with `proposed.digest() != digest` true | impure ; partial: helper digest |
| `B98` | None arm | value matches `None`; caller receives `Err(SafeError::new( SafeErrorCode::WriteConflict, PREVIEW_CONFLICT, ))` | `None` | `crates/plugins/store/src/preview.rs:383` | a value like `None` | pure |
| `B99` | expected_revision Revision guard | when `expected_revision != Revision::INITIAL \|\| proposed.revision() != Revision::INITIAL` holds; caller receives `Err(SafeError::new( SafeErrorCode::WriteConflict, PREVIEW_CONFLICT, ))` | `expected_revision != Revision::INITIAL \|\| proposed.revision() != Revision::INITIAL` | `crates/plugins/store/src/preview.rs:384` | input with `expected_revision != Revision::INITIAL \|\| proposed.revision…` true | impure ; partial: helper revision |
| `B100` | proposed PreviewState guard | when `!matches!(proposed.state(), PreviewState::Available)` holds; caller receives `Err(SafeError::new( SafeErrorCode::ContractViolation, PREVIEW_INVALID_RECORD, ))` | `!matches!(proposed.state(), PreviewState::Available)` | `crates/plugins/store/src/preview.rs:390` | input with `!matches!(proposed.state(), PreviewState::Available)` true | impure ; partial: helper matches! |
| `B101` | now proposed guard | when `now < proposed.issued_at()` holds; caller receives `Err(SafeError::new( SafeErrorCode::ContractViolation, PREVIEW_BACKWARDS, ))` | `now < proposed.issued_at()` | `crates/plugins/store/src/preview.rs:396` | input with `now < proposed.issued_at()` true | impure ; partial: helper issued_at |
| `B102` | now proposed guard | when `now >= proposed.expires_at()` holds; caller receives `Err(SafeError::new( SafeErrorCode::ContractViolation, PREVIEW_EXPIRED, ))` | `now >= proposed.expires_at()` | `crates/plugins/store/src/preview.rs:402` | input with `now >= proposed.expires_at()` true | impure ; partial: helper expires_at |
| `B103` | Some arm | value matches `Some(current)`; caller receives `Err(SafeError::new( SafeErrorCode::WriteConflict, PREVIEW_CONFLICT, ))` | `Some(current)` | `crates/plugins/store/src/preview.rs:410` | a value like `Some(current)` | pure |
| `B104` | expected_revision current guard | when `expected_revision != current.revision()` holds; caller receives `Err(SafeError::new( SafeErrorCode::WriteConflict, PREVIEW_CONFLICT, ))` | `expected_revision != current.revision()` | `crates/plugins/store/src/preview.rs:411` | input with `expected_revision != current.revision()` true | impure ; partial: helper revision |
| `B105` | proposed PreviewState guard | when `matches!(proposed.state(), PreviewState::Available)` holds; caller receives `Err(SafeError::new(SafeErrorCode::WriteConflict, PREVIEW_EXISTS))` | `matches!(proposed.state(), PreviewState::Available)` | `crates/plugins/store/src/preview.rs:417` | input with `matches!(proposed.state(), PreviewState::Available)` true | impure ; partial: helper matches! |
| `B106` | propagate error | when `next_revision(current.revision())?` fails; the error from `next_revision(current.revision())` is propagated | `next_revision(current.revision())?` | `crates/plugins/store/src/preview.rs:420` | dependency returns Err for `next_revision(current.revision())?` | impure ; partial: helper next_revision |
| `B107` | proposed revision guard | when `proposed.revision() != expected_next` holds; caller receives `Err(SafeError::new( SafeErrorCode::ContractViolation, PREVIEW_INVALID_RECORD, ))` | `proposed.revision() != expected_next` | `crates/plugins/store/src/preview.rs:421` | input with `proposed.revision() != expected_next` true | impure ; partial: helper revision |
| `B108` | proposed canonical_payload guard | when `proposed.canonical_payload() != current.canonical_payload() \|\| proposed.nonce() != current.nonce() …` holds; caller receives `Err(SafeError::new( SafeErrorCode::ContractViolation, PREVIEW_INVALID_RECORD, ))` | `proposed.canonical_payload() != current.canonical_payload()                 \|\| proposed.nonce() != current.nonce()                 \|\| proposed.issued_at() != current.issued_at()                 \|\| proposed.expires_at() != current.expires_at()                 \|\| proposed.schema_version() != current.schema_version()` | `crates/plugins/store/src/preview.rs:427` | input with `proposed.canonical_payload() != current.canonical_payload()…` true | impure ; partial: helper canonical_payload |
| `B109` | now current guard | when `now < current.issued_at()` holds; caller receives `Err(SafeError::new( SafeErrorCode::ContractViolation, PREVIEW_BACKWARDS, ))` | `now < current.issued_at()` | `crates/plugins/store/src/preview.rs:438` | input with `now < current.issued_at()` true | impure ; partial: helper issued_at |
| `B110` | previous_timestamp state_timestamp guard | when `let Some(previous_timestamp) = state_timestamp(current.state())` holds; caller receives `Err(SafeError::new( SafeErrorCode::ContractViolation, PREVIEW_CLOCK_ORDER, ))` | `let Some(previous_timestamp) = state_timestamp(current.state())` | `crates/plugins/store/src/preview.rs:444` | input with `let Some(previous_timestamp) = state_timestamp(current.stat…` true | impure ; partial: helper state |
| `B111` | now previous_timestamp guard | when `now < previous_timestamp` holds; caller receives `Err(SafeError::new( SafeErrorCode::ContractViolation, PREVIEW_CLOCK_ORDER, ))` | `now < previous_timestamp` | `crates/plugins/store/src/preview.rs:445` | input with `now < previous_timestamp` true | impure ; partial: external read previous_timestamp |
| `B112` | current PreviewState guard | when `matches!(current.state(), PreviewState::Available) && matches!(proposed.state(), PreviewState::Clai…` holds; caller receives `Err(SafeError::new( SafeErrorCode::ContractViolation, PREVIEW_EXPIRED, ))` | `matches!(current.state(), PreviewState::Available)                 && matches!(proposed.state(), PreviewState::Claimed { .. })                 && now >= current.expires_at()` | `crates/plugins/store/src/preview.rs:452` | input with `matches!(current.state(), PreviewState::Available) && match…` true | impure ; partial: helper expires_at |
| `B113` | propagate error | when `validate_transition(current, &proposed, now)?` fails; the error from `validate_transition(current, &proposed, now)` is propagated | `validate_transition(current, &proposed, now)?` | `crates/plugins/store/src/preview.rs:461` | dependency returns Err for `validate_transition(current, &proposed, now)?` | impure ; partial: helper validate_transition |
| `B114` | Claimed arm | value matches `(PreviewState::Available, PreviewState::Claimed { claimed_at })`; caller receives `Err(invalid())` | `(PreviewState::Available, PreviewState::Claimed { claimed_at })` | `crates/plugins/store/src/preview.rs:475` | a value like `(PreviewState::Available, PreviewState::Claimed { claimed_a…` | impure ; partial: helper state |
| `B115` | claimed_at now guard | when `*claimed_at != now \|\| now >= current.expires_at()` holds; caller receives `Err(invalid())` | `*claimed_at != now \|\| now >= current.expires_at()` | `crates/plugins/store/src/preview.rs:476` | input with `*claimed_at != now \|\| now >= current.expires_at()` true | impure ; partial: external read claimed_at |
| `B116` | SignedVerified arm | value matches `( PreviewState::Claimed { .. }, PreviewState::SignedVerified { signature: _, signed_at, }…`; caller receives `Err(invalid())` | `(             PreviewState::Claimed { .. },             PreviewState::SignedVerified {                 signature: _,                 signed_at,             },         )` | `crates/plugins/store/src/preview.rs:481` | a value like `( PreviewState::Claimed { .. }, PreviewState::SignedVerifie…` | impure ; partial: helper state |
| `B117` | signed_at now guard | when `*signed_at != now` holds; caller receives `Err(invalid())` | `*signed_at != now` | `crates/plugins/store/src/preview.rs:488` | input with `*signed_at != now` true | impure ; partial: external read signed_at |
| `B118` | Frozen arm | value matches `( PreviewState::SignedVerified { signature, .. }, PreviewState::Frozen { signature: next_…`; caller receives `Err(invalid())` | `(             PreviewState::SignedVerified { signature, .. },             PreviewState::Frozen {                 signature: next_signature,                 frozen_at,             },         )` | `crates/plugins/store/src/preview.rs:493` | a value like `( PreviewState::SignedVerified { signature, .. }, PreviewSt…` | impure ; partial: helper state |
| `B119` | frozen_at now guard | when `*frozen_at != now \|\| next_signature != signature` holds; caller receives `Err(invalid())` | `*frozen_at != now \|\| next_signature != signature` | `crates/plugins/store/src/preview.rs:500` | input with `*frozen_at != now \|\| next_signature != signature` true | impure ; partial: external read frozen_at,next_signature |
| `B120` | Submitted arm | value matches `( PreviewState::Frozen { signature, .. }, PreviewState::Submitted { signature: next_signa…`; caller receives `Err(invalid())` | `(             PreviewState::Frozen { signature, .. },             PreviewState::Submitted {                 signature: next_signature,                 submitted_at,             },         )` | `crates/plugins/store/src/preview.rs:505` | a value like `( PreviewState::Frozen { signature, .. }, PreviewState::Sub…` | impure ; partial: helper state |
| `B121` | submitted_at now guard | when `*submitted_at != now \|\| next_signature != signature` holds; caller receives `Err(invalid())` | `*submitted_at != now \|\| next_signature != signature` | `crates/plugins/store/src/preview.rs:512` | input with `*submitted_at != now \|\| next_signature != signature` true | impure ; partial: external read next_signature,signature |
| `B122` | Confirmed arm | value matches `( PreviewState::Submitted { signature, .. }, PreviewState::Confirmed { signature: next_si…`; caller receives `Err(invalid())` | `(             PreviewState::Submitted { signature, .. },             PreviewState::Confirmed {                 signature: next_signature,                 slot: _,                 confirmed_at,             },         )` | `crates/plugins/store/src/preview.rs:517` | a value like `( PreviewState::Submitted { signature, .. }, PreviewState::…` | impure ; partial: helper state |
| `B123` | confirmed_at now guard | when `*confirmed_at != now \|\| next_signature != signature` holds; caller receives `Err(invalid())` | `*confirmed_at != now \|\| next_signature != signature` | `crates/plugins/store/src/preview.rs:525` | input with `*confirmed_at != now \|\| next_signature != signature` true | impure ; partial: external read confirmed_at,next_signature |
| `B124` | Failed arm | value matches `( PreviewState::Claimed { .. } \| PreviewState::SignedVerified { .. } \| PreviewState::Froz…`; caller receives `Err(invalid())` | `(             PreviewState::Claimed { .. }             \| PreviewState::SignedVerified { .. }             \| PreviewState::Frozen { .. }             \| PreviewState::Submitted { .. },             PreviewState::Failed {                 signature,                 failed_at,             },         )` | `crates/plugins/store/src/preview.rs:530` | a value like `( PreviewState::Claimed { .. } \| PreviewState::SignedVerifi…` | impure ; partial: helper state |
| `B125` | failed_at now guard | when `*failed_at != now \|\| *signature != current_signature` holds; caller receives `Err(invalid())` | `*failed_at != now \|\| *signature != current_signature` | `crates/plugins/store/src/preview.rs:540` | input with `*failed_at != now \|\| *signature != current_signature` true | impure ; partial: external read failed_at,signature |
| `B126` | Unknown arm | value matches `( PreviewState::Claimed { .. } \| PreviewState::SignedVerified { .. } \| PreviewState::Froz…`; caller receives `Err(invalid())` | `(             PreviewState::Claimed { .. }             \| PreviewState::SignedVerified { .. }             \| PreviewState::Frozen { .. }             \| PreviewState::Submitted { .. },             PreviewState::Unknown {                 signature,                 observed_at,             },         )` | `crates/plugins/store/src/preview.rs:545` | a value like `( PreviewState::Claimed { .. } \| PreviewState::SignedVerifi…` | impure ; partial: helper state |
| `B127` | observed_at now guard | when `*observed_at != now \|\| *signature != current_signature` holds; caller receives `Err(invalid())` | `*observed_at != now \|\| *signature != current_signature` | `crates/plugins/store/src/preview.rs:555` | input with `*observed_at != now \|\| *signature != current_signature` true | impure ; partial: external read observed_at,signature |
| `B128` | default arm | value matches `_`; arm yields `Err(invalid()), } }` | `_` | `crates/plugins/store/src/preview.rs:560` | a value like `_` | impure ; partial: helper state |
| `B232` | proposal expected_revision guard | when `proposal.expected_revision != current.revision` holds; caller receives `ConditionalWritePlan::Conflict(WriteConflict { expected: proposal.expected_revision, actual:…` | `proposal.expected_revision != current.revision` | `crates/plugins/store/src/task.rs:124` | input with `proposal.expected_revision != current.revision` true | pure |
| `B233` | Set arm | value matches `BindingChange::Set(wallet) if current.wallet() == Some(wallet)`; enters this arm and continues | `BindingChange::Set(wallet) if current.wallet() == Some(wallet)` | `crates/plugins/store/src/task.rs:131` | a value like `BindingChange::Set(wallet) if current.wallet() == Some(wall…` | impure ; partial: helper Some |
| `B234` | Bound arm | value matches `BindingChange::Clear if !matches!(current.state, BindingState::Bound(_))`; enters this arm and continues | `BindingChange::Clear if !matches!(current.state, BindingState::Bound(_))` | `crates/plugins/store/src/task.rs:134` | a value like `BindingChange::Clear if !matches!(current.state, BindingSta…` | impure ; partial: helper matches! |
| `B235` | Set arm | value matches `BindingChange::Set(wallet)`; enters this arm and continues | `BindingChange::Set(wallet)` | `crates/plugins/store/src/task.rs:137` | a value like `BindingChange::Set(wallet)` | pure |
| `B236` | Clear arm | value matches `BindingChange::Clear`; enters this arm and continues | `BindingChange::Clear` | `crates/plugins/store/src/task.rs:140` | a value like `BindingChange::Clear` | pure |
| `B237` | Applied arm | value matches `Self::Applied`; arm yields `store_write_flow::State::Applied` | `Self::Applied` | `crates/plugins/store/src/task.rs:158` | a value like `Self::Applied` | state |
| `B238` | Conflict arm | value matches `Self::Conflict`; arm yields `store_write_flow::State::Conflict` | `Self::Conflict` | `crates/plugins/store/src/task.rs:159` | a value like `Self::Conflict` | state |
| `B239` | NotSubmitted arm | value matches `Self::NotSubmitted`; arm yields `store_write_flow::State::NotSubmitted` | `Self::NotSubmitted` | `crates/plugins/store/src/task.rs:160` | a value like `Self::NotSubmitted` | state |
| `B240` | Uncertain arm | value matches `Self::Uncertain`; arm yields `store_write_flow::State::Uncertain, } }` | `Self::Uncertain` | `crates/plugins/store/src/task.rs:161` | a value like `Self::Uncertain` | state |
| `B241` | Applied arm | value matches `store_write_flow::State::Applied`; arm yields `Some(Self::Applied)` | `store_write_flow::State::Applied` | `crates/plugins/store/src/task.rs:167` | a value like `store_write_flow::State::Applied` | pure |
| `B242` | Conflict arm | value matches `store_write_flow::State::Conflict`; arm yields `Some(Self::Conflict)` | `store_write_flow::State::Conflict` | `crates/plugins/store/src/task.rs:168` | a value like `store_write_flow::State::Conflict` | pure |
| `B243` | NotSubmitted arm | value matches `store_write_flow::State::NotSubmitted`; arm yields `Some(Self::NotSubmitted)` | `store_write_flow::State::NotSubmitted` | `crates/plugins/store/src/task.rs:169` | a value like `store_write_flow::State::NotSubmitted` | pure |
| `B244` | Uncertain arm | value matches `store_write_flow::State::Uncertain`; arm yields `Some(Self::Uncertain)` | `store_write_flow::State::Uncertain` | `crates/plugins/store/src/task.rs:170` | a value like `store_write_flow::State::Uncertain` | pure |
| `B245` | default arm | value matches `_`; arm yields `None, } }` | `_` | `crates/plugins/store/src/task.rs:171` | a value like `_` | pure |
| `B246` | Applied arm | value matches `StoreWriteResult::Applied(_)`; arm yields `Self::Applied` | `StoreWriteResult::Applied(_)` | `crates/plugins/store/src/task.rs:177` | a value like `StoreWriteResult::Applied(_)` | pure |
| `B247` | Conflict arm | value matches `StoreWriteResult::Conflict(_)`; arm yields `Self::Conflict` | `StoreWriteResult::Conflict(_)` | `crates/plugins/store/src/task.rs:178` | a value like `StoreWriteResult::Conflict(_)` | pure |
| `B248` | NotSubmitted arm | value matches `StoreWriteResult::NotSubmitted(_)`; arm yields `Self::NotSubmitted` | `StoreWriteResult::NotSubmitted(_)` | `crates/plugins/store/src/task.rs:179` | a value like `StoreWriteResult::NotSubmitted(_)` | pure |
| `B249` | Uncertain arm | value matches `StoreWriteResult::Uncertain(_)`; arm yields `Self::Uncertain, } } }` | `StoreWriteResult::Uncertain(_)` | `crates/plugins/store/src/task.rs:180` | a value like `StoreWriteResult::Uncertain(_)` | pure |

## Selection paths

```mermaid
flowchart TD
  E0(["store::at_default_location"])
  P1{"default_config_root()?<br/>crates/plugins/store/src/lib.rs:148"}
  B01["B01 propagate error"]
  E0 --> P1
  P1 -- "yes" --> B01
```

```mermaid
flowchart TD
  E0(["store::read_binding"])
  P1{"Ok(bytes)<br/>crates/plugins/store/src/lib.rs:172"}
  B02["B02 Ok arm"]
  E0 --> P1
  P1 -- "yes" --> B02
  P2{"Err(error) if error.kind() == io::ErrorKind::NotFound<br/>crates/plugins/store/src/lib.rs:173"}
  B03["B03 NotFound arm"]
  E0 --> P2
  P2 -- "yes" --> B03
  P3{"Err(_)<br/>crates/plugins/store/src/lib.rs:176"}
  B04["B04 Err arm"]
  E0 --> P3
  P3 -- "yes" --> B04
```

```mermaid
flowchart TD
  E0(["store::apply_conditional_task"])
  P1{"create_private_dir(&amp;dir).is_err()<br/>crates/plugins/store/src/lib.rs:188"}
  B05["B05 create_private_dir dir guard"]
  E0 --> P1
  P1 -- "yes" --> B05
  P2{"Ok(lock)<br/>crates/plugins/store/src/lib.rs:200"}
  B06["B06 Ok arm"]
  E0 --> P2
  P2 -- "yes" --> B06
  P3{"Err(_)<br/>crates/plugins/store/src/lib.rs:204"}
  B07["B07 Err arm"]
  E0 --> P3
  P3 -- "yes" --> B07
  P4{"Ok(binding)<br/>crates/plugins/store/src/lib.rs:217"}
  B08["B08 Ok arm"]
  E0 --> P4
  P4 -- "yes" --> B08
  P5{"Err(error)<br/>crates/plugins/store/src/lib.rs:221"}
  B09["B09 Err arm"]
  E0 --> P5
  P5 -- "yes" --> B09
  P6{"ConditionalWritePlan::NoOp(revision)<br/>crates/plugins/store/src/lib.rs:227"}
  B10["B10 NoOp arm"]
  E0 --> P6
  P6 -- "yes" --> B10
  P7{"ConditionalWritePlan::Conflict(conflict)<br/>crates/plugins/store/src/lib.rs:231"}
  B11["B11 Conflict arm"]
  E0 --> P7
  P7 -- "yes" --> B11
  P8{"ConditionalWritePlan::Write(next)<br/>crates/plugins/store/src/lib.rs:235"}
  B12["B12 Write arm"]
  E0 --> P8
  P8 -- "yes" --> B12
  P9{"kamino_agent_data::contracts::BindingChange::Set(_)<br/>crates/plugins/store/src/lib.rs:241"}
  B13["B13 Set arm"]
  E0 --> P9
  P9 -- "yes" --> B13
  P10{"kamino_agent_data::contracts::BindingChange::Clear<br/>crates/plugins/store/src/lib.rs:244"}
  B14["B14 Clear arm"]
  E0 --> P10
  P10 -- "yes" --> B14
  P11{"Ok(bytes)<br/>crates/plugins/store/src/lib.rs:250"}
  B15["B15 Ok arm"]
  E0 --> P11
  P11 -- "yes" --> B15
  P12{"Err(error)<br/>crates/plugins/store/src/lib.rs:254"}
  B16["B16 Err arm"]
  E0 --> P12
  P12 -- "yes" --> B16
```

```mermaid
flowchart TD
  E0(["store::run"])
  P1{"Some(next)<br/>crates/plugins/store/src/lib.rs:362"}
  B22["B22 Some arm"]
  E0 --> P1
  P1 -- "yes" --> B22
  P2{"None<br/>crates/plugins/store/src/lib.rs:363"}
  B23["B23 None arm"]
  E0 --> P2
  P2 -- "yes" --> B23
  P3{"Ok(binding)<br/>crates/plugins/store/src/lib.rs:366"}
  B24["B24 Ok arm"]
  E0 --> P3
  P3 -- "yes" --> B24
  P4{"Err(error)<br/>crates/plugins/store/src/lib.rs:372"}
  B25["B25 Err arm"]
  E0 --> P4
  P4 -- "yes" --> B25
```

```mermaid
flowchart TD
  E0(["store::load"])
  P1{"Ok(Some(dir))<br/>crates/plugins/store/src/preview.rs:109"}
  B45["B45 Ok arm"]
  E0 --> P1
  P1 -- "yes" --> B45
  P2{"Ok(None)<br/>crates/plugins/store/src/preview.rs:110"}
  B46["B46 Ok arm"]
  E0 --> P2
  P2 -- "yes" --> B46
  P3{"Err(fault)<br/>crates/plugins/store/src/preview.rs:111"}
  B47["B47 Err arm"]
  E0 --> P3
  P3 -- "yes" --> B47
  P4{"Ok(lock)<br/>crates/plugins/store/src/preview.rs:114"}
  B48["B48 Ok arm"]
  E0 --> P4
  P4 -- "yes" --> B48
  P5{"Err(fault)<br/>crates/plugins/store/src/preview.rs:115"}
  B49["B49 Err arm"]
  E0 --> P5
  P5 -- "yes" --> B49
  P6{"Ok(Some(record))<br/>crates/plugins/store/src/preview.rs:118"}
  B50["B50 Ok arm"]
  E0 --> P6
  P6 -- "yes" --> B50
  P7{"Ok(None)<br/>crates/plugins/store/src/preview.rs:119"}
  B51["B51 Ok arm"]
  E0 --> P7
  P7 -- "yes" --> B51
  P8{"Err(fault)<br/>crates/plugins/store/src/preview.rs:120"}
  B52["B52 Err arm"]
  E0 --> P8
  P8 -- "yes" --> B52
  P9{"now &lt; record.issued_at()<br/>crates/plugins/store/src/preview.rs:122"}
  B53["B53 now record guard"]
  E0 --> P9
  P9 -- "yes" --> B53
  P10{"now &gt;= record.expires_at()<br/>crates/plugins/store/src/preview.rs:125"}
  B54["B54 now record guard"]
  E0 --> P10
  P10 -- "yes" --> B54
  P11{"matches!(record.state(), PreviewState::Unknown &#123; .. &#125;)<br/>crates/plugins/store/src/preview.rs:126"}
  B55["B55 record PreviewState guard"]
  E0 --> P11
  P11 -- "yes" --> B55
```

```mermaid
flowchart TD
  E0(["store::apply_proposed"])
  P1{"Ok(dir)<br/>crates/plugins/store/src/preview.rs:279"}
  B69["B69 Ok arm"]
  E0 --> P1
  P1 -- "yes" --> B69
  P2{"Err(fault)<br/>crates/plugins/store/src/preview.rs:280"}
  B70["B70 Err arm"]
  E0 --> P2
  P2 -- "yes" --> B70
  P3{"Ok(lock)<br/>crates/plugins/store/src/preview.rs:283"}
  B71["B71 Ok arm"]
  E0 --> P3
  P3 -- "yes" --> B71
  P4{"Err(fault)<br/>crates/plugins/store/src/preview.rs:284"}
  B72["B72 Err arm"]
  E0 --> P4
  P4 -- "yes" --> B72
  P5{"Ok(current)<br/>crates/plugins/store/src/preview.rs:287"}
  B73["B73 Ok arm"]
  E0 --> P5
  P5 -- "yes" --> B73
  P6{"Err(fault)<br/>crates/plugins/store/src/preview.rs:288"}
  B74["B74 Err arm"]
  E0 --> P6
  P6 -- "yes" --> B74
  P7{"Ok(proposed)<br/>crates/plugins/store/src/preview.rs:291"}
  B75["B75 Ok arm"]
  E0 --> P7
  P7 -- "yes" --> B75
  P8{"Err(error) if error.code == SafeErrorCode::SettingUnreadable<br/>crates/plugins/store/src/preview.rs:292"}
  B76["B76 SettingUnreadable arm"]
  E0 --> P8
  P8 -- "yes" --> B76
  P9{"Err(error)<br/>crates/plugins/store/src/preview.rs:295"}
  B77["B77 Err arm"]
  E0 --> P9
  P9 -- "yes" --> B77
  P10{"Ok(next)<br/>crates/plugins/store/src/preview.rs:299"}
  B78["B78 Ok arm"]
  E0 --> P10
  P10 -- "yes" --> B78
  P11{"Err(error)<br/>crates/plugins/store/src/preview.rs:300"}
  B79["B79 Err arm"]
  E0 --> P11
  P11 -- "yes" --> B79
  P12{"Ok(bytes)<br/>crates/plugins/store/src/preview.rs:303"}
  B80["B80 Ok arm"]
  E0 --> P12
  P12 -- "yes" --> B80
  P13{"Err(error)<br/>crates/plugins/store/src/preview.rs:304"}
  B81["B81 Err arm"]
  E0 --> P13
  P13 -- "yes" --> B81
  P14{"Ok(())<br/>crates/plugins/store/src/preview.rs:308"}
  B82["B82 Ok arm"]
  E0 --> P14
  P14 -- "yes" --> B82
  P15{"Err(WriteFault::Exists)<br/>crates/plugins/store/src/preview.rs:309"}
  B83["B83 Exists) arm"]
  E0 --> P15
  P15 -- "yes" --> B83
  P16{"Err(WriteFault::NotPersisted)<br/>crates/plugins/store/src/preview.rs:310"}
  B84["B84 NotPersisted) arm"]
  E0 --> P16
  P16 -- "yes" --> B84
  P17{"Err(WriteFault::Uncertain)<br/>crates/plugins/store/src/preview.rs:314"}
  B85["B85 Uncertain) arm"]
  E0 --> P17
  P17 -- "yes" --> B85
```

```mermaid
flowchart TD
  E0(["store::validate_change"])
  P1{"proposed.digest() != digest<br/>crates/plugins/store/src/preview.rs:376"}
  B97["B97 proposed digest guard"]
  E0 --> P1
  P1 -- "yes" --> B97
  P2{"None<br/>crates/plugins/store/src/preview.rs:383"}
  B98["B98 None arm"]
  E0 --> P2
  P2 -- "yes" --> B98
  P3{"expected_revision != Revision::INITIAL &#124;&#124; proposed.revision() != Revision::INITIAL<br/>crates/plugins/store/src/preview.rs:384"}
  B99["B99 expected_revision Revision guard"]
  E0 --> P3
  P3 -- "yes" --> B99
  P4{"!matches!(proposed.state(), PreviewState::Available)<br/>crates/plugins/store/src/preview.rs:390"}
  B100["B100 proposed PreviewState guard"]
  E0 --> P4
  P4 -- "yes" --> B100
  P5{"now &lt; proposed.issued_at()<br/>crates/plugins/store/src/preview.rs:396"}
  B101["B101 now proposed guard"]
  E0 --> P5
  P5 -- "yes" --> B101
  P6{"now &gt;= proposed.expires_at()<br/>crates/plugins/store/src/preview.rs:402"}
  B102["B102 now proposed guard"]
  E0 --> P6
  P6 -- "yes" --> B102
  P7{"Some(current)<br/>crates/plugins/store/src/preview.rs:410"}
  B103["B103 Some arm"]
  E0 --> P7
  P7 -- "yes" --> B103
  P8{"expected_revision != current.revision()<br/>crates/plugins/store/src/preview.rs:411"}
  B104["B104 expected_revision current guard"]
  E0 --> P8
  P8 -- "yes" --> B104
  P9{"matches!(proposed.state(), PreviewState::Available)<br/>crates/plugins/store/src/preview.rs:417"}
  B105["B105 proposed PreviewState guard"]
  E0 --> P9
  P9 -- "yes" --> B105
  P10{"next_revision(current.revision())?<br/>crates/plugins/store/src/preview.rs:420"}
  B106["B106 propagate error"]
  E0 --> P10
  P10 -- "yes" --> B106
  P11{"proposed.revision() != expected_next<br/>crates/plugins/store/src/preview.rs:421"}
  B107["B107 proposed revision guard"]
  E0 --> P11
  P11 -- "yes" --> B107
  P12{"proposed.canonical_payload() != current.canonical_payload() &#124;&#124; proposed.nonce() != current.nonce() &#124;&#124; proposed.issued_at() != current.issued_at() &#124;&#124; proposed.expires_at() != current.expires_at() &#124;&#124; proposed.schema_version() != current.schema_version()<br/>crates/plugins/store/src/preview.rs:427"}
  B108["B108 proposed canonical_payload guard"]
  E0 --> P12
  P12 -- "yes" --> B108
  P13{"now &lt; current.issued_at()<br/>crates/plugins/store/src/preview.rs:438"}
  B109["B109 now current guard"]
  E0 --> P13
  P13 -- "yes" --> B109
  P14{"let Some(previous_timestamp) = state_timestamp(current.state())<br/>crates/plugins/store/src/preview.rs:444"}
  B110["B110 previous_timestamp state_timestamp guard"]
  E0 --> P14
  P14 -- "yes" --> B110
  P15{"now &lt; previous_timestamp<br/>crates/plugins/store/src/preview.rs:445"}
  B111["B111 now previous_timestamp guard"]
  E0 --> P15
  P15 -- "yes" --> B111
  P16{"matches!(current.state(), PreviewState::Available) &amp;&amp; matches!(proposed.state(), PreviewState::Claimed &#123; .. &#125;) &amp;&amp; now &gt;= current.expires_at()<br/>crates/plugins/store/src/preview.rs:452"}
  B112["B112 current PreviewState guard"]
  E0 --> P16
  P16 -- "yes" --> B112
  P17{"validate_transition(current, &amp;proposed, now)?<br/>crates/plugins/store/src/preview.rs:461"}
  B113["B113 propagate error"]
  E0 --> P17
  P17 -- "yes" --> B113
```

```mermaid
flowchart TD
  E0(["store::validate_transition"])
  P1{"(PreviewState::Available, PreviewState::Claimed &#123; claimed_at &#125;)<br/>crates/plugins/store/src/preview.rs:475"}
  B114["B114 Claimed arm"]
  E0 --> P1
  P1 -- "yes" --> B114
  P2{"*claimed_at != now &#124;&#124; now &gt;= current.expires_at()<br/>crates/plugins/store/src/preview.rs:476"}
  B115["B115 claimed_at now guard"]
  E0 --> P2
  P2 -- "yes" --> B115
  P3{"( PreviewState::Claimed &#123; .. &#125;, PreviewState::SignedVerified &#123; signature: _, signed_at, &#125;, )<br/>crates/plugins/store/src/preview.rs:481"}
  B116["B116 SignedVerified arm"]
  E0 --> P3
  P3 -- "yes" --> B116
  P4{"*signed_at != now<br/>crates/plugins/store/src/preview.rs:488"}
  B117["B117 signed_at now guard"]
  E0 --> P4
  P4 -- "yes" --> B117
  P5{"( PreviewState::SignedVerified &#123; signature, .. &#125;, PreviewState::Frozen &#123; signature: next_signature, frozen_at, &#125;, )<br/>crates/plugins/store/src/preview.rs:493"}
  B118["B118 Frozen arm"]
  E0 --> P5
  P5 -- "yes" --> B118
  P6{"*frozen_at != now &#124;&#124; next_signature != signature<br/>crates/plugins/store/src/preview.rs:500"}
  B119["B119 frozen_at now guard"]
  E0 --> P6
  P6 -- "yes" --> B119
  P7{"( PreviewState::Frozen &#123; signature, .. &#125;, PreviewState::Submitted &#123; signature: next_signature, submitted_at, &#125;, )<br/>crates/plugins/store/src/preview.rs:505"}
  B120["B120 Submitted arm"]
  E0 --> P7
  P7 -- "yes" --> B120
  P8{"*submitted_at != now &#124;&#124; next_signature != signature<br/>crates/plugins/store/src/preview.rs:512"}
  B121["B121 submitted_at now guard"]
  E0 --> P8
  P8 -- "yes" --> B121
  P9{"( PreviewState::Submitted &#123; signature, .. &#125;, PreviewState::Confirmed &#123; signature: next_signature, slot: _, confirmed_at, &#125;, )<br/>crates/plugins/store/src/preview.rs:517"}
  B122["B122 Confirmed arm"]
  E0 --> P9
  P9 -- "yes" --> B122
  P10{"*confirmed_at != now &#124;&#124; next_signature != signature<br/>crates/plugins/store/src/preview.rs:525"}
  B123["B123 confirmed_at now guard"]
  E0 --> P10
  P10 -- "yes" --> B123
  P11{"( PreviewState::Claimed &#123; .. &#125; &#124; PreviewState::SignedVerified &#123; .. &#125; &#124; PreviewState::Frozen &#123; .. &#125; &#124; PreviewState::Submitted &#123; .. &#125;, PreviewState::Failed &#123; signature, failed_at, &#125;, )<br/>crates/plugins/store/src/preview.rs:530"}
  B124["B124 Failed arm"]
  E0 --> P11
  P11 -- "yes" --> B124
  P12{"*failed_at != now &#124;&#124; *signature != current_signature<br/>crates/plugins/store/src/preview.rs:540"}
  B125["B125 failed_at now guard"]
  E0 --> P12
  P12 -- "yes" --> B125
  P13{"( PreviewState::Claimed &#123; .. &#125; &#124; PreviewState::SignedVerified &#123; .. &#125; &#124; PreviewState::Frozen &#123; .. &#125; &#124; PreviewState::Submitted &#123; .. &#125;, PreviewState::Unknown &#123; signature, observed_at, &#125;, )<br/>crates/plugins/store/src/preview.rs:545"}
  B126["B126 Unknown arm"]
  E0 --> P13
  P13 -- "yes" --> B126
  P14{"*observed_at != now &#124;&#124; *signature != current_signature<br/>crates/plugins/store/src/preview.rs:555"}
  B127["B127 observed_at now guard"]
  E0 --> P14
  P14 -- "yes" --> B127
  P15{"_<br/>crates/plugins/store/src/preview.rs:560"}
  B128["B128 default arm"]
  E0 --> P15
  P15 -- "yes" --> B128
```

```mermaid
flowchart TD
  E0(["store::plan_conditional_write"])
  P1{"proposal.expected_revision != current.revision<br/>crates/plugins/store/src/task.rs:124"}
  B232["B232 proposal expected_revision guard"]
  E0 --> P1
  P1 -- "yes" --> B232
  P2{"BindingChange::Set(wallet) if current.wallet() == Some(wallet)<br/>crates/plugins/store/src/task.rs:131"}
  B233["B233 Set arm"]
  E0 --> P2
  P2 -- "yes" --> B233
  P3{"BindingChange::Clear if !matches!(current.state, BindingState::Bound(_))<br/>crates/plugins/store/src/task.rs:134"}
  B234["B234 Bound arm"]
  E0 --> P3
  P3 -- "yes" --> B234
  P4{"BindingChange::Set(wallet)<br/>crates/plugins/store/src/task.rs:137"}
  B235["B235 Set arm"]
  E0 --> P4
  P4 -- "yes" --> B235
  P5{"BindingChange::Clear<br/>crates/plugins/store/src/task.rs:140"}
  B236["B236 Clear arm"]
  E0 --> P5
  P5 -- "yes" --> B236
```

```mermaid
flowchart TD
  E0(["store::terminal_state"])
  P1{"Self::Applied<br/>crates/plugins/store/src/task.rs:158"}
  B237["B237 Applied arm"]
  E0 --> P1
  P1 -- "yes" --> B237
  P2{"Self::Conflict<br/>crates/plugins/store/src/task.rs:159"}
  B238["B238 Conflict arm"]
  E0 --> P2
  P2 -- "yes" --> B238
  P3{"Self::NotSubmitted<br/>crates/plugins/store/src/task.rs:160"}
  B239["B239 NotSubmitted arm"]
  E0 --> P3
  P3 -- "yes" --> B239
  P4{"Self::Uncertain<br/>crates/plugins/store/src/task.rs:161"}
  B240["B240 Uncertain arm"]
  E0 --> P4
  P4 -- "yes" --> B240
```

```mermaid
flowchart TD
  E0(["store::from_terminal"])
  P1{"store_write_flow::State::Applied<br/>crates/plugins/store/src/task.rs:167"}
  B241["B241 Applied arm"]
  E0 --> P1
  P1 -- "yes" --> B241
  P2{"store_write_flow::State::Conflict<br/>crates/plugins/store/src/task.rs:168"}
  B242["B242 Conflict arm"]
  E0 --> P2
  P2 -- "yes" --> B242
  P3{"store_write_flow::State::NotSubmitted<br/>crates/plugins/store/src/task.rs:169"}
  B243["B243 NotSubmitted arm"]
  E0 --> P3
  P3 -- "yes" --> B243
  P4{"store_write_flow::State::Uncertain<br/>crates/plugins/store/src/task.rs:170"}
  B244["B244 Uncertain arm"]
  E0 --> P4
  P4 -- "yes" --> B244
  P5{"_<br/>crates/plugins/store/src/task.rs:171"}
  B245["B245 default arm"]
  E0 --> P5
  P5 -- "yes" --> B245
```

```mermaid
flowchart TD
  E0(["store::from_result"])
  P1{"StoreWriteResult::Applied(_)<br/>crates/plugins/store/src/task.rs:177"}
  B246["B246 Applied arm"]
  E0 --> P1
  P1 -- "yes" --> B246
  P2{"StoreWriteResult::Conflict(_)<br/>crates/plugins/store/src/task.rs:178"}
  B247["B247 Conflict arm"]
  E0 --> P2
  P2 -- "yes" --> B247
  P3{"StoreWriteResult::NotSubmitted(_)<br/>crates/plugins/store/src/task.rs:179"}
  B248["B248 NotSubmitted arm"]
  E0 --> P3
  P3 -- "yes" --> B248
  P4{"StoreWriteResult::Uncertain(_)<br/>crates/plugins/store/src/task.rs:180"}
  B249["B249 Uncertain arm"]
  E0 --> P4
  P4 -- "yes" --> B249
```

<!-- retired: B17, B18, B19, B20, B21, B26, B27, B28, B29, B30, B31, B32, B33, B34, B35, B36, B37, B38, B39, B40, B41, B42, B43, B44, B56, B57, B58, B59, B60, B61, B62, B63, B64, B65, B66, B67, B68, B86, B87, B88, B89, B90, B91, B92, B93, B94, B95, B96, B129, B130, B131, B132, B133, B134, B135, B136, B137, B138, B139, B140, B141, B142, B143, B144, B145, B146, B147, B148, B149, B150, B151, B152, B153, B154, B155, B156, B157, B158, B159, B160, B161, B162, B163, B164, B165, B166, B167, B168, B169, B170, B171, B172, B173, B174, B175, B176, B177, B178, B179, B180, B181, B182, B183, B184, B185, B186, B187, B188, B189, B190, B191, B192, B193, B194, B195, B196, B197, B198, B199, B200, B201, B202, B203, B204, B205, B206, B207, B208, B209, B210, B211, B212, B213, B214, B215, B216, B217, B218, B219, B220, B221, B222, B223, B224, B225, B226, B227, B228, B229, B230, B231 -->

<!-- branch-map: {"version":1,"mode":"7dbaa25cd67c004fe4640697","ignored":["00365820f0c3459c67caed32","00d51b7f2038d1515c582cbf","012e05f628a094d372b703f4","0250aca10facc363d994d773","03a3be7283aed00fa24dc367","06a32577f473a98ea727d7a9","07b551807c61cf27b8ee677b","0834d237a80c12bfa584a965","089476a2e42c5e979cccf938","08b55fc8dddda970f57eabb4","0915ba398cc90fd21d78949e","0b3dbe92ee47509a161c0b6b","0b7bc94f656dd389c70f9fad","0b9909d5511308b86ad7c657","14eb411eab6837f873755877","16012c0054598bb298e19c4b","168b9742af456acbb6b08eb7","190c6165ae1d939dfdde37cd","196c2d474f91c176b3e120ec","19f6e72e75faa6abfb4cfa49","1a408a75abd1f84bc3f8acc9","1d256c0fc0cb0836a9bd5114","1dc538488e523060c9973f09","1e058b8d79e33e6ff8a67578","1e225a93864589676b085e83","24a841418eb9ff70a11598dc","24ea08dcfd3032fef0339d73","273906e23bc15cf4e4180ba7","284b120b08c5f28f4717d326","2bc40d9fcc2fe6d4e54c8a77","2d91c78d6456410317ec83f8","3032294fa88e07b8ffe703ab","333cd0b49f2284dae46b534a","341a985d6241f2d0ecd2a6e0","343bd2f57ccc8c794231bf60","34b67224959a8f2651dd27b2","352a20e58972662c81fdf9a0","38450f9c9230f80aa121a2d0","3a0826c360abe4b8d0443610","3acca7788ef60c1abd8f9ba8","3ada85f6fb503c338dfe802b","3b00cd51f3f4a490f8a265d0","3ba4433809170cd03cdbf588","3c8d79b034efbb3be0e2408a","3cb6eac4825b876aaef06eef","3e7286e047f3b07b74680646","441f884981fe1e14527d34a8","44491c856f33b12f59b5cd0c","46b6fe2a00535ef67ee86b86","473eab92b4669fe0a840fb83","4eebd45d769627aaf88a2e41","4f4a4e36975b8fa8a72376b6","50d6f1ee70cf29036a4c6f3d","5294744879fe806b334576b0","52b381e39d9d411729d8f055","595de37a59e71819390b2613","5a172e10142939a597acc10f","5a5dfd0dba95ec381a9a78cf","5ad56dccb0ea59cdae982f01","5eda4886a983688947c4f57b","63845422b8ef6c3c91e7f37c","67c60c90f45e1cc3adcd7f3c","68ba9998bec319d49153f789","68d95ff66c9d921e11deb903","69e8674d1aaf04d10cd0e3a8","6b47bfc543b8befbd3436b9f","6ce8a78ae0acc88cecec8232","7390f86af34aefd91923310c","73e51498b62cf806cac188cb","74f5dae84192ec62f8af6fcc","77d6c6b03b686c3babab9a4a","7a8e9ab5b21a5f43cf779222","7adaedfed16c921481a208c6","7f450505b58c3fb9d63f02c0","7f77e03e63a06ea9755ed8b5","7fe5e2415d6dd338611ce612","8001290250d0b2a0a14d773c","81030f4ffca6078ff7e030c3","81669060fb656b2382173b9b","88cd296a31cca449b550b683","88f4a44efd3937eefb8f6e39","89c7305f3722a3a0ac48394d","8a038d444eb5f8b56bd619c2","8b799d7b3ca42e9e7f6d6386","8cc8a2287a109a997ba75e5e","8cf4b2cd7d59fbffec0e8193","8f558422235b43087adaf087","9207c03fdcd582ffc36eb018","951ddf163eb514f8efb69b31","95f9eebc9895e19cfe4213ba","9a59c091f3470dc4dcb6c239","9b60aa548cb0b0782476c4f0","9c47dced122b290ecf6aae44","9c9d10d64aa5757c94e40ccd","9d156cfd4e1c1ff6db7ab237","9d412dfafae410c15365cf7d","9e89e4dce3cb8a56d8218064","9e95794e5f3001bd8542d242","a10629c855ebb1eda4869d5e","a2875a004bf53710c357193c","a315bf19313685611436d130","a3e46ae6340c92b80de00cab","a740b3f08478e6068a456025","a95caf1d3eaffc937afcb0ac","aa148beaff1b32784b107374","ad4b0c4cf2ffd6f9e83cd287","adfabdeb98fd4ffbbab154c6","afa5e4db7969794691221eb5","afe42e9cd86f8ab7b9b01d09","b0c0c8351adebd08adfcf899","b3e18290eb334a4b56627943","b4829b6a59d80e0cf2592872","b7836ebb840958ade8498b6e","b8336e24cda0fe2e4349e6a1","ba497a62e21c9472bbbedc01","bf58acf4276b17b54733ad69","c1afc32f23e3066b419ed1df","c1e06633ba6f9ed2c90eaffd","c29010b44091be480efaf275","c4b885daa3e5fd563ae3a222","ccbc1035eee5b543e98d1b37","ccedb3a98a07495d4b7f31eb","cde50a40aa2b6a0605314189","d44c95ca307d26a995467007","d6990611bdcbfa545b30f212","d8cb34a7111bd4f763a5330e","d940665a5bcab3b7cfcd30f3","da358085b2c4d7d249a01251","dc2e2d1f02b5b4a73a71f74c","dc7ac3d0bc6726edad2dbb68","dd431648ed6d2c680afc14f7","e180c2e2ffc60e088136af12","e1a5a0462f186fab8ced30af","e1bd007aa4a7146f1fdb6873","e3780e1c124d36aabdacc0c4","e3f9e12f66c9292bd5c7845b","e4e98abc49604a224e7b4162","e69a5df3728978250f21831d","e822020953fc57c081a2cb32","e892c05c04b9206aec7c6173","e8c4cfa2ce7137a0676c2b12","e9c01c0bab116eb58b72d3be","ea9b3d3a83075aba905e335d","ec114ac7af4e304f3c7ceaf7","ee159f07f8baf05647c8d851","f0b385eafb8691a21d78d481","f26802a7412344103de0bddd","f815799f423a8570cd6c01d1","f87959b87c6a4839577796a3","f939de54fe812b975002ab36","fd500a5a66000e6b113dd237"],"rows":{"B01":["6efff840c738277fdf30f333","09ad8bf23c2bc396c2b26c9d"],"B02":["b1330720450e3f82a8e5406b","62ddc40ebda74adf99f2ac2a"],"B03":["b1330720450e3f82a8e5406b","58a6d34ab47ee3a5bdd5e002"],"B04":["b1330720450e3f82a8e5406b","1567874e4c0d6a14622fa41a"],"B05":["3725e0ea2c3fbdbdb07fc0db","a493ba490b83a71f4a0f8bd5"],"B06":["161009c5166406b240bb3216","29a77dfafab29b31e8252e8b"],"B07":["161009c5166406b240bb3216","07de32615716fb777f272f94"],"B08":["161009c5166406b240bb3216","210cd69712ea61f096a51732"],"B09":["161009c5166406b240bb3216","e8f66b3c6c241a82bbdd7c4b"],"B10":["161009c5166406b240bb3216","53801cdabe33534a0bd970cf"],"B11":["161009c5166406b240bb3216","d69c858aae302d51ad2cbe52"],"B12":["161009c5166406b240bb3216","0dcca0192424dfe2452d2a83"],"B13":["161009c5166406b240bb3216","3e82b9ff55316951d4f32057"],"B14":["161009c5166406b240bb3216","f69152027365a6f80e3e7745"],"B15":["161009c5166406b240bb3216","da51f057fa7346e5f8d89ecc"],"B16":["161009c5166406b240bb3216","96d503505a0bcb63cfb4ca43"],"B22":["bb085a9e4413e2db354fa8a0","39e65e61f0ec7ba5ff63d6ba"],"B23":["bb085a9e4413e2db354fa8a0","cb61b2aafaab7987c139c5ff"],"B24":["bb085a9e4413e2db354fa8a0","80950a735bb6f10b22ae0e68"],"B25":["bb085a9e4413e2db354fa8a0","43d64561d7441fc32ef1cb38"],"B45":["b9d72b1ab811c4d478de5e71","8588877f7e5f5e0cf96e8e6c"],"B46":["b9d72b1ab811c4d478de5e71","500c6db2349c392604c4b125"],"B47":["b9d72b1ab811c4d478de5e71","2670782e48d9f19d01721c48"],"B48":["b9d72b1ab811c4d478de5e71","33f1f16dacd840e6c65158b1"],"B49":["b9d72b1ab811c4d478de5e71","74b3550c2d070a623312e08b"],"B50":["b9d72b1ab811c4d478de5e71","c5110b599fe957fadfab0726"],"B51":["b9d72b1ab811c4d478de5e71","740f407bbce95a683fe63d16"],"B52":["b9d72b1ab811c4d478de5e71","7dadccbeda14706d7ee182a1"],"B53":["8950aae9d12ec4478734d450","d084bc565ac3ba6060da4105"],"B54":["8950aae9d12ec4478734d450","0983c3da4e9b7c5b232e8d3d"],"B55":["8950aae9d12ec4478734d450","9ecf0d6207b2e8acabab111f"],"B69":["583856c34d44ab9167992fb2","a802861fc5c68e88f2d54d8e"],"B70":["583856c34d44ab9167992fb2","499addc96e3323097be63255"],"B71":["583856c34d44ab9167992fb2","33f1f16dacd840e6c65158b1"],"B72":["583856c34d44ab9167992fb2","65b2915e6b9108ee2469a159"],"B73":["583856c34d44ab9167992fb2","5f163d6bd1275c3b3a976d33"],"B74":["583856c34d44ab9167992fb2","57a2e77b47dc5a0b7d3e0318"],"B75":["583856c34d44ab9167992fb2","8f588b5cb57a8ea4bf7fdd03"],"B76":["583856c34d44ab9167992fb2","87f4c315c22a2c72475ab49e"],"B77":["583856c34d44ab9167992fb2","56efb7bedf066e05df986a3a"],"B78":["583856c34d44ab9167992fb2","b52304886e5831aa8c5c884e"],"B79":["583856c34d44ab9167992fb2","0d86f859596a808f6e0d2f29"],"B80":["583856c34d44ab9167992fb2","0b2a0cbafc9d13ddafaa1cc3"],"B81":["583856c34d44ab9167992fb2","011aba766b3348dbb80c780d"],"B82":["583856c34d44ab9167992fb2","7588550285ca256869d6315e"],"B83":["583856c34d44ab9167992fb2","6252cadfa98205455d621ac9"],"B84":["583856c34d44ab9167992fb2","f8ea9e19928dc16c58e3ba04"],"B85":["583856c34d44ab9167992fb2","f92385bef3331c1ac7335ee2"],"B97":["061926d09987c1af7a3e48f5","9c144af3c024175e0daa90e0"],"B98":["7103d3ce3b37a3b7340a5a7e","3523208a77c3f420039c4e9b"],"B99":["061926d09987c1af7a3e48f5","a6936f63a2e8988a5b0df28d"],"B100":["061926d09987c1af7a3e48f5","2a6f6b592bfdfeff821ce8f2"],"B101":["061926d09987c1af7a3e48f5","43248fad1fd2f21f4a905a5c"],"B102":["061926d09987c1af7a3e48f5","74f578fb7ab2199ba5741687"],"B103":["7103d3ce3b37a3b7340a5a7e","be784504afc48210dcbabde1"],"B104":["061926d09987c1af7a3e48f5","577edf01a61f93c8786ba8c5"],"B105":["061926d09987c1af7a3e48f5","819dc45385d2be0686a477b8"],"B106":["138020cc11563f230abfd6ec","1d4b24a6a46463b745fa5a36"],"B107":["061926d09987c1af7a3e48f5","fe3c8147087c89bcd70ce519"],"B108":["061926d09987c1af7a3e48f5","293c2101df33e625801e0457"],"B109":["061926d09987c1af7a3e48f5","1651e08e88fcc4312c68010d"],"B110":["061926d09987c1af7a3e48f5","9abd55beb00f916b8c250d13"],"B111":["061926d09987c1af7a3e48f5","8169ee479e3f1ad086bbdad5"],"B112":["061926d09987c1af7a3e48f5","5a46cb2fb6f0d7a2fe8e6632"],"B113":["138020cc11563f230abfd6ec","4e2a71845271b9cd786adc8a"],"B114":["0124423c407193ea6adae2c4","9f0d30afb22fce1750d565db"],"B115":["b47e635672d8c9c85afbd431","0116516acc22c46c46ec414d"],"B116":["0124423c407193ea6adae2c4","02e7538b7a2eded3f3a5b84e"],"B117":["b47e635672d8c9c85afbd431","b6d2a529b1c94afe33044429"],"B118":["0124423c407193ea6adae2c4","407a6d3cdcdf8682f6b52dc4"],"B119":["b47e635672d8c9c85afbd431","6faa0b83d029ff2cd6814a94"],"B120":["0124423c407193ea6adae2c4","bb111d0c380cd235ebd50fc0"],"B121":["b47e635672d8c9c85afbd431","ab2575277ec7ff1ba837ef01"],"B122":["0124423c407193ea6adae2c4","f7fa9636aa7d062d33d081d0"],"B123":["b47e635672d8c9c85afbd431","db0b4ae11687f510e6d47e81"],"B124":["0124423c407193ea6adae2c4","472286061c048036f05f36c7"],"B125":["b47e635672d8c9c85afbd431","0377e9e485c338de8a860a1c"],"B126":["0124423c407193ea6adae2c4","d212074b0e3c2240870c7374"],"B127":["b47e635672d8c9c85afbd431","7da35802a0751689abc4d24f"],"B128":["0124423c407193ea6adae2c4","45c419189f0dce819793d3ac"],"B232":["a199641317cc72def3bd9570","075589db4f1851c06a830d52"],"B233":["98d3681c46aee78b3c4c917d","765004059340aa1a92d0e45e"],"B234":["98d3681c46aee78b3c4c917d","8df6213e12fba007f0fa7502"],"B235":["98d3681c46aee78b3c4c917d","00a617dade4b9b410828a2e4"],"B236":["98d3681c46aee78b3c4c917d","9cad0aa11d731f7f731ce329"],"B237":["2fadf7fc9e38e73ad95eee1b","87f12eba079c7d5b602a93a8"],"B238":["2fadf7fc9e38e73ad95eee1b","133186cc2192758003740587"],"B239":["2fadf7fc9e38e73ad95eee1b","6cf628e52b97c39cb1f51ec8"],"B240":["2fadf7fc9e38e73ad95eee1b","5bac157ce17a12592c9be79a"],"B241":["87ab5f8a2007e390070214b6","db47a0707c5e647159a8100e"],"B242":["87ab5f8a2007e390070214b6","847ee3405f2ab6e0fb9dd486"],"B243":["87ab5f8a2007e390070214b6","24942e8e5a836a2d9fc3af92"],"B244":["87ab5f8a2007e390070214b6","76718e98c8c37a1b902e0703"],"B245":["87ab5f8a2007e390070214b6","25cbaafcd97a50811d2586af"],"B246":["5ea3bd276f32dc21435b5633","944239607a5ab91b1e8bb9c1"],"B247":["5ea3bd276f32dc21435b5633","e824efaba8955ea645018b6a"],"B248":["5ea3bd276f32dc21435b5633","685e55989d696f30521703ec"],"B249":["5ea3bd276f32dc21435b5633","7193bef79e222d16443c7e90"]}} -->
<!-- generated: 3cbaca444ece0ea7c6f96d0691fc12ff3de83b0b @ 2026-12-26 -->
<!-- study:end -->
