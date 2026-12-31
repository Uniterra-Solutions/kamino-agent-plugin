# CLI reference

This is the complete public reference for the `uniclaviger` binary and a summary of the `uniclaviger-signer` commands. For installation and first steps see [docs/getting-started.md](getting-started.md); for the security model see [docs/security.md](security.md).

## Global behavior

`uniclaviger` prints its name and version at startup-form commands and groups its commands into read-only/binding commands, the four position-management commands, and the cross-chain bridge commands.

```text
uniclaviger --version                 # also -V, version
uniclaviger --help                    # also -h, help
uniclaviger <bind|view|show|unbind|clear|query|positions> [options]
uniclaviger <deposit-collateral|withdraw-collateral|repay|borrow> [options]
uniclaviger <routes|quote|prepare|approve|burn|status|resume|reattest|receive> [options]
```

- `--help`, `-h`, and `help` print usage to stdout and exit 0. The root `--help` prints the root global usage (read-only/binding and position-management commands; bridge commands are documented by the bridge help below), while `uniclaviger <bridge-command> --help` (for example `uniclaviger routes --help` or `uniclaviger burn --help`) prints the bridge help and exits 0. The usage synopsis below combines both command groups for reference.
- No arguments print usage to stderr and exit 2.
- Syntax errors, unknown options, missing values, invalid option values, unsupported commands, and unsupported networks write a fixed error to stderr only (no output document) and exit 2. Errors never echo raw sensitive input.
- Read-only/binding output is one `cli-output/v1` document (text or `--json`). Position-management output is one `tx-output/v2` document (text or `--json`). Bridge commands use the independent `bridge-output/v1` document (text or `--json`), never `tx-output/v2`; the old commands and `tx-output/v2` are unchanged. See [Cross-chain bridge](bridge.md).

### Read-only/binding options

These options are accepted by `bind`, `view`/`show`, `unbind`/`clear`, and `query`/`positions`:

| Option | Meaning |
| --- | --- |
| `--json` | Emit one `cli-output/v1` JSON document instead of text |
| `--network <mainnet-beta\|devnet\|testnet>` | Network scope; default `mainnet-beta`. Only `mainnet-beta` is supported for live queries; `devnet`/`testnet` fail with `UnsupportedNetwork` before any HTTP/RPC request. Local binding view/bind on a non-mainnet scope is allowed. |
| `--config <id>` | Local configuration scope id; default `default`; must be non-empty |
| `--rpc-url <url>` | Override the mainnet RPC endpoint (query only) |
| `--portfolio-url <url>` | Override the Kamino Portfolio API base URL (query only) |
| `--metrics-url <url>` | Override the Kamino Metrics API base URL (query only) |

Position-management write flags (`--market`, `--reserve`, `--obligation`, `--wallet`, amount flags, `--simulate-only`, `--execute`, `--confirm-digest`, `--signer-socket`) are not accepted by read-only/binding commands and are rejected as unsupported options (exit 2).

### Configuration scope and local binding file

Each `--config <id>` + `--network <value>` pair has its own binding file. The local store root is resolved outside the repository:

- if `XDG_CONFIG_HOME` is an absolute path: `$XDG_CONFIG_HOME/uniclaviger`;
- otherwise, if `HOME` is absolute: `$HOME/.config/uniclaviger`.

The binding file is `<store-root>/<config-id>/<network>.json` with a sibling `.lock` file. Directories are user-private (0700) and files are 0600. Reads acquire the existing scope lock when present without creating files or directories; a missing file is the initial unbound state, while corrupt content, unsupported versions, non-private files and unreadable or non-regular settings are classified by the store task instead of falling back to unbound. The store contains public addresses and revisions only, never key material. Binding does not prove ownership or grant signing authority.

### Endpoint overrides and environment variables

Read-only query endpoints use `CLI flag > environment variable > built-in default`:

| Source | CLI flag | Environment variable | Built-in default |
| --- | --- | --- | --- |
| RPC / KLend account scan | `--rpc-url` | `UNICLAVIGER_RPC_URL` | `https://api.mainnet-beta.solana.com` |
| Portfolio API | `--portfolio-url` | `UNICLAVIGER_PORTFOLIO_URL` | `https://api.kamino.finance` |
| Metrics API | `--metrics-url` | `UNICLAVIGER_METRICS_URL` | `https://api.kamino.finance` |

For read-only commands, each candidate is trimmed; blank (or whitespace-only) flags/environment variables do not override to an empty endpoint and fall through to the next precedence or built-in default. The Host runtime validates the selected endpoint before any transport call: an invalid non-blank candidate fails as a source gap with zero external requests and never falls back to a lower-priority candidate. Connection failure, timeout, HTTP 429, truncation, malformed JSON, or bad response becomes a partial or failed gap in the report and never silently switches endpoints.

`--portfolio-url` and `--metrics-url` override only the base URL; the actual path and query are appended by the plugins and are read-only. They are only for read-only `query`/`positions` and do not participate in the four position-management commands or act as write/simulation endpoints.

