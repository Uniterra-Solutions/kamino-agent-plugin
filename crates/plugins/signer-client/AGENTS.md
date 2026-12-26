# signer-client

`kamino-agent-plugin-signer-client` is the Unix sign socket protocol client: it speaks only the versioned, length-prefixed frame `GetIdentity`/`SignMessage`, and checks protocol/provider/network/public-key/request-id/digest association and error-code mapping; it contains no keys, passphrase, OpenSSL, key paths, or control protocol. Depends only on `kernel` and `data`.

## Entries and contracts

- Public: `SignerClient` (connect/`get_identity`/`sign_message`), `PrepareSignRequestTask`, `prepare_sign_request`, `DEFAULT_IO_TIMEOUT`; private protocol/client modules are unreachable outside via compile_fail verification.
- Failures map to fixed `WriteErrorCode` (`ContractViolation`, `SignerUnavailable`, `SignerIdentityMismatch`, `UnsupportedNetwork`, etc.); the client does not retry and does not read the control socket.
- Tables retain prepare request, frame I/O, identity/sign response validation, and error-mapping branches.

<!-- study:begin -->

## Branches

| id | branch | behaviour (observable) | trigger (citation) | site | example | notes |
| --- | --- | --- | --- | --- | --- | --- |
| `B01` | Transport arm | value matches `ClientFailure::Transport`; arm yields `WriteErrorCode::SignerUnavailable` | `ClientFailure::Transport` | `crates/plugins/signer-client/src/client.rs:37` | a value like `ClientFailure::Transport` | pure |
| `B02` | Protocol arm | value matches `ClientFailure::Protocol`; arm yields `WriteErrorCode::ContractViolation, } }` | `ClientFailure::Protocol` | `crates/plugins/signer-client/src/client.rs:38` | a value like `ClientFailure::Protocol` | pure |
| `B03` | UnsupportedSource arm | value matches `SafeErrorCode::UnsupportedSource`; arm yields `WriteErrorCode::UnsupportedNetwork` | `SafeErrorCode::UnsupportedSource` | `crates/plugins/signer-client/src/client.rs:58` | a value like `SafeErrorCode::UnsupportedSource` | pure |
| `B04` | default arm | value matches `_`; arm yields `WriteErrorCode::ContractViolation, }) }` | `_` | `crates/plugins/signer-client/src/client.rs:59` | a value like `_` | pure |
| `B05` | UnsupportedNetwork arm | value matches `WriteErrorCode::UnsupportedNetwork`; arm yields `SafeError::new( SafeErrorCode::UnsupportedSource, "only mainnet-beta is supported", )` | `WriteErrorCode::UnsupportedNetwork` | `crates/plugins/signer-client/src/client.rs:75` | a value like `WriteErrorCode::UnsupportedNetwork` | pure |
| `B06` | UnsupportedOperation arm | value matches `WriteErrorCode::InvalidAmount \| WriteErrorCode::AmountOutOfBounds \| WriteErrorCode::Unsup…`; arm yields `SafeError::new( SafeErrorCode::InvalidInput` | `WriteErrorCode::InvalidAmount         \| WriteErrorCode::AmountOutOfBounds         \| WriteErrorCode::UnsupportedOperation` | `crates/plugins/signer-client/src/client.rs:79` | a value like `WriteErrorCode::InvalidAmount \| WriteErrorCode::AmountOutOf…` | pure |
| `B07` | default arm | value matches `_`; arm yields `SafeError::new( SafeErrorCode::ContractViolation, "signer request could not be prepared", )` | `_` | `crates/plugins/signer-client/src/client.rs:85` | a value like `_` | pure |
| `B08` | task PrepareSignRequestContract guard | when `task != PrepareSignRequestContract::descriptor()` holds; caller receives `ProcessResult::Refused(SafeError::new( SafeErrorCode::ContractViolation, "unexpected prepare…` | `task != PrepareSignRequestContract::descriptor()` | `crates/plugins/signer-client/src/client.rs:109` | input with `task != PrepareSignRequestContract::descriptor()` true | impure ; partial: helper descriptor |
| `B09` | Ok arm | value matches `Ok(request)`; arm yields `ProcessResult::Completed(request)` | `Ok(request)` | `crates/plugins/signer-client/src/client.rs:117` | a value like `Ok(request)` | impure ; partial: external read context,request_id |
| `B10` | Err arm | value matches `Err(error)`; arm yields `ProcessResult::Refused(prepare_sign_request_error(error)), } } }` | `Err(error)` | `crates/plugins/signer-client/src/client.rs:118` | a value like `Err(error)` | impure ; partial: external read context,request_id |
| `B11` | timeout is_zero guard | when `timeout.is_zero()` holds; caller receives `Err(WriteErrorCode::ContractViolation)` | `timeout.is_zero()` | `crates/plugins/signer-client/src/client.rs:144` | input with `timeout.is_zero()` true | impure ; partial: helper is_zero |
| `B12` | propagate error | when `UnixStream::connect(self.config.socket_path().as_str()) .map_err(\|_\| WriteErrorCode::SignerUnavaila…` fails; the error from `UnixStream::connect(self.config.socket_path().as_str()) .ma…` is propagated | `UnixStream::connect(self.config.socket_path().as_str())             .map_err(\|_\| WriteErrorCode::SignerUnavailable)?` | `crates/plugins/signer-client/src/client.rs:155` | dependency returns Err for `UnixStream::connect(self.config.socket_path().as_str()) .map_err(\|_\| …` | impure ; partial: helper closure_expression |
| `B13` | propagate error | when `stream .set_read_timeout(Some(self.timeout)) .and_then(\|_\| stream.set_write_timeout(Some(self.timeo…` fails; the error from `stream .set_read_timeout(Some(self.timeout)) .and_then(\|_\| …` is propagated | `stream             .set_read_timeout(Some(self.timeout))             .and_then(\|_\| stream.set_write_timeout(Some(self.timeout)))             .map_err(\|_\| WriteErrorCode::SignerUnavailable)?` | `crates/plugins/signer-client/src/client.rs:157` | dependency returns Err for `stream .set_read_timeout(Some(self.timeout)) .and_then(\|_\| stream.set…` | impure ; partial: helper Some |
| `B14` | propagate error | when `self.connect()?` fails; the error from `self.connect()` is propagated | `self.connect()?` | `crates/plugins/signer-client/src/client.rs:165` | dependency returns Err for `self.connect()?` | impure ; partial: helper connect |
| `B15` | propagate error | when `write_frame( &mut stream, self.config.max_frame_bytes(), FRAME_VERSION, kind, body, ) .map_err(map_…` fails; the error from `write_frame( &mut stream, self.config.max_frame_bytes(), FR…` is propagated | `write_frame(             &mut stream,             self.config.max_frame_bytes(),             FRAME_VERSION,             kind,             body,         )         .map_err(map_failure)?` | `crates/plugins/signer-client/src/client.rs:166` | dependency returns Err for `write_frame( &mut stream, self.config.max_frame_bytes(), FRAME_VERSIO…` | impure ; partial: external read FRAME_VERSION,map_failure |
| `B16` | propagate error | when `read_frame(&mut stream, self.config.max_frame_bytes()).map_err(map_failure)?` fails; the error from `read_frame(&mut stream, self.config.max_frame_bytes()).map_…` is propagated | `read_frame(&mut stream, self.config.max_frame_bytes()).map_err(map_failure)?` | `crates/plugins/signer-client/src/client.rs:175` | dependency returns Err for `read_frame(&mut stream, self.config.max_frame_bytes()).map_err(map_fa…` | impure ; partial: external read map_failure |
| `B17` | frame version guard | when `frame.version != FRAME_VERSION` holds; caller receives `Err(WriteErrorCode::ContractViolation)` | `frame.version != FRAME_VERSION` | `crates/plugins/signer-client/src/client.rs:176` | input with `frame.version != FRAME_VERSION` true | impure ; partial: external read FRAME_VERSION |
| `B18` | propagate error | when `self.exchange(KIND_GET_IDENTITY, &[])?` fails; the error from `self.exchange(KIND_GET_IDENTITY, &[])` is propagated | `self.exchange(KIND_GET_IDENTITY, &[])?` | `crates/plugins/signer-client/src/client.rs:189` | dependency returns Err for `self.exchange(KIND_GET_IDENTITY, &[])?` | impure ; partial: external read KIND_GET_IDENTITY |
| `B19` | KIND IDENTITY arm | value matches `KIND_IDENTITY`; caller receives `Err(WriteErrorCode::ContractViolation)` | `KIND_IDENTITY` | `crates/plugins/signer-client/src/client.rs:191` | a value like `KIND_IDENTITY` | pure |
| `B20` | propagate error | when `serde_json::from_slice(&frame.body) .map_err(\|_\| WriteErrorCode::ContractViolation)?` fails; the error from `serde_json::from_slice(&frame.body) .map_err(\|_\| WriteError…` is propagated | `serde_json::from_slice(&frame.body)                     .map_err(\|_\| WriteErrorCode::ContractViolation)?` | `crates/plugins/signer-client/src/client.rs:192` | dependency returns Err for `serde_json::from_slice(&frame.body) .map_err(\|_\| WriteErrorCode::Cont…` | impure ; partial: helper closure_expression |
| `B21` | identity protocol_version guard | when `identity.protocol_version() != SIGNER_PROTOCOL_VERSION \|\| identity.scheme() != SignatureScheme::Ed2…` holds; caller receives `Err(WriteErrorCode::ContractViolation)` | `identity.protocol_version() != SIGNER_PROTOCOL_VERSION                     \|\| identity.scheme() != SignatureScheme::Ed25519                     \|\| !identity.network_supported().contains(&Network::MainnetBeta)` | `crates/plugins/signer-client/src/client.rs:194` | input with `identity.protocol_version() != SIGNER_PROTOCOL_VERSION \|\| i…` true | impure ; partial: external read SIGNER_PROTOCOL_VERSION |
| `B22` | KIND ERROR arm | value matches `KIND_ERROR`; arm yields `Err(Self::decode_error(&frame.body)?)` | `KIND_ERROR` | `crates/plugins/signer-client/src/client.rs:202` | a value like `KIND_ERROR` | pure |
| `B23` | propagate error | when `Self::decode_error(&frame.body)?` fails; the error from `Self::decode_error(&frame.body)` is propagated | `Self::decode_error(&frame.body)?` | `crates/plugins/signer-client/src/client.rs:202` | dependency returns Err for `Self::decode_error(&frame.body)?` | impure ; partial: helper decode_error |
| `B24` | default arm | value matches `_`; arm yields `Err(WriteErrorCode::ContractViolation), } }` | `_` | `crates/plugins/signer-client/src/client.rs:203` | a value like `_` | pure |
| `B25` | request network guard | when `request.network() != Network::MainnetBeta` holds; caller receives `Err(WriteErrorCode::UnsupportedNetwork)` | `request.network() != Network::MainnetBeta` | `crates/plugins/signer-client/src/client.rs:208` | input with `request.network() != Network::MainnetBeta` true | impure ; partial: helper network |
| `B26` | request request_id guard | when `request.request_id().0.is_empty() \|\| request.message_bytes().is_empty() \|\| request.message_bytes().…` holds; caller receives `Err(WriteErrorCode::ContractViolation)` | `request.request_id().0.is_empty()             \|\| request.message_bytes().is_empty()             \|\| request.message_bytes().len() > MAX_TRANSACTION_BYTES             \|\| request.context().is_empty()             \|\| request.context().len() > 256` | `crates/plugins/signer-client/src/client.rs:211` | input with `request.request_id().0.is_empty() \|\| request.message_bytes(…` true | impure ; partial: external read MAX_TRANSACTION_BYTES |
| `B27` | request message_digest guard | when `request.message_digest().bytes() != expected` holds; caller receives `Err(WriteErrorCode::ContractViolation)` | `request.message_digest().bytes() != expected` | `crates/plugins/signer-client/src/client.rs:222` | input with `request.message_digest().bytes() != expected` true | impure ; partial: helper bytes |
| `B28` | propagate error | when `Self::validate_request(request)?` fails; the error from `Self::validate_request(request)` is propagated | `Self::validate_request(request)?` | `crates/plugins/signer-client/src/client.rs:251` | dependency returns Err for `Self::validate_request(request)?` | impure ; partial: helper validate_request |
| `B29` | propagate error | when `encode_sign_request(request).map_err(map_failure)?` fails; the error from `encode_sign_request(request).map_err(map_failure)` is propagated | `encode_sign_request(request).map_err(map_failure)?` | `crates/plugins/signer-client/src/client.rs:252` | dependency returns Err for `encode_sign_request(request).map_err(map_failure)?` | impure ; partial: external read map_failure |
| `B30` | propagate error | when `self.exchange(KIND_SIGN_MESSAGE, &body)?` fails; the error from `self.exchange(KIND_SIGN_MESSAGE, &body)` is propagated | `self.exchange(KIND_SIGN_MESSAGE, &body)?` | `crates/plugins/signer-client/src/client.rs:253` | dependency returns Err for `self.exchange(KIND_SIGN_MESSAGE, &body)?` | impure ; partial: external read KIND_SIGN_MESSAGE |
| `B31` | KIND SIGNED arm | value matches `KIND_SIGNED`; caller receives `Err(WriteErrorCode::ContractViolation)` | `KIND_SIGNED` | `crates/plugins/signer-client/src/client.rs:255` | a value like `KIND_SIGNED` | pure |
| `B32` | propagate error | when `serde_json::from_slice(&frame.body) .map_err(\|_\| WriteErrorCode::ContractViolation)?` fails; the error from `serde_json::from_slice(&frame.body) .map_err(\|_\| WriteError…` is propagated | `serde_json::from_slice(&frame.body)                     .map_err(\|_\| WriteErrorCode::ContractViolation)?` | `crates/plugins/signer-client/src/client.rs:256` | dependency returns Err for `serde_json::from_slice(&frame.body) .map_err(\|_\| WriteErrorCode::Cont…` | impure ; partial: helper closure_expression |
| `B33` | signed request_id guard | when `signed.request_id() != request.request_id()` holds; caller receives `Err(WriteErrorCode::ContractViolation)` | `signed.request_id() != request.request_id()` | `crates/plugins/signer-client/src/client.rs:258` | input with `signed.request_id() != request.request_id()` true | impure ; partial: helper request_id |
| `B34` | expected expected_public_key guard | when `let Some(expected) = expected_public_key && signed.signer_public_key() != expected` holds; caller receives `Err(WriteErrorCode::SignerIdentityMismatch)` | `let Some(expected) = expected_public_key                     && signed.signer_public_key() != expected` | `crates/plugins/signer-client/src/client.rs:263` | input with `let Some(expected) = expected_public_key && signed.signer_p…` true | impure ; partial: external read expected |
| `B35` | KIND ERROR arm | value matches `KIND_ERROR`; arm yields `Err(Self::decode_error(&frame.body)?)` | `KIND_ERROR` | `crates/plugins/signer-client/src/client.rs:270` | a value like `KIND_ERROR` | pure |
| `B36` | propagate error | when `Self::decode_error(&frame.body)?` fails; the error from `Self::decode_error(&frame.body)` is propagated | `Self::decode_error(&frame.body)?` | `crates/plugins/signer-client/src/client.rs:270` | dependency returns Err for `Self::decode_error(&frame.body)?` | impure ; partial: helper decode_error |
| `B37` | default arm | value matches `_`; arm yields `Err(WriteErrorCode::ContractViolation), } } }` | `_` | `crates/plugins/signer-client/src/client.rs:271` | a value like `_` | pure |
| `B38` | propagate error | when `3usize .checked_add(body.len()) .ok_or(ClientFailure::Protocol)?` fails; the error from `3usize .checked_add(body.len()) .ok_or(ClientFailure::Proto…` is propagated | `3usize         .checked_add(body.len())         .ok_or(ClientFailure::Protocol)?` | `crates/plugins/signer-client/src/protocol.rs:64` | dependency returns Err for `3usize .checked_add(body.len()) .ok_or(ClientFailure::Protocol)?` | impure ; partial: helper ok_or |
| `B39` | payload_len max_frame_bytes guard | when `payload_len > max_frame_bytes as usize \|\| payload_len > u32::MAX as usize` holds; caller receives `Err(ClientFailure::Protocol)` | `payload_len > max_frame_bytes as usize \|\| payload_len > u32::MAX as usize` | `crates/plugins/signer-client/src/protocol.rs:67` | input with `payload_len > max_frame_bytes as usize \|\| payload_len > u32…` true | pure |
| `B40` | propagate error | when `writer .write_all(&(payload_len as u32).to_be_bytes()) .map_err(\|_\| ClientFailure::Transport)?` fails; the error from `writer .write_all(&(payload_len as u32).to_be_bytes()) .map…` is propagated | `writer         .write_all(&(payload_len as u32).to_be_bytes())         .map_err(\|_\| ClientFailure::Transport)?` | `crates/plugins/signer-client/src/protocol.rs:70` | dependency returns Err for `writer .write_all(&(payload_len as u32).to_be_bytes()) .map_err(\|_\| C…` | impure ; partial: helper closure_expression |
| `B41` | propagate error | when `reader .read_exact(&mut length_bytes) .map_err(\|_\| ClientFailure::Transport)?` fails; the error from `reader .read_exact(&mut length_bytes) .map_err(\|_\| ClientFa…` is propagated | `reader         .read_exact(&mut length_bytes)         .map_err(\|_\| ClientFailure::Transport)?` | `crates/plugins/signer-client/src/protocol.rs:86` | dependency returns Err for `reader .read_exact(&mut length_bytes) .map_err(\|_\| ClientFailure::Tra…` | impure ; partial: helper closure_expression |
| `B42` | payload_len max_frame_bytes guard | when `payload_len < 3 \|\| payload_len > max_frame_bytes` holds; caller receives `Err(ClientFailure::Protocol)` | `payload_len < 3 \|\| payload_len > max_frame_bytes` | `crates/plugins/signer-client/src/protocol.rs:90` | input with `payload_len < 3 \|\| payload_len > max_frame_bytes` true | pure |
| `B43` | propagate error | when `reader .read_exact(&mut payload) .map_err(\|_\| ClientFailure::Transport)?` fails; the error from `reader .read_exact(&mut payload) .map_err(\|_\| ClientFailure…` is propagated | `reader         .read_exact(&mut payload)         .map_err(\|_\| ClientFailure::Transport)?` | `crates/plugins/signer-client/src/protocol.rs:94` | dependency returns Err for `reader .read_exact(&mut payload) .map_err(\|_\| ClientFailure::Transpor…` | impure ; partial: helper closure_expression |

