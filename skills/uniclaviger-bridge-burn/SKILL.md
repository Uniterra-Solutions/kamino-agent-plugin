---
name: uniclaviger-bridge-burn
description: "Burn native USDC on the source chain for a Circle CCTP V2 bridge transfer with uniclaviger burn between Ethereum Mainnet or Arbitrum One and Solana mainnet-beta. Simulates first without signing, shows the irreversible-burn warning, requires the exact --execute --confirm-digest gate after explicit user confirmation, and never re-burns an unknown result."
license: "MIT"
compatibility: "macOS and Linux; requires the uniclaviger CLI on PATH. Real execution additionally requires an unlocked EVM or Solana slot on the independent uniclaviger-signer."
metadata:
  author: "Uniterra Solutions"
  version: "0.2.0-beta.1"
  tags: "uniclaviger, bridge, cctp, burn, evm, solana, usdc, simulate-only"
  related-skills: "uniclaviger-bridge-precheck, uniclaviger-bridge-approve, uniclaviger-bridge-status, uniclaviger-bridge-resume, uniclaviger-bridge-receive, uniclaviger-signer"
---

# Uniclaviger Bridge Burn

Use this skill as an independent entry point to simulate and, after explicit confirmation of the digest, submit the source-chain CCTP V2 burn for a native-USDC transfer. It supports both directions: Ethereum Mainnet or Arbitrum One to Solana mainnet-beta, and Solana mainnet-beta to Ethereum Mainnet or Arbitrum One.

## Inputs

- `--source <ethereum-mainnet|arbitrum-one|solana-mainnet-beta>` and `--destination <ethereum-mainnet|arbitrum-one|solana-mainnet-beta>` forming one of the four approved bidirectional native-USDC routes.
- `--payer <address>` on the source chain and `--recipient <address>` on the destination chain.
- `--amount <USDC>`: canonical ASCII decimal USDC, at most six fractional digits, greater than zero, at most `10000000`, no truncation or splitting.
- `--fee-bound <USDC>`: canonical decimal fee cap, strictly less than `--amount`.
- Optional `--mode <standard|fast>`: omitted means `standard`; `fast` must be explicitly requested and its capacity/slowdown risk disclosed. The fee bound is the confirmed cap with no silent buffer.
- Optional: `--json`, `--simulate-only`, `--ethereum-rpc-url <url>`, `--arbitrum-rpc-url <url>`, `--iris-url <url>`.

## Read-only or write

This is a write step. Default (no mode flag) is identical to `--simulate-only`: at most one simulate call, no signing, no broadcast, no signer opened, no status query for an unsent transaction, and `submitted: "false"` with null transaction identities and reasons. Real submission requires the exact same command and parameters plus both `--execute` and `--confirm-digest <64 hex>` after the user explicitly confirms the simulated digest.

Burn is a single step and is irreversible. Before any execution, warn that source-chain burn cannot be cancelled or refunded by the user; Circle's contract-level pause/denylist and USDC freeze still apply, and if Circle never attests the message there is no on-chain user-triggered refund path.

## Public RPC disclosure

Before simulation or submission, tell the user that the selected public RPC endpoints can see the public payer/recipient addresses and the transaction intent. Endpoint resolution is per network, taking the first non-blank candidate and never silently switching:

- Ethereum Mainnet: `--ethereum-rpc-url` > `UNICLAVIGER_ETHEREUM_RPC_URL` > `https://ethereum-rpc.publicnode.com`
- Arbitrum One: `--arbitrum-rpc-url` > `UNICLAVIGER_ARBITRUM_RPC_URL` > `https://arb1.arbitrum.io/rpc`
- Iris: `--iris-url` > `UNICLAVIGER_IRIS_URL` > `https://iris-api.circle.com`

The first non-blank value must be a valid `http(s)` URL with a host; an invalid non-blank value is rejected at parse time (exit 2) and never falls back to another layer, network, config file, `--rpc-url`, or Solana `UNICLAVIGER_RPC_URL`. Parameters such as `--config` and `--network` are not part of the bridge grammar and are rejected.

## Commands

Simulate first (no signer, no broadcast):

```sh
uniclaviger burn \
  --source ethereum-mainnet --destination solana-mainnet-beta \
  --payer 0x1111111111111111111111111111111111111111 \
  --recipient Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r \
  --amount 100.000000 --fee-bound 1.000000 \
  --mode standard --json
```

After the user explicitly confirms the exact 64-hex `confirmationDigest` from an executable simulated report, rerun the identical command and parameters with the pair:

```sh
uniclaviger burn \
  --source ethereum-mainnet --destination solana-mainnet-beta \
  --payer 0x1111111111111111111111111111111111111111 \
  --recipient Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r \
  --amount 100.000000 --fee-bound 1.000000 \
  --mode standard --json \
  --execute --confirm-digest <64-hex-digest>
```

A single `--execute` or `--confirm-digest`, `--yes`, TTY/stdin/environment authorization, duplicate options, or mixing with `--simulate-only` is rejected (exit 2). Execute mode accepts the execute-only `--signer-socket <path>` selector (shared with position execution; flag beats `UNICLAVIGER_SIGNER_SOCKET`); simulate/read-only mode ignores the environment socket and never opens the signer. The digest TTL is fixed at 300000 ms (300 seconds); expiry at or after `expiresAt`, clock regression, reuse, and cross-step reuse are rejected. Changing chain, account, recipient, amount, mode, or fee bound invalidates the old confirmation.

## Stop points

Stop before signing or sending when:

- precheck is incomplete or failing: on an EVM source the required allowance may be missing (`approval_required`/`approval_insufficient`) — use `uniclaviger-bridge-approve` first, then rerun burn simulation; approve success never substitutes for burn simulation;
- the Solana destination recipient USDC ATA does not exist (`missing_ata`): stop before burn; this version never creates an ATA;
- source USDC, known chain fee, or known rent is insufficient, or a known pause/freeze/denylist applies (`insufficient_balance`, `insufficient_chain_fee`, `insufficient_rent`, `paused`, `frozen`, `denylisted`); state the chain, reason, and remedy;
- critical data is unknown (`source_unavailable`, `rate_limited`, `quote_unavailable`, `fee_unknown`): mark unknown and stop; never claim all controls were cleared;
- `fast` capacity is insufficient or the estimated fee exceeds the fee bound (`fee_exceeded`): stop and offer a fresh quote; never silently add fees or re-burn;
- the report is `refused`, `simulation_failed`, `failed`, `rejected`, `needs_preview`, or lacks a usable saved preview/digest;
- the user has not explicitly confirmed the exact 64-hex digest within TTL; never treat your own reading of the preview as consent;
- the signer is locked, offline, mismatched, or denies signing: stop; never switch to another account, chain, or signature scheme;
- submit result is `unknown`: never automatically re-burn, re-sign, or submit the same request as a retry. Preserve the public transaction identity and reconcile first.

## Result and next step

On a confirmed source burn, report the public source transaction identity (`sourceTx`: EVM hash or Solana signature), `transferId` when available, `messageId` when available, and `stepResult: "confirmed"`. Mark the transfer as **not yet arrived** on the destination chain. Exit 0 means only this step succeeded; it never means destination completion.

- After confirmed burn: use `uniclaviger-bridge-status` to track attestation and destination status, `uniclaviger-bridge-resume` to re-check or request re-attestation after an interruption, and `uniclaviger-bridge-receive` only after the attestation is ready and a destination receive has been separately simulated.
- If the report has `transferStatus: "burn_unknown"` / `stepResult: "unknown"` / `submitted: "unknown"`: stop; use `uniclaviger-bridge-status` with the available transfer id or source transaction identity and preserve last-known facts. Only a definite source failure may lead to a fresh simulation and confirmation later.
- If `nextStep` is `wait_for_attestation`, `request_reattestation`, `receive`, `resume`, `check_status`, `manual_intervention`, or `complete`, follow it with the corresponding bridge skill; never invent actions outside the CLI.
- If protocol handling reports the submitted transfer was treated as Standard, show both requested and actual mode; do not re-burn or add fees.
- If `manual_intervention` is reported (for example Circle controls or missing evidence), present the evidence and manual-handling guidance; do not promise a refund.

## Errors and next step

Use `error.code`, `error.stage`, `error.retryable`, `error.nextAction`, `nextStep`, and `missingReasons` from `bridge-output/v1`:

- Syntax/input errors (exit 2, stderr only): unsupported route/chain/mode, wrong address family, invalid amount or fee bound (`--fee-bound` must be less than amount), duplicate options, single-flag/mixed execute syntax, invalid endpoint URL. Fix inputs and rerun simulation.
- Business refusals (exit 1): `unsupported_route`, `unsupported_network`, `invalid_address`, `zero_address`, `wrong_chain`, `invalid_amount`, `amount_out_of_bounds`, `invalid_fee_bound`, `net_amount_not_positive`, `wrong_mint`, `wrong_owner`, `missing_ata`, `insufficient_balance`, `insufficient_chain_fee`, `insufficient_rent`, `paused`, `frozen`, `denylisted`, `source_unavailable`, `rate_limited`, `quote_unavailable`, `fee_unknown`, `fee_exceeded`, `approval_required`, `approval_insufficient`, `simulation_failed`, `preview_unavailable`, `preview_consumed`, `confirmation_required`, `confirmation_digest_mismatch`, `confirmation_expired`, `execution_disabled`, `signer_unavailable`, `signer_locked`, `signer_identity_mismatch`, `signer_denied`, `invalid_signature`, `submit_rejected`, `submit_unknown`, `manual_intervention`.
- `approval_required`/`approval_insufficient`: run `uniclaviger-bridge-approve` for the EVM source, then restart burn simulation with fresh parameters and ask for a fresh digest.
- `submit_unknown` / `burn_unknown`: preserve the transaction identity, do not auto re-burn or re-sign, and reconcile with status before deciding.
- `preview_unavailable`, `preview_consumed`, `confirmation_expired`, `confirmation_digest_mismatch`: run a fresh simulation, show the new report, and ask for explicit confirmation again; never forge or edit previews.

## Signer guidance

Simulation and all read-only steps need no signer. For real execution, direct the user to unlock only the source chain's slot on the independent `uniclaviger-signer` host through the `uniclaviger-signer` skill: the EVM slot for Ethereum Mainnet or Arbitrum One, or the Solana slot for Solana mainnet-beta. The slots are separate; unlocking one never authorizes the other, and the signer identity must match the simulated payer/expected signer. Never request a private key, seed phrase, or passphrase in chat, CLI arguments, environment variables, files, or logs.

## Output and exit codes

One sealed `bridge-output/v1` report (never `tx-output/v2`) per invocation, in text or `--json`. Fields include `schemaVersion`, `command: "burn"`, `stepResult`, `submitted` (`false`/`true`/`unknown`), `transferStatus`, `transferId`, `route`, `mode`, `amount`, `quote`, `sourceTx`, `destinationTx`, `messageId`, `attestation`, `confirmationDigest`, `expiresAt`, `nextStep`, `error`, `warnings`, `missingReasons`, `observedAt`. Amounts are exact decimal strings; null fields carry `missingReasons`.

Exit codes: valid query/partial facts or successful simulation/confirmed step = 0; business failure or submit unknown = 1; syntax error = 2 with stderr only. Confirmed burn (exit 0) is only source-step success and must never be reported as destination arrival.
