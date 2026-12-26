---
plan_id: 20261217T1514Z-wallet-positions
title: CLI wallet address binding and Kamino lending position queries
stage: approved
requirements_owner: Director of Product Planning
architecture_owner: Director of Architecture Design
implementation_owner: Director of Software Development
created_at: 2026-12-17T15:14:04Z
updated_at: 2026-12-18T15:30:46Z
supersedes: null
---

# CLI wallet address binding and Kamino lending position queries

On 2026-12-17 the chairman approved this architecture. Each local configuration keeps one default public address per network, and rebinding requires confirmation. The CLI query covers all positions and applicable fields from Kamino Portfolio → Positions, and retains per-account deposit/borrow details, data timestamps, and completeness warnings. This round delivers only the read-only CLI, without Agent Skills or transaction operations.

- [Product requirements and acceptance cases](requirements.md) retains the original draft and R1–R8. The draft's address count, direct-position limits, and deferral of USD valuation are updated per the chairman's rulings in Section 1 of the [architecture design](architecture.md). USD valuation, earnings, and P&L applicable to the positions page are included.
- [Engineering tasks and acceptance mapping](tasks.md) covers R1–R8 and additional ruling P. After T1 completes and verifies shared contracts, T2–T8 may run in parallel, and T9 assembles and runs joint acceptance. The second round T10–T16 maps to the 2026-12-18 mainnet measurement gaps and PR1–PR7 splits, in the lower half of the file.
- [Amendments](amendments.md) (append-only) records the wording revisions A1–A5 after the 2026-12-18 measurement gaps (deposit conversion timing, real Portfolio endpoint and wire shape, default mainnet endpoints, real Metrics endpoints and standard query plan, field verification state and contract fixtures).

The approved scope is the architecture plan. The complete table headers for Borrowing and Liquidity, special product grouping, and earnings calculation periods still need verification; unverified items must be listed during acceptance.