## Selection paths

```mermaid
flowchart TD
  E0(["signer-client::map_failure"])
  P1{"ClientFailure::Transport<br/>crates/plugins/signer-client/src/client.rs:37"}
  B01["B01 Transport arm"]
  E0 --> P1
  P1 -- "yes" --> B01
  P2{"ClientFailure::Protocol<br/>crates/plugins/signer-client/src/client.rs:38"}
  B02["B02 Protocol arm"]
  E0 --> P2
  P2 -- "yes" --> B02
```

```mermaid
flowchart TD
  E0(["signer-client::&lt;closure&gt;"])
  P1{"SafeErrorCode::UnsupportedSource<br/>crates/plugins/signer-client/src/client.rs:58"}
  B03["B03 UnsupportedSource arm"]
  E0 --> P1
  P1 -- "yes" --> B03
  P2{"_<br/>crates/plugins/signer-client/src/client.rs:59"}
  B04["B04 default arm"]
  E0 --> P2
  P2 -- "yes" --> B04
```

```mermaid
flowchart TD
  E0(["signer-client::prepare_sign_request_error"])
  P1{"WriteErrorCode::UnsupportedNetwork<br/>crates/plugins/signer-client/src/client.rs:75"}
  B05["B05 UnsupportedNetwork arm"]
  E0 --> P1
  P1 -- "yes" --> B05
  P2{"WriteErrorCode::InvalidAmount &#124; WriteErrorCode::AmountOutOfBounds &#124; WriteErrorCode::UnsupportedOperation<br/>crates/plugins/signer-client/src/client.rs:79"}
  B06["B06 UnsupportedOperation arm"]
  E0 --> P2
  P2 -- "yes" --> B06
  P3{"_<br/>crates/plugins/signer-client/src/client.rs:85"}
  B07["B07 default arm"]
  E0 --> P3
  P3 -- "yes" --> B07
```

