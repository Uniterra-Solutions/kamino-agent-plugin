# Architecture

This repository is a Rust 2024 workspace split into **24 crates** across five layers of responsibility, laid out as `crates/<layer>/<crate>`: `kernel`, `data`, `components`, `plugins`, and `host`. The `host` layer provides two independent binaries, `uniclaviger` (CLI Host) and `uniclaviger-signer` (independent Signer Host). The repository is also an Agent Plugins 1.0.0 skills package whose twelve skills guide agents to call the local CLI binaries.

## Layers and dependency direction

Dependencies point only inward; layer boundaries are enforced by Cargo package boundaries, `compile_fail` doctests, and source-scan/allowlist tests.

- **kernel** (1 crate): no dependencies. Contains the `machine!`/`data!` declaration macros and form validation only; no business nouns or state sets.
- **data** (1 crate): depends on `kernel`. Cross-boundary data shapes, contracts, frozen v2 position shapes and errors, oracle/signer protocol data, and checked construction; no judgement methods.
- **components** (5 crates): depend on `kernel`, `data`, and the shared declaration crate `task-contract`. Each capability exposes its own task state machine, does no I/O, and never names plugins or host.
- **plugins** (14 crates): depend on `kernel`, `data` (and shared declarations). Each encapsulates external I/O boundaries or domain rules plus task state machines. Plugins do not depend on each other, and none depends on host or on a component implementation crate (only the shared declaration crate `task-contract`). `openssl-signer` is used only by Signer Host; `scope` depends only on `kernel` and `data`. `cctp`, `evm`, and `solana-cctp` are independent bridge plugins; `evm` holds Ethereum Mainnet and Arbitrum One as two immutable, non-interchangeable profiles inside one crate, not two crates.
- **host** (2 crates): the only assembly layer. It injects the clock, I/O, store, signer, and transport adapters and coordinates through public task contracts. `uniclaviger-signer` does not depend on the CLI Host.

## The 24 crates

| Layer | Crate (package) | Responsibility |
| --- | --- | --- |
| kernel | [`crates/kernel/form`](../crates/kernel/form) (`uniclaviger-kernel`) | `machine!`/`data!` declarations and `validate_machine*`/`validate_data` form checks; compile-time form validation |
| data | [`crates/data/shared`](../crates/data/shared) (`uniclaviger-data`) | `shapes`/`contracts`/`positions` (v1)/`write` (v1)/`position` (v2 frozen shapes and errors, `tx-output/v2`)/`bridge` (frozen CCTP bridge routes/amounts/quotes/records/previews/reports, `bridge-output/v1`)/`oracle`/`signer` (v1 + v2 dual-slot/event-account protocol data) pure data and embedded contract loading |
| components | [`crates/components/task-contract`](../crates/components/task-contract) | Shared abstract task declarations, write authority (including separate bridge record and bridge preview authorities), signer/broadcast capability declarations, and result-classification types only (no runtime judgement helpers) |
| components | [`crates/components/bridge-transfer`](../crates/components/bridge-transfer) | Bridge route/amount/quote policy gates, per-step digest/preview binding, simulation/execution state machines, attestation status/resume planning, and durable step sessions (no I/O, clock, or plugin names) |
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
| plugins | [`crates/plugins/cctp`](../crates/plugins/cctp) | CCTP V2 constants/route/domain allowlist, burn-message binding, public Iris attestation/fee queries, and Standard/Fast quote/mode results |
| plugins | [`crates/plugins/evm`](../crates/plugins/evm) | Ethereum Mainnet and Arbitrum One immutable profiles, EVM RPC endpoint policy, native-USDC/allowance checks, nonce/gas bounds, calldata, EIP-1559 encoding/decoding, receipts/events |
| plugins | [`crates/plugins/solana-cctp`](../crates/plugins/solana-cctp) | Solana CCTP V2 program/account layout, native-USDC ATA checks, message/event extraction, burn/receive instruction planning, fee/rent checks, legacy message encoding, local Ed25519 verification over frozen bytes |
| plugins | [`crates/plugins/signer-client`](../crates/plugins/signer-client) | Unix sign socket client (`GetIdentity`/`SignMessage` v1 and versioned v2 slot/EVM/event-account requests) and protocol data; no keys, passphrase, OpenSSL, or control protocol |
| plugins | [`crates/plugins/openssl-signer`](../crates/plugins/openssl-signer) | OpenSSL EVP encrypted PKCS#8 Ed25519 (Solana slot) and secp256k1 EVM ECDSA decryption/signing/verification, ephemeral event-account key generation/signing, key-file permissions, and passphrase zeroization; used only by Signer Host |
| plugins | [`crates/plugins/store`](../crates/plugins/store) | Local config read-only lookup, cross-process lock/CAS conditional write, v2 position preview records, and separate `bridge-transfers/v1` durable record and `bridge-previews/v1` immutable preview namespaces/tasks |
| plugins | [`crates/plugins/terminal`](../crates/plugins/terminal) | Position and bridge argv parsing/refusal matrix and endpoint policy, `tx-output/v2`/`bridge-output/v1`/`cli-output/v1` projection, exit codes, and sensitive-output scan |
| host | [`crates/host/cli`](../crates/host/cli) (`uniclaviger-host`) | Host actor, sole external clock entry, exclusive shared-setting/bridge-record/bridge-preview write authority, resource lifecycle, plugin assembly adapters, and `uniclaviger` CLI including bridge orchestration |
| host | [`crates/host/signer`](../crates/host/signer) (`uniclaviger-host-signer`) | Independent `uniclaviger-signer` (`serve`/`unlock`/`lock`/`status`), separated sign/control sockets, v1/v2 protocol with independent Solana and EVM key slots, persistent-keyless ephemeral event-account capability, cached unlock state machine, and audit; does not depend on CLI Host |

