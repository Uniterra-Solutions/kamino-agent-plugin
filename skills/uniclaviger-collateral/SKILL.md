---
name: uniclaviger-collateral
description: "Manage Kamino collateral with uniclaviger deposit-collateral and withdraw-collateral only: simulate-only by default, Vanilla obligation creation on deposit, withdraw amount or --all closing warning, mainnet-beta-only inputs, Scope/SimulationOnly boundaries including the single verified market execution allowlist, and explicit digest confirmation for real execution. Use when depositing or withdrawing collateral on an existing Kamino obligation."
license: "MIT"
compatibility: "macOS and Linux; requires the uniclaviger CLI on PATH. Signed execution additionally requires an unlocked independent uniclaviger-signer."
metadata:
  author: "Uniterra Solutions"
  version: "0.2.0"
  tags: "uniclaviger, collateral, deposit, withdraw, solana, simulate-only"
  related-skills: "uniclaviger-account-binding, uniclaviger-debt, uniclaviger-signer, uniclaviger-portfolio"
---

# Uniclaviger Collateral Management

Use this skill only for the two collateral commands: `deposit-collateral` and `withdraw-collateral`.

## What this covers

- `uniclaviger deposit-collateral --market <account> --reserve <account> --liquidity-base-units <N>`
- `uniclaviger withdraw-collateral --market <account> --reserve <account> (--collateral-base-units <N> | --all)`
- Target selection: explicit `--obligation`, or a full wallet-owned obligation scan in the market; deposit-only Vanilla obligation creation when no obligation exists and `--obligation` was omitted.
- Wallet selection: explicit `--wallet` overrides the local binding for this invocation without changing it; otherwise the current scope binding is used.
- Canonical base-unit amounts (`1..=18446744073709551614`), quotes, fees, rent, projected risk, simulation evidence, and `tx-output/v2` output.
- Default simulate-only behavior and the explicit `--execute --confirm-digest <64 hex>` confirmation gate.

## What this does not cover

- `repay` or `borrow`; use `uniclaviger-debt`.
- `query`/`positions`, binding management, or signer host setup; use `uniclaviger-portfolio`, `uniclaviger-account-binding`, or `uniclaviger-signer`.
- Standalone farm operations. The CLI has no stake, unstake, claim, or reward command. Existing delegated collateral Farm V2 sync is an automatic, simulation-only extension inside the existing-position Scope path described below; there is no Farm Init or separate Farm command. Farm configuration is never part of the single verified-market Scope execution allowlist.
- Other networks, hardware wallets, OS keychain integration, or key/passphrase handling. Never ask for a private key, seed phrase, or passphrase in chat or CLI arguments.
- Automatic liquidation, risk calculations outside the CLI, or digest construction; always let `uniclaviger` compute and report them.

## Prechecks

1. CLI installed (`uniclaviger --version`) and machine has network access to a single valid mainnet RPC endpoint.
2. Only `mainnet-beta` is accepted. `--network devnet`/`testnet` is a syntax error (exit 2) before any I/O.
3. Choose the local scope: `--config <id>` (default `default`) and `--network mainnet-beta`.
4. Determine the wallet: pass a full public `--wallet <address>` or bind one first (`uniclaviger-account-binding`). A write command without either fails before signing.
5. Know the exact Base58 account addresses for `--market`, `--reserve`, and optionally `--obligation`, plus the reserve's liquidity mint and decimals. The CLI does not have a market or reserve discovery command; do not guess addresses.
6. Understand obligation selection:
   - With `--obligation <account>`, it must exist, be owned by the wallet, and belong to `--market`; otherwise the command refuses (`ObligationNotFound`, ownership/market mismatch codes).
   - Without `--obligation`, the CLI scans wallet-owned obligations in the market. Exactly one is used; more than one returns `MultipleObligationsInMarket` and requires explicit `--obligation`; an incomplete scan returns `ObligationDiscoveryIncomplete` and is never treated as zero.
   - Zero obligations allows atomic Vanilla obligation creation only for `deposit-collateral` when `--obligation` is omitted (`tag=0, id=0, seed1=seed2=default`, plus `UserMetadata` when needed). `withdraw-collateral` never creates an obligation.
