---
name: uniclaviger-debt
description: "Manage Kamino debt with uniclaviger borrow and repay only: simulate-only by default, borrow on an existing collateralized obligation including first borrow of a new reserve, fixed-cap repay without --all, mainnet-beta-only inputs, Scope/SimulationOnly boundaries including the single verified market execution allowlist, and explicit digest confirmation for real execution. Use when borrowing or repaying a Kamino obligation."
license: "MIT"
compatibility: "macOS and Linux; requires the uniclaviger CLI on PATH. Signed execution additionally requires an unlocked independent uniclaviger-signer."
metadata:
  author: "Uniterra Solutions"
  version: "0.2.0-beta.1"
  tags: "uniclaviger, debt, borrow, repay, solana, simulate-only"
  related-skills: "uniclaviger-account-binding, uniclaviger-collateral, uniclaviger-signer, uniclaviger-portfolio"
---

# Uniclaviger Debt Management

Use this skill only for the two debt commands: `borrow` and `repay`.

## What this covers

- `uniclaviger borrow --market <account> --reserve <account> --liquidity-base-units <N>`
- `uniclaviger repay --market <account> --reserve <account> --liquidity-base-units <N>`
- `borrow` on a wallet-owned existing obligation that already has collateral (`V > 0`); it may first borrow a new reserve if the debt slot is free, but never creates a new obligation.
- `repay` is a fixed-cap repayment; `--liquidity-base-units <N>` is the maximum debit cap, not an exact-total or `--all` close. `repay --all` does not exist and is rejected.
- Target selection via explicit `--obligation` or a full wallet-owned obligation scan; wallet via explicit `--wallet` or current scope binding.
- Canonical base-unit amounts, quotes, fees, rent, projected risk, simulation evidence, and `tx-output/v2` output.
- Default simulate-only behavior and the explicit `--execute --confirm-digest <64 hex>` confirmation gate.

## What this does not cover

- `deposit-collateral` or `withdraw-collateral`; use `uniclaviger-collateral`.
- `query`/`positions`, binding management, or signer host setup; use `uniclaviger-portfolio`, `uniclaviger-account-binding`, or `uniclaviger-signer`.
- Creating a new obligation automatically. `borrow` and `repay` require an existing wallet-owned obligation; only `deposit-collateral` can atomically create a Vanilla obligation, and only when no obligation exists and no `--obligation` was specified.
- Standing up a new debt reserve's debt farm or any standalone farm operation. The CLI has no standalone farm stake, unstake, claim, or reward command and no Farm Init; a configured target debt farm is refused for repay/borrow (`UnsupportedConfiguration`).
- Repaying another wallet's obligation, repaying all debt by alias, liquidations, loops, or strategies composed of multiple transactions.
- Other networks, hardware wallets, OS keychain integration, or key/passphrase handling. Never ask for a private key, seed phrase, or passphrase in chat or CLI arguments.
- Reimplementing risk, liquidation, or confirmation digest logic; always let `uniclaviger` compute and report it.

## Prechecks

1. CLI installed (`uniclaviger --version`) and network access to one valid mainnet RPC endpoint.
2. Only `mainnet-beta` is accepted. `--network devnet`/`testnet` is rejected at parse time (exit 2) before any I/O.
3. Choose scope: `--config <id>` (default `default`) and `--network mainnet-beta`.
4. Determine wallet: explicit public `--wallet <address>` overrides the local binding for this invocation without modifying it; otherwise the current scope binding is used. A write command with neither fails before signing.
5. Know exact Base58 addresses for `--market`, `--reserve`, and optionally `--obligation`, plus reserve mint/decimals. There is no market or reserve discovery command in this CLI; do not guess addresses.
6. Obligation selection:
   - `--obligation <account>` must exist, be owned by the wallet, and match `--market`; otherwise the command refuses (`ObligationNotFound`, owner/market mismatch codes).
   - Without `--obligation`, a full wallet-owned obligation scan in the market is performed: exactly one is used; zero obligations is refused for both `borrow` and `repay` (they never auto-create); more than one returns `MultipleObligationsInMarket` and requires explicit `--obligation`; incomplete scans return `ObligationDiscoveryIncomplete` and are never treated as zero.
