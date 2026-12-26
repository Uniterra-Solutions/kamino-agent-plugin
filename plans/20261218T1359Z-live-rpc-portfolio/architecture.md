# Design summary

## Four elements

| Four elements | Content | State |
| --- | --- | --- |
| Object | Endpoint settings, account filter queries (program id, filters, cursor), raw on-chain accounts, HTTP requests and responses | Pure data |
| Operation | Private pure functions: build JSON-RPC requests, error code/truncation mapping, base64 decoding, extract context slot, cursor classification, Portfolio field mapping | Stateless |
| Task | RPC exchange task (new plugin), KLend/Portfolio/metrics read tasks (injected source swapped) | Holds only this run's progress; timeout/retry does not enter task or Host state table |
| Actor | Host: configuration, single clock, scheduling timeout/retry, assembly, reverse-order release | Advances per existing `machine!` table; scheduling outside the table |

## Five layers

| Layer | Content | Must not appear |
| --- | --- | --- |
| kernel | Unchanged | Business nouns, state sets |
| data | New pure data shapes: `ChainAccount { address, owner, data, slot }`, `AccountFilter { offset, value }`; the rest reused | Behavior, HTTP client types, URLs |
| components | Unchanged; empty and complete (with slot) = proven empty set; failure or truncation must not become empty | RPC, method, offset, port, endpoint, retry |
| plugins | New `plugin-rpc`: generic JSON-RPC exchange task (`rpc_exchange_flow`) + injected transport port `RpcTransport`; `klend` plugin keeps layout offset 64 and filter construction, decoding, arithmetic; `portfolio`, `metrics` use their injected transport ports; plugins never name each other | Host or other plugin implementations, completeness decisions, scheduling state |
| host | Mainnet-only endpoint config, real HTTP client assembly, Host runner timeout/retry/backoff outside the table, converting RPC answers by value into KLend source declarations, reverse-order lifecycle | Business rules, layout offsets, waiting/retry in state machines, silent mainnet switching |

## Shared declarations

- `data/shared`: `ChainAccount`, `AccountFilter`.
- `plugins/klend`: source query changes to `AccountScanQuery { program_id, filters, cursor }` with `owner` filtering (the klend plugin builds the filter with a private offset); each `ScanPage` terminal state carries `context_slot: Option<Slot>`; `get_account` returns `ChainAccount` with slot.
- `plugins/rpc`: task input `RpcCallRequest` (url, `RpcQuery`); `RpcQuery::ProgramAccounts { program_id, filters, data_slice, cursor }`, `RpcQuery::AccountInfo { address }`; answer `RpcCallOutcome { result_class, context_slot, accounts, next_cursor, stop_reason }`.
- `task-contract`: `TaskKind::CallRpc` (read-only).
- Root `Cargo.toml`: add the chosen blocking HTTP client (with TLS) and new crate paths; only T1 modifies the root manifest and lockfile.

## Decisions

- Only a filtered scan that is "successful, complete, with context slot" is an empty set; node errors, rate limits, truncation, and missing slot are gaps and never become empty.
- Timeout, retry, and backoff are executed by Host scheduling parameters which re-dispatch tasks and do not enter any state machine.
- Network config maps only mainnet-beta; devnet/testnet report `Unsupported`.
- The real HTTP client is provided by Host behind an injected port; tests use scripted doubles, capture replay, and fault injection.
