# Kamino Agent Plugin | CLI wallet binding and frontend position reconciliation

**Architecture Design Office proposal · 2026-12-17 · 20261217T1514Z-wallet-positions**

When querying A, even if binding is changed to B midway, the report must state that A was queried. If a deposit is in the withdrawal queue, the vault share may already be zero. In that case the withdrawal ticket must be shown. If the withdrawal queue stops syncing, even if all other data succeeds, the CLI must not tell the user "no positions". This is the core acceptance case of this design.

## 1 Requirements basis and decisions

Chairman's original text

> There is a new requirement in kamino agent plugin. Follow $engineering-judgement-toolkit:architecture-design-methodology to perform architecture design for this requirement.

Chairman's reply on the number of addresses per local configuration and network, and the first-version "all positions" scope (e720)

> One default address, confirm before rebinding

> Anything shown on the Kamino frontend must be displayed. I am not sure how big this scope is

Chairman's ruling on display scope (e732)

> All fields on the positions page

This case uses the read-only content of Portfolio → Positions as reference, including USD fields, earnings, P&L, borrowing ratios, and annualized yield applicable to that page. The original draft's clause deferring USD valuation is superseded by later rulings on these fields. Per-account deposit/borrow details required by R4 and R5 are retained. Rewards, Activity, swap history, overall portfolio trend, individual product management pages, and transaction actions are out of this tab's scope. If displayed yields include incentives, they must still be shown with the same definition.

Original plan purpose text

> The same wallet can have positions in multiple Kamino lending markets, and the same market can have multiple independent lending accounts (Obligations). If a user queries only one of these accounts, they may miss debt. The first version must let users verify which wallet was queried, which account each deposit/borrow belongs to, and whether this query is complete.

The appendix records the product draft verbatim, including priorities, R1–R8, costs, and limits. Later chairman replies take precedence. The draft's "recommendations" and direct-position limit cannot override later replies. The data grouping, types, states, decision tables, and tests below are the designer's design proposal and do not rewrite product clauses.

## 2 How wide is "everything on the frontend"