The `vendor/klend` snapshot is excluded from the workspace and build; see [vendor/README.md](../vendor/README.md) for source, license, and verification notes.

## Contract boundary and visibility

The external contract of components and plugins consists only of their declared task state machines (`State`/`Event`/`SPEC`/`step`), task session/handle types, and their input, answer, and result classification types. Other reader, decode, wire, HTTP, JSON, fixed-layout, render, input, and pure judgement helpers are crate-private implementation details and are reachable only through the task machines. `compile_fail` doctests verify internal modules cannot be imported from outside the crate, and dependency-free source-scan/allowlist tests in each crate's `tests/` reject visibility or boundary regressions.

## Task state-machine model

- State machines are declared with the repository's `machine!` form DSL (`initial`/`states`/`terminal`/`events`/`open`/`transitions`) and the cross-boundary data shapes with `data!`. Form validation rejects missing cells, unreachable states, duplicate cells, type mismatches, and out-of-bounds field visibility.
- Only the task state machine decides transitions; host and plugins exchange typed inputs, answers, and result classifications through public task contracts rather than duplicating decisions.
- Component contracts include `binding_flow`, `query_flow`, `position_confirmation_flow`, `position_policy_flow`, `position_execution_flow`, `write_intent_flow`, `write_execution_flow`, and bridge `bridge_policy_flow`/`bridge_step_simulation_flow`/`bridge_step_execution_flow`/`bridge_attestation_flow`. Plugin contracts include `rpc_exchange_flow`, `scope_decode_flow`, `portfolio_flow`, `metrics_flow`, `solana_compile_flow`, `tx_submit_flow`, `store_write_flow`, `terminal_task`/`write_confirmation_flow`, and bridge `cctp_quote_flow`/`cctp_message_flow`/`iris_attestation_flow`/`evm_rpc_flow`/`solana_cctp_flow`.
- Complete legal state-machine transitions are defined by each crate's `src/task.rs` / `*_task.rs` source and `machine!` declaration. The knowledge-base scanner does not expand this custom DSL (`machine_tables: 0`), so branch tables list observable branches in functions and never fabricate transition rows.

## Position model and execution boundaries

