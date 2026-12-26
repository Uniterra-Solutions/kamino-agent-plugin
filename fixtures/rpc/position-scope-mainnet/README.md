# Scope mainnet read-only capture (2026-12-26)

Following item 301, the chairman's choice of A, and the Director of Architecture Design's instructions, the Director performed one read-only capture against the public endpoint `https://api.mainnet-beta.solana.com`; no signer, no keys, no execute/send/getSignatureStatuses.

- `independent-exploration-capture.json`: raw capture (raw JSON-RPC exchanges, role dependencies, S=485943884, highest explored slot=485943898, F=485943898, single getMultipleAccounts(minContextSlot=F) B=485943898, all 21 accounts non-null, including owner/executable/lamports/full base64). The four old recordings remain untouched; this capture is not spliced into CLI success.
- `capture-summary.json`: summary.
- `scope-types-and-feed-decode.json`: scope-types 1.0.0 (Kamino-Finance/scope commit 2fb674083e98ced60fc4df95814358926f28ea46, vendor/klend/Cargo.lock:2211,2233-2235) mainnet program id, OraclePrices format, and independent decode; feed `3t4JZ...` owner=`HFn8...`, executable=false, 28,712 bytes, discriminator matches; prices/times for index 13/456 (USDC) and 175/462 (cbBTC).
- `cli/`: the original four commands rerun against the original target, 1000 each, `--simulate-only`, isolated empty HOME, no signer, no keys (historical old CLI): deposit/withdraw/repay returned UnsupportedConfiguration, borrow returned SnapshotIncomplete; all exit 1, one complete report on stdout, empty stderr, submitted=false, signature=null, zero signing/sending.

## Correction notes (2026-12-26, Director of Architecture Design checked item by item)

The raw capture file (`independent-exploration-capture.json`) is preserved verbatim and is not used as expected values. Derived fields in the Director's summary were wrong and the Architecture Director corrected them: both reserves have `emergencyMode` 0 (`K/layout.rs:105,202`); spot max ages are USDC 180 seconds and cbBTC 120 seconds (the summary's 256/2/0 were wrong); obligation `last_update_timestamp` (u32 at offset 28) is 1796440665; the first debt (u128 at offset 1296) is 1511607529512508577549771; all four DatedPrice trailing indices are 0, so entries must be read by array position. The same-batch Clock's unix_timestamp for `B` is 1798233425. A separate corrected vector will be created; no recapture is needed.
