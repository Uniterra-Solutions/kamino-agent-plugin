# Signer Host operation (`uniclaviger-signer`)

`uniclaviger-signer` is an independent binary (package `uniclaviger-host-signer`) that does not depend on the CLI Host. It provides only four subcommands and formally depends on `uniclaviger-signer-client` for the control-free v1/v2 sign frame codec (sign payload decode/encode only through its operations; control protocol framing and slot tags stay local to Signer Host):

- `serve`: start the Signer Host, create the sign socket / control socket, initially `Locked` for every configured slot.
- `unlock`: read the passphrase from `/dev/tty` (with echo disabled) or an inherited numeric fd, and send one `Unlock` over the control socket for the selected slot (`--slot solana_ed25519|evm_ecdsa`; omitted keeps legacy Solana-only behavior).
- `lock`: explicitly lock the selected slot through the control socket and clear its cache (omitted slot locks the legacy Solana slot only).
- `status`: query whether the selected slot is `locked` or `unlocked`; with `--slot` it prints one JSON public slot identity (slot, scheme, capability, chains, public identity, unlock state) with no secrets.

## Wiring to the CLI position-management execution flow

- Mainnet may explicitly send for real with `--execute --confirm-digest <64 hex>`; **the default and `--simulate-only` only simulate, do not sign, do not send, and do not parse or open the signer socket (even if `--signer-socket` or `UNICLAVIGER_SIGNER_SOCKET` is set)**. The legacy TTY confirmation and single `--confirm-digest` flow is invalid (old digest invalid). `borrow` allows a first borrow of a new reserve on an existing collateralized obligation; `repay` supports only a fixed cap, not `repay --all` (`repay --all` is unsupported).
- **Nonce and handle boundary**: the CLI Host runtime is the only transaction/preview nonce provider; Signer Host constructs no transaction nonce or sequence and signs only the exact validated request bytes/digest sent over the sign socket. One-time event-account handles are issued only by the Signer Host runtime helper (`RuntimeHandles` in `host_internal.rs`) through the closed openssl-signer `GenerateHandleTask` operation: parsing and collision rejection happen at the original point after closed `GenerateEventKeyTask` key generation, failure still drops the freshly generated key before returning unavailable, restart forgets all old handles, and the handle never contains secret material.
- **Socket precedence and separation**: in execute mode `--signer-socket` takes precedence over `UNICLAVIGER_SIGNER_SOCKET`; the path must be absolute, length ≤107, with no whitespace/NUL. The CLI connects only to the sign socket (`GetIdentity` / `SignMessage`), **not to the control socket** (`Unlock` / `Lock` / `Status` are used only by `uniclaviger-signer` subcommands); the sign socket and control socket must not be the same path.
- **Re-validation before execution**: `uniclaviger` first loads the local preview record (`position-previews/v2/<digest>.json`, directory 0700, file 0600, inter-process lock and CAS) and checks the original digest, payload bytes, status `Available`, not expired and no clock regression (TTL fixed at 300000 ms = 300 seconds, `expiresAt = issuedAt + 300000 ms`, expires at exactly 300 seconds, reruns do not reset the TTL), re-scans and rebuilds the plan, re-estimates fees and rent with a new blockhash, and **re-simulates on every execute** before calling the sign socket.
- **Identity and signing**: `GetIdentity` must return protocol v1, `provider=openssl`, `network_supported` containing `mainnet-beta`, `state=unlocked`, and an Ed25519 public key equal to the wallet; after a successful CAS claim, call `SignMessage` exactly once with the exact unsigned message bytes from the last simulation (≤1,232 bytes, excluding the placeholder signature) and its SHA-256 digest. The CLI verifies the signature strictly locally and checks the public key, then freezes the signed bytes and sends `sendTransaction` once (`skipPreflight=false`, `preflightCommitment=confirmed`, `maxRetries=0`), allowing at most two explicit resends of the same frozen bytes; never re-sign, switch transactions, or use another blockhash.
- **Result lookup and privacy**: after sending, call `getSignatureStatuses` (`searchTransactionHistory: true`) with the local signature; **only `confirmed` or `finalized` with `err=null` counts as `confirmed` (exit 0)**; `processed` is never treated as filled; an explicit on-chain error is `failed` (`submitted=true`); explicit pre-send rejection is `rejected` (`submitted=false`, no signature); timeout, contradiction, not-found, or exhaustion is `unknown` (`submitted=null`, local signature retained), query the same signature before deciding, never automatically re-sign. Timestamp regression (backward time) is rejected. The default RPC is the public mainnet endpoint `https://api.mainnet-beta.solana.com` (`--rpc-url` > `UNICLAVIGER_RPC_URL` > default, first non-blank invalid does not fall back), and simulation-only also sends the public wallet address and transaction intent to that RPC; Portfolio/Metrics URLs are query-only. Full CLI usage and `tx-output/v2` / `tx-preview/v1` migration are in the [CLI reference](../cli.md); the public security model is in [security.md](../security.md).