- Frozen v2 position shapes (`PositionRequest`, `PositionAction`, `PositionSnapshot`, `PositionPlan`, `SimulationReceipt`, `PositionReport`, `PositionError`) live in `uniclaviger-data::position`. `PositionTask` is the official decision gate; the old bare plan entry rejects restricted inputs.
- Confirmation digest domain is `kamino-write-confirmation/v2` (SHA-256 of canonical payload); preview TTL is fixed at 300000 ms, `now >= expiresAt` expires, and clock regression is rejected. Previews are stored at `position-previews/v2/<digest>.json` with a cross-process lock and CAS one-time claim.
- `tx-output/v2` projects both text and JSON from one sealed report; `cli-output/v1` remains the read-only binding/query output.
- Signing is isolated in the independent `uniclaviger-signer` process. `uniclaviger` connects only to the local Unix sign socket for `GetIdentity`/`SignMessage` (v1 or versioned v2) and does not link OpenSSL or read key files/passphrases. Signer Host owns encrypted key files, decryption, independent Solana Ed25519 and EVM ECDSA slots, the unlocked caches, control socket, ephemeral Solana event-account capability, and audit.

## Cross-chain bridge boundaries

- Pure frozen bridge data lives in `uniclaviger-data::bridge`: approved four-route/native-USDC allowlist, checked amounts/fees, CCTP burn message/Iris attestation, simulation receipts, durable transfer record, immutable preview/current-pointer types, frozen signed bytes, errors/unknowns, and `bridge-output/v1` report. Signer v2 protocol data lives in `uniclaviger-data::signer` with explicit scheme/chain/slot/capability/expected-identity bindings and the event-account capability shapes.
- `uniclaviger-component-bridge-transfer` owns only pure policy/digest/status/write-step state machines. `task-contract` declares two separate host-exclusive bridge store authorities (`HostExclusiveBridgeRecordWrite` for `BridgeRecordTask`, `HostExclusiveBridgePreviewWrite` for `BridgePreviewTask`) plus reused exact-sign and broadcast authority classes for bridge signer/event-account/submit tasks.
- `cctp`, `evm`, and `solana-cctp` plugins do not depend on each other or on host; each exposes only its declared tasks and boundary types. `evm` keeps Ethereum Mainnet and Arbitrum One as immutable profiles; `solana-cctp` does not alter `solana-tx`'s KLend-only enum/allowlist/compile path and delivers chain-neutral frozen signed bytes to `tx-submit`.
- Bridge endpoints resolve only by network-specific flag > env > public default (`--ethereum-rpc-url`/`UNICLAVIGER_ETHEREUM_RPC_URL`, `--arbitrum-rpc-url`/`UNICLAVIGER_ARBITRUM_RPC_URL`, `--iris-url`/`UNICLAVIGER_IRIS_URL`), first non-blank invalid rejects without fallback, and Solana `--rpc-url`/`UNICLAVIGER_RPC_URL` settings never resolve EVM or Iris endpoints.
- `terminal` exposes the independent `bridge-output/v1` projection/exit-code contract (never `tx-output/v2`, which remains for the four position commands only); `store` has separate `bridge-transfers/v1` durable record and `bridge-previews/v1` immutable preview namespaces; the CLI Host is the only writer and orchestrator and never reads keys or calls the control socket.
- All Iris HTTP GETs share one CCTP request constructor with explicit `User-Agent: uniclaviger/<version>` and `Accept: application/json`; the production Host transport applies those headers and preserves status/content-type. HTTP non-2xx, HTML/non-JSON, JSON-shape mismatch, and transport failures are distinct fail-closed outcomes mapped into bounded additively extended `bridge-output/v1` diagnostics (`iris_http_error`, `iris_non_json_response`, `iris_shape_mismatch`, `iris_transport_error`) without changing the fixed four-field error contract. Real read-only Iris captures and a recorded mainnet read-only status document live under `fixtures/iris-http/` with offline SHA-256/provenance validation and Host/CCTP replay tests. EVM submit/simulation failures preserve bounded RPC code/message/data and HTTP status in the same additive diagnostics object; the EVM plugin exposes a bounded `EvmErrorDetail` on `EvmOutcome`, the Host maps signed-after-submit definite rejections to `submit_rejected`/stage `submit` with category-specific diagnostics, and EVM fee planning uses base-fee plus priority headroom. Real read-only Arbitrum fee/state/error captures plus a labelled synthetic submit-rejection vector live under `fixtures/rpc/evm-bridge-submit/` with `scripts/validate_evm_submit_fixtures.py`. Real read-only Arbitrum approve/burn receipts and Iris pending capture plus de-identified record fixtures live under `fixtures/rpc/evm-bridge-reconcile/` with `scripts/validate_evm_reconcile_fixtures.py`; EVM submit-unknown records retain their known local transaction identity (including top-level `burnTx` for the burn step), and the Host reconciles persisted `burn_unknown`/`approve_unknown` steps from per-step transaction identities over the read-only receipt path before attestation/status reporting.
- The position and bridge CLI entries share one execute-only `--signer-socket` extraction/resolution module (`crates/host/cli/src/signer_socket.rs`): flag > environment in execute mode, syntactic validation whenever the flag is present, and no environment resolution or signer construction in simulate/read-only modes. For Solana or EVM source messages whose source event carries placeholder zero nonce/finality fields, the Host binds the canonical attested message/proof to the event template and record facts and records `attestedMessageId` as an additive last-known fact; component/store validation, receive prepare/compile/digest/preview, status/resume/reattest, and transfer-id/source-tx lookup all use that effective canonical message identity and raw attested message while preserving the immutable durable top-level message identity and never reburning or re-signing.

