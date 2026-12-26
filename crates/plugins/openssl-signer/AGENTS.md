# openssl-signer

`kamino-agent-plugin-openssl-signer` is the key plugin used only by Signer Host: OpenSSL EVP Ed25519 encrypted PKCS#8 decryption, public-key derivation, signing and strict verification, key-file permission/regular-file/length checks, zeroize and best-effort mlock passphrase types, OpenSSL version and Ed25519 capability probing, and core dump limits. It does no network or socket I/O and contains no control protocol request handling; depends only on `kernel` and `data`.

## Entries and contracts

- `unlock_key_file`, `sign_message`, `verify_message_bytes`, `read_key_file`, `validate_encrypted_pkcs8_pem`, `classify_decrypt_error`, `ProbeTask`, etc.; errors are always fixed `WriteErrorCode` and never echo OpenSSL stderr.
- Key file must be a regular file (not symlink), correct owner, 0600 permissions, parent 0700; passphrase never comes from argv/env/file, immediately zeroized at both ends.
- Tables retain observable failure modes of key validation, unlock, signing, verification, and capability probing.

<!-- study:begin -->

## Branches

| id | branch | behaviour (observable) | trigger (citation) | site | example | notes |
| --- | --- | --- | --- | --- | --- | --- |
| `B01` | is_empty len guard | when `input.is_empty() \|\| input.len() > MAX_PASSPHRASE_BYTES \|\| input.contains(&0)` holds; caller receives `Err(SafeError::new( SafeErrorCode::InvalidInput, "invalid passphrase input", ))` | `input.is_empty() \|\| input.len() > MAX_PASSPHRASE_BYTES \|\| input.contains(&0)` | `crates/plugins/openssl-signer/src/control.rs:34` | input with `input.is_empty() \|\| input.len() > MAX_PASSPHRASE_BYTES \|\| i…` true | impure ; partial: external read MAX_PASSPHRASE_BYTES |
| `B02` | bytes is_empty guard | when `!self.bytes.is_empty()` holds; state updates: self.mlocked = result == 0 | `!self.bytes.is_empty()` | `crates/plugins/openssl-signer/src/control.rs:51` | input with `!self.bytes.is_empty()` true | state |
| `B03` | mlocked bytes guard | when `self.mlocked && !self.bytes.is_empty()` holds; takes this branch and continues with the branch result | `self.mlocked && !self.bytes.is_empty()` | `crates/plugins/openssl-signer/src/control.rs:68` | input with `self.mlocked && !self.bytes.is_empty()` true | state |
| `B04` | propagate error | when `fs::symlink_metadata(path).map_err(\|_\| WriteErrorCode::KeyUnreadable)?` fails; the error from `fs::symlink_metadata(path).map_err(\|_\| WriteErrorCode::KeyU…` is propagated | `fs::symlink_metadata(path).map_err(\|_\| WriteErrorCode::KeyUnreadable)?` | `crates/plugins/openssl-signer/src/key_store.rs:66` | dependency returns Err for `fs::symlink_metadata(path).map_err(\|_\| WriteErrorCode::KeyUnreadable)?` | impure ; partial: helper closure_expression |
| `B05` | file_type is_symlink guard | when `file_type.is_symlink() \|\| !file_type.is_file()` holds; caller receives `Err(WriteErrorCode::KeyPermissionRejected)` | `file_type.is_symlink() \|\| !file_type.is_file()` | `crates/plugins/openssl-signer/src/key_store.rs:68` | input with `file_type.is_symlink() \|\| !file_type.is_file()` true | impure ; partial: helper is_file |
| `B06` | metadata uid guard | when `metadata.uid() != uid \|\| metadata.mode() & 0o077 != 0` holds; caller receives `Err(WriteErrorCode::KeyPermissionRejected)` | `metadata.uid() != uid \|\| metadata.mode() & 0o077 != 0` | `crates/plugins/openssl-signer/src/key_store.rs:72` | input with `metadata.uid() != uid \|\| metadata.mode() & 0o077 != 0` true | impure ; partial: helper mode |
| `B07` | propagate error | when `path.parent().ok_or(WriteErrorCode::KeyPermissionRejected)?` fails; the error from `path.parent().ok_or(WriteErrorCode::KeyPermissionRejected)` is propagated | `path.parent().ok_or(WriteErrorCode::KeyPermissionRejected)?` | `crates/plugins/openssl-signer/src/key_store.rs:75` | dependency returns Err for `path.parent().ok_or(WriteErrorCode::KeyPermissionRejected)?` | impure ; partial: helper ok_or |
| `B08` | parent as_os_str guard | when `parent.as_os_str().is_empty()` holds; caller receives `Err(WriteErrorCode::KeyPermissionRejected)` | `parent.as_os_str().is_empty()` | `crates/plugins/openssl-signer/src/key_store.rs:76` | input with `parent.as_os_str().is_empty()` true | impure ; partial: helper as_os_str |
| `B09` | propagate error | when `fs::symlink_metadata(parent).map_err(\|_\| WriteErrorCode::KeyPermissionRejected)?` fails; the error from `fs::symlink_metadata(parent).map_err(\|_\| WriteErrorCode::Ke…` is propagated | `fs::symlink_metadata(parent).map_err(\|_\| WriteErrorCode::KeyPermissionRejected)?` | `crates/plugins/openssl-signer/src/key_store.rs:80` | dependency returns Err for `fs::symlink_metadata(parent).map_err(\|_\| WriteErrorCode::KeyPermissio…` | impure ; partial: helper closure_expression |
| `B10` | parent_metadata file_type guard | when `parent_metadata.file_type().is_symlink() \|\| !parent_metadata.file_type().is_dir() \|\| parent_metadat…` holds; caller receives `Err(WriteErrorCode::KeyPermissionRejected)` | `parent_metadata.file_type().is_symlink()             \|\| !parent_metadata.file_type().is_dir()             \|\| parent_metadata.uid() != uid             \|\| parent_metadata.mode() & 0o077 != 0` | `crates/plugins/openssl-signer/src/key_store.rs:81` | input with `parent_metadata.file_type().is_symlink() \|\| !parent_metadat…` true | impure ; partial: helper file_type |
| `B11` | propagate error | when `inspect_key_file(path)?` fails; the error from `inspect_key_file(path)` is propagated | `inspect_key_file(path)?` | `crates/plugins/openssl-signer/src/key_store.rs:115` | dependency returns Err for `inspect_key_file(path)?` | impure ; partial: helper inspect_key_file |
| `B12` | propagate error | when `options.open(path).map_err(\|error\| match error.kind() { std::io::ErrorKind::PermissionDenied => Wri…` fails; the error from `options.open(path).map_err(\|error\| match error.kind() { std…` is propagated | `options.open(path).map_err(\|error\| match error.kind() {             std::io::ErrorKind::PermissionDenied => WriteErrorCode::KeyPermissionRejected,             _ => WriteErrorCode::KeyUnreadable,         })?` | `crates/plugins/openssl-signer/src/key_store.rs:118` | dependency returns Err for `options.open(path).map_err(\|error\| match error.kind() { std::io::Erro…` | impure ; partial: helper closure_expression |
| `B13` | PermissionDenied arm | value matches `std::io::ErrorKind::PermissionDenied`; arm yields `WriteErrorCode::KeyPermissionRejected` | `std::io::ErrorKind::PermissionDenied` | `crates/plugins/openssl-signer/src/key_store.rs:119` | a value like `std::io::ErrorKind::PermissionDenied` | impure ; partial: helper kind |
| `B14` | default arm | value matches `_`; arm yields `WriteErrorCode::KeyUnreadable, })?; let metadata = file.metadata().map_err(\|_\| WriteErrorCode::KeyU…` | `_` | `crates/plugins/openssl-signer/src/key_store.rs:120` | a value like `_` | impure ; partial: helper kind |
| `B15` | propagate error | when `file.metadata().map_err(\|_\| WriteErrorCode::KeyUnreadable)?` fails; the error from `file.metadata().map_err(\|_\| WriteErrorCode::KeyUnreadable)` is propagated | `file.metadata().map_err(\|_\| WriteErrorCode::KeyUnreadable)?` | `crates/plugins/openssl-signer/src/key_store.rs:122` | dependency returns Err for `file.metadata().map_err(\|_\| WriteErrorCode::KeyUnreadable)?` | impure ; partial: helper closure_expression |
| `B16` | metadata file_type guard | when `!metadata.file_type().is_file() \|\| metadata.uid() != uid \|\| metadata.mode() & 0o077 != 0` holds; caller receives `Err(WriteErrorCode::KeyPermissionRejected)` | `!metadata.file_type().is_file() \|\| metadata.uid() != uid \|\| metadata.mode() & 0o077 != 0` | `crates/plugins/openssl-signer/src/key_store.rs:124` | input with `!metadata.file_type().is_file() \|\| metadata.uid() != uid \|\|…` true | impure ; partial: helper file_type |
| `B17` | metadata len guard | when `metadata.len() == 0 \|\| metadata.len() > MAX_KEY_FILE_BYTES` holds; caller receives `Err(WriteErrorCode::KeyUnreadable)` | `metadata.len() == 0 \|\| metadata.len() > MAX_KEY_FILE_BYTES` | `crates/plugins/openssl-signer/src/key_store.rs:128` | input with `metadata.len() == 0 \|\| metadata.len() > MAX_KEY_FILE_BYTES` true | impure ; partial: external read MAX_KEY_FILE_BYTES |
| `B18` | propagate error | when `limited .read_to_end(&mut bytes) .map_err(\|_\| WriteErrorCode::KeyUnreadable)?` fails; the error from `limited .read_to_end(&mut bytes) .map_err(\|_\| WriteErrorCod…` is propagated | `limited             .read_to_end(&mut bytes)             .map_err(\|_\| WriteErrorCode::KeyUnreadable)?` | `crates/plugins/openssl-signer/src/key_store.rs:133` | dependency returns Err for `limited .read_to_end(&mut bytes) .map_err(\|_\| WriteErrorCode::KeyUnre…` | impure ; partial: helper closure_expression |
| `B19` | bytes is_empty guard | when `bytes.is_empty() \|\| bytes.len() as u64 > MAX_KEY_FILE_BYTES` holds; caller receives `Err(WriteErrorCode::KeyUnreadable)` | `bytes.is_empty() \|\| bytes.len() as u64 > MAX_KEY_FILE_BYTES` | `crates/plugins/openssl-signer/src/key_store.rs:136` | input with `bytes.is_empty() \|\| bytes.len() as u64 > MAX_KEY_FILE_BYTES` true | impure ; partial: external read MAX_KEY_FILE_BYTES |
| `B20` | pem is_empty guard | when `pem.is_empty() \|\| pem.len() as u64 > MAX_KEY_FILE_BYTES` holds; caller receives `Err(WriteErrorCode::KeyUnreadable)` | `pem.is_empty() \|\| pem.len() as u64 > MAX_KEY_FILE_BYTES` | `crates/plugins/openssl-signer/src/key_store.rs:151` | input with `pem.is_empty() \|\| pem.len() as u64 > MAX_KEY_FILE_BYTES` true | impure ; partial: external read MAX_KEY_FILE_BYTES |
| `B21` | propagate error | when `std::str::from_utf8(pem).map_err(\|_\| WriteErrorCode::KeyUnreadable)?` fails; the error from `std::str::from_utf8(pem).map_err(\|_\| WriteErrorCode::KeyUnr…` is propagated | `std::str::from_utf8(pem).map_err(\|_\| WriteErrorCode::KeyUnreadable)?` | `crates/plugins/openssl-signer/src/key_store.rs:154` | dependency returns Err for `std::str::from_utf8(pem).map_err(\|_\| WriteErrorCode::KeyUnreadable)?` | impure ; partial: helper closure_expression |
| `B22` | line is_empty guard | when `line.is_empty()` holds; state updates: last_body_line_empty = true | `line.is_empty()` | `crates/plugins/openssl-signer/src/key_store.rs:161` | input with `line.is_empty()` true | pure |
| `B23` | saw_begin saw_end guard | when `saw_begin && saw_end` holds; takes this branch and continues with the branch result | `saw_begin && saw_end` | `crates/plugins/openssl-signer/src/key_store.rs:162` | input with `saw_begin && saw_end` true | pure |
| `B24` | saw_begin saw_end guard | when `saw_begin && !saw_end` holds; state updates: last_body_line_empty = true | `saw_begin && !saw_end` | `crates/plugins/openssl-signer/src/key_store.rs:166` | input with `saw_begin && !saw_end` true | pure |
| `B25` | line PEM_BEGIN guard | when `line == PEM_BEGIN` holds; caller receives `Err(WriteErrorCode::KeyUnreadable)` | `line == PEM_BEGIN` | `crates/plugins/openssl-signer/src/key_store.rs:171` | input with `line == PEM_BEGIN` true | impure ; partial: external read PEM_BEGIN |
| `B26` | saw_begin saw_end guard | when `saw_begin \|\| saw_end` holds; caller receives `Err(WriteErrorCode::KeyUnreadable)` | `saw_begin \|\| saw_end` | `crates/plugins/openssl-signer/src/key_store.rs:172` | input with `saw_begin \|\| saw_end` true | pure |
| `B27` | line PEM_END guard | when `line == PEM_END` holds; caller receives `Err(WriteErrorCode::KeyUnreadable)` | `line == PEM_END` | `crates/plugins/openssl-signer/src/key_store.rs:178` | input with `line == PEM_END` true | impure ; partial: external read PEM_END |
| `B28` | saw_begin saw_end guard | when `!saw_begin \|\| saw_end` holds; caller receives `Err(WriteErrorCode::KeyUnreadable)` | `!saw_begin \|\| saw_end` | `crates/plugins/openssl-signer/src/key_store.rs:179` | input with `!saw_begin \|\| saw_end` true | pure |
| `B29` | line contains guard | when `line.contains("-----BEGIN") \|\| line.contains("-----END") \|\| line.starts_with("Proc-Type:") \|\| line.…` holds; caller receives `Err(WriteErrorCode::KeyUnreadable)` | `line.contains("-----BEGIN")             \|\| line.contains("-----END")             \|\| line.starts_with("Proc-Type:")             \|\| line.starts_with("DEK-Info:")` | `crates/plugins/openssl-signer/src/key_store.rs:185` | input with `line.contains("-----BEGIN") \|\| line.contains("-----END") \|\|…` true | pure |
| `B30` | saw_begin saw_end guard | when `!saw_begin \|\| saw_end` holds; caller receives `Err(WriteErrorCode::KeyUnreadable)` | `!saw_begin \|\| saw_end` | `crates/plugins/openssl-signer/src/key_store.rs:192` | input with `!saw_begin \|\| saw_end` true | pure |
| `B31` | line bytes guard | when `line.bytes().any( \|byte\| !matches!(byte, b'A'..=b'Z' \| b'a'..=b'z' \| b'0'..=b'9' \| b'+' \| b'/' \| b'…` holds; caller receives `Err(WriteErrorCode::KeyUnreadable)` | `line.bytes().any(             \|byte\| !matches!(byte, b'A'..=b'Z' \| b'a'..=b'z' \| b'0'..=b'9' \| b'+' \| b'/' \| b'='),         )` | `crates/plugins/openssl-signer/src/key_store.rs:195` | input with `line.bytes().any( \|byte\| !matches!(byte, b'A'..=b'Z' \| b'a'…` true | impure ; partial: helper bytes |
| `B32` | saw_begin saw_end guard | when `!saw_begin \|\| !saw_end \|\| body_len == 0 \|\| !body_len.is_multiple_of(4) \|\| last_body_line_empty` holds; caller receives `Err(WriteErrorCode::KeyUnreadable)` | `!saw_begin         \|\| !saw_end         \|\| body_len == 0         \|\| !body_len.is_multiple_of(4)         \|\| last_body_line_empty` | `crates/plugins/openssl-signer/src/key_store.rs:203` | input with `!saw_begin \|\| !saw_end \|\| body_len == 0 \|\| !body_len.is_mul…` true | impure ; partial: helper is_multiple_of |
| `B33` | reason error guard | when `let Some(reason) = error.reason()` holds; takes this branch and continues with the branch result | `let Some(reason) = error.reason()` | `crates/plugins/openssl-signer/src/key_store.rs:217` | input with `let Some(reason) = error.reason()` true | impure ; partial: external read error |
| `B34` | looks_structural guard | when `looks_structural` holds; takes this branch and continues with the branch result | `looks_structural` | `crates/plugins/openssl-signer/src/key_store.rs:229` | input with `looks_structural` true | pure |
| `B35` | fallback branch | when no earlier guard holds; takes this branch and continues with the branch result | `!(looks_structural)` | `crates/plugins/openssl-signer/src/key_store.rs:231` | input that matches none of the earlier predicates | pure |
| `B36` | propagate error | when `validate_encrypted_pkcs8_pem(pem)?` fails; the error from `validate_encrypted_pkcs8_pem(pem)` is propagated | `validate_encrypted_pkcs8_pem(pem)?` | `crates/plugins/openssl-signer/src/key_store.rs:237` | dependency returns Err for `validate_encrypted_pkcs8_pem(pem)?` | impure ; partial: helper validate_encrypted_pkcs8_pem |
| `B37` | passphrase is_empty guard | when `passphrase.is_empty() \|\| passphrase.contains(&0)` holds; caller receives `Err(WriteErrorCode::WrongPassphrase)` | `passphrase.is_empty() \|\| passphrase.contains(&0)` | `crates/plugins/openssl-signer/src/key_store.rs:238` | input with `passphrase.is_empty() \|\| passphrase.contains(&0)` true | pure |
| `B38` | key id guard | when `key.id() != Id::ED25519` holds; caller receives `Err(WriteErrorCode::KeyUnreadable)` | `key.id() != Id::ED25519` | `crates/plugins/openssl-signer/src/key_store.rs:247` | input with `key.id() != Id::ED25519` true | impure ; partial: helper id |
| `B39` | propagate error | when `key .raw_public_key() .map_err(\|_\| WriteErrorCode::KeyUnreadable)?` fails; the error from `key .raw_public_key() .map_err(\|_\| WriteErrorCode::KeyUnrea…` is propagated | `key         .raw_public_key()         .map_err(\|_\| WriteErrorCode::KeyUnreadable)?` | `crates/plugins/openssl-signer/src/key_store.rs:250` | dependency returns Err for `key .raw_public_key() .map_err(\|_\| WriteErrorCode::KeyUnreadable)?` | impure ; partial: helper closure_expression |
| `B40` | propagate error | when `raw.try_into().map_err(\|_\| WriteErrorCode::KeyUnreadable)?` fails; the error from `raw.try_into().map_err(\|_\| WriteErrorCode::KeyUnreadable)` is propagated | `raw.try_into().map_err(\|_\| WriteErrorCode::KeyUnreadable)?` | `crates/plugins/openssl-signer/src/key_store.rs:253` | dependency returns Err for `raw.try_into().map_err(\|_\| WriteErrorCode::KeyUnreadable)?` | impure ; partial: helper closure_expression |
| `B41` | message is_empty guard | when `message.is_empty() \|\| message.len() > MAX_TRANSACTION_BYTES` holds; caller receives `Err(WriteErrorCode::SignerDenied)` | `message.is_empty() \|\| message.len() > MAX_TRANSACTION_BYTES` | `crates/plugins/openssl-signer/src/key_store.rs:276` | input with `message.is_empty() \|\| message.len() > MAX_TRANSACTION_BYTES` true | impure ; partial: external read MAX_TRANSACTION_BYTES |
| `B42` | propagate error | when `Signer::new_without_digest(&self.key).map_err(\|_\| WriteErrorCode::SignerUnavailable)?` fails; the error from `Signer::new_without_digest(&self.key).map_err(\|_\| WriteErro…` is propagated | `Signer::new_without_digest(&self.key).map_err(\|_\| WriteErrorCode::SignerUnavailable)?` | `crates/plugins/openssl-signer/src/key_store.rs:280` | dependency returns Err for `Signer::new_without_digest(&self.key).map_err(\|_\| WriteErrorCode::Sig…` | impure ; partial: helper closure_expression |
| `B43` | propagate error | when `signer .sign_oneshot_to_vec(message) .map_err(\|_\| WriteErrorCode::SignerUnavailable)?` fails; the error from `signer .sign_oneshot_to_vec(message) .map_err(\|_\| WriteErro…` is propagated | `signer             .sign_oneshot_to_vec(message)             .map_err(\|_\| WriteErrorCode::SignerUnavailable)?` | `crates/plugins/openssl-signer/src/key_store.rs:281` | dependency returns Err for `signer .sign_oneshot_to_vec(message) .map_err(\|_\| WriteErrorCode::Sig…` | impure ; partial: helper closure_expression |
| `B44` | propagate error | when `signature .as_slice() .try_into() .map_err(\|_\| WriteErrorCode::SignerDenied)?` fails; the error from `signature .as_slice() .try_into() .map_err(\|_\| WriteErrorCo…` is propagated | `signature             .as_slice()             .try_into()             .map_err(\|_\| WriteErrorCode::SignerDenied)?` | `crates/plugins/openssl-signer/src/key_store.rs:284` | dependency returns Err for `signature .as_slice() .try_into() .map_err(\|_\| WriteErrorCode::Signer…` | impure ; partial: helper as_slice |
| `B45` | propagate error | when `read_key_file(path)?` fails; the error from `read_key_file(path)` is propagated | `read_key_file(path)?` | `crates/plugins/openssl-signer/src/key_store.rs:306` | dependency returns Err for `read_key_file(path)?` | impure ; partial: helper read_key_file |
| `B46` | propagate error | when `decrypt_private_key(&pem, passphrase)?` fails; the error from `decrypt_private_key(&pem, passphrase)` is propagated | `decrypt_private_key(&pem, passphrase)?` | `crates/plugins/openssl-signer/src/key_store.rs:307` | dependency returns Err for `decrypt_private_key(&pem, passphrase)?` | impure ; partial: helper decrypt_private_key |
| `B47` | propagate error | when `derive_public_key(&key)?` fails; the error from `derive_public_key(&key)` is propagated | `derive_public_key(&key)?` | `crates/plugins/openssl-signer/src/key_store.rs:308` | dependency returns Err for `derive_public_key(&key)?` | impure ; partial: helper derive_public_key |
| `B48` | public_key expected_public_key guard | when `public_key != *expected_public_key` holds; caller receives `Err(WriteErrorCode::SignerIdentityMismatch)` | `public_key != *expected_public_key` | `crates/plugins/openssl-signer/src/key_store.rs:309` | input with `public_key != *expected_public_key` true | pure |
| `B49` | message is_empty guard | when `message.is_empty() \|\| message.len() > MAX_TRANSACTION_BYTES` holds; caller receives `Err(WriteErrorCode::SignerDenied)` | `message.is_empty() \|\| message.len() > MAX_TRANSACTION_BYTES` | `crates/plugins/openssl-signer/src/key_store.rs:327` | input with `message.is_empty() \|\| message.len() > MAX_TRANSACTION_BYTES` true | impure ; partial: external read MAX_TRANSACTION_BYTES |
| `B50` | propagate error | when `PKey::public_key_from_raw_bytes(&public_key.bytes(), Id::ED25519) .map_err(\|_\| WriteErrorCode::Sign…` fails; the error from `PKey::public_key_from_raw_bytes(&public_key.bytes(), Id::ED…` is propagated | `PKey::public_key_from_raw_bytes(&public_key.bytes(), Id::ED25519)         .map_err(\|_\| WriteErrorCode::SignerUnavailable)?` | `crates/plugins/openssl-signer/src/key_store.rs:330` | dependency returns Err for `PKey::public_key_from_raw_bytes(&public_key.bytes(), Id::ED25519) .ma…` | impure ; partial: helper bytes |
| `B51` | propagate error | when `Verifier::new_without_digest(&key).map_err(\|_\| WriteErrorCode::SignerUnavailable)?` fails; the error from `Verifier::new_without_digest(&key).map_err(\|_\| WriteErrorCo…` is propagated | `Verifier::new_without_digest(&key).map_err(\|_\| WriteErrorCode::SignerUnavailable)?` | `crates/plugins/openssl-signer/src/key_store.rs:333` | dependency returns Err for `Verifier::new_without_digest(&key).map_err(\|_\| WriteErrorCode::Signer…` | impure ; partial: helper closure_expression |
| `B52` | propagate error | when `verifier .verify_oneshot(&signature.bytes(), message) .map_err(\|_\| WriteErrorCode::SignerUnavailabl…` fails; the error from `verifier .verify_oneshot(&signature.bytes(), message) .map_…` is propagated | `verifier         .verify_oneshot(&signature.bytes(), message)         .map_err(\|_\| WriteErrorCode::SignerUnavailable)?` | `crates/plugins/openssl-signer/src/key_store.rs:334` | dependency returns Err for `verifier .verify_oneshot(&signature.bytes(), message) .map_err(\|_\| Wr…` | impure ; partial: helper bytes |
| `B53` | valid guard | when `valid` holds; takes this branch and continues with the branch result | `valid` | `crates/plugins/openssl-signer/src/key_store.rs:337` | input with `valid` true | pure |
| `B54` | fallback branch | when no earlier guard holds; takes this branch and continues with the branch result | `!(valid)` | `crates/plugins/openssl-signer/src/key_store.rs:339` | input that matches none of the earlier predicates | pure |
| `B55` | version_number MIN_OPENSSL_NUMBER guard | when `version_number < MIN_OPENSSL_NUMBER` holds; caller receives `Err(WriteErrorCode::OpenSslUnsupported)` | `version_number < MIN_OPENSSL_NUMBER` | `crates/plugins/openssl-signer/src/task.rs:37` | input with `version_number < MIN_OPENSSL_NUMBER` true | impure ; partial: external read MIN_OPENSSL_NUMBER |
| `B56` | propagate error | when `evaluate_version(version_number)?` fails; the error from `evaluate_version(version_number)` is propagated | `evaluate_version(version_number)?` | `crates/plugins/openssl-signer/src/task.rs:47` | dependency returns Err for `evaluate_version(version_number)?` | impure ; partial: helper evaluate_version |
| `B57` | ed25519_generation_ok guard | when `!ed25519_generation_ok` holds; caller receives `Err(WriteErrorCode::OpenSslUnsupported)` | `!ed25519_generation_ok` | `crates/plugins/openssl-signer/src/task.rs:48` | input with `!ed25519_generation_ok` true | pure |
| `B58` | Ok arm | value matches `Ok(key)`; enters this arm and continues | `Ok(key)` | `crates/plugins/openssl-signer/src/task.rs:60` | a value like `Ok(key)` | impure ; partial: helper generate_ed25519 |
| `B59` | Err arm | value matches `Err(_)`; arm yields `false, }; probe_with(version_number, generation_ok) }` | `Err(_)` | `crates/plugins/openssl-signer/src/task.rs:67` | a value like `Err(_)` | impure ; partial: helper generate_ed25519 |
| `B60` | result guard | when `result == 0` holds; takes this branch and continues with the branch result | `result == 0` | `crates/plugins/openssl-signer/src/task.rs:94` | input with `result == 0` true | pure |
| `B61` | fallback branch | when no earlier guard holds; takes this branch and continues with the branch result | `!(result == 0)` | `crates/plugins/openssl-signer/src/task.rs:96` | input that matches none of the earlier predicates | pure |