7. Borrow prechecks: existing wallet obligation with collateral value `V > 0`; target reserve must be eligible for borrowing; a first borrow of a new reserve is allowed only if a debt slot is free, and a follow-up borrow must match existing debt slot terms (expiry, debt, referrer). `--liquidity-base-units <N>` is the exact net amount received by the wallet (`Exact(N)`, not adjustable); fees are protocol/origination/referral per quote; if the rate is nonzero the fee is computed by the protocol and reported. Rejects when borrow limit, available liquidity, cap, reserve disabled/obsolete/deleveraging, expiry, elevation group, utilization, or post-borrow health/LTV (`D0 >= V` or worse than unhealthy LTV) fail.
8. Repay prechecks: existing positive debt `d` in the same reserve; `--liquidity-base-units <N>` is the maximum debit cap; `settledDebt = min(N, d)`, `base = ceil(settledDebt)`, plus any applicable early repayment penalty, with `actualDebit = base + penalty`. `N` above the current repayable amount and `NoDebt` are refused. Repay does not change size, repay on behalf of others, create an obligation, create a source token account, or guarantee full closure. `--all` is invalid for repay.
9. Amount grammar: `--liquidity-base-units` is a canonical ASCII decimal in `1..=18446744073709551614`; leading zeros, signs, decimals, exponential notation, whitespace, overflow, and `u64::MAX` are rejected (exit 2). Units are base units, not human token amounts.
10. For repay, the wallet's source token account for the reserve liquidity mint must exist; repay does not create a missing source ATA (`SourceTokenAccountMissing`).
11. CLI fee/rent/size limits: network fee <= 5,000 lamports, rent <= 10,000,000 lamports, single v0 transaction <= 1,232 bytes. Rent/fee/quote bounds failures refuse before signing.
12. Signer is not needed for simulate-only. Real execution requires `uniclaviger-signer` served and unlocked with a public key equal to the wallet (`uniclaviger-signer` skill). `--signer-socket <path>` or `UNICLAVIGER_SIGNER_SOCKET` is only resolved/opened in execute mode; paths must be absolute, <= 107 bytes, with no whitespace or NUL.

## Simulation-first and explicit confirmation

This workflow is mandatory for both debt commands.