```mermaid
flowchart TD
  E0(["signer-client::prepare_sign_request"])
  P1{"task != PrepareSignRequestContract::descriptor()<br/>crates/plugins/signer-client/src/client.rs:109"}
  B08["B08 task PrepareSignRequestContract guard"]
  E0 --> P1
  P1 -- "yes" --> B08
  P2{"Ok(request)<br/>crates/plugins/signer-client/src/client.rs:117"}
  B09["B09 Ok arm"]
  E0 --> P2
  P2 -- "yes" --> B09
  P3{"Err(error)<br/>crates/plugins/signer-client/src/client.rs:118"}
  B10["B10 Err arm"]
  E0 --> P3
  P3 -- "yes" --> B10
```

```mermaid
flowchart TD
  E0(["signer-client::with_timeout"])
  P1{"timeout.is_zero()<br/>crates/plugins/signer-client/src/client.rs:144"}
  B11["B11 timeout is_zero guard"]
  E0 --> P1
  P1 -- "yes" --> B11
```

```mermaid
flowchart TD
  E0(["signer-client::connect"])
  P1{"UnixStream::connect(self.config.socket_path().as_str()) .map_err(&#124;_&#124; WriteErrorCode::SignerUnavailable)?<br/>crates/plugins/signer-client/src/client.rs:155"}
  B12["B12 propagate error"]
  E0 --> P1
  P1 -- "yes" --> B12
  P2{"stream .set_read_timeout(Some(self.timeout)) .and_then(&#124;_&#124; stream.set_write_timeout(Some(self.timeout))) .map_err(&#124;_&#124; WriteErrorCode::SignerUnavailable)?<br/>crates/plugins/signer-client/src/client.rs:157"}
  B13["B13 propagate error"]
  E0 --> P2
  P2 -- "yes" --> B13
```