7. For deposit: wallet must hold the underlying token in the source token account; deposit quote uses protocol floor/ceil rounding and reports `actualLiquidity` and `mintedCollateral`. For withdraw: `--collateral-base-units <N>` is cToken base units, while `--all` means all existing cTokens for that reserve, not a computed safe maximum.
8. Amount grammar: `--liquidity-base-units` for deposit, `--collateral-base-units` or `--all` for withdraw; canonical ASCII decimal `1..=18446744073709551614` for explicit amounts. Leading zeros, signs, decimals, exponential notation, whitespace, overflow, or `u64::MAX` are rejected (exit 2).
9. Fees and size limits enforced by the CLI: network fee <= 5,000 lamports, rent <= 10,000,000 lamports, single v0 transaction <= 1,232 bytes. Rent and fee failures refuse before signing.
10. Signer is not needed for simulate-only. For real execution later, `uniclaviger-signer` must be installed, served, unlocked, and configured with a public key equal to the wallet; use `uniclaviger-signer` skill. `--signer-socket <path>` (or `UNICLAVIGER_SIGNER_SOCKET`) is resolved only in execute mode; path must be absolute, <= 107 bytes, no whitespace/NUL.

## Simulation-first and explicit confirmation

This workflow is mandatory for both collateral commands.

