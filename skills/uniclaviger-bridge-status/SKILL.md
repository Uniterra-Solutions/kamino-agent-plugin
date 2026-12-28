---
name: uniclaviger-bridge-status
description: "Inspect a Circle CCTP V2 bridge transfer read-only with uniclaviger status, without a signer, original session, or local preview. Looks up a transfer by transfer id or source chain plus transaction hash/signature, selects a message candidate explicitly when needed, and reports source, Iris attestation, destination status, last-known facts, next step, and retryability. Never triggers a new burn."
license: "MIT"
compatibility: "macOS and Linux; requires the uniclaviger CLI on PATH. No signer is needed."
metadata:
  author: "Uniterra Solutions"
  version: "0.2.0-beta.1"
  tags: "uniclaviger, bridge, cctp, status, read-only, recovery, usdc"
  related-skills: "uniclaviger-bridge-precheck, uniclaviger-bridge-burn, uniclaviger-bridge-resume, uniclaviger-bridge-receive, uniclaviger-signer"
---

# Uniclaviger Bridge Status

Use this skill as an independent entry point to check the current state of an existing CCTP V2 native-USDC bridge transfer. It is strictly read-only and works without the signer, without the original session, and without any local preview.

## Inputs

Provide one lookup form:

- `--transfer-id <id>`: the checked transfer identifier returned by a prior step, optionally with `--message-id <64 hex>`.
- Or `--source <chain>` plus source transaction identification:
  - for `ethereum-mainnet` or `arbitrum-one`: `--tx-hash <hash>`;
  - for `solana-mainnet-beta`: `--tx-signature <signature>`;
  - optional `--destination <chain>` to narrow the approved route;
  - optional `--message-id <64 hex>` when more than one message candidate exists.

Optional `--json` and network-specific endpoint options: `--ethereum-rpc-url <url>`, `--arbitrum-rpc-url <url>`, `--iris-url <url>`.

Do not mix `--transfer-id` with `--source` transaction selection. The source chain and transaction type must match: EVM hashes are 32-byte hex for EVM sources; Solana signatures are Base58 for the Solana source. Never guess a candidate or fabricate a transfer id.

## Read-only or write

This skill is read-only. `status` never signs, never submits a transaction, and never opens a signer. It does not accept `--execute` or `--confirm-digest`; those flags are a syntax error (exit 2) for `status`. **Entering status must never trigger a new approve, burn, or receive.** It only reads chain/Iris/store facts and projects a report.

No signer unlock is needed or requested. Do not ask the user to unlock a signer, provide a key, or share a passphrase for status.

## Public RPC disclosure

Before querying, tell the user which public endpoints will be read: the source/destination chain RPC as applicable and the public Iris attestation API. Public RPC endpoints can see queried public addresses and transaction identifiers; no secrets are sent. The selected endpoint is never silently swapped, and an invalid first non-blank endpoint value fails immediately with exit 2:

- Ethereum Mainnet: `--ethereum-rpc-url` > `UNICLAVIGER_ETHEREUM_RPC_URL` > `https://ethereum-rpc.publicnode.com`
- Arbitrum One: `--arbitrum-rpc-url` > `UNICLAVIGER_ARBITRUM_RPC_URL` > `https://arb1.arbitrum.io/rpc`
- Iris: `--iris-url` > `UNICLAVIGER_IRIS_URL` > `https://iris-api.circle.com`

Config-file endpoint keys, the generic `--rpc-url`, and Solana `UNICLAVIGER_RPC_URL` do not participate in EVM/Iris resolution.

## Commands

```sh
# By transfer identifier
uniclaviger status --transfer-id <transfer-id> --json

# By source transaction (EVM example)
uniclaviger status \
  --source ethereum-mainnet --tx-hash 0x<64-hex-transaction-hash> --json

# By source transaction (Solana example)
uniclaviger status \
  --source solana-mainnet-beta --tx-signature <base58-signature> --json

# Select one message when multiple candidates exist
uniclaviger status \
  --source ethereum-mainnet --tx-hash 0x<64-hex-transaction-hash> \
  --message-id <64-hex-message-id> --json
```

The command resolves the transfer record when present and reads source receipt/event facts, Iris attestation facts, and destination facts as available. It distinguishes:

- source transaction pending / failed / unknown;
- attestation pending, expired (`attestation_expired` / fast-expired), ready, or rate-limited/unavailable;
- destination claim not started, simulated, pending confirmation, failed, unknown, or completed;
- manual intervention required.

Timeouts and rate limits preserve the last known facts and report the affected network; they never imply that funds were lost or that the transfer failed. If only the consumed message is known without destination credit evidence, report pending verification rather than completion.

## Stop points

Stop and present the report, without launching any other operation, when:

