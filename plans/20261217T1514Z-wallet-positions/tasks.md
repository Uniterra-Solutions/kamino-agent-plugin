# Kamino Agent Plugin | CLI architecture acceptance and task proposal

Coordinates with the 20261217T1514Z-wallet-positions architecture design. Per the chairman's ruling, one local configuration and network binds one address, confirmation is required before rebinding, and the scope aligns all positions and applicable fields of Portfolio → Positions. P denotes this additional ruling below without renumbering R1–R8. This is a design estimate, not yet dispatched. Paths are expected write ranges; verification commands run after implementation, and these test targets do not exist yet.

## Engineering order

T1 centrally defines and validates cross-task contracts; then the seven tasks T2–T8 may run in parallel, each writing only its own implementation and tests. T9 assembles and runs joint acceptance. T1 first creates module declarations, compilable empty implementation locations, and all package dependencies; subsequent feature tasks fill them in without racing on module lists or lockfiles. Unknown UI fields must first be clarified with samples; task completion count does not substitute for product acceptance.

| R or ruling | Implementation and verification tasks | Independent decision basis |
|---|---|---|
| R1 | T1, T2, T8, T9 | Reopen keeps full address; other configs/networks on the same machine empty; binding works without chain access |
| R2 | T1, T2, T8, T9 | Same address no write; new address only after confirmation; cancel and pre-commit failure keep old value; sensitive samples absent from files/output/logs |
| R3 | T1, T2, T7, T9 | Query count zero when unbound or cleared; no old result |
| R4 | T1, T3, T4, T6, T9 | Fixed data yields exactly A1, A2, A3 once each; cross-page, stopped deposits, other wallets, label reordering, and duplicates do not change the set |
| R5 | T1, T4, T6, T9 | Hand-check 1, 2.25, 0.000000001 and fixed-point boundaries; verify mint, reserve, direction, and unit per row |
| R6 | T1, T3, T6, T7, T8, T9 | Complete empty, complete non-empty, partial failure, total failure, and unprovable coverage empty list each have fixed expectations |
| R7 | T1, T2, T3, T4, T5, T6, T7, T9 | Interleaved rebind, stale, price async, missing params, different slots; verify per-row ownership, timestamp, reason |
| R8 | T1, T8, T9 | Same initial config and sources, both modes match semantically, JSON independently parseable, no signing or sending |
| P | T1, T3, T4, T5, T6, T7, T8, T9 | Four UI column groups, seven sections plus withdraw tickets compared row by row; every field traceable to source/unit; unknown not zero |

## T1 Shared declarations and expected samples

- Requirements: R1–R8, P
- Contract: yes
- Contract inputs: plans/20261217T1514Z-wallet-positions/requirements.md, two chairman rulings, existing Cargo.toml and vendor/README.md, official contracts
- Contract outputs: all in the table below
- Depends on: none
- Files: root Cargo.toml, Cargo.lock, crates/{cli,core}/Cargo.toml, crates/core/src/lib.rs, crates/cli/src/lib.rs, table paths below, crates/core/tests/contracts.rs. Only initialize remaining module empty files in this phase
- Done when: declarations are importable, positive/negative samples and all task doubles usable. Each UI list row has applicability, unit, and verification source. Unverified UI fields listed explicitly as pending; an empty list cannot impersonate acceptance success
- Verify: cargo test --locked -p kamino-agent-core --test contracts

| Single definition location | Output and write authority | Read tasks |
|---|---|---|
| crates/core/src/kernel/ | `machine!`, `data!`, missing cell, unreachable, duplicate target, and type rejection checks | T2–T9 |
| crates/core/src/data/ | Scope, Binding, Revision, QueryTarget, PositionKey, Observation, Coverage, Report, errors, and result classifications | T2–T9 |
| crates/core/src/contracts/ | Abstract task declarations, input/output, conditional write, external evidence, field requirements, flow results. Host uniquely obtains shared write authority | T2–T9 |
| contracts/positions/ | UI field version, source mapping, config and JSON versions, missing-value and unit definitions | T2, T3, T5–T9 |
| fixtures/positions/ | Synthetic data, public de-identified samples, hand-calculated answers, fault table, expected event sequences | T2–T9 |

