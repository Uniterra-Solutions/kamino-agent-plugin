# Signer Host operation (`uniclaviger-signer`)

`uniclaviger-signer` is an independent binary (package `uniclaviger-host-signer`) that does not depend on the CLI Host. It provides only four subcommands:

- `serve`: start the Signer Host, create the sign socket / control socket, initially `Locked`.
- `unlock`: read the passphrase from `/dev/tty` (with echo disabled) or an inherited numeric fd, and send one `Unlock` over the control socket.
- `lock`: explicitly lock through the control socket and clear the cache.
- `status`: query whether the current state over the control socket is `locked` or `unlocked`.

## Wiring to the CLI position-management execution flow

- Mainnet may explicitly send for real with `--execute --confirm-digest <64 hex>`; **the default and `--simulate-only` only simulate, do not sign, do not send, and do not parse or open the signer socket (even if `--signer-socket` or `UNICLAVIGER_SIGNER_SOCKET` is set)**. The legacy TTY confirmation and single `--confirm-digest` flow is invalid (old digest invalid). `borrow` allows a first borrow of a new reserve on an existing collateralized obligation; `repay` supports only a fixed cap, not `repay --all` (`repay --all` is unsupported).
- **Socket precedence and separation**: in execute mode `--signer-socket` takes precedence over `UNICLAVIGER_SIGNER_SOCKET`; the path must be absolute, length ≤107, with no whitespace/NUL. The CLI connects only to the sign socket (`GetIdentity` / `SignMessage`), **not to the control socket** (`Unlock` / `Lock` / `Status` are used only by `uniclaviger-signer` subcommands); the sign socket and control socket must not be the same path.
- **Re-validation before execution**: `uniclaviger` first loads the local preview record (`position-previews/v2/<digest>.json`, directory 0700, file 0600, inter-process lock and CAS) and checks the original digest, payload bytes, status `Available`, not expired and no clock regression (TTL fixed at 300000 ms = 300 seconds, `expiresAt = issuedAt + 300000 ms`, expires at exactly 300 seconds, reruns do not reset the TTL), re-scans and rebuilds the plan, re-estimates fees and rent with a new blockhash, and **re-simulates on every execute** before calling the sign socket.
- **Identity and signing**: `GetIdentity` must return protocol v1, `provider=openssl`, `network_supported` containing `mainnet-beta`, `state=unlocked`, and an Ed25519 public key equal to the wallet; after a successful CAS claim, call `SignMessage` exactly once with the exact unsigned message bytes from the last simulation (≤1,232 bytes, excluding the placeholder signature) and its SHA-256 digest. The CLI verifies the signature strictly locally and checks the public key, then freezes the signed bytes and sends `sendTransaction` once (`skipPreflight=false`, `preflightCommitment=confirmed`, `maxRetries=0`), allowing at most two explicit resends of the same frozen bytes; never re-sign, switch transactions, or use another blockhash.
- **Result lookup and privacy**: after sending, call `getSignatureStatuses` (`searchTransactionHistory: true`) with the local signature; **only `confirmed` or `finalized` with `err=null` counts as `confirmed` (exit 0)**; `processed` is never treated as filled; an explicit on-chain error is `failed` (`submitted=true`); explicit pre-send rejection is `rejected` (`submitted=false`, no signature); timeout, contradiction, not-found, or exhaustion is `unknown` (`submitted=null`, local signature retained), query the same signature before deciding, never automatically re-sign. Timestamp regression (backward time) is rejected. The default RPC is the public mainnet endpoint `https://api.mainnet-beta.solana.com` (`--rpc-url` > `UNICLAVIGER_RPC_URL` > default, first non-blank invalid does not fall back), and simulation-only also sends the public wallet address and transaction intent to that RPC; Portfolio/Metrics URLs are query-only. Full CLI usage and `tx-output/v2` / `tx-preview/v1` migration are in the [CLI reference](../cli.md); the public security model is in [security.md](../security.md).

## Starting the Signer Host (`serve`)

```sh
uniclaviger-signer serve \
  --socket "$HOME/.uniclaviger-signer/sign.sock" \
  --control-socket "$HOME/.uniclaviger-signer/control.sock" \
  --key "$HOME/.uniclaviger-signer/key.pem" \
  --public-key <base58-public-key> \
  --idle-timeout 300
```

Required parameters: `--socket`, `--control-socket`, `--key` (absolute path), `--public-key` (canonical Base58 32-byte Ed25519 public key). The two socket paths must not be the same; paths must be absolute, length ≤107, with no whitespace/NUL.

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

Startup flow:

1. Check configuration, call the OpenSSL capability probe (minimum OpenSSL 1.1.1 with Ed25519 available; otherwise `OpenSslUnsupported`), and set `RLIMIT_CORE=0`.
2. Confirm the parent directory of both sockets is owner-only 0700 (create with 0700 if absent; if present but a symlink / not a directory / wrong owner / any group or other bit, always `KeyPermissionRejected`).
3. Check key file metadata (without reading content or decrypting): owner / 0600 / regular / not symlink; the key path must be absolute. Key content is not read until `unlock`.
4. Bind both socket paths when they do not exist, set permissions to 0600, confirm they are sockets with no group/other bits.
5. Print `uniclaviger-signer ready`; initial state is `Locked`. `GetIdentity` while locked still returns the configured public key, `provider=openssl`, `network_supported=[mainnet-beta]`, and `state=locked`; `SignMessage` returns `SignerLocked`.
6. On SIGTERM/SIGINT, first lock (`ProcessEnd`), flush audit, remove both sockets, and exit successfully.

