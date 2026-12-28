# Read-only EVM submit reconcile fixtures

This directory contains de-identified, real read-only captures used to test
EVM submit-unknown reconciliation (`status`/`resume`) without any signing,
broadcast, re-burn, re-sign, or signer contact.

## Provenance and files

- `raw/arbitrum-receipt-approve.json` is the exact public Arbitrum One
  `eth_getTransactionReceipt` response for the real successful approve
  transaction `0x554da83016a8f0959be45c8fb9cebdba3c97a65f4599e8eafa135ba3962f0198`
  containing the native-USDC `Approval` log for the CCTP spender.
- `raw/arbitrum-receipt-burn.json` is the exact public Arbitrum One
  `eth_getTransactionReceipt` response for the real successful burn
  transaction `0x41427be31e15d2e66ebd3bfd67f709804b952799a63b03aa33620e4d69588038`
  containing the `MessageSent` log (source event template with zero placeholder
  `nonce`/`finalityThresholdExecuted`).
- `raw/iris-messages-3-burn-pending.json` is the exact public Circle Iris
  `GET /v2/messages/3?transactionHash=0x41427b...` HTTP 200 response with
  `status = "pending_confirmations"`, `attestation = "PENDING"`, `message = null`.
- `raw/iris-messages-3-burn-ready.json` is the later exact public Circle Iris
  HTTP 200 response for the same transaction with `status = "complete"` and the
  canonical attested message/proof; it fills only the template placeholder
  nonce/finality header fields and yields canonical message id
  `ae3f85fc9b30e5c8fb03d320af0c6e2b2191d6728a0de3961fb870a8bb0afbc7`.
- `records/burn-unknown.json` and `records/approve-unknown.json` are
  de-identified copies of the durable `bridge-transfer/v1` records carrying
  per-step `submit_unknown` transaction identities while the legacy burn
  record's top-level `burnTx` is `null`.
- `vectors.json` contains clearly labelled synthetic scripted receipt/Iris
  vectors (reverted receipt, not-found receipt, canonical crafted ready
  attestation using the real event template with placeholder header values
  filled, and Iris HTTP 403).

No signed transactions, calldata, transaction inputs, private keys, signing
secrets, authorization headers, credentials, or endpoint URLs are stored.
Public addresses, transaction hashes, log data and pending/ready message bytes
are public chain/API data only.

The fixture set is validated offline by
`python3 scripts/validate_evm_reconcile_fixtures.py` with manifest SHA-256 and
provenance checks and replayed by `crates/host/cli/tests/bridge_reconcile.rs`.

## Real reconciled receive fixture

- `records/receive-failed-attested.json` is the de-identified durable
  `bridge-transfer/v1` record copy from the real post-reconcile receive
  failure (`status = "receive_failed"`, `receive.state = "failed"`). It keeps
  the immutable top-level `messageId`
  `da7968b5107c1afc6389f904fe036fe4815dfcc6f0287db96c196742358e054c` (the EVM
  source event-template hash) and the additive last-known `attestedMessageId`
  fact `ae3f85fc9b30e5c8fb03d320af0c6e2b2191d6728a0de3961fb870a8bb0afbc7`
  (the canonical attested message id), with the confirmed burn transaction
  `0x41427be31e15d2e66ebd3bfd67f709804b952799a63b03aa33620e4d69588038` and the
  verified Solana ATA recipient facts. It contains no signed transactions,
  signatures, calldata, private keys, credentials, or endpoint URLs. The
  receive simulation must use the canonical attested message id/raw message
  while leaving the record's top-level `messageId` unchanged.