## Bridge wiring and slot selection

- Bridge simulation/read-only commands never open a signer. Execute-mode bridge writes (`approve`, `burn`, `receive`) connect only to the local Unix sign socket and resolve `--signer-socket`/`UNICLAVIGER_SIGNER_SOCKET` exactly as position execution does; the CLI never reads keys/passphrases or touches the control socket.
- Solana-source bridge writes use the `solana_ed25519` slot for the owner signature; Solana CCTP burn additionally allocates through the single `AllocateEventTask` operation, signs through the single `SignEventTask` operation and retires the ephemeral event-account capability in Signer Host memory as described above. EVM-source or EVM-destination writes use the `evm_ecdsa` slot over Ethereum Mainnet or Arbitrum One. Unlocking one slot never authorizes the other; wrong slot/scheme/chain/expected identity/locked/offline/denied signing fails closed without using another account.
- Operators unlock each slot separately (`uniclaviger-signer unlock --control-socket ... --slot solana_ed25519` or `--slot evm_ecdsa`) and may check public status with `status --slot ...`. The optional macOS Keychain helper still feeds only the legacy slot-less `unlock --passphrase-fd` invocation (Solana slot only); it has no `--slot` option and does not unlock the EVM slot. EVM slot unlock uses the same `/dev/tty` or inherited-fd passphrase policy and does not add a Keychain provider inside the signer binary.

## Starting the Signer Host (`serve`)

```sh
uniclaviger-signer serve \
  --socket "$HOME/.uniclaviger-signer/sign.sock" \
  --control-socket "$HOME/.uniclaviger-signer/control.sock" \
  --key "$HOME/.uniclaviger-signer/key.pem" \
  --public-key <base58-public-key> \
  [--evm-key "$HOME/.uniclaviger-signer/evm-key.pem" \
   --evm-public-key <0x-uncompressed-public-key> \
   --evm-address <0x-address>] \
  --idle-timeout 300
```

Required parameters: `--socket`, `--control-socket`, `--key` (absolute path), `--public-key` (canonical Base58 32-byte Ed25519 public key). The optional EVM ECDSA slot is enabled only when all three of `--evm-key` (absolute path distinct from `--key`), `--evm-public-key` (64-byte uncompressed secp256k1 public key coordinates as lowercase `0x` hex), and `--evm-address` (20-byte lowercase `0x` Ethereum address) are supplied; supplying only some fails closed. The two socket paths must not be the same; paths must be absolute, length ≤107, with no whitespace/NUL. Omitting the EVM parameters starts the legacy single-key configuration as one Solana Ed25519 slot; old v1 requests remain Solana-only.

Optional parameters and defaults/ranges:

| Parameter | Default | Allowed range / notes |
| --- | --- | --- |
| `--idle-timeout <secs>` | `300` | `1..=86400` seconds; 0 or infinite disabling is not allowed |
| `--provider openssl\|hardware` | `openssl` | `hardware` is reserved by protocol and fails closed immediately (`HardwareSignerUnavailable`) |
| `--openssl-path <path>` | unset | Configuration record and non-empty/NUL check only; this release executes no OpenSSL CLI subprocess, and actual decryption/signing uses the in-process linked OpenSSL EVP library |
| `--max-frame-bytes <n>` | `65536` | `128..=1048576`; used for sign socket frames (control frames have a fixed 4096 limit) |
| `--max-unlock-attempts <n>` | `5` | `1..=100` |
| `--cooldown-secs <n>` | `30` | `1..=3600` |
| `--socket-timeout-secs <n>` | `5` | `1..=60`; socket read/write timeout |