## Selection paths

```mermaid
flowchart TD
  E0(["openssl-signer::from_bytes"])
  P1{"input.is_empty() &#124;&#124; input.len() &gt; MAX_PASSPHRASE_BYTES &#124;&#124; input.contains(&amp;0)<br/>crates/plugins/openssl-signer/src/control.rs:34"}
  B01["B01 is_empty len guard"]
  E0 --> P1
  P1 -- "yes" --> B01
```

```mermaid
flowchart TD
  E0(["openssl-signer::try_mlock"])
  P1{"!self.bytes.is_empty()<br/>crates/plugins/openssl-signer/src/control.rs:51"}
  B02["B02 bytes is_empty guard"]
  E0 --> P1
  P1 -- "yes" --> B02
```

```mermaid
flowchart TD
  E0(["openssl-signer::release_mlock"])
  P1{"self.mlocked &amp;&amp; !self.bytes.is_empty()<br/>crates/plugins/openssl-signer/src/control.rs:68"}
  B03["B03 mlocked bytes guard"]
  E0 --> P1
  P1 -- "yes" --> B03
```

```mermaid
flowchart TD
  E0(["openssl-signer::inspect_key_file"])
  P1{"fs::symlink_metadata(path).map_err(&#124;_&#124; WriteErrorCode::KeyUnreadable)?<br/>crates/plugins/openssl-signer/src/key_store.rs:66"}
  B04["B04 propagate error"]
  E0 --> P1
  P1 -- "yes" --> B04
  P2{"file_type.is_symlink() &#124;&#124; !file_type.is_file()<br/>crates/plugins/openssl-signer/src/key_store.rs:68"}
  B05["B05 file_type is_symlink guard"]
  E0 --> P2
  P2 -- "yes" --> B05
  P3{"metadata.uid() != uid &#124;&#124; metadata.mode() &amp; 0o077 != 0<br/>crates/plugins/openssl-signer/src/key_store.rs:72"}
  B06["B06 metadata uid guard"]
  E0 --> P3
  P3 -- "yes" --> B06
  P4{"path.parent().ok_or(WriteErrorCode::KeyPermissionRejected)?<br/>crates/plugins/openssl-signer/src/key_store.rs:75"}
  B07["B07 propagate error"]
  E0 --> P4
  P4 -- "yes" --> B07
  P5{"parent.as_os_str().is_empty()<br/>crates/plugins/openssl-signer/src/key_store.rs:76"}
  B08["B08 parent as_os_str guard"]
  E0 --> P5
  P5 -- "yes" --> B08
  P6{"fs::symlink_metadata(parent).map_err(&#124;_&#124; WriteErrorCode::KeyPermissionRejected)?<br/>crates/plugins/openssl-signer/src/key_store.rs:80"}
  B09["B09 propagate error"]
  E0 --> P6
  P6 -- "yes" --> B09
  P7{"parent_metadata.file_type().is_symlink() &#124;&#124; !parent_metadata.file_type().is_dir() &#124;&#124; parent_metadata.uid() != uid &#124;&#124; parent_metadata.mode() &amp; 0o077 != 0<br/>crates/plugins/openssl-signer/src/key_store.rs:81"}
  B10["B10 parent_metadata file_type guard"]
  E0 --> P7
  P7 -- "yes" --> B10
```

