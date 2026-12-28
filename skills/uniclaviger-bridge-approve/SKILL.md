---
name: uniclaviger-bridge-approve
description: "Approve the exact native-USDC allowance needed by the reviewed Circle CCTP V2 spender for an EVM-source bridge transfer with uniclaviger approve. Simulates first without signing, requires the exact --execute --confirm-digest gate after explicit user confirmation, never approves unlimited allowance, and is only for Ethereum Mainnet or Arbitrum One to Solana mainnet-beta."
license: "MIT"
compatibility: "macOS and Linux; requires the uniclaviger CLI on PATH. Real execution additionally requires an unlocked EVM slot on the independent uniclaviger-signer."
metadata:
  author: "Uniterra Solutions"
  version: "0.2.0-beta.1"
  tags: "uniclaviger, bridge, cctp, approve, allowance, evm, usdc, simulate-only"
  related-skills: "uniclaviger-bridge-precheck, uniclaviger-bridge-burn, uniclaviger-bridge-status, uniclaviger-bridge-receive, uniclaviger-signer"
---

# Uniclaviger Bridge Approve

Use this skill as an independent entry point for the optional EVM-source allowance step of a CCTP V2 native-USDC bridge transfer. Approve is only needed when the source EVM wallet's allowance to the reviewed CCTP spender is below the amount needed for this transfer.

## Inputs

- `--source <ethereum-mainnet|arbitrum-one>` (EVM source only; `approve` rejects a Solana source).
- `--destination solana-mainnet-beta`.
- `--payer <EVM address>`: the source EVM payer wallet.
- `--token <EVM address>`: the native USDC contract on that source chain.
- `--spender <EVM address>`: the reviewed CCTP TokenMessengerV2 spender for that chain.
- `--amount <USDC>`: the exact allowance needed for this transfer, in canonical ASCII decimal USDC (at most six fractional digits, greater than zero, at most `10000000`).
- Optional: `--json`, `--simulate-only`, `--ethereum-rpc-url <url>` or `--arbitrum-rpc-url <url>`, `--iris-url <url>`.

Do not invent token, spender, or contract addresses. Never request unlimited allowance: the approve amount is only this transfer's required allowance to the specified CCTP spender.

## Read-only or write

This is a write step. However, no mode flag is identical to `--simulate-only`: by default it simulates only, never signs, never broadcasts, and never opens a signer. Real submission is a separate explicit invocation with the exact same parameters plus both `--execute` and `--confirm-digest <64 hex>`.

Approve is a single step. Approve success does not mean burn has been simulated or submitted. After approve succeeds, rerun `uniclaviger-bridge-precheck` and then simulate `uniclaviger-bridge-burn`.

## Public RPC disclosure

Before simulation or submission, tell the user that the selected EVM public RPC endpoint can see the public payer address and the approve transaction intent. The endpoint is resolved only by the chain-specific key, taking the first non-blank value and never falling back:

- Ethereum Mainnet: `--ethereum-rpc-url` > `UNICLAVIGER_ETHEREUM_RPC_URL` > `https://ethereum-rpc.publicnode.com`
- Arbitrum One: `--arbitrum-rpc-url` > `UNICLAVIGER_ARBITRUM_RPC_URL` > `https://arb1.arbitrum.io/rpc`
- Iris: `--iris-url` > `UNICLAVIGER_IRIS_URL` > `https://iris-api.circle.com`

An invalid first non-blank value is a syntax error (exit 2). Config-file endpoints, `--rpc-url`, and Solana `UNICLAVIGER_RPC_URL` never participate and are rejected or ignored for EVM/Iris resolution. Never swap endpoints silently.

## Commands

Simulate first (default is identical to `--simulate-only`; no signer is opened):

```sh
uniclaviger approve \
  --source ethereum-mainnet --destination solana-mainnet-beta \
  --payer 0x1111111111111111111111111111111111111111 \
  --token <native-USDC-contract> \
  --spender <reviewed-CCTP-spender> \
  --amount 100.000000 --json
```

Only after the user explicitly confirms the 64-hex digest from an executable simulated preview, rerun the exact same command and parameters with both flags:

```sh
uniclaviger approve \
  --source ethereum-mainnet --destination solana-mainnet-beta \
  --payer 0x1111111111111111111111111111111111111111 \
  --token <native-USDC-contract> \
  --spender <reviewed-CCTP-spender> \
  --amount 100.000000 --json \
  --execute --confirm-digest <64-hex-digest>
```