Startup flow (owned by the closed `serve_flow`/`SignerServeSession` operation machine with its reverse-order `ServiceResourceStack`):

1. Validate configuration, then harden the process by setting `RLIMIT_CORE=0`, then install SIGINT/SIGTERM handlers.
2. Confirm the parent directory of both sockets is owner-only 0700 (create with 0700 if absent; if present but a symlink / not a directory / wrong owner / any group or other bit, always `KeyPermissionRejected`).
3. Probe the OpenSSL capability (minimum OpenSSL 1.1.1 with Ed25519 available; otherwise `OpenSslUnsupported`), then inspect key file metadata for each configured slot without reading content or decrypting: owner / 0600 / regular / not symlink; both key paths must be absolute and distinct. When the EVM slot is configured, `secp256k1` key generation/sign/verify capability is also required; missing secp256k1 fails the EVM slot closed while legacy Ed25519 behavior is unchanged. Key content is not read until `unlock` for that slot.
4. Bind the sign socket and then the control socket when their paths do not exist, set permissions to 0600 and confirm they are sockets with no group/other bits. Each created endpoint is registered on the resource stack in initialization order and released in reverse order on any failure before serving (a control-socket bind failure removes the already-bound sign socket).
5. Print `uniclaviger-signer ready`; initial state is `Locked` for every slot. Legacy v1 `GetIdentity` while locked still returns the configured Solana public key, `provider=openssl`, `network_supported=[mainnet-beta]`, and `state=locked`, and v1 `SignMessage` returns `SignerLocked`; v2 `GetIdentity`/slot status reports only public per-slot identity, scheme, chains, capability summary, and lock state.
6. On SIGTERM/SIGINT, first lock every slot and wipe any unspent ephemeral event-account keys (`ProcessEnd`), flush audit, release both sockets in reverse order through the resource stack, and exit successfully.

## Unlock, lock, and status (`unlock` / `lock` / `status`)

```sh
# Interactive TTY: open /dev/tty, disable echo, read one passphrase line (not via argv/env/file)
uniclaviger-signer unlock --control-socket "$HOME/.uniclaviger-signer/control.sock"

# Read one passphrase line from a numeric fd inherited from the caller (--passphrase-fd is only the fd number)
uniclaviger-signer unlock --control-socket "$HOME/.uniclaviger-signer/control.sock" --passphrase-fd 3

uniclaviger-signer lock --control-socket "$HOME/.uniclaviger-signer/control.sock"
uniclaviger-signer status --control-socket "$HOME/.uniclaviger-signer/control.sock"
```

- Successful `unlock` prints `unlocked` to stdout; `lock` prints `locked`; `status` prints `locked` or `unlocked` for legacy slot-less control, and `--slot solana_ed25519|evm_ecdsa` selects the v2 slot-tagged control frame. Slot status prints one JSON object with public `slot`, `scheme`, `capability`, `chains`, `public_identity`, and `unlock_state` only. On failure stderr prints only a fixed error code and exits with a non-zero status.
- **Does not accept** `--passphrase <string>`, `--key`, environment variables, or file paths for the passphrase; unknown arguments are rejected with `ContractViolation` and never echo input. Missing slots are never guessed or synthesized: unlocking/locking/status on an unconfigured slot fails with `UnsupportedCapability`/`ContractViolation` without touching the other slot. Unlocking one slot never grants the other slot's capability; each slot has separate unlock state, idle timeout, failure counter, cooldown, and audit.
- When reading from an fd, read byte by byte until newline or EOF, up to 1,024 bytes, stripping trailing CR/LF; blank/overlong/containing-NUL input is rejected.
- When reading from `/dev/tty`, disable echo, write the `Passphrase: ` prompt, and restore the original termios after reading; on non-macOS/Linux or no TTY it fails closed (`UnlockFailed`).
- The unlock client keeps the passphrase in a zeroizing buffer and immediately zeroizes after sending over the control socket; frame bodies are also held in `Zeroizing` buffers and cleared at both ends.