## T2 Binding and local consistency

- Requirements: R1, R2, R3, R7
- Contract: no
- Contract inputs: T1 config, conditional write, input confirmation, and target contracts
- Contract outputs: none
- Depends on: T1
- Files: crates/core/src/binding/, crates/cli/src/store/, crates/cli/tests/binding.rs
- Done when: obtains a single binding or change proposal. Verify state at each step for simultaneous A→B and A→C, delete-then-rebind, old version, corrupt config, and interrupted commit; old confirmation cannot overwrite new value
- Verify: cargo test --locked -p kamino-agent-cli --test binding

## T3 Cross-product data reads

- Requirements: R4, R6, R7, P
- Contract: no
- Contract inputs: T1 evidence, sections, equity keys, and fault samples
- Contract outputs: none
- Depends on: T1
- Files: crates/cli/src/portfolio/, crates/cli/tests/portfolio.rs
- Done when: seven sections and withdraw tickets each return details and evidence. Missing section, unknown product, lagging sync, invalid ticket, and paused withdrawal stream keep known info; errors cannot be swallowed by empty arrays
- Verify: cargo test --locked -p kamino-agent-cli --test portfolio

## T4 KLend account enumeration and amounts

- Requirements: R4, R5, R7, P
- Contract: no
- Contract inputs: T1 account evidence, exact quantities, hand vectors, and simulated RPC
- Contract outputs: none
- Depends on: T1
- Files: crates/cli/src/klend/, crates/cli/tests/klend.rs
- Done when: cross-market verify owner, accounts, reserves, and amounts. Invalid layout, rate regression, overflow, and cross-timestamp unprovable data have explicit gaps. No f64 or transaction-instruction dependency on the numeric path
- Verify: cargo test --locked -p kamino-agent-cli --test klend

## T5 Supplemental UI metrics

- Requirements: R7, P
- Contract: no
- Contract inputs: T1 field versions, equity keys, amounts, and ratio definitions
- Contract outputs: none
- Depends on: T1
- Files: crates/cli/src/metrics/, crates/cli/tests/metrics.rs
- Done when: given identity and fields, returns P&L, yields, and pricing evidence. History truncation, negative, zero, undefined, unknown period, and partial failure each have expected answers
- Verify: cargo test --locked -p kamino-agent-cli --test metrics

## T6 Ownership, dedup, and UI field mapping

- Requirements: R4, R5, R6, R7, P
- Contract: no
- Contract inputs: T1 equity keys, field list, data contradictions, and gap model
- Contract outputs: none
- Depends on: T1
- Files: crates/core/src/reconcile/, crates/core/tests/reconcile.rs
- Done when: produces unique details and display groups. Ordering, duplicates, same-name different mint, two-source same account, vault underlying borrows, withdraw tickets, and already-staked same shares are all computed correctly. Unmapped fields are detectable by tests
- Verify: cargo test --locked -p kamino-agent-core --test reconcile

## T7 Query and completeness task

- Requirements: R3, R6, R7, P
- Contract: no
- Contract inputs: T1 task results, frozen target, evidence, gaps, and report
- Contract outputs: none
- Depends on: T1
- Files: crates/core/src/query/, crates/core/tests/query.rs
- Done when: fixed input produces only one report. Use scripted machines to exhaustively walk success, interruption, unknown, cancel, and late results. Empty set, timestamps, and gaps match the decision table
- Verify: cargo test --locked -p kamino-agent-core --test query

## T8 Terminal input and two outputs

- Requirements: R1, R2, R6, R8, P
- Contract: no
- Contract inputs: T1 read-only commands, confirmation, safe errors, UI and JSON formats
- Contract outputs: none
- Depends on: T1
- Files: crates/cli/src/terminal/, crates/cli/tests/terminal.rs
- Done when: the same report projects to text and a single JSON document with matching exact amounts, field states, and warnings; invalid input, parser errors, and prompts never leak raw text
- Verify: cargo test --locked -p kamino-agent-cli --test terminal

