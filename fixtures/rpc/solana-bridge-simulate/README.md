# Solana bridge simulateTransaction captures

This directory holds de-identified, read-only Solana mainnet-beta
`simulateTransaction` response captures used to replay the bridge burn
simulation path offline.

- `raw/simulate-top-level-error.json`: real public-node top-level JSON-RPC
  `-32602` response returned when the unsigned burn transaction was wrapped
  with a single placeholder signature although the legacy message header
  requires two signers.
- `raw/simulate-success.json`: real mainnet-beta response for the corrected
  two-signature zero-placeholder envelope (`err: null`, `unitsConsumed: 41763`,
  logs show `DepositForBurn`, token transfer, `SendMessage` and success).
- `raw/simulate-program-error.json`: real mainnet-beta response for a burn
  amount above the wallet balance (`err.InstructionError Custom 1`,
  `insufficient funds`, `unitsConsumed: 18500`).

All captures are read-only RPC observations; no signing, no `sendTransaction`
and no funds movement occurred. Wallet owner addresses in token balance entries
were replaced with a placeholder before hashing. No private keys, seeds,
passphrases, signed transactions, RPC URLs with credentials/queries, or API keys
are present. `manifest.json` records provenance, source nodes, capture time and
SHA-256 hashes of each raw file; the replay test verifies those hashes.
