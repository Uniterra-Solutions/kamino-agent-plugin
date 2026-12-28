---
name: uniclaviger-signer
description: "Operate the independent uniclaviger-signer host used for explicit uniclaviger execution: serve, unlock, lock, status, encrypted key and Unix socket permissions, idle timeout and lockout limits, the optional macOS Keychain unlock helper for unattended automation, and the --execute --confirm-digest confirmation gate. Use when starting, locking, unlocking, or checking the signer before a confirmed uniclaviger transaction."
license: "MIT"
compatibility: "macOS and Linux; requires the uniclaviger-signer binary and OpenSSL 1.1.1+ with Ed25519 support; local Unix sockets only."
metadata:
  author: "Uniterra Solutions"
  version: "0.2.0-beta.1"
  tags: "uniclaviger-signer, signer, unlock, lock, ed25519, security, macos-keychain"
  related-skills: "uniclaviger-collateral, uniclaviger-debt, uniclaviger-install"
---

# Uniclaviger Signer Host

Use this skill to operate the independent `uniclaviger-signer` process and to guide the explicit confirmation gate for signed `uniclaviger` execution.

## What this covers

- `uniclaviger-signer serve`, `unlock`, `lock`, and `status`.
- Required key format/permissions and sign/control socket separation and permissions.
- Default locked startup, idle timeout, explicit/idle/key-change locking, unlock failure counters and cooldown.
- The optional macOS-only `scripts/keychain-unlock.py` helper for pre-authorized unattended unlock through a fixed Keychain generic password and an inherited pipe fd, including its fail-closed and timeout behavior.
- The execute-only `--signer-socket` / `UNICLAVIGER_SIGNER_SOCKET` selector used by `uniclaviger` and the exact `--execute --confirm-digest <64 hex>` confirmation protocol.
- Fixed error codes, privacy boundaries, and safe recovery for `unknown` or failed results.

## What this does not cover

- Choosing a collateral or debt operation, amount, market, or reserve; use `uniclaviger-collateral` or `uniclaviger-debt` after simulation.
- Read-only portfolio queries or local wallet binding; use `uniclaviger-portfolio` or `uniclaviger-account-binding`.
- Hardware wallets or `hardware` provider signing. `hardware` is present only as a fixed protocol value and fails closed (`SignerProviderUnsupported` / `HardwareSignerUnavailable`); no hardware wallet integration exists. The optional macOS helper uses the OS Keychain only as passphrase storage for `unlock`; it is not a signer provider, and neither `uniclaviger` nor the `uniclaviger-signer` binary reads the OS Keychain.
- Linux Secret Service, TPM, or other OS credential stores; the Keychain helper is macOS-only.
- Storing passphrases, exporting keys, or scanning keys; never ask the user to paste a private key, seed phrase, or passphrase into chat, CLI arguments, environment variables, or repository files.
- Building transaction plans, digest payloads, risk calculations, or settlement logic; `uniclaviger` owns those.

## Prechecks

1. Install binaries with `uniclaviger-install` so both `uniclaviger` and `uniclaviger-signer` are on PATH. `uniclaviger-signer --version` should print `uniclaviger-signer 0.2.0-beta.1 (signer_unlock_flow)` (or the current version string).
2. Signer binary prerequisites: OpenSSL 1.1.1 or newer with Ed25519. Startup probes OpenSSL capability and fails closed (`OpenSslUnsupported`/`OpenSslUnavailable`) if unsupported.
3. Key file requirements (see `docs/signing/key-generation.md`):
   - Absolute path, regular file (not a symlink), owned by the signer's effective UID, mode `0600`, parent directory owner-only `0700` and not a symlink, size <= 64 KiB.
   - Exactly one PEM block: an encrypted PKCS#8 v1 `ENCRYPTED PRIVATE KEY` containing an Ed25519 key. Unencrypted PEM, legacy PEM, multiple blocks, and non-Ed25519 keys are rejected at unlock (`KeyUnreadable` / `KeyPermissionRejected`).
   - Configured `--public-key` must be the canonical Base58 32-byte Ed25519 public key matching the key and the wallet in `uniclaviger`.
   - Generate the encrypted key separately with OpenSSL per `docs/signing/key-generation.md`; `uniclaviger-signer` has no `init` command and does not store plaintext keypair files. Never put keys or passphrases in the repo, args, env, logs, or fixtures.