1. **Default is simulate-only.** Running the command with no mode flag is identical to `--simulate-only`. It reads the single RPC endpoint, plans, estimates fee/rent, performs exactly one `simulateTransaction`, writes one `tx-output/v2` document, and exits without signing or sending. It does not read, resolve, or open any signer socket even if `--signer-socket` or `UNICLAVIGER_SIGNER_SOCKET` is set, and it does not call `sendTransaction` or `getSignatureStatuses`.
2. **Inspect the simulated report before asking for execution.** Use `--json` for parsing. Check `schemaVersion: "tx-output/v2"`, `command`, `mode: "simulate"`, `status: "simulated"`, `submitted: false`, `signature: null`, `command`/`amount`/`quote`/`fees`/`rent`/`risk`/`simulation`/`warnings`/`confirmationDigest`/`expiresAt`/`error`/`nextAction`/`missingReasons`. Summarize the quote, fees, rent, projected risk, warnings, and expiration to the user. For deposit also check whether a Vanilla obligation would be created and its rent/metadata fields. For withdraw `--all` check `quote.closesObligation` and any close warning.
3. **Confirmation digest and TTL.** A normal executable simulation returns a 64-hex `confirmationDigest` and RFC3339 UTC `expiresAt`; the fixed TTL is 300000 ms (300 seconds), `expiresAt = issuedAt + 300000 ms`. The digest binds policy version 2, operation, network/scope, wallet/expected signer, market, obligation or creation details, reserve, mint/decimals, amount, accounts/instructions, quote, fees/rent bounds, risk and nonce. The preview is stored locally under `position-previews/v2/<digest>.json` with a 300-second expiry; expiry at or after `expiresAt` and clock regression are rejected, and execution never resets the TTL. Warnings include `PreviewExpiresIn300Seconds`.
4. **Real submission requires the user's explicit confirmation of the digest.** Never execute on your own initiative. Ask the user to review the simulated report and explicitly confirm the digest. Only after that, rerun the **exact same command and parameters** plus **both** `--execute` and `--confirm-digest <64 hex>`. There is no `--yes`, no TTY/stdin/environment authorization, and no single-flag or mixed-mode form; `--confirm-digest` without `--execute`, `--execute` without `--confirm-digest`, or mixing either with `--simulate-only` is rejected at parse time (exit 2). There is no flag that skips simulation.
5. **Execute behavior.** Each execute reloads the original preview, verifies digest/payload/status/expiry and clock, replans and re-simulates with a fresh blockhash, checks the signer identity over the sign socket only (protocol v1, provider `openssl`, network `mainnet-beta`, state `unlocked`, Ed25519 public key equal to wallet), CAS-claims the preview once, signs one exact message, verifies the signature locally, freezes the signed bytes, calls `sendTransaction` once, and then checks `getSignatureStatuses` (`searchTransactionHistory: true`). It never re-signs or swaps the transaction. `--execute` alone on a Scope/restricted plan returns `ExecutionDisabled` (exit 1) before any signer/sign/send/preview mutation.
6. **Scope and stale/Farm restriction — SimulationOnly, with one verified-market allowlist.** Outside the single verified allowlist below, if any deposit, borrow, non-target reserve, or new target depends on a Scope oracle, the plan's usage is capped at `SimulationOnly`. Supported Scope is verified single-segment spot/TWAP pricing and the KLend token-info form with TWAP disabled (`max_twap_divergence_bps == 0`), which still requires a valid single-segment spot chain and spot freshness/heuristic/usage checks; multi-segment, mixed, or Switchboard forms are refused. A `SimulationOnly` simulation exits 0 with `status: "simulated"`, `submitted: false`, `signature: null`, `confirmationDigest: null`, `expiresAt: null`, `nextAction: null`, `warnings` containing `SimulationOnly`, and **no executable preview is written**. Even a previously valid non-Scope confirmation that replans into a non-allowlisted Scope/restricted plan is refused with `ExecutionDisabled` (exit 1) before signing. Existing-position stale single-segment Scope reserves and existing delegated collateral Farm V2 sync may be allowed only in this simulation-only path, with no Farm Init and no standalone farm command; unsupported stale/non-Scope/Farm cases are refused.
   - **Verified-market execution allowlist:** existing positions on exact market `Btu8835QDYgdTnMJJBSidbfQhrZzryZbMhCpty6h6Xdk`, target USDC reserve `5rvXFUUZp1JsJ3bhJUYwWC2bEzo6WEnmAXZ9vnku9dDR`, and Scope feed `3t4JZcueEzTbVP6kLxXrL3VpWx45jDer4eqysweBchNH` may carry `ExecuteAllowed` only when the admission policy verifies, from KLend evidence/config facts, the exact market/reserve binding, one existing reserve/Scope role, TWAP-disabled single-segment spot shape (`max_twap_divergence_bps == 0`, chain `[13, 65535, 65535, 65535]`), same-batch feed owner `HFn8GnPADiny6XqUoWE8uRPPxb29ikn4yTuPa9MF2fWJ` / 28,712 bytes / discriminator `598076dd0648b492` / non-executable, and no Pyth/Switchboard/Farm configuration. Its reviewed stale obligation/reserve refresh without Farm sync is executable through this path. On match, default/`--simulate-only` still only simulates (no signer, send, or status) but the success report carries a 64-hex `confirmationDigest`, `expiresAt`, `nextAction`, warning `PreviewExpiresIn300Seconds` (no `SimulationOnly`), and one local preview record. Execution still requires the exact original parameters plus `--execute --confirm-digest <64 hex>` within the 300-second TTL and all replan/re-simulate/signer/preview/fee/rent/health/liquidity checks; a re-plan that loses allowlist traits returns `ExecutionDisabled` before signing. Normal liquidity checks are unchanged: where available liquidity is below the full position, `withdraw-collateral --all` returns `InsufficientLiquidity` instead of a digest. Every other market/reserve/feed (even the same Scope shape), new target, non-target reserve, Farm sync, TWAP-enabled/multi-segment/mixed/Switchboard shape, or stale/Farm case stays fail-closed.
