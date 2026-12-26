# solana-tx

`kamino-agent-plugin-solana-tx` owns canonical Solana transaction compilation: legacy/v0 messages, ALT decompression, complete instruction/account/meta validation, 1,232-byte limit, message digest, signature assembly, and local strict Ed25519 verification; includes compile/decode/assemble task state machines (`src/task.rs` multiple `machine!`). Depends only on `kernel` and `data`.

## Entries and contracts

- Public: `compile_position_plan`, `validate_position_rules`, `assemble_position_signed`, task flows (`compile_flow`/`decode_flow`/`assemble_flow`, etc., see `src/task.rs`).
- Only checked plans are compiled; extra signers, unknown LUTs, opaque KTX, wrong program/discriminator/meta/flag, signature mismatch, and over 1,232 bytes are rejected.
- Tables retain task classification and compile/position/sign entries; deep wire codec helpers have been pruned.

<!-- study:begin -->

## Branches

| id | branch | behaviour (observable) | trigger (citation) | site | example | notes |
| --- | --- | --- | --- | --- | --- | --- |
| `B180` | propagate error | when `validate_position_rules(plan)?` fails; the error from `validate_position_rules(plan)` is propagated | `validate_position_rules(plan)?` | `crates/plugins/solana-tx/src/position.rs:149` | dependency returns Err for `validate_position_rules(plan)?` | impure ; partial: helper validate_position_rules |
| `B181` | propagate error | when `validate_position_plan(plan, recent_blockhash)?` fails; the error from `validate_position_plan(plan, recent_blockhash)` is propagated | `validate_position_plan(plan, recent_blockhash)?` | `crates/plugins/solana-tx/src/position.rs:153` | dependency returns Err for `validate_position_plan(plan, recent_blockhash)?` | impure ; partial: helper validate_position_plan |
| `B182` | prepared num_signers guard | when `prepared.num_signers() != 1` holds; caller receives `Err(TransactionError::UnsupportedMultiSigner)` | `prepared.num_signers() != 1` | `crates/plugins/solana-tx/src/position.rs:154` | input with `prepared.num_signers() != 1` true | impure ; partial: helper num_signers |
| `B183` | propagate error | when `compile_prepared(&prepared)?` fails; the error from `compile_prepared(&prepared)` is propagated | `compile_prepared(&prepared)?` | `crates/plugins/solana-tx/src/position.rs:158` | dependency returns Err for `compile_prepared(&prepared)?` | impure ; partial: helper compile_prepared |
| `B184` | propagate error | when `encode_message(&raw)?` fails; the error from `encode_message(&raw)` is propagated | `encode_message(&raw)?` | `crates/plugins/solana-tx/src/position.rs:162` | dependency returns Err for `encode_message(&raw)?` | impure ; partial: helper encode_message |
| `B185` | propagate error | when `check_signed_size(bytes.len(), 1)?` fails; the error from `check_signed_size(bytes.len(), 1)` is propagated | `check_signed_size(bytes.len(), 1)?` | `crates/plugins/solana-tx/src/position.rs:163` | dependency returns Err for `check_signed_size(bytes.len(), 1)?` | impure ; partial: helper check_signed_size |
| `B186` | propagate error | when `decode_message_bytes(&bytes, &[])?` fails; the error from `decode_message_bytes(&bytes, &[])` is propagated | `decode_message_bytes(&bytes, &[])?` | `crates/plugins/solana-tx/src/position.rs:166` | dependency returns Err for `decode_message_bytes(&bytes, &[])?` | impure ; partial: helper decode_message_bytes |
| `B187` | decoded version guard | when `decoded.version != MessageVersion::V0 \|\| !decoded.lookup_tables.is_empty() \|\| !decoded.loaded_writa…` holds; caller receives `Err(TransactionError::MalformedMessage)` | `decoded.version != MessageVersion::V0         \|\| !decoded.lookup_tables.is_empty()         \|\| !decoded.loaded_writable.is_empty()         \|\| !decoded.loaded_readonly.is_empty()` | `crates/plugins/solana-tx/src/position.rs:167` | input with `decoded.version != MessageVersion::V0 \|\| !decoded.lookup_ta…` true | pure |
| `B188` | decoded num_required_signatures guard | when `decoded.num_required_signatures == 0` holds; caller receives `Err(TransactionError::MissingSigner)` | `decoded.num_required_signatures == 0` | `crates/plugins/solana-tx/src/position.rs:174` | input with `decoded.num_required_signatures == 0` true | pure |
| `B189` | decoded num_required_signatures guard | when `decoded.num_required_signatures != 1 \|\| decoded.required_signers.len() != 1` holds; caller receives `Err(TransactionError::UnsupportedMultiSigner)` | `decoded.num_required_signatures != 1 \|\| decoded.required_signers.len() != 1` | `crates/plugins/solana-tx/src/position.rs:177` | input with `decoded.num_required_signatures != 1 \|\| decoded.required_si…` true | pure |
| `B190` | decoded num_readonly_signed_accounts gu… | when `decoded.num_readonly_signed_accounts != 0` holds; caller receives `Err(TransactionError::MalformedMessage)` | `decoded.num_readonly_signed_accounts != 0` | `crates/plugins/solana-tx/src/position.rs:180` | input with `decoded.num_readonly_signed_accounts != 0` true | pure |
| `B191` | decoded fee_payer guard | when `decoded.fee_payer != payer` holds; caller receives `Err(TransactionError::FeePayerMismatch)` | `decoded.fee_payer != payer` | `crates/plugins/solana-tx/src/position.rs:185` | input with `decoded.fee_payer != payer` true | pure |
| `B192` | decoded required_signers guard | when `decoded.required_signers.first() != Some(&signer) \|\| signer != payer` holds; caller receives `Err(TransactionError::SignerMismatch)` | `decoded.required_signers.first() != Some(&signer) \|\| signer != payer` | `crates/plugins/solana-tx/src/position.rs:188` | input with `decoded.required_signers.first() != Some(&signer) \|\| signer…` true | impure ; partial: helper Some |
| `B193` | decoded recent_blockhash guard | when `decoded.recent_blockhash != recent_blockhash` holds; caller receives `Err(TransactionError::InvalidBlockhash)` | `decoded.recent_blockhash != recent_blockhash` | `crates/plugins/solana-tx/src/position.rs:191` | input with `decoded.recent_blockhash != recent_blockhash` true | pure |
| `B194` | decoded message_digest guard | when `decoded.message_digest != digest` holds; caller receives `Err(TransactionError::MessageDigestMismatch)` | `decoded.message_digest != digest` | `crates/plugins/solana-tx/src/position.rs:194` | input with `decoded.message_digest != digest` true | pure |
| `B195` | decoded instructions guard | when `decoded.instructions.len() != plan.instructions().len()` holds; caller receives `Err(TransactionError::MalformedMessage)` | `decoded.instructions.len() != plan.instructions().len()` | `crates/plugins/solana-tx/src/position.rs:198` | input with `decoded.instructions.len() != plan.instructions().len()` true | impure ; partial: helper instructions |
| `B196` | decoded_instruction program_id guard | when `decoded_instruction.program_id != *planned.program_id()` holds; caller receives `Err(TransactionError::ProgramIdMismatch)` | `decoded_instruction.program_id != *planned.program_id()` | `crates/plugins/solana-tx/src/position.rs:202` | input with `decoded_instruction.program_id != *planned.program_id()` true | impure ; partial: external read decoded_instruction.program_id,planned |
| `B197` | decoded_instruction data guard | when `decoded_instruction.data != planned.data()` holds; caller receives `Err(TransactionError::MalformedMessage)` | `decoded_instruction.data != planned.data()` | `crates/plugins/solana-tx/src/position.rs:205` | input with `decoded_instruction.data != planned.data()` true | impure ; partial: external read decoded_instruction.data,planned |
| `B198` | decoded_instruction accounts guard | when `decoded_instruction.accounts.len() != planned.accounts().len()` holds; caller receives `Err(TransactionError::MalformedMessage)` | `decoded_instruction.accounts.len() != planned.accounts().len()` | `crates/plugins/solana-tx/src/position.rs:208` | input with `decoded_instruction.accounts.len() != planned.accounts().le…` true | impure ; partial: external read decoded_instruction.accounts,planned |
| `B199` | decoded_account planned_account guard | when `decoded_account != planned_account.address()` holds; caller receives `Err(TransactionError::MalformedMessage)` | `decoded_account != planned_account.address()` | `crates/plugins/solana-tx/src/position.rs:214` | input with `decoded_account != planned_account.address()` true | impure ; partial: external read decoded_account,planned_account |
| `B200` | expected_key_meta plan guard | when `expected_key_meta(plan)? != decoded_key_meta(&decoded)?` holds; caller receives `Err(TransactionError::MalformedMessage)` | `expected_key_meta(plan)? != decoded_key_meta(&decoded)?` | `crates/plugins/solana-tx/src/position.rs:220` | input with `expected_key_meta(plan)? != decoded_key_meta(&decoded)?` true | impure ; partial: helper decoded_key_meta |
| `B201` | propagate error | when `expected_key_meta(plan)?` fails; the error from `expected_key_meta(plan)` is propagated | `expected_key_meta(plan)?` | `crates/plugins/solana-tx/src/position.rs:220` | dependency returns Err for `expected_key_meta(plan)?` | impure ; partial: helper expected_key_meta |
| `B202` | propagate error | when `decoded_key_meta(&decoded)?` fails; the error from `decoded_key_meta(&decoded)` is propagated | `decoded_key_meta(&decoded)?` | `crates/plugins/solana-tx/src/position.rs:220` | dependency returns Err for `decoded_key_meta(&decoded)?` | impure ; partial: helper decoded_key_meta |
| `B203` | propagate error | when `UnsignedMessage::new(bytes).map_err(\|_\| TransactionError::TransactionTooLarge)?` fails; the error from `UnsignedMessage::new(bytes).map_err(\|_\| TransactionError::T…` is propagated | `UnsignedMessage::new(bytes).map_err(\|_\| TransactionError::TransactionTooLarge)?` | `crates/plugins/solana-tx/src/position.rs:224` | dependency returns Err for `UnsignedMessage::new(bytes).map_err(\|_\| TransactionError::Transaction…` | impure ; partial: helper closure_expression |
| `B216` | message_bytes is_empty guard | when `message_bytes.is_empty()` holds; caller receives `Err(TransactionError::MalformedMessage)` | `message_bytes.is_empty()` | `crates/plugins/solana-tx/src/sign.rs:74` | input with `message_bytes.is_empty()` true | pure |
| `B217` | propagate error | when `crate::decode::decode_message_bytes(message_bytes, &[])?` fails; the error from `crate::decode::decode_message_bytes(message_bytes, &[])` is propagated | `crate::decode::decode_message_bytes(message_bytes, &[])?` | `crates/plugins/solana-tx/src/sign.rs:77` | dependency returns Err for `crate::decode::decode_message_bytes(message_bytes, &[])?` | impure ; partial: helper decode_message_bytes |
| `B218` | decoded version guard | when `decoded.version != MessageVersion::V0 \|\| !decoded.lookup_tables.is_empty() \|\| !decoded.loaded_writa…` holds; caller receives `Err(TransactionError::UnsupportedMessageVersion)` | `decoded.version != MessageVersion::V0         \|\| !decoded.lookup_tables.is_empty()         \|\| !decoded.loaded_writable.is_empty()         \|\| !decoded.loaded_readonly.is_empty()` | `crates/plugins/solana-tx/src/sign.rs:78` | input with `decoded.version != MessageVersion::V0 \|\| !decoded.lookup_ta…` true | pure |
| `B219` | 0 arm | value matches `0`; arm yields `return Err(TransactionError::MissingSigner), 1 => {}` | `0` | `crates/plugins/solana-tx/src/sign.rs:86` | a value like `0` | pure |
| `B220` | 1 arm | value matches `1`; enters this arm and continues | `1` | `crates/plugins/solana-tx/src/sign.rs:87` | a value like `1` | pure |
| `B221` | default arm | value matches `_`; arm yields `return Err(TransactionError::UnsupportedMultiSigner), } if decoded.required_signers.len() != 1 \|\| d…` | `_` | `crates/plugins/solana-tx/src/sign.rs:88` | a value like `_` | pure |
| `B222` | decoded required_signers guard | when `decoded.required_signers.len() != 1 \|\| decoded.num_readonly_signed_accounts != 0` holds; caller receives `Err(TransactionError::UnsupportedMultiSigner)` | `decoded.required_signers.len() != 1 \|\| decoded.num_readonly_signed_accounts != 0` | `crates/plugins/solana-tx/src/sign.rs:90` | input with `decoded.required_signers.len() != 1 \|\| decoded.num_readonly…` true | pure |
| `B223` | decoded fee_payer guard | when `decoded.fee_payer != decoded.required_signers[0]` holds; caller receives `Err(TransactionError::FeePayerMismatch)` | `decoded.fee_payer != decoded.required_signers[0]` | `crates/plugins/solana-tx/src/sign.rs:93` | input with `decoded.fee_payer != decoded.required_signers[0]` true | pure |
| `B224` | propagate error | when `parse_account_id(&decoded.fee_payer)?` fails; the error from `parse_account_id(&decoded.fee_payer)` is propagated | `parse_account_id(&decoded.fee_payer)?` | `crates/plugins/solana-tx/src/sign.rs:96` | dependency returns Err for `parse_account_id(&decoded.fee_payer)?` | impure ; partial: helper parse_account_id |
| `B225` | propagate error | when `VerifyingKey::from_bytes(&signer_bytes).map_err(\|_\| TransactionError::SignatureInvalid)?` fails; the error from `VerifyingKey::from_bytes(&signer_bytes).map_err(\|_\| Transac…` is propagated | `VerifyingKey::from_bytes(&signer_bytes).map_err(\|_\| TransactionError::SignatureInvalid)?` | `crates/plugins/solana-tx/src/sign.rs:98` | dependency returns Err for `VerifyingKey::from_bytes(&signer_bytes).map_err(\|_\| TransactionError:…` | impure ; partial: helper closure_expression |
| `B226` | propagate error | when `verifying_key .verify_strict(message_bytes, &dalek_signature) .map_err(\|_\| TransactionError::Signat…` fails; the error from `verifying_key .verify_strict(message_bytes, &dalek_signatur…` is propagated | `verifying_key         .verify_strict(message_bytes, &dalek_signature)         .map_err(\|_\| TransactionError::SignatureInvalid)?` | `crates/plugins/solana-tx/src/sign.rs:101` | dependency returns Err for `verifying_key .verify_strict(message_bytes, &dalek_signature) .map_er…` | impure ; partial: helper closure_expression |
| `B227` | signed_transaction_size message_bytes g… | when `signed_transaction_size(message_bytes.len(), 1) > MAX_TRANSACTION_BYTES` holds; caller receives `Err(TransactionError::TransactionTooLarge)` | `signed_transaction_size(message_bytes.len(), 1) > MAX_TRANSACTION_BYTES` | `crates/plugins/solana-tx/src/sign.rs:105` | input with `signed_transaction_size(message_bytes.len(), 1) > MAX_TRANS…` true | impure ; partial: external read MAX_TRANSACTION_BYTES |
| `B228` | propagate error | when `encode_shortvec(1)?` fails; the error from `encode_shortvec(1)` is propagated | `encode_shortvec(1)?` | `crates/plugins/solana-tx/src/sign.rs:110` | dependency returns Err for `encode_shortvec(1)?` | impure ; partial: helper encode_shortvec |
| `B255` | Compiled arm | value matches `Self::Compiled`; arm yields `compile_flow::State::Compiled` | `Self::Compiled` | `crates/plugins/solana-tx/src/task.rs:259` | a value like `Self::Compiled` | state |
| `B256` | Rejected arm | value matches `Self::Rejected`; arm yields `compile_flow::State::Rejected` | `Self::Rejected` | `crates/plugins/solana-tx/src/task.rs:260` | a value like `Self::Rejected` | state |
| `B257` | TooLarge arm | value matches `Self::TooLarge`; arm yields `compile_flow::State::TooLarge, } }` | `Self::TooLarge` | `crates/plugins/solana-tx/src/task.rs:261` | a value like `Self::TooLarge` | state |
| `B258` | Compiled arm | value matches `compile_flow::State::Compiled`; arm yields `Some(Self::Compiled)` | `compile_flow::State::Compiled` | `crates/plugins/solana-tx/src/task.rs:267` | a value like `compile_flow::State::Compiled` | pure |
| `B259` | Rejected arm | value matches `compile_flow::State::Rejected`; arm yields `Some(Self::Rejected)` | `compile_flow::State::Rejected` | `crates/plugins/solana-tx/src/task.rs:268` | a value like `compile_flow::State::Rejected` | pure |
| `B260` | TooLarge arm | value matches `compile_flow::State::TooLarge`; arm yields `Some(Self::TooLarge)` | `compile_flow::State::TooLarge` | `crates/plugins/solana-tx/src/task.rs:269` | a value like `compile_flow::State::TooLarge` | pure |
| `B261` | default arm | value matches `_`; arm yields `None, } } }` | `_` | `crates/plugins/solana-tx/src/task.rs:270` | a value like `_` | pure |
| `B262` | pattern arm | value matches `(Some(message), _)`; arm yields `Ok(message), (None, Some(error)) => Err(error), (None, None) => Err(TransactionError::MalformedMess…` | `(Some(message), _)` | `crates/plugins/solana-tx/src/task.rs:288` | a value like `(Some(message), _)` | state |
| `B263` | pattern arm | value matches `(None, Some(error))`; arm yields `Err(error), (None, None) => Err(TransactionError::MalformedMessage), } }` | `(None, Some(error))` | `crates/plugins/solana-tx/src/task.rs:289` | a value like `(None, Some(error))` | state |
| `B264` | pattern arm | value matches `(None, None)`; arm yields `Err(TransactionError::MalformedMessage), } }` | `(None, None)` | `crates/plugins/solana-tx/src/task.rs:290` | a value like `(None, None)` | state |
| `B268` | Ok arm | value matches `Ok(prepared)`; arm updates: state = step_compile(state, compile_flow::Event::ValidateOk) | `Ok(prepared)` | `crates/plugins/solana-tx/src/task.rs:322` | a value like `Ok(prepared)` | impure ; partial: helper validate_request |
| `B269` | Err arm | value matches `Err(error)`; arm yields `return compile_error(state, error), }; let raw = match compile_prepared(&prepared)` | `Err(error)` | `crates/plugins/solana-tx/src/task.rs:326` | a value like `Err(error)` | impure ; partial: helper validate_request |
| `B270` | Ok arm | value matches `Ok(raw)`; arm updates: state = step_compile(state, compile_flow::Event::CompileOk) | `Ok(raw)` | `crates/plugins/solana-tx/src/task.rs:329` | a value like `Ok(raw)` | impure ; partial: helper compile_prepared |
| `B271` | Err arm | value matches `Err(error)`; arm yields `return compile_error(state, error), }; let bytes = match encode_message(&raw)` | `Err(error)` | `crates/plugins/solana-tx/src/task.rs:333` | a value like `Err(error)` | impure ; partial: helper compile_prepared |
| `B272` | Ok arm | value matches `Ok(bytes)`; arm yields `bytes` | `Ok(bytes)` | `crates/plugins/solana-tx/src/task.rs:336` | a value like `Ok(bytes)` | impure ; partial: helper encode_message |
| `B273` | Err arm | value matches `Err(error)`; arm yields `return compile_error(state, error), }; if let Err(error) = check_signed_size(bytes.len(), prepared.…` | `Err(error)` | `crates/plugins/solana-tx/src/task.rs:337` | a value like `Err(error)` | impure ; partial: helper encode_message |
| `B274` | error check_signed_size guard | when `let Err(error) = check_signed_size(bytes.len(), prepared.num_signers())` holds; caller receives `compile_error(state, error)` | `let Err(error) = check_signed_size(bytes.len(), prepared.num_signers())` | `crates/plugins/solana-tx/src/task.rs:339` | input with `let Err(error) = check_signed_size(bytes.len(), prepared.nu…` true | impure ; partial: helper check_signed_size |
| `B275` | Ok arm | value matches `Ok(message)`; arm yields `message` | `Ok(message)` | `crates/plugins/solana-tx/src/task.rs:343` | a value like `Ok(message)` | impure ; partial: helper new |
| `B276` | Err arm | value matches `Err(_)`; arm yields `return compile_error(state, TransactionError::TransactionTooLarge), }; let digest = message_digest(…` | `Err(_)` | `crates/plugins/solana-tx/src/task.rs:344` | a value like `Err(_)` | impure ; partial: helper new |
| `B277` | pattern arm | value matches `(Some(execution), _)`; arm yields `Ok(execution), (None, Some(error)) => Err(error), (None, None) => Err(TransactionError::MalformedMe…` | `(Some(execution), _)` | `crates/plugins/solana-tx/src/task.rs:372` | a value like `(Some(execution), _)` | state |
| `B278` | pattern arm | value matches `(None, Some(error))`; arm yields `Err(error), (None, None) => Err(TransactionError::MalformedMessage), } }` | `(None, Some(error))` | `crates/plugins/solana-tx/src/task.rs:373` | a value like `(None, Some(error))` | state |
| `B279` | pattern arm | value matches `(None, None)`; arm yields `Err(TransactionError::MalformedMessage), } }` | `(None, None)` | `crates/plugins/solana-tx/src/task.rs:374` | a value like `(None, None)` | state |
| `B283` | Ok arm | value matches `Ok(execution)`; arm yields `execution` | `Ok(execution)` | `crates/plugins/solana-tx/src/task.rs:412` | a value like `Ok(execution)` | impure ; partial: helper and_then |
| `B284` | Err arm | value matches `Err(error)`; arm yields `return position_compile_error(state, error), }; state = step_compile(state, compile_flow::Event::Va…` | `Err(error)` | `crates/plugins/solana-tx/src/task.rs:413` | a value like `Err(error)` | impure ; partial: helper and_then |
| `B285` | too_large guard | when `too_large` holds; takes this branch and continues with the branch result | `too_large` | `crates/plugins/solana-tx/src/task.rs:457` | input with `too_large` true | pure |
| `B286` | fallback branch | when no earlier guard holds; takes this branch and continues with the branch result | `!(too_large)` | `crates/plugins/solana-tx/src/task.rs:459` | input that matches none of the earlier predicates | pure |
| `B287` | too_large guard | when `too_large` holds; takes this branch and continues with the branch result | `too_large` | `crates/plugins/solana-tx/src/task.rs:463` | input with `too_large` true | pure |
| `B288` | fallback branch | when no earlier guard holds; takes this branch and continues with the branch result | `!(too_large)` | `crates/plugins/solana-tx/src/task.rs:465` | input that matches none of the earlier predicates | pure |
| `B289` | too_large guard | when `too_large` holds; takes this branch and continues with the branch result | `too_large` | `crates/plugins/solana-tx/src/task.rs:469` | input with `too_large` true | pure |
| `B290` | fallback branch | when no earlier guard holds; takes this branch and continues with the branch result | `!(too_large)` | `crates/plugins/solana-tx/src/task.rs:471` | input that matches none of the earlier predicates | pure |
| `B291` | Signed arm | value matches `Self::Signed`; arm yields `assemble_flow::State::Signed` | `Self::Signed` | `crates/plugins/solana-tx/src/task.rs:511` | a value like `Self::Signed` | state |
| `B292` | Rejected arm | value matches `Self::Rejected`; arm yields `assemble_flow::State::Rejected` | `Self::Rejected` | `crates/plugins/solana-tx/src/task.rs:512` | a value like `Self::Rejected` | state |
| `B293` | TooLarge arm | value matches `Self::TooLarge`; arm yields `assemble_flow::State::TooLarge, } }` | `Self::TooLarge` | `crates/plugins/solana-tx/src/task.rs:513` | a value like `Self::TooLarge` | state |
| `B294` | Signed arm | value matches `assemble_flow::State::Signed`; arm yields `Some(Self::Signed)` | `assemble_flow::State::Signed` | `crates/plugins/solana-tx/src/task.rs:519` | a value like `assemble_flow::State::Signed` | pure |
| `B295` | Rejected arm | value matches `assemble_flow::State::Rejected`; arm yields `Some(Self::Rejected)` | `assemble_flow::State::Rejected` | `crates/plugins/solana-tx/src/task.rs:520` | a value like `assemble_flow::State::Rejected` | pure |
| `B296` | TooLarge arm | value matches `assemble_flow::State::TooLarge`; arm yields `Some(Self::TooLarge)` | `assemble_flow::State::TooLarge` | `crates/plugins/solana-tx/src/task.rs:521` | a value like `assemble_flow::State::TooLarge` | pure |
| `B297` | default arm | value matches `_`; arm yields `None, } } }` | `_` | `crates/plugins/solana-tx/src/task.rs:522` | a value like `_` | pure |
| `B298` | pattern arm | value matches `(Some(transaction), _)`; arm yields `Ok(transaction), (None, Some(error)) => Err(error), (None, None) => Err(TransactionError::Malformed…` | `(Some(transaction), _)` | `crates/plugins/solana-tx/src/task.rs:539` | a value like `(Some(transaction), _)` | state |
| `B299` | pattern arm | value matches `(None, Some(error))`; arm yields `Err(error), (None, None) => Err(TransactionError::MalformedTransaction), } }` | `(None, Some(error))` | `crates/plugins/solana-tx/src/task.rs:540` | a value like `(None, Some(error))` | state |
| `B300` | pattern arm | value matches `(None, None)`; arm yields `Err(TransactionError::MalformedTransaction), } } }` | `(None, None)` | `crates/plugins/solana-tx/src/task.rs:541` | a value like `(None, None)` | state |
| `B301` | Ok arm | value matches `Ok(transaction)`; arm updates: state = step_assemble(state, assemble_flow::Event::Assembled) | `Ok(transaction)` | `crates/plugins/solana-tx/src/task.rs:579` | a value like `Ok(transaction)` | pure |
| `B302` | Err arm | value matches `Err(error)`; arm updates: state = step_assemble( state, if too_large { assemble_flow::Event::TooLarge } else { asse… | `Err(error)` | `crates/plugins/solana-tx/src/task.rs:590` | a value like `Err(error)` | pure |
| `B303` | too_large guard | when `too_large` holds; takes this branch and continues with the branch result | `too_large` | `crates/plugins/solana-tx/src/task.rs:594` | input with `too_large` true | pure |
| `B304` | fallback branch | when no earlier guard holds; takes this branch and continues with the branch result | `!(too_large)` | `crates/plugins/solana-tx/src/task.rs:596` | input that matches none of the earlier predicates | pure |
| `B305` | too_large guard | when `too_large` holds; takes this branch and continues with the branch result | `too_large` | `crates/plugins/solana-tx/src/task.rs:602` | input with `too_large` true | pure |
| `B306` | fallback branch | when no earlier guard holds; takes this branch and continues with the branch result | `!(too_large)` | `crates/plugins/solana-tx/src/task.rs:604` | input that matches none of the earlier predicates | pure |
| `B307` | too_large guard | when `too_large` holds; takes this branch and continues with the branch result | `too_large` | `crates/plugins/solana-tx/src/task.rs:608` | input with `too_large` true | pure |
| `B308` | fallback branch | when no earlier guard holds; takes this branch and continues with the branch result | `!(too_large)` | `crates/plugins/solana-tx/src/task.rs:610` | input that matches none of the earlier predicates | pure |
| `B309` | Decoded arm | value matches `Self::Decoded`; arm yields `decode_flow::State::Decoded` | `Self::Decoded` | `crates/plugins/solana-tx/src/task.rs:689` | a value like `Self::Decoded` | state |
| `B310` | Rejected arm | value matches `Self::Rejected`; arm yields `decode_flow::State::Rejected` | `Self::Rejected` | `crates/plugins/solana-tx/src/task.rs:690` | a value like `Self::Rejected` | state |
| `B311` | TooLarge arm | value matches `Self::TooLarge`; arm yields `decode_flow::State::TooLarge, } }` | `Self::TooLarge` | `crates/plugins/solana-tx/src/task.rs:691` | a value like `Self::TooLarge` | state |
| `B312` | Decoded arm | value matches `decode_flow::State::Decoded`; arm yields `Some(Self::Decoded)` | `decode_flow::State::Decoded` | `crates/plugins/solana-tx/src/task.rs:697` | a value like `decode_flow::State::Decoded` | pure |
| `B313` | Rejected arm | value matches `decode_flow::State::Rejected`; arm yields `Some(Self::Rejected)` | `decode_flow::State::Rejected` | `crates/plugins/solana-tx/src/task.rs:698` | a value like `decode_flow::State::Rejected` | pure |
| `B314` | TooLarge arm | value matches `decode_flow::State::TooLarge`; arm yields `Some(Self::TooLarge)` | `decode_flow::State::TooLarge` | `crates/plugins/solana-tx/src/task.rs:699` | a value like `decode_flow::State::TooLarge` | pure |
| `B315` | default arm | value matches `_`; arm yields `None, } } }` | `_` | `crates/plugins/solana-tx/src/task.rs:700` | a value like `_` | pure |
| `B316` | pattern arm | value matches `(Some(decoded), _)`; arm yields `Ok(decoded), (None, Some(error)) => Err(error), (None, None) => Err(TransactionError::MalformedMess…` | `(Some(decoded), _)` | `crates/plugins/solana-tx/src/task.rs:717` | a value like `(Some(decoded), _)` | state |
| `B317` | pattern arm | value matches `(None, Some(error))`; arm yields `Err(error), (None, None) => Err(TransactionError::MalformedMessage), } }` | `(None, Some(error))` | `crates/plugins/solana-tx/src/task.rs:718` | a value like `(None, Some(error))` | state |
| `B318` | pattern arm | value matches `(None, None)`; arm yields `Err(TransactionError::MalformedMessage), } } }` | `(None, None)` | `crates/plugins/solana-tx/src/task.rs:719` | a value like `(None, None)` | state |
| `B320` | Ok arm | value matches `Ok(decoded)`; arm updates: state = step_decode(state, decode_flow::Event::DecodeOk) | `Ok(decoded)` | `crates/plugins/solana-tx/src/task.rs:770` | a value like `Ok(decoded)` | impure ; partial: helper decode |
| `B321` | Err arm | value matches `Err(error)`; arm updates: state = step_decode( state, if too_large { decode_flow::Event::TooLarge } else { decode_f… | `Err(error)` | `crates/plugins/solana-tx/src/task.rs:781` | a value like `Err(error)` | impure ; partial: helper decode |
| `B322` | too_large guard | when `too_large` holds; takes this branch and continues with the branch result | `too_large` | `crates/plugins/solana-tx/src/task.rs:785` | input with `too_large` true | pure |
| `B323` | fallback branch | when no earlier guard holds; takes this branch and continues with the branch result | `!(too_large)` | `crates/plugins/solana-tx/src/task.rs:787` | input that matches none of the earlier predicates | pure |
| `B324` | too_large guard | when `too_large` holds; takes this branch and continues with the branch result | `too_large` | `crates/plugins/solana-tx/src/task.rs:793` | input with `too_large` true | pure |
| `B325` | fallback branch | when no earlier guard holds; takes this branch and continues with the branch result | `!(too_large)` | `crates/plugins/solana-tx/src/task.rs:795` | input that matches none of the earlier predicates | pure |
| `B326` | too_large guard | when `too_large` holds; takes this branch and continues with the branch result | `too_large` | `crates/plugins/solana-tx/src/task.rs:799` | input with `too_large` true | pure |
| `B327` | fallback branch | when no earlier guard holds; takes this branch and continues with the branch result | `!(too_large)` | `crates/plugins/solana-tx/src/task.rs:801` | input that matches none of the earlier predicates | pure |

## Selection paths

```mermaid
flowchart TD
  E0(["solana-tx::compile_position_plan"])
  P1{"validate_position_rules(plan)?<br/>crates/plugins/solana-tx/src/position.rs:149"}
  B180["B180 propagate error"]
  E0 --> P1
  P1 -- "yes" --> B180
  P2{"validate_position_plan(plan, recent_blockhash)?<br/>crates/plugins/solana-tx/src/position.rs:153"}
  B181["B181 propagate error"]
  E0 --> P2
  P2 -- "yes" --> B181
  P3{"prepared.num_signers() != 1<br/>crates/plugins/solana-tx/src/position.rs:154"}
  B182["B182 prepared num_signers guard"]
  E0 --> P3
  P3 -- "yes" --> B182
  P4{"compile_prepared(&amp;prepared)?<br/>crates/plugins/solana-tx/src/position.rs:158"}
  B183["B183 propagate error"]
  E0 --> P4
  P4 -- "yes" --> B183
  P5{"encode_message(&amp;raw)?<br/>crates/plugins/solana-tx/src/position.rs:162"}
  B184["B184 propagate error"]
  E0 --> P5
  P5 -- "yes" --> B184
  P6{"check_signed_size(bytes.len(), 1)?<br/>crates/plugins/solana-tx/src/position.rs:163"}
  B185["B185 propagate error"]
  E0 --> P6
  P6 -- "yes" --> B185
  P7{"decode_message_bytes(&amp;bytes, &amp;&#91;&#93;)?<br/>crates/plugins/solana-tx/src/position.rs:166"}
  B186["B186 propagate error"]
  E0 --> P7
  P7 -- "yes" --> B186
  P8{"decoded.version != MessageVersion::V0 &#124;&#124; !decoded.lookup_tables.is_empty() &#124;&#124; !decoded.loaded_writable.is_empty() &#124;&#124; !decoded.loaded_readonly.is_empty()<br/>crates/plugins/solana-tx/src/position.rs:167"}
  B187["B187 decoded version guard"]
  E0 --> P8
  P8 -- "yes" --> B187
  P9{"decoded.num_required_signatures == 0<br/>crates/plugins/solana-tx/src/position.rs:174"}
  B188["B188 decoded num_required_signatures guard"]
  E0 --> P9
  P9 -- "yes" --> B188
  P10{"decoded.num_required_signatures != 1 &#124;&#124; decoded.required_signers.len() != 1<br/>crates/plugins/solana-tx/src/position.rs:177"}
  B189["B189 decoded num_required_signatures guard"]
  E0 --> P10
  P10 -- "yes" --> B189
  P11{"decoded.num_readonly_signed_accounts != 0<br/>crates/plugins/solana-tx/src/position.rs:180"}
  B190["B190 decoded num_readonly_signed_accounts gu…"]
  E0 --> P11
  P11 -- "yes" --> B190
  P12{"decoded.fee_payer != payer<br/>crates/plugins/solana-tx/src/position.rs:185"}
  B191["B191 decoded fee_payer guard"]
  E0 --> P12
  P12 -- "yes" --> B191
  P13{"decoded.required_signers.first() != Some(&amp;signer) &#124;&#124; signer != payer<br/>crates/plugins/solana-tx/src/position.rs:188"}
  B192["B192 decoded required_signers guard"]
  E0 --> P13
  P13 -- "yes" --> B192
  P14{"decoded.recent_blockhash != recent_blockhash<br/>crates/plugins/solana-tx/src/position.rs:191"}
  B193["B193 decoded recent_blockhash guard"]
  E0 --> P14
  P14 -- "yes" --> B193
  P15{"decoded.message_digest != digest<br/>crates/plugins/solana-tx/src/position.rs:194"}
  B194["B194 decoded message_digest guard"]
  E0 --> P15
  P15 -- "yes" --> B194
  P16{"decoded.instructions.len() != plan.instructions().len()<br/>crates/plugins/solana-tx/src/position.rs:198"}
  B195["B195 decoded instructions guard"]
  E0 --> P16
  P16 -- "yes" --> B195
  P17{"decoded_instruction.program_id != *planned.program_id()<br/>crates/plugins/solana-tx/src/position.rs:202"}
  B196["B196 decoded_instruction program_id guard"]
  E0 --> P17
  P17 -- "yes" --> B196
  P18{"decoded_instruction.data != planned.data()<br/>crates/plugins/solana-tx/src/position.rs:205"}
  B197["B197 decoded_instruction data guard"]
  E0 --> P18
  P18 -- "yes" --> B197
  P19{"decoded_instruction.accounts.len() != planned.accounts().len()<br/>crates/plugins/solana-tx/src/position.rs:208"}
  B198["B198 decoded_instruction accounts guard"]
  E0 --> P19
  P19 -- "yes" --> B198
  P20{"decoded_account != planned_account.address()<br/>crates/plugins/solana-tx/src/position.rs:214"}
  B199["B199 decoded_account planned_account guard"]
  E0 --> P20
  P20 -- "yes" --> B199
  P21{"expected_key_meta(plan)? != decoded_key_meta(&amp;decoded)?<br/>crates/plugins/solana-tx/src/position.rs:220"}
  B200["B200 expected_key_meta plan guard"]
  E0 --> P21
  P21 -- "yes" --> B200
  P22{"expected_key_meta(plan)?<br/>crates/plugins/solana-tx/src/position.rs:220"}
  B201["B201 propagate error"]
  E0 --> P22
  P22 -- "yes" --> B201
  P23{"decoded_key_meta(&amp;decoded)?<br/>crates/plugins/solana-tx/src/position.rs:220"}
  B202["B202 propagate error"]
  E0 --> P23
  P23 -- "yes" --> B202
  P24{"UnsignedMessage::new(bytes).map_err(&#124;_&#124; TransactionError::TransactionTooLarge)?<br/>crates/plugins/solana-tx/src/position.rs:224"}
  B203["B203 propagate error"]
  E0 --> P24
  P24 -- "yes" --> B203
```

```mermaid
flowchart TD
  E0(["solana-tx::assemble_position_signed"])
  P1{"message_bytes.is_empty()<br/>crates/plugins/solana-tx/src/sign.rs:74"}
  B216["B216 message_bytes is_empty guard"]
  E0 --> P1
  P1 -- "yes" --> B216
  P2{"crate::decode::decode_message_bytes(message_bytes, &amp;&#91;&#93;)?<br/>crates/plugins/solana-tx/src/sign.rs:77"}
  B217["B217 propagate error"]
  E0 --> P2
  P2 -- "yes" --> B217
  P3{"decoded.version != MessageVersion::V0 &#124;&#124; !decoded.lookup_tables.is_empty() &#124;&#124; !decoded.loaded_writable.is_empty() &#124;&#124; !decoded.loaded_readonly.is_empty()<br/>crates/plugins/solana-tx/src/sign.rs:78"}
  B218["B218 decoded version guard"]
  E0 --> P3
  P3 -- "yes" --> B218
  P4{"0<br/>crates/plugins/solana-tx/src/sign.rs:86"}
  B219["B219 0 arm"]
  E0 --> P4
  P4 -- "yes" --> B219
  P5{"1<br/>crates/plugins/solana-tx/src/sign.rs:87"}
  B220["B220 1 arm"]
  E0 --> P5
  P5 -- "yes" --> B220
  P6{"_<br/>crates/plugins/solana-tx/src/sign.rs:88"}
  B221["B221 default arm"]
  E0 --> P6
  P6 -- "yes" --> B221
  P7{"decoded.required_signers.len() != 1 &#124;&#124; decoded.num_readonly_signed_accounts != 0<br/>crates/plugins/solana-tx/src/sign.rs:90"}
  B222["B222 decoded required_signers guard"]
  E0 --> P7
  P7 -- "yes" --> B222
  P8{"decoded.fee_payer != decoded.required_signers&#91;0&#93;<br/>crates/plugins/solana-tx/src/sign.rs:93"}
  B223["B223 decoded fee_payer guard"]
  E0 --> P8
  P8 -- "yes" --> B223
  P9{"parse_account_id(&amp;decoded.fee_payer)?<br/>crates/plugins/solana-tx/src/sign.rs:96"}
  B224["B224 propagate error"]
  E0 --> P9
  P9 -- "yes" --> B224
  P10{"VerifyingKey::from_bytes(&amp;signer_bytes).map_err(&#124;_&#124; TransactionError::SignatureInvalid)?<br/>crates/plugins/solana-tx/src/sign.rs:98"}
  B225["B225 propagate error"]
  E0 --> P10
  P10 -- "yes" --> B225
  P11{"verifying_key .verify_strict(message_bytes, &amp;dalek_signature) .map_err(&#124;_&#124; TransactionError::SignatureInvalid)?<br/>crates/plugins/solana-tx/src/sign.rs:101"}
  B226["B226 propagate error"]
  E0 --> P11
  P11 -- "yes" --> B226
  P12{"signed_transaction_size(message_bytes.len(), 1) &gt; MAX_TRANSACTION_BYTES<br/>crates/plugins/solana-tx/src/sign.rs:105"}
  B227["B227 signed_transaction_size message_bytes g…"]
  E0 --> P12
  P12 -- "yes" --> B227
  P13{"encode_shortvec(1)?<br/>crates/plugins/solana-tx/src/sign.rs:110"}
  B228["B228 propagate error"]
  E0 --> P13
  P13 -- "yes" --> B228
```

```mermaid
flowchart TD
  E0(["solana-tx::terminal_state"])
  P1{"Self::Compiled<br/>crates/plugins/solana-tx/src/task.rs:259"}
  B255["B255 Compiled arm"]
  E0 --> P1
  P1 -- "yes" --> B255
  P2{"Self::Rejected<br/>crates/plugins/solana-tx/src/task.rs:260"}
  B256["B256 Rejected arm"]
  E0 --> P2
  P2 -- "yes" --> B256
  P3{"Self::TooLarge<br/>crates/plugins/solana-tx/src/task.rs:261"}
  B257["B257 TooLarge arm"]
  E0 --> P3
  P3 -- "yes" --> B257
  P4{"Self::Signed<br/>crates/plugins/solana-tx/src/task.rs:511"}
  B291["B291 Signed arm"]
  E0 --> P4
  P4 -- "yes" --> B291
  P5{"Self::Rejected<br/>crates/plugins/solana-tx/src/task.rs:512"}
  B292["B292 Rejected arm"]
  E0 --> P5
  P5 -- "yes" --> B292
  P6{"Self::TooLarge<br/>crates/plugins/solana-tx/src/task.rs:513"}
  B293["B293 TooLarge arm"]
  E0 --> P6
  P6 -- "yes" --> B293
  P7{"Self::Decoded<br/>crates/plugins/solana-tx/src/task.rs:689"}
  B309["B309 Decoded arm"]
  E0 --> P7
  P7 -- "yes" --> B309
  P8{"Self::Rejected<br/>crates/plugins/solana-tx/src/task.rs:690"}
  B310["B310 Rejected arm"]
  E0 --> P8
  P8 -- "yes" --> B310
  P9{"Self::TooLarge<br/>crates/plugins/solana-tx/src/task.rs:691"}
  B311["B311 TooLarge arm"]
  E0 --> P9
  P9 -- "yes" --> B311
```

```mermaid
flowchart TD
  E0(["solana-tx::from_terminal"])
  P1{"compile_flow::State::Compiled<br/>crates/plugins/solana-tx/src/task.rs:267"}
  B258["B258 Compiled arm"]
  E0 --> P1
  P1 -- "yes" --> B258
  P2{"compile_flow::State::Rejected<br/>crates/plugins/solana-tx/src/task.rs:268"}
  B259["B259 Rejected arm"]
  E0 --> P2
  P2 -- "yes" --> B259
  P3{"compile_flow::State::TooLarge<br/>crates/plugins/solana-tx/src/task.rs:269"}
  B260["B260 TooLarge arm"]
  E0 --> P3
  P3 -- "yes" --> B260
  P4{"_<br/>crates/plugins/solana-tx/src/task.rs:270"}
  B261["B261 default arm"]
  E0 --> P4
  P4 -- "yes" --> B261
  P5{"assemble_flow::State::Signed<br/>crates/plugins/solana-tx/src/task.rs:519"}
  B294["B294 Signed arm"]
  E0 --> P5
  P5 -- "yes" --> B294
  P6{"assemble_flow::State::Rejected<br/>crates/plugins/solana-tx/src/task.rs:520"}
  B295["B295 Rejected arm"]
  E0 --> P6
  P6 -- "yes" --> B295
  P7{"assemble_flow::State::TooLarge<br/>crates/plugins/solana-tx/src/task.rs:521"}
  B296["B296 TooLarge arm"]
  E0 --> P7
  P7 -- "yes" --> B296
  P8{"_<br/>crates/plugins/solana-tx/src/task.rs:522"}
  B297["B297 default arm"]
  E0 --> P8
  P8 -- "yes" --> B297
  P9{"decode_flow::State::Decoded<br/>crates/plugins/solana-tx/src/task.rs:697"}
  B312["B312 Decoded arm"]
  E0 --> P9
  P9 -- "yes" --> B312
  P10{"decode_flow::State::Rejected<br/>crates/plugins/solana-tx/src/task.rs:698"}
  B313["B313 Rejected arm"]
  E0 --> P10
  P10 -- "yes" --> B313
  P11{"decode_flow::State::TooLarge<br/>crates/plugins/solana-tx/src/task.rs:699"}
  B314["B314 TooLarge arm"]
  E0 --> P11
  P11 -- "yes" --> B314
  P12{"_<br/>crates/plugins/solana-tx/src/task.rs:700"}
  B315["B315 default arm"]
  E0 --> P12
  P12 -- "yes" --> B315
```

```mermaid
flowchart TD
  E0(["solana-tx::into_result"])
  P1{"(Some(message), _)<br/>crates/plugins/solana-tx/src/task.rs:288"}
  B262["B262 pattern arm"]
  E0 --> P1
  P1 -- "yes" --> B262
  P2{"(None, Some(error))<br/>crates/plugins/solana-tx/src/task.rs:289"}
  B263["B263 pattern arm"]
  E0 --> P2
  P2 -- "yes" --> B263
  P3{"(None, None)<br/>crates/plugins/solana-tx/src/task.rs:290"}
  B264["B264 pattern arm"]
  E0 --> P3
  P3 -- "yes" --> B264
  P4{"(Some(execution), _)<br/>crates/plugins/solana-tx/src/task.rs:372"}
  B277["B277 pattern arm"]
  E0 --> P4
  P4 -- "yes" --> B277
  P5{"(None, Some(error))<br/>crates/plugins/solana-tx/src/task.rs:373"}
  B278["B278 pattern arm"]
  E0 --> P5
  P5 -- "yes" --> B278
  P6{"(None, None)<br/>crates/plugins/solana-tx/src/task.rs:374"}
  B279["B279 pattern arm"]
  E0 --> P6
  P6 -- "yes" --> B279
  P7{"(Some(transaction), _)<br/>crates/plugins/solana-tx/src/task.rs:539"}
  B298["B298 pattern arm"]
  E0 --> P7
  P7 -- "yes" --> B298
  P8{"(None, Some(error))<br/>crates/plugins/solana-tx/src/task.rs:540"}
  B299["B299 pattern arm"]
  E0 --> P8
  P8 -- "yes" --> B299
  P9{"(None, None)<br/>crates/plugins/solana-tx/src/task.rs:541"}
  B300["B300 pattern arm"]
  E0 --> P9
  P9 -- "yes" --> B300
  P10{"(Some(decoded), _)<br/>crates/plugins/solana-tx/src/task.rs:717"}
  B316["B316 pattern arm"]
  E0 --> P10
  P10 -- "yes" --> B316
  P11{"(None, Some(error))<br/>crates/plugins/solana-tx/src/task.rs:718"}
  B317["B317 pattern arm"]
  E0 --> P11
  P11 -- "yes" --> B317
  P12{"(None, None)<br/>crates/plugins/solana-tx/src/task.rs:719"}
  B318["B318 pattern arm"]
  E0 --> P12
  P12 -- "yes" --> B318
```

```mermaid
flowchart TD
  E0(["solana-tx::compile"])
  P1{"Ok(prepared)<br/>crates/plugins/solana-tx/src/task.rs:322"}
  B268["B268 Ok arm"]
  E0 --> P1
  P1 -- "yes" --> B268
  P2{"Err(error)<br/>crates/plugins/solana-tx/src/task.rs:326"}
  B269["B269 Err arm"]
  E0 --> P2
  P2 -- "yes" --> B269
  P3{"Ok(raw)<br/>crates/plugins/solana-tx/src/task.rs:329"}
  B270["B270 Ok arm"]
  E0 --> P3
  P3 -- "yes" --> B270
  P4{"Err(error)<br/>crates/plugins/solana-tx/src/task.rs:333"}
  B271["B271 Err arm"]
  E0 --> P4
  P4 -- "yes" --> B271
  P5{"Ok(bytes)<br/>crates/plugins/solana-tx/src/task.rs:336"}
  B272["B272 Ok arm"]
  E0 --> P5
  P5 -- "yes" --> B272
  P6{"Err(error)<br/>crates/plugins/solana-tx/src/task.rs:337"}
  B273["B273 Err arm"]
  E0 --> P6
  P6 -- "yes" --> B273
  P7{"let Err(error) = check_signed_size(bytes.len(), prepared.num_signers())<br/>crates/plugins/solana-tx/src/task.rs:339"}
  B274["B274 error check_signed_size guard"]
  E0 --> P7
  P7 -- "yes" --> B274
  P8{"Ok(message)<br/>crates/plugins/solana-tx/src/task.rs:343"}
  B275["B275 Ok arm"]
  E0 --> P8
  P8 -- "yes" --> B275
  P9{"Err(_)<br/>crates/plugins/solana-tx/src/task.rs:344"}
  B276["B276 Err arm"]
  E0 --> P9
  P9 -- "yes" --> B276
  P10{"Ok(execution)<br/>crates/plugins/solana-tx/src/task.rs:412"}
  B283["B283 Ok arm"]
  E0 --> P10
  P10 -- "yes" --> B283
  P11{"Err(error)<br/>crates/plugins/solana-tx/src/task.rs:413"}
  B284["B284 Err arm"]
  E0 --> P11
  P11 -- "yes" --> B284
```

```mermaid
flowchart TD
  E0(["solana-tx::compile_error"])
  P1{"too_large<br/>crates/plugins/solana-tx/src/task.rs:457"}
  B285["B285 too_large guard"]
  E0 --> P1
  P1 -- "yes" --> B285
  P2{"!(too_large)<br/>crates/plugins/solana-tx/src/task.rs:459"}
  B286["B286 fallback branch"]
  E0 --> P2
  P2 -- "yes" --> B286
  P3{"too_large<br/>crates/plugins/solana-tx/src/task.rs:463"}
  B287["B287 too_large guard"]
  E0 --> P3
  P3 -- "yes" --> B287
  P4{"!(too_large)<br/>crates/plugins/solana-tx/src/task.rs:465"}
  B288["B288 fallback branch"]
  E0 --> P4
  P4 -- "yes" --> B288
  P5{"too_large<br/>crates/plugins/solana-tx/src/task.rs:469"}
  B289["B289 too_large guard"]
  E0 --> P5
  P5 -- "yes" --> B289
  P6{"!(too_large)<br/>crates/plugins/solana-tx/src/task.rs:471"}
  B290["B290 fallback branch"]
  E0 --> P6
  P6 -- "yes" --> B290
```

```mermaid
flowchart TD
  E0(["solana-tx::finish_assemble"])
  P1{"Ok(transaction)<br/>crates/plugins/solana-tx/src/task.rs:579"}
  B301["B301 Ok arm"]
  E0 --> P1
  P1 -- "yes" --> B301
  P2{"Err(error)<br/>crates/plugins/solana-tx/src/task.rs:590"}
  B302["B302 Err arm"]
  E0 --> P2
  P2 -- "yes" --> B302
  P3{"too_large<br/>crates/plugins/solana-tx/src/task.rs:594"}
  B303["B303 too_large guard"]
  E0 --> P3
  P3 -- "yes" --> B303
  P4{"!(too_large)<br/>crates/plugins/solana-tx/src/task.rs:596"}
  B304["B304 fallback branch"]
  E0 --> P4
  P4 -- "yes" --> B304
  P5{"too_large<br/>crates/plugins/solana-tx/src/task.rs:602"}
  B305["B305 too_large guard"]
  E0 --> P5
  P5 -- "yes" --> B305
  P6{"!(too_large)<br/>crates/plugins/solana-tx/src/task.rs:604"}
  B306["B306 fallback branch"]
  E0 --> P6
  P6 -- "yes" --> B306
  P7{"too_large<br/>crates/plugins/solana-tx/src/task.rs:608"}
  B307["B307 too_large guard"]
  E0 --> P7
  P7 -- "yes" --> B307
  P8{"!(too_large)<br/>crates/plugins/solana-tx/src/task.rs:610"}
  B308["B308 fallback branch"]
  E0 --> P8
  P8 -- "yes" --> B308
```

```mermaid
flowchart TD
  E0(["solana-tx::run_decode"])
  P1{"Ok(decoded)<br/>crates/plugins/solana-tx/src/task.rs:770"}
  B320["B320 Ok arm"]
  E0 --> P1
  P1 -- "yes" --> B320
  P2{"Err(error)<br/>crates/plugins/solana-tx/src/task.rs:781"}
  B321["B321 Err arm"]
  E0 --> P2
  P2 -- "yes" --> B321
  P3{"too_large<br/>crates/plugins/solana-tx/src/task.rs:785"}
  B322["B322 too_large guard"]
  E0 --> P3
  P3 -- "yes" --> B322
  P4{"!(too_large)<br/>crates/plugins/solana-tx/src/task.rs:787"}
  B323["B323 fallback branch"]
  E0 --> P4
  P4 -- "yes" --> B323
  P5{"too_large<br/>crates/plugins/solana-tx/src/task.rs:793"}
  B324["B324 too_large guard"]
  E0 --> P5
  P5 -- "yes" --> B324
  P6{"!(too_large)<br/>crates/plugins/solana-tx/src/task.rs:795"}
  B325["B325 fallback branch"]
  E0 --> P6
  P6 -- "yes" --> B325
  P7{"too_large<br/>crates/plugins/solana-tx/src/task.rs:799"}
  B326["B326 too_large guard"]
  E0 --> P7
  P7 -- "yes" --> B326
  P8{"!(too_large)<br/>crates/plugins/solana-tx/src/task.rs:801"}
  B327["B327 fallback branch"]
  E0 --> P8
  P8 -- "yes" --> B327
```

<!-- retired: B01, B02, B03, B04, B05, B06, B07, B08, B09, B10, B11, B12, B13, B14, B15, B16, B17, B18, B19, B20, B21, B22, B23, B24, B25, B26, B27, B28, B29, B30, B31, B32, B33, B34, B35, B36, B37, B38, B39, B40, B41, B42, B43, B44, B45, B46, B47, B48, B49, B50, B51, B52, B53, B54, B55, B56, B57, B58, B59, B60, B61, B62, B63, B64, B65, B66, B67, B68, B69, B70, B71, B72, B73, B74, B75, B76, B77, B78, B79, B80, B81, B82, B83, B84, B85, B86, B87, B88, B89, B90, B91, B92, B93, B94, B95, B96, B97, B98, B99, B100, B101, B102, B103, B104, B105, B106, B107, B108, B109, B110, B111, B112, B113, B114, B115, B116, B117, B118, B119, B120, B121, B122, B123, B124, B125, B126, B127, B128, B129, B130, B131, B132, B133, B134, B135, B136, B137, B138, B139, B140, B141, B142, B143, B144, B145, B146, B147, B148, B149, B150, B151, B152, B153, B154, B155, B156, B157, B158, B159, B160, B161, B162, B163, B164, B165, B166, B167, B168, B169, B170, B171, B172, B173, B174, B175, B176, B177, B178, B179, B204, B205, B206, B207, B208, B209, B210, B211, B212, B213, B214, B215, B229, B230, B231, B232, B233, B234, B235, B236, B237, B238, B239, B240, B241, B242, B243, B244, B245, B246, B247, B248, B249, B250, B251, B252, B253, B254, B265, B266, B267, B280, B281, B282, B319 -->

<!-- branch-map: {"version":1,"mode":"1cde804c7525689a17d51799","ignored":["0174987036ce41b82da7ef0a","02ae6670528e7507600c8044","02e193939841d220c0882193","06292c7e833feaa013b22ac5","063baf508560f028904ff944","07622d1a0a1b9527f48cca5e","07fedd0878f981889fa5fce7","083667739401892c0b79cd60","088bb332cd1d090047889fff","09e69dd5bc60993a9a528afd","0a4dafd9b48b4baff321607f","0a7b26d65dc89041f524a713","0b332e8a14b2b51277e612bd","0b4b7a8abb3ce4b93e421ca6","0bc6ebd943c43f104c3b7b6d","0ec67f00d7d6c5feb1174f96","1013f2610049cee057dc7467","12e2111b579fbd9bfc4b60ab","1454b953684acf6342ca068a","1519c41a6965ace45e26e16d","181402a48c1606d4db2f8fbf","181402a48c1606d4db2f8fbf","181402a48c1606d4db2f8fbf","187a3fc19dd790e83acc9ffb","19da97ac50c33928581cfa77","19eb564744992beef1f58424","1a391479d5040e7af661544c","1a803183c13d886bfbfa1070","1d01a3313fffa321367be7d9","1deb69838bbe50ea0ba5c754","1f79d9680e07477f83b5cc0d","1f79d9680e07477f83b5cc0d","21562c73d8ec805f1d96c137","2182cd2e13329ed9e9cb490f","21c90dabd3dbf477aea2acf2","224501338fe0f5573fae126b","23a38b424142904cdb2ff1e3","254347ca6929a21fc52da759","2718066a0759de6c3ec7fe8a","27f9a24919d7d39bb86b6bb1","291b77742c8b31abe2e308aa","2a707a1b6413c83bd355d1c6","2b9e1c6af56becdf585d1d88","2da0e79a25177f2614188349","2dca13f6ae12b104624831b7","2fb849cbae7ca40a8991e0af","309c7739c48905066f2f766a","31205bafcecbded67cd03c8b","322be9fb0f7922d58b4815d0","323197b7d5dfe0b8524af4d1","32a7aa6a4691cda0e1435e61","3317fb4a81d533c45ebddf6f","331e0a9d249a9abfca3e19fc","3633118b5ac00b73eafabfd4","374911e2a096a9571638f8e6","37a4a0dfb12c7e4b50061cbe","3918e68ade07d61ce8f7cfc3","3a3f5283984a458adc2f4881","3b1d49317f4a4df70a5ffd4e","3bead602e2c33ff12874f826","3c245f33a94d0de7a4047643","3d01a2bc6362e03fc2d5de2d","40174c966196db5d75c147cc","41b520d01e16998bb7ae84c4","454f3bc851b7748a3473d014","46452b2afa6835e542120861","4656f66c26d4b287fb4cdbcd","485e02a0ad968e735c552df6","4c5a3fd3a5418ea1141801ab","4d0c7cbe64ebbc9b1be86d6c","4d10ec7cb6a71cdefe37b180","4e17e0f570ec6b3a939b34a4","4eae70e885cf9db94ff056fa","4fa12942672faf414e35bcfe","509ce17e8c6750db1fac10b2","50e6162a06ed3dd5ebad9acc","5128449ab86fa3d3000d0f1d","52d9d5e27576b53bdeb03119","535feb156c87f2f1becc04e7","545065888ff5f1f60bcd89de","548582ab846e7823830f6318","56de18b4a0277457d59cdef1","5727cf2153526e1f098ce2b6","5755fc3989a8e2709ac652d7","57d4cdf77062ad2d6cb48da2","5c64a352527dbe4362aa5833","5d432c1de0d0de5c60ae76c7","5f58ab8a340bf72d2fb13c6d","628f9765efed94ee90544a79","6336bd00dd67d1dad0a4833a","63a823feb82c70a5ea1f3d1e","64d284875d4d01781283de92","65d5a05cda7a4067b2afead5","67052058cf6bbcfe9bfbb980","6777296234418d1bcd626aa2","6777296234418d1bcd626aa2","6884223e4727f553af86a73b","69486462b79b04409f8bd53e","6964b6d861fd84cfc1ab1759","6ad034ce97d63fda80afe48f","6b271f812bed741fe2460293","6b6d24fec22556c3ace9a0e0","6f88da70a1906e505a7ab308","702b0d9a8c93c0943e3d491a","7063703239dd3c0453f84107","71cb207f9cc215374b168f40","71d95eaf26ed000dd0343c75","73bbd0558645bbdbc8159ce6","75a0bc694b49397efb8814e0","76813edacfa1fe73ccdb7d23","784e8ec578efd96ba91cd52f","7887786dfeff065afc53eddb","7a082165486ea42aac71855e","7b3266f05868c32c1d5bcb56","7b7e55416e7b50ed03009c30","7cc3a8ede5bbf203c233b6c1","818c4ae8cda6a5af4a1ed9d9","81e4c6c6a0cabbfad19f1ead","836a13eb3455fe59d00d752d","8491ffd0a1f1e856bf6a6386","894b21a53f18de870c794663","896aa415ea182e59cf37241e","8a629d8b17540737ee1743ed","8b0a130e0def80c74b0ee82b","917243ff4bbb8b9e564d82e0","91783e2ff334682e9a1af786","926714158c688842144da1f3","927e6a74acfc564079ec21fa","9412c955f7a9d0d4b2b98b82","965c388eafc7408bf0088af5","981d455f740f8c8dd2224960","986dd00392044ad03a370130","99a75eb83a93c16652877063","9a4b333fdb2810d9a52e6dc1","9a59d07d935dfe5b44b66b2a","9a93ef96de231eda01c284fc","9c6ff9bca6aa3246dc8db2b5","9d3c389fb22bea46fbb20712","9f5fdab94829e6fc74c4d58e","a2994d239f2932dfee50a20d","a34e6a3263d2cb54509b6c53","a3fad0dfad7c4c4938abc274","a4028be2c12bb12745cd46f4","a734db04121d98c03a8b5413","a77670712459f102a8a8a056","a8ff3b02af5cf6be93dd6539","a92c09482ea96e02611e638f","a949f86a18743c1800b8948a","a986963bfad842df7ce08e26","aa0f70fa39b47b88b9085e90","aa89ea5dfb9206cbd5791471","ac701ce60760d89e5c40774d","ad93f3b33b895c69c3bbbea8","b03ef5f275f70512839a8ff8","b2a48655d5c193eafa9c54da","b31d913106d55f1112e08196","b3bb2c325f7f3a0c7f2a3178","b413764ac79d84013488bef9","b5fe57e05e7a5a4fd71c878f","b6192bac27140767f706c7bf","ba987f364c32dc324dddc376","bb0d21e649cc6f71b4478d25","bd058c4d7d5bee862d8fa265","bf36179d28764d053a950e62","bf397f0baa118d1a30193a0a","c1b02d70746bda8a57d1faed","c2fda04040acf2366b6dc6b3","c38d2e7fdc52e49cd0381986","c3c80262bc6eea0525ea5c84","c50cd949f59b44582f4ba079","c55be124d1fafc52cf5c281c","c777b1f62f2ba0e60c029e6c","c78d2e207a4ecd1ffd46a113","c7c63d466155003371240e2a","c843f65f57e3cb88992aac85","c90fdebed13ac31235ff27e6","c93901a650c578ffea594c4a","cad829c426bbac13c46b5446","ce03acd6fa1dbc3f03ac83f5","d03c7cfa82261defb7156adf","d03c7cfa82261defb7156adf","d03c7cfa82261defb7156adf","d03c7cfa82261defb7156adf","d0a0db5c67999ad4c3ccf461","d0b5c93f4c2efd0d374a50b1","d11416c4da2e68cacb6bb92d","d64585470ce71f6a1c3c82e0","d74ddc3146acfa4012f7cf01","d8fd7f173aaaa4ff5a8221df","db5984c6954bf7fa9638ab3d","db70ef7944e2cdbae1f8774d","db86ffb35f695190a412cac6","ddeb2b1120886d2caa1ef76f","de12a70d5b363659e44bc927","de3670cfb1c2036e48eced43","e145373d9384c4c2ba805e78","e3dc4d27f58caee1128d372d","e503a2d97775896098e01195","e53442d92e8dfb3fc906666a","e569e107aed69a1b6e139205","e5a290ef1a6390841ff4fd42","e6352bad05dc1c6b670496d0","e65bbae61664b70735d05bf8","ea0508df5c9c527dc52f750c","ebaf515e3fcdb67acb532fbb","ec302902c35926a24dd4a312","ecc85d2d37a687c3cbdb1bde","ecf5eaa34289379d625c2518","ed0e6e2e93f8cc1890284c1b","ed85b754eea00c757bad5133","ed9f622e196566be80ffe8b8","ee00b38a1c1bbbb5e81f687e","ee52c5c25f3489f0d707700d","eebbda0dacbb6ae817eece3b","ef11555cd22949a1eb305578","efc9d6a59c3a7b0a5e152e4c","f1eb71929b3f055657419ff5","f4ece130cb967650362534ab","f5c99da91fd96903788f9b25","f60fe79b1e9401f6243704a4","f6f0c7d43e7d15af92ccf7ff","fce3c5f07bf94033e1be9bf1","fe6198acad02299b2d659459","ffeb6f3715ce31f7054c88a9"],"rows":{"B180":["d3121e572ccc0e1436920f0f","efe160c22f19128a74b55fed"],"B181":["d3121e572ccc0e1436920f0f","5b1cf7dafaffb7d4a5d57dba"],"B182":["b40851f28faa46e9a91e8a56","b8b81e2565a7d8ee5be09205"],"B183":["d3121e572ccc0e1436920f0f","a3e308402a109cd30769174f"],"B184":["d3121e572ccc0e1436920f0f","3bc16c3065f9e97683e68df9"],"B185":["d3121e572ccc0e1436920f0f","b6db49a5b3ac6584cb60b9a1"],"B186":["d3121e572ccc0e1436920f0f","035e0e6c36d466d4bbc882b6"],"B187":["b40851f28faa46e9a91e8a56","281ed06c63aeeb4b91b20bf9"],"B188":["b40851f28faa46e9a91e8a56","0e618b71f5282e7dd1b4da9c"],"B189":["b40851f28faa46e9a91e8a56","4d0decfe4ebc2b84532e8010"],"B190":["b40851f28faa46e9a91e8a56","38f7c9412359d8c6ba81e296"],"B191":["b40851f28faa46e9a91e8a56","5db9369e618a19ad9bd1fa87"],"B192":["b40851f28faa46e9a91e8a56","5d9390f0daa5f825afa08fa4"],"B193":["b40851f28faa46e9a91e8a56","0517e5ae05a9bbedcc7ee8b3"],"B194":["b40851f28faa46e9a91e8a56","74fbda0ce2a1ab8d1a30185b"],"B195":["b40851f28faa46e9a91e8a56","5b198757755d3e39af13fec2"],"B196":["b40851f28faa46e9a91e8a56","3216aa598bfd4033bfe07c32"],"B197":["b40851f28faa46e9a91e8a56","2017868712db2c6c40491fe1"],"B198":["b40851f28faa46e9a91e8a56","beba017f4b24deb07b00b68c"],"B199":["b40851f28faa46e9a91e8a56","82a3e1bc6e0fd9672ea8786e"],"B200":["b40851f28faa46e9a91e8a56","a789c0407e784164c271af02"],"B201":["d3121e572ccc0e1436920f0f","35ed5ed5e9bb7af8a5cf5562"],"B202":["d3121e572ccc0e1436920f0f","25236e16711b4274fef54c6d"],"B203":["d3121e572ccc0e1436920f0f","74e826b6212bd42f7632a942"],"B216":["730f1dd262a007219d80b654","d9a109d491614c251c3f66ad"],"B217":["7190b8bce244ed3ec3de25eb","e8210dba6def18552ccad736"],"B218":["730f1dd262a007219d80b654","470f352029f15e9ccd759353"],"B219":["4a392dec3623a1c567053605","73f050bd3120521fb1a35f22"],"B220":["4a392dec3623a1c567053605","037f619e6e914f4b94facdc0"],"B221":["4a392dec3623a1c567053605","b1b082e42c2aa658ba9e6108"],"B222":["730f1dd262a007219d80b654","28fff06e376387233a83e0f4"],"B223":["730f1dd262a007219d80b654","73c4af317e1edba54770a08e"],"B224":["7190b8bce244ed3ec3de25eb","59320fe719db3f0e0debffef"],"B225":["7190b8bce244ed3ec3de25eb","8503a93a0cdcfa4e41f21c89"],"B226":["7190b8bce244ed3ec3de25eb","d597a99df35f402728feed55"],"B227":["730f1dd262a007219d80b654","1a456317f2ed148f66aae37a"],"B228":["7190b8bce244ed3ec3de25eb","7131e635612cb5294f23c4cc"],"B255":["c392511f270353804eea00f3","efd1688f98d22e69e1caed53"],"B256":["c392511f270353804eea00f3","8e0011cd3b2713c5d0e10018"],"B257":["c392511f270353804eea00f3","880bfd459a6c0098a8a407ba"],"B258":["14eb73ab6ea05bd4e63028a8","7a34cbe088b85d72aed4e8ae"],"B259":["14eb73ab6ea05bd4e63028a8","05d825fc84c04560a1371b52"],"B260":["14eb73ab6ea05bd4e63028a8","195bf61bd8ae30200bb7b40e"],"B261":["14eb73ab6ea05bd4e63028a8","ccd6d0080ccb2bd1e60b16af"],"B262":["81b70743688578d3a552e6ef","cec23389f76c495039fbccb1"],"B263":["81b70743688578d3a552e6ef","c122415ca26b79d14be62fa5"],"B264":["81b70743688578d3a552e6ef","7385b82bad52da46f239699b"],"B268":["6609782bad1e398414d5079e","6e27d203ea47bfff3f15fac3"],"B269":["6609782bad1e398414d5079e","2ae3e18c2aa906c9d4a19599"],"B270":["6609782bad1e398414d5079e","c62a9c03381bbe6fd60a77f1"],"B271":["6609782bad1e398414d5079e","2e033dfa43b8eee5b847250b"],"B272":["6609782bad1e398414d5079e","32547e1386945d354a9fcade"],"B273":["6609782bad1e398414d5079e","498d2b3ddb03cdd6d1eab350"],"B274":["f1200d395b9ca286a8220ca7","4b319fd787d2b317134248c7"],"B275":["6609782bad1e398414d5079e","122722c3b7eee8463857c9bb"],"B276":["6609782bad1e398414d5079e","e8ea3ccea8063e7c7317c819"],"B277":["da8d667a341ce239c6e626fd","69a8bc3ac03ac27afb575129"],"B278":["da8d667a341ce239c6e626fd","f162134b27903ec5096b2171"],"B279":["da8d667a341ce239c6e626fd","7f139f5131ed27df7dde03f7"],"B283":["aae4667dbebff8aad926cac0","f682fb1bc3a36ad4e803e2fc"],"B284":["aae4667dbebff8aad926cac0","16d3af25cd80b71958c7c866"],"B285":["3d0e558014a44e32059dc24d","5dc9c0412732dbca8807ddab"],"B286":["58e46c1cb5f60f1388d3a0bc","a0a2f8ab8903f54d676d4ed6"],"B287":["3d0e558014a44e32059dc24d","3fd52b0725f7986e0a615c9d"],"B288":["58e46c1cb5f60f1388d3a0bc","8b6201d954ef643b65555a02"],"B289":["3d0e558014a44e32059dc24d","2d6f02739489f86498fb2047"],"B290":["58e46c1cb5f60f1388d3a0bc","b38813d58dbb9fd4efa6d889"],"B291":["e7f49e8c05fa03af83a2ccb3","3d119026ae2703225e8736d1"],"B292":["e7f49e8c05fa03af83a2ccb3","49d8ab70dbd1e2945076167c"],"B293":["e7f49e8c05fa03af83a2ccb3","f154523256ea396baf419ea2"],"B294":["2787c2abfb271cc0ed253117","eb04553681c1bcc7f976e053"],"B295":["2787c2abfb271cc0ed253117","ea4a3f39c8a198ed708563da"],"B296":["2787c2abfb271cc0ed253117","96447d12146e2d2e40f86b41"],"B297":["2787c2abfb271cc0ed253117","2e511a6883a8a67c394816f2"],"B298":["0424d5e06ca21c8e2f002f07","c530373634f83d0dd8dce5f7"],"B299":["0424d5e06ca21c8e2f002f07","0e91a085c2179e809874423e"],"B300":["0424d5e06ca21c8e2f002f07","09293d92e92b595e8199827e"],"B301":["61f9e0827c6dec14c99469ef","9f8f0e4df00ddfb2d7bbca59"],"B302":["61f9e0827c6dec14c99469ef","0ee0f2faf42e455289933c50"],"B303":["ce6117511cebd9115987397c","78073df0829952e4ac29f6f5"],"B304":["e33c6ca2a52eb4ef351c687b","261e191b67d3dd203e371ca8"],"B305":["ce6117511cebd9115987397c","0fd8e9d1f40b0183739ca5c1"],"B306":["e33c6ca2a52eb4ef351c687b","62205c35ee42a2c1efb72d53"],"B307":["ce6117511cebd9115987397c","df7af4e92e2300494ffeeed6"],"B308":["e33c6ca2a52eb4ef351c687b","5bd4ea3a978d07cf6e9f0cc3"],"B309":["e7f12e43757dbfb5b7e85b7f","ae06450db781c7713d61162b"],"B310":["e7f12e43757dbfb5b7e85b7f","8fd00b9b119f5d4b12823a49"],"B311":["e7f12e43757dbfb5b7e85b7f","6cce245d78e11831aec9d69e"],"B312":["b89c0a4be826db05af0bb4ff","4363305c958a3615c6741bc3"],"B313":["b89c0a4be826db05af0bb4ff","5247e40d87a5d47e9514e0eb"],"B314":["b89c0a4be826db05af0bb4ff","05a475d814603fdf4cf136ba"],"B315":["b89c0a4be826db05af0bb4ff","0e18eba2abc7e01eb65789e9"],"B316":["a034825fb6b95ffd4b0ae49e","d7c5e535a6707d95425f3bbd"],"B317":["a034825fb6b95ffd4b0ae49e","b082ae0236641f08be0b443d"],"B318":["a034825fb6b95ffd4b0ae49e","920f0f86ad2d9c224cd9e1a0"],"B320":["512ef5f6f2712fdd338f76f7","c6d0f2b8fda3e3b8b8b0fdd4"],"B321":["512ef5f6f2712fdd338f76f7","9ae12df1440a486593f2a712"],"B322":["3bc654c88306d66dad9644a9","d4d1f4b3ce9450238f43240b"],"B323":["f6acdec7d98df3dd5793ba57","a1e595ae4f44ac7ddca50005"],"B324":["3bc654c88306d66dad9644a9","29e08a1114ec1bd45c6913c2"],"B325":["f6acdec7d98df3dd5793ba57","dd49279fc0787d28a017d654"],"B326":["3bc654c88306d66dad9644a9","961a79a03325af9ffc69dc03"],"B327":["f6acdec7d98df3dd5793ba57","c8733a7ff880d45a4d7e8f1b"]}} -->
<!-- generated: 3cbaca444ece0ea7c6f96d0691fc12ff3de83b0b @ 2026-12-26 -->
<!-- study:end -->