```mermaid
flowchart TD
  E0(["openssl-signer::read_key_file"])
  P1{"inspect_key_file(path)?<br/>crates/plugins/openssl-signer/src/key_store.rs:115"}
  B11["B11 propagate error"]
  E0 --> P1
  P1 -- "yes" --> B11
  P2{"options.open(path).map_err(&#124;error&#124; match error.kind() &#123; std::io::ErrorKind::PermissionDenied =&gt; WriteErrorCode::KeyPermissionRejected, _ =&gt; WriteErrorCode::KeyUnreadable, &#125;)?<br/>crates/plugins/openssl-signer/src/key_store.rs:118"}
  B12["B12 propagate error"]
  E0 --> P2
  P2 -- "yes" --> B12
  P3{"file.metadata().map_err(&#124;_&#124; WriteErrorCode::KeyUnreadable)?<br/>crates/plugins/openssl-signer/src/key_store.rs:122"}
  B15["B15 propagate error"]
  E0 --> P3
  P3 -- "yes" --> B15
  P4{"!metadata.file_type().is_file() &#124;&#124; metadata.uid() != uid &#124;&#124; metadata.mode() &amp; 0o077 != 0<br/>crates/plugins/openssl-signer/src/key_store.rs:124"}
  B16["B16 metadata file_type guard"]
  E0 --> P4
  P4 -- "yes" --> B16
  P5{"metadata.len() == 0 &#124;&#124; metadata.len() &gt; MAX_KEY_FILE_BYTES<br/>crates/plugins/openssl-signer/src/key_store.rs:128"}
  B17["B17 metadata len guard"]
  E0 --> P5
  P5 -- "yes" --> B17
  P6{"limited .read_to_end(&amp;mut bytes) .map_err(&#124;_&#124; WriteErrorCode::KeyUnreadable)?<br/>crates/plugins/openssl-signer/src/key_store.rs:133"}
  B18["B18 propagate error"]
  E0 --> P6
  P6 -- "yes" --> B18
  P7{"bytes.is_empty() &#124;&#124; bytes.len() as u64 &gt; MAX_KEY_FILE_BYTES<br/>crates/plugins/openssl-signer/src/key_store.rs:136"}
  B19["B19 bytes is_empty guard"]
  E0 --> P7
  P7 -- "yes" --> B19
```

