---
name: uniclaviger-bridge-resume
description: "Resume or re-attest an interrupted Circle CCTP V2 bridge transfer with uniclaviger resume and reattest. Read-only against chain and Iris: restores completed steps from the durable transfer record, waits for pending attestation, requests re-attestation from Iris only after explicit user request, and never triggers a new approve or burn or auto-signs a receive."
license: "MIT"
compatibility: "macOS and Linux; requires the uniclaviger CLI on PATH. No signer is needed for resume or reattest."
metadata:
  author: "Uniterra Solutions"
  version: "0.2.0-beta.1"
  tags: "uniclaviger, bridge, cctp, resume, reattest, recovery, read-only"
  related-skills: "uniclaviger-bridge-status, uniclaviger-bridge-burn, uniclaviger-bridge-receive, uniclaviger-signer"
---

# Uniclaviger Bridge Resume and Re-attest

Use this skill as an independent entry point after a bridge transfer was interrupted, the session changed, the signer is locked, or local previews are gone. `resume` and `reattest` re-check the same transfer, restore what is already completed, and prepare the correct next step.

## Inputs

Same lookup forms as status:

- `--transfer-id <id>`, optionally with `--message-id <64 hex>`;
- or `--source <chain>` plus `--tx-hash <hash>` (EVM source) or `--tx-signature <signature>` (Solana source), optionally `--destination <chain>` and `--message-id <64 hex>` when multiple message candidates exist.

Optional `--json`, `--ethereum-rpc-url <url>`, `--arbitrum-rpc-url <url>`, `--iris-url <url>`.

Do not mix `--transfer-id` with source transaction selection. Never guess a candidate; when the report returns `multiple_candidates`, stop and ask the user which `--message-id` to use.

## Read-only or write

`resume` and `reattest` are read-only with respect to the chains and signer. They never sign, never send an on-chain transaction, and never open a signer. They do not accept `--execute` or `--confirm-digest`; those options are a syntax error (exit 2). **Entering resume or reattest must never trigger a new approve or burn.**

- `resume` reloads the durable transfer record (if present) and re-queries source, Iris attestation, and destination facts to restore completed steps. The durable record works without the original session, without local previews, and with the signer locked.
- `reattest` only asks the public Iris API to re-attest/refresh the proof for the existing message. It never authorizes an on-chain action and never changes chain state.
- If the restored state shows attestation ready, resume may point to a receive step; it must not auto-simulate/sign/send. A new receive preview must be produced by `uniclaviger-bridge-receive` with its own simulate-only step and explicit user confirmation.

## Public RPC disclosure

Before running resume or reattest, disclose the public endpoints being queried: the applicable chain RPC and the public Iris attestation API. Public RPC endpoints can see the public addresses and transaction identifiers queried; no keys are sent. Endpoint resolution uses the first non-blank value and never silently switches; an invalid first non-blank value exits 2:

- Ethereum Mainnet: `--ethereum-rpc-url` > `UNICLAVIGER_ETHEREUM_RPC_URL` > `https://ethereum-rpc.publicnode.com`
- Arbitrum One: `--arbitrum-rpc-url` > `UNICLAVIGER_ARBITRUM_RPC_URL` > `https://arb1.arbitrum.io/rpc`
- Iris: `--iris-url` > `UNICLAVIGER_IRIS_URL` > `https://iris-api.circle.com`

Config-file endpoint keys, `--rpc-url`, and Solana `UNICLAVIGER_RPC_URL` do not participate in EVM/Iris resolution.

## Commands

```sh
# Resume from the durable transfer record
uniclaviger resume --transfer-id <transfer-id> --json

# Resume from the source transaction identity
uniclaviger resume \
  --source ethereum-mainnet --tx-hash 0x<64-hex-transaction-hash> --json

# Explicitly request Iris re-attestation for the same transfer (only after user request)
uniclaviger reattest --transfer-id <transfer-id> --json

# Select one message when multiple candidates exist
uniclaviger resume --transfer-id <transfer-id> --message-id <64-hex-message-id> --json
```

## Stop points

Stop and present the report without starting a write step when:

- multiple message candidates exist (`multiple_candidates`): require explicit `--message-id` selection; never guess;
- no transfer matches (`no_matching_transfer`) or the durable record is unavailable/corrupt (`store_unavailable`, `store_corrupt`): report the fixed error and needed lookup clues; do not reconstruct from guesses;
- attestation is pending (`attestation_pending`): wait and re-check later; do not re-attest unless the user explicitly asks and the report indicates expiry or the user chooses to;
- attestation is expired (`attestation_expired` / fast-expired): explain that a fresh attestation is needed; only after the user explicitly requests it, run `reattest` (Iris-only request). Never treat re-attestation as authorization for receive;
- attestation is rate-limited or unavailable (`attestation_rate_limited`, `source_unavailable`, `rate_limited`): preserve last-known facts and the affected network; retry later without switching endpoints;
- the transfer is already completed or the message was already consumed: if destination credit evidence exists, report completion and do not resend; if only the consumed signal is known without destination credit evidence, report pending verification and do not resend;
- the next step is receive: hand off to `uniclaviger-bridge-receive`; resume itself never simulates or sends a receive;
- source broadcast result is unknown (`burn_unknown` / `submit_unknown`): keep `unknown`, list verification clues, and provide manual-handling guidance. If only a local request identity is known and the source broadcast is unknown, state that it cannot necessarily be recovered from another machine; never auto re-burn, re-sign, or redo approve/burn;
- any RPC/Iris timeout or rate limit must preserve the last-known transfer facts rather than inferring loss of funds or failure.

## Errors and next step

Use `error.code`, `error.stage`, `error.retryable`, `error.nextAction`, `nextStep`, and `missingReasons` from `bridge-output/v1`:

- `no_matching_transfer`: verify the transfer id or source transaction hash/signature; do not guess.
- `multiple_candidates`: request explicit `--message-id` selection from the user.
- `source_unavailable`, `rate_limited`, `attestation_rate_limited`: keep last-known facts and affected network; retry later.
- `attestation_pending`: wait; check status or resume later.
- `attestation_expired` / `message_expired`: only after the user's explicit request, run `uniclaviger reattest` for the same lookup; then re-check. Re-attestation does not authorize on-chain actions.
- `attestation_ready`: next step `receive`; use `uniclaviger-bridge-receive` to simulate and separately confirm. Do not reuse a prior digest for a new receive preview.
- `message_already_consumed`: report completed only with destination credit evidence; otherwise report pending verification and do not resend.
- `message_mismatch`, `invalid_attestation`, `destination_proof_missing`, `wrong_mint`, `wrong_owner`, `destination_gas_insufficient`: stop and report the fixed code, affected chain, and remedy; never attempt a mismatched or invalid claim.
- `manual_intervention`: provide the report evidence and manual-handling guidance; do not promise a refund.
- `burn_unknown`, `receive_unknown`, `submit_unknown`, `submitted: "unknown"`: preserve the public transaction identity and verification clues; never auto re-burn or re-sign.
- `nextStep` mapping: `wait_for_attestation` -> check again later or resume; `request_reattestation` -> `reattest` only after explicit user request; `receive` -> `uniclaviger-bridge-receive`; `resume` -> rerun resume; `check_status` -> `uniclaviger-bridge-status`; `manual_intervention` -> evidence and manual guidance; `complete` -> report completion; `fix_input` -> correct lookup inputs.

A completed step restored from the durable record is not redone: never redo approve or burn, and never auto-sign or auto-send. Only the not-yet-completed step may be re-simulated and separately confirmed in its own skill.

## Signer guidance

Resume and reattest never require a signer or unlock, even in a new session with the signer locked. Do not ask the user for a private key, seed phrase, or passphrase. If the restored next step is a later receive, direct the user to the independent `uniclaviger-signer` host through the `uniclaviger-signer` skill for a per-slot unlock (EVM slot for Ethereum Mainnet/Arbitrum One, Solana slot for Solana mainnet-beta) only when they choose to execute a freshly simulated receive. Unlocking one slot never authorizes the other.

## Output and exit codes

One sealed `bridge-output/v1` report (never `tx-output/v2`), text or `--json`, with `schemaVersion`, `command` (`resume` or `reattest`), `stepResult`, `submitted` (`false`/`true`/`unknown`), `transferStatus`, `transferId`, `route`, `mode`, `amount`, `quote`, `sourceTx`, `destinationTx`, `messageId`, `attestation`, `confirmationDigest`, `expiresAt`, `nextStep`, `error`, `warnings`, `missingReasons`, `observedAt`. Null fields carry `missingReasons`; amounts are exact decimal strings.

Exit codes: valid read/partial results exit 0; business failures exit 1; syntax errors write only stderr and exit 2. Resume/reattest exit 0 never means a new on-chain action occurred.
