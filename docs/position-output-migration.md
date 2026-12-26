# Position-management output migration: `tx-preview/v1` / `tx-output/v1` → `tx-output/v2`

This document explains the output migration of the four v2 position-management commands (`deposit-collateral`, `withdraw-collateral`, `repay`, `borrow`). See the [CLI reference](cli.md) for command syntax and the [security model](security.md) for the confirmation flow and limitations. `tx-output/v2` has not been publicly released, so no separate new version is issued: T21 directly updated the v2 schema to support early refusal nullable fields and conditional `missingReasons`, and this document, fixtures, and tests align with the same v2. Read-only query/binding `cli-output/v1` is completely unchanged; legacy collateral-write `tx-preview/v1` and `tx-output/v1` are no longer outputs of the new flow.

## Single source and two projections

- Each command has exactly one sealed `PositionReport`; text and JSON are both produced from the same report; `schemaVersion` is always `tx-output/v2`.
- JSON has exactly the schema-declared fields and nothing else: `schemaVersion`, `policyVersion`, `command`, `mode`, `status`, `submitted`, `signature`, `network`, `wallet`, `expectedSigner`, `market`, `obligation`, `action`, `reserve`, `mint`, `amount`, `accounts`, `quote`, `fees`, `rent`, `totalRentLamports`, `risk`, `simulation`, `warnings`, `confirmationDigest`, `expiresAt`, `error`, `nextAction`, `missingReasons`. No extra fields or second prompt document.
- Amounts, bounds, fees, rent, slot, timestamps, ratios, and big integers are exact decimal strings; only schema-listed counts and `policyVersion` are integers.

## Early refusal and nullable fields

Policy, read, planning, compile, and pre-simulation fee/rent failures before wallet or mint/plan resolution must be sealable into a complete `status=refused` report without wallet/mint:

- `wallet`, `expectedSigner`, `market`, `obligation`, `action`, `reserve`, `mint`, `amount` may be `null`; `accounts` may be an empty array, `rent` may be an empty array, and `quote`, `fees`, `risk`, `simulation`, `signature`, `confirmationDigest`, `expiresAt` may be `null`.
- Every null field or empty array has exactly one entry `{ "field": "<fieldName>", "reason": "<fixed reason>" }` in `missingReasons`; field names use JSON camelCase (e.g. `expectedSigner`, `confirmationDigest`). No duplicates, omissions, extras, unknown fields, or empty reasons.
- Early refusal carries no plan data: `accounts=[]`, `quote/fees/risk/simulation=null`, `submitted=false`, `signature/confirmationDigest/expiresAt=null`.
- Non-refused reports (`simulated`, `confirmed`, `simulation_failed`, `needs_preview`, `failed`, `rejected`, `unknown`) still require complete plan identity: `wallet`, `expectedSigner`, `market`, `action`, `reserve`, `mint`, `amount` must not be null; success reports (`simulated`, `confirmed`) must have non-empty `accounts`.
- Text projection shows `null (<missingReasons reason>)` for the same null field, from the same source as JSON; no fake zero address or zero amount.

## Status, delivery, and exit codes

| `status` | exit code | `submitted` | `signature` | Notes |
|---|---|---|---|---|
| `simulated` | 0 | `false` | `null` | Simulation succeeded; no signature, no send; executable only with `confirmationDigest` and `expiresAt`. |
| `confirmed` | 0 | `true` | base58 | On-chain confirmed/finalized with `err=null`; the only fillable state. |
| `refused` | 1 | `false` | `null` | Policy, input, read, planning, compile, fee/rent, or early refusal; no signature, no send. |
| `simulation_failed` | 1 | `false` | `null` | Actual `simulateTransaction` failure or insufficient evidence. |
| `needs_preview` | 1 | `false` | `null` | Preview missing, corrupt, expired, consumed, or mismatching the original preview. |
| `rejected` | 1 | `false` | `null` | Signature refused or definite send rejection; still no signed delivery. |
| `failed` | 1 | `true` | base58 | Broadcast and failed on-chain; signature retained for lookup. |
| `unknown` | 1 | `null` | base58 | Possibly delivered but result unknown; local signature retained, re-signing forbidden, query `getSignatureStatuses` first. |

Syntax errors write only stderr and exit 2, producing no `tx-output/v2` document. `error` is a fixed error code and `nextAction` is a fixed actionable hint; never echo RPC raw text, URLs, credentials, keys, passphrases, socket paths, or complete signed transactions. Before projection, sensitive strings are scanned; a hit rejects the whole output (no document written, no blocked content leaked).

## Delivery failure after the report is sealed

Normal flow is only `Terminal(PositionReport) → ProjectReport → WritingOutput → Reported`. Business failures are still sealed reports with `status=refused`/`simulation_failed`/`needs_preview`/`rejected`/`failed`/`unknown`, exactly one stdout document, exit 1.

Only after the report is sealed, projection blocked by sensitive scan or output write failure (including pre-write failure and partial write) is `OutputFailed`:

- Keep the original `PositionReport` and its delivery evidence (`submitted`, `signature`, `confirmationDigest`, etc.), without rewriting or downgrading to unsent.
- Do not retry or append a second stdout document, and do not rewrite partially written stdout.
- Write a fixed safe message once on a best-effort basis only to the independent diagnostic channel (stderr); stderr itself may fail by injection and must not change the retained report/delivery evidence, nor echo blocked data or partial output to the diagnostic channel.
- When projection is blocked, do not call stdout writing; when writing fails, `rendered` is attempted at most once.

## Legacy script migration steps

1. Delete TTY interactive confirmation and the single `--confirm-digest <hex>` flow; old v1 digests are always refused and a v2 preview must be regenerated.
2. First change legacy scripts to run once with the original parameters and read `tx-output/v2`; confirm `status=simulated`, `command`, `amount`, `quote`, `fees`, `risk`, `warnings`, and still-valid `confirmationDigest`/`expiresAt` (TTL 300000 ms).
3. After the holder explicitly confirms, re-run with exactly the same parameters plus `--execute --confirm-digest <64 hex>`; only `status=confirmed` may be booked.
4. For `unknown`, query `getSignatureStatuses` (including `searchTransactionHistory`) with the report's `signature` before deciding; automatic re-signing is forbidden. `failed` retains the signature; `rejected`, `refused`, `simulation_failed`, `needs_preview` are all unsent.
5. Output-parsing programs must accept nullable identity fields in early-refusal reports and read the single `missingReasons` field by field; never treat `wallet`/`mint` as guaranteed strings, and never infer error codes from error text (`error` is already a fixed code). Read-only query/binding still reads `cli-output/v1` and needs no migration.