## Unlock, lock, and status (`unlock` / `lock` / `status`)

```sh
# Interactive TTY: open /dev/tty, disable echo, read one passphrase line (not via argv/env/file)
uniclaviger-signer unlock --control-socket "$HOME/.uniclaviger-signer/control.sock"

# Read one passphrase line from a numeric fd inherited from the caller (--passphrase-fd is only the fd number)
uniclaviger-signer unlock --control-socket "$HOME/.uniclaviger-signer/control.sock" --passphrase-fd 3

uniclaviger-signer lock --control-socket "$HOME/.uniclaviger-signer/control.sock"
uniclaviger-signer status --control-socket "$HOME/.uniclaviger-signer/control.sock"
```

- Successful `unlock` prints `unlocked` to stdout; `lock` prints `locked`; `status` prints `locked` or `unlocked`. On failure stderr prints only a fixed error code and exits with a non-zero status.
- **Does not accept** `--passphrase <string>`, `--key`, environment variables, or file paths for the passphrase; unknown arguments are rejected with `ContractViolation` and never echo input.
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
- Each connection handles one length-prefixed frame (4-byte big-endian payload length + 2-byte version + 1-byte kind + body); current version is 1; timeout is controlled by `--socket-timeout-secs`.
- Sign socket kinds: `1=GetIdentity`, `2=SignMessage`; response kinds: `1=Identity`, `2=Signed`, `3=Error`. The sign socket rejects control kinds (`0x81` and above), and the control socket rejects sign kinds; the two namespaces are separated.
- Control socket kinds: `0x81=Unlock`, `0x82=Lock`, `0x83=Status`; response kinds: `0x81=Unlocked`, `0x82=Locked`, `0x83=Status`, `0x84=Error`. Control frames are capped at 4,096 bytes; the control client timeout is fixed at 5 seconds.
- `SignMessage` accepts only complete unsigned message bytes (≤1,232 bytes), their SHA-256 digest, network=`mainnet-beta`, request id, and public context; the Signer Host verifies the digest, network, length, and current state, does not parse Solana transactions, does not accept file paths, and does not export keys. On success it performs a one-shot raw signature over the complete bytes with the cached Ed25519 key and returns a 64-byte signature and signer public key; while `Unlocked`, if `SignMessage` sees a replaced key file or timeout, it locks first and returns `SignerLocked`.

## Passphrase policy and failure limits

- The passphrase is obtained only by `uniclaviger-signer unlock` (from `/dev/tty` or an inherited numeric fd; the optional macOS helper feeds that fd from Keychain memory) and passed to the Signer Host over the 0600 control socket; it never passes through the `uniclaviger` CLI, is never written to disk, and never enters args/env/logs/fixtures.
- After successful decryption the Signer Host immediately zeroizes that passphrase and caches the unlocked `EVP_PKEY`; OpenSSL failures map only to fixed `WrongPassphrase` / `KeyUnreadable`, without OpenSSL stderr.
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

- While `Unlocked`, record `unlocked_at`, `last_successful_sign_at`, `idle_deadline = now + idle_timeout`; only a **successful signature** (`SignMessage` validates and returns a signature) resets `last_successful_sign_at` and the idle deadline. `GetIdentity`, `Status`, failed requests, and verification failures do not extend it.
- The Signer Host main loop ticks periodically on a monotonic clock (poll up to about 100 ms or remaining idle deadline); `tick` locks on key-file change or `now >= idle_deadline`. `SignMessage` also ticks on entry.
- Lock drops the cached `EVP_PKEY` (OpenSSL releases key memory), clears `unlocked_at` / `last_successful_sign_at` / `idle_deadline`, and returns state to `Locked`. Process exit locks first and then removes sockets.
- Audit events are written to stderr: `unlocked`, `unlock_failed` (error code), `locked` (reason: `explicit` / `idle_timeout` / `process_end` / `key_file_changed`), `sign_ok` / `sign_failed` (request id, digest, result). Audit never contains passphrases, secret keys, or plaintext key bytes.

## Fixed error codes (matching `WriteErrorCode`)

- Signing/availability: `SignerUnavailable`, `SignerIdentityMismatch`, `SignerDenied`, `SignerLocked`, `SignerProviderUnsupported`, `HardwareSignerUnavailable`.
- Unlock/key: `UnlockFailed`, `TooManyUnlockAttempts`, `WrongPassphrase`, `KeyUnreadable`, `KeyPermissionRejected`, `OpenSslUnavailable`, `OpenSslUnsupported`.
- Protocol/configuration: `ContractViolation`, `UnsupportedNetwork`.

Error messages never echo passphrases, secret key hex/base58, plaintext keypair JSON, unfiltered OpenSSL stderr, or sensitive input text; on POSIX, inability to start OpenSSL or an unsupported version always fails closed, without falling back to plaintext keys or environment-variable keys.
