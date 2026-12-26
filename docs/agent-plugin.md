# Agent Plugin

This repository is both the Rust workspace for `kamino-agent` / `kamino-signer` and an Agent Plugins 1.0.0 + Agent Skills plugin package. Copyright (c) 2026 Uniterra Solutions; the repository is licensed under the MIT License. Agents can load the skills directly from the repository; the plugin does not add an MCP server or hooks and only guides agents to call the local CLI binaries.

## Layout

| Path | Purpose |
| --- | --- |
| `plugin.json` | Canonical Agent Plugins 1.0.0 manifest (`$schema` `https://agent-plugins.org/schemas/1.0.0/plugin.schema.json`, name `kamino-agent-plugin`). Skills are discovered from `skills/<name>/SKILL.md` one directory deep; the manifest does not declare custom skill paths. |
| `skills/<name>/SKILL.md` | English Agent Skill, with flat YAML frontmatter using the standard fields `name`, `description`, and optional `license`, `compatibility`, `metadata`, `allowed-tools`. The `name` matches the directory. |
| `skills/kamino-agent-install/scripts/install.sh` | Installer script referenced by `kamino-agent-install`: checks Rust 2024 support, runs `cargo build --locked --release --bin kamino-agent --bin kamino-signer`, and installs into `~/.local/bin` without overwriting unconfirmed files. |
| `.claude-plugin/plugin.json` | Claude Code compatible manifest with matching name, version, description, author, license, homepage, repository, and keywords. |
| `.claude-plugin/marketplace.json` | Single-plugin marketplace index with `source: "./"` pointing at the repository root. |
| `.agents/plugins/marketplace.json` | Codex-compatible marketplace index with `source.path: "./"`, installation/authentication policy, and category. |
| `docs/agent-plugin.md` | This document. |

The plugin files coexist with the Cargo workspace (`Cargo.toml`, `Cargo.lock`, `crates/`, `fixtures/`, `vendor/`); no Rust crate, build path, or test is modified by the plugin layout. The repository is licensed under the MIT License (`LICENSE`); the root `plugin.json`, `.claude-plugin/plugin.json`, and every `skills/<name>/SKILL.md` frontmatter declare `license: MIT`. The copyright notice is `Copyright (c) 2026 Uniterra Solutions`.

## Skills and boundaries

| Skill | Covers | Does not cover |
| --- | --- | --- |
| `kamino-agent-install` | `git clone` / update, Rust 2024 prerequisite check, locked release build of `kamino-agent` and `kamino-signer`, install to `~/.local/bin` without unconfirmed overwrite, PATH guidance, version/help verification, failure handling. | Account operations, signer key handling, `cargo install` (workspace has `publish = false`), publishing the plugin. |
| `kamino-account-binding` | Local read-only binding via `bind`, `view`/`show`, `unbind`/`clear`; `--config`/`--network` scope isolation; default `default`/`mainnet-beta`; binding file location; rebind confirmation; `--wallet` override on write commands without changing binding. | Portfolio queries, transactions, signer identity, ownership proof. |
| `kamino-portfolio` | Read-only `query`/`positions` over the bound wallet; Portfolio/KLend/Metrics coverage; `--json` `cli-output/v1`; endpoint precedence; PnL/metrics gaps and conflict issues. | Binding changes, simulation, signing, submission, standalone farm operations. |
| `kamino-collateral` | Only `deposit-collateral` and `withdraw-collateral`; Vanilla obligation creation on deposit; withdraw amount or `--all` closing warning; mainnet-only inputs; Scope/stale-Farm `SimulationOnly`; simulate-first default and explicit digest execution gate. | `borrow`/`repay`, portfolio query, binding, standalone farm operations, signer unlock. |
| `kamino-debt` | Only `borrow` and `repay`; D3 A first borrow of a new reserve on an existing collateralized obligation; D4 A fixed-cap repay without `--all`; no automatic obligation creation; Scope/stale-Farm `SimulationOnly`; simulate-first default and explicit digest execution gate. | `deposit-collateral`/`withdraw-collateral`, portfolio query, binding, standalone farm operations, signer unlock. |
| `kamino-signer` | `kamino-signer serve`/`unlock`/`lock`/`status`; encrypted Ed25519 key and Unix socket permissions; idle timeout, lockout/cooldown, key-change locking; explicit `--execute --confirm-digest <64 hex>` gate and `unknown` recovery. | Choosing operations/amounts, binding, read-only queries, OS keychain, hardware wallets, standalone farm operations. |