- multiple message candidates exist: stop and require explicit `--message-id` selection; never guess;
- no matching transfer is found (`no_matching_transfer`) or local record/store is unavailable or corrupt (`store_unavailable`, `store_corrupt`): report the fixed error and what lookup clue is needed; do not invent a transfer;
- RPC or Iris is unavailable, rate-limited, or timed out (`source_unavailable`, `rate_limited`, `attestation_rate_limited`): preserve last-known facts and the affected network, and retry later without switching endpoints silently;
- the report shows `attestation_pending`, `attestation_expired`, `attestation_rate_limited`, `destination_gas_insufficient`, `destination_proof_missing`, `message_mismatch`, `message_expired`, `message_already_consumed`, `manual_intervention`, `burn_unknown`, `receive_unknown`, or `submit_unknown`;
- a write action appears to be the next step: status itself never performs it. Hand off to `uniclaviger-bridge-resume` for re-check/re-attestation or to `uniclaviger-bridge-receive` for a new receive simulation after explicit confirmation.

## Errors and next step

Read `stepResult`, `transferStatus`, `submitted`, `attestation`, `sourceTx`, `destinationTx`, `messageId`, `nextStep`, `error`, `warnings`, and `missingReasons` from `bridge-output/v1`:

- `no_matching_transfer`: ask for a valid `--transfer-id` or source chain plus transaction hash/signature; do not guess.
- `multiple_candidates`: list the candidates from the report and ask the user to choose; rerun with `--message-id <64 hex>`.
- `source_unavailable`, `rate_limited`, `attestation_rate_limited`: keep last-known facts, state the affected network, and retry later. Do not infer loss of funds.
- `store_unavailable`, `store_corrupt`: report the store problem and rely on chain/Iris lookups if available; never fabricate a record.
- `attestation_pending`: transfer is burned and waiting for Iris; next step is to check again later or use `uniclaviger-bridge-resume` to resume.
- `attestation_expired`: explicit user request is needed to re-request attestation through `uniclaviger-bridge-resume`/`reattest`; re-attestation only asks Iris and never authorizes an on-chain action.
- `attestation_ready`: the next write step is `uniclaviger-bridge-receive`, which must first simulate and then receive separate explicit digest confirmation.
- `message_already_consumed`: if destination credit evidence exists, report completed; if only consumption is known, report pending verification and do not resend.
- `destination_gas_insufficient`: report the destination chain and remedy (fund destination gas); do not claim success.
- `destination_proof_missing`, `message_mismatch`, `message_expired`, `invalid_attestation`, `wrong_mint`, `wrong_owner`: stop; refuse destination claim; report the fixed code and next action.
- `manual_intervention`: surface the evidence and manual-handling guidance; never promise a refund.
- `burn_unknown` / `receive_unknown` / `submit_unknown` / `submitted: "unknown"`: preserve the public transaction identity, list verification clues, and say that an unknown source broadcast cannot always be recovered from another machine using only a local request identity. Never auto re-burn or re-sign.
- `nextStep` values map directly: `check_status` -> rerun status; `wait_for_attestation` -> check again later or resume; `request_reattestation` -> `uniclaviger-bridge-resume` with explicit reattest request; `receive` -> `uniclaviger-bridge-receive`; `resume` -> `uniclaviger-bridge-resume`; `manual_intervention` -> provide evidence/manual guidance; `complete` -> report completion only when destination evidence is confirmed; `fix_input` -> fix lookup arguments.

## Signer guidance

Status never requires a signer unlock. Never ask for a private key, seed phrase, or passphrase. If the user later chooses to act on `nextStep: "receive"`, direct them to the independent `uniclaviger-signer` host through the `uniclaviger-signer` skill to unlock only the per-slot key for the destination chain (EVM slot for Ethereum Mainnet/Arbitrum One, Solana slot for Solana mainnet-beta) after a receive simulation and explicit digest confirmation. Unlocking one slot never authorizes the other.

## Output and exit codes

One sealed `bridge-output/v1` report (never `tx-output/v2`), text or `--json`. Key fields: `schemaVersion`, `command: "status"`, `stepResult`, `submitted` (`false`/`true`/`unknown`), `transferStatus`, `transferId`, `route`, `mode`, `amount`, `quote`, `sourceTx`, `destinationTx`, `messageId`, `attestation`, `confirmationDigest`, `expiresAt`, `nextStep`, `error`, `warnings`, `missingReasons`, `observedAt`. Missing fields are `null` with `missingReasons` entries; amounts are exact decimal strings.

Exit codes: a valid query, including partial or pending results, exits 0; business errors (including no matching transfer or multiple candidates) exit 1; syntax errors write only stderr and exit 2. Exit 0 is not confirmation of destination arrival; read `transferStatus`, `attestation`, and `destinationTx`.