## Automated unlock on macOS (optional Keychain helper)

For narrowly scoped, owner-authorized unattended automation, the repository includes an optional macOS-only helper at `skills/uniclaviger-signer/scripts/keychain-unlock.py`. It is an operator utility outside the `uniclaviger` CLI and `uniclaviger-signer` binaries. The signer binary still has no Keychain provider integration, still requires an explicit `unlock`, and does not accept the passphrase through argv, environment, or a file. The helper only retrieves the passphrase from a fixed macOS Keychain generic password item and passes it to `uniclaviger-signer unlock` over an anonymous pipe inherited as a numeric file descriptor.

Fixed Keychain identifiers (the helper does not accept overrides): service `uniclaviger-signer-unlock`, account `signer-key-passphrase`.

One-time owner setup in the owner's interactive Terminal:

```sh
security add-generic-password \
  -s uniclaviger-signer-unlock \
  -a signer-key-passphrase \
  -w
```

- `-w` is last so `security` prompts for the passphrase instead of accepting it in argv or shell history. Never pass the value after `-w`, use `-p`, put it in an environment variable, temporary file, repository file, log, or chat message.
- By default the application that creates the item (`/usr/bin/security`) is trusted; you may explicitly add `-T /usr/bin/security` to list the trusted application path. Never use `-A` (unrestricted application access). The owner can verify access once interactively without printing the value:

  ```sh
  security find-generic-password \
    -s uniclaviger-signer-unlock \
    -a signer-key-passphrase \
    -w >/dev/null
  ```

- macOS may show a GUI Keychain prompt on first access from an automation context, and the login keychain must be unlocked. Approve access once in the owner's interactive session if required; automation cannot answer a prompt and fails closed on timeout. A locked login keychain, SSH/headless session without the GUI keychain, or ACL denial also fails closed. Unlock the login keychain interactively when needed; do not script `security unlock-keychain` with a password in argv/environment, write the passphrase to a file, argv, or environment variable, or weaken the ACL with `-A`.
- To rotate or remove the item, delete it and add it again without placing the passphrase in the command:

  ```sh
  security delete-generic-password -s uniclaviger-signer-unlock -a signer-key-passphrase
  security add-generic-password -s uniclaviger-signer-unlock -a signer-key-passphrase -w
  ```

Automation call (only the helper and control socket path are needed; no passphrase is needed in the Orca prompt):

```sh
python3 "$HOME/.agents/skills/uniclaviger-signer/scripts/keychain-unlock.py" \
  --control-socket "$HOME/.uniclaviger-signer/control.sock"
```

Optional flags: `--signer-bin <absolute-path>` when `uniclaviger-signer` is not on a trusted `PATH`, and `--timeout-secs <1..=60>` (default `15`) bounding the whole helper run across both the Keychain read and signer unlock phases. The helper resolves `security` and (unless `--signer-bin` is given) `uniclaviger-signer` from `PATH`; run with a trusted `PATH` and do not place untrusted directories ahead of `/usr/bin`.

Helper behaviour and fail-closed rules:

1. Validate the control socket path (absolute, ≤107 bytes, no whitespace/NUL, existing Unix socket) before invoking `security`. If it is missing or invalid, exit non-zero without reading Keychain or touching the signer.
2. Run `security find-generic-password -s uniclaviger-signer-unlock -a signer-key-passphrase -w` exactly once with stdin null, stderr discarded, and a bounded timeout. Keep stdout in memory, strip one trailing newline, and reject empty, over-1,024-byte, NUL-containing, or line-break-containing values.
3. Create an anonymous pipe, spawn `uniclaviger-signer unlock --control-socket <path> --passphrase-fd <pipe-read-fd>` with only the numeric read fd inherited, write the passphrase plus one newline, and close the write end. The passphrase never appears in argv, environment variables, temporary files, stdout, or stderr. Best-effort buffer wiping is applied; the helper sets `RLIMIT_CORE=0` on itself and its children when supported.
4. Accept only exit code 0 with exact stdout `unlocked\n`; the helper prints `unlocked` itself and never relays raw `security` or signer output. On success it leaves the signer unlocked until normal lock, idle timeout, process end, or key-file change.
5. On any failure print only a fixed `keychain-unlock: <token>` to stderr and exit non-zero. It never retries, never calls `lock`, and never clears signer lock state; a failed signer unlock still counts toward the signer's failure limit/cooldown. Tokens: `invalid_arguments` (exit 2); `unsupported_platform`, `helper_setup_failed`, `control_socket_unavailable`, `security_unavailable`, `keychain_timeout`, `keychain_read_failed`, `keychain_value_invalid`, `signer_binary_unavailable`, `unlock_timeout`, `unlock_failed` (exit 1).

