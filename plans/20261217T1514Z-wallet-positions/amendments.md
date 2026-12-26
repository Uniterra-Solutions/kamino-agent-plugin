# 20261217T1514Z-wallet-positions amendments

This file is append-only and does not overwrite existing entries. Each entry states effective time, source, subject, and impact.

## 2026-12-18T15:30:46Z — Architecture and wording revisions after mainnet measurement gaps

Source: chairman's mainnet measurement gap list delivered via the chairman's office director (2026-12-18, wallet `Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r`). This adds no product scope; it only corrects implementation deviations from the originally approved wording and writes the newly confirmed contracts into the design. Implementation tasks are round two T10–T16 in `tasks.md`.

### A1 Deposit conversion timing (revises deposit conversion decisions in R5, R6, R7)

The original architecture §7 calculated underlying amount as "deposited certificate atoms × query-time net liquidity ÷ total certificate supply", but the implementation required obligation slot and reserve slot to be equal as a precondition for deposit conversion, misreporting `stale_data` for unchanged obligations with newer reserves. On 2026-12-18, wallet `Cv4Yf4…9zo9r`'s two obligation slots (477622556, 471859185) differed from reserve slots (about 483052381), leaving `borrowing.deposit_quantity` missing for both accounts.

Revised deposit wording (Kamino cToken semantics):

- Deposit amount is converted with the query-time reserve net liquidity and total certificate supply: obligation cToken certificate balance × query-time reserve exchange rate. The obligation slot only represents the account's last update position; the reserve slot represents the exchange-rate timestamp; they need not be equal.
- The minimum timing condition for conversion is that the reserve is loaded, program owner / market association is correct, and `reserve_slot >= obligation_slot` (or both have slots and can be ordered in time); `reserve_slot > obligation_slot` is normal and must not be judged stale. If `reserve_slot < obligation_slot`, either side has no slot, or reserve read fails / market mismatches, still record the corresponding gap without filling zero.
- Deposit observation `slot` and `data_time` take the reserve's data timestamp (exchange-rate timestamp); account evidence still retains the obligation slot and time. The report's `slot_range` keeps each source slot range; text and JSON must not claim both are the same snapshot.
- Borrow conversion is unchanged: borrow interest factor still must be chronological (`reserve_slot >= obligation_slot`); factor regression, overflow, or unorderable timestamps still report `stale_data`/gap.

### A2 Real Portfolio API endpoint and response contract (replaces the original reader's per-section pagination assumption)

- Default base URL is `https://api.kamino.finance` (without the old path `/v1/portfolio`); the real endpoint is `GET https://api.kamino.finance/portfolio/{wallet}`, returning all eight sections in one response (lending, multiply, leverage, liquidity, earn, privateCredit, staking, withdrawTickets). `--portfolio-url` / `KAMINO_PORTFOLIO_URL` only override the base URL; the wallet path is appended by the portfolio plugin from the query target.
- The real response top level is an object: `timestamp` (ISO-8601), `sections` (object map keyed by the eight section names, each with `indexed`, `positionsRefreshedOn`, `pricesRefreshedOn`, `errors`, `appliedSlot`), and eight top-level product arrays (`withdrawTickets` also at top level). There is no single `section` object, no `records` wrapper, no cursor / hasNextPage / pagination contract, and no `wallet` field in the response; wallet identity is bound by the frozen query target and request URL.
- Section evidence: `indexed` and `appliedSlot` map directly; ISO times of `positionsRefreshedOn` / `pricesRefreshedOn` parse to timestamps; known `errors` codes map to `RateUnavailable` / `PriceUnavailable` / `StreamHeld` / corresponding gaps; non-empty unknown errors must not be silently treated as success. When response is 200, the section exists, `appliedSlot` has a value, and there are no errors, `indexed:false` per official docs means the wallet has no data in that section and may count as a proven empty set (section evidence still retained); missing section key, missing appliedSlot, errors, or HTTP failure are all gaps.
- The old `max_pages` / cursor / pagination-interruption Portfolio flow no longer applies; the Portfolio plugin state machine removes pagination states and uses a single request, translating eight sections, and terminal classification. Unknown top-level product keys remain as supplemental gaps and are not silently dropped.
- Offline replay tests must use contract fixtures recorded from real 2026-12-18 responses (`fixtures/positions/contracts/`); the old synthetic `sections` array fixture no longer represents the real contract.

### A3 Default mainnet endpoints (revises the Host setting of "no built-in default")