```mermaid
flowchart TD
  E0(["signer-client::exchange"])
  P1{"self.connect()?<br/>crates/plugins/signer-client/src/client.rs:165"}
  B14["B14 propagate error"]
  E0 --> P1
  P1 -- "yes" --> B14
  P2{"write_frame( &amp;mut stream, self.config.max_frame_bytes(), FRAME_VERSION, kind, body, ) .map_err(map_failure)?<br/>crates/plugins/signer-client/src/client.rs:166"}
  B15["B15 propagate error"]
  E0 --> P2
  P2 -- "yes" --> B15
  P3{"read_frame(&amp;mut stream, self.config.max_frame_bytes()).map_err(map_failure)?<br/>crates/plugins/signer-client/src/client.rs:175"}
  B16["B16 propagate error"]
  E0 --> P3
  P3 -- "yes" --> B16
  P4{"frame.version != FRAME_VERSION<br/>crates/plugins/signer-client/src/client.rs:176"}
  B17["B17 frame version guard"]
  E0 --> P4
  P4 -- "yes" --> B17
```

```mermaid
flowchart TD
  E0(["signer-client::get_identity"])
  P1{"self.exchange(KIND_GET_IDENTITY, &amp;&#91;&#93;)?<br/>crates/plugins/signer-client/src/client.rs:189"}
  B18["B18 propagate error"]
  E0 --> P1
  P1 -- "yes" --> B18
  P2{"KIND_IDENTITY<br/>crates/plugins/signer-client/src/client.rs:191"}
  B19["B19 KIND IDENTITY arm"]
  E0 --> P2
  P2 -- "yes" --> B19
  P3{"serde_json::from_slice(&amp;frame.body) .map_err(&#124;_&#124; WriteErrorCode::ContractViolation)?<br/>crates/plugins/signer-client/src/client.rs:192"}
  B20["B20 propagate error"]
  E0 --> P3
  P3 -- "yes" --> B20
  P4{"identity.protocol_version() != SIGNER_PROTOCOL_VERSION &#124;&#124; identity.scheme() != SignatureScheme::Ed25519 &#124;&#124; !identity.network_supported().contains(&amp;Network::MainnetBeta)<br/>crates/plugins/signer-client/src/client.rs:194"}
  B21["B21 identity protocol_version guard"]
  E0 --> P4
  P4 -- "yes" --> B21
  P5{"KIND_ERROR<br/>crates/plugins/signer-client/src/client.rs:202"}
  B22["B22 KIND ERROR arm"]
  E0 --> P5
  P5 -- "yes" --> B22
  P6{"Self::decode_error(&amp;frame.body)?<br/>crates/plugins/signer-client/src/client.rs:202"}
  B23["B23 propagate error"]
  E0 --> P6
  P6 -- "yes" --> B23
  P7{"_<br/>crates/plugins/signer-client/src/client.rs:203"}
  B24["B24 default arm"]
  E0 --> P7
  P7 -- "yes" --> B24
```