The helper is macOS-only and uses Python 3 standard library plus the system `security` CLI. Its automated tests use a generated temporary encrypted test key, a temporary test passphrase, and a fake `security` shim on `PATH`; they never read or modify a real `~/.uniclaviger-signer` key, never invoke the real `security` command, and never unlock or sign with a real signer. Real Keychain prompt/ACL behavior depends on macOS version and keychain state and must be verified once by the owner; it is not claimed as automated test coverage. Residual risks: the passphrase is briefly in Python process memory (best-effort wipe is not a guarantee), the Keychain ACL and login keychain are same-UID controls, and a same-UID attacker can still inspect process memory, invoke `security`, or access the control socket. The helper does not change the signer's same-UID trust model and does not replace separate-OS-user isolation or a hardware wallet.

Unlocking through the helper does not authorize a transaction: the CLI still requires a fresh simulation and the exact `--execute --confirm-digest <64 hex>` syntax within the 300000 ms preview TTL. Lock the signer with `uniclaviger-signer lock` when the automation finishes, or rely on the configured idle timeout.

## Control socket permissions and protocol

- Both sockets live in an owner-only 0700 directory with socket files 0600; **TCP is unsupported and nothing listens on the network**.
- On accept, OS peer credentials (macOS `getpeereid` / Linux `SO_PEERCRED`) check that the peer UID equals the Signer Host effective UID; otherwise `peer_rejected` and close the connection.
- Each connection handles one length-prefixed frame (4-byte big-endian payload length + 2-byte version + 1-byte kind + body). Frame version 1 is the frozen v1 Ed25519/Solana-only wire contract; frame version 2 carries the explicit-slot `SignerRequestV2`/`SignerResponseV2` JSON envelopes on the sign socket and slot-tagged control frames on the control socket. Timeout is controlled by `--socket-timeout-secs`.
- Sign socket kinds (v1): `1=GetIdentity`, `2=SignMessage`; response kinds: `1=Identity`, `2=Signed`, `3=Error`. V2 sign kinds cover per-slot identity, v2 `SignMessage`, and the controlled ephemeral event-account allocate/sign/retire operations; response kinds include `SignedV2`, per-slot identity, error, and event-account allocation/signature/retirement. The sign socket rejects control kinds (`0x81` and above), and the control socket rejects sign kinds; the two namespaces are separated.
- Control socket kinds (v1): `0x81=Unlock`, `0x82=Lock`, `0x83=Status`; response kinds: `0x81=Unlocked`, `0x82=Locked`, `0x83=Status`, `0x84=Error`. V2 control frames are version 2 and carry an explicit slot tag (`solana_ed25519` or `evm_ecdsa`); a missing slot is never guessed. Control frames are capped at 4,096 bytes; the control client timeout is fixed at 5 seconds.
- `SignMessage` (v1) accepts only complete unsigned message bytes (≤1,232 bytes), their SHA-256 digest, network=`mainnet-beta`, request id, and public context; it is accepted only when the v2 identity has a Solana Ed25519 slot and the request is mainnet-beta, otherwise it is rejected explicitly without downgrade. V2 `SignMessageRequestV2` binds protocol version 2, scheme (`ed25519`/`evm_ecdsa`), chain (`solana_mainnet_beta`/`ethereum_mainnet`/`arbitrum_one`), slot, capability, expected public identity, request id, digest, message bytes (≤16 KiB for v2), and public context; the Signer Host verifies every binding, the digest, current slot state, and key-file snapshot, does not parse transactions, does not accept file paths, and does not export keys. On success it performs a one-shot signature with only the requested slot's cached key (Ed25519 64-byte signature or EVM canonical low-S `r||s||v` 65-byte signature) and returns the matching public identity; while `Unlocked`, if `SignMessage` sees a replaced key file or timeout, it locks that slot first and returns `SignerLocked`. A v2 client facing a v1-only signer receives `UnsupportedProtocolVersion`/`UnsupportedCapability`, never a downgrade to another slot or scheme.
- **Ephemeral Solana event-account capability (v2):** Solana CCTP burn requires a fresh message-transmitter event account signature. The sign socket allocates only through the closed `AllocateEvent` operation (`allocate_event_flow`/`AllocateEventTask`), which validates the sign channel, v2 frame/request version, Solana burn step/chain/capability purpose and configured Solana main slot, generates one one-time in-memory Ed25519 event key through `GenerateEventKeyTask` and a runtime-issued handle through `GenerateHandleTask`, and returns only the event public key, handle, binding, and 300000 ms expiry. Allocation is not signing and does not require or grant main-slot unlock state; the old public engine allocation entry and bare key-object operations are withdrawn and the key never leaves Signer Host memory. Signing requests go only through the closed `SignEvent` operation (`sign_event_flow`/`SignEventTask`), which validates the same handle, transfer id, step, chain, capability, public key, exact frozen Solana transaction message bytes/digest and expiry/one-time lifecycle through write-transaction `AuthorizeEventUseTask`, makes one openssl-signer `SignEventTask` provider call, verifies the signature, wipes the key and audits in the original order; used, expired, retired or wrong-transfer handles produce no new signature and the old public `SignerEngine::sign_event_account` entry is withdrawn. Retirement, fixed-TTL expiry cleanup and service-end wipe are owned by the single closed `RetireEvent` operation (`retire_event_flow`/`RetireEventTask`), which validates the sign channel, v2 frame/request version, request version, handle, complete binding and state, wipes any remaining key in the original `wiped_on_retire`/`expired`/`process_end` order, accepts idempotent repeat retirement and keeps expired/unknown/mismatched requests fail-closed; the old public `SignerEngine::retire_event_account`, `tick_event_accounts` and `wipe_event_accounts_for_process_end` entries are withdrawn, server routes v2 RetireEventAccount only through `RetireEventTask`, and signer-client uses the private `retire_event_account_flow`. Unknown delivery is never treated as a definite failure and does not retire the capability. The key is not a slot, cannot sign arbitrary digests, EVM requests, another transfer, or another step, and never enters the Host, store, preview, or audit. The Host receives only public key, signature, and frozen signed bytes. There is no persistent event key and no Host-visible secret; P0 does not reclaim event-account rent (display/manual guidance only).