## T9 Host assembly and acceptance

- Requirements: R1–R8, P
- Contract: no
- Contract inputs: all T1 declarations, T2–T8 task implementations
- Contract outputs: none
- Depends on: T1, T2, T3, T4, T5, T6, T7, T8
- Files: crates/cli/src/main.rs, crates/cli/src/host/, crates/cli/tests/wiring.rs, crates/cli/tests/acceptance.rs
- Done when: Host doubles assert only order, value passing, and single write authority. Also verify R1–R8 and P with offline CLI samples. All applicable UI fields have mapping basis; a fixed return of unknown cannot pass normal samples. Report unverified items one by one
- Verify: cargo test --locked -p kamino-agent-cli --test wiring --test acceptance

## Verification depth and release evidence

First use a small model to enumerate 2 networks, 2 addresses, 1 query with 1 concurrent change, 0–2 pages, 0–2 related accounts, 1 duplicate or out-of-order reply, and 1 fault per boundary. Walk machines to their terminals or equivalent, recording reachable edges and unvisited cells. Equivalent keys include target, consumed replies, known identity set, and gaps; do not prune by stage alone. Verify the three-account R4 case separately with a specification-fixed case. Expand counts with permutation and duplicate property tests, and confirm tests fail under mutations dropping the last page, reversing borrow factors, clearing gaps, or omitting a page field. All time uses controllable clocks, not sleep or real mainnet.

After completion run from the project root: `cargo fmt --all -- --check`, `cargo check --workspace --locked`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked`. Keep test counts, field difference table, unverified items, and failure samples. Real mainnet latency and live UI value drift are observations only; offline fixed-data field coverage and correctness must be reproducible.

---

## Round 2 2026-12-18 measured gap fixes (T10–T16, in P0→P1→P2 order)

Maps to `amendments.md` A1–A5 and `architecture.md` §9. This round does not change version numbers; except A5 page_version (bump per `versions.json` when field catalog changes), no manifest/schema version changes. Each PR handles one independently acceptable topic; P0 merges first, then P1, then P2; default tests are fully offline, real API responses are only recorded fixture replay, and mainnet smoke is opt-in ignored tests only.

### Real API contract fixture specification (shared by T10, T13, T15)

- Directory: `fixtures/positions/contracts/`; one file per fixture named `<source>-<endpoint>-<date>.json` (e.g. `portfolio-wallet-2026-12-18.json`, `metrics-obligation-pnl-2026-12-18.json`), plus `manifest.json` recording `source_url`, `http_status`, `captured_at` (UTC), `endpoint`, public wallet/address notes, and de-identification state; no keys or auth headers stored.
- Fixture content is the raw JSON shape returned from measured `https://api.kamino.finance` responses on 2026-12-18 (not hand-edited into synthetic `records` arrays); de-identify only when necessary (public wallet and public on-chain addresses may be retained and noted), never change field names, nesting, or value types.
- Tests replay fixtures with a fixed `HttpTransport` and assert real URL path/query, HTTP 2xx, parser fields, section/record counts, missing/error-code mapping; also assert old stub paths (`/v1/portfolio`, `/mainnet-beta/.../positions`, `/borrow/user-and-loans-data/obligation-pnl`, `/earn/...`, `/liquidity/...`) are absent.

### T10 Portfolio real endpoint and wire contract (P0-1, P0-2)