```mermaid
flowchart TD
  E0(["signer-client::validate_request"])
  P1{"request.network() != Network::MainnetBeta<br/>crates/plugins/signer-client/src/client.rs:208"}
  B25["B25 request network guard"]
  E0 --> P1
  P1 -- "yes" --> B25
  P2{"request.request_id().0.is_empty() &#124;&#124; request.message_bytes().is_empty() &#124;&#124; request.message_bytes().len() &gt; MAX_TRANSACTION_BYTES &#124;&#124; request.context().is_empty() &#124;&#124; request.context().len() &gt; 256<br/>crates/plugins/signer-client/src/client.rs:211"}
  B26["B26 request request_id guard"]
  E0 --> P2
  P2 -- "yes" --> B26
  P3{"request.message_digest().bytes() != expected<br/>crates/plugins/signer-client/src/client.rs:222"}
  B27["B27 request message_digest guard"]
  E0 --> P3
  P3 -- "yes" --> B27
```

```mermaid
flowchart TD
  E0(["signer-client::sign_message_inner"])
  P1{"Self::validate_request(request)?<br/>crates/plugins/signer-client/src/client.rs:251"}
  B28["B28 propagate error"]
  E0 --> P1
  P1 -- "yes" --> B28
  P2{"encode_sign_request(request).map_err(map_failure)?<br/>crates/plugins/signer-client/src/client.rs:252"}
  B29["B29 propagate error"]
  E0 --> P2
  P2 -- "yes" --> B29
  P3{"self.exchange(KIND_SIGN_MESSAGE, &amp;body)?<br/>crates/plugins/signer-client/src/client.rs:253"}
  B30["B30 propagate error"]
  E0 --> P3
  P3 -- "yes" --> B30
  P4{"KIND_SIGNED<br/>crates/plugins/signer-client/src/client.rs:255"}
  B31["B31 KIND SIGNED arm"]
  E0 --> P4
  P4 -- "yes" --> B31
  P5{"serde_json::from_slice(&amp;frame.body) .map_err(&#124;_&#124; WriteErrorCode::ContractViolation)?<br/>crates/plugins/signer-client/src/client.rs:256"}
  B32["B32 propagate error"]
  E0 --> P5
  P5 -- "yes" --> B32
  P6{"signed.request_id() != request.request_id()<br/>crates/plugins/signer-client/src/client.rs:258"}
  B33["B33 signed request_id guard"]
  E0 --> P6
  P6 -- "yes" --> B33
  P7{"let Some(expected) = expected_public_key &amp;&amp; signed.signer_public_key() != expected<br/>crates/plugins/signer-client/src/client.rs:263"}
  B34["B34 expected expected_public_key guard"]
  E0 --> P7
  P7 -- "yes" --> B34
  P8{"KIND_ERROR<br/>crates/plugins/signer-client/src/client.rs:270"}
  B35["B35 KIND ERROR arm"]
  E0 --> P8
  P8 -- "yes" --> B35
  P9{"Self::decode_error(&amp;frame.body)?<br/>crates/plugins/signer-client/src/client.rs:270"}
  B36["B36 propagate error"]
  E0 --> P9
  P9 -- "yes" --> B36
  P10{"_<br/>crates/plugins/signer-client/src/client.rs:271"}
  B37["B37 default arm"]
  E0 --> P10
  P10 -- "yes" --> B37
```