## Passphrase policy and failure limits

- The passphrase is obtained only by `uniclaviger-signer unlock` (from `/dev/tty` or an inherited numeric fd; the optional macOS helper feeds that fd from Keychain memory) and passed to the Signer Host over the 0600 control socket; it never passes through the `uniclaviger` CLI, is never written to disk, and never enters args/env/logs/fixtures.
- After successful decryption the Signer Host immediately zeroizes that passphrase (through the provider unlock operation) and caches the unlocked `EVP_PKEY`; OpenSSL failures map only to fixed `WrongPassphrase` / `KeyUnreadable` / identity mismatch, without OpenSSL stderr.
- Failed unlock attempts accumulate `failed_unlock_attempts`; after `--max-unlock-attempts` (default 5), set `cooldown_until = now + cooldown` (default 30 seconds). During cooldown, even a correct passphrase gets `TooManyUnlockAttempts` directly without decryption; after cooldown attempts are allowed again and the counter resets.
- When already `Unlocked`, `Unlock` directly returns `Unlocked`, does not replace the cached key, does not reset the idle deadline, and provides no unlock bypass.
- If the key file is replaced or modified (dev, inode, size, mtime, ctime, mode, uid, or nlink snapshot changes), immediately lock (`KeyFileChanged`); afterwards `SignMessage` returns `SignerLocked`; re-unlock is required (the new key must still match the configured public key, otherwise `SignerIdentityMismatch`).

