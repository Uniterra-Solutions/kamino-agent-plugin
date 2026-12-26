---
plan_id: 20261218T1359Z-live-rpc-portfolio
title: Real RPC and Portfolio API read sources
stage: approved
requirements_owner: Director of Product Planning
architecture_owner: Director of Architecture Design
implementation_owner: Director of Software Development
created_at: 2026-12-18T13:59:00Z
updated_at: 2026-12-18T13:59:00Z
supersedes: null
---

# Real RPC and Portfolio API read sources

On 2026-12-18 the chairman approved this design and ruled on seven points: connect both RPC and Portfolio API to real sources; enumerate KLend with standard `getProgramAccounts` + owner memcmp filters and require the provider to guarantee complete filtered responses; an empty result means no positions; split out a generic RPC plugin; timeout, retry, and backoff are owned by Host and stay outside business state machines; only mainnet is supported and other networks report unsupported without ever switching to mainnet; HTTP client dependencies may be added and tests stay fully offline.

Continues the R1–R8 and P criteria of [20261217T1514Z-wallet-positions](../20261217T1514Z-wallet-positions/README.md); this plan does not change component business rules and only replaces offline sources with real sources.

- [Design summary and decision basis](architecture.md)
- [Requirements and boundaries](requirements.md)
- [Engineering tasks T1–T5](tasks.md)