```mermaid
flowchart TD
  E0(["signer-client::write_frame"])
  P1{"3usize .checked_add(body.len()) .ok_or(ClientFailure::Protocol)?<br/>crates/plugins/signer-client/src/protocol.rs:64"}
  B38["B38 propagate error"]
  E0 --> P1
  P1 -- "yes" --> B38
  P2{"payload_len &gt; max_frame_bytes as usize &#124;&#124; payload_len &gt; u32::MAX as usize<br/>crates/plugins/signer-client/src/protocol.rs:67"}
  B39["B39 payload_len max_frame_bytes guard"]
  E0 --> P2
  P2 -- "yes" --> B39
  P3{"writer .write_all(&amp;(payload_len as u32).to_be_bytes()) .map_err(&#124;_&#124; ClientFailure::Transport)?<br/>crates/plugins/signer-client/src/protocol.rs:70"}
  B40["B40 propagate error"]
  E0 --> P3
  P3 -- "yes" --> B40
```

```mermaid
flowchart TD
  E0(["signer-client::read_frame"])
  P1{"reader .read_exact(&amp;mut length_bytes) .map_err(&#124;_&#124; ClientFailure::Transport)?<br/>crates/plugins/signer-client/src/protocol.rs:86"}
  B41["B41 propagate error"]
  E0 --> P1
  P1 -- "yes" --> B41
  P2{"payload_len &lt; 3 &#124;&#124; payload_len &gt; max_frame_bytes<br/>crates/plugins/signer-client/src/protocol.rs:90"}
  B42["B42 payload_len max_frame_bytes guard"]
  E0 --> P2
  P2 -- "yes" --> B42
  P3{"reader .read_exact(&amp;mut payload) .map_err(&#124;_&#124; ClientFailure::Transport)?<br/>crates/plugins/signer-client/src/protocol.rs:94"}
  B43["B43 propagate error"]
  E0 --> P3
  P3 -- "yes" --> B43
```