1. **Default is simulate-only.** With no mode flag (same as `--simulate-only`), the CLI reads the single RPC endpoint, plans, estimates fee/rent, calls `simulateTransaction` exactly once, writes one `tx-output/v2` document, and exits without signing or sending. It never opens, reads, or resolves a signer socket (even if `--signer-socket` or `UNICLAVIGER_SIGNER_SOCKET` is set), and never calls `sendTransaction` or `getSignatureStatuses`.
2. **Inspect the simulated report before asking for execution.** Prefer `--json`. Confirm `schemaVersion: "tx-output/v2"`, `command`, `mode: "simulate"`, `status: "simulated"`, `submitted: false`, `signature: null`, plus `amount`, `quote`, `fees`, `rent`, `risk` (before/after health and LTV), `simulation`, `warnings`, `confirmationDigest`, `expiresAt`, `error`, `nextAction`, and `missingReasons`. Explain the quote (`requestedCap`/`settledDebt`/`actualDebit`/penalty for repay; net borrow, fees, before/after risk for borrow), fee/rent totals, warnings, and expiry to the user before requesting confirmation.
3. **Digest and 300-second TTL.** A normal executable simulation returns a 64-hex `confirmationDigest` and RFC3339 UTC `expiresAt` with fixed TTL 300000 ms (300 seconds), `expiresAt = issuedAt + 300000 ms`. The digest is the SHA-256 of the canonical v2 payload binding policy version 2, operation, network/scope, wallet/expected signer, market, obligation, reserve, mint/decimals, amount, accounts/instructions, quote, fees/rent bounds, risk, and nonce. The preview lives locally at `position-previews/v2/<digest>.json` with a 300-second expiry; expiry at/after `expiresAt` and clock regression are rejected, and execution never extends the TTL. `PreviewExpiresIn300Seconds` appears in warnings.
4. **Real submission requires explicit user confirmation of the digest.** Never execute autonomously. Ask the user to review the simulated report and explicitly confirm the exact digest. Then rerun the **same command with the same parameters** plus **both** `--execute` and `--confirm-digest <64 hex>`. There is no `--yes`, TTY confirmation, stdin authorization, or environment authorization, no single-flag form, and no skipping simulation. A lone `--execute` or lone `--confirm-digest`, or mixing with `--simulate-only`, is syntax-rejected (exit 2).
5. **Execute behavior.** Execute reloads and validates the original preview (status, digest, payload bytes, original TTL/clock), replans and re-simulates with a fresh blockhash, checks signer identity on the sign socket only (protocol v1, provider `openssl`, network `mainnet-beta`, state `unlocked`, Ed25519 public key equal to wallet), CAS-claims the preview once, signs one exact message, validates the signature locally, freezes the signed bytes, sends once via `sendTransaction`, and checks `getSignatureStatuses` (`searchTransactionHistory: true`). It never re-signs or replaces the transaction. `--execute` on a non-allowlisted Scope/restricted plan returns `ExecutionDisabled` (exit 1) before signer/sign/send/preview changes; the single verified market/reserve allowlist below still requires the same explicit digest gate.
6. **Scope and stale/Farm restriction — SimulationOnly, with one verified-market allowlist.** Outside the single verified allowlist below, if any non-target reserve, new target, borrow, or deposit depends on a Scope oracle, the plan is capped at `SimulationOnly`. Verified single-segment spot/TWAP Scope pricing is supported, including the KLend token-info form with TWAP disabled (`max_twap_divergence_bps == 0`) that still requires a valid single-segment spot chain and spot freshness/heuristic/usage checks; multi-segment, mixed, or Switchboard configurations are refused. A `SimulationOnly` simulation succeeds with exit 0, `status: "simulated"`, `submitted: false`, `signature: null`, `confirmationDigest: null`, `expiresAt: null`, `nextAction: null`, `warnings` containing `SimulationOnly`, and **no preview file**. An old valid non-Scope confirmation that replans into a non-allowlisted Scope/restricted plan is refused with `ExecutionDisabled` (exit 1) before signing. Existing-position stale single-segment Scope reserves and existing delegated collateral Farm V2 sync may be admitted only in this simulation-only extension, with no Farm Init; for repay/borrow the target debt farm must be empty (a configured target debt farm is refused with `UnsupportedConfiguration`). There are no standalone farm operations. Other stale/non-Scope/Farm cases are refused.
   - **Verified-market execution allowlist:** existing positions on exact market `Btu8835QDYgdTnMJJBSidbfQhrZzryZbMhCpty6h6Xdk`, target USDC reserve `5rvXFUUZp1JsJ3bhJUYwWC2bEzo6WEnmAXZ9vnku9dDR`, Scope feed `3t4JZcueEzTbVP6kLxXrL3VpWx45jDer4eqysweBchNH`, TWAP-disabled single-segment spot shape (`max_twap_divergence_bps == 0`, index 13), reviewed same-batch feed traits, one existing reserve/Scope role, and no Pyth/Switchboard/Farm configuration may carry `ExecuteAllowed` (including its stale-only refresh without Farm sync). On match, default/`--simulate-only` still only simulates but returns a 64-hex `confirmationDigest`, `expiresAt`, `nextAction`, warning `PreviewExpiresIn300Seconds` (no `SimulationOnly`) and one local preview record; real execution still requires the exact original parameters plus `--execute --confirm-digest <64 hex>` within the 300-second TTL and all replan/re-simulate/signer/limits checks. Every other Scope/stale/Farm/new-target/non-target/unverified market or shape remains `SimulationOnly` or is refused.
