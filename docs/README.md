# Documentation index

Start here for Uniclaviger documentation. All public guides are in English.

## Getting started

- [Getting started](getting-started.md): prerequisites, build and install, PATH/version checks, first read-only queries, first simulate-only write commands.
- [Root README](../README.md): project overview, features, security summary, and quick start.

## Agent plugin and skills

- [Agent plugin and skills](agent-plugin.md): Agent Plugins 1.0.0 package layout, twelve skills (six Kamino/signer and six bridge skills) and their boundaries, native installation for pi, opencode, muse, dsh, workbuddy, orca, Claude Code/Codex marketplaces, skills-only installer, and validation.

## CLI reference

- [CLI reference](cli.md): complete `uniclaviger` reference, global options, binding and read-only commands, the four position-management commands, the bridge commands, confirmation/execution flow, `tx-output/v2` and `bridge-output/v1`, error codes, signer summary, and manual smoke tests.
- [Cross-chain bridge](bridge.md): Circle CCTP V2 native-USDC bridge between Ethereum Mainnet, Arbitrum One, and Solana mainnet-beta: routes, quote/prepare/approve/burn/status/resume/reattest/receive, endpoint policy, `bridge-output/v1`, previews/records, dual-slot signer and ephemeral event-account rules, excluded features, and honest limits.
- [Output migration](position-output-migration.md): `tx-preview/v1`/`tx-output/v1` to `tx-output/v2`, nullable early-refusal fields, `missingReasons`, delivery failure, and exit codes.

## Security

- [Security policy](../SECURITY.md): supported versions, private vulnerability reporting, scope, and security limitations.
- [Security model](security.md): simulate-first default, explicit confirmation flow, signer boundary, privacy, and honest verification limits.

## Signer

- [Signing boundary and Signer Host](signing/README.md): architecture boundary, dual-slot Solana/EVM signer, ephemeral event-account capability, document guide, and mainnet limits.
- [Key generation and OpenSSL PKCS#8 format](signing/key-generation.md): generating encrypted Ed25519 (Solana slot) and secp256k1 (EVM slot) keys and their public identities.
- [Signer Host operation](signing/signer-host.md): `serve`, `unlock`, `lock`, `status`, v1/v2 protocol, per-slot unlock state, event-account capability, socket permissions, optional macOS Keychain unlock helper, and cache lifecycle.
- [Security limits and verification](signing/limits.md): zeroization, mlock/core dumps, residual memory risks, and OS-level verification methods.

## Architecture

- [Architecture](architecture.md): five-layer 24-crate map, dependency and visibility rules, contract boundary, task state machine model, knowledge-base links, and plugin/skills layout.

## Development

- [Development guide](development.md): toolchain, formatter/Clippy/check/test/doc checks, plugin validation, installer checks, documentation/link checks, knowledge-base updates, and PR flow.
- [Contributing](../CONTRIBUTING.md): development setup, required checks, documentation rules, and pull request expectations.
- [Code of Conduct](../CODE_OF_CONDUCT.md).

## Technical reference

- [Scope oracle pricing and verified-market execution](position-scope.md): supported Scope shapes, same-batch Clock freshness, `SimulationOnly`, the single verified existing-position allowlist, no-usable-confirmation output, and synthetic replay boundary.
- [Stale refresh and Farm V2 sync](position-stale-farm.md): explicit stale refresh safety conditions, automatic delegated collateral Farm V2 sync, and offline acceptance boundary.
- [Position output migration](position-output-migration.md): output contract changes and legacy script migration steps.
- [Bridge output](bridge.md#output-contract-bridge-outputv1): `bridge-output/v1` fields, null reasons, submitted state, exit codes, and relationship to `tx-output/v2`.

## Design history

- [Plans index](../plans/README.md): historical requirements, architecture, task, amendment, and acceptance records. These are design records, not current user instructions.

## Knowledge base

- [Knowledge-base guide](knowledge-base-index.md): shortest guide to the repository knowledge base.
- [Root AGENTS.md](../AGENTS.md): project overview, 24-crate index, contracts, bridge/position limits, and evidence paths.
- Per-crate `AGENTS.md` files under `crates/<layer>/<crate>/AGENTS.md`: branch tables, citations, and selection diagrams.
