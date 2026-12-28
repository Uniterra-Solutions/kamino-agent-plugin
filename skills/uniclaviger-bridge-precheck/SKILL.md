---
name: uniclaviger-bridge-precheck
description: "Quote and precheck a Circle CCTP V2 native-USDC cross-chain bridge transfer with uniclaviger routes, quote, and prepare between Ethereum Mainnet or Arbitrum One and Solana mainnet-beta. Read-only: lists routes, Standard/Fast fees, limits, balances, allowances, ATA/rent and approval gaps, and discloses public RPC visibility before simulation. Use when estimating a bridge transfer or checking prerequisites before approve, burn, or receive."
license: "MIT"
compatibility: "macOS and Linux; requires the uniclaviger CLI on PATH. No signer is needed for routes, quote, or prepare."
metadata:
  author: "Uniterra Solutions"
  version: "0.2.0-beta.1"
  tags: "uniclaviger, bridge, cctp, quote, precheck, usdc, read-only, simulate-only"
  related-skills: "uniclaviger-bridge-approve, uniclaviger-bridge-burn, uniclaviger-bridge-status, uniclaviger-bridge-resume, uniclaviger-bridge-receive, uniclaviger-signer"
---

# Uniclaviger Bridge Precheck and Quote

Use this skill as an independent entry point to discover approved bridge routes and produce a read-only quote or precheck plan for a CCTP V2 native-USDC transfer.

## Inputs

- Source chain and destination chain, or neither for `routes`: one of `ethereum-mainnet`, `arbitrum-one`, `solana-mainnet-beta`.
- Optional mode: `standard` (default when omitted) or `fast`.
- For `quote`: `--source`, `--destination`, and `--amount <USDC>`.
- For `prepare`: `--source`, `--destination`, `--payer <address>`, `--recipient <address>`, `--amount <USDC>`, and `--fee-bound <USDC>`; `--mode` is optional (default `standard`).
- For `approve` prerequisite details: the `--token` (native USDC contract on the EVM source) and `--spender` (the reviewed CCTP TokenMessengerV2 spender) are verified by the CLI; do not invent addresses.
- Optional output/endpoint options: `--json`, `--ethereum-rpc-url <url>`, `--arbitrum-rpc-url <url>`, `--iris-url <url>`.

Amount grammar: `--amount` and `--fee-bound` are canonical ASCII decimals with at most six fractional digits; the amount must be greater than zero and at most `10000000` USDC, with no truncation or splitting. `--fee-bound` must be less than `--amount`. Never pass raw base units.

## Read-only or write

This skill is read-only. `routes`, `quote`, and `prepare` never sign, never broadcast, and never open a signer. They do not accept `--execute` or `--confirm-digest` (a syntax error, exit 2). No signer unlock is needed; do not ask the user to unlock a signer or provide a key or passphrase.

`prepare` may simulate at most the one step that is currently executable, without signing or sending. If the destination proof is not available, state explicitly that the destination step has not been simulated.

## Commands

```sh
# List supported routes and their Standard/Fast limits
uniclaviger routes --json

# Optional route and mode filter
uniclaviger routes --source ethereum-mainnet --destination solana-mainnet-beta --mode fast --json

# Quote an exact transfer amount (mode defaults to standard)
uniclaviger quote \
  --source ethereum-mainnet --destination solana-mainnet-beta \
  --amount 100.000000 --json

# Precheck a full transfer plan with a fee cap
uniclaviger prepare \
  --source arbitrum-one --destination solana-mainnet-beta \
  --payer 0x1111111111111111111111111111111111111111 \
  --recipient Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r \
  --amount 100.000000 --fee-bound 1.000000 \
  --mode standard --json
```

Only the four approved bidirectional native-USDC routes are supported: `ethereum-mainnet` <-> `solana-mainnet-beta` and `arbitrum-one` <-> `solana-mainnet-beta`. `devnet`, `testnet`, same-chain, and EVM-to-EVM routes are rejected before any I/O.

## Public RPC disclosure

Before running `quote` or `prepare`, disclose to the user which endpoints will be contacted: the selected EVM public RPC for the source chain, the Solana RPC for a Solana endpoint, and the public Iris attestation API. Public RPC endpoints can see the public payer/recipient addresses and the transaction intent before any simulation or submission. The selected endpoint is never silently swapped.

Endpoint resolution is per network and uses only these keys, in order, taking the first non-blank value:

- Ethereum Mainnet: `--ethereum-rpc-url` > `UNICLAVIGER_ETHEREUM_RPC_URL` > `https://ethereum-rpc.publicnode.com`
- Arbitrum One: `--arbitrum-rpc-url` > `UNICLAVIGER_ARBITRUM_RPC_URL` > `https://arb1.arbitrum.io/rpc`
- Iris: `--iris-url` > `UNICLAVIGER_IRIS_URL` > `https://iris-api.circle.com`

An invalid first non-blank value is rejected immediately (exit 2); it never falls back to the next layer, another network, config-file endpoint keys, the generic `--rpc-url`, or the Solana `UNICLAVIGER_RPC_URL`.

## Quote fields and limits