4. Socket requirements:
   - Two distinct absolute paths, each <= 107 bytes, with no whitespace or NUL: `--socket` (sign socket) and `--control-socket` (control socket).
   - Parent directories must be owner-only `0700` (created if missing) and not symlinks; socket files are `0600`; peers are checked by UID. Only local Unix domain sockets; no TCP or network listener.
   - The sign socket accepts only `GetIdentity`/`SignMessage`; the control socket accepts only `Unlock`/`Lock`/`Status`. `uniclaviger` connects only to the sign socket and never to the control socket.
5. For execution, the wallet in the `uniclaviger` operation must equal the signer's configured public key, and the signer must report `state=unlocked`, `provider=openssl`, protocol v1, and support for `mainnet-beta`.
6. Never use the signer with devnet/testnet; the CLI supports `mainnet-beta` only.
7. For the optional macOS Keychain helper: use macOS (`Darwin`), Python 3 (standard library only), the system `security` CLI, and a trusted `PATH` (or pass an absolute `--signer-bin`). The helper needs an unlocked login keychain and a pre-approved item ACL when it runs without an interactive GUI session.

## Commands

### Start the signer host (`serve`)

Start in the foreground (or under the user's process supervisor) with a dedicated 0700 directory for sockets:

```sh
mkdir -p "$HOME/.uniclaviger-signer"
chmod 700 "$HOME/.uniclaviger-signer"

uniclaviger-signer serve \
  --socket "$HOME/.uniclaviger-signer/sign.sock" \
  --control-socket "$HOME/.uniclaviger-signer/control.sock" \
  --key "$HOME/.uniclaviger-signer/key.pem" \
  --public-key '<base58-ed25519-public-key>' \
  --idle-timeout 300
```

Required options: `--socket`, `--control-socket`, `--key` (absolute path), `--public-key` (Base58). Optional options and bounds:

- `--idle-timeout <secs>` default `300`, range `1..=86400`; 0/infinite is rejected. Only a successful `SignMessage` resets the idle deadline; `GetIdentity`/`Status` and failures do not.
- `--provider openssl|hardware` default `openssl`; `hardware` fails closed.
- `--openssl-path <path>` optional configuration record only; this release performs in-process OpenSSL EVP operations and does not run OpenSSL CLI subprocesses.
- `--max-frame-bytes <n>` default `65536`, range `128..=1048576` (control frames fixed at 4096).
- `--max-unlock-attempts <n>` default `5`, range `1..=100`; `--cooldown-secs <n>` default `30`, range `1..=3600`; `--socket-timeout-secs <n>` default `5`, range `1..=60`.

On success the process prints `uniclaviger-signer ready` and starts `Locked`. It checks OpenSSL capability, sets `RLIMIT_CORE=0` (fail closed if it cannot), validates socket parent directories and socket paths, checks key metadata without decrypting, binds sockets `0600`, and waits. On `SIGTERM`/`SIGINT` it locks, flushes audit, removes sockets, and exits successfully.

### Unlock

```sh
# Interactive TTY: prompts on /dev/tty with echo disabled
uniclaviger-signer unlock --control-socket "$HOME/.uniclaviger-signer/control.sock"

# Inherited numeric file descriptor (for example fd 3)
uniclaviger-signer unlock --control-socket "$HOME/.uniclaviger-signer/control.sock" --passphrase-fd 3
```

- `unlock` reads one passphrase line (max 1,024 bytes; trailing CR/LF stripped) from `/dev/tty` with echo disabled or from the inherited numeric fd.
- It succeeds only when decryption works, the key is Ed25519, and the derived public key equals `--public-key`; otherwise it remains `Locked` with a fixed error such as `WrongPassphrase`, `KeyUnreadable`, `SignerIdentityMismatch`, `KeyPermissionRejected`, or `UnlockFailed`.
- Passphrase is never accepted as `--passphrase <string>`, an environment variable, or a file path. Do not ask the user to send it in chat or put it in shell history. Both unlock client and host zeroize the passphrase buffer after the single control request.
- Success prints `unlocked`. Repeated unlocks while already unlocked return `unlocked` without replacing the cached key or resetting the idle deadline.
- Failed attempts accumulate; after `--max-unlock-attempts` (default 5), the host enters cooldown (`TooManyUnlockAttempts`, default 30 seconds) and refuses even a correct passphrase until it ends.
- Any key file metadata change (dev, inode, size, mtime, ctime, mode, uid, nlink) locks the host (`KeyFileChanged`); re-unlock requires the key still matching `--public-key`.

### Optional macOS Keychain unlock helper (unattended automation)

The repository includes an optional helper, `skills/uniclaviger-signer/scripts/keychain-unlock.py`, for narrowly scoped automation that the owner has separately authorized. It is outside the CLI and Signer Host binaries; the signer still owns decryption and the locked/unlocked state machine. The helper reads one fixed macOS Keychain generic password item and passes it to `uniclaviger-signer unlock` over an anonymous pipe inherited as a numeric fd. It never accepts a passphrase argument, environment variable, or file and never writes the passphrase to disk.

Fixed Keychain identifiers (not configurable by the helper):

- service: `uniclaviger-signer-unlock`
- account: `signer-key-passphrase`

One-time owner setup, in the owner's interactive Terminal (the passphrase is entered at the `security` prompt, not in the command line, so it is not in shell history):

```sh
security add-generic-password \
  -s uniclaviger-signer-unlock \
  -a signer-key-passphrase \
  -w
```

- Do not pass the passphrase after `-w` or with `-p`, do not use `-A` (unrestricted application access), and do not store the passphrase in a file, environment variable, repository file, log, or chat message. Use `-w` as the last option to prompt for the value.
- To rotate or remove the item, use `security delete-generic-password -s uniclaviger-signer-unlock -a signer-key-passphrase` and add it again; never put the passphrase in the command.
- By default macOS trusts the application that created the item (`/usr/bin/security`). You may add explicit `-T /usr/bin/security` to state the only trusted application path; never use `-A`. A keychain ACL still cannot defend against a same-UID process that can run `/usr/bin/security` or inspect memory.
- The first access may show a macOS GUI Keychain prompt, and the login keychain must be unlocked. Approve access once in the owner's interactive session if needed; automated runs cannot answer GUI prompts and will fail closed on timeout. In headless, SSH, or locked-keychain sessions, access fails closed; unlock the login keychain interactively and do not script `security unlock-keychain` with a password in argv/environment or put the passphrase elsewhere.

Automation call (only the helper and socket path are needed; no passphrase in the Orca prompt):

```sh
python3 "$HOME/.agents/skills/uniclaviger-signer/scripts/keychain-unlock.py" \
  --control-socket "$HOME/.uniclaviger-signer/control.sock"
```

Optional flags: `--signer-bin <absolute-path>` when `uniclaviger-signer` is not resolved from a trusted `PATH`, and `--timeout-secs <1..=60>` (default `15`) bounding the whole helper run (both `security` and signer phases). The helper resolves `security` from `PATH` (normally `/usr/bin/security`); use a trusted `PATH`.

Behavior and fail-closed rules:

- `security find-generic-password -s uniclaviger-signer-unlock -a signer-key-passphrase -w` runs once with stdin null, stderr discarded, and a bounded timeout. Its stdout stays in memory in the helper and is never printed.
- The helper validates the value (non-empty, at most 1,024 bytes, no NUL or embedded line break), passes it once to `uniclaviger-signer unlock --control-socket <path> --passphrase-fd <pipe-read-fd>` through an anonymous pipe, and accepts only the exact `unlocked` result. It prints `unlocked` on success; it never prints raw `security` or signer output.
- It sets `RLIMIT_CORE=0` on itself and children when supported and wipes its own passphrase buffer on a best-effort basis. It creates no temporary files and never puts the passphrase in argv or environment variables.
- Missing socket, missing item, locked keychain/ACL denial, timeout, invalid value, missing signer binary, or non-zero unlock all exit non-zero with a fixed `keychain-unlock: <token>` message and do not print the passphrase or raw subprocess output. There is no automatic retry, and the helper never calls `lock` or clears lock state; failed signer unlocks still follow the signer's own failure counter/cooldown rules.
- Unlocking does not authorize a transaction: it does not bypass simulation, the 300-second confirmation digest TTL, or `--execute --confirm-digest <64 hex>`. Lock the signer (`uniclaviger-signer lock`) when finished, or let the configured idle timeout lock it.
- Residual limits: the helper briefly holds the passphrase in Python process memory (best-effort wipe is not a guarantee), the Keychain ACL and login keychain state are same-UID OS controls, and a same-UID attacker can still inspect memory, invoke `security`, or use the control socket. Real Keychain prompt/ACL behavior depends on the macOS version and keychain state and must be checked once by the owner; default tests use a fake `security` shim and never touch a real keychain item.

### Lock and status

```sh
uniclaviger-signer lock --control-socket "$HOME/.uniclaviger-signer/control.sock"
# Output: locked

uniclaviger-signer status --control-socket "$HOME/.uniclaviger-signer/control.sock"
# Output: locked or unlocked
```

`lock` drops the cached `EVP_PKEY`, clears unlock timestamps/deadline, and returns to `Locked`; it prints `locked`. `status` only queries the control socket. Idle timeout, process end, and key-file changes also drop the cached key and return to `Locked`; audit events on stderr never include passphrase, key material, or secrets.

## Explicit execution gate (for `uniclaviger-collateral` and `uniclaviger-debt`)

The signer is used only after a `uniclaviger` simulation and the user's explicit confirmation:

1. Run the operation with default or `--simulate-only` first. This never opens a signer socket. Inspect the `tx-output/v2` report (`status: "simulated"`, `submitted: false`, quote/risk/fees/warnings, `confirmationDigest`, `expiresAt`).
2. For a `SimulationOnly` report (non-allowlisted Scope or restricted stale/Farm path), `confirmationDigest` and `expiresAt` are `null` and there is no preview; execution is not possible and must not be attempted. An execute attempt on a non-allowlisted Scope/restricted plan returns `ExecutionDisabled` (exit 1) before signing. The single verified existing-position Scope market/reserve allowlist can produce a digest/expiresAt/preview, but real execution still requires exact original parameters plus `--execute --confirm-digest <64 hex>` within TTL and the same unlocked signer identity check; no signer or scope rule bypasses that gate.
3. For an executable preview, the digest TTL is fixed 300000 ms (300 seconds), `expiresAt = issuedAt + 300000 ms`. Confirm the user explicitly approves the exact 64-hex `confirmationDigest` before it expires; never extend, edit, or reuse an expired preview. Full expiry and clock regression are rejected (`ConfirmationExpired`).
4. Rerun the exact same command/arguments plus `--execute --confirm-digest <64 hex>`. Only the pair is accepted; there is no `--yes`, TTY/stdin/environment authorization, and mixing with `--simulate-only` is a syntax error (exit 2). Execute re-simulates every time, checks signer identity, CAS-claims the preview, signs once, verifies locally, freezes signed bytes, sends once (explicit resend only same frozen bytes, at most two additional sends, never re-sign), then checks `getSignatureStatuses` (`searchTransactionHistory: true`).
5. Socket selection in execute mode: `--signer-socket <path>` overrides `UNICLAVIGER_SIGNER_SOCKET`. In default/simulate mode both are ignored and no socket is opened. The path must be absolute, <= 107 bytes, with no whitespace/NUL; sign socket and control socket must never be the same path.
6. Only `status: "confirmed"` (on-chain `confirmed` or `finalized` with `err=null`) is success; `processed` is never final. If `status: "unknown"` (`submitted: null`, local signature retained), do not re-sign and do not rerun execute; check `getSignatureStatuses` with that signature before deciding. `failed` retains the signature; `rejected`/`refused`/`needs_preview`/`simulation_failed` were not sent.

Example explicit execute flow after the user confirms the simulated digest (for pre-authorized unattended automation, replace the interactive unlock step with the Keychain helper call above, then still obtain a fresh simulation digest and lock when finished):

```sh
# 1. Start signer (separate terminal / service), initially locked
uniclaviger-signer serve \
  --socket "$HOME/.uniclaviger-signer/sign.sock" \
  --control-socket "$HOME/.uniclaviger-signer/control.sock" \
  --key "$HOME/.uniclaviger-signer/key.pem" \
  --public-key '<base58-ed25519-public-key>' \
  --idle-timeout 300

# 2. Unlock interactive from a TTY, then confirm state
uniclaviger-signer unlock --control-socket "$HOME/.uniclaviger-signer/control.sock"
uniclaviger-signer status --control-socket "$HOME/.uniclaviger-signer/control.sock"

# 3. Simulate first and inspect the digest (no signer opened)
uniclaviger repay \
  --market <market> --reserve <reserve> \
  --wallet <wallet> --liquidity-base-units 40 \
  --network mainnet-beta --json

# 4. Only after explicit user confirmation of the 64-hex digest:
uniclaviger repay \
  --market <market> --reserve <reserve> \
  --wallet <wallet> --liquidity-base-units 40 \
  --network mainnet-beta --json \
  --execute --confirm-digest <64-hex-digest> \
  --signer-socket "$HOME/.uniclaviger-signer/sign.sock"

# 5. Lock when finished
uniclaviger-signer lock --control-socket "$HOME/.uniclaviger-signer/control.sock"
```

## Error handling

- Signer availability/identity: `SignerUnavailable` (not running/unreachable), `SignerLocked` (not unlocked, expired by idle timeout, or key changed), `SignerIdentityMismatch` (configured public key does not match unlocked key or wallet), `SignerDenied`, `SignerProviderUnsupported`, `HardwareSignerUnavailable`.
- Unlock/key: `UnlockFailed`, `TooManyUnlockAttempts` (wait for cooldown), `WrongPassphrase`, `KeyUnreadable`, `KeyPermissionRejected`, `OpenSslUnavailable`, `OpenSslUnsupported`. Never display passphrase or key bytes; stderr returns fixed codes only.
- Optional Keychain helper: `invalid_arguments` (exit 2); `unsupported_platform`, `helper_setup_failed`, `control_socket_unavailable`, `security_unavailable`, `keychain_timeout`, `keychain_read_failed`, `keychain_value_invalid`, `signer_binary_unavailable`, `unlock_timeout`, `unlock_failed` (exit 1). All are printed as `keychain-unlock: <token>` without raw subprocess output or secrets; fix the keychain/socket/environment and wait for the next scheduled run rather than retrying in a loop.
- Protocol/config: `ContractViolation` (bad arguments/frame/peer/socket), `UnsupportedNetwork`.
- Preview/confirmation: `PreviewUnavailable`, `PreviewConsumed`, `ConfirmationRequired`, `ConfirmationDigestMismatch`, `ConfirmationExpired`, `ExecutionDisabled`, `InvalidSignature`. Fix by running a fresh simulation and obtaining fresh explicit confirmation; do not forge or edit preview files or reuse an old digest.
- Submit/status: `SubmitRejected`, `SubmitUnknown`, `NotConfirmed`, `BlockhashExpired`, `ExpiredBeforeBroadcast`, `FeeUnavailable`, `FeeExceeded`, `SimulationFailed`.
- If `status: "unknown"`, preserve the reported `signature`, keep the signer consistent, and verify the same signature with RPC `getSignatureStatuses` using `{"searchTransactionHistory":true}` before any decision; never re-sign or swap the transaction. Only a confirmed/finalized status with `err=null` may be treated as completed.
- If the signer fails to start, check OpenSSL version/capability, directory `0700`, socket path length/characters, key file mode/owner/non-symlink status, and that the two socket paths differ. Fix the environment; do not bypass the permission or encryption checks.
