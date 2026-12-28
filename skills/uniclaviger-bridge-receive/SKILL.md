---
name: uniclaviger-bridge-receive
description: "Claim native USDC on the destination chain for an existing Circle CCTP V2 bridge transfer with uniclaviger receive. Simulates the destination claim first without signing, requires the exact --execute --confirm-digest gate after explicit user confirmation, rejects mismatched/expired/reused proofs, and never resends an already-consumed message."
license: "MIT"
compatibility: "macOS and Linux; requires the uniclaviger CLI on PATH. Real execution additionally requires an unlocked destination EVM or Solana slot on the independent uniclaviger-signer."
metadata:
  author: "Uniterra Solutions"
  version: "0.2.0-beta.1"
  tags: "uniclaviger, bridge, cctp, receive, claim, evm, solana, usdc, simulate-only"
  related-skills: "uniclaviger-bridge-status, uniclaviger-bridge-resume, uniclaviger-bridge-burn, uniclaviger-bridge-precheck, uniclaviger-signer"
---

# Uniclaviger Bridge Receive

Use this skill as an independent entry point to simulate and, after explicit confirmation of the digest, submit the destination-chain CCTP V2 receive/claim for an existing verified transfer. The destination chain pays its own gas/fee from the provided destination payer account.

## Inputs

- `--transfer-id <id>`: the original transfer identifier.
- `--destination <chain>`: `solana-mainnet-beta`, `ethereum-mainnet`, or `arbitrum-one`, matching the original route's destination.
- `--payer <address>`: the destination-chain payer account (Solana Base58 address or EVM address matching the destination chain family).
- Optional `--message-id <64 hex>`: selects one message candidate when the original transfer has more than one; required when candidates are ambiguous.
- Optional `--json`, `--simulate-only`, `--ethereum-rpc-url <url>`, `--arbitrum-rpc-url <url>`, `--iris-url <url>`.

The CLI takes the verified message and attestation from the original transfer record and Iris lookup. Do not accept arbitrary proof bytes from chat, files, or another transaction, and do not hand-edit a proof. The message and attestation must match the original transfer's source/destination domain, native asset, amount, recipient account/ATA, source event, and message identity.

## Read-only or write

This is a write step. Default (no mode flag) is identical to `--simulate-only`: at most one simulation, no signing, no broadcast, no signer opened, and `submitted: "false"` with null transaction identities and reasons. Real submission requires the exact same command and parameters plus both `--execute` and `--confirm-digest <64 hex>` after the user explicitly confirms the simulated digest.

Receive is a single step. A successful receive simulation or confirmation does not substitute for the burn step; the original burn must already be confirmed and the attestation must be verified and ready.

## Public RPC disclosure

Before simulation or submission, tell the user that the selected destination public RPC endpoint can see the public destination payer address and the claim transaction intent. Endpoint resolution uses only the per-network key, first non-blank value, never silently switching; an invalid first non-blank value exits 2:

- Ethereum Mainnet: `--ethereum-rpc-url` > `UNICLAVIGER_ETHEREUM_RPC_URL` > `https://ethereum-rpc.publicnode.com`
- Arbitrum One: `--arbitrum-rpc-url` > `UNICLAVIGER_ARBITRUM_RPC_URL` > `https://arb1.arbitrum.io/rpc`
- Iris: `--iris-url` > `UNICLAVIGER_IRIS_URL` > `https://iris-api.circle.com`

Config-file endpoint keys, `--rpc-url`, and Solana `UNICLAVIGER_RPC_URL` do not participate in EVM/Iris resolution. Never silently swap endpoints.

## Commands

Simulate first (no signer, no broadcast):

```sh
uniclaviger receive \
  --transfer-id <transfer-id> \
  --destination solana-mainnet-beta \
  --payer Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r \
  --json
```

After the user explicitly confirms the exact 64-hex `confirmationDigest` from an executable simulated report, rerun the exact same command and parameters with the pair:

```sh
uniclaviger receive \
  --transfer-id <transfer-id> \
  --destination solana-mainnet-beta \
  --payer Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r \
  --json \
  --execute --confirm-digest <64-hex-digest>
```

A lone `--execute` or `--confirm-digest`, `--yes`, TTY/stdin/environment authorization, duplicate options, or mixing with `--simulate-only` is rejected (exit 2). Execute mode accepts the execute-only `--signer-socket <path>` selector (shared with position execution; flag beats `UNICLAVIGER_SIGNER_SOCKET`); simulate/read-only mode ignores the environment socket and never opens the signer. The digest TTL is fixed at 300000 ms (300 seconds); expiry at or after `expiresAt`, clock regression, reuse, and cross-step reuse are rejected. Changing destination, payer, or selected message invalidates the old confirmation.

## Stop points

Stop before signing or sending when:

- the original transfer cannot be found or restored (`no_matching_transfer`, `store_unavailable`, `store_corrupt`) or multiple message candidates require explicit `--message-id` selection (`multiple_candidates`);
- attestation is pending, rate-limited, or unavailable (`attestation_pending`, `attestation_rate_limited`, `source_unavailable`): wait or resume; do not claim without a ready proof;
- attestation or message is expired, mismatched, invalid, or refers to another transfer (`attestation_expired`, `message_expired`, `message_mismatch`, `invalid_attestation`): refuse; never substitute another transaction's valid proof;
- the message was already consumed (`message_already_consumed`): do not send again. If destination credit evidence exists, report completed; if only the consumed signal is known without destination credit evidence, report pending verification;
- destination gas is insufficient (`destination_gas_insufficient`), or the destination payer/chain/address family is wrong (`wrong_chain`, `invalid_address`, `zero_address`): stop, name the chain and remedy;
- the report is `refused`, `simulation_failed`, `failed`, `rejected`, `needs_preview`, or has no usable saved preview/digest;
- the user has not explicitly confirmed the exact 64-hex digest within TTL; never treat your own preview reading or a previous digest as consent;
- the signer is locked, offline, mismatched, or denies signing: stop; never use another account, chain, or signature scheme;
- submit result is `unknown`: do not resend automatically; keep the destination transaction identity if any and re-check status.

## Result and next step

On confirmed receive, report the destination transaction identity (`destinationTx`), the step/transfer result, and verification status. While the destination transaction is still pending confirmation, use `uniclaviger-bridge-status` to re-check; never claim completion without destination credit evidence (a consumed signal alone is pending verification).

If the third party already claimed the transfer or a resume repeats, verify that the original message is consumed and that destination credit evidence exists; report completed and do not resend. If only consumption is visible without credit evidence, show pending verification.

- `nextStep: "check_status"` -> re-check with `uniclaviger-bridge-status`.
- `nextStep: "complete"` -> report completion only when destination evidence is confirmed.
- `nextStep: "resume"` -> `uniclaviger-bridge-resume` for the same transfer.
- `nextStep: "manual_intervention"` -> present the report evidence and manual-handling guidance; do not promise a refund.
- `submit_unknown` / `receive_unknown` / `submitted: "unknown"`: preserve the reported identity and reconcile via status; never auto-resend.

## Errors and next step

Use `error.code`, `error.stage`, `error.retryable`, `error.nextAction`, `nextStep`, and `missingReasons` from `bridge-output/v1`:

- Syntax/input errors (exit 2, stderr only): missing or invalid `--transfer-id`, `--destination`, `--payer`, `--message-id`, duplicate options, conflicting selection, single-flag/mixed execute syntax, invalid endpoint URL. Fix inputs and simulate again.
- Business refusals (exit 1): `unsupported_route`, `unsupported_network`, `invalid_address`, `zero_address`, `wrong_chain`, `wrong_mint`, `wrong_owner`, `attestation_pending`, `attestation_expired`, `attestation_rate_limited`, `invalid_attestation`, `message_mismatch`, `message_expired`, `message_already_consumed`, `destination_gas_insufficient`, `destination_proof_missing`, `source_unavailable`, `rate_limited`, `simulation_failed`, `preview_unavailable`, `preview_consumed`, `confirmation_required`, `confirmation_digest_mismatch`, `confirmation_expired`, `execution_disabled`, `signer_unavailable`, `signer_locked`, `signer_identity_mismatch`, `signer_denied`, `invalid_signature`, `submit_rejected`, `submit_unknown`, `no_matching_transfer`, `multiple_candidates`, `store_corrupt`, `store_unavailable`, `manual_intervention`.
- `message_already_consumed`: never resend; check destination credit evidence through status.
- `message_mismatch`, `invalid_attestation`, `destination_proof_missing`: refuse the claim; do not edit proofs or use another transfer's proof.
- `preview_unavailable`, `preview_consumed`, `confirmation_expired`, `confirmation_digest_mismatch`: run a fresh simulation, show the new report, and ask for explicit confirmation again; never forge or edit previews.
- `destination_gas_insufficient`: fund the destination payer's native gas and simulate again.
- `manual_intervention`: report evidence and manual-handling guidance; no refund is promised.

## Signer guidance

Simulation and status checks need no signer. For real execution, direct the user to unlock only the destination chain's slot on the independent `uniclaviger-signer` host through the `uniclaviger-signer` skill: the EVM slot for Ethereum Mainnet or Arbitrum One, or the Solana slot for Solana mainnet-beta. The slots are separate; unlocking one never authorizes the other, and the signer identity must match the expected destination payer. Never request a private key, seed phrase, or passphrase in chat, CLI arguments, environment variables, files, or logs.

## Output and exit codes

One sealed `bridge-output/v1` report (never `tx-output/v2`) per invocation, text or `--json`. Fields include `schemaVersion`, `command: "receive"`, `stepResult`, `submitted` (`false`/`true`/`unknown`), `transferStatus`, `transferId`, `route`, `mode`, `amount`, `quote`, `sourceTx`, `destinationTx`, `messageId`, `attestation`, `confirmationDigest`, `expiresAt`, `nextStep`, `error`, `warnings`, `missingReasons`, `observedAt`. Null fields carry `missingReasons`; amounts are exact decimal strings.

Exit codes: valid query/partial facts or successful simulation/confirmed step = 0; business failure or submit unknown = 1; syntax error = 2 with stderr only. Exit 0 for a simulated or confirmed receive is only this step's result; report final completion only with confirmed destination evidence.