Read one `bridge-output/v1` report (text or `--json`). The quote separates the transfer amount, protocol fee estimate, fee bound, maximum debitable USDC, minimum received, source and destination native chain fees, approve cost, and Solana rent. Estimated values carry their observation time (`quotedAt`) and units. Unknown values are `null` with a reason and are never filled with zero; if required fees are unknown, stop.

`prepare` shows full public addresses, expected received amount, balances, chain fees, allowance and account gaps. Stop before any write when the report shows:

- unsupported route or network, invalid address or zero EVM address, wrong chain, wrong/non-native USDC;
- missing Solana USDC ATA for the recipient on the destination side (the first version never creates an ATA; stop before burn);
- insufficient source USDC, insufficient known chain fee or rent on either side;
- known pause, freeze, or denylist state;
- unknown critical data (mark unknown and stop; never claim all controls were cleared);
- `fast` mode with unavailable capacity, or an estimated fee above the agreed fee bound.

Mode rules: omitting `--mode` means `standard`. `fast` must be explicitly requested and you must disclose its capacity limit and slowdown risk to the user. The confirmed quote is the fee cap; no buffer is added silently. If the protocol later treats a submitted transfer as Standard, report both requested and actual mode; never re-burn or add fees.

## Stop points

Stop and report the report's fixed `error.code`, `error.stage`, `error.retryable`, `error.nextAction`, `nextStep`, and `missingReasons` when:

- the route/chain/mode/amount/fee bound is rejected (exit 2 syntax error writes only stderr);
- any precheck gap above is present (exit 1 with a complete report);
- endpoint retrieval is unavailable, rate limited, or times out; preserve last-known facts and report the affected network instead of switching endpoints;
- the report says `approval_required` or `approval_insufficient` (on an EVM source): continue only through `uniclaviger-bridge-approve` after the user agrees;
- the operator wants to submit a step: this skill never submits; hand off to `uniclaviger-bridge-approve` (EVM source allowance only), then `uniclaviger-bridge-burn`.

## Errors and next step

Use `nextStep` and `error.code` rather than free-text guesses:

- `invalid_input`, `unsupported_route`, `unsupported_network`, `invalid_address`, `zero_address`, `wrong_chain`, `invalid_amount`, `amount_out_of_bounds`, `invalid_fee_bound`, `net_amount_not_positive`: fix the input and rerun precheck; never bypass validation.
- `wrong_mint`, `wrong_owner`: use native USDC and the correct recipient owner/token account.
- `missing_ata`: the recipient must create the Solana USDC ATA first; this version stops before burn and never creates it.
- `insufficient_balance`, `insufficient_chain_fee`, `insufficient_rent`: fund the affected chain/account and rerun precheck.
- `paused`, `frozen`, `denylisted`: stop; report the chain, reason, and that the user must resolve it with the issuer or protocol.
- `source_unavailable`, `rate_limited`, `quote_unavailable`, `fee_unknown`: preserve the affected network and last-known facts; retry later with the same endpoint or explicitly choose a different valid endpoint.
- `approval_required`, `approval_insufficient`: use `uniclaviger-bridge-approve` for the EVM source, then rerun precheck and burn simulation.
- `fee_exceeded`: stop and offer a fresh quote rather than increasing fees silently.
- `confirmation_required`, `confirmation_expired`, `confirmation_digest_mismatch`, `execution_disabled`: this skill cannot execute; rerun a fresh simulation in the appropriate write skill and ask the user to confirm the new digest.
- `manual_intervention`: surface the evidence and manual-handling guidance; do not promise a refund.
- Next-step mapping from the report: `nextStep: "fix_input"` -> fix inputs; `precheck`/`quote` -> rerun precheck; `approve` -> `uniclaviger-bridge-approve`; `burn` -> `uniclaviger-bridge-burn`; `wait_for_attestation`/`request_reattestation`/`receive`/`resume`/`check_status` -> the matching bridge skill.

## Signer guidance

This skill never opens a signer and never requires an unlock. If the user later decides to execute a write step, direct them to the independent `uniclaviger-signer` host through the `uniclaviger-signer` skill, and unlock only the per-slot key needed for that step (EVM slot for Ethereum Mainnet/Arbitrum One, Solana slot for Solana mainnet-beta). Unlocking one slot never authorizes the other. Never ask for or handle a private key, seed phrase, or passphrase in chat, CLI arguments, environment variables, files, or logs.

## Output and exit codes

Output uses the independent `bridge-output/v1` schema (never `tx-output/v2`). Key fields: `schemaVersion`, `command`, `stepResult`, `submitted` (`false`/`true`/`unknown`), `transferStatus`, `transferId`, `route`, `mode`, `amount`, `quote`, `sourceTx`, `destinationTx`, `messageId`, `attestation`, `confirmationDigest`, `expiresAt`, `nextStep`, `error`, `warnings`, `missingReasons`, `observedAt`. Amounts are exact decimal strings; missing values are `null` with a `missingReasons` entry.

Exit codes: a valid query with partial/pending results exits 0; a successful step simulation exits 0; business failure exits 1; syntax errors write only stderr and exit 2. `routes`/`quote`/`prepare` exit 0 does not mean funds moved or a transaction was submitted.
