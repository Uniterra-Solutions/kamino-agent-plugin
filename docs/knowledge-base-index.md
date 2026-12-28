# Project knowledge base guide (item 310)

The complete index is in the project root [`AGENTS.md`](../AGENTS.md): it contains the five-layer 20-crate architecture map, dependency direction, key contracts and task state machine entries, CLI operations and simulation-only/Scope/stale-Farm limits, signing boundary, verification and T29–T48 evidence paths, plus known limits and documentation sync state. Every workspace member's `AGENTS.md` contains the branch table and rendered mermaid selection diagrams maintained by the `manage-repo-knowledge-base` script; the root `AGENTS.md` does not repeat any member's branch table.

This file is only the shortest guide and does not repeat `plans/`:

| What to look for | Entry |
| --- | --- |
| Project overview, 20-crate index, contracts, limits, evidence | [`../AGENTS.md`](../AGENTS.md) |
| Product requirements R1–R19, architecture §1–§15, tasks T01–T48, amendments, acceptance §1–§9 | [`../plans/20261225T1140Z-position-management/`](../plans/20261225T1140Z-position-management/README.md) |
| CLI syntax, read-only and write commands, `tx-output/v2`, smoke | [`cli.md`](cli.md), [`../README.md`](../README.md) |
| Scope pricing and simulation-only limits / T29–T39 evidence | [`position-scope.md`](position-scope.md) |
| Stale refresh and Farm V2 sync (T40–T48) | [`position-stale-farm.md`](position-stale-farm.md) |
| Output migration v1→v2, nullable/missingReasons, exit codes | [`position-output-migration.md`](position-output-migration.md) |
| Security model and honest limitations | [`security.md`](security.md), [`../SECURITY.md`](../SECURITY.md) |
| Signing boundary and Signer Host limits | [`signing/README.md`](signing/README.md), [`signing/signer-host.md`](signing/signer-host.md), [`signing/limits.md`](signing/limits.md), [`signing/key-generation.md`](signing/key-generation.md) |
| Architecture, development, and doc index | [`architecture.md`](architecture.md), [`development.md`](development.md), [`README.md`](README.md) |
| Per-crate branch tables and selection diagrams | `crates/<layer>/<crate>/AGENTS.md` (all 20 members) |
| Offline fixtures / T29, T40, T37, T47 partitions | `fixtures/rpc/position-scope-mainnet/`, `fixtures/rpc/position-farm-mainnet/`, `fixtures/klend/position/scope/{cli,farm-cli}/manifest.json` |

## Knowledge base state and known limits

- All 20 workspace members have `AGENTS.md` (total 1,774 retained branch rows; `components/task-contract` is a declaration crate with no branches). `vendor/` is an excluded snapshot and does not get member tables.
- This repository's `machine!` DSL is not in the scanner's built-in expansion grammar (`machine_tables: 0`); legal state-machine transitions are defined by each crate's `src/task.rs`/`*_task.rs` source, and tables never fabricate transition rows.
- `docs/security.md`, `docs/cli.md`, `docs/position-scope.md`, and `docs/position-stale-farm.md` are synced with `plans/20261225T1140Z-position-management/acceptance.md` §9 T48: mainnet **unsigned simulation** succeeded (withdraw 1000 / deposit 100 succeeded; `deposit 1000` → `InsufficientAmount`, `repay 1000` → `NoDebt`, `borrow 1000` → `NetValueRemainingTooSmall`; exit0 simulated / exit1 complete report, zero signer/send/status/preview, exactly one simulate, Farm readback passed), **real signing/sending/on-chain inclusion unproven**; T47 synthetic scripts are still marked `synthetic: true`.
- Outside the single verified existing-position Scope market/reserve allowlist (Btu8835 market + 5rvXF reserve), explicit mainnet execution is available only for non-Scope plans through the reviewed production CLI entry point; all other Scope or stale/Farm restricted plans are always `SimulationOnly` (no preview written, no digest/expiresAt, re-planning with an old valid confirmation yields `ExecutionDisabled` with zero effect). The verified allowlist changes only the usage ceiling for its reviewed TWAP-disabled spot shape and stale-only refresh without Farm sync; digest/TTL/signer/preview/limits gates are unchanged. Mainnet signing/sending/on-chain inclusion remains unverified. Successful mainnet unsigned simulation is not verified real sending. Default and `--simulate-only` for all four commands only simulate, do not open a signer, and do not send.