7. **Unknown result rule.** Only `status: "confirmed"` (on-chain confirmed or finalized with `err=null`) is bookable success; `processed` is never final. `unknown` (`submitted: null`, signature retained) must not be re-signed or retried through a new execute; check the same signature with `getSignatureStatuses` (`searchTransactionHistory: true`) first. `failed` retains a signature for a chain error; `rejected`/`refused`/`needs_preview`/`simulation_failed` are not sent.
8. **No secrets in chat.** Never ask for a private key, seed phrase, or passphrase in chat, CLI args, environment, or files. Passphrase entry is only through `uniclaviger-signer unlock` (`/dev/tty` or inherited fd) per `uniclaviger-signer`.

## Examples

Always simulate first and inspect the report before asking for confirmation.

```sh
# Borrow simulate-only (default): request N liquidity base units
uniclaviger borrow \
  --market 7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF \
  --reserve 37Jk2zkz23vkAYBT66HM2gaqJuNg2nYLsCreQAVt5MWK \
  --obligation FWNcAvZnAqR8LAjv7YSjKtRq9MYieuNvxXMseLZRqFNh \
  --wallet Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r \
  --liquidity-base-units 100 \
  --network mainnet-beta --config default --json

# Repay simulate-only (default): N is the maximum debit cap, not --all
uniclaviger repay \
  --market 7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF \
  --reserve 37Jk2zkz23vkAYBT66HM2gaqJuNg2nYLsCreQAVt5MWK \
  --obligation FWNcAvZnAqR8LAjv7YSjKtRq9MYieuNvxXMseLZRqFNh \
  --wallet Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r \
  --liquidity-base-units 40 \
  --network mainnet-beta --simulate-only --json

# Invalid: repay has no --all and borrow never creates an obligation
uniclaviger repay --market <market> --reserve <reserve> --liquidity-base-units 40 --all
# -> exit 2 syntax error; do not use
```

The example addresses come from the public sample obligation; actual acceptance depends on current on-chain state. Mainnet unsigned simulation observations on the original sample target reported `repay 1000` -> `NoDebt` and `borrow 1000` -> `NetValueRemainingTooSmall`; those are refusals, not success. Always rely on the fresh simulation report.

After the user explicitly confirms the exact digest from a non-restricted `simulated` report, execute using identical parameters plus the pair:

```sh
uniclaviger repay \
  --market 7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF \
  --reserve 37Jk2zkz23vkAYBT66HM2gaqJuNg2nYLsCreQAVt5MWK \
  --obligation FWNcAvZnAqR8LAjv7YSjKtRq9MYieuNvxXMseLZRqFNh \
  --wallet Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r \
  --liquidity-base-units 40 \
  --network mainnet-beta --config default --json \
  --execute --confirm-digest <64-hex-digest-from-the-simulated-report> \
  --signer-socket "$HOME/.uniclaviger-signer/sign.sock"
```

`uniclaviger` never reads keys or passphrases; execute mode only connects to the independent sign socket. Signer lifecycle is covered by `uniclaviger-signer`.

## Output and exit codes

- One `tx-output/v2` sealed report per business invocation; text and JSON are projected from the same report. Required fields include `schemaVersion`, `policyVersion`, `command`, `mode`, `status`, `submitted`, `signature`, `network`, `wallet`, `expectedSigner`, `market`, `obligation`, `action`, `reserve`, `mint`, `amount`, `accounts`, `quote`, `fees`, `rent`, `totalRentLamports`, `risk`, `simulation`, `warnings`, `confirmationDigest`, `expiresAt`, `error`, `nextAction`, `missingReasons`.
- `status` values: `simulated`, `confirmed`, `refused`, `simulation_failed`, `needs_preview`, `failed`, `rejected`, `unknown`.
- Exit codes: `simulated`/`confirmed` = 0; other business statuses = 1; syntax/help errors write only stderr and exit 2; help exits 0.
- Early refusals may have null identity fields with `missingReasons` per missing field; parse fixed `error` code and `nextAction` instead of free-text assumptions.
- `submitted`: `false` not sent, `true` accepted/sent with signature, `null` unknown delivery. Reports omit private keys, passphrases, RPC credentials, raw sensitive URLs, socket paths, and full signed transactions.