- Requirements: measured gaps P0-1, P0-2 (amendments A2)
- Contract: no (plugin external task declaration shape unchanged; removing obsolete pagination/cursor is plugin-internal state)
- Depends on: none
- Files: `crates/plugins/portfolio/src/{lib.rs,reader.rs,wire.rs,json.rs,task.rs}`, `crates/plugins/portfolio/tests/**`, `fixtures/positions/contracts/portfolio-wallet-2026-12-18.json`, `fixtures/positions/contracts/manifest.json`, affected host live replay tests, README Portfolio endpoint notes (final docs converged by T16)
- Content:
  - `PortfolioConfig::default` base `https://api.kamino.finance`; `section_url` becomes single `GET {base}/portfolio/{wallet}`; delete old `max_pages`/cursor/next_cursor/pagination-interruption path and unused result classes; Portfolio task state machine becomes single request → translate/check sections → terminal classification (do not stuff new requirements into old pagination states).
  - Real wire: top-level `timestamp` (ISO-8601 → Timestamp), `sections` map (eight keys; `indexed`, `positionsRefreshedOn`, `pricesRefreshedOn`, `errors`, `appliedSlot`), and top-level eight arrays; error codes `klend-withdraw-ticket-rate-unavailable`→RateUnavailable, `klend-withdraw-ticket-price-unavailable`→PriceUnavailable, `klend-withdraw-ticket-stream-held`→StreamHeld, other non-empty errors retained as gaps; `indexed:false` + `appliedSlot` + no errors proves that section empty; missing key/missing appliedSlot/HTTP failure/shape mismatch are gaps. Response has no `wallet` field; never guess pairing from body wallet.
  - Eight record translations: lending/multiply/leverage use `market`+`obligation` (tag→classification, netValue→USD, ltv→Ratio, netApy/baseApy/farmRewardsApy/assetYieldApy→APY fields, leverage→multiply.leverage, deposits/borrows token objects→line and USD/quantity; multiply/leverage depositMint/borrowMint retained); earn/privateCredit keyed by vault (+product_label/name), tokenMint/symbol/vault name/amount/netValue/shares; liquidity keyed by strategy+shareMint, shares/netValue/tokenA/tokenB objects; staking keyed by farm+mint, amount/value/symbol; withdrawTickets keyed by ticket, reserve/tokenMint/vault/product/collateralAmount/amount/netValue/apy/invalid/createdOn; unknown top-level products remain supplemental gaps.
- Done when: real fixture offline replay yields 8 `SectionEvidence` (2 lending obligations; other sections with indexed:false and appliedSlot prove empty), all field observations have correct key/unit/line/source, old URL/pagination/synthetic-records assumptions and tests removed; HTTP 404/500/429/timeout and section errors classified as gaps not empty.
- Verify: `cargo test --locked -p kamino-agent-plugin-portfolio` (including contract replay, failure injection, public surface, contract)

### T11 Default mainnet RPC endpoint (P0-3)

- Requirements: measured gap P0-3 (amendments A3)
- Contract: no
- Depends on: T10 (shared host live replay test file to avoid duplicate rewriting; may be treated as same host PR prerequisite)
- Files: `crates/host/cli/src/{main.rs,host/mod.rs,host/tasks.rs}`, `crates/host/cli/src/host/rpc.rs` (add constant only if needed), `crates/host/cli/tests/{acceptance.rs,wiring.rs}`, README usage notes (final docs converged by T16)
- Content: `DEFAULT_MAINNET_RPC_URL = https://api.mainnet-beta.solana.com`; `HostConfig::standard()` sets rpc_url to this default; flag > `KAMINO_RPC_URL` > default; blank override does not become empty; devnet/testnet still zero-request `UnsupportedNetwork`; default RPC failure never silently switches endpoints.
- Done when: mainnet query without `--rpc-url`/env sends KLend RPC to default URL; devnet/testnet still zero requests; old "missing endpoint is unsupported" test changed to default endpoint and explicit override tests; host config/CLI tests complete.
- Verify: `cargo test --locked -p kamino-agent-host`

### T12 Deposit conversion timing revision (P0-4)

- Requirements: measured gap P0-4 (amendments A1)
- Contract: no
- Depends on: none (parallel with T10; only touches klend and its tests)
- Files: `crates/plugins/klend/src/read.rs`, `crates/plugins/klend/src/tests/**`, `crates/plugins/klend/tests/**`, corresponding fixtures
- Content: deposit conversion removes `obligation_slot == reserve_slot` requirement; keeps reserve loaded, program/market owner validation, and `reserve_slot >= obligation_slot` ordering check; `reserve_slot > obligation_slot` converts, observation slot/data_time uses reserve timestamp, account evidence retains obligation slot; borrow chronological rule unchanged; `reserve_slot < obligation_slot`, missing slot, reserve failure remain corresponding gaps not zero.
- Done when: measured-like obligation slot 477622556/471859185 and reserve 483052381 fixture deposits successfully convert to exact underlying amount (hand vector); equality still succeeds; older reserve/missing/wrong market still gap; borrow regression still stale; no f64, no new host endpoint logic.
- Verify: `cargo test --locked -p kamino-agent-plugin-klend`

