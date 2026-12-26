# task-contract

`kamino-agent-component-task-contract` only declares component-layer shared abstract tasks, write authority, and result classification types; it contains no runtime judgement helpers. It depends on `kernel` and `data` and is shared by components crates such as binding/query/reconcile.

## Entries and contracts

- `src/contracts.rs` defines task descriptors, write authority, and result-related declarations.
- This crate has no scanable function branches (tool output `branches: 0`); the external contract is the type declarations themselves, constrained by each component crate's compile_fail doctests and boundary tests.

<!-- study:begin -->

## Branches

| id | branch | behaviour (observable) | trigger (citation) | site | example | notes |
| --- | --- | --- | --- | --- | --- | --- |

## Selection paths

<!-- no scanned branches in this unit -->

<!-- branch-map: {"version":1,"mode":"5b86b8c144ffe749e7b87c3b","ignored":[],"rows":{}} -->
<!-- generated: 3cbaca444ece0ea7c6f96d0691fc12ff3de83b0b @ 2026-12-26 -->
<!-- study:end -->