A lone `--execute`, a lone `--confirm-digest`, `--yes`, TTY/stdin/environment authorization, duplicate options, or mixing `--simulate-only` with execute is rejected at parse time (exit 2). Execute mode accepts the execute-only `--signer-socket <path>` selector (shared with position execution; flag beats `UNICLAVIGER_SIGNER_SOCKET`); simulate/read-only mode ignores the environment socket and never opens the signer. The digest has a fixed 300-second TTL (`expiresAt = issuedAt + 300000 ms`); expired, consumed, mismatched, or cross-step digests are rejected.

## Stop points

Stop and report the sealed report instead of signing or sending when:

- the report is `refused`, `simulation_failed`, `failed`, `rejected`, or `needs_preview`, or the step is not executable;
- the allowance is already sufficient: skip approve and go to burn simulation; do not approve again;
- the source is not `ethereum-mainnet` or `arbitrum-one`, the token is not native USDC (for example USDC.e or a fake token), or the spender is not the reviewed CCTP spender;
- the simulation has no usable 64-hex `confirmationDigest` or `expiresAt` (no saved preview means execution is forbidden);
- the user has not explicitly confirmed the exact digest, or the digest is expired/consumed/altered; never treat a previous preview or an agent's own reading as user consent;
- the signer is locked, unavailable, of the wrong identity, or the wrong slot, or it denies signing: stop and do not switch accounts, chains, or signature schemes;
- a submit result is `unknown`: do not resend or re-approve blindly; preserve the transaction identity and check status before any further action;
- the command succeeds but the user has not run a fresh burn simulation: show that the allowance remains active and that approve does not mean burn is ready. If the transfer is abandoned, report the remaining allowance, spender, and risk; this version does not automatically revoke it (cleanup guidance only).

## Errors and next step

Use `error.code`, `error.stage`, `error.retryable`, `error.nextAction`, `nextStep`, and `missingReasons` from the `bridge-output/v1` report:

- Syntax/input errors (exit 2, stderr only): unsupported source/destination, wrong address family, missing `--token`/`--spender`, invalid amount, duplicate options, single-flag or mixed execute syntax, or `--confirm-digest` with `--simulate-only`. Fix arguments and simulate again.
- Business failures (exit 1): `wrong_chain`, `invalid_address`, `zero_address`, `invalid_amount`, `amount_out_of_bounds`, `insufficient_chain_fee`, `insufficient_balance`, `source_unavailable`, `rate_limited`, `simulation_failed`, `preview_unavailable`, `preview_consumed`, `confirmation_required`, `confirmation_digest_mismatch`, `confirmation_expired`, `execution_disabled`, `signer_unavailable`, `signer_locked`, `signer_identity_mismatch`, `signer_denied`, `invalid_signature`, `submit_rejected`, `submit_unknown`, `manual_intervention`.
- `approval_required`/`approval_insufficient`: the allowance is still insufficient; rerun precheck and approve only the exact needed amount.
- `fee_exceeded`: stop and request a fresh quote; do not raise fees silently.
- `submit_unknown`: preserve the source transaction identity, do not resend, and reconcile with `uniclaviger-bridge-status` before deciding.
- Signer errors: stop, report the fixed code, and let the user resolve the signer through `uniclaviger-signer`. Never fall back to another account or signature type.

Next step after a confirmed approve: rerun `uniclaviger-bridge-precheck`; if the transfer is still intended, simulate `uniclaviger-bridge-burn`. If approve was interrupted or burn failed, surface the active allowance and risk.

## Signer guidance

Simulation never needs a signer. For real execution, direct the user to unlock only the EVM slot of the independent `uniclaviger-signer` host through the `uniclaviger-signer` skill; that slot is separate from the Solana slot and unlocking one never authorizes the other. Never ask for or handle a private key, seed phrase, or passphrase in chat, CLI arguments, environment variables, files, or logs. The bridge CLI grammar has no passphrase or key option; do not invent one.

## Output and exit codes

`bridge-output/v1` (never `tx-output/v2`) is the only output contract. Key fields: `schemaVersion`, `command: "approve"`, `stepResult`, `submitted` (`false`/`true`/`unknown`), `transferStatus`, `transferId`, `route`, `mode`, `amount`, `quote`, `sourceTx`, `destinationTx`, `messageId`, `attestation`, `confirmationDigest`, `expiresAt`, `nextStep`, `error`, `warnings`, `missingReasons`, `observedAt`. Simulation returns `submitted: "false"` and null transaction identities with reasons. Exit 0 on successful simulation or confirmed step only; exit 1 on business failure or submit unknown; exit 2 on syntax errors (stderr only). Exit 0 for approve never means burn succeeded.