### T13 Metrics real endpoints, default source, and standard query plan (P1-5)

- Requirements: measured gap P1-5 (amendments A3, A4); real metrics fixture for P1-7 submitted by this task, smoke in T15
- Contract: yes (`data/shared` adds `ObservationPeriod::Current`; component `QueryPlan` metrics requirement shape changes; plugins metrics/portfolio external task declarations unchanged)
- Depends on: T10, T11
- Files: `crates/data/shared/src/{shapes.rs,contracts.rs}` (types/periods), `crates/components/positions-query/src/query/{session.rs,query_task.rs}`, `crates/plugins/metrics/src/{lib.rs,http_source.rs,task.rs}`, `crates/plugins/metrics/tests/**`, `crates/host/cli/src/{main.rs,host/mod.rs,host/tasks.rs}`, `fixtures/positions/contracts/metrics-*-2026-12-18.json`, `fixtures/positions/contracts/manifest.json`
- Content:
  - `MetricsConfig::default` base `https://api.kamino.finance`; `--metrics-url`/`KAMINO_METRICS_URL` override; mainnet-only, non-mainnet zero requests.
  - Five real endpoints and parsers: obligation PNL (`/v2/kamino-market/{market}/obligations/{obligation}/pnl`, `usd`/`invested`/`accountingVersion=2`/`status`/`reasons`/`truncatedHistory`), vault PNL (`/kvaults/users/{wallet}/vaults/{vault}/pnl`, multi-currency `totalPnl`/`totalCostBasis`/`queuedValue`), vault metrics (`/kvaults/vaults/{vault}/metrics`, `apy`/`apyTheoretical`/windowed apy and details), liquidity user PNL (`/v2/strategies/{strategy}/shareholders/{wallet}/pnl?env=mainnet-beta`, multi-currency `totalPnl`/`totalCostBasis`), strategy metrics (`/strategies/{strategy}/metrics?env=mainnet-beta`, `profitAndLoss`/`sharePrice`/`totalValueLocked`/`apy`/`kaminoApy`). All old stub paths and old response-field tests removed.
  - Period/quality: add `Current` for vault/strategy snapshot APY; obligation/vault/liquidity total PnL uses `SinceInception`; truncatedHistory/partial/unavailable/null/absent/notApplicable retain quality and gap; never default Unknown period or fill zero; obligation `accountingVersion != 2` → gap.
  - Standard query plan: no longer a single global `required_metrics_fields`; list required metrics and per-field pricing by equity key class (e.g. Multiply obligation→`multiply.pnl` [Usd/SinceInception]; Earn vault→`earn.pnl_usd` [Usd/SinceInception], `earn.apy` [Ratio/Current]; Liquidity strategy→`liquidity.strategy_pnl` [Usd/SinceInception], `liquidity.yield_rate` [Ratio/Current], `liquidity.rewards_apy` [Ratio/Current]; Lending/Portfolio existing APY supplied by Portfolio fields), non-applicable keys not dispatched and not gaps due to NotProvided; keep existing pending fields explicit without inventing numbers.
- Done when: real fixture replay covers five endpoint successes, quality/missing/period/HTTP 404/429/timeout; default config actually dispatches required metrics (scripted transport asserts URL/fields/pricing); non-applicable keys zero metrics requests; workspace has no `UnknownPeriod` defaulting or old stub URLs.
- Verify: `cargo test --locked -p kamino-agent-plugin-metrics -p kamino-agent-component-positions-query -p kamino-agent-host`

### T14 Real field projection, grouping, and KLend dedup/conflict (P1-6)

