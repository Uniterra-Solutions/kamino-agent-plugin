# Bridge fixture set (F05, frozen)

This directory is the read-only frozen fixture/vector set produced by task F05 of
`plans/20261228T1258Z-cross-chain-bridge`. Implementation tasks (I01–I12) may read
these files but must not modify them.

## Schema and provenance

- Every JSON fixture file has `schemaVersion = "bridge-fixture/v1"`,
  `fixtureSet = "bridge"`, `category`, and a non-empty `vectors` array.
- Every vector has a globally unique `id`, `label` (`real` or `synthetic`), an
  `origin` object, and a `value`.
- `origin.sha256` is the SHA-256 of the canonical JSON encoding of `value`
  (`json.dumps(value, sort_keys=True, separators=(",", ":"), ensure_ascii=False)`).
- `real` vectors use `origin.kind` `public-documentation` or
  `public-mainnet-capture`, include `capturedAt` and a source URL, and never
  claim synthetic data as captured. Captured raw responses live under `raw/` and
  are checked by `origin.captureFile` / `origin.captureSha256`.
- `synthetic` vectors use `origin.kind = "synthetic-generated"` and never carry a
  capture file. Synthetic samples never impersonate mainnet captures or Circle
  attestations. Proof signatures use a discarded test-only secp256k1 key; only
  its public key and signatures are stored here, and `circleSigned` is `false`.
- `manifest.json` lists every file (except itself) with its SHA-256.

## Frozen profiles and non-interchangeability

- `profiles/ethereum-mainnet.json`: Ethereum Mainnet, EVM chain id 1, CCTP domain 0.
- `profiles/arbitrum-one.json`: Arbitrum One, EVM chain id 42161, CCTP domain 3.
- `profiles/solana-mainnet-beta.json`: Solana mainnet-beta, CCTP domain 5, plus
  synthetic USDC mint and ATA account samples (valid, missing, wrong mint, wrong
  owner, wrong derivation).
- Ethereum and Arbitrum profiles are immutable and non-interchangeable through
  profile id, chain id, CCTP domain, native USDC address, public RPC default,
  explorer and endpoint flag/env names. Both EVM mainnets currently share the
  same real TokenMessengerV2 and MessageTransmitterV2 deployment addresses per
  Circle's public contract table; that shared address does not make profiles
  interchangeable.
- `profiles/bindings.json` contains the four allowed bidirectional routes and
  negative cross-wired/unsupported route bindings.

## Coverage

- `quotes/fee-sources.json`: real read-only captures of public Iris mainnet fee
  and Fast allowance endpoints (no API key, no authentication).
- `quotes/cctp-quotes.json`: Standard/Fast quotes for all four routes, amount
  boundary/limit rejects (zero, negative, over-precision, >10,000,000 USDC),
  net-not-positive, fee-bound below quote, Fast allowance insufficient, unknown
  fee with null+reason, and post-submit requested-Fast/actual-Standard outcome.
- `messages/burn-messages.json`: valid CCTP V2 message bytes plus malicious
  mutations (wrong domain, wrong asset, wrong recipient, amount mismatch, fee
  bounds, hook data, version, sender). Header/body offsets follow CCTP V2
  (`Message` 148-byte header, `BurnMessageV2` body starting at offset 148).
- `proofs/proofs.json`: valid synthetic test-key proofs and malicious proof
  cases (substituted valid proof for another transfer, wrong domain/recipient/
  amount, expired, Fast expired, already consumed, consumed missing credit
  evidence, invalid attestation length).
- `iris/attestations.json`: pending, 404 pending, ready, expired, Fast expired
  and rate-limited (HTTP 429) Iris response samples.
- `records/transfer-records.json`: durable transfer-record status/resume samples
  including source pending/failed/unknown, attestation pending/ready/expired,
  receive pending/unknown/failed, completed, third-party completed, consumed
  missing credit evidence, manual intervention, multi-candidate selection,
  locked-signer/no-local-preview resume and expired preview.
- `raw/`: exact public Iris capture bytes referenced by real vectors.

## Secret policy

No private keys, seeds, mnemonics, passphrases, API keys, authorization headers
or credentials are present. The proof test private key was discarded and is not
stored. `scripts/validate_bridge_fixtures.py` validates structure, hashes,
profile non-interchangeability, message/proof bindings and the presence of all
required negative vectors, fully offline.