```mermaid
flowchart TD
  E0(["openssl-signer::&lt;closure&gt;"])
  P1{"std::io::ErrorKind::PermissionDenied<br/>crates/plugins/openssl-signer/src/key_store.rs:119"}
  B13["B13 PermissionDenied arm"]
  E0 --> P1
  P1 -- "yes" --> B13
  P2{"_<br/>crates/plugins/openssl-signer/src/key_store.rs:120"}
  B14["B14 default arm"]
  E0 --> P2
  P2 -- "yes" --> B14
```

```mermaid
flowchart TD
  E0(["openssl-signer::validate_encrypted_pkcs8_pem"])
  P1{"pem.is_empty() &#124;&#124; pem.len() as u64 &gt; MAX_KEY_FILE_BYTES<br/>crates/plugins/openssl-signer/src/key_store.rs:151"}
  B20["B20 pem is_empty guard"]
  E0 --> P1
  P1 -- "yes" --> B20
  P2{"std::str::from_utf8(pem).map_err(&#124;_&#124; WriteErrorCode::KeyUnreadable)?<br/>crates/plugins/openssl-signer/src/key_store.rs:154"}
  B21["B21 propagate error"]
  E0 --> P2
  P2 -- "yes" --> B21
  P3{"line.is_empty()<br/>crates/plugins/openssl-signer/src/key_store.rs:161"}
  B22["B22 line is_empty guard"]
  E0 --> P3
  P3 -- "yes" --> B22
  P4{"saw_begin &amp;&amp; saw_end<br/>crates/plugins/openssl-signer/src/key_store.rs:162"}
  B23["B23 saw_begin saw_end guard"]
  E0 --> P4
  P4 -- "yes" --> B23
  P5{"saw_begin &amp;&amp; !saw_end<br/>crates/plugins/openssl-signer/src/key_store.rs:166"}
  B24["B24 saw_begin saw_end guard"]
  E0 --> P5
  P5 -- "yes" --> B24
  P6{"line == PEM_BEGIN<br/>crates/plugins/openssl-signer/src/key_store.rs:171"}
  B25["B25 line PEM_BEGIN guard"]
  E0 --> P6
  P6 -- "yes" --> B25
  P7{"saw_begin &#124;&#124; saw_end<br/>crates/plugins/openssl-signer/src/key_store.rs:172"}
  B26["B26 saw_begin saw_end guard"]
  E0 --> P7
  P7 -- "yes" --> B26
  P8{"line == PEM_END<br/>crates/plugins/openssl-signer/src/key_store.rs:178"}
  B27["B27 line PEM_END guard"]
  E0 --> P8
  P8 -- "yes" --> B27
  P9{"!saw_begin &#124;&#124; saw_end<br/>crates/plugins/openssl-signer/src/key_store.rs:179"}
  B28["B28 saw_begin saw_end guard"]
  E0 --> P9
  P9 -- "yes" --> B28
  P10{"line.contains(&quot;-----BEGIN&quot;) &#124;&#124; line.contains(&quot;-----END&quot;) &#124;&#124; line.starts_with(&quot;Proc-Type:&quot;) &#124;&#124; line.starts_with(&quot;DEK-Info:&quot;)<br/>crates/plugins/openssl-signer/src/key_store.rs:185"}
  B29["B29 line contains guard"]
  E0 --> P10
  P10 -- "yes" --> B29
  P11{"!saw_begin &#124;&#124; saw_end<br/>crates/plugins/openssl-signer/src/key_store.rs:192"}
  B30["B30 saw_begin saw_end guard"]
  E0 --> P11
  P11 -- "yes" --> B30
  P12{"line.bytes().any( &#124;byte&#124; !matches!(byte, b'A'..=b'Z' &#124; b'a'..=b'z' &#124; b'0'..=b'9' &#124; b'+' &#124; b'/' &#124; b'='), )<br/>crates/plugins/openssl-signer/src/key_store.rs:195"}
  B31["B31 line bytes guard"]
  E0 --> P12
  P12 -- "yes" --> B31
  P13{"!saw_begin &#124;&#124; !saw_end &#124;&#124; body_len == 0 &#124;&#124; !body_len.is_multiple_of(4) &#124;&#124; last_body_line_empty<br/>crates/plugins/openssl-signer/src/key_store.rs:203"}
  B32["B32 saw_begin saw_end guard"]
  E0 --> P13
  P13 -- "yes" --> B32
```

