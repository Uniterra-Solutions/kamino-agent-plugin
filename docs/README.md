# Documentation index

Start here for Kamino Agent Plugin documentation. All public guides are in English.

## Getting started

- [Getting started](getting-started.md): prerequisites, build and install, PATH/version checks, first read-only queries, first simulate-only write commands.
- [Root README](../README.md): project overview, features, security summary, and quick start.

## Agent plugin and skills

- [Agent plugin and skills](agent-plugin.md): Agent Plugins 1.0.0 package layout, six skills and their boundaries, native installation for pi, opencode, muse, dsh, workbuddy, orca, Claude Code/Codex marketplaces, skills-only installer, and validation.

## CLI reference

- [CLI reference](cli.md): complete `kamino-agent` reference, global options, binding and read-only commands, the four position-management commands, confirmation/execution flow, `tx-output/v2`, error codes, signer summary, and manual smoke tests.
- [Output migration](position-output-migration.md): `tx-preview/v1`/`tx-output/v1` to `tx-output/v2`, nullable early-refusal fields, `missingReasons`, delivery failure, and exit codes.

## Security

- [Security policy](../SECURITY.md): supported versions, private vulnerability reporting, scope, and security limitations.
- [Security model](security.md): simulate-first default, explicit confirmation flow, signer boundary, privacy, and honest verification limits.

## Signer

- [Signing boundary and Signer Host](signing/README.md): architecture boundary, document guide, and mainnet limits.
- [Key generation and OpenSSL PKCS#8 format](signing/key-generation.md): generating an encrypted Ed25519 key and public key.
- [Signer Host operation](signing/signer-host.md): `serve`, `unlock`, `lock`, `status`, protocol, socket permissions, optional macOS Keychain unlock helper, and cache lifecycle.
- [Security limits and verification](signing/limits.md): zeroization, mlock/core dumps, residual memory risks, and OS-level verification methods.

## Architecture

- [Architecture](architecture.md): five-layer 20-crate map, dependency and visibility rules, contract boundary, task state machine model, knowledge-base links, and plugin/skills layout.

## Development

- [Development guide](development.md): toolchain, formatter/Clippy/check/test/doc checks, plugin validation, installer checks, documentation/link checks, knowledge-base updates, and PR flow.
- [Contributing](../CONTRIBUTING.md): development setup, required checks, documentation rules, and pull request expectations.
- [Code of Conduct](../CODE_OF_CONDUCT.md).

## Technical reference

- [Scope oracle pricing and verified-market execution](position-scope.md): supported Scope shapes, same-batch Clock freshness, `SimulationOnly`, the single verified existing-position allowlist, no-usable-confirmation output, and synthetic replay boundary.
- [Stale refresh and Farm V2 sync](position-stale-farm.md): explicit stale refresh safety conditions, automatic delegated collateral Farm V2 sync, and offline acceptance boundary.
- [Position output migration](position-output-migration.md): output contract changes and legacy script migration steps.

## Design history

- [Plans index](../plans/README.md): historical requirements, architecture, task, amendment, and acceptance records. These are design records, not current user instructions.

## Knowledge base

- [Knowledge-base guide](knowledge-base-index.md): shortest guide to the repository knowledge base.
- [Root AGENTS.md](../AGENTS.md): project overview, 20-crate index, contracts, limits, and evidence paths.
- Per-crate `AGENTS.md` files under `crates/<layer>/<crate>/AGENTS.md`: branch tables, citations, and selection diagrams.