The [official Portfolio guide](https://docs.kamino.com/learn/portfolio/how-to-view-your-portfolio) divides Positions into Earn, Multiply, Borrowing, and Liquidity. The UI groups by asset with potentially multiple accounts underneath. [Portfolio API](https://docs.kamino.com/build/developers/portfolio)'s seven product sections plus withdraw tickets are data-source categories. The two cannot be directly equated. The table below proposes wallet-visible economic equity as the unit; UI grouping is only a view of the same details.

| Source section | Proposed display and identity | Risk of ignoring or recomputing |
|---|---|---|
| lending | Borrowing, keyed by obligation address, retaining market, both deposit/borrow sides, and each reserve and mint | Cannot keep only accounts with debt; pure deposits must remain |
| multiply | Multiply, showing leverage, collateral, and debt per obligation | Hits the same account as on-chain scan; list only once |
| leverage | Show original classification, retaining obligation and both-side assets | Do not force-merge into Multiply before verifying UI grouping |
| earn | Earn, listing shares, underlying mint, and amount per vault | Same-name different vaults listed separately; staked and unstaked share decomposition must not be added back to total shares |
| privateCredit | Retain product label and shares per vault | Verify identity when the same vault appears under multiple labels; do not treat underlying loans as user direct debt |
| liquidity | Liquidity, listing shares and token A/B details per strategy and shareMint | The two tokens are composition information; do not list as three principal entries |
| staking | List farm, mint, staked amount, and available sub-account identity at source granularity | If the same share is already listed under a vault, keep the association; do not sum without evidence |
| withdrawTickets | List remaining certificate, underlying amount, reserve, vault or unassociated state, invalid flag per ticket | Must list even if shares are zero. Unassociated or invalid does not mean nonexistent; do not treat certificate as underlying |

Identity keys are prefixed by network, query address, and equity kind. Duplicate sources with identical content keep one row and record provenance. Conflicting content for the same key keeps both observations and timestamps, marks for reconciliation, and forbids last-write-wins. Observations missing a unique key are kept with source and original row position and reported as gaps; never guess pairing from name or amount. Multiple assets in the same lending account keep source details by direction, reserve, and mint; deposits and borrows do not offset.

**Limits of alignment.** The [official product catalog](https://docs.kamino.com/products) also has [Omni](https://docs.kamino.com/products/omni) and other products. The public Portfolio contract has no standalone Omni field. If the frontend shows this equity, verify its source with a reconciliation sample containing that position or add a read path. Without evidence list it as unverified scope, and never treat all seven arrays having values as proof of full frontend coverage. Borrow orders and limit swap orders must also distinguish unfilled intent from existing positions; never treat intent as current debt. If an unidentified product appears, keep safely presentable name, identifier, and gap to avoid silently dropping rows.

**Reconciliation method.** Fix a comparison table with date, network, tab, and field version. For each UI sample record expanded assets, accounts, units, field applicability, original timestamp, and expected source. Compare three groups: "present in UI, absent in CLI", "present in CLI, absent in UI", and "same row, different field". The first two require explaining grouping, version, or data range; the third first shows precision, pricing basis, and timestamp separately. Never discard verified on-chain borrows to chase UI equality. This survey reviewed public guides, official screenshots, and OpenAPI; it did not connect a real wallet or verify logged-in per-row parity.

## 3 Existing code and test baseline

Local TszKins-Mac-mini.local, project kamino-agent-plugin, main @ 0776cb6737aab43230397195c4c85c59faf21eca. Initial worktree clean, plan cover is draft, no amendments file. Original requirements at plans/20261217T1514Z-wallet-positions/requirements.md.

| Evidence | Design impact |
|---|---|
| VERSION from crates/cli/src/main.rs → crates/core/src/lib.rs | Entry only prints version. No config, RPC, position model, business state machine, or existing state to migrate |
| Cargo.toml, Cargo.lock, vendor/README.md | Only two workspace packages. KLend v1.28.1 is a reference snapshot excluded from compilation. Contracts and klend-interface each have BUSL license terms; do not copy contract source into the product, and re-check licensing and pin version before using unmodified interfaces |
| vendor/klend/libs/klend-interface/examples/user_position.rs | Derives one address from a fixed market, tag=0, id=0, and demonstrates with certificates and floats; cannot verify R4, R5 |
| src/state/mod.rs, obligation.rs, reserve.rs, common.rs, src/fraction.rs of that interface | Decoders check minimum length, identifiers, and alignment, and must also check program owner, supported layout, wallet owner, associated market, and data timestamp. pending_owner does not represent current owner |
| src/state/mod.rs tests and tests/integration/test_from_account_data.rs, test_ctoken_exchange_rate.rs of that interface | The former checks fixed size and independent hash; the latter checks test-environment accounts and round trips. Neither verifies this CLI's coverage, precision, or output |
| This run executed cargo test --workspace --locked --offline with build directory elsewhere | CLI, core, and doc tests are all 0; only a compilation baseline exists, and R1–R8 and frontend comparison are neither implemented nor passing |

## 4 Mapping positions-page fields

| UI evidence | Candidate data and decision | Acceptance gap |
|---|---|---|
| Official Earn screenshot Asset, position count, Balance, Total Earned, APY | Group by mint and keep vault detail. Show balance in underlying and USD separately, plus vault P&L and yield. Report total count only for complete groups | Accrued earnings and USD P&L including price moves must be distinguished by UI definition. Verify multi-vault weights, periods, fees, and staked shares |
| Official Multiply screenshot Position, Net value, P&L, LTV, Net APY | Obligation and asset pairs, referencing netValue, ltv, netApy, supplemental P&L per account, retaining negative earnings and zero | Verify P&L quote currency, staking-rate option, and history truncation. Missing data must not make unrealized P&L zero |
| Guide confirms Borrowing has position rows | Per account and asset keep market, deposit/borrow amounts and USD values, net value, LTV, applicable yield, and net APY | Public Positions screenshots lack this section's full header; verify column names, grouping, extra columns, and ordering item by item |
| Guide confirms Liquidity has position rows | Compose from strategy, shares, two assets, net value, strategy P&L, and yield | Also lacks full header. Verify reward inclusion, fees, and observation period |
| Extra source sections and withdraw tickets | Identity, grouping, unit, and applicable fields decided by the UI comparison table; when ungroupable list supplemental data and reason | Keep verifiable facts, do not claim a fixed UI grouping. New product or unmapped applicable field makes alignment unverified |

Each field specifies "page version, group, display name, applicability, data definition, unit, source, source timestamp, display precision, missing-value semantics, fixed sample". UI rows display by group and provide complete underlying account details. Text may wrap lines; JSON keeps structure and exact values. Validate both projections from the same data, not colors or character-level layout.

**Fields have three kinds of answer.** Known values include unit and source, definite not-applicable includes rule, unknown includes reason and affected scope. Only when the UI is proven not to define the value in that case may it be not-applicable. Negative, numeric zero, source null, and missing field must not be mixed. Percentages keep the original decimal ratio and multiply by 100 once when displaying, e.g. -0.0446 shows -4.46%. Never back-compute annualized rate into earned amount.

**Data cost.** [Portfolio original contract](https://docs.kamino.com/build/api-reference/portfolio/portfolio-source-data) provides positions and several valuations; historical P&L and some aggregates require supplemental reads. If independent lending accounts, vaults, and liquidity strategies needing supplemental reads are O, V, L, counting one P&L per lending account and one P&L plus one metrics per vault and strategy gives 1 + O + 2V + 2L HTTP reads on this reference path, plus RPC, retries, and special products. This is a planning estimate, with no latency ceiling claimed. Requests with the same key and timestamp run once; concurrency and wait limits are managed by external read tasks. Third parties can see the public address is queried, which must be disclosed in read-only purpose notes. Never send local configuration, keys, or execute any transaction on behalf of the user.

Source check
- [Per-account P&L](https://docs.kamino.com/build/api-reference/borrow/user-and-loans-data/obligation-pnl) reports status, reasons, accountingVersion, and possibly truncatedHistory. When partial or truncated, P&L must not be claimed as full-period.
- [Vault P&L](https://docs.kamino.com/build/api-reference/earn/user-data/user-vault-pnl), [vault metrics](https://docs.kamino.com/build/api-reference/earn/vault-data/vault-metrics), and [earnings docs](https://docs.kamino.com/learn/lend/earning-yield) have multiple periods and theoretical values; do not pick any one column as UI APY.
- [Liquidity P&L](https://docs.kamino.com/build/api-reference/liquidity/user-data/user-pnl) and [strategy metrics](https://docs.kamino.com/build/api-reference/liquidity/strategy-data/strategy-metrics) distinguish asset and yield sources. APR, APY, and reward APY are not interchangeable.

## 5 Responsibilities of four elements and five layers

| Four elements | Content in this case | How state advances |
|---|---|---|
| Object | Scope, verified address, binding revision, query identity, equity key, asset, observation, gap, report | Self-immutable typed data only |
| Operation | Address validation, old/new target comparison, ownership reconciliation, fixed-point arithmetic, field mapping, deduplication, completeness reduction | Private pure functions producing answers only from input, no I/O or hidden clock |
| Task | Handle bind, create query target, collect equity, supplement fields, reconcile, output. External tasks handle their own I/O | Each task holds only this run's progress, consumes operation answers and public results injected into the machine, returns coarser result |
| Actor | One Host per CLI invocation | Holds this run's identity, config revision, and immutable target; looks up table by task result to start next task. Only cross-process persistent state is local binding |

Keep the existing two Rust packages first. Recommended: core holds kernel, data, components; cli holds plugins and host; dependency remains cli → core. Each of the five layers has one verifiable responsibility; splitting into five packages is not required.

| Location | Owned and read declarations | Must not appear |
|---|---|---|
| kernel | `machine!` and `data!` forms, enumerating states, events, missing cells, duplicate targets, unreachable states from the same declaration, checking field types and visibility | Any concrete product, state set, amount rule, or network |
| data | Only cross-boundary data shapes and public result types. Identifiers, slots, times, directions, shares, and underlying units | Behavior, global singletons, external SDK types, private intermediate fields |
| components | Binding, position, field reconciliation tasks. Reads shared declarations and abstract task machines passed by Host. Holds current candidates, pending sets, and evidence | Providers, URLs, file paths, concrete plugin types, retries, timing |
| plugins | CLI input/output, local conditional writes, Portfolio data, KLend on-chain data, metrics tasks. Reads shared data and own specs | Host or other plugins' implementations, product scope decisions, overall completeness decisions |
| host | Injects task declarations by value, table-driven start/stop, passes opaque results, authorizes shared writes, uniformly provides external inputs and clock reads | Concrete accounts, rates, product branches, direct pure-operation calls, waiting/retry states |

The criterion is that changing the data supply method must preserve address verification, not missing debt, exact amounts, and frontend field meanings. So these rules belong in components. RPC offsets, external error codes, decoding, filesystem, and layout formats vary with implementation and stay in plugins. KLend-specific bit arithmetic and protocol rounding belong to private pure operations inside the read plugin, producing sourced underlying amounts and interest bases. Components decide whether usable and which field to map. A different source providing already-converted values must pass the same independent numeric tests.

## 6 Boundaries and state tables

### 6.1 Data and write authority

- Scope is determined by local config file identity and network. Binding is unbound or a single verified public key with a revision token. Files are version-identified; unknown version, corruption, or read failure must not be treated as unbound and overwritten. Config location is outside the repository, owner-only by default, with no existing config to migrate.
- All external input goes through a single construction entry. Addresses must Base58-decode to exactly 32 bytes; no curve or ownership proof required. Validate first, then display. Recommended: read via non-echoing interactive input or stdin to avoid shell history, process args, and raw parser errors. Simulated secret-key arrays, long keys, and invalid characters all return fixed reasons. Only 32 bytes cannot distinguish same-format secret seed from public key; must state explicitly to provide only a public address.
- Host exclusively holds shared-setting write authority. Binding task only returns a proposal conditional on the old revision. Store plugin re-reads version under the same cross-process lock, writes a temp file in the same directory, syncs and atomically replaces. Deletion is also revision-protected, keeping an address-free revision marker to prevent delete-then-bind conflict. Failure before commit leaves old value untouched. When replaced but confirmation unknown, re-read and verify; if unverifiable report uncertain, never falsely claim old value remains or rewrite automatically.
- QueryTarget fixes request, scope, wallet, revision, read start, and page version. Every reply binds to this request. When the source does not echo wallet, bind by request context; never claim that result was verified as owner on-chain. Config changes do not affect an in-flight query, and output no longer reads current binding.
- Observation has equity key, field, value and unit, source, read time, data time, and available slot. Gap has affected scope, reason, and next step. Report is produced once from evidence at sealing, shared by text and JSON, with no extra cache or second completeness flag.

### 6.2 Components and actor

In the tables below, if the right side of an arrow is a result, it terminates. Each row accepts only results from the currently dispatched task. Out-of-type events, late replies, and duplicate terminalization do not advance, do not write config, and leave a contract error without raw input. Terminal states have no follow-up.

| Binding task stage | Allowed answer → destination |
|---|---|
| Validate input | Reject → safe error. Valid → read binding |
| Read binding | Indeterminate → config error. View, same address, or cleared → present state. First bind or unbind bound → submit proposal. Different address → wait for confirmation |
| Wait for confirmation | Show verified full old/new addresses and network; explicit agree → submit proposal. Cancel, no response, or non-interactive unconfirmed → old value |
| Submit proposal | Return to Host, task ends. Host starts store task only after obtaining proposal; result is applied, conflict, not submitted, or uncertain |

| Query task stage | Allowed answer → destination |
|---|---|
| Get target | Unbound → prompt to bind. Read failure → config error. Has target → freeze target and start collection |
| Collect | Receive terminal results from all planned sources, including failure and unknown → map equity. No usable facts → error |
| Map equity | Keys needing supplemental reads → supplement. None → seal |
| Supplement | Each key receives terminal known, partial, unavailable, or indeterminate answer; when all finish → seal. Partial failure keeps known values |
| Seal | Completeness reduction → complete, partial, or error. No positions is only a complete zero-row display result |

Host's table only needs "input → binding task, query task, or input error report", "change proposal → conditional store task", "final report → output task", "output success or failure → end". On start failure, cancellation, or output failure release acquired resources in reverse order and do not redo committed writes. Bind and query are mutually exclusive commands. Treating the four stages of the first table and five stages of the second as simultaneously active would yield 20 all-invalid double-active combinations; keeping them separate needs only 9 local stages and no cross-command jump. This counts control stages, not data values or verified paths of the full graph.

### 6.3 What answers plugins return

External read tasks go from accepted to reading, continue internally on next page, return scope evidence on complete termination, and on interruption bring back read results and unknown scope. Cannot continue, reject, timeout, duplicate cursor, and quota exhaustion all terminate. Pagination applies only to sources that actually have it. Retry, cursor, connection, and waiting stay out of plugins. Components read only terminal classification and data; plugins never call each other. Parsing, confirmation, storage, and output likewise each accept, terminate, and fail through task declarations, with no bypass.

- Portfolio read returns product records and per-section sync evidence. Official source HTTP fields and error codes are translated at the boundary. If a target network has no trusted mapping, report unsupported, never silently switch to mainnet.
- KLend read returns account facts, reserve conversions, and unresolved items. Candidate method is a global account query by specified network, program, Obligation identifier, and owner, independent of the market list. Native getProgramAccounts assumes no pagination. Confirm provider guarantees on truncation and layout; also support an equivalent cursor source. Verify each result's actual program owner, wallet owner, market, and reserve; markets that stopped new deposits are still queried. Bad data must not count as an empty account. Extra accounts discovered on-chain must be retained and marked as source differences.
- Metrics read receives deduplicated equity keys and pricing basis, returns field facts and quality. When on-chain and frontend numbers differ in definition or timestamp, list observations and differences separately, never overwrite each other.
- Output reads one Report. Proposed fields: schemaVersion, command, binding, target, observedAt, slotRange, scopeVersion, coverage, status, groups, positions, issues. Fields typed per command; unbound must not mix in old results. JSON stdout has only one document, interactive prompts are isolated, and text and JSON share reasons and retry hints. Breaking format changes bump major version.

## 7 When can we say the query is complete

**Prove scope first, then check every record.** Per [section status docs](https://docs.kamino.com/build/developers/portfolio/response) and [OpenAPI](https://docs.kamino.com/build/api-reference/portfolio/portfolio-source-data), appliedSlot only means that section's position changes applied up to that slot; it does not guarantee price or vault exchange-rate sync. minSlot waiting may still end behind, and paused withdrawal streams may skip waiting.

1. List the expected scope and version, retaining per-section index evidence, read context, price and equity update times, errors, and coverage. HTTP success, empty array, or finishing known markets alone cannot prove completeness. indexed=false per docs means the source has no data for this wallet, but still needs sufficient scope and timestamp basis to infer definite empty. Unsupported source, missing section, unknown appliedSlot without equivalent evidence are all gaps.
2. When a target slot exists, compare the lower bound per section. Without target, record actual evidence and never invent "latest". withdrawTickets stream-held affects coverage; rate-unavailable affects quantity and dependent fields; price-unavailable affects valuation. Different slots show their own timestamp and range; if enough to decide item by item, may report complete coverage but must not claim the same snapshot. For derived values requiring simultaneous timestamps, do not compute without consistency evidence.
3. Collect the union of all attributable equity, check KLend individual accounts and frontend classification, and compare every applicable field. Known stale, association mismatch, missing required parameters, and unknown UI mapping are gaps propagated to dependent fields. Unrelated fields remain readable. Price invalid does not zero principal. Transaction expiry cannot automatically serve as UI data freshness.
4. Reduce only from evidence at the end. Usable facts means attributable valid rows or sub-scopes independently provable empty; pure errors, unsupported empty arrays, and headers alone do not count. This partial-empty-set subdivision is a proposal to pin with fixed samples.

| Coverage and required fields | Usable facts | Result and user view |
|---|---|---|
| Proven, zero rows | Proven empty set | complete, the only case that may say "no positions" |
| Proven, has positions | Yes | complete, list groups and details |
| Any required item unproven | Yes | partial, keep definite parts and mark scope, fields, reason, retry method |
| Any required item unproven | No | error, only say could not determine and prompt retry; do not report zero rows or no debt |

For example, A1 and A2 found, A3's scope interrupted: show "Found two positions in market Alpha; market Beta was not determined and may still have borrows; please retry." If all three verified but A1's earnings history truncated: "Position count verified; A1 full-period P&L not determined." Both have status partial with different gap locations.

### Fixed-point numbers and reproducible expected values

Compare vendor/klend/programs/klend/src/state/reserve.rs `total_supply`, `exchange_rate`, `checked_fraction_collateral_to_liquidity`, and state/obligation.rs `accrue_interest`, `calculate_amount_with_accrued_interest`, and lending_market/lending_operations.rs `refresh_obligation_borrows`.

- Express fixed-point ratios with S = 2^60. Net liquidity L_sf = available atoms × S + borrowed_sf − protocol_fee_sf − cumulative_referrer_fee_sf − pending_referrer_fee_sf. Normal underlying amount is floor(deposited certificate atoms × L_sf ÷ total certificate supply atoms) ÷ S ÷ 10^underlying decimals. Use position fraction conversion, avoiding integer redemption rounding down. Protocol initialization branch has a 1:1 rule that cannot fill missing reserve data. Non-zero position with unreasonable zero supply must report a separate contradiction.
- Borrow amount is floor(booked_borrow_sf × reserve cumulative factor ÷ account cumulative factor) ÷ S ÷ 10^underlying decimals. Both factors same scale, using checked wide integers. Old factor zero, regression, overflow, or different basis reports a gap. Amount only claims up to the timestamp actually reflected by the factor, never extrapolates with local time. Already-interest-accrued external amount must not be multiplied by factor again.
- Hand-calculated vector 1: reserve available 1,010,000, borrowed 250,000, three fees totaling 10,000, supply 1,000,000, deposit 800,000 certificates, 6 decimals underlying, should show 1. Vector 2: booked borrow 2,000,000 atoms, factor from 1 to 1.125, 6 decimals, should show 2.25. Vector 3: 1 atom, 9 decimals, should keep 0.000000001. Also test 1 fixed-point least unit, negative P&L, same-name different mint, missing, and true zero.
- JSON keeps exact decimal strings after protocol rounding, separating raw amount, ratio, and unit. UI abbreviations are display only; tiny non-zero must be visible and exact value retrievable. If the frontend source gives only rounded values, mark precision; never claim recovery of full on-chain precision.

## 8 Decision trade-offs and composability

| Design proposal | Alternative and cost | Acceptance evidence |
|---|---|---|
| Official Portfolio lists scope, supplement metrics per field, KLend independently checks accounts and amounts | Querying official list alone is cheap but lacks full-period P&L and independent borrow check. KLend-only would miss vaults and liquidity. Rebuilding every protocol still struggles to reproduce UI definitions | One each: frontend-only vault, on-chain-only borrow, duplicate, and inconsistency |
| Freeze identity after binding read, store submits by revision | Re-reading config every step easily attributes A's result to B. Long config locks block rebinding | Interleaved query/rebind, two concurrent writers confirming, only one commit succeeds |
| Separate underlying equity from UI grouping | Storing only UI rows omits details and cannot reconcile two accounts in the same market. Summing all sources double-counts the same position | Source reordering, duplicates, cross-category, expand/collapse do not change equity set |
| Shared contracts and task tables stay in two packages | Separate complete CLI per product easily diverges output rules. Splitting into services adds cross-process consistency cost | Replace external tasks with scripted doubles, components and report format unchanged |

Global guarantees follow from local guarantees and wiring below, still pending engineering verification.

1. Single write authority + revision comparison + immutable target + reply identity check → A is not queried as B. If store plugin lacks atomic conditional replace, this is unverified.
2. Complete enumeration evidence + per-row ownership and equity key + all-source conflict retention + monotonic gap propagation → without evidence cannot claim complete. Third-party undisclosed omission cannot be excluded by local tests; completeness claims are limited to contract-supported scopes and timestamps.
3. Unit-bearing protocol amounts + per-field source and timestamp + one report two projections → same row's text and JSON semantics match. If frontend earnings windows, fields, or weights are not aligned yet, UI equivalence is unverified.
4. CLI only assembles read-only on-chain tasks + unbound branch cannot issue queries + raw input cannot flow to logs → no signing, no sending, no sensitive input echo. Verified by external request list and output interception.

**Still to verify.** Address count and tab scope are ruled. Items to verify empirically are full headers, special product grouping, APY periods and weights, P&L definitions, per-source network and data freshness guarantees. Verify with public or authorized de-identified fixed samples. Do not delete fields, default to 7 or 30 days, or weaken R6 when unverified. If official evidence cannot provide full proof, current rules can only keep gaps. Latency, retry budget, and extra data-provider costs have no given numbers; this case adds no paid dependencies or mainnet release gates.

---

## Appendix Original product draft (retained pre-ruling version)

# Kamino Agent Plugin | Phase 1 CLI product plan

## Problem and purpose

The same wallet may have positions in multiple Kamino lending markets, and the same market may have multiple independent lending accounts (Obligations). If a user finds only one of those accounts, they may miss debt. The first version must let users check which wallet was queried, which account each deposit/borrow belongs to, and whether this query is complete.

## Users and scenarios

Users operate the CLI directly in a terminal. The examples below use fictional test data.

1. **Bind address**. The user enters a public address; the CLI shows the full address and network and states it is query-only. On the next run the binding can still be viewed or removed.
2. **Query positions**. The user runs a query without providing a market name or account number. The CLI first lists wallet, network, data timestamp, and completeness, then lists deposits/borrows by market and account.
3. **Change address**. The CLI lists old and new addresses and replaces only after explicit confirmation. A plain query never changes binding.

**Complete result example** Wallet A has three positions across two markets, two of them with borrows. Actual output must provide verifiable addresses and read time.

| Market | Account | Deposited | Borrowed |
|---|---|---|---|
| Alpha | A1 | 10 SOL | 250 USDC |
| Alpha | A2 | 500 USDC | no borrow |
| Beta | A3 | 2 SOL, 30 USDC | 0.5 SOL |

If market Beta cannot be read, the CLI shows "Only the two positions in market Alpha were found so far. Market Beta failed to read; there may be additional borrows, please retry." It must not treat two positions as the wallet total, nor net A2's deposit against A1's borrow.

## Included and excluded scope

- **This round delivers and accepts CLI only**. Agent Skill creation, installation, invocation, and integration tests are out of scope. All acceptance cases can run directly without an installed Agent or plugin.
- Binding remembers the query target. Recommended: keep one current address per local user configuration and network. Binding does not prove ownership or grant signing authority.
- Recommended: "all positions" covers all positions in KLend lending accounts directly owned by that address on the specified network that still have deposits or borrows. Identify a position by account address, not merged by token, product label, or market. Includes pure deposits, direct-hold accounts used by leveraged strategies, and unsettled positions in markets that stopped accepting new deposits.
- Excludes empty account history, idle wallet balances, indirectly held vault underlying positions, standalone liquidity positions, and rewards. Defers multi-wallet aggregation, USD valuation, borrowing power and liquidation estimates, secret key management, transaction creation, and sending.

## Priorities

| Order | What the user can do | Acceptance |
|---|---|---|
| 1 | Save, verify, rebind, and remove the query address | R1–R3 |
| 2 | Obtain cross-market, per-account deposit/borrow details at once | R4–R5 |
| 3 | Distinguish complete, partial, and failed queries from CLI output and take next steps | R6–R8 |

All three steps are required for the first version. Only when the query is confirmed to cover all relevant accounts may the CLI mark the result complete.

## Acceptance conditions

| ID | Precondition and action | Decision method |
|---|---|---|
| R1 | Bind a public Solana Base58 address A decodable to 32 bytes in an empty configuration, reopen CLI, and view it | Returns the same full address, network, and read-only purpose. Binding works even with no positions. Other configurations or networks must not automatically use A. |
| R2 | With A bound, enter the same address, wrong length, illegal characters, a simulated secret-key array, and a new address B respectively | Rebinding A creates no duplicate record. Reject invalid or sensitive input without echoing content. Cancelled rebind or write failure keeps A. B only after explicit confirmation and success. |
| R3 | Query when unbound, or remove and reopen then query | Prompts for a public address first; no position query request and no old result. Removing only clears local configuration, with no on-chain operation. |
| R4 | Use the example table, also add another wallet's account, an empty account, a duplicate A1, put A3 on the next page, and have market Beta stopped accepting new deposits | Result is exactly A1, A2, A3 once each. Changing response order or strategy labels still yields the same result. Must not query only the default market, first page, or first account. |
| R5 | Compare fixed data with different decimals, same-name different mints, tiny non-zero amounts, multiple assets, and accrued interest | Each row keeps market, account, asset mint, reserve address, direction, and amount. Deposits display in underlying asset units, borrows reflect interest at data timestamp. Verify expected values against known exchange rates and interest factors, and keep exact values as decimal strings. Must not treat certificate amount as principal or display non-zero as zero. |
| R6 | For a bound address, simulate complete no positions, complete with positions, partial account decode failure, pagination interruption, and total timeout | Only a complete zero-result may say "no positions". When usable data exists but coverage is incomplete, report partial, indicate unknown scope, and keep known details. With no usable result report error. Both prompt retry and must not infer totals or no debt. |
| R7 | Switch wallet mid-query, or simulate missing conversion data, stale data, and different market read timestamps | Result includes actual address, network, read time, and available data slot or range. A's result must not be attributed to B. Missing required data or known staleness marks affected values and incomplete reason without filling zero. Different timestamps must not claim the same snapshot. |
| R8 | With the same initial configuration and test data, run bind, complete query, partial query, failed query, and unbind in CLI text and JSON modes respectively | Binding state, address, completeness, account set, and deposit/borrow amounts match in both outputs, retaining gap warnings or failure reasons. JSON parses independently and includes format version. No keys, signing, or sending at any point. |

## Limits and verification

Acceptance uses local fixed account data, simulated RPC, and fault injection. Pre-list expected account sets and amounts and verify results independently. If the data source cannot prove it covered all relevant accounts, even if all known markets queried successfully, coverage must still be reported unknown. Complete empty set and source failure returning an empty list must be tested separately.

Local binding configuration must not enter version control. The tool must not write simulated sensitive input into configuration, output, or logs. Real mainnet latency, provider rate limits, and display differences from the official UI are post-launch observations only, not release gates.

## Open product trade-offs

1. **Single default address vs multi-wallet aliases**. Recommend starting with a single default address so each query has an explicit target. If users switch wallets often, aliases, list, and named queries can be added without overwriting the original address.
2. **KLend direct positions vs all Kamino products**. Recommend the former first so debt omission can be verified per account. Presenting Vault, liquidity, and other indirect positions requires separate ownership and double-counting elimination rules.

---

## 9 2026-12-18 measured gaps: scope confirmation, five-layer ownership, and revised design (round 2)

Baseline: main `bf23589` (PR #18–#22 merged), clean worktree, measured wallet `Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r`. The 2026-12-18 measurement confirmed the following nine gaps; wording revisions are recorded entry-by-entry in `amendments.md` (A1–A5, append-only), and this section records their architecture ownership and boundaries. This section adds no transactions, signing, secret keys, rewards, or Omni coverage, and does not change P0-before-P1-P2 ordering.

### 9.1 Measured gaps and existing implementation ownership

| Gap | Measured symptom/root cause | Owning layer and files | Design treatment |
| --- | --- | --- | --- |
| P0-1 Portfolio endpoint | `PortfolioConfig::default` was `https://api.kamino.finance/v1/portfolio`; `Reader::section_url` built `/mainnet-beta/<wallet>/positions?section=<section>`, issuing 8 GETs for 8 sections, all HTTP 404 → missing_section. `--portfolio-url` only changed base; wrong path remained. | Plugin layer: `crates/plugins/portfolio/src/{reader.rs,wire.rs,task.rs}`; host only passes base URL (`crates/host/cli/src/host/{mod.rs,tasks.rs}`). | Default base becomes `https://api.kamino.finance`; real endpoint `GET /portfolio/{wallet}` returns all sections at once (amendments A2). URL built by portfolio plugin; host does not assemble paths. |
| P0-2 Portfolio wire shape | Current parser assumes `sections` is an array, records have `kind/type`, `records` wrapper, cursor pagination; real response `sections` is a key→status object map, positions are top-level `lending`…`withdrawTickets` arrays, record fields are `obligation/market/tag/netValue/ltv/deposits/borrows...` (multiply/leverage also `depositMint/borrowMint`, earn/privateCredit are vault shares, staking is farm/mint/amount/value, withdrawTickets is ticket/reserve/tokenMint/vault/product/collateralAmount/amount/netValue/apy/invalid/createdOn). | Plugin layer: `portfolio/src/{wire.rs,json.rs,reader.rs,task.rs}`; data layer: shared `Observation`/`SectionEvidence` shapes; fixtures at `fixtures/positions/contracts/`. | Rewrite wire parser and section evidence mapping from real responses; remove pagination/cursor/max_pages assumptions, Portfolio task becomes single request → translate → terminate (amendments A2). Real response fixtures drive offline contract tests; unknown top-level product keys remain supplemental gaps. |
| P0-3 Default RPC | Without `--rpc-url`/`KAMINO_RPC_URL`, `HostKlendSource::endpoint` returned `StopReason::Unsupported`, KLend zero requests; adding `https://api.mainnet-beta.solana.com` found 2 obligations and passed owner/market/layout validation. | Host layer: `crates/host/cli/src/host/mod.rs` (`HostConfig::standard`), `src/main.rs`, host tests and README. | mainnet-beta default public RPC `https://api.mainnet-beta.solana.com`; flag > env > default; devnet/testnet still zero-request Unsupported (amendments A3). KLend plugin does not know endpoints. |
| P0-4 Deposit conversion timing | `process_obligation` in `klend/src/read.rs` required `obligation_slot == reserve_slot` for deposits, reporting `StaleData` otherwise and setting `borrowing.deposit_quantity` Missing(Stale). Two unchanged accounts (obligation slots 477622556/471859185) with newer reserve slot (~483052381) all had deposit quantity missing. | Plugin layer: `crates/plugins/klend/src/read.rs` (`process_obligation`, deposit conversion decision) and klend tests/fixtures; wording in amendments A1. | Deposit uses query-time reserve exchange rate: `reserve_slot >= obligation_slot` converts; only older reserve/missing slot/load failure/market mismatch is a gap; observation slot/time uses reserve exchange-rate timestamp, account evidence retains obligation slot. Borrow chronological rule unchanged (A1). |
| P1-5 Metrics no default source and empty query plan | `MetricsConfig::default` base is `None`; Metrics source returns Unsupported with no request; `HostConfig::standard().query_plan.required_metrics_fields` empty so query never dispatches CollectMetrics; current metrics URL paths are old stubs (`/borrow/user-and-loans-data/obligation-pnl`, etc.) returning 404 from real API. | Plugin layer: `crates/plugins/metrics/src/{http_source.rs,lib.rs,task.rs}` and fixtures; component layer: `crates/components/positions-query/src/query/session.rs` (`QueryPlan` field requirements and dispatch); data layer: `ObservationPeriod`; host layer: `HostConfig`/`RealTaskRunner`/`main.rs`. | Metrics base defaults to `https://api.kamino.finance`; five endpoint classes use official OpenAPI real paths and real-response parsers; standard `QueryPlan` gives required fields and per-field pricing by equity key class (add `ObservationPeriod::Current` for snapshot APY); non-applicable keys not dispatched and not gaps due to NotProvided (A3, A4). |
| P1-6 Grouping, USD valuation, LTV, APY projection and KLend dedup/conflict | With Portfolio working, real rows must project into eight groups and fields; current CLI groups empty under wrong wire shape; same obligation hit by KLend (`EquityKind::Lending`) and Portfolio Multiply/Leverage/Lending would list two records because `PositionKey.kind` differs; identical values from two sources also keep duplicate observations. | Plugin layer: `portfolio/src/wire.rs` field translation, `terminal/src/render.rs` projection; component layer: `position-reconcile/src/reconcile/{mod.rs,session.rs}`, `positions-query/src/query/{session.rs,seal.rs}`; data layer: `contracts/positions/field-catalog.json` and `Observation` provenance/`ObservationPeriod`; fixtures and acceptance tests. | Map real fields to catalog: USD/LTV/APY/leverage from Portfolio, on-chain token quantities from KLend, line aligned by mint/reserve/direction; merge same obligation across kinds into one record (Portfolio classification priority) retaining conflicts; same key+line+field with identical semantic value/unit merge into one and record sources, different values keep two rows side by side as conflict. Catalog fields proven by measurements/official docs move to verified and page_version bumps per versions.json; unverified fields stay pending (A5). |
| P1-7 Real contract tests and mainnet smoke | All existing portfolio/metrics/host tests use scripted doubles and synthetic `records` fixtures; URL 404, JSON shape mismatch, and disconnected stubs went undetected. | Plugin and host tests, `fixtures/positions/contracts/`; add opt-in `tests/mainnet_smoke.rs`. | Record real 2026-12-18 responses as contract fixtures (source URL, capture time, HTTP status in manifest); offline replay tests assert real paths, shape, field values, and no URL 404; add `#[ignore]` opt-in mainnet smoke (env gate; not in CI, not a release gate). |
| P2-8 bind text output | `render.rs::status_summary` ignored `CommandKind`; bind/view/unbind all printed `Status: complete` and `Result: complete — no positions found in the verified scope.` | Plugin layer: `crates/plugins/terminal/src/render.rs` and render tests; report state model unchanged. | `status_summary` branches by `report.command` and binding state: Bind/Rebind reports bind result, ViewBinding reports current binding, Unbind reports cleared, Query uses position wording; text/JSON share the same report, JSON schema unchanged. |
| P2-9 README | README did not explain the three endpoint flags, `KAMINO_*` env, defaults, or mainnet-only. | Docs: `README.md` (may assist with host usage string). | Add flags/env/defaults/override precedence/mainnet-only/no silent switch/smoke usage, matching program defaults item by item. |

### 9.2 Revised five-layer boundaries and shared declarations

| Layer | Retained/new declarations and responsibilities | Must not appear |
| --- | --- | --- |
| kernel | Unchanged; existing `machine!`/`data!` still handle state tables and boundary shapes | Concrete endpoints, field names, product branches |
| data | Add `ObservationPeriod::Current` (snapshot ratio period); `Observation` adds serializable source set (primary source plus same-value corroborating `SourceRef`s for dedup with provenance; conflicts still keep two rows); `contracts/positions/*` updates proven field unit/source/verification and page_version (A5). Other shapes reused. | Behavior, HTTP details, URL assembly, completeness decisions |
| components | `positions-query`: `QueryPlan` expresses standard query plan as "key class → required metrics fields and each field's PricingBasis"; query session selects and dispatches by key, avoiding dispatch to inapplicable keys; `position-reconcile`: merge same obligation across kinds, merge same-value provenance, retain conflicts and group count; `positions-query/seal`: reduce from real section evidence, `indexed:false` with appliedSlot/evidence complete can prove empty; `wallet-binding` unchanged. | Endpoint/path, HTTP, plugin types, retries and clock, `p0-*` strings |
| plugins | `portfolio`: single `GET /portfolio/{wallet}`, real wire parser (sections map, top-level 8 arrays, errors/timestamps/section evidence), eight record→catalog field mappings and observation key/line, remove pagination states and cursor; `klend`: deposit query-time reserve rate and slot ordering (borrow rules unchanged); `metrics`: default base, five real endpoints and real response parser, per-field period/quality/missing value, cache by URL+read_at; `terminal`: text summary typed by command; `store`/`rpc` unchanged (rpc plugin remains generic). Plugins never name each other or depend on host. | Other plugins/host types, overall completeness decisions, query plan, product grouping decisions |
| host | `HostConfig::standard`: three mainnet default bases, flag/env overrides, query plan with standard metrics requirements; `RealTaskRunner` injects real HTTP/RPC ports by value only; non-mainnet zero requests; existing out-of-table timeout/retry/backoff unchanged; `main.rs` usage/parsing aligned with README. | Business rules, wire field parsing, URL path assembly, waiting/retry in state machines |

**No new crates, no change to plugin external schema concepts, and no pushing new field parsing into host.**

### 9.3 Three key data flows (revised)

1. **Portfolio**: Host gives `PortfolioReadRequest(target, sections)` → portfolio task builds one `GET {base}/portfolio/{wallet}` from frozen target and configured base → parses top-level `sections` map and eight arrays → per section produces `SectionEvidence` (indexed/appliedSlot/time/errors/stream-held) and per record `Observation` (real field mapping) → single HTTP success/failure reduces to terminal class. Old pagination/cursor states no longer exist; missing section key/errors/non-2xx HTTP/shape mismatch are gaps.
2. **KLend deposit**: scan gets obligation (last_update_slot, owner, market, deposits/borrows) → `get_account` per reserve gets reserve (slot, market, mint decimals, liquidity/supply) → deposit converts with `certificate_atoms × L_sf / supply` given `reserve_slot >= obligation_slot` (no longer equality); observation.slot/data_time uses reserve timestamp, account evidence retains obligation slot. Borrow still converts chronologically by cumulative factor.
3. **Metrics / projection**: query session `FieldRequirement` (key class → fields + period/currency) dispatches to metrics → metrics queries real endpoints (`/v2/kamino-market/.../pnl`, `/kvaults/...`, `/v2/strategies/.../pnl`, `/strategies/.../metrics`) and maps fields/quality/period from real responses → observations join dataset → reconcile merges same obligation across sources, dedups same-value provenance, lists differing-value conflicts → seal produces one Report → terminal projects text/JSON by command.

### 9.4 Local guarantees and composability (new acceptance)

1. **Endpoint correctness**: Portfolio and Metrics URLs, HTTP methods, query parameters are produced by plugin pure functions; offline contract fixtures lock path/shape with real responses; host tests assert no old stub paths (`/v1/portfolio`, `/borrow/user-and-loans-data/obligation-pnl`, `/earn/vault-data/vault-metrics`, etc.) are called.
2. **Deposit timing**: deposit conversion depends only on `reserve_slot >= obligation_slot`, reserve verified owner/market, and exact fixed-point formula; different slots are not stale, and local time is not extrapolated; test data for the same obligation at two slots has fixed hand-calculated answers.
3. **Fields and periods**: real response field→catalog field id/unit/quality/period has a mapping table; `UnknownPeriod`, `pending`, `null`, `absent`, `unavailable`, `truncatedHistory`, `notApplicable` are each retained, periods never defaulted, zeros never filled; standard query plan required fields and pricing per key class are test-enumerable and not dispatched to inapplicable keys.
4. **Dedup and conflicts**: same obligation across sources (KLend Lending + Portfolio Multiply/Leverage/Lending) yields only one PositionRecord; same key+line+field merges only when value/unit match and retains source set, different values always keep two Observations and a ConflictingObservation/Issue, never last-write-wins.
5. **Output and command semantics**: bind/view/rebind/unbind text summary only describes binding, never positions/no positions wording; text and JSON share one Report; JSON schema remains parseable and versioned.
6. **Offline reproducibility**: all default CI tests are network-free, independent of local time or real credentials; mainnet smoke is ignore/opt-in observation, not a release gate.

### 9.5 Explicitly unchanged boundaries

- R1–R8 read-only, binding freeze, three-way completeness (complete/partial/error), exact decimals, no zero fill, no signing, no sending are unchanged.
- Only mainnet-beta supported; devnet/testnet never silently switch to mainnet.
- Two Rust packages keep the five-layer directory structure (kernel/data/components/plugins/host); existing plugin public boundaries (task state machines, session/handle, input/output types) are not bypassed directly by host.
- Real mainnet latency, provider rate limits, logged-in row-by-row parity, Omni and unmapped products remain to observe/verify and are not claimed fully covered by passing contract tests.