7. **Unknown result rule.** Only `status: "confirmed"` (on-chain `confirmed` or `finalized` with `err=null`) may be booked as success; `processed` is never final. If status is `unknown` (`submitted: null` with a signature), keep the reported signature, do not re-sign, do not re-run execute as a retry, and check `getSignatureStatuses` for that same signature (`searchTransactionHistory: true`) before deciding. Chain failure is `failed` with a signature; pre-send refusal is `rejected` / `refused` / `needs_preview` / `simulation_failed` with no signature.
8. **State and no secrets.** Never ask for or handle a passphrase or private key in chat, CLI arguments, environment variables, or files. Passphrase entry belongs only to `uniclaviger-signer unlock` via `/dev/tty` or an inherited fd per the `uniclaviger-signer` skill.

## Examples

Always run the simulate-only step first and inspect the result.

```sh
# Deposit: simulate-only is the default (no signer needed)
uniclaviger deposit-collateral \
  --market 7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF \
  --reserve D6q6wuQSrifJKZYpR1M8R4YawnLDtDsMmWM1NbBmgJ59 \
  --wallet Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r \
  --liquidity-base-units 100 \
  --network mainnet-beta --config default --json

# Explicit simulate-only is equivalent
uniclaviger deposit-collateral \
  --market 7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF \
  --reserve D6q6wuQSrifJKZYpR1M8R4YawnLDtDsMmWM1NbBmgJ59 \
  --obligation FWNcAvZnAqR8LAjv7YSjKtRq9MYieuNvxXMseLZRqFNh \
  --wallet Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r \
  --liquidity-base-units 100 \
  --network mainnet-beta --simulate-only --json

# Withdraw a specific collateral base-unit amount
uniclaviger withdraw-collateral \
  --market 7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF \
  --reserve D6q6wuQSrifJKZYpR1M8R4YawnLDtDsMmWM1NbBmgJ59 \
  --obligation FWNcAvZnAqR8LAjv7YSjKtRq9MYieuNvxXMseLZRqFNh \
  --wallet Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r \
  --collateral-base-units 1000 \
  --network mainnet-beta --json

# Withdraw all cTokens for this reserve; inspect quote.closesObligation
uniclaviger withdraw-collateral \
  --market 7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF \
  --reserve D6q6wuQSrifJKZYpR1M8R4YawnLDtDsMmWM1NbBmgJ59 \
  --obligation FWNcAvZnAqR8LAjv7YSjKtRq9MYieuNvxXMseLZRqFNh \
  --wallet Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r \
  --all --network mainnet-beta --json
```

The example addresses are public sample values from the README. Actual acceptance depends on current on-chain state; some amounts are refused with a fixed error code. Never present a refusal as success or as an empty position.

After the user explicitly confirms the exact digest from a non-restricted `simulated` report, execute with identical parameters plus the pair:

```sh
uniclaviger deposit-collateral \
  --market 7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF \
  --reserve D6q6wuQSrifJKZYpR1M8R4YawnLDtDsMmWM1NbBmgJ59 \
  --wallet Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r \
  --liquidity-base-units 100 \
  --network mainnet-beta --config default --json \
  --execute --confirm-digest <64-hex-digest-from-the-simulated-report> \
  --signer-socket "$HOME/.uniclaviger-signer/sign.sock"
```

The CLI host does not read keys or passphrases; it only connects to the sign socket in execute mode. Signer setup, unlock, lock, and status are documented in `uniclaviger-signer` and `docs/signing/`.

## Output and exit codes

- One `tx-output/v2` document per business invocation, text or JSON from the same sealed report. Required fields include `schemaVersion`, `policyVersion`, `command`, `mode`, `status`, `submitted`, `signature`, `network`, `wallet`, `expectedSigner`, `market`, `obligation`, `action`, `reserve`, `mint`, `amount`, `accounts`, `quote`, `fees`, `rent`, `totalRentLamports`, `risk`, `simulation`, `warnings`, `confirmationDigest`, `expiresAt`, `error`, `nextAction`, `missingReasons`.
- `status` values: `simulated`, `confirmed`, `refused`, `simulation_failed`, `needs_preview`, `failed`, `rejected`, `unknown`.
- Exit codes: `simulated` and `confirmed` are 0; every other business status is 1. Syntax errors and invalid flags/values write only stderr and exit 2; `--help`/`-h` exits 0.
- `submitted`: `false` = not sent, `true` = accepted/sent with signature, `null` = delivery unknown. `submitted=false` with a signature is not success; `unknown` keeps a local signature.
- Early refusal may have nullable identity fields (`wallet`, `market`, `obligation`, `action`, `reserve`, `mint`, `amount`, `quote`, etc.) and `missingReasons` explains every missing field. Do not assume all fields are strings.
- Reports never contain private keys, passphrases, RPC credentials, raw URL query secrets, socket paths, or signed transaction bytes.

