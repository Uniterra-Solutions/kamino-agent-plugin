# Architecture

This repository is a Rust 2024 workspace split into **20 crates** across five layers of responsibility, laid out as `crates/<layer>/<crate>`: `kernel`, `data`, `components`, `plugins`, and `host`. The `host` layer provides two independent binaries, `uniclaviger` (CLI Host) and `uniclaviger-signer` (independent Signer Host). The repository is also an Agent Plugins 1.0.0 skills package whose skills guide agents to call the local CLI binaries.

## Layers and dependency direction

Dependencies point only inward; layer boundaries are enforced by Cargo package boundaries, `compile_fail` doctests, and source-scan/allowlist tests.

- **kernel** (1 crate): no dependencies. Contains the `machine!`/`data!` declaration macros and form validation only; no business nouns or state sets.
- **data** (1 crate): depends on `kernel`. Cross-boundary data shapes, contracts, frozen v2 position shapes and errors, oracle/signer protocol data, and checked construction; no judgement methods.
- **components** (5 crates): depend on `kernel`, `data`, and the shared declaration crate `task-contract`. Each capability exposes its own task state machine, does no I/O, and never names plugins or host.
- **plugins** (11 crates): depend on `kernel`, `data` (and shared declarations). Each encapsulates external I/O boundaries or domain rules plus task state machines. Plugins do not depend on each other, and none depends on host or on a component implementation crate (only the shared declaration crate `task-contract`). `openssl-signer` is used only by Signer Host; `scope` depends only on `kernel` and `data`.
- **host** (2 crates): the only assembly layer. It injects the clock, I/O, store, signer, and transport adapters and coordinates through public task contracts. `uniclaviger-signer` does not depend on the CLI Host.

## The 20 crates

| Layer | Crate (package) | Responsibility |
| --- | --- | --- |
| kernel | [`crates/kernel/form`](../crates/kernel/form) (`uniclaviger-kernel`) | `machine!`/`data!` declarations and `validate_machine*`/`validate_data` form checks; compile-time form validation |
| data | [`crates/data/shared`](../crates/data/shared) (`uniclaviger-data`) | `shapes`/`contracts`/`positions` (v1)/`write` (v1)/`position` (v2 frozen shapes and errors, `tx-output/v2`)/`oracle`/`signer` pure data and embedded contract loading |
| components | [`crates/components/task-contract`](../crates/components/task-contract) | Shared abstract task declarations, write authority, and result-classification types only (no runtime judgement helpers) |
| components | [`crates/components/wallet-binding`](../crates/components/wallet-binding) | Address validation, binding decisions, and `BindingTask` state machine |
| components | [`crates/components/positions-query`](../crates/components/positions-query) | Query task state machine, coverage reduction, report sealing, and query task |
| components | [`crates/components/position-reconcile`](../crates/components/position-reconcile) | Position ownership, deduplication, conflicts, field catalog mapping, and reconciliation task state machine |
| components | [`crates/components/write-transaction`](../crates/components/write-transaction) | Write-intent validation, confirmation digest binding, TTL/policy bounds, and single-sign/no-resign/terminal execution state machines (also the v1 task) |
| plugins | [`crates/plugins/portfolio`](../crates/plugins/portfolio) | Portfolio single `GET /portfolio/{wallet}` eight-section response parse, translate, and gaps |
| plugins | [`crates/plugins/klend`](../crates/plugins/klend) | KLend account scan/decode and arithmetic, four-operation transaction planning, stale refresh and Farm V2 sync, simulation evidence and receipts |
| plugins | [`crates/plugins/metrics`](../crates/plugins/metrics) | Metrics five-endpoint supplemental reads, source quality, catalog unit, and missing reasons |
| plugins | [`crates/plugins/scope`](../crates/plugins/scope) | Scope OraclePrices single-entry decode, checked price facts, and `SimulationOnly` support; depends only on kernel and data |
| plugins | [`crates/plugins/rpc`](../crates/plugins/rpc) | Generic JSON-RPC exchange, URL/timeout/error classification, single-endpoint account scan and single-batch reads |
| plugins | [`crates/plugins/solana-tx`](../crates/plugins/solana-tx) | v0/ALT compilation, 1,232-byte limit, message digest, signature assembly, and strict verification |
| plugins | [`crates/plugins/tx-submit`](../crates/plugins/tx-submit) | Blockhash/fee/rent/balance/simulate/send (bounded same-bytes resend)/status calls and classification |
| plugins | [`crates/plugins/signer-client`](../crates/plugins/signer-client) | Unix sign socket client (`GetIdentity`/`SignMessage`) and protocol data; no keys, passphrase, OpenSSL, or control protocol |
| plugins | [`crates/plugins/openssl-signer`](../crates/plugins/openssl-signer) | OpenSSL EVP Ed25519 encrypted PKCS#8 decryption/signing/verification, key-file permissions, and passphrase zeroization; used only by Signer Host |
| plugins | [`crates/plugins/store`](../crates/plugins/store) | Local config read-only lookup, cross-process lock/CAS conditional write, and v2 preview record storage |
| plugins | [`crates/plugins/terminal`](../crates/plugins/terminal) | Position-management argv parsing and refusal matrix, `tx-output/v2`/`cli-output/v1` projection, exit codes, and sensitive-output scan |
| host | [`crates/host/cli`](../crates/host/cli) (`uniclaviger-host`) | Host actor, sole external clock entry, exclusive shared-setting write authority, resource lifecycle, plugin assembly adapters, and `uniclaviger` CLI |
| host | [`crates/host/signer`](../crates/host/signer) (`uniclaviger-host-signer`) | Independent `uniclaviger-signer` (`serve`/`unlock`/`lock`/`status`), separated sign/control sockets, cached unlock state machine, and audit; does not depend on CLI Host |

