# Engineering tasks

T1 first completes shared declarations and the new crate skeleton and pushes the shared base; T2 and T3 may run in parallel; T4 depends on T1–T3; T5 depends on T4 (both touch host files, proceed in order).

## T1 Shared declarations and RPC plugin skeleton

- Requirements: decisions 2, 3, 4, 6, 7
- Contract: yes
- Contract outputs: the types, ports, and task declarations below, plus root manifest dependencies
- Depends on: none
- Files: root `Cargo.toml`, `Cargo.lock`, `crates/data/shared/**`, `crates/components/task-contract/**`, `crates/plugins/klend/**` (only change source port declarations and make existing tests compile), `crates/plugins/rpc/**` (new crate: declarations and skeleton)
- Content:
  - `data/shared`: `ChainAccount { address: AccountId, owner: AccountId, data: Vec<u8>, slot: Option<Slot> }`, `AccountFilter { offset: u64, value: Vec<u8> }`.
  - `klend`: `KlendAccountSource` switches to `AccountScanQuery { program_id: AccountId, filters: Vec<AccountFilter>, cursor: Option<String> }`; each `ScanPage` terminal state carries `context_slot: Option<Slot>`; `get_account` returns `ChainAccount`; update scripted doubles and existing tests so the full suite passes (KLend filter construction is left to T3; T1 only needs compilation and usable contracts).
  - `task-contract`: add `TaskKind::CallRpc`.
  - `plugins/rpc`: declare `rpc_exchange_flow` (`machine!`, including all terminal result classes except timeout), `RpcTransport` (POST url+body → status+body or Timeout/ConnectionFailed), `RpcCallRequest`, `RpcQuery`, `RpcCallOutcome`, result classes, and public-surface compile_fail tests; implementation may be a skeleton, but declarations and types must be importable.
  - Root `Cargo.toml`: add a blocking HTTP client (with TLS) workspace dependency (choose one of `ureq` or `reqwest` blocking, decided and locked in this task) and include the new crate.
- Done when: new declarations can be imported from outside the crate; `compile_fail` verifies internals do not leak; all existing tests pass.
- Verify: `cargo fmt --all -- --check && cargo check --workspace --locked && cargo clippy --workspace --all-targets --locked -- -D warnings && cargo test --workspace --locked`

## T2 RPC exchange plugin

- Requirements: decisions 2, 3, 4, 7
- Contract: no
- Contract inputs: T1's `rpc_exchange_flow`, `RpcTransport`, `RpcCallRequest`, `ChainAccount`
- Depends on: T1
- Files: `crates/plugins/rpc/**`
- Content: implement JSON-RPC 2.0 encoding/parsing, base64 account decoding, context slot extraction, mapping HTTP status/JSON-RPC errors/provider truncation/rate limits to `StopReason` (`LimitReached`, `Interrupted` corresponding to `PaginationInterrupted`, `Timeout`, `Rejected`, `SourceFailed`, `Unsupported`), cursor and duplicate-cursor classification, and task state machine progression. Pure functions must not read the clock, retry, or wait.
- Done when: pure function exhaustiveness, capture replay, fault injection (timeout, 429, JSON-RPC error, truncation, bad base64, missing slot), contract tests, and bounded exhaustive checks all pass.
- Verify: `cargo test --locked -p kamino-agent-plugin-rpc`

## T3 KLend account queries and empty-set evidence

- Requirements: decisions 2, 3, 6
- Contract: no
- Contract inputs: T1's source ports, `AccountFilter`, `ChainAccount`
- Depends on: T1
- Files: `crates/plugins/klend/**`
- Content: build owner memcmp filter queries using layout private offset 64 and wallet address (cursor passed to next page); a successful complete zero-result with context slot leaves evidence in the slot range (proven empty set); truncation, timeout, failure, or missing slot produces a gap; keep existing decoding, arithmetic, and reconciliation. Update tests and fixtures.
- Done when: filter query content, slot evidence, empty-set vs failure distinction all have hand-written expected-value tests.
- Verify: `cargo test --locked -p kamino-agent-plugin-klend`

## T4 Host real assembly, mainnet config, and scheduling

- Requirements: decisions 1, 5, 6, 7
- Contract: no
- Contract inputs: all declarations from T1–T3
- Depends on: T1, T2, T3
- Files: `crates/host/cli/**`
- Content: real HTTP client implements the RPC transport port; Host adapter hands RPC answers by value to KLend source declarations; host config maps only mainnet-beta endpoints (configurable via env/args), other networks report unsupported and never silently switch to mainnet; Host runner executes bounded timeout, retry, and backoff outside the state table, re-dispatches tasks, and reports the final result class; `main.rs` assembles real sources and retains the offline runner for tests; add Host order, value passing, retry, and unsupported-network tests plus capture-replay end-to-end tests (no network).
- Done when: state machines have no waiting/retry states; retry count and order, reverse-order lifecycle, and value passing are verified by scripted doubles; networks other than mainnet are unsupported.
- Verify: `cargo test --locked -p kamino-agent-host`

## T5 Portfolio API and metrics real HTTP sources

- Requirements: decisions 1, 6, 7
- Contract: no
- Contract inputs: T4's HTTP client and host assembly
- Depends on: T4
- Files: `crates/plugins/portfolio/**`, `crates/plugins/metrics/**`, `crates/host/cli/**`
- Content: connect the seven Portfolio API sections plus withdraw tickets, and supplemental metrics HTTP endpoints, to real HTTP transport (expressed via injected ports); support mainnet only and report unsupported for other networks; test with capture replay and fault injection without network; update README.
- Done when: both plugins and host assembly tests pass, offline replay covers success, partial, error, and unsupported network.
- Verify: `cargo test --locked -p kamino-agent-plugin-portfolio -p kamino-agent-plugin-metrics -p kamino-agent-host && cargo fmt --all -- --check && cargo clippy --workspace --all-targets --locked -- -D warnings && cargo test --workspace --locked`

## Verification depth

Each task re-runs its own Verify and workspace gates on the integration tree; all time and network are replaced in tests by controllable clocks, scripted doubles, and captured data, with no network in tests.
