# Requirements and boundaries

## Owner's original text

> We plan to add querying on-chain state via RPC to this project so that it can satisfy the existing needs.

## Owner's decisions (2026-12-18)

1. We want RPC; Portfolio API also connects to real sources.
2. KLend account enumeration uses standard `getProgramAccounts` + owner memcmp filtering, requiring the provider to guarantee complete filtered responses.
3. An empty result means no positions (if not found, it does not exist).
4. Split out a generic RPC plugin.
5. Host owns timeout, retry, and backoff, and they do not enter the business state machine.
6. Only mainnet is supported; other networks report unsupported, never silently switch to mainnet.
7. HTTP client dependencies may be added; all tests are offline, and real connections are only observed post-launch.

## Expected result

Without connecting to simulated sources, the CLI for a mainnet public address returns KLend positions via RPC (the lending part of R4–R7) and positions plus field details via Portfolio API; source failures or truncation are always gaps, never an empty set or zero; acceptance uses capture replay and fault injection without network.

## Out of scope for this plan

- Does not change business decision rules, field catalog, or report format of R1–R8.
- Does not implement devnet/testnet endpoint mapping or silently switch endpoints.
- Does not connect to the real network or require real credentials in automated tests.