```mermaid
flowchart TD
  E0(["openssl-signer::classify_decrypt_error"])
  P1{"let Some(reason) = error.reason()<br/>crates/plugins/openssl-signer/src/key_store.rs:217"}
  B33["B33 reason error guard"]
  E0 --> P1
  P1 -- "yes" --> B33
  P2{"looks_structural<br/>crates/plugins/openssl-signer/src/key_store.rs:229"}
  B34["B34 looks_structural guard"]
  E0 --> P2
  P2 -- "yes" --> B34
  P3{"!(looks_structural)<br/>crates/plugins/openssl-signer/src/key_store.rs:231"}
  B35["B35 fallback branch"]
  E0 --> P3
  P3 -- "yes" --> B35
```

```mermaid
flowchart TD
  E0(["openssl-signer::decrypt_private_key"])
  P1{"validate_encrypted_pkcs8_pem(pem)?<br/>crates/plugins/openssl-signer/src/key_store.rs:237"}
  B36["B36 propagate error"]
  E0 --> P1
  P1 -- "yes" --> B36
  P2{"passphrase.is_empty() &#124;&#124; passphrase.contains(&amp;0)<br/>crates/plugins/openssl-signer/src/key_store.rs:238"}
  B37["B37 passphrase is_empty guard"]
  E0 --> P2
  P2 -- "yes" --> B37
```