The `vendor/klend` snapshot is excluded from the workspace and build; see [vendor/README.md](../vendor/README.md) for source, license, and verification notes.

## Contract boundary and visibility

The external contract of components and plugins consists only of their declared task state machines (`State`/`Event`/`SPEC`/`step`), task session/handle types, and their input, answer, and result classification types. Other reader, decode, wire, HTTP, JSON, fixed-layout, render, input, and pure judgement helpers are crate-private implementation details and are reachable only through the task machines. `compile_fail` doctests verify internal modules cannot be imported from outside the crate, and dependency-free source-scan/allowlist tests in each crate's `tests/` reject visibility or boundary regressions.

## Task state-machine model

- State machines are declared with the repository's `machine!` form DSL (`initial`/`states`/`terminal`/`events`/`open`/`transitions`) and the cross-boundary data shapes with `data!`. Form validation rejects missing cells, unreachable states, duplicate cells, type mismatches, and out-of-bounds field visibility.
- Only the task state machine decides transitions; host and plugins exchange typed inputs, answers, and result classifications through public task contracts rather than duplicating decisions.
- Component contracts include `binding_flow`, `query_flow`, `position_confirmation_flow`, `position_policy_flow`, `position_execution_flow`, `write_intent_flow`, and `write_execution_flow`. Plugin contracts include `rpc_exchange_flow`, `scope_decode_flow`, `portfolio_flow`, `metrics_flow`, `solana_compile_flow`, `tx_submit_flow`, `store_write_flow`, and `terminal_task`/`write_confirmation_flow`.
- Complete legal state-machine transitions are defined by each crate's `src/task.rs` / `*_task.rs` source and `machine!` declaration. The knowledge-base scanner does not expand this custom DSL (`machine_tables: 0`), so branch tables list observable branches in functions and never fabricate transition rows.

## Position model and execution boundaries

- Frozen v2 position shapes (`PositionRequest`, `PositionAction`, `PositionSnapshot`, `PositionPlan`, `SimulationReceipt`, `PositionReport`, `PositionError`) live in `uniclaviger-data::position`. `PositionTask` is the official decision gate; the old bare plan entry rejects restricted inputs.
- Confirmation digest domain is `kamino-write-confirmation/v2` (SHA-256 of canonical payload); preview TTL is fixed at 300000 ms, `now >= expiresAt` expires, and clock regression is rejected. Previews are stored at `position-previews/v2/<digest>.json` with a cross-process lock and CAS one-time claim.
- `tx-output/v2` projects both text and JSON from one sealed report; `cli-output/v1` remains the read-only binding/query output.
- Signing is isolated in the independent `uniclaviger-signer` process. `uniclaviger` connects only to the local Unix sign socket for `GetIdentity`/`SignMessage` and does not link OpenSSL or read key files/passphrases. Signer Host owns the encrypted key file, decryption, unlocked cache, control socket, and audit.

## Agent plugin and skills layout

The plugin layout coexists with the Rust workspace and does not change Cargo builds:

- `plugin.json`: canonical Agent Plugins 1.0.0 manifest; skills are discovered from `skills/<name>/SKILL.md`.
- `package.json`: pi agent package manifest (`pi.skills: ["./skills"]`).
- `.claude-plugin/` and `.agents/plugins/`: Claude Code and Codex marketplace manifests.
- `.muse-plugin/plugin.json`: Muse native plugin manifest listing all six skills.
- `.codebuddy-plugin/`: WorkBuddy Code / CodeBuddy Code plugin and marketplace manifests.
- `skills/`: `uniclaviger-install` (plus `install.sh` and `install-skills.sh`), `uniclaviger-account-binding`, `uniclaviger-portfolio`, `uniclaviger-collateral`, `uniclaviger-debt`, and `uniclaviger-signer`.
- Orca uses the shared agent skills directory `~/.agents/skills` (`install-skills.sh --agent orca`); no `orca-plugin.json` is shipped because Orca's native plugin format currently reserves `skills`.

Skills only guide agents to call the local binaries; there is no MCP server, no hooks, and no key handling. See [docs/agent-plugin.md](agent-plugin.md) for runtime installation details and [docs/cli.md](cli.md) for command semantics.

## Knowledge base links

- [Knowledge-base guide](knowledge-base-index.md): shortest entry to the project knowledge base.
- [Root AGENTS.md](../AGENTS.md): project overview, 20-crate index, key contracts, CLI operations, signing boundary, verification/evidence paths, and known limits.
- Each crate's `AGENTS.md` (for example [`crates/host/cli/AGENTS.md`](../crates/host/cli/AGENTS.md), [`crates/plugins/klend/AGENTS.md`](../crates/plugins/klend/AGENTS.md), [`crates/host/signer/AGENTS.md`](../crates/host/signer/AGENTS.md)): branch tables, citations, and rendered selection diagrams. All 20 workspace members have one; `components/task-contract` is a declaration crate with no branches.
- Design history and acceptance records: [plans/README.md](../plans/README.md) and the plan directories under `plans/`.