<!-- branch-map: {"version":1,"mode":"8a86c5709969fae4aa7761e2","ignored":[],"rows":{"B01":["3c0ada3353c5dc9299eefdee","2d33e6a747d0517d807a6da9"],"B02":["3c0ada3353c5dc9299eefdee","7eeb2e33b91c070ddda2198d"],"B03":["8c36985187af5e9c379f133a","88c2d4d2a5902dfddd5ad30b"],"B04":["8c36985187af5e9c379f133a","72e2bde9a4c14d60d191a50c"],"B05":["8405b1e141e95944a1c0d279","1d62f88a6110e30b6ae3fb0a"],"B06":["8405b1e141e95944a1c0d279","214439e6480ed272459eb815"],"B07":["8405b1e141e95944a1c0d279","f3040c82b055a415ffc1997c"],"B08":["df759bd23ae2b784aa252c7f","e1c6ea6e00467839582c24a6"],"B09":["5039849b8015e38058324768","6a6e5aa72cd5a85411bfb3e6"],"B10":["5039849b8015e38058324768","d21e7d6a90e3ef24f587bcfa"],"B11":["3fdf9e8e2b53d5ba4b6373b5","dbc8083b2008f9afb674d3d7"],"B12":["9d9d0bf435f00ed6724d1213","3248461d52980ff46ab49687"],"B13":["9d9d0bf435f00ed6724d1213","90932fbae30036e67ecfe780"],"B14":["598c2fda3b359bd9ecc022da","38dee8edfe7c9c53c73a0b77"],"B15":["598c2fda3b359bd9ecc022da","0f6d5e3e1172a2b1a6543b9d"],"B16":["598c2fda3b359bd9ecc022da","41afd46b09cba72ec6af16d2"],"B17":["06774e24ea07f1f3dd04b0e4","809d0cc2515ffed4b17c9fd8"],"B18":["d50b33c790b8a047bfc39e2b","3f5bd81c18444c2b4636a043"],"B19":["abd37eb3410abea228ae2bbe","4fe959d08245e9f84e2193e1"],"B20":["d50b33c790b8a047bfc39e2b","e82f860be96fadeecf91c0ae"],"B21":["263956fa74f670a04f4ba6cb","85b5bc133df03e55afbd2c74"],"B22":["abd37eb3410abea228ae2bbe","fd4d9f752f6069ab1ca82fa8"],"B23":["d50b33c790b8a047bfc39e2b","816fc1984fcba8dd17c6598c"],"B24":["abd37eb3410abea228ae2bbe","917c32e702bf04d6c800dc69"],"B25":["629399dbcd4ae92a43f46410","abb987b078f8792391b96560"],"B26":["629399dbcd4ae92a43f46410","e51650bc7f028f3ee9925206"],"B27":["629399dbcd4ae92a43f46410","5128588d0a1b576d653a8f77"],"B28":["0226a48394d25a06ded02058","6ee6f4ea91bbf09ec316d8ed"],"B29":["0226a48394d25a06ded02058","3cd09fcdae6c9ae182918ca6"],"B30":["0226a48394d25a06ded02058","40c44cb82ee4d138d79258f3"],"B31":["afcaf0482732a5824e4ad39b","58fa394fc88c20640246a1a0"],"B32":["0226a48394d25a06ded02058","d5671a1903df9100bbfb441e"],"B33":["0f1fef663ac24c5c56bd0ccc","3c30ea90ce732472ce1207a5"],"B34":["0f1fef663ac24c5c56bd0ccc","c8c53aa7d3791260da20bda2"],"B35":["afcaf0482732a5824e4ad39b","f8c853289936ba4ae3e7856e"],"B36":["0226a48394d25a06ded02058","816fc1984fcba8dd17c6598c"],"B37":["afcaf0482732a5824e4ad39b","d35ab2d4551cf46044bd367f"],"B38":["9551e864cfd903b5de543445","7991c7c2c38a68dbe132e794"],"B39":["942a62b9b97c12e4be3f62ef","919acc69d549816aca0901d3"],"B40":["9551e864cfd903b5de543445","4b8c12b5866b2e85e8531bd3"],"B41":["7d05e39b23e29b4ac895ebc9","eccb2aa83d8c48f1a74aefaa"],"B42":["0aeda3dc55e1de5f3afbac59","d661abbbab10adb82686e240"],"B43":["7d05e39b23e29b4ac895ebc9","b31f79915c76682a515479e7"]}} -->
<!-- generated: 3cbaca444ece0ea7c6f96d0691fc12ff3de83b0b @ 2026-12-26 -->
<!-- study:end -->