```mermaid
flowchart TD
  E0(["openssl-signer::derive_public_key"])
  P1{"key.id() != Id::ED25519<br/>crates/plugins/openssl-signer/src/key_store.rs:247"}
  B38["B38 key id guard"]
  E0 --> P1
  P1 -- "yes" --> B38
  P2{"key .raw_public_key() .map_err(&#124;_&#124; WriteErrorCode::KeyUnreadable)?<br/>crates/plugins/openssl-signer/src/key_store.rs:250"}
  B39["B39 propagate error"]
  E0 --> P2
  P2 -- "yes" --> B39
  P3{"raw.try_into().map_err(&#124;_&#124; WriteErrorCode::KeyUnreadable)?<br/>crates/plugins/openssl-signer/src/key_store.rs:253"}
  B40["B40 propagate error"]
  E0 --> P3
  P3 -- "yes" --> B40
```

```mermaid
flowchart TD
  E0(["openssl-signer::sign_message"])
  P1{"message.is_empty() &#124;&#124; message.len() &gt; MAX_TRANSACTION_BYTES<br/>crates/plugins/openssl-signer/src/key_store.rs:276"}
  B41["B41 message is_empty guard"]
  E0 --> P1
  P1 -- "yes" --> B41
  P2{"Signer::new_without_digest(&amp;self.key).map_err(&#124;_&#124; WriteErrorCode::SignerUnavailable)?<br/>crates/plugins/openssl-signer/src/key_store.rs:280"}
  B42["B42 propagate error"]
  E0 --> P2
  P2 -- "yes" --> B42
  P3{"signer .sign_oneshot_to_vec(message) .map_err(&#124;_&#124; WriteErrorCode::SignerUnavailable)?<br/>crates/plugins/openssl-signer/src/key_store.rs:281"}
  B43["B43 propagate error"]
  E0 --> P3
  P3 -- "yes" --> B43
  P4{"signature .as_slice() .try_into() .map_err(&#124;_&#124; WriteErrorCode::SignerDenied)?<br/>crates/plugins/openssl-signer/src/key_store.rs:284"}
  B44["B44 propagate error"]
  E0 --> P4
  P4 -- "yes" --> B44
```