## Cached unlock lifecycle

The state machine has only `Locked` and `Unlocked`:

| Event | `Locked` | `Unlocked` |
| --- | --- | --- |
| `UnlockOk` | → `Unlocked` (decryption succeeds and public key equals configured value) | stays `Unlocked` (no key replacement, no timer reset) |
| `UnlockFailed` | stays `Locked` (accumulate failures, may enter cooldown) | cannot happen (no re-decryption) |
| `SignMessage` | stays `Locked`, returns `SignerLocked` | stays `Unlocked`; only a successful signature refreshes the idle deadline |
| `Lock` (explicit) | stays `Locked` | → `Locked` (records `explicit`) |
| `IdleTimeout` | stays `Locked` | → `Locked` (records `idle_timeout`) |
| `ProcessEnd` (SIGTERM/SIGINT) | stays `Locked` | → `Locked` (records `process_end`) |
| `KeyFileChanged` | stays `Locked` | → `Locked` (records `key_file_changed`) |

The unlock attempt itself is a single closed operation machine: the CLI protected-input `RequestUnlockTask` reads tty/fd and prepares the legacy v1 or explicit v2 control request, the control handler routes through `UnlockTask`, and the runtime supplies the `CooldownEffective` event / failure count / cooldown deadline around the openssl-signer `UnlockPrimaryTask`/`UnlockSecondaryTask` key-file and identity checks. Successful installation returns the public slot identity once; the slot lock state transitions only through the declared `signer_unlock_flow` events.

The lock attempt itself is a single closed operation machine: `LockTask` (`lock_flow`) clears the selected slot cached key through the openssl-signer `DestroyKeyTask` operation (distinct primary Ed25519 and secondary secp256k1 key inputs), clears unlock timestamps/deadline, applies the reason-appropriate `signer_unlock_flow` lock event and audit, and returns the locked public slot identity once for explicit lock. It covers explicit `lock` control (legacy v1 Solana or v2 explicit slot), idle timeout, key-file inode/mtime/size change and process-end `SIGTERM`/`SIGINT` all-slot lock with event-account wipe; a missing EVM slot rejects as `UnsupportedCapability` before state changes. `lock_command` is the single CLI lock entry with typed outcome; the old engine `lock`/`lock_slot`/`lock_all` helpers and `lock_slot_command` are removed.

The signing and identity operations are four single closed operation machines: v1 `GetIdentity` (`get_identity_v1_flow`/`GetIdentityV1Task`), v1 `SignMessage` (`sign_message_v1_flow`/`SignMessageV1Task`), v2 per-slot `GetIdentity` (`get_identity_v2_flow`/`GetIdentityV2Task`) and v2 per-slot `SignMessage` (`sign_message_v2_flow`/`SignMessageV2Task`). Each validates the sign channel, frame/request version, explicit slot/expected identity/scheme/chain/capability and exact content/purpose/digest through the write-transaction pure authorization operations, authorizes slot availability and cached key presence, then makes exactly one openssl-signer `SignMessageTask`/`SignDigestTask` provider call and returns the response with audit; a refusal or disconnected reply never triggers an automatic re-sign. The old raw `SignerEngine` identity/sign methods and openssl-signer bare signing functions/raw key methods are withdrawn, and signer-client performs at most one socket exchange per operation without retry. Event allocation is the single closed `AllocateEvent` operation (`allocate_event_flow`/`AllocateEventTask`) with explicit reject cells and empty `open`, backed by closed openssl-signer `GenerateEventKeyTask`/`GenerateHandleTask` operations; the old public `SignerEngine::allocate_event_account`, bare event-key/handle helpers and public key-object methods are withdrawn, and the signer-client client performs its allocation exchange through the private `allocate_event_account_flow` without retry. Event signing is the separate single closed `SignEvent` operation (`sign_event_flow`/`SignEventTask`) using `AuthorizeEventUseTask` and the closed openssl-signer `sign_event_flow`/`SignEventTask` provider operation; the old `SignerEngine::sign_event_account` and bare `sign_event_account_message` helper are withdrawn, and signer-client performs its one-time event signing exchange through the private `sign_event_account_flow` without retry or re-sign. Event retirement and cleanup are the single closed `RetireEvent` operation (`retire_event_flow`/`RetireEventTask`) covering explicit protocol retirement, fixed-TTL expiry cleanup and service-end wipe; the old `SignerEngine::retire_event_account`, `tick_event_accounts` and `wipe_event_accounts_for_process_end` entries are withdrawn, and signer-client performs its retirement exchange through the private `retire_event_account_flow` without retry.
The status query itself is a single closed operation machine: `StatusTask` (`status_flow`) borrows the engine immutably and answers only public slot identity and locked/unlocked state for the legacy default single Solana slot or an explicit v2 slot; it never reads key material or signs, and a missing slot or unsupported provider stops with the original fixed error. `status_command` is the single CLI status entry with typed outcome; the old engine `is_locked`/`slot_state` recomputation, legacy `ControlResponse::Status` shape, `SlotControlResponse` and `status_slot_command` are removed while v1/v2 status output and error behavior stay unchanged.