- Requirements: measured gap P1-6 (amendments A5)
- Contract: yes (`Observation` adds same-value corroborating source set; `contracts/positions/field-catalog.json` updates proven fields; bump page_version per versions.json if needed; Report JSON stays parseable)
- Depends on: T10, T13
- Files: `crates/data/shared/src/shapes.rs` (Observation provenance), `contracts/positions/{field-catalog.json,source-map.json,versions.json}`, `crates/plugins/portfolio/src/wire.rs` (complete field mappings if unfinished in T10), `crates/plugins/terminal/src/render.rs` and tests, `crates/components/position-reconcile/src/**`, `crates/components/positions-query/src/query/{seal.rs,session.rs}`, `crates/host/cli/tests/acceptance.rs`, fixtures
- Content:
  - Using real fixtures verify all mappable fields of lending/multiply/leverage/earn/privateCredit/liquidity/staking/withdrawTickets: USD (netValue, token values, staking value, ticket netValue), LTV/maxLtv/liquidationLtv, APY (netApy/baseApy/farmRewardsApy/assetYieldApy and metrics PnL/APY), quotes/multiple mints/same-name different mint; catalog fields proven by real API/docs move to verified with aligned unit/source/note, unverified stay pending; page_version updates per versions.json rules (if catalog changes).
  - PositionKey/record rules: KLend Lending and Portfolio Lending on the same obligation and key merge; Portfolio Multiply/Leverage and KLend Lending on the same obligation (same market+obligation) merge into one PositionRecord (Portfolio section classification priority, retaining KLend on-chain quantity fields); same key+line+field with identical value/unit (exact decimal compare) merges into one and records all sources (provenance), different retains two Observations side by side with ConflictingObservation/Issue; never last-wins.
  - Projection: group by eight categories + supplemental, position_count shown only when that group is provably complete; text and JSON output all fields identically (including exact decimal/ratio percentages/missing reasons/conflicts); tests cover all eight groups, USD/LTV/APY, KLend/Portfolio same-value dedup, value conflict listing, same-name different mint, pending/deposit USD/borrow USD.
- Done when: real Portfolio fixture + KLend fixture end-to-end report: 2 lending obligations each have only one record (on-chain deposit_quantity coexists with Portfolio USD/LTV/APY), 8-group projection correct, same-value two sources yield one observation with both sources, contradictory values yield two rows + conflict issue, pending fields do not impersonate verified.
- Verify: `cargo test --locked -p kamino-agent-component-position-reconcile -p kamino-agent-component-positions-query -p kamino-agent-plugin-terminal -p kamino-agent-host`

### T15 Real API contract tests and optional mainnet smoke (P1-7)

- Requirements: measured gap P1-7; fixtures already submitted by T10/T13
- Contract: no
- Depends on: T10, T13
- Files: `fixtures/positions/contracts/**` (manifest/integrity and shape check tests may be added here), `crates/plugins/portfolio/tests/contract.rs`/`record_replay.rs`, `crates/plugins/metrics/tests/contract.rs`/`http_source.rs`, `crates/host/cli/tests/acceptance.rs`, new `crates/host/cli/tests/mainnet_smoke.rs`
- Content:
  - Offline contract suite: validate Portfolio single URL/sections map/8 arrays and Metrics five endpoint URL/query/shape/fields with real fixtures; assert no old stub paths; fixture manifest checks capture metadata; fail-closed on missing fixture/bad shape.
  - Opt-in mainnet smoke: `#[ignore = "requires network; ..."]` test gated by `KAMINO_RUN_MAINNET_SMOKE=1` (and optional `KAMINO_SMOKE_WALLET`); query one public wallet with real `ureq` transport, assert only HTTP 200, parseable, no old URL/404, report not SettingError, with no latency/value parity threshold; default `cargo test` does not run it, CI does not run it, not a release gate; README/docs explain how to run (T16 completes docs).
  - Add regression guard: no test/program may contain old stub URL strings (checked by grep/AST or constant test), preventing stub resurrection.
- Done when: default `cargo test --workspace --locked` passes fully and makes no network connections; `cargo test -p kamino-agent-host --test mainnet_smoke -- --ignored` is manual opt-in only with clear skip/error; fixture manifest matches replay; CI contains no network.
- Verify: `cargo test --locked --workspace --all-targets` and documented opt-in smoke command