## Agent plugin and skills layout

The plugin layout coexists with the Rust workspace and does not change Cargo builds:

- `plugin.json`: canonical Agent Plugins 1.0.0 manifest; skills are discovered from `skills/<name>/SKILL.md`.
- `package.json`: pi agent package manifest (`pi.skills: ["./skills"]`).
- `.claude-plugin/` and `.agents/plugins/`: Claude Code and Codex marketplace manifests.
- `.muse-plugin/plugin.json`: Muse native plugin manifest listing all twelve skills (six Kamino/signer and six bridge skills).
- `.codebuddy-plugin/`: WorkBuddy Code / CodeBuddy Code plugin and marketplace manifests.
- `skills/`: `uniclaviger-install` (plus `install.sh` and `install-skills.sh`), `uniclaviger-account-binding`, `uniclaviger-portfolio`, `uniclaviger-collateral`, `uniclaviger-debt`, `uniclaviger-signer`, and the six bridge skills `uniclaviger-bridge-{precheck,approve,burn,status,resume,receive}`.
- Orca uses the shared agent skills directory `~/.agents/skills` (`install-skills.sh --agent orca`); no `orca-plugin.json` is shipped because Orca's native plugin format currently reserves `skills`.

Skills only guide agents to call the local binaries; there is no MCP server, no hooks, and no key handling. See [docs/agent-plugin.md](agent-plugin.md) for runtime installation details and [docs/cli.md](cli.md) for command semantics.

## Knowledge base links

- [Knowledge-base guide](knowledge-base-index.md): shortest entry to the project knowledge base.
- [Root AGENTS.md](../AGENTS.md): project overview, 24-crate index, key contracts, CLI operations, bridge/signing boundaries, verification/evidence paths, and known limits.
- Each crate's `AGENTS.md` (for example [`crates/host/cli/AGENTS.md`](../crates/host/cli/AGENTS.md), [`crates/plugins/klend/AGENTS.md`](../crates/plugins/klend/AGENTS.md), [`crates/host/signer/AGENTS.md`](../crates/host/signer/AGENTS.md)): branch tables, citations, and selection diagrams. New bridge crates' generated branch tables remain pending knowledge-base refresh in this change; see root `AGENTS.md` for the exact stale list.
- Design history and acceptance records: [plans/README.md](../plans/README.md) and the plan directories under `plans/`.
