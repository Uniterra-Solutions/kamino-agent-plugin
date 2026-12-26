# T47 stale/Farm synthetic replay fixtures

These four replay scripts are **synthetic complete offline scripts**, not
mainnet simulation captures. Their final `getMultipleAccounts` account bytes
are taken unchanged from the T40 true raw capture in
`../raw/farm-batch-capture.json` (SHA-256
`c2f811650e2d797e7162cc03df8954cec64552ff2fc87bf70353211306483ad6`),
selecting only the accounts requested by each operation, with these explicit
synthetic adjustments:

- `deposit.json`: target USDC reserve, deposit 100 liquidity base units; no
  synthetic account-byte adjustment; only synthetic tx/simulation responses.
- `withdraw.json`: target USDC reserve, withdraw 1000 collateral base units; no
  synthetic account-byte adjustment; only synthetic tx/simulation responses.
- `repay.json`: target cbBTC reserve, repay 100 liquidity base units; the
  cbBTC wallet ATA amount is synthetically funded to 10000000 base units so
  the offline case is legal; all other final-B account values are unchanged
  T40 raw bytes.
- `borrow.json`: target USDC reserve, borrow 1000000 liquidity base units so
  the synthetic case satisfies the program net-value rule; no synthetic
  account-byte adjustment; final-B account values are unchanged T40 raw bytes.

Exploration `getAccountInfo` responses are synthetic offline reuse of the T40
final-B raw account values (the T40 capture contains only the final
`getMultipleAccounts` values, not an exploration call sequence).
`getGenesisHash`, `getProgramAccounts` and the final `getMultipleAccounts`
account values come from the T40 raw capture. All transaction/simulation
responses (`getLatestBlockhash`, `getFeeForMessage`, `simulateTransaction`,
including post-simulation account diffs and the `B+5` receipt slot) are
synthetic offline responses. They must never be cited as evidence of a
successful mainnet simulation; real mainnet success remains unproven and must
be established separately by the opt-in read-only smoke.

The T40 raw files, T28 recordings, T29 originals, T37 scripts and T38 fixtures
are preserved unchanged; see `fixtures/klend/position/scope/farm-cli/manifest.json`.