```mermaid
flowchart TD
  E0(["openssl-signer::unlock_key_file"])
  P1{"read_key_file(path)?<br/>crates/plugins/openssl-signer/src/key_store.rs:306"}
  B45["B45 propagate error"]
  E0 --> P1
  P1 -- "yes" --> B45
  P2{"decrypt_private_key(&amp;pem, passphrase)?<br/>crates/plugins/openssl-signer/src/key_store.rs:307"}
  B46["B46 propagate error"]
  E0 --> P2
  P2 -- "yes" --> B46
  P3{"derive_public_key(&amp;key)?<br/>crates/plugins/openssl-signer/src/key_store.rs:308"}
  B47["B47 propagate error"]
  E0 --> P3
  P3 -- "yes" --> B47
  P4{"public_key != *expected_public_key<br/>crates/plugins/openssl-signer/src/key_store.rs:309"}
  B48["B48 public_key expected_public_key guard"]
  E0 --> P4
  P4 -- "yes" --> B48
```

```mermaid
flowchart TD
  E0(["openssl-signer::verify_message_bytes"])
  P1{"message.is_empty() &#124;&#124; message.len() &gt; MAX_TRANSACTION_BYTES<br/>crates/plugins/openssl-signer/src/key_store.rs:327"}
  B49["B49 message is_empty guard"]
  E0 --> P1
  P1 -- "yes" --> B49
  P2{"PKey::public_key_from_raw_bytes(&amp;public_key.bytes(), Id::ED25519) .map_err(&#124;_&#124; WriteErrorCode::SignerUnavailable)?<br/>crates/plugins/openssl-signer/src/key_store.rs:330"}
  B50["B50 propagate error"]
  E0 --> P2
  P2 -- "yes" --> B50
  P3{"Verifier::new_without_digest(&amp;key).map_err(&#124;_&#124; WriteErrorCode::SignerUnavailable)?<br/>crates/plugins/openssl-signer/src/key_store.rs:333"}
  B51["B51 propagate error"]
  E0 --> P3
  P3 -- "yes" --> B51
  P4{"verifier .verify_oneshot(&amp;signature.bytes(), message) .map_err(&#124;_&#124; WriteErrorCode::SignerUnavailable)?<br/>crates/plugins/openssl-signer/src/key_store.rs:334"}
  B52["B52 propagate error"]
  E0 --> P4
  P4 -- "yes" --> B52
  P5{"valid<br/>crates/plugins/openssl-signer/src/key_store.rs:337"}
  B53["B53 valid guard"]
  E0 --> P5
  P5 -- "yes" --> B53
  P6{"!(valid)<br/>crates/plugins/openssl-signer/src/key_store.rs:339"}
  B54["B54 fallback branch"]
  E0 --> P6
  P6 -- "yes" --> B54
```

```mermaid
flowchart TD
  E0(["openssl-signer::evaluate_version"])
  P1{"version_number &lt; MIN_OPENSSL_NUMBER<br/>crates/plugins/openssl-signer/src/task.rs:37"}
  B55["B55 version_number MIN_OPENSSL_NUMBER guard"]
  E0 --> P1
  P1 -- "yes" --> B55
```

```mermaid
flowchart TD
  E0(["openssl-signer::probe_with"])
  P1{"evaluate_version(version_number)?<br/>crates/plugins/openssl-signer/src/task.rs:47"}
  B56["B56 propagate error"]
  E0 --> P1
  P1 -- "yes" --> B56
  P2{"!ed25519_generation_ok<br/>crates/plugins/openssl-signer/src/task.rs:48"}
  B57["B57 ed25519_generation_ok guard"]
  E0 --> P2
  P2 -- "yes" --> B57
```

```mermaid
flowchart TD
  E0(["openssl-signer::probe_actual"])
  P1{"Ok(key)<br/>crates/plugins/openssl-signer/src/task.rs:60"}
  B58["B58 Ok arm"]
  E0 --> P1
  P1 -- "yes" --> B58
  P2{"Err(_)<br/>crates/plugins/openssl-signer/src/task.rs:67"}
  B59["B59 Err arm"]
  E0 --> P2
  P2 -- "yes" --> B59
```

