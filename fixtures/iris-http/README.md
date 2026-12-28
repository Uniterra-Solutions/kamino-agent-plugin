# Read-only Iris HTTP capture fixtures

This directory contains de-identified, real read-only HTTP captures from the
public Circle Iris attestation endpoint (`https://iris-api.circle.com`) used by
the bridge `status`, `resume`, `reattest`, and `receive` queries. The captures
contain only public chain signatures, message bytes, and public attestation
proof bytes; they contain no secrets, API keys, credentials, authorization
headers, cookies, or private keys.

## Schema and provenance

- `manifest.json` uses `schemaVersion = "iris-http-capture/v1"` and records the
  UTC capture time, the public base URL, and one entry per raw capture under
  `raw/`.
- Each capture records the HTTP method, endpoint path, public query
  `transactionHash`, response status, response `Content-Type`, request header
  provenance, expected classification, and the SHA-256 of the exact raw response
  bytes.
- `raw/cloudflare-403-1010.txt` is the real HTTP 403 body returned to a plain
  client that omitted explicit `User-Agent` and `Accept` headers. The product
  transport must always send `User-Agent: uniclaviger/<version>` and
  `Accept: application/json`, so a real request does not reproduce this block.
- `raw/attestation-ready.json` is the real HTTP 200 JSON response for the known
  confirmed Solana source transaction
  `35Uy5UnGB8dV26x5WqMeD66PK3kcE9N2tXGdAkK4jifFiLztiLczc4Qzx7Gf9Y2cPGsgY8jMFfoDc239842e7NNm`
  with `status = "complete"` and a public attestation proof.
- `raw/attestation-pending.json` is the real HTTP 200 JSON response for another
  public Solana source transaction with `status = "pending_confirmations"`,
  `message = null`, and `attestation = "PENDING"`. It preserves the real
  pending-response shape rather than a simplified synthetic shape.

- `evidence/mainnet-status-ready.json` is the de-identified JSON document from
  one real read-only `uniclaviger status` invocation against the known transfer
  `bridge-1f78a9ef13feda94673f23e1c0c9fa04497f0403` (with its recorded legacy
  message id). It reports `transferStatus = "attestation_ready"`,
  `attestation.status = "ready"`, `error = null`, and the canonical attested
  message id `13e52cb24603a6849166b6bc24b611a0069cd5b22ae9b1d71a77b6077a8aec6d`.
  The invocation used only read-only Solana RPC and read-only Iris GET (with the
  required User-Agent/Accept headers); it performed no signer contact, signing,
  sendTransaction, receive, or EVM write. The manifest records its SHA-256.

The fixture is validated offline by `scripts/validate_iris_http_fixtures.py`
and replayed by the CCTP and bridge CLI tests.