- Each configured slot has its own independent locked/unlocked state, `unlocked_at`, `last_successful_sign_at`, `idle_deadline`, failure counter, and cooldown. While `Unlocked`, only a **successful signature** (`SignMessage` validates and returns a signature) resets that slot's `last_successful_sign_at` and idle deadline. `GetIdentity`, `Status`, failed requests, verification failures, and activity on the other slot do not extend it. Ephemeral event-account capabilities have their own fixed 300000 ms expiry and are wiped on expiry, retirement, or process end through `RetireEventTask`; they never grant either slot's unlock capability, and event rent is not reclaimed (display/manual guidance only).
- The Signer Host main loop ticks periodically on a monotonic clock (poll up to about 100 ms or remaining idle deadline); `tick` triggers `LockTask` on key-file change or `now >= idle_deadline`. `SignMessage` also ticks on entry. One process-local monotonic elapsed-millisecond `RuntimeNow` entry in `server.rs` supplies the single `now_ms` sampled once per timer/readiness event and passed to all handlers/engine calls; this elapsed base is never mixed with or subtracted from the CLI wall-clock timestamp base, and the injected `now_ms` engine test interface is unchanged.
- Lock clears the cached `EVP_PKEY` through `LockTask`/`DestroyKeyTask` (OpenSSL releases key memory), clears `unlocked_at` / `last_successful_sign_at` / `idle_deadline`, and returns state to `Locked`. Process exit locks first and then removes sockets.
- The Signer Host never mints or concatenates request ids: it carries the Host-minted `request_id` from each accepted sign request unchanged into the signed response and audit detail.
- Audit events are written to stderr: `unlocked`, `unlock_failed` (error code), `locked` (reason: `explicit` / `idle_timeout` / `process_end` / `key_file_changed`), `sign_ok` / `sign_failed` (request id, digest, result). Audit never contains passphrases, secret keys, or plaintext key bytes.

## Fixed error codes (matching `WriteErrorCode`)

- Signing/availability: `SignerUnavailable`, `SignerIdentityMismatch`, `SignerDenied`, `SignerLocked`, `SignerProviderUnsupported`, `HardwareSignerUnavailable`.
- Protocol v2/slop/event errors: `UnsupportedProtocolVersion`, `UnsupportedCapability`, `SchemeMismatch`, `ChainMismatch`, `SlotMismatch`, `ExpectedIdentityMismatch`, `InvalidRequest`, `EventAccountUnavailable`, `EventAccountBindingMismatch` (mapped to fixed bridge error codes; raw input is never echoed).
- Unlock/key: `UnlockFailed`, `TooManyUnlockAttempts`, `WrongPassphrase`, `KeyUnreadable`, `KeyPermissionRejected`, `OpenSslUnavailable`, `OpenSslUnsupported`.
- Protocol/configuration: `ContractViolation`, `UnsupportedNetwork`.

Error messages never echo passphrases, secret key hex/base58, plaintext keypair JSON, unfiltered OpenSSL stderr, or sensitive input text; on POSIX, inability to start OpenSSL or an unsupported version always fails closed, without falling back to plaintext keys or environment-variable keys.
