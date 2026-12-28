---
name: uniclaviger-portfolio
description: "Read Kamino positions with the read-only uniclaviger query/positions commands over the local wallet binding, including JSON output, Portfolio and Metrics endpoint overrides, coverage and completeness status, PnL gaps, and issue handling. Use when the user wants to inspect positions, LTV, net value, or portfolio data without signing or submitting transactions."
license: "MIT"
compatibility: "macOS and Linux; requires the uniclaviger CLI on PATH and an existing local wallet binding."
metadata:
  author: "Uniterra Solutions"
  version: "0.2.0-beta.1"
  tags: "uniclaviger, portfolio, positions, read-only, query, json"
  related-skills: "uniclaviger-account-binding, uniclaviger-collateral, uniclaviger-debt"
---

# Uniclaviger Portfolio Read-Only Query

Use this skill to inspect a bound public wallet's Kamino positions with the read-only `query` / `positions` commands.

## What this covers

- `uniclaviger query` and its alias `uniclaviger positions`.
- Reading from the bound wallet in the selected `--config` / `--network` scope.
- Single `GET /portfolio/{wallet}` Portfolio data, KLend obligation scanning over RPC, and supplemental Metrics endpoints for PnL and metrics.
- Text and `--json` (`cli-output/v1`) output, including coverage, positions, groups, and issues.
- Endpoint precedence via `--rpc-url`, `--portfolio-url`, `--metrics-url`, environment variables, and built-in defaults.
- Interpreting `complete`, `partial`, and `error` reports, including PnL truncation and missing-source gaps.

## What this does not cover

- Creating, changing, or clearing a binding (`uniclaviger-account-binding`).
- Transaction simulation, signing, or submission (`uniclaviger-collateral`, `uniclaviger-debt`, `uniclaviger-signer`).
- Computing a hypothetical post-operation health factor or borrow capacity. `query` reports observed position data; use the simulate-only mode of the write skills for projected `risk.before` / `risk.after` values.
- Standalone farm operations. The CLI supports no standalone farm stake, unstake, claim, or reward commands.
- Trading, liquidation, bridging, or any operation not exposed by `uniclaviger query`/`positions`.

## Prechecks

1. `uniclaviger --version` succeeds.
2. A public wallet is bound for the exact scope you intend to query:

```sh
uniclaviger view --network mainnet-beta --config default --json
```

Expected `binding.state` is `bound` with the full public wallet address. If unbound or cleared, stop and use `uniclaviger-account-binding` first; `query` does not accept `--wallet`. A query on an unbound scope returns `status: "error"`, issue code `unbound`, exit 1, and makes zero source requests.

3. Use `--network mainnet-beta`. Only `mainnet-beta` is supported for real reads; `devnet` and `testnet` fail with `UnsupportedNetwork` before any HTTP/RPC request.
4. Network access is available to the public RPC and the Kamino Portfolio/Metrics endpoints. Read-only queries send the public wallet address to those endpoints; do not send secrets.
5. If needed, choose explicit endpoint overrides. Precedence for read-only commands is flag > environment variable > built-in default:
   - RPC: `--rpc-url` > `UNICLAVIGER_RPC_URL` > `https://api.mainnet-beta.solana.com`
   - Portfolio base URL: `--portfolio-url` > `UNICLAVIGER_PORTFOLIO_URL` > `https://api.kamino.finance`
   - Metrics base URL: `--metrics-url` > `UNICLAVIGER_METRICS_URL` > `https://api.kamino.finance`
   Blank candidates are skipped; a selected endpoint failure is reported as a gap and never silently falls back to another endpoint.

## What the report contains

`query` and `positions` return the frozen `wallet-positions/v1` / `portfolio-positions@2026-12-18.1` contract in `cli-output/v1`. JSON top-level keys include:

- `schemaVersion`: `"cli-output/v1"`
- `command`: `"query"`
- `binding`: `{ "revision", "state", "wallet" }`
- `scope`: `{ "configId", "network" }`
- `target`: query wallet, request id, scope, read time, page version, or `null` when unbound
- `observedAt`, `slotRange`, `scopeVersion`
- `coverage`: sections, accounts, conflicts, slot range
- `status`: `"complete"`, `"partial"`, or `"error"`
- `groups` and `positions`: position records from portfolio sections, including Borrowing/Lending fields such as deposit and borrow quantities, net value and LTV where sources provide them; Multiply; Leverage; Earn; PrivateCredit; Liquidity; Staking; WithdrawTickets
- `issues`: fixed `code`, `affected`, `reason`, `nextStep`, and `retryable` fields for gaps, conflicts, unbound state, or source failures

Text output includes lines such as `Command: query`, `Binding: bound`, `Wallet: ...`, `Status: ...`, `Result: complete — N position record(s) listed.`, `Coverage:`, `Positions:`, and `Issues:`. The phrase `no positions found in the verified scope` appears only for a proven complete empty result; never treat `partial` or `error` as empty or as no debt.

## Simulation-first and confirmation

`query` and `positions` are strictly read-only. They do not build, simulate, sign, or submit transactions, do not open a signer socket, and do not accept `--execute` or `--confirm-digest`. There is no simulate-first or confirmation step for this skill because no transaction is created. Do not invent a write action from a read-only report; for collateral or debt operations use the corresponding write skill and follow its simulate-first flow.

## Examples

```sh
# Confirm the binding first (read-only)
uniclaviger view --network mainnet-beta --config default --json

# Readable text report
uniclaviger query --network mainnet-beta --config default

# Same command via the positions alias as one JSON document
uniclaviger positions --network mainnet-beta --config default --json

# Explicit endpoints (flags override environment and defaults)
uniclaviger query --network mainnet-beta --config default --json \
  --rpc-url https://api.mainnet-beta.solana.com \
  --portfolio-url https://api.kamino.finance \
  --metrics-url https://api.kamino.finance
```

Use `--config <id>` to select a different local binding scope; default is `default`. Use `--json` for machine parsing so free-text wording is never parsed.

## Error handling and exit codes

- Exit 0: `status` is `complete` or `partial`; read the report and issues. `partial` means some sources failed, were truncated, or were missing; listed positions are known facts and others may be missing. Retry after resolving retryable issues; do not treat partial as empty.
- Exit 1: `status` is `error`, including an unbound binding (`issue.code == "unbound"`, `nextStep` `"bind a public address first"`). Do not treat an error report as empty or as no debt.
- Exit 2: syntax, unknown option, unsupported command, invalid network name, or invalid option value; only stderr is written and no report is produced.
- Source failures such as timeout, 429, 404, HTTP errors, malformed JSON, section errors, stream-held sections, or missing slot context become coverage gaps or conflicts in `issues` rather than fabricated zero values. Review `issue.code`, `reason`, `nextStep`, and `retryable`; fix the endpoint/network or retry later.
- Conflicting observations from two sources are preserved with `conflicting_observation` issues; review both observations rather than discarding one.
- PnL or metric data marked partial or `truncatedHistory` must not be described as full-period performance. Missing values are not zero.
- `UnsupportedNetwork`: use `--network mainnet-beta`; no network request was sent.
- `uniclaviger: command not found`: complete `uniclaviger-install` first.
- Never request private keys, seed phrases, or passphrases for a read-only query; the command only needs a bound public address.