- `HostConfig::standard()` uses three explicit defaults for mainnet-beta: RPC `https://api.mainnet-beta.solana.com`, Portfolio base `https://api.kamino.finance`, Metrics base `https://api.kamino.finance`.
- Override precedence: CLI flag (`--rpc-url`, `--portfolio-url`, `--metrics-url`) > environment variable (`KAMINO_RPC_URL`, `KAMINO_PORTFOLIO_URL`, `KAMINO_METRICS_URL`) > the above defaults. Blank flags/environment variables do not override to an empty endpoint; non-mainnet-beta (devnet/testnet) still reports `UnsupportedNetwork`, terminating before any HTTP/RPC, never silently switching to mainnet.
- The default RPC is only to make parameterless CLN queries usable; connection failure, timeout, 429, truncation still become gaps under the original rules without switching endpoints.

### A4 Real Metrics endpoints, default source, and standard query fields (revises P field supplemental read rules)

- Metrics base defaults to `https://api.kamino.finance`; `--metrics-url` / `KAMINO_METRICS_URL` override the base. The Metrics task queries the real API field by field on mainnet; non-mainnet returns unsupported with zero requests.
- Endpoint paths follow the official OpenAPI / 2026-12-18 measurements (old stub paths `/borrow/user-and-loans-data/obligation-pnl`, `/earn/...`, `/liquidity/...` are all removed):
  - obligation PnL: `GET /v2/kamino-market/{market}/obligations/{obligation}/pnl` (`useStakeRate` optional);
  - vault PnL: `GET /kvaults/users/{wallet}/vaults/{vault}/pnl`;
  - vault metrics: `GET /kvaults/vaults/{vault}/metrics`;
  - liquidity user PnL: `GET /v2/strategies/{strategy}/shareholders/{wallet}/pnl?env=mainnet-beta`;
  - strategy metrics: `GET /strategies/{strategy}/metrics?env=mainnet-beta`.
- Response fields match the real contract: obligation PnL reads `usd`, `invested`, `accountingVersion`, `status`, `reasons`, `truncatedHistory`; vault PnL reads `totalPnl.{usd,sol,token}` / `totalCostBasis` / `queuedValue`; vault metrics reads each `apy*` / `apyTheoretical` / `apyActual` and detail fields; liquidity user PnL reads `totalPnl.{usd,sol,a,b}` / `totalCostBasis`; strategy metrics reads `profitAndLoss`, `sharePrice`, `totalValueLocked`, `apy` / `kaminoApy` and token details. Missing fields, null, partial, unavailable, truncatedHistory, and unknown periods must not be filled with zero or defaulted.
- Observation period: totalPnl for obligation PnL / vault PnL / liquidity user PnL is since-inception (limited by truncatedHistory when truncated); vault metrics `apy` / `apyTheoretical` are current snapshot ratios, with explicit windows `apy7d`…`apy365d`; strategy metrics APY likewise applies only when the source explicitly states it. The data layer adds `ObservationPeriod::Current` for snapshot ratios; the standard query plan specifies periods per field and never defaults `Unknown` to another period.
- Standard `QueryPlan` no longer leaves `required_metrics_fields` empty and no longer broadcasts the same field list to all keys: the query component selects standard metrics supplemental lists by equity key class (for example obligation Multiply `multiply.pnl`, Earn `earn.pnl_usd`/`earn.apy`, Liquidity `liquidity.strategy_pnl`/`liquidity.yield_rate`/`liquidity.rewards_apy`), dispatching with each field's pricing basis; non-applicable keys are not dispatched and do not become gaps due to NotProvided. Truly pending fields stay pending without inventing numbers.

### A5 Real field verification status and contract fixtures (revises P unverified items)

- For fields in `contracts/positions/field-catalog.json` provable from real 2026-12-18 API docs and recorded responses, update unit, source endpoint, verification.status, and note; fields not provable from real samples (e.g. frontend extra columns, some total_earned/pnl definitions, Omni, logged-in parity) stay pending. Any field catalog change updates `page_version` and reference_date per `versions.json` rules; JSON schema version stays `cli-output/v1` when there is no breaking output change.
- All real response fixtures live in `fixtures/positions/contracts/`, each file annotated with source URL, capture time, HTTP status, and de-identification/public data notes; tests are offline replay only, no network. Mainnet smoke tests are opt-in, ignored, not in CI, observation only, and not a release gate.
- When the same obligation is observed by both KLend and Portfolio: merge into one record only when semantic value, unit, and line match, retaining the source set (provenance); keep two observations and list a conflict when the same field differs across sources; Portfolio Multiply/Leverage and KLend Lending on the same obligation use Portfolio's classification for display grouping and merge into one account record without double-counting. Merge and conflict rules stay in the position-reconcile component; plugins only deliver source observations.
