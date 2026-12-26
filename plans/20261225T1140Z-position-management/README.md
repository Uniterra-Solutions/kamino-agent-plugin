---
plan_id: 20261225T1140Z-position-management
title: KLend position-management operations (collateral deposit/withdraw, repay/borrow) and default simulation
stage: approved
requirements_owner: Director of Product Planning
architecture_owner: Director of Architecture Design
implementation_owner: Director of Software Development
created_at: 2026-12-25T11:40:00Z
updated_at: 2026-12-26T13:44:10Z
supersedes: null
---

# KLend position-management operations (collateral deposit/withdraw, repay/borrow) and default simulation

The chairman asked to add basic position-management operations (collateral deposit/withdraw, debt repay/extra borrow) to `kamino-agent-plugin`, including simulate-only mode, default transaction simulation, default public RPC, small task breakdown with incremental CLI implementation, and coordinator-led testing.

- [Product requirements and acceptance R1–R16](requirements.md): keep `deposit-collateral`, `withdraw-collateral`; add `repay`, `borrow`; modes and RPC contracts; pending D1–D4 (coordinator provisionally adopts recommendations, chairman finalizes on approval).
- [Architecture design](architecture.md): current contradiction (P0 no-send vs actual sendable path), five-layer contracts, KLend repay/borrow instructions and arithmetic evidence, default simulation and cross-process re-validation of --execute --confirm-digest, send tracking, tx-output/v2 migration, fail-closed list, and R↔T↔file mapping.
- [Engineering tasks T01–T20 and incremental CLI acceptance C0–C4](tasks.md): contracts first T01–T05, T06–T16 in parallel, T17 five commits incrementally open deposit/withdraw/repay/borrow simulation, T18 confirmation/sign/send, T19 docs, T20 coordinator independent acceptance.
- [Scope pricing and simulation-only supplement (architecture §9–§14)](architecture.md): add Scope plugin decode task machine, real single-batch read, Scope all-position simulation-only restriction; public mainnet read-only capture evidence and corrected vectors; R1–R16 retained, stale/Farm old checks not removed.
- [Engineering tasks T29–T38](tasks.md): T29 evidence, T30 contracts, T31 Q batch, T32 Scope new plugin decode task machine, T33 K price, T34 C/U simulation-only report, T35 H wiring, T36 K all-position refresh four operations, T37 offline replay, T38 coordinator acceptance.
- [Engineering tasks T29–T39](tasks.md): Scope new plugin decode task machine, real single-batch read, simulation-only, real SPL Mint layout fix; coordinator completed T38 acceptance in acceptance §8 (offline all green, releasable fail-closed, real mainnet successful simulation unproven).
- [Stale/Farm supplement (R17–R19, architecture §15, tasks T40–T48)](tasks.md): chairman approved extending existing-position Scope simulation-only: refresh explicit stale obligation and single-segment Scope reserves, existing delegated collateral Farm V2 sync, first version no Init/debt farm; mainnet threshold original withdraw 1000 or separate deposit 100 (small amount) success unlocks knowledge base.
- [T48 coordinator acceptance (acceptance §9)](acceptance.md): R1–R19 all pass; mainnet unsigned simulation succeeded: original withdraw-collateral 1000 collateral and separate deposit-collateral 100 liquidity; other original cases InsufficientAmount/NoDebt/NetValueRemainingTooSmall; real sign/send unproven; item 310 knowledge base unlocked.
- [Amendment log](amendments.md): append-only.