## Error handling

- Syntax/input errors (exit 2, stderr only, no RPC): missing/duplicate/unknown flags, missing `--market`/`--reserve`, invalid amount grammar, `--all` on repay or borrow, wrong unit flag, non-mainnet `--network`, invalid `--rpc-url`, invalid/duplicate `--signer-socket`, single `--execute` or `--confirm-digest`, mixing modes, `--yes`, missing values. Fix arguments; do not bypass validation.
- Business refusals (exit 1, complete report; inspect `error`, `nextAction`, `missingReasons`):
  - Resolve/read: `ObligationNotFound`, `ObligationOwnerMismatch`, `ObligationMarketMismatch`, `MultipleObligationsInMarket`, `ObligationDiscoveryIncomplete`, `InvalidRpcUrl`, `SnapshotIncomplete`, `PriceInvalid`, `ReserveStale`, `ObligationStale`, `ReserveObsolete`, `ReserveVersionMismatch`, `ReserveEmergencyMode`, `UnsupportedConfiguration`.
  - Debt policy/quote: `NoDebt`, `RepayExceedsDebt`, `RepayCapExceeded`, `InsufficientAmount`, `SourceTokenAccountMissing`, `DestinationTokenAccountUnavailable`, `BorrowTooSmall`, `BorrowLimitExceeded`, `BorrowDisabled`, `NetValueRemainingTooSmall`, `LiabilitiesBiggerThanAssets`, `WorseLtvThanUnhealthyLtv`, `WorseLtvBlocked`, `BoundsExceeded`, `AmountOutOfBounds`, `ObligationClosed`.
  - Compile/simulate: `TransactionTooLarge`, `FeeUnavailable`, `FeeExceeded`, `SimulationFailed`.
  - Preview/execute/sign: `PreviewUnavailable`, `PreviewConsumed`, `ConfirmationRequired`, `ConfirmationDigestMismatch`, `ConfirmationExpired`, `ExecutionDisabled`, `SignerUnavailable`, `SignerLocked`, `SignerIdentityMismatch`, `SignerProviderUnsupported`, `HardwareSignerUnavailable`, `SignerDenied`, `BlockhashExpired`, `ExpiredBeforeBroadcast`, `InvalidSignature`.
  - Submit/status: `SubmitRejected`, `SubmitUnknown`, `NotConfirmed`.
- `borrow` rejects when there is no collateralized obligation, no free debt slot / incompatible existing slot, or the resulting position would violate limits or health/LTV. Adjust the amount or position and simulate again; never auto-create an obligation outside `deposit-collateral`.
- `repay` rejects `NoDebt`, excessive cap (`RepayExceedsDebt`/`RepayCapExceeded`), missing source token account, or resulting bad health/LTV/tail rules. Reduce or fix the requested cap/balance and simulate again; there is no `--all` close command.
- `status: "needs_preview"`: preview missing/corrupt/expired/consumed/mismatched. Produce a fresh simulation and ask for confirmation again; never forge or edit a preview.
- `status: "unknown"`: keep the reported signature, do not re-sign or re-execute; query `getSignatureStatuses` for that signature (`searchTransactionHistory: true`) before deciding.
- Never claim success on `simulated`, `partial`, `refused`, `simulation_failed`, `needs_preview`, `rejected`, `failed`, or `unknown`. Only `confirmed` with on-chain confirmed/finalized and `err=null` is success.
