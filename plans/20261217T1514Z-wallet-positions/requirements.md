# Kamino Agent Plugin | Phase 1 CLI product plan

## Problem and purpose

The same wallet may have positions in multiple Kamino lending markets, and the same market may have multiple independent lending accounts (Obligations). If a user finds only one of those accounts, they may miss debt. The first version must let users check which wallet was queried, which account each deposit/borrow belongs to, and whether this query is complete.

## Users and scenarios

Users operate the CLI directly in a terminal. The examples below use fictional test data.

1. **Bind address**. The user enters a public address; the CLI shows the full address and network and explains it is query-only. On the next run the binding can still be viewed or removed.
2. **Query positions**. The user runs a query without providing a market name or account number. The CLI first lists wallet, network, data timestamp, and completeness, then lists deposits/borrows by market and account.
3. **Change address**. The CLI shows old and new addresses and replaces only after explicit confirmation. A plain query never changes binding.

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
- Recommended: "all positions" covers all positions in KLend lending accounts directly owned by that address on the specified network that still have deposits or borrows. Identify a position by account address, not merged by token, product label, or market. Includes pure deposits, direct-hold accounts used by leveraged strategies, and unsettled positions in markets that have stopped accepting new deposits.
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