The four position-management commands use a stricter endpoint rule described under [Position-management RPC endpoint and privacy](#position-management-rpc-endpoint-and-privacy).

### Signer socket selector

`--signer-socket <path>` is execute-only and shared by both position execution and bridge write execution (`approve`, `burn`, `receive`). In execute mode it takes precedence over `UNICLAVIGER_SIGNER_SOCKET`. The path must be absolute, length ≤107 bytes, with no whitespace or NUL; duplicates and invalid paths are syntax errors (exit 2). Default/simulate/read-only modes do not resolve `UNICLAVIGER_SIGNER_SOCKET`, do not open or connect a signer socket, and never contact the signer even if the flag or environment variable is set (an explicitly provided flag must still be a syntactically valid absolute socket path).

The CLI connects only to the independent sign socket for `GetIdentity`/`SignMessage` and never the control socket. It receives no key paths or passphrases, does not read keys or passphrases, does not link OpenSSL, and does not touch the OS keychain. See [docs/signing/README.md](signing/README.md).

## Read-only commands

### `bind` (and rebind)

`bind` reads one public wallet address line from stdin and stores it as the local read-only query target for the selected `--config` and `--network` scope.

- Prompt on stderr: `Public Solana address (read-only query target; never enter a seed or secret key):`
- The input must be one canonical Base58 32-byte public Solana address. Invalid input or EOF exits 1 with `status: "error"` and issue code `invalid_input`; raw input is never echoed.
- If a different address is already bound in that scope, `bind` asks for explicit confirmation on stderr: `Type yes to confirm or no to cancel:`. Only `yes` or `y` (case-insensitive) confirms the rebind. Any other answer or EOF leaves the existing binding unchanged and still exits 0; check `binding.wallet` in `--json` output.
- Rebinding to the same address does not prompt and does not change the address.
- Example:

```sh
uniclaviger bind --network mainnet-beta --config default
printf '%s\n' 'Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r' \
  | uniclaviger bind --network mainnet-beta --config default --json
printf '%s\nyes\n' '4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a' \
  | uniclaviger bind --network mainnet-beta --config default --json
```

### `view` / `show`

Reads and prints the current binding for the scope. `view` and `show` are aliases. They never modify the binding and never contact a network source.

```sh
uniclaviger view --network mainnet-beta --config default
uniclaviger show --network mainnet-beta --config default --json
```

### `unbind` / `clear`

Writes an address-free `cleared` tombstone for the scope and increments its revision. `unbind` and `clear` are aliases. They do not delete other config or network scopes.

```sh
uniclaviger unbind --network mainnet-beta --config default --json
uniclaviger clear --network mainnet-beta --config default --json
```

### `query` / `positions`

Reads the bound wallet for the selected scope. `query` and `positions` are aliases. They are strictly read-only: no transaction building, simulation, signing, sending, signer connection, `--execute`, `--confirm-digest`, or `--wallet` option.

```sh
uniclaviger query --network mainnet-beta --config default
uniclaviger positions --network mainnet-beta --config default --json \
  --rpc-url https://api.mainnet-beta.solana.com \
  --portfolio-url https://api.kamino.finance \
  --metrics-url https://api.kamino.finance
```

- If no wallet is bound (or the binding is cleared), the command returns `status: "error"`, issue code `unbound`, makes zero source requests, and exits 1.
- Only `mainnet-beta` performs live reads; `devnet` and `testnet` return `UnsupportedNetwork` before any source request and exit 1 (`status: "error"`).
- `query` does not compute hypothetical post-operation health or borrow capacity; use the simulate-only mode of a position-management command for projected `risk.before` / `risk.after` values.

#### Sources and coverage

- **Portfolio API**: a single `GET /portfolio/{wallet}` returning all eight sections in one response (`lending`, `multiply`, `leverage`, `earn`, `privateCredit`, `liquidity`, `staking`, `withdrawTickets`); no pagination or cursor. HTTP failures, 404, 429, bad JSON, section errors, and stream-held sections remain partial or failed gaps and never become empty sets.
- **RPC / KLend**: JSON-RPC POST with bounded timeout; scans KLend accounts and reserves. Connection failure, timeout, 429, truncation, and missing context remain gaps and never switch endpoints.
- **Metrics API**: five read-only `GET` endpoints (base is `https://api.kamino.finance` or the `--metrics-url`/`UNICLAVIGER_METRICS_URL` override):
  - obligation PnL: `/v2/kamino-market/{market}/obligations/{obligation}/pnl`
  - vault PnL: `/kvaults/users/{wallet}/vaults/{vault}/pnl`
  - vault metrics: `/kvaults/vaults/{vault}/metrics`
  - liquidity user PnL: `/v2/strategies/{strategy}/shareholders/{wallet}/pnl?env=mainnet-beta`
  - strategy metrics: `/strategies/{strategy}/metrics?env=mainnet-beta`

The field catalog page version is `portfolio-positions@2026-12-18.1` (`contracts/positions/versions.json`; reference date `2026-12-18`), JSON schema `cli-output/v1`. Raw contract fixtures and manifests live in `fixtures/positions/contracts/` (public/de-identified captures with no keys, signatures, or auth headers).

#### `cli-output/v1` output

Both text and JSON use `cli-output/v1`. Binding and view output include `schemaVersion`, `command` (`bind`, `rebind`, `view_binding`, or `unbind`), `binding` (`revision`, `state` = `unbound` | `bound` | `cleared`, `wallet`), `scope` (`configId`, `network`), `status` (`complete` | `partial` | `error`), and `issues`.

Query JSON adds top-level keys: `target` (query wallet, request id, scope, read time, page version, or `null` when unbound), `observedAt`, `slotRange`, `scopeVersion`, `coverage` (sections, accounts, conflicts, slot range), `status`, `groups`, `positions`, and `issues` (fixed `code`, `affected`, `reason`, `nextStep`, `retryable`). Positions can include Borrowing/Lending deposit and borrow quantities, net value, and LTV where sources provide them, plus Multiply, Leverage, Earn, PrivateCredit, Liquidity, Staking, and WithdrawTickets records. Conflicting observations from two sources are preserved with `conflicting_observation` issues. Missing values are not zero; PnL or metrics marked partial or `truncatedHistory` are not full-period results.

Text output includes lines such as `Command: query`, `Binding: bound`, `Wallet: ...`, `Status: ...`, `Result: complete — N position record(s) listed.`, `Coverage:`, `Positions:`, and `Issues:`. The phrase `no positions found in the verified scope` appears only for a proven `complete` result with zero positions; `partial` and `error` are never empty or no-debt claims.

#### Read-only exit codes

- `0`: `status` is `complete` or `partial` (for query, read the report and issues; partial means some sources failed, were truncated, or missing).
- `1`: `status` is `error`, including unbound wallet and `UnsupportedNetwork`.
- `2`: syntax error, unknown option, unsupported command, invalid network name, or invalid option value; stderr only, no report.

## Position-management commands

The four position-management commands are `deposit-collateral`, `withdraw-collateral`, `borrow`, and `repay`. They are mainnet-only and simulate-first.

### Command syntax

```text
uniclaviger deposit-collateral  --market <account> --reserve <account> --liquidity-base-units <N> [options]
uniclaviger withdraw-collateral --market <account> --reserve <account> (--collateral-base-units <N> | --all) [options]
uniclaviger repay               --market <account> --reserve <account> --liquidity-base-units <N> [options]
uniclaviger borrow              --market <account> --reserve <account> --liquidity-base-units <N> [options]
```

Shared options: `--obligation <account>`, `--wallet <address>`, `--json`, `--network <mainnet-beta>` (only `mainnet-beta` is supported), `--config <id>` (default `default`), `--rpc-url <url>`, `--signer-socket <path>` (execute-only Unix signer socket; overrides `UNICLAVIGER_SIGNER_SOCKET`), `--simulate-only`, `--execute --confirm-digest <64 hex>`, `--help`/`-h` (`help` also works). Running any position command with `--help`, `-h`, or `help` prints the position-management help text and exits 0.

- When `--wallet` is omitted, only the current scope binding is read as the wallet address; position-management commands do not modify binding. An explicit `--wallet` takes precedence and does not change binding. A write command with neither fails before signing.
- `--help`/`-h`/`help` output lists the four commands, modes, digest flags, single-endpoint precedence, and the privacy note that the RPC endpoint sees the public wallet address and transaction intent.
- Explicit amount `N` must be a canonical ASCII decimal integer in `1..=18446744073709551614` (rejecting signs, floats, exponents, leading zeros, whitespace, overflow, and `u64::MAX`). `deposit`/`repay`/`borrow` use `--liquidity-base-units`; `withdraw-collateral` uses `--collateral-base-units` or `--all`. Units are mutually exclusive (`--all` is allowed only with `withdraw-collateral`; `repay` has no `--all`; `deposit` has no `--all`) and unknown flags are always rejected. Amounts are base units, not human token amounts.
- `--yes`/`-y`, duplicate options, legacy `--obligation-id`/`--obligation-tag`, and skip-simulation flags do not exist; syntax errors write only stderr and exit 2 without producing a report.

### Target selection and obligation creation

- With explicit `--obligation <account>`: the obligation must exist, its owner must equal the confirmed wallet, and its market must equal `--market`; otherwise the command returns `ObligationNotFound` (or the ownership/market mismatch code) and never creates a new obligation at the specified address.
- Without `--obligation`: perform a complete wallet-owned obligation scan (KLend program id + wallet owner + market filter, preserving context slot). A complete scan with exactly one obligation reuses it; more than one returns `MultipleObligationsInMarket` and requires explicit `--obligation`; scan failure, truncation, missing context slot, or any account decode failure returns `ObligationDiscoveryIncomplete` and is never treated as zero.
- A complete scan with zero obligations allows atomic Vanilla obligation creation only for `deposit-collateral` when `--obligation` is omitted. `withdraw-collateral`, `repay`, and `borrow` never automatically create an obligation.
- Vanilla supports only `tag=0, id=0, seed1=seed2=default`: `obligation_pda = find_program_address([&[0u8], &[0u8], owner, market, default, default], KLEND_PROGRAM_ID)` and `user_metadata_pda = find_program_address([b"user_meta", owner], KLEND_PROGRAM_ID)`. An occupied PDA returns `ObligationPdaOccupied`. When `UserMetadata` is absent, the same transaction first runs `initUserMetadata` (`user_lookup_table=default`); if present but owner/decode mismatch, return `UserMetadataInvalid`.
- Rent is queried with `getMinimumBalanceForRentExemption` for `UserMetadata` 1032 bytes (if needed) and `Obligation` 3344 bytes. Query failure returns `RentEstimateUnavailable` (never defaults to 0); insufficient SOL returns `InsufficientRentBalance`. Rent items, total, and slot are in the report and bound into the digest.
- The transaction skeleton uses the fixed KLend program `KLend2g3cP87fffoy8q1mMqGKjrxjC8boSyAYavgmjD`, ComputeBudget, required initialization/ATA instructions, deduplicated refresh of all involved reserves, refreshObligation, and a single V2 main instruction (`depositReserveLiquidityAndObligationCollateralV2`, `withdrawObligationCollateralAndRedeemReserveCollateralV2`, `repay` V2, `borrow` V2). Unknown programs, extra instructions, unverified ALT, opaque KTX base64, or requiring extra signers are rejected; transactions are never split and opaque data is never signed.

### The four operations

- `deposit-collateral --liquidity-base-units <N>`: deposit collateral from the holder's SPL underlying. `minted_collateral = floor(N × collateral_supply / total_liquidity)`, actual debit `actual_liquidity = ceil(minted_collateral × total_liquidity / collateral_supply) ≤ N`. When there is no position and `--obligation` is omitted, it may atomically create a Vanilla obligation as described above.
- `withdraw-collateral (--collateral-base-units <N> | --all)`: input cToken base units or all existing cTokens of that reserve via `--all`. `--all` is not the maximum safe amount when debt exists and does not automatically reduce the amount. `expected_liquidity = floor(collateral × total_liquidity / collateral_supply)`. Excess, missing ATA, queue required, insufficient cap, unhealthy after withdrawal, or LTV worsening are rejected. Withdrawing all with no remaining debt marks `ObligationWillClose` / `closesObligation` warning and rent change instead of silently closing the position.
- `repay --liquidity-base-units <N>`: fixed-amount repayment. For existing positive debt `d` on the same reserve, `N` is the maximum debit cap, `settle = min(N, d)`, `base = ceil(settle)`, `penalty = ceil(settle × applicable early-repayment rate)`, actual debit `base + penalty`, remaining debt `d - settle`. Exceeding currently repayable amount (`N > ceil(d)`), no debt (`NoDebt`), over balance, actual debit over `N`, residual debt below minimum net value, or LTV worsening are rejected. Repay never changes the amount, repays for another wallet, creates a position, creates a source ATA, or promises full settlement; `repay --all` is unsupported and invalid. The wallet's source token account for the reserve liquidity mint must already exist (`SourceTokenAccountMissing` otherwise).
- `borrow --liquidity-base-units <N>`: requires the holder's existing collateralized obligation (`V > 0`). It may first add a debt slot for that reserve (a first borrow of a new reserve requires an empty slot), and follow-up borrows must match existing debt-slot terms (expiry, existing debt, referrer). `N` is the net amount received by the wallet (`Exact(N)` must not change the amount). When the rate is 0 the fee is 0; otherwise `f = max(N × rate, 1)`, `g` is the protocol-rounded fee, `g >= N` is rejected, new total debt is `N + g`, and the holder ATA net increase is `N`. Protocol fee, referrer, and fee breakdown are included in the report. Over borrow limit, insufficient available liquidity, borrow cap, borrowing disabled, obsolete/deleveraging, expiry, group limits, utilization cap, `D0 >= V` after borrow, or LTV over the unhealthy threshold are rejected.
- Enforced bounds: network fee cap 5,000 lamports, rent cap 10,000,000 lamports, single v0 transaction ≤ 1,232 bytes (over cap rejects as `FeeExceeded`/bounds rejection).

### Position-management RPC endpoint and privacy

- **RPC precedence**: `--rpc-url` > `UNICLAVIGER_RPC_URL` > built-in default `https://api.mainnet-beta.solana.com`. Each layer is trimmed; blank candidates are skipped; **the first non-empty candidate, if invalid, fails immediately (exit 2) without falling back to lower precedence or the default**. URLs must be `http(s)`, have a valid host/port, and contain no fragment, embedded credentials, backslash, or control characters.
- Only `mainnet-beta` is supported; other networks are rejected before I/O. Account scan, account batch, fee, rent, blockhash, simulation, send, and status lookup all share the same immutable endpoint, never silently switching or retrying to another endpoint.
- `--portfolio-url`/`UNICLAVIGER_PORTFOLIO_URL` and `--metrics-url`/`UNICLAVIGER_METRICS_URL` are only for read-only `query`/`positions` and do not participate in the four position-management commands, nor act as write or simulation endpoints.
- Simulation-only still submits the public wallet address, market/obligation/reserve addresses, and transaction intent to the selected RPC; the default RPC is the public mainnet endpoint `https://api.mainnet-beta.solana.com`. Help, errors, and reports never output RPC credentials, raw RPC bodies, socket paths, or complete signed transactions.

### Default simulation, explicit execution, and confirmation digest

- No mode flag is fully equivalent to `--simulate-only`: read a single RPC, build the plan, estimate fees/rent, call `simulateTransaction` (complete v0 transaction including placeholder signatures, `sigVerify:false`, `replaceRecentBlockhash:false`, commitment `confirmed`), output `tx-output/v2` with `status=simulated` (`submitted=false`, `signature=null`) and finish. It never prompts on a TTY (identical behavior for pipes and JSON), **do not sign, do not send**, **never reads or opens the signer socket (even if `--signer-socket` or `UNICLAVIGER_SIGNER_SOCKET` is set)**, and never calls `sendTransaction` or `getSignatureStatuses`.
- **Only send syntax**: re-run with exactly the same parameters plus both `--execute --confirm-digest <64 hex>`. Providing only one, mixing with `--simulate-only`, legacy TTY confirmation, `--yes`, stdin, or environment authorization is rejected at parse time (exit 2). There is no skip-simulation switch. The legacy TTY confirmation and single `--confirm-digest` (old digest) flows are invalid, and old v1 digests are no longer valid.
- The confirmation digest domain is `kamino-write-confirmation/v2`, a SHA-256 of the canonical v2 payload; the payload has a fixed field order and length prefixes, fixed-width big-endian integers, raw address bytes, and binds policy version `2`, operation, network/scope, wallet/expected signer/payer, market, obligation or Vanilla creation details, reserve, mint/decimals/token programs, unit and amount (including resolving `--all` to the actual number), payment/receipt/fee/rent accounts and caps, each program/meta/flags/data, quote, risk values and bounds, deadline, and nonce. Observed slot, blockhash, request id, RPC credentials, and output format are not authorization fields.
- On each successful simulation the Host runtime injects `issuedAt`, a preview nonce from its single process-local preview-nonce constructor (format unchanged), and `expiresAt = issuedAt + 300000 ms`; **TTL is fixed at 300000 ms (300 seconds)**, expires at the full 300 seconds (`now >= expiresAt`), and rejects **clock regression (backward time)** whenever `now < issuedAt`. Reports output `expiresAt` as RFC3339 UTC milliseconds and warn with `PreviewExpiresIn300Seconds`; if persistence fails, it still returns `simulated` but with no usable digest and a `PreviewUnavailable` warning, and execution must refuse. Re-running execution does not reset the TTL or change the nonce (`no TTL reset`).
- Previews live locally at `position-previews/v2/<digest>.json` (`position-previews`/`v2` directories 0700, file 0600, inter-process lock, exclusive create, atomic replace, and revision CAS; only one process can claim successfully). They store only the public canonical payload, status, and signature if queryable, never key material or complete signed transactions. The digest is a content identifier and cannot replace the signer or defend against same-UID malicious programs.
- Execution first reloads the original record and verifies status `Available`, digest and original payload byte-for-byte equal, original `issuedAt`/`expiresAt` (no TTL reset, no nonce change, same deadline), not expired and no clock regression; any tampering, expiry, reuse, corruption, or clock regression is rejected as `ConfirmationExpired`/`PreviewConsumed`/`ConfirmationDigestMismatch` etc. with `needs_preview` (exit 1, `submitted=false`, no signature); old v1 digests are not usable confirmations.

### Execution, signing, sending, and signature lookup

- Authorized execution flow: `LoadOriginal → ValidateOriginal → Replan (re-scan and rebuild) → Resimulate (new blockhash, re-estimate fee/rent, re-simulate every execute) → ReadyToSign → IdentityVerified → single Claim`. The transaction is a single v0 transaction ≤1,232 bytes; network fee cap 5,000 lamports, rent cap 10,000,000 lamports. A pre-sign blockhash or block-height change may return to rebuild/re-simulate only a limited number of times and never reuses the old transaction.
- After simulation and fees pass, call `GetIdentity` requiring protocol v1, `provider=openssl`, `network=mainnet-beta`, `state=unlocked`, and Ed25519 public key equal to wallet; then CAS the preview from `Available` to `Claimed` (re-checking deadline inside the lock), sign the exact message bytes only once; after strict local signature verification and public-key match, freeze the signed bytes and persistently record the signature. Wrong signature, wrong public key, locked, unknown provider, or fee failure all stop before signing with zero send.
- Send calls `sendTransaction` only once: base64 signed bytes, `skipPreflight=false`, `preflightCommitment=confirmed`, `maxRetries=0`; the returned signature must equal the local signature. After send, only explicit resends of **the same frozen bytes** are allowed, at most two beyond the initial send (three sends total), never re-signing, rebuilding, changing blockhash, or switching transactions; `processed` is queried only, never resent.
- After signing or when results are unknown, check with the locally saved signature via `getSignatureStatuses` (`searchTransactionHistory: true`):

```json
{"jsonrpc":"2.0","id":1,"method":"getSignatureStatuses","params":[["<base58-signature>"],{"searchTransactionHistory":true}]}
```

- **Only `confirmed` or `finalized` with `err=null` may produce `confirmed` (`submitted=true`, exit 0); `processed` is never treated as filled.** An explicit on-chain error is `failed` (`submitted=true`, signature retained, exit 1); an explicit pre-send rejection is `rejected` (`submitted=false`, no signature, exit 1); timeout, contradictory response, not-found, exhaustion, or any earlier uncertain send is `unknown` (`submitted=null`, local signature retained, exit 1). `unknown` records are retained for lookup even beyond TTL; first query `getSignatureStatuses` with the same signature before deciding, never automatically re-sign, and never claim filled before `confirmed`/`finalized` with `err=null`.

### Scope and Farm restricted plans

- Only the Scope single-segment spot/TWAP shapes verified by this repository's public evidence are supported (`scope-types 1.0.0`, feed owner `HFn8GnPADiny6XqUoWE8uRPPxb29ikn4yTuPa9MF2fWJ`, 28,712 bytes, discriminator `598076dd0648b492`); multi-segment, Switchboard, mixed sources on the same reserve, or other chain shapes are rejected, and the Pyth-only path keeps its original behavior. A reserve with `max_twap_divergence_bps == 0` disables TWAP as in KLend token-info rules: only the single-segment Scope spot chain is required and decoded, while spot freshness/heuristic/usage checks still apply; with TWAP enabled both single-segment spot and TWAP chains plus non-zero TWAP age are required. Price freshness uses only the Clock in the same final batch B, never local time, `getBlockTime`, or old prices.
- **Single verified-market execution allowlist:** existing positions on exact market `Btu8835QDYgdTnMJJBSidbfQhrZzryZbMhCpty6h6Xdk` with exact target USDC reserve `5rvXFUUZp1JsJ3bhJUYwWC2bEzo6WEnmAXZ9vnku9dDR` and Scope feed `3t4JZcueEzTbVP6kLxXrL3VpWx45jDer4eqysweBchNH` may carry `ExecuteAllowed` only when the write-transaction `AssessPlan` policy verifies, from KLend evidence/config facts, the reviewed reserve/market binding, single existing reserve/Scope role, TWAP-disabled single-segment spot shape (`max_twap_divergence_bps == 0`, chain `[13, 65535, 65535, 65535]`), feed owner `HFn8GnPADiny6XqUoWE8uRPPxb29ikn4yTuPa9MF2fWJ` / 28,712 bytes / discriminator `598076dd0648b492` / non-executable traits in the same batch B, and no Pyth/Switchboard/Farm configuration. Its reviewed stale obligation/reserve refresh without Farm sync is executable through the normal gate; all other markets/reserves/feeds (even with the same Scope shape), new-position paths, non-target reserves, Farm sync, and other stale/Farm paths stay fail-closed.
- When the allowlist matches, default and `--simulate-only` still run exactly one `simulateTransaction` with no signer/send/status; on success the report carries `status=simulated`, `submitted=false`, `signature=null`, a 64-hex `confirmationDigest`, `expiresAt`, `nextAction`, warning `PreviewExpiresIn300Seconds`, and writes one local preview record. Real execution still requires the exact original parameters plus `--execute --confirm-digest <64 hex>` within the 300-second TTL and all existing replan/re-simulate/signer/preview/limits checks. A re-plan that loses the allowlist traits returns `ExecutionDisabled` before signing.
- Outside that single verified allowlist, when any deposit, borrow, non-target reserve, or new target depends on Scope, that round's usage ceiling is **SimulationOnly**: default and `--simulate-only` run exactly one `simulateTransaction`, output `status=simulated`, `submitted=false`, `signature=null`, `confirmationDigest=null`, `expiresAt=null`, `nextAction=null`, warnings include `SimulationOnly`, **write no executable preview**, do not connect a signer, do not send, and do not query status.
- Even with an old valid non-Scope confirmation, when `--execute --confirm-digest <64 hex>` re-plans into a non-allowlisted Scope plan (including when only a non-target reserve depends on Scope), it refuses before signing with `ExecutionDisabled` (exit 1), with zero effect on the original preview and zero signer/sign/send/status/preview writes.
- Existing-position stale refresh and KLend V2 Farm automatic sync are a SimulationOnly-only extension inside the Scope path, except the reviewed verified-market stale-only refresh without Farm sync; UserState must already exist (no Init), standalone Farm operations are unsupported, and `repay`/`borrow` reject a configured target debt farm. See [docs/position-scope.md](position-scope.md) and [docs/position-stale-farm.md](position-stale-farm.md).
- Unchecked non-Scope/new-position/legacy paths keep original rejections: stale, Farm, emergency shutdown, missing price, no debt, insufficient cap, unhealthy after withdrawal, over-repayment, oversized transaction, etc.; Scope itself does not relax position or risk policy.

### Public example obligations and markets

- Example wallet `Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r`:
  - Market `7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF`: obligation `FWNcAvZnAqR8LAjv7YSjKtRq9MYieuNvxXMseLZRqFNh`, with one USDC deposit reserve `D6q6wuQSrifJKZYpR1M8R4YawnLDtDsMmWM1NbBmgJ59` and one cbBTC borrow reserve `37Jk2zkz23vkAYBT66HM2gaqJuNg2nYLsCreQAVt5MWK`.
  - Market `Btu8835QDYgdTnMJJBSidbfQhrZzryZbMhCpty6h6Xdk`: obligation `2CepNy1SYr4eVAryUB8ReMoWTRMH6jCQX2EhpbhEBZpw`, with one USDC deposit reserve `5rvXFUUZp1JsJ3bhJUYwWC2bEzo6WEnmAXZ9vnku9dDR`, no borrows.
- No-obligation example wallet `4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a` (market `7u3He…`) is used for automatic Vanilla obligation creation cases. Public example wallets each have only one obligation per market, so omitting `--obligation` takes the existing-obligation path and does not create a new obligation.

### Fail-closed error and refusal codes

Fail closed (fixed error code, no sign, no send) covers:

- obligation creation: `ObligationPdaOccupied`, `UserMetadataInvalid`, `InsufficientRentBalance`, `TransactionTooLarge`;
- deposit: `DepositLimitExceeded`, `DepositDisabledOutsideElevationGroup`, `SameElevationGroupMismatch`, `MaxReservesAsCollateral`, `WorseLtvBlocked`, `NetValueRemainingTooSmall`;
- withdraw: health/LTV errors, `InsufficientLiquidity`, `WithdrawQueueRequired`, `WithdrawalCapReached`, `ObligationCollateralEmpty`, `ObligationInObsoleteReserve`, `WithdrawWouldViolateHealth`, `WorseLtvThanUnhealthyLtv`;
- repay: `NoDebt`, `RepayExceedsDebt`, `RepayCapExceeded`;
- borrow: `BorrowTooSmall`, `BorrowLimitExceeded`, `BorrowDisabled`;
- read/state: reserve/obligation stale (`ReserveStale`, `ObligationStale`), `ReserveObsolete`, `ReserveVersionMismatch`, `ReserveEmergencyMode`, `ObligationNotFound`, `ObligationOwnerMismatch`, `ObligationMarketMismatch`, `MultipleObligationsInMarket`, `ObligationDiscoveryIncomplete`, `UnsupportedConfiguration`, `PriceInvalid`, `SnapshotIncomplete`, `InvalidRpcUrl`;
- resources/bounds: unsupported farm/extension, missing source/destination ATA (`SourceTokenAccountMissing`, `DestinationTokenAccountUnavailable`), rent query failure (`RentEstimateUnavailable`), price invalid, quote over bounds (`BoundsExceeded`, `AmountOutOfBounds`), simulation failure or log error (`SimulationFailed`), `FeeUnavailable`, `FeeExceeded`;
- signer: `SignerUnavailable`, `SignerLocked`, `SignerProviderUnsupported`, `HardwareSignerUnavailable`, `SignerIdentityMismatch`, `SignerDenied`;
- preview/confirmation: `PreviewUnavailable`, `PreviewConsumed`, `ConfirmationRequired`, `ConfirmationDigestMismatch`, `ConfirmationExpired`, `ExecutionDisabled`;
- blockhash expiry/execution: limited pre-sign rebuild/resimulate; post-sign no send/resign, retain local signature and check as `unknown`; `BlockhashExpired`, `ExpiredBeforeBroadcast`, `InvalidSignature`;
- submit/status: `SubmitRejected`, `SubmitUnknown`, `NotConfirmed`, `ObligationClosed`.

## Output: `tx-output/v2` and v1 migration

- Single `tx-output/v2` (schema at [contracts/position/tx-output-v2.schema.json](../contracts/position/tx-output-v2.schema.json)): text and JSON are produced from the same sealed `PositionReport`. JSON always has `schemaVersion`, `policyVersion`, `command`, `mode`, `status`, `submitted`, `signature`, `network`, `wallet`, `expectedSigner`, `market`, `obligation`, `action`, `reserve`, `mint`, `amount`, `accounts`, `quote`, `fees`, `rent`, `totalRentLamports`, `risk`, `simulation`, `warnings`, `confirmationDigest`, `expiresAt`, `error`, `nextAction`, and `missingReasons`. No extra fields are emitted.
- Amounts, bounds, fees, rent, slots, timestamps, ratios, and big integers are exact decimal strings; only schema-listed counts and `policyVersion` are integers. Unknown or missing optional fields are `null` with one fixed `{ "field": "<camelCase field>", "reason": "<fixed reason>" }` entry per missing field in `missingReasons`. Early refusal reports may have `null` identity fields and explain each in `missingReasons`; never treat those fields as guaranteed strings.
- `submitted=false` means not sent, `true` means accepted/sent, `null` means delivery unknown.
- `status` is `simulated`, `confirmed`, `refused`, `simulation_failed`, `needs_preview`, `failed`, `rejected`, or `unknown`. **Exit codes**: `simulated` and `confirmed` are `0`; `refused`, `simulation_failed`, `needs_preview`, `failed`, `rejected`, and `unknown` are `1`; syntax/errors use `2` on stderr only, while help exits 0 (`exit 0`, `exit 1`, `exit 2`). Output must not contain secret keys, passphrases, RPC credentials, raw URLs, socket paths, or complete signed transactions; sensitive strings are scanned before projection and a hit rejects the whole output.
- Example simulated excerpt: `"mode":"simulate","status":"simulated","submitted":false,"signature":null,"command":"repay","amount":{"unit":"liquidity-base-units","value":"40"},"quote":{"kind":"repay","requestedCap":"40","settledDebt":"40","actualDebit":"40"}`. Example confirmed excerpt: `"mode":"execute","status":"confirmed","submitted":true,"signature":"<base58>"`. The `status` field values include `"status":"simulated"` and `"status":"confirmed"`.
- **v1 to v2 migration** (full guide: [docs/position-output-migration.md](position-output-migration.md)): legacy `tx-preview/v1` / `tx-output/v1` outputs are no longer produced by the new flow; the old single `--confirm-digest <hex>` and TTY confirmation flows are invalid (`old digest` / old v1 digests are no longer valid), so a v2 preview must be regenerated. Legacy scripts should run once with the original parameters to obtain `tx-output/v2` with `status=simulated`, `confirmationDigest`, and `expiresAt` (confirming amount, fees, risk, and TTL not expired), then after the holder explicitly confirms, re-run with exactly the same parameters plus `--execute --confirm-digest <64 hex>`. Only `status=confirmed` may be booked; for `unknown`, first query `getSignatureStatuses` with the report `signature` before deciding. Read-only query and binding `cli-output/v1` are unchanged.


## Cross-chain bridge commands

The bridge commands implement Circle CCTP V2 native-USDC transfers between Ethereum Mainnet, Arbitrum One, and Solana mainnet-beta. Full semantics, routes, limits, previews, records, and excluded features are in [docs/bridge.md](bridge.md); this section summarizes the public CLI contract.

```text
uniclaviger routes   [--source <chain> --destination <chain>] [--mode <standard|fast>] [--json]
uniclaviger quote    --source <chain> --destination <chain> --amount <USDC> [--mode <standard|fast>] [--json]
uniclaviger prepare  --source <chain> --destination <chain> --payer <address> --recipient <address> --amount <USDC> --fee-bound <USDC> [--mode <standard|fast>] [--json]
uniclaviger approve  --source <ethereum-mainnet|arbitrum-one> --destination solana-mainnet-beta --payer <address> --token <address> --spender <address> --amount <USDC> [--json]
uniclaviger burn     --source <chain> --destination <chain> --payer <address> --recipient <address> --amount <USDC> --fee-bound <USDC> [--mode <standard|fast>] [--json]
uniclaviger status   (--transfer-id <id> | --source <chain> (--tx-hash <hash> | --tx-signature <signature>)) [--message-id <64 hex>] [--json]
uniclaviger resume   (--transfer-id <id> | --source <chain> (--tx-hash <hash> | --tx-signature <signature>)) [--message-id <64 hex>] [--json]
uniclaviger reattest (--transfer-id <id> | --source <chain> (--tx-hash <hash> | --tx-signature <signature>)) [--message-id <64 hex>] [--json]
uniclaviger receive  --transfer-id <id> --destination <chain> --payer <address> [--message-id <64 hex>] [--json]
```

- Chains: `ethereum-mainnet` (CCTP domain 0, EVM chain id 1), `arbitrum-one` (domain 3, chain id 42161), and `solana-mainnet-beta` (domain 5). Only the four bidirectional native-USDC routes between Ethereum Mainnet or Arbitrum One and Solana mainnet-beta are accepted; devnet, testnet, same-chain, EVM-to-EVM, other assets (USDC.e/wrapped/fake USDC), and unknown routes are rejected.
- Amounts: `--amount <USDC>` is canonical ASCII decimal with at most six fractional digits, `0 < amount <= 10000000`; `--fee-bound <USDC>` is canonical decimal and must be less than `--amount`. Zero, negative, over-precision, over-limit, truncated, or split amounts are rejected. Omitted `--mode` means Standard; `--mode fast` must be explicit. USDC amounts in output are exact decimal strings (for example `"100.000000"`).
- Addresses: EVM addresses are canonical lowercase `0x` 20-byte hex and the zero address is rejected; Solana addresses are canonical Base58 32-byte public keys. The destination Solana recipient USDC ATA must already exist with the native USDC mint and correct owner, otherwise the transfer stops before burn (no ATA creation).
- Read-only commands (`routes`, `quote`, `prepare`, `status`, `resume`, `reattest`) never sign, send, or open a signer; they do not accept `--execute` or `--confirm-digest` (syntax error, exit 2). `status`/`resume`/`reattest` work with no signer, no original session, and no local preview. Multiple message candidates require explicit `--message-id <64 hex>` selection and are never guessed.
- Write commands (`approve`, `burn`, `receive`): no mode flag is identical to `--simulate-only`; they simulate at most the current step, never sign, never broadcast, never query status for an unsent transaction, never open a signer, and return `submitted: "false"` with null transaction identities and reasons. Real execution requires rerunning the exact same command and parameters plus both `--execute --confirm-digest <64 hex>`. A lone flag, `--simulate-only` mixing, `--yes`/`--confirm`, stdin/environment authorization options, duplicates, or unknown flags fail at parse time (exit 2). The digest domain is `uniclaviger-bridge-confirmation/v1`; preview execution authority TTL is fixed at 300000 ms (300 seconds, `expiresAt = issuedAt + 300000 ms`), expired/consumed/mismatched/cross-step digests are rejected, clock regression is rejected, and execution never resets the TTL.
- Approve is EVM-source only, approves only this transfer's required native-USDC amount to the reviewed CCTP spender (never unlimited), and is skipped when allowance is already sufficient. A confirmed approve is only that step; approve does not mean burn was simulated. Residual allowance is shown with risk/manual guidance; automatic revocation is not provided.
- **Previews and records:** previews are immutable by digest under `bridge-previews/v1/<digest>`; re-simulation creates a new preview and never overwrites an old one. The durable transfer record under `bridge-transfers/v1/<transfer-id>` holds completed steps, last-known facts, and a per-step `current_preview_digest` current pointer updated with record-revision CAS only while the step is not claimed/signed/broadcast; old previews remain as history/stale/superseded entries. CAS conflict, claimed preview, or unknown broadcast never signs, re-sends, or mutates another session's pointer. Execution re-reads, recomputes, re-simulates, and re-checks the signer identity; mismatch returns `needs_preview` and requires fresh confirmation. A preview result or digest is not user consent. Concurrent execution of the same preview produces at most one claim and one signature; local signature verification failure means zero broadcast.
- `status` distinguishes source pending/failed/unknown, attestation pending/expired (`attestation_expired`/`fast_expired`)/ready/rate-limited/unavailable, destination receive not started/simulated/pending/failed/unknown/completed, and manual intervention. Persisted `burn_unknown`/`approve_unknown` steps are reconciled read-only from their persisted per-step `burn.tx`/`approve.tx` (including legacy records with top-level `burnTx: null`) through the shared receipt path: on receipt success the record advances (`burn_confirmed`/`approve_confirmed`, message/verified facts, attestation state) and reports `sourceTx`; failed/pending/not-found receipts or non-ready Iris stay fail-closed and repeated `status`/`resume` with the same chain answers does not rewrite the record. Third-party completion or already-consumed message is never resent; consumed without destination credit evidence is pending verification. Unknown broadcasts preserve last-known facts and are never auto re-burned/re-signed; only a definite source failure may lead to fresh simulation and confirmation. Iris waiting is bounded by default to 300000 ms with a 5 s interval (step-status polling 3 attempts with a 500 ms interval), independent of the 300000 ms authorization TTL, and a wait over five minutes does not affect an existing burn's status/receive eligibility.
- `resume` restores completed steps without redoing approve/burn, advances safely to the next executable/simulatable stage after confirmed reconciliation (`approve_confirmed` -> burn, `attestation_ready` -> receive), and never re-burns or re-signs a confirmed transaction; `reattest` only requests Iris re-attestation for the same message and never authorizes an on-chain action; neither simulates/signs/sends. When a source event-template message was rebound to a canonical attested message, `status`/`resume`/`reattest`/`lookup`/`receive` use the effective canonical `attestedMessageId` and canonical attested raw message while the durable record's top-level `messageId` stays immutable; mismatched or tampered message/attestation stays `invalid_attestation` fail-closed.
- Solana receive planning uses the deployed TokenMessenger configured fee-recipient wallet and its USDC ATA (`4BPnUzFDibVcWQ5zzixGodRUHwqDxHYpUPdPYus3Bn56` / `6zNSMmZGMhNyqZMHkx2L63DLuqh5qoqBhaQJPJD7Fvt3` on mainnet-beta) required by the on-chain handler even for zero-fee Standard transfers.
- Output: one sealed `bridge-output/v1` report (never `tx-output/v2`) with `schemaVersion`, `command`, `stepResult`, `submitted` (`"false"`/`"true"`/`"unknown"`), `transferStatus` (whole-transfer status separate from the current step), `transferId`, `route`, `mode`, `amount`, `quote`, `sourceTx`, `destinationTx`, `messageId`, `attestation`, `confirmationDigest`, `expiresAt`, `nextStep`, `error` (`code`, `stage`, `retryable`, `nextAction`), `warnings`, `missingReasons`, and `observedAt`. Missing optional fields are `null` with a reason entry in `missingReasons`; unknown facts carry a reason and are never filled with zero. Text and JSON project from the same report. Exit codes: valid query/partial/pending result or successful simulation/confirmed step = `0`; business failure or submit unknown = `1`; syntax error = `2` with stderr only. Confirmed burn exit 0 means only the source step succeeded, not destination arrival. Schema: `contracts/bridge/bridge-output-v1.schema.json`; fixture: `fixtures/transactions/bridge-output.json`.

### Bridge endpoint policy and public RPC disclosure

Bridge endpoints use only network-specific flag, then environment variable, then public default, independently for each endpoint:

| Purpose | CLI flag | Environment variable | Built-in public default |
| --- | --- | --- | --- |
| Ethereum Mainnet RPC | `--ethereum-rpc-url` | `UNICLAVIGER_ETHEREUM_RPC_URL` | `https://ethereum-rpc.publicnode.com` |
| Arbitrum One RPC | `--arbitrum-rpc-url` | `UNICLAVIGER_ARBITRUM_RPC_URL` | `https://arb1.arbitrum.io/rpc` |
| Iris attestation API | `--iris-url` | `UNICLAVIGER_IRIS_URL` | `https://iris-api.circle.com` |

Each candidate is trimmed and blank values are skipped; the first non-blank candidate must be a valid `http(s)` URL with a host (no credentials, fragment, backslash, or control characters). An invalid first non-blank candidate fails immediately as a syntax error (exit 2) without falling back to the environment variable, default, another network, or a config file. The bridge grammar rejects `--rpc-url`, `--solana-rpc-url`, `--config`, and `--network`; Solana `UNICLAVIGER_RPC_URL` and Solana network settings never participate in Ethereum Mainnet, Arbitrum One, or Iris resolution. The Solana endpoint used for Solana chain reads/writes is the existing Solana mainnet RPC setting (`UNICLAVIGER_RPC_URL` or `https://api.mainnet-beta.solana.com`), resolved once by the Host runtime, and never substitutes for EVM/Iris. The selected EVM endpoint is only validated and profile-bound by the EVM adapter, and the selected Iris endpoint is validated by the CCTP Iris adapter, which owns Iris GET headers, HTTP/HTML/shape/transport classification and bounded diagnostics; the Host never re-selects a default or environment candidate, falls back to another source, or rewrites those classifications. Public RPCs (no API key) can see the public address and transaction intent before simulation or submission; simulation-only still sends public addresses and transaction intent to the selected endpoint. The selected endpoint is never silently swapped; rate limiting reports the affected network and preserves progress. EVM chain-id verification, pending nonce, EIP-1559 fee planning (reads latest block `baseFeePerGas` and `eth_maxPriorityFeePerGas` and applies 2x base-fee headroom, never a zero or stale fee cap) and gas estimation are owned by the evm VerifyNetwork/ReadNonce/ReadFeeQuote/EstimateGas operations; EVM/Solana submit failures carry bounded de-identified `diagnostics` categories including `rpc_rejected`, `http_rejected`, `transport_error`, `timeout`, `local_validation`, and `precondition`, with `rpcErrorCode`/`rpcErrorData`/`httpStatus` preserved where present.

### Bridge signer rules

- Bridge simulation/read-only commands never contact the signer. Execute-mode bridge writes use the same independent `uniclaviger-signer` process and sign socket only; the CLI never links OpenSSL, never reads keys/passphrases, never touches the control socket, and never uses Solana `--rpc-url` as a bridge endpoint.
- Signer v2 has two independent slots: `solana_ed25519` (Solana mainnet-beta) and `evm_ecdsa` (Ethereum Mainnet/Arbitrum One), each with its own encrypted PKCS#8 key file, public identity, unlock state, idle timeout, failure/cooldown, and audit. Unlocking one slot never authorizes the other; scheme/chain/slot/expected identity/capability mismatches, locked, offline, or denied signing fail closed. Legacy single-key startup is one Solana slot, and legacy v1 signer requests remain Solana-only; v2 clients reject a v1-only signer with an explicit protocol/capability error instead of downgrading.
- An EVM slot adds `--evm-key <encrypted-pem> --evm-public-key <0x-uncompressed-public-key> --evm-address <0x-address>` to `serve`; `unlock`/`lock`/`status` accept `--slot solana_ed25519|evm_ecdsa` (omitting it keeps the legacy Solana-only behavior). Both key files must be regular non-symlink files owned by the Signer Host, `0600`, in a `0700` parent, absolute, and encrypted PKCS#8 PEM (plaintext/unencrypted rejected); passphrases remain `/dev/tty` or inherited fd only, zeroized immediately.
- Solana CCTP burn execution needs a one-time ephemeral message-transmitter event-account signature. The Signer Host allocates through its closed `AllocateEvent` operation an in-memory Ed25519 event key bound to one transfer id, burn step, Solana mainnet-beta, public key, handle, and 300000 ms capability expiry; signing goes only through the separate closed `SignEvent` operation, which checks the handle, full binding, digest and one-time lifecycle through `AuthorizeEventUseTask` and makes one openssl-signer `SignEventTask` provider call; allocation is not signing, used/expired/retired/wrong-transfer handles produce no new signature, it is not a signer slot, cannot sign arbitrary digests, EVM requests, or another transfer, and its secret never leaves Signer Host memory or enters Host/store/preview/audit. The Host receives only public key, signature, and frozen signed bytes; the capability expires or retires and is wiped through the closed `RetireEventTask` operation, which owns explicit retirement, fixed-TTL expiry cleanup and service-end cleanup, and unknown delivery does not treat the capability as definitely failed (only definite pre-broadcast rejection retires it). P0 does not reclaim event-account rent (only rent display and manual guidance; reclaim is P1).

## Signer commands summary

`uniclaviger-signer` is an independent process and does not depend on the CLI Host:

```text
uniclaviger-signer serve --socket <path> --control-socket <path> --key <encrypted-pem> --public-key <base58> [--evm-key <encrypted-pem> --evm-public-key <0x-hex> --evm-address <0x-hex>] [--idle-timeout <secs>] [--provider openssl|hardware] [--openssl-path <path>] [--max-frame-bytes <n>] [--max-unlock-attempts <n>] [--cooldown-secs <n>] [--socket-timeout-secs <n>]
uniclaviger-signer unlock --control-socket <path> [--passphrase-fd <n>] [--slot solana_ed25519|evm_ecdsa]
uniclaviger-signer lock --control-socket <path> [--slot solana_ed25519|evm_ecdsa]
uniclaviger-signer status --control-socket <path> [--slot solana_ed25519|evm_ecdsa]
uniclaviger-signer --version
```

- `serve` starts in `Locked` state and does not read or decrypt keys until `unlock`; it creates separated sign and control Unix sockets in a 0700 directory with 0600 socket files and peer UID checks. The Solana slot is always configured by `--key`/`--public-key`; the optional EVM slot requires all three of `--evm-key`, `--evm-public-key`, and `--evm-address`. v1 `GetIdentity` returns the legacy Ed25519/Solana identity/provider/state and v1 `SignMessage` returns `SignerLocked` while locked. v2 requests bind protocol version 2, slot, scheme, chain, capability, expected public identity, digest, and message bytes; `status --slot <slot>` prints one JSON public slot identity (slot, scheme, capability, chains, public identity, unlock state) without secrets. Legacy single-key startup is equivalent to one Solana slot, and omitting `--slot` keeps legacy Solana-only unlock/lock/status semantics; a missing slot is never guessed.
- `unlock` reads one passphrase line from `/dev/tty` (echo disabled) or an inherited numeric fd and sends one `Unlock` control request; both ends zeroize the passphrase buffer immediately. No passphrase string via argv, environment, or file path is accepted. `lock` locks explicitly; `status` prints `locked` or `unlocked`. For owner-authorized macOS automation, the optional helper `skills/uniclaviger-signer/scripts/keychain-unlock.py` reads a fixed macOS Keychain generic password item in memory and passes it to that inherited fd; it is outside the CLI and Signer Host binaries and fails closed on Keychain/socket/timeout/unlock errors. See [docs/signing/signer-host.md](signing/signer-host.md).
- While unlocked, only a successful signature resets that slot's idle deadline (default 300 seconds, allowed range 1–86400 seconds). Explicit lock, idle timeout, SIGTERM/SIGINT, or key-file metadata changes drop that slot's cached key and return it to `Locked`; the other slot's unlock state, timeout, failure count, and cooldown are separate. Failed unlocks per slot (default 5) trigger cooldown (default 30 seconds, `TooManyUnlockAttempts`). `hardware` provider is reserved and fails closed (`HardwareSignerUnavailable`); no OS keychain signer provider or hardware wallet integration exists. Unlocking through the optional helper does not bypass simulation or the `--execute --confirm-digest <64 hex>` gate.
- Ephemeral Solana event-account capability: the v2 `AllocateEvent` sign-socket operation allocates a one-time in-memory Ed25519 key bound to transfer id, burn step, Solana mainnet-beta, public key, handle, and 300000 ms expiry, and the v2 `SignEvent` operation signs once under that full binding through `AuthorizeEventUseTask` and one openssl-signer `SignEventTask` provider call, and the v2 `RetireEvent` operation (`RetireEventTask`) owns explicit retirement, fixed-TTL expiry cleanup and service-end cleanup; it can sign only that frozen burn message digest, is not a persistent slot, is wiped/retired after use or expiry, and never appears in Host/store/preview/audit. No persistent event key exists, unknown delivery never retires it as a definite failure, and rent reclaim is not implemented in this release (read-only rent display/guidance only).
- Key file requirements (both slots): regular file (not symlink), owned by Signer Host effective UID, 0600, absolute path, parent directory 0700, ≤64 KiB; a single encrypted PKCS#8 PEM block of the slot's type (Ed25519 for Solana matching `--public-key`, secp256k1 for the EVM slot matching both `--evm-public-key` and `--evm-address`). Plaintext/unencrypted keys, wrong key types, and mismatched identity are rejected. Key files, passphrases, and secrets never enter the CLI, agent, environment, logs, records, previews, or reports. Full operation, key generation, format, and limits are in [docs/signing/README.md](signing/README.md), [docs/signing/signer-host.md](signing/signer-host.md), [docs/signing/key-generation.md](signing/key-generation.md), and [docs/signing/limits.md](signing/limits.md).

## Tests and manual mainnet smoke

- Default tests are fully offline: fake signer servers (keys generated at runtime), scripted RPC/Iris/time/sleeper transports, and synthetic or captured public fixtures under `fixtures/klend/`, `fixtures/rpc/`, `fixtures/bridge/`, and `fixtures/transactions/`. They do not read real keys, do not connect to the network, and do not touch an OS keychain. Acceptance lives in `crates/host/cli/tests/` (`position_cli`, `position_modes`, `position_flow`, `position_execute`, `position_replay`, `position_tracking`, `position_endpoint`, `position_scope_cli`, `position_scope_capture`, `position_docs`, `bridge_cli`, `bridge_modes`, `bridge_flow`, `bridge_execute`, `bridge_status`, `bridge_resume`, `bridge_endpoint`, `bridge_fault`, `bridge_docs`, `bridge_compatibility`, `write_acceptance`, `write_wiring`, `write_boundaries`, `signer_boundary_audit`, `mainnet_smoke`, etc.), `crates/plugins/terminal/tests/`, and each plugin's own tests. `write_boundaries.rs` and `signer_boundary_audit.rs` assert the CLI does not read keys, dependency-tree boundaries, bridge plugin boundaries, and binary-symbol boundaries.
- Mainnet smoke: four tests in `crates/host/cli/tests/mainnet_smoke.rs` are `#[ignore = "requires network; opt in with UNICLAVIGER_RUN_MAINNET_SMOKE=1"]`. **They run only when manually setting `UNICLAVIGER_RUN_MAINNET_SMOKE=1`, and print a skip message when unset**; manual smoke is **not CI**; release checklist requires running the read-only bridge simulation smoke and the read-only Iris attestation smoke once manually and recording observation. Default `cargo test` does not run them and CI does not run them.

  ```sh
  UNICLAVIGER_RUN_MAINNET_SMOKE=1 cargo test --locked --offline -p uniclaviger-host --test mainnet_smoke -- --ignored --exact mainnet_smoke_query_returns_parsed_report_without_stub_failures --nocapture
  UNICLAVIGER_RUN_MAINNET_SMOKE=1 cargo test --locked --offline -p uniclaviger-host --test mainnet_smoke -- --ignored --exact mainnet_collateral_simulation_smoke_builds_unsigned_tx_without_signing --nocapture
  UNICLAVIGER_RUN_MAINNET_SMOKE=1 cargo test --locked --offline -p uniclaviger-host --test mainnet_smoke -- --ignored --exact mainnet_solana_bridge_burn_simulation_smoke_is_read_only --nocapture
  UNICLAVIGER_RUN_MAINNET_SMOKE=1 cargo test --locked --offline -p uniclaviger-host --test mainnet_smoke -- --ignored --exact mainnet_iris_attestation_read_only_smoke_uses_required_headers --nocapture
  ```

  - The read-only query smoke uses a temporary config directory, public wallet `UNICLAVIGER_SMOKE_WALLET` (default `Cv4Yf4…9zo9r`), read-only access, no signing, no sending, no keychain credentials, and only checks that the report parses without old URL/404/auth/stub failures (no market-value or latency parity threshold).
  - The collateral simulation smoke uses only the public simulation capability: it reads public mainnet accounts, builds a canonical v0 transaction, and calls `simulateTransaction` (`sigVerify:false`, `replaceRecentBlockhash:false`) through a recording transport that forbids `sendTransaction` and `getSignatureStatuses`. **No key reads, no signer connection, no signing, no sending.** Public parameters can be overridden with `UNICLAVIGER_SMOKE_WALLET`, `UNICLAVIGER_SMOKE_MARKET`, `UNICLAVIGER_SMOKE_OBLIGATION`, `UNICLAVIGER_SMOKE_RESERVE`, `UNICLAVIGER_SMOKE_OPERATION=deposit|withdraw|repay|borrow` (default `deposit`), `UNICLAVIGER_SMOKE_LIQUIDITY_BASE_UNITS` (default `1000000`), `UNICLAVIGER_SMOKE_COLLATERAL_BASE_UNITS`, `UNICLAVIGER_SMOKE_ALL=1`, and `UNICLAVIGER_RPC_URL`.
  - Observation labels: early refusal is marked `status=incomplete_simulation`; an RPC program simulation `err` is marked `status=simulation_failed`; **only `SimulationOutcome::Passed` prints `status=passed`** and `mainnet simulation smoke ok:`. Results are manual observation only, do not block release, and `cargo test` exit 0 itself is not success evidence.
  - The Solana bridge burn simulation smoke drives the formal `burn --source solana-mainnet-beta --destination arbitrum-one ... --json` simulate-only path through a recording transport: exactly one `simulateTransaction`, zero `sendTransaction`/`getSignatureStatuses`/EVM calls, zero Iris contact, zero signer contact and zero key reads; it reports whether the step produced a digest/messageId or a fixed error plus sanitized diagnostics. Payer/recipient/amount/fee-bound/mode/RPC can be overridden with `UNICLAVIGER_SMOKE_PAYER` (or `UNICLAVIGER_SMOKE_WALLET`), `UNICLAVIGER_SMOKE_RECIPIENT`, `UNICLAVIGER_SMOKE_AMOUNT`, `UNICLAVIGER_SMOKE_FEE_BOUND`, `UNICLAVIGER_SMOKE_MODE`, and `UNICLAVIGER_RPC_URL`. It is manual observation only; real signing/sending/on-chain inclusion remain unproven. Release reviewers run it once manually as a checklist item and record the observed result. Release checks also run `python3 scripts/validate_evm_submit_fixtures.py` for the real read-only Arbitrum fee/error captures and synthetic submit-rejection classification vector, and `python3 scripts/validate_evm_reconcile_fixtures.py` for the real read-only Arbitrum receipt/Iris captures, record fixtures, and synthetic reconcile vectors.
  - The Iris attestation read-only smoke sends one read-only Iris GET for a public Solana source signature using the production `User-Agent: uniclaviger/<version>` and `Accept: application/json` request contract (overridable with `UNICLAVIGER_SMOKE_STATUS_TX_SIGNATURE` and `UNICLAVIGER_IRIS_URL`), forbids signer contact/signing/sending/EVM writes, and records whether the response classifies as ready/pending/rate-limited with no structured HTTP/format diagnostic. It is manual observation only and not CI.
- Bridge verification is offline only (fixtures including real de-identified simulateTransaction captures under `fixtures/rpc/solana-bridge-simulate/`, real de-identified Iris HTTP captures under `fixtures/iris-http/` with `scripts/validate_iris_http_fixtures.py`, real de-identified Arbitrum receipt/Iris reconcile captures and reconciled receive-failed record under `fixtures/rpc/evm-bridge-reconcile/` with `scripts/validate_evm_reconcile_fixtures.py`, scripted EVM/Solana/Iris transports, fake signer double, deterministic clock, fault injection). The real read-only status evidence in `fixtures/iris-http/evidence/mainnet-status-ready.json` shows the known transfer resolving as `attestation_ready` with the canonical attested message id and no write actions; a separate real read-only `receive --simulate-only` observation on a temporary store copy of the reconciled record produced exit 0, canonical `messageId=ae3f85…`, and a fresh digest with no signer/send and no change to the original record (see `docs/bridge.md`). Mainnet real bridge signing/sending/on-chain inclusion, actual destination receive/credit, live Fast capacity, real chain fees, live Iris behavior beyond the recorded read-only captures/status observation, and public RPC stability are **unproven / post-launch observation** and are not a release gate; no refund or arrival-time guarantee exists. See [docs/bridge.md](bridge.md#verification-status-and-honest-limits).