## Error handling

- Syntax/input errors (exit 2, stderr only, no RPC): missing/duplicate/unknown flags, missing `--market`/`--reserve`, amount outside canonical grammar, mixing `--liquidity-base-units` with withdraw, passing `--all` to deposit or repay, an invalid `--rpc-url`, non-mainnet network, invalid signer socket, mixing `--simulate-only` with execute/digest, single `--execute`/`--confirm-digest`, `--yes`. Fix arguments and re-run simulation; never retry by loosening rules.
- Business refusals (exit 1, complete report, use `error` fixed code + `nextAction` + `missingReasons`):
  - Read/resolve: `InvalidRpcUrl`, `SnapshotIncomplete`, `ObligationNotFound`, `ObligationOwnerMismatch`, `ObligationMarketMismatch`, `MultipleObligationsInMarket`, `ObligationDiscoveryIncomplete`, `ObligationPdaOccupied`, `UserMetadataInvalid`, `RentEstimateUnavailable`, `InsufficientRentBalance`, `UnsupportedConfiguration`, `PriceInvalid`, `ReserveStale`, `ObligationStale`, `ReserveObsolete`, `ReserveVersionMismatch`, `ReserveEmergencyMode`.
  - Plan/quote: `InsufficientAmount`, `SourceTokenAccountMissing`, `DestinationTokenAccountUnavailable`, `DepositLimitExceeded`, `DepositDisabledOutsideElevationGroup`, `SameElevationGroupMismatch`, `MaxReservesAsCollateral`, `WorseLtvBlocked`, `NetValueRemainingTooSmall`, `WithdrawWouldViolateHealth`, `WorseLtvThanUnhealthyLtv`, `InsufficientLiquidity`, `WithdrawQueueRequired`, `WithdrawalCapReached`, `ObligationCollateralEmpty`, `ObligationInObsoleteReserve`, `InconsistentElevationGroup`, `BoundsExceeded`, `AmountOutOfBounds`, `CollateralStakedInFarm`.
  - Compile/simulate: `TransactionTooLarge`, `FeeUnavailable`, `FeeExceeded`, `SimulationFailed`.
  - Preview/execute/sign: `PreviewUnavailable`, `PreviewConsumed`, `ConfirmationRequired`, `ConfirmationDigestMismatch`, `ConfirmationExpired`, `ExecutionDisabled`, `SignerUnavailable`, `SignerLocked`, `SignerIdentityMismatch`, `SignerProviderUnsupported`, `HardwareSignerUnavailable`, `SignerDenied`, `BlockhashExpired`, `ExpiredBeforeBroadcast`, `InvalidSignature`.
  - Submit/status: `SubmitRejected`, `SubmitUnknown`, `NotConfirmed`, `ObligationClosed`.
- `status: "needs_preview"` means the preview is missing, corrupted, expired, already consumed, or mismatched. Run a fresh simulation to obtain a new digest and ask the user again; never edit or forge the preview.
- `status: "unknown"` means delivery is uncertain and a local signature is retained. Do not re-sign or re-run execute; inspect the same signature through `getSignatureStatuses` (`searchTransactionHistory: true`) before any decision.
- If the user has not confirmed the exact 64-hex digest and the report is within its 300-second TTL, stay in simulate-only and ask for confirmation. Never submit on a stale digest, altered parameters, or a `SimulationOnly` report with null digest.