### T16 bind output typing and README endpoint docs (P2-8, P2-9)

- Requirements: measured gaps P2-8, P2-9
- Contract: no
- Depends on: T11, T13, T14 (docs match finalized defaults)
- Files: `crates/plugins/terminal/src/render.rs` and `src/render/tests.rs`, `README.md`, `crates/host/cli/src/main.rs` usage if needed
- Content:
  - `status_summary(report)` branches by `CommandKind` (Bind/Rebind/ViewBinding/Unbind/Query) and binding state: bind/rebind/view/unbind describe only binding/clear results, never positions/no positions/scope empty wording; Query keeps existing complete/partial/error position wording; JSON output unchanged (text fix only). Add tests covering all CommandKind and bound/unbound/cleared/rebind/error.
  - README adds `--rpc-url`/`--portfolio-url`/`--metrics-url`, `KAMINO_RPC_URL`/`KAMINO_PORTFOLIO_URL`/`KAMINO_METRICS_URL`, defaults, override precedence, mainnet-only, non-mainnet zero requests, Portfolio real endpoint `/portfolio/{wallet}`, Metrics five real endpoints, mainnet smoke opt-in command, unverified items; matches program/defaults verbatim.
- Done when: bind text output no longer contains `Result: complete — no positions found...`; five CommandKind text tests pass; every README endpoint/env/default/flag has a matching test or grep check; JSON schema unchanged.
- Verify: `cargo test --locked -p kamino-agent-plugin-terminal -p kamino-agent-host`

### PR split, dependencies, and acceptance (P0 → P1 → P2)

| PR | Tasks | Priority | Scope and crates | Dependency (base) | Independent acceptance (required per PR) | Contract/fixture involved |
| --- | --- | --- | --- | --- | --- | --- |
| PR1 | T10 | P0 | Portfolio plugin real endpoint + real wire parser + eight section/record translation; remove pagination | main (parallel with T12; PR2 depends on PR1) | `cargo test -p kamino-agent-plugin-portfolio`; real Portfolio fixture replay; no old URL/pagination | Real `portfolio-wallet-2026-12-18.json` |
| PR2 | T11 | P0 | Host default RPC URL, flag/env overrides, non-mainnet unchanged | PR1 (host acceptance file) | `cargo test -p kamino-agent-host`; default URL/override/zero requests | host config/CLI tests |
| PR3 | T12 | P0 | KLend deposit query-time rate and slot ordering | main (parallel with PR1) | `cargo test -p kamino-agent-plugin-klend`; slot 477622556/471859185 conversion vector | klend fixtures + amendments A1 |
| PR4 | T13 | P1 | Metrics real endpoints/defaults/periods; QueryPlan required metrics per key; data `Current` period | PR1, PR2 | `cargo test -p kamino-agent-plugin-metrics -p kamino-agent-component-positions-query -p kamino-agent-host` | real metrics 5 endpoint fixtures + manifest |
| PR5 | T14 | P1 | Real field projection/eight groups, same obligation dedup/same-value provenance/conflicts, catalog update and page_version | PR1, PR4 | `cargo test -p kamino-agent-component-position-reconcile -p kamino-agent-component-positions-query -p kamino-agent-plugin-terminal -p kamino-agent-host` | catalog/source-map/versions + end-to-end fixtures |
| PR6 | T15 | P1 | Real API contract suite, old URL guard, opt-in mainnet smoke | PR1, PR4 | `cargo test --workspace --locked`; opt-in ignored smoke manual command | manifest + smoke test |
| PR7 | T16 | P2 | bind text summary typing, README flags/env/defaults | PR2, PR4, PR5 | `cargo test -p kamino-agent-plugin-terminal -p kamino-agent-host`; README consistency | no schema change |

**Execution order**: all P0 (PR1/PR3 parallel → PR2) merged before starting P1 (PR4 → PR5 → PR6); P2 (PR7) last. Each PR must pass workspace gates (fmt, check/clippy -D warnings, test) and its own Verify; the PR description lists mapped T/requirements (P0-1…P2-9) and test results.
