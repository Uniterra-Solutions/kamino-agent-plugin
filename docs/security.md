# Security model

This document describes the public security model of `uniclaviger` and `uniclaviger-signer`, the explicit confirmation flow, the signer boundary, privacy behavior, and the honest limits of what has been verified. It is not a security audit or a guarantee.

> **Experimental and unaudited software.** Use at your own risk. Mainnet transactions are irreversible. The project makes no investment, financial, or security guarantee.

## Risk statement

- The code, cryptography integration, and transaction flows have not been independently audited.
- Mainnet real signing, sending, and on-chain inclusion are unproven for this release. See [Verification status and honest limitations](#verification-status-and-honest-limitations).
- Simulation is not a guarantee of fill-time results. Between simulation and execution there can be program upgrades, configuration changes, oracle/price moves, interest accrual, or concurrent operations.
- The CLI is a tool, not financial advice; it does not guarantee transaction success, profitability, or protection from liquidation.
- Only `mainnet-beta` is supported for live reads and writes. `devnet` and `testnet` are rejected before any HTTP or RPC request.

## Simulate-first default

- Running any of `deposit-collateral`, `withdraw-collateral`, `repay`, or `borrow` with no mode flag is fully equivalent to `--simulate-only`.
- Default and `--simulate-only` read a single RPC endpoint, build the plan, estimate fees and rent, run exactly one `simulateTransaction`, output one `tx-output/v2` document, and finish. They do not sign, do not send, do not connect a signer, and do not open the signer socket (even if `--signer-socket` or `UNICLAVIGER_SIGNER_SOCKET` is set). They never call `sendTransaction` or `getSignatureStatuses`.
- Simulation-only still submits the public wallet address, market/obligation/reserve addresses, and transaction intent to the selected RPC endpoint (default `https://api.mainnet-beta.solana.com`). Users who require RPC privacy should configure their own endpoint; endpoint precedence is `--rpc-url` > `UNICLAVIGER_RPC_URL` > the built-in default, with first non-blank invalid candidate failing without fallback.
- `--portfolio-url`/`UNICLAVIGER_PORTFOLIO_URL` and `--metrics-url`/`UNICLAVIGER_METRICS_URL` are only for read-only `query`/`positions`; they are not write or simulation endpoints.

## Explicit confirmation flow

Real execution cannot be reached automatically or by a single flag:

1. Run the original command with default or `--simulate-only` and inspect the `tx-output/v2` report.
2. For an executable non-restricted plan, the report includes a 64-hex `confirmationDigest` and `expiresAt`. The confirmation digest domain is `kamino-write-confirmation/v2`, a SHA-256 of the canonical v2 payload binding policy version `2`, operation, network/scope, wallet/expected signer, market, obligation or creation details, reserve, mint/decimals/token programs, amount/unit, accounts/instructions, quote, fees/rent bounds, risk, nonce, and deadline.
3. The preview TTL is fixed at 300000 ms (300 seconds): `expiresAt = issuedAt + 300000 ms`. Expiry at or after 300 seconds (`now >= expiresAt`) and clock regression (backward time, `now < issuedAt`) are rejected. Reports warn with `PreviewExpiresIn300Seconds`. Execution does not reset the TTL or change the nonce (`no TTL reset`).
4. Previews are stored locally at `position-previews/v2/<digest>.json` with 0700 directories, 0600 files, inter-process lock, exclusive create/atomic replace, and revision CAS. Only one process can claim a preview successfully.
5. The user must explicitly confirm the exact digest. Real submission then requires rerunning the exact original command and parameters plus **both** `--execute` and `--confirm-digest <64 hex>` (the only send syntax is `--execute --confirm-digest <64 hex>`).
6. There is no `--yes`, no TTY confirmation, no stdin authorization, no environment-variable authorization, no single-flag form, and no mode that skips simulation. A lone `--execute` or lone `--confirm-digest`, mixing with `--simulate-only`, duplicates, or unknown flags are rejected at parse time (exit 2). The legacy TTY confirmation and single `--confirm-digest` (old digest) flows are invalid and old v1 digests are no longer valid (`tx-preview/v1`/`tx-output/v1` outputs are replaced by `tx-output/v2`). Legacy scripts must regenerate a v2 preview.
7. On execution, the CLI reloads and validates the original preview (status, digest, payload bytes, original deadline, clock), replans and re-simulates with a fresh blockhash, verifies the signer identity over the sign socket, CAS-claims the preview once, signs one exact message, verifies the signature locally, freezes the signed bytes, and sends once. A preview that is missing, corrupted, expired, consumed, or mismatched yields `needs_preview` (`submitted=false`, no signature, exit 1) and requires a fresh simulation and fresh confirmation.

## Signer boundary

`uniclaviger` (CLI Host) and `uniclaviger-signer` (Signer Host) are two independent binaries and processes:

- **CLI Host**: handles public parameters, account reads, planning, digests, simulation, explicit execution, and reports. It never reads key files or passphrases, does not accept key paths or passphrases, does not link OpenSSL or a key parser, does not connect to the control socket, and does not touch the OS keychain. In execute mode it connects only to the local Unix sign socket for `GetIdentity` / `SignMessage`.
- **Signer Host**: owns the encrypted key file, OpenSSL EVP Ed25519 decryption/signing, the in-memory unlocked cache, the control socket, and audit. It does not depend on the CLI Host, does not run queries, does not connect to Portfolio/KLend/the network, and does not send transactions.
- **Socket separation**: both sockets live in a local 0700 directory with 0600 socket files and peer UID checks; no TCP listener exists. The sign socket accepts only `GetIdentity`/`SignMessage`; the control socket accepts only `Unlock`/`Lock`/`Status`. `uniclaviger` never connects to the control socket.
- **Key file**: regular file (not a symlink), owned by Signer Host effective UID, 0600, absolute path, parent directory 0700, ≤64 KiB; encrypted PKCS#8 v1 PEM containing a single Ed25519 key whose public key matches `--public-key`.
- **Passphrase**: read only by `uniclaviger-signer unlock` from `/dev/tty` (echo disabled) or an inherited numeric fd; never accepted via argv, environment, or file path; zeroized immediately at both ends after the single control request. No passphrase is ever stored in config, logs, fixtures, or reports. The optional macOS-only helper `skills/uniclaviger-signer/scripts/keychain-unlock.py` may retrieve a fixed Keychain generic password item and pass it to that inherited fd; it does not run inside the CLI or signer binary, prints no secrets, and fails closed on missing/locked Keychain, socket, timeout, or unlock errors.
- **Cache lifecycle**: starts `Locked`; explicit lock, idle timeout (default 300 seconds, range 1–86400), SIGTERM/SIGINT, or key-file metadata change drops the key and returns to `Locked`. Only a successful signature resets the idle deadline. Failed unlocks trigger cooldown (default 5 attempts, 30 seconds). The `hardware` provider is reserved and fails closed; no hardware wallet or OS keychain signer provider exists. The optional macOS helper uses Keychain only for passphrase retrieval and does not alter lock state; unlocking still does not authorize a transaction.
- **Core dumps / mlock**: Signer Host disables core dumps (`RLIMIT_CORE=0`) at startup and attempts best-effort `mlock` on the passphrase buffer.

See [docs/signing/README.md](signing/README.md), [docs/signing/signer-host.md](signing/signer-host.md), [docs/signing/key-generation.md](signing/key-generation.md), and [docs/signing/limits.md](signing/limits.md).

## Restricted Scope and Farm plans

- Outside the single verified market/reserve execution allowlist below, when any deposit, borrow, non-target reserve, or new target depends on Scope oracle pricing, or when the existing-position stale/Farm extension applies, the plan's usage is capped at **`SimulationOnly`**.
- Supported Scope pricing is only the verified single-segment spot/TWAP shape (`scope-types 1.0.0`, feed owner `HFn8GnPADiny6XqUoWE8uRPPxb29ikn4yTuPa9MF2fWJ`, 28,712 bytes, discriminator `598076dd0648b492`); TWAP is optional only in the KLend token-info form `max_twap_divergence_bps == 0`, which still requires and validates the single-segment spot chain and spot freshness checks. Multi-segment, Switchboard, mixed sources, or other shapes are rejected. Price freshness uses only the Clock in the same final batch B.
- A `SimulationOnly` simulation succeeds with exit 0, `status=simulated`, `submitted=false`, `signature=null`, `confirmationDigest=null`, `expiresAt=null`, `nextAction=null`, `warnings` containing `SimulationOnly`, and writes no executable preview. It does not open a signer, does not send, and does not query signature status.
- **Verified-market execution allowlist:** existing positions on exact market `Btu8835QDYgdTnMJJBSidbfQhrZzryZbMhCpty6h6Xdk`, target USDC reserve `5rvXFUUZp1JsJ3bhJUYwWC2bEzo6WEnmAXZ9vnku9dDR`, Scope feed `3t4JZcueEzTbVP6kLxXrL3VpWx45jDer4eqysweBchNH` may use `ExecuteAllowed` instead of `SimulationOnly` only when the KLend planner verifies the exact market/reserve binding, single existing reserve/Scope role, TWAP-disabled single-segment spot shape (`max_twap_divergence_bps == 0`, chain `[13, 65535, 65535, 65535]`), exact feed owner/length/discriminator/non-executable account traits in the same batch B, and no Pyth/Switchboard/Farm configuration. Stale refresh of that reviewed obligation/reserve without Farm sync may execute through the normal explicit confirmation gate; every other new-position, non-target, stale/Farm, other-market/reserve/feed, TWAP-enabled, multi-segment, Switchboard or mixed Scope case remains fail-closed (`SimulationOnly` or refusal). The allowlist changes only the usage ceiling; digest/TTL, preview CAS, replan/re-simulate, signer identity, single-sign/no-resign, fees/rent, liquidity and risk checks are unchanged. If a re-plan no longer matches the allowlist, execution returns `ExecutionDisabled` before signing.
- Re-planning into a Scope or stale/Farm restricted plan with an old valid non-Scope confirmation returns `ExecutionDisabled` (exit 1) before signing, with zero signer/sign/send/preview/status effect. For all markets outside the single verified pair, all Scope or stale/Farm restricted plans are `SimulationOnly`; explicit mainnet execution is available only for non-Scope plans outside that narrow verified Scope exception.
- No Farm Init is supported and there are no standalone Farm operations (no stake, unstake, claim, or reward command). UserState must already exist and be delegated; a configured target debt farm is rejected for `repay`/`borrow` with `UnsupportedConfiguration`.

## "Unknown" outcomes and no re-signing

- Only `confirmed` or `finalized` with `err=null` may produce `confirmed` (`submitted=true`, exit 0). `processed` is never treated as filled.
- An explicit on-chain error is `failed` (`submitted=true`, signature retained). An explicit pre-send rejection is `rejected` (`submitted=false`, no signature).
- Timeout, contradictory response, not-found, exhaustion, or any uncertain send is `unknown` (`submitted=null`, local signature retained). `unknown` records are retained for lookup even beyond the preview TTL. First query `getSignatureStatuses` (`searchTransactionHistory: true`) with that same local signature before deciding; **never automatically re-sign** or switch transactions. Only `status=confirmed` may be booked as success.
- After signing, `sendTransaction` is called once and only explicit resends of the same frozen bytes are allowed (at most two additional sends, never re-signing, rebuilding, changing blockhash, or switching transactions).

## Privacy and sensitive data

- Never ask a user to paste secret keys, seed phrases, or passphrases into chat, issues, pull requests, CLI arguments, environment variables, or repository files. Passphrase entry belongs only to `uniclaviger-signer unlock` via `/dev/tty` or an inherited fd, or to the optional macOS Keychain helper in [docs/signing/signer-host.md](signing/signer-host.md), which reads a fixed Keychain item in memory and passes it over an anonymous pipe fd.
- Reports, errors, help, and audit events never contain secret keys, passphrases, RPC credentials, raw RPC bodies, sensitive URL query data, socket paths, or complete signed transactions. Output projection scans for sensitive strings before writing and rejects the whole output on a match.
- The RPC endpoint sees the public wallet address and transaction intent even in simulation-only mode. Read-only queries send the public wallet address to the configured RPC, Portfolio, and Metrics endpoints. Do not send secrets to endpoints you do not trust.
- The local binding store contains only public addresses and revisions, never key material.

## Verification status and honest limitations

### What is verified

- Default `cargo test --locked --workspace --all-targets` is fully offline: no network, no real keys, no keychain, no signing, no sending, no `getSignatureStatuses`. It covers binding, read-only query gaps and conflicts, position planning/acceptance, confirmation digest/TTL/preview/claim, single-sign/no-resign execution, sensitive-output scanning, binary/dependency/source boundaries, and block/spend arithmetic using public captures and synthetic replay fixtures.
- Scope, stale/Farm, and output migration evidence is documented in [docs/position-scope.md](position-scope.md), [docs/position-stale-farm.md](position-stale-farm.md), and [docs/position-output-migration.md](position-output-migration.md). Synthetic replay scripts are explicitly marked `synthetic: true` and never represent mainnet success.
- The manual mainnet smoke (`UNICLAVIGER_RUN_MAINNET_SMOKE=1`, `#[ignore]`) is read-only query and unsigned `simulateTransaction` observation only. It must not be included in CI or a release gate; early refusal is marked `status=incomplete_simulation`, program `err` is `status=simulation_failed`, and only `SimulationOutcome::Passed` prints `status=passed`. It performs no key reads, no signer connection, no signing, no sending; `cargo test` exit 0 itself is not success evidence.

### Mainnet observation so far

- T48 recorded public mainnet **unsigned simulation** results on the original sample target: `withdraw-collateral --collateral-base-units 1000` and separate `deposit-collateral --liquidity-base-units 100` succeeded (exit 0, `status=simulated`, `submitted=false`, `signature`/`confirmationDigest`/`expiresAt`/`nextAction` all `null`, warnings include `SimulationOnly`, zero signer/send/status, no preview written, exactly one `simulateTransaction`, Farm readback passed).
- Other original cases refused with complete reports and zero simulation/sign/send/preview: `deposit-collateral 1000` → `InsufficientAmount`, `repay 1000` → `NoDebt`, `borrow 1000` → `NetValueRemainingTooSmall` (exit 1).
- Verified-market public mainnet **unsigned simulate-only** observation on market `Btu8835QDYgdTnMJJBSidbfQhrZzryZbMhCpty6h6Xdk`, reserve `5rvXFUUZp1JsJ3bhJUYwWC2bEzo6WEnmAXZ9vnku9dDR`, obligation `2CepNy1SYr4eVAryUB8ReMoWTRMH6jCQX2EhpbhEBZpw`: `withdraw-collateral --collateral-base-units 100` returned exit 0, `status=simulated`, `submitted=false`, `signature=null`, a 64-hex `confirmationDigest`, `expiresAt`, `warnings=["PreviewExpiresIn300Seconds"]` (no `SimulationOnly`), one local preview record, zero signer/send/status, while `--all` returned exit 1 `refused` with `error=InsufficientLiquidity` and zero transaction RPC. This is still unsigned simulation evidence, not real signing/sending/on-chain inclusion.
- **Mainnet real signing/sending/on-chain inclusion is still unproven.** Successful mainnet unsigned simulation (T48) is not verified real signing/sending. The explicit non-Scope execution path and the single verified Scope market/reserve allowlist exist in the reviewed production CLI entry point, but neither has been demonstrated with real mainnet signing and inclusion. Treat real execution as experimental.

### Simulation versus actual fill

- The simulated report is based on the state observed at the simulated slot. Between simulation and execution there may be program upgrades, configuration changes, oracle/price moves, interest accrual, or concurrent operations; the executed transaction may fail or produce different results.
- The V2 borrow/repay main instructions carry only `N`; there is no generic on-chain rate/LTV/deadline cap in the protocol instruction. Atomic protection against all fill-time changes is not guaranteed; use small amounts and verify results before larger operations.
- A successful simulation is not proof of profitability, safety, or on-chain inclusion.

### Signer and host limitations

- **Same-UID trust domain**: while unlocked, the decrypted key resides in Signer Host process memory. A same-UID malicious program that can read process memory, attach a debugger, or access the sign/control sockets is not fully defended against. Idle timeout, explicit lock, and disabling core dumps shorten exposure but are not equivalent to a hardware wallet or per-signature passphrase entry. For stronger isolation, run Signer Host as a separate OS user.
- **Passphrase briefly in memory/socket**: unlock client and Signer Host briefly hold the passphrase in zeroizing buffers; same-UID processes may observe memory or socket buffers at that moment.
- **Control socket same-UID access**: a same-UID program can send `Lock`/`Status` or `SignMessage` while unlocked (still subject to protocol limits, digest, and network). The Signer Host itself does not verify a CLI-side user confirmation UI.
- **Swap/hibernation/backup**: the project cannot prevent OS swap, hibernation to disk, or user backups of the encrypted key file. Use full-disk encryption, protect backups, and use a strong passphrase.
- **Encryption parameters not enforced**: no PBKDF2 iteration minimum or specific KDF is enforced; use modern PBES2 (AES-256-CBC/scrypt) with a strong passphrase as described in [docs/signing/key-generation.md](signing/key-generation.md).
- **OpenSSL dependency**: Signer Host links the system/build OpenSSL (1.1.1+ with Ed25519). Missing or unsupported OpenSSL fails closed.
- **No hardware wallet or OS keychain signer provider**: `hardware` provider and error codes are reserved and fail closed. No keychain signer provider, TPM, or hardware signer is implemented. The optional macOS Keychain unlock helper only supplies the passphrase to `uniclaviger-signer unlock` over an inherited fd; its Keychain ACL/login-keychain behavior and Python process memory remain same-UID trust-domain risks, and real Keychain prompt/ACL behavior is not covered by default tests (which use a fake `security` shim).
- **Local sockets only**: no TCP listener and no remote signing service. Socket directory 0700, socket files 0600, peer UID checked.
- **No standalone Farm support**: no stake/unstake/claim/reward commands; Farm V2 sync is only automatic and simulation-only.

### Required confirmation rules for collaborators

- `first borrow of a new reserve` is allowed on an existing collateralized obligation, but `borrow` never auto-creates an obligation.
- `repay` is a fixed-amount, fixed-cap repayment; `repay --all` is unsupported and rejected.
- The default and `--simulate-only` do not sign and do not send, and do not open the signer socket.
- Only `status=confirmed` (on-chain `confirmed`/`finalized` with `err=null`) may be booked; for `unknown`, first query `getSignatureStatuses` with the report `signature`; never automatically re-sign.
- Reports never contain sensitive material; sensitive output is scanned before projection.

## Reporting vulnerabilities

Follow [SECURITY.md](../SECURITY.md). Report signing, key handling, socket isolation, confirmation digest, and transaction authorization vulnerabilities privately through GitHub Security Advisories for `Uniterra-Solutions/uniclaviger`; do not open public issues.