There is intentionally no dedicated farm skill: the CLI does not support standalone farm operations (no stake, unstake, claim, or reward command). Existing delegated collateral Farm V2 sync is only an automatic, simulation-only extension inside the Scope path of the collateral/debt commands; it has no Farm Init and repay/borrow refuse a configured target debt farm.

## Install and use

The skills assume `kamino-agent` and (for signed execution) `kamino-signer` are installed on the user's machine by the `kamino-agent-install` skill. For a manual install from a clone:

```sh
git clone https://github.com/Uniterra-Solutions/kamino-agent-plugin.git
cd kamino-agent-plugin
bash skills/kamino-agent-install/scripts/install.sh
```

The script builds with `cargo build --locked --release --bin kamino-agent --bin kamino-signer` and installs both binaries into `~/.local/bin`; it uses no `cargo install` and never touches keys, passphrases, or OS keychains. It refuses to replace an existing different binary unless the caller passes `--overwrite` or confirms on a TTY. Use `--cli-only` if OpenSSL development files are unavailable and only `kamino-agent` is needed.

After installation, verify:

```sh
kamino-agent --version
kamino-agent --help
kamino-agent borrow --help
kamino-signer --version
kamino-signer --help
```

Agent Plugins 1.0.0-compatible hosts can read `plugin.json` and `skills/` from the repository root. Claude Code-compatible hosts can use `.claude-plugin/plugin.json` and `.claude-plugin/marketplace.json`; Codex-compatible hosts can use `.claude-plugin/marketplace.json` or `.agents/plugins/marketplace.json`. No host-specific installation command is required to consume the skills from a local checkout.

## Safety model

- All write skills start with simulate-only: default or `--simulate-only` only simulates, never signs or sends, and never opens a signer socket.
- Real submission requires the exact original command parameters plus both `--execute` and `--confirm-digest <64 hex>`, after the user explicitly confirms the digest. The digest TTL is 300000 ms (300 seconds); expiry and clock regression are rejected.
- Scope and restricted stale/Farm plans are `SimulationOnly`: they produce no executable preview and `--execute` is refused with `ExecutionDisabled` before signing.
- `kamino-agent` never reads keys or passphrases and does not link OpenSSL. Signing is isolated in `kamino-signer` over a Unix sign socket; no OS keychain or hardware wallet integration is implemented.
- Never request a private key, seed phrase, or passphrase in chat, CLI arguments, environment variables, or repository files. `unknown` outcomes retain the local signature and must not be re-signed; verify the same signature with `getSignatureStatuses` (`searchTransactionHistory: true`).
- All skills only guide an agent to call the local CLI. Do not reimplement liquidation, risk, quote, or confirmation digest logic in the agent.

## Validation

Run the plugin structure and frontmatter check from the repository root:

```sh
python3 scripts/validate-agent-plugin.py
```

It checks the root manifest and marketplace JSON files, verifies every `skills/<name>/SKILL.md` uses the standard frontmatter fields, enforces lowercase kebab-case names matching directories, limits descriptions to 1024 characters, checks that skills are English, and verifies the install script exists and is executable. Also run the repository checks documented in the root `README.md` (`cargo fmt --all -- --check`, `cargo check --workspace --locked`, `cargo test --locked --workspace --all-targets`).