```mermaid
flowchart TD
  E0(["openssl-signer::harden_process_actual"])
  P1{"result == 0<br/>crates/plugins/openssl-signer/src/task.rs:94"}
  B60["B60 result guard"]
  E0 --> P1
  P1 -- "yes" --> B60
  P2{"!(result == 0)<br/>crates/plugins/openssl-signer/src/task.rs:96"}
  B61["B61 fallback branch"]
  E0 --> P2
  P2 -- "yes" --> B61
```

<!-- branch-map: {"version":1,"mode":"c897f72d6afc143c7e8b762e","ignored":[],"rows":{"B01":["ba39f2dcb5ada2ad7e9a1f37","a8d42c6c64c7e970ec2afea6"],"B02":["efa62c2f6e7db62cb3423076","b5888149c333587e60a70555"],"B03":["ef4df8ee13ce9af7a4944fc8","2d2c92e0490f6e712c7e0af6"],"B04":["74d44983efc7c21335a7e9ba","be4c979cdf88e7f46d27c335"],"B05":["1027584a3b53fb3f5bfeebd1","eef794e2e647d90e11490b88"],"B06":["1027584a3b53fb3f5bfeebd1","720f2e03d0c763c5ea12f515"],"B07":["74d44983efc7c21335a7e9ba","8ee36a93aa30c82b430045ee"],"B08":["1027584a3b53fb3f5bfeebd1","640839ff30cc1f2e8541d8ab"],"B09":["74d44983efc7c21335a7e9ba","316dfc7e8c92a267a4022e71"],"B10":["1027584a3b53fb3f5bfeebd1","3f5e63c4daab19b3014436e9"],"B11":["b90012fdd3fe376b1412309b","4b8e69b6fd671d017119edc3"],"B12":["b90012fdd3fe376b1412309b","1f5887771c7202f309a517a1"],"B13":["c24fc1dddb44fb9d6ba13e0c","3d667ff8809d98f800b6a8f5"],"B14":["c24fc1dddb44fb9d6ba13e0c","cb453eab6b18dbd7709e8d9e"],"B15":["b90012fdd3fe376b1412309b","09da3b2710fd56c6cf48e44e"],"B16":["40917b9e95c99a3891e72ebf","05a89edc0c9221bf12a8fdb0"],"B17":["40917b9e95c99a3891e72ebf","96942b35e180798c94f3d87b"],"B18":["b90012fdd3fe376b1412309b","cc9a4be4e496be5f7be02c2f"],"B19":["40917b9e95c99a3891e72ebf","a678d9922d6cc173d60cb8bf"],"B20":["213a2c4866ea86197e1a0331","000df9cb66c369118c59690c"],"B21":["237d23f844674f3e0ebc8911","74d188c9e934f9d87a459aa6"],"B22":["213a2c4866ea86197e1a0331","5198c124e79e99c26a1a4f60"],"B23":["213a2c4866ea86197e1a0331","fe93898510e25ed073afb408"],"B24":["213a2c4866ea86197e1a0331","a95c2cb93f6c88b9bffdcc9e"],"B25":["213a2c4866ea86197e1a0331","fae5d0998cf81b0ea4d3955a"],"B26":["213a2c4866ea86197e1a0331","2e4f7a9cc427a7a9ddf502e5"],"B27":["213a2c4866ea86197e1a0331","5e7b7c7d4003dbe20b2df59c"],"B28":["213a2c4866ea86197e1a0331","22ee36de4f221896bf734afe"],"B29":["213a2c4866ea86197e1a0331","19133e3a4bc6f2968fd3b8a0"],"B30":["213a2c4866ea86197e1a0331","ccdf4134b4ef78d6cdaf3883"],"B31":["213a2c4866ea86197e1a0331","94d9c2603837ec2b435c4f01"],"B32":["213a2c4866ea86197e1a0331","5e1f73e391bb098803a75121"],"B33":["19721c627a0dbb94ec4b4922","e96a9dd27ae02051ef4bc197"],"B34":["19721c627a0dbb94ec4b4922","d436cbf9a414794441f54dde"],"B35":["56753c847cdf297067b64293","9f85252f50aaccb30c688179"],"B36":["31d3da39961f5f8569679d44","6deca8695a538598f718d5a3"],"B37":["5f97aede3812a58de70704b8","f34864986168f174795a0ceb"],"B38":["a4728158abff61665fcacfb5","df89390a2c0f565958939949"],"B39":["8e45db164b039be9d52490f9","2f3c645a55a81bd1f33f369d"],"B40":["8e45db164b039be9d52490f9","2b4e056b1b5866047d98f979"],"B41":["daae06d78c932de5f65c04f9","6088dddbad0128ef7f64be22"],"B42":["2535f35cf94c271f0534067a","0af6006bbe051d524d4a711d"],"B43":["2535f35cf94c271f0534067a","7353a52c932817ae53a5a3c7"],"B44":["2535f35cf94c271f0534067a","0cc10fcf45163aa9c86a9758"],"B45":["81422102e8b0421d019261f0","30403fd4da8d83b61ba5f92c"],"B46":["81422102e8b0421d019261f0","b19e5eaf5a99f93d940941cb"],"B47":["81422102e8b0421d019261f0","3d45c6c55efbe643c1469abc"],"B48":["c72b4d18094347edbd372960","76ea080bd0b562502a059ec9"],"B49":["5b62fc959c4e7f0d0077956f","dc9fa1d1447bff51da0e4e74"],"B50":["ffdbd3b74152d857f4bdef12","5d98878277a259abf07ac643"],"B51":["ffdbd3b74152d857f4bdef12","2c512b5e9fd1ab25afb50a23"],"B52":["ffdbd3b74152d857f4bdef12","4f21fce75c4b6e2d229f92ba"],"B53":["5b62fc959c4e7f0d0077956f","cfc2ac6cbec0323343b18630"],"B54":["b3ba2f6b113d3bdc85b5f1a6","37b9d393d4510438343f1dae"],"B55":["16b6bf79db44570a9f9e0f63","633ff12d938b476e8fdcecd3"],"B56":["d76585a79b05934994db12f3","da2620bd1afcd7bcc3533ff5"],"B57":["fc7c5de3f428397b35703793","49e6843fe3b381b10fd02c7b"],"B58":["51160a034b026792d07392bb","a05259fd7d9d570dfae6c0a2"],"B59":["51160a034b026792d07392bb","6d45c4100513b0d934b06c71"],"B60":["c2af0daa3fb9212ebe2fed34","53738fa779846e715c81c2a3"],"B61":["286f76abf099276497a86496","771fd40f46758cfd6891f227"]}} -->
<!-- generated: 3cbaca444ece0ea7c6f96d0691fc12ff3de83b0b @ 2026-12-26 -->
<!-- study:end -->
