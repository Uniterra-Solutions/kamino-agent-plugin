## Pre-implementation items to verify (not pending decisions)

- Raw KLend account bytes for the two example obligations/reserves have not been captured yet (currently only a public Portfolio snapshot); T1/T4 capture read-only fixtures from public RPC or synthesize layout and note it.
- The new-creation flow `initUserMetadata` (`user_lookup_table=default`, no LUT creation) + `initObligation` + `refreshObligation` (empty remaining accounts) + `deposit V2` in one transaction: actual simulation and 1,232-byte size; if it cannot fit in one transaction, fail closed, no splitting.
- V2 optional farm placeholder serialization must be verified in T1 with vendor interface/IDL fixture.
- OpenSSL EVP API/version matrix (local OpenSSL 4.1.1 CLI measured) and `mlock`/zeroize platform effectiveness; fail closed when unsupported.
- Rent lamports (UserMetadata 1032 bytes, Obligation 3344 bytes) and SOL balance/bounds pinned by scripted RPC fixtures.
