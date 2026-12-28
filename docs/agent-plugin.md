# Agent Plugin

This repository is both the Rust workspace for `uniclaviger` / `uniclaviger-signer` and an Agent Plugins 1.0.0 + Agent Skills plugin package. Copyright (c) 2026 Uniterra Solutions; the repository is licensed under the MIT License. Agents can load the skills directly from the repository; the plugin does not add an MCP server or hooks and only guides agents to call the local CLI binaries.

Related guides: [Getting started](getting-started.md) for CLI installation and first commands, [CLI reference](cli.md) for exact command/flag behavior, and [Security model](security.md) for the confirmation gate, signer boundary, and limitations.

## Supported agent runtimes

The same twelve skills (six Kamino/signer skills and six cross-chain bridge skills) install into pi agent, opencode, muse (Meta Muse Code), dsh (DeepSeek Harness), workbuddy (Tencent WorkBuddy / WorkBuddy Code CLI, the same plugin and skill interface as CodeBuddy Code), and orca (Orca). pi agent, opencode, muse, dsh, and workbuddy each have a native package or plugin path and a direct skills-directory path; Orca uses the official shared agent skills directory `~/.agents/skills` because Orca's native `orca-plugin.json` format reserves `skills` and does not yet build skill plugins. `skills/uniclaviger-install/scripts/install-skills.sh` implements the skills-only paths for all six.

| Runtime | Repository support | Native installation | Skills-only installation |
| --- | --- | --- | --- |
| pi agent | `package.json` (`keywords` includes `pi-package`, `pi.skills: ["./skills"]`) | `pi install git:github.com/Uniterra-Solutions/uniclaviger` | `install-skills.sh --agent pi` targets `${PI_CODING_AGENT_DIR:-$HOME/.pi/agent}/skills`; pi also reads shared `~/.agents/skills/` |
| opencode | Skills discovered from global, compatibility, project, and `opencode.json` `skills` sources | Point the `opencode.json` or `opencode.jsonc` `skills` array at the checkout's `skills/` directory (use an absolute path) | `install-skills.sh --agent opencode` targets `~/.config/opencode/skills`; compatibility directories include `~/.agents/skills` and `~/.claude/skills` |
| muse (Meta Muse Code) | `.muse-plugin/plugin.json` (`schemaVersion: 1`, all twelve skills listed under `capabilities.skills`); `.claude-plugin/marketplace.json` indexes the plugin | `MUSE_EXPERIMENTAL_PLUGINS=1` (older builds), `muse plugins marketplace add uniclaviger https://github.com/Uniterra-Solutions/uniclaviger`, `muse plugins install uniclaviger@uniclaviger`, `muse plugins approve uniclaviger` | `install-skills.sh --agent muse` targets `~/.agents/skills`; Muse also reads `~/.claude/skills` and project `.agents/skills`/`.claude/skills` |
| dsh (DeepSeek Harness) | Standard directory bundles `<name>/SKILL.md` for the official filesystem skills provider; no custom JS plugin needed | Use the official skills roots directly or configure `customSkillDirs` in `@deepseek-ai/dsh-skill-filesystem` | `install-skills.sh --agent dsh` targets `${DSH_HOME:-$HOME/.dsh}/skills` (skips `.system`); shared `~/.agents/skills` and project `.dsh/skills` or `.agents/skills` are also scanned |
| workbuddy (WorkBuddy / WorkBuddy Code CLI) | `.codebuddy-plugin/plugin.json` and `.codebuddy-plugin/marketplace.json`; skills discovered from root `skills/<name>/SKILL.md` | `/plugin marketplace add Uniterra-Solutions/uniclaviger`, `/plugin install uniclaviger@uniclaviger`, `/reload-plugins`; desktop app: Skills manager > Upload Skill | `install-skills.sh --agent workbuddy` targets `~/.codebuddy/skills`; CLI also reads `~/.agents/skills` and project `.codebuddy/skills`/`.agents/skills` |
| orca (Orca) | Official shared agent skills directory `~/.agents/skills` (Orca provider `agent-skills`, source label `Agent skills home`); Orca's native `orca-plugin.json` format reserves `skills` (must stay an empty array) and does not yet build skill plugins, so no `orca-plugin.json` is shipped | No native plugin manifest for this repository; `orca skills install` installs only Orca's own bundled skills | `install-skills.sh --agent orca` targets `~/.agents/skills` (shared with muse and other agents); verify with `orca skills installed` or `orca skills installed --json` |

## Layout

| Path | Purpose |
| --- | --- |
| `plugin.json` | Canonical Agent Plugins 1.0.0 manifest (`$schema` `https://agent-plugins.org/schemas/1.0.0/plugin.schema.json`, name `uniclaviger`). Skills are discovered from `skills/<name>/SKILL.md` one directory deep; the manifest does not declare custom skill paths. |
| `package.json` | pi agent package manifest: name `uniclaviger`, version `0.2.0-beta.1`, MIT license, `keywords` includes `pi-package`, and `pi.skills: ["./skills"]`; it does not participate in the Cargo workspace. |
| `.muse-plugin/plugin.json` | Muse native plugin manifest (`schemaVersion: 1`, `compat.source: native`, `manifestDir: .muse-plugin`) listing all twelve skills under `capabilities.skills` with `id`, `path`, and `enabledDefault: true`. |
| `.codebuddy-plugin/plugin.json` | WorkBuddy Code / CodeBuddy Code plugin manifest with matching name, version, description, author, license, homepage, repository, and keywords; skills come from the plugin root `skills/` directory. |
| `.codebuddy-plugin/marketplace.json` | WorkBuddy Code / CodeBuddy Code single-plugin marketplace index with `source: "./"`, owner, metadata, and license MIT. |
| `skills/<name>/SKILL.md` | English Agent Skill, with flat YAML frontmatter using the standard fields `name`, `description`, and optional `license`, `compatibility`, `metadata`, `allowed-tools`. The `name` matches the directory. |
| `skills/uniclaviger-install/scripts/install.sh` | Installer script referenced by `uniclaviger-install`: checks Rust 2024 support, runs `cargo build --locked --release --bin uniclaviger --bin uniclaviger-signer`, and installs into `~/.local/bin` without overwriting unconfirmed files. |
| `skills/uniclaviger-install/scripts/install-skills.sh` | Skills-only installer for pi, opencode, muse, dsh, workbuddy, and orca: symlinks (`--link`, default) or copies (`--copy`) all twelve skills into the runtime's skills directory, prints targets, and refuses to overwrite different entries unless confirmed or `--overwrite` is passed. muse and orca both target `~/.agents/skills`, so selecting both is idempotent. |
| `skills/uniclaviger-signer/scripts/keychain-unlock.py` | Optional macOS-only helper for owner-authorized automation: reads one fixed macOS Keychain generic password item (`service=uniclaviger-signer-unlock`, `account=signer-key-passphrase`) in memory and passes it once to `uniclaviger-signer unlock` through an anonymous pipe inherited fd. It never accepts a passphrase argument/env/file, prints no secrets, bounds time, and fails closed; it does not change the signer provider or lock/confirmation model. |
| `.claude-plugin/plugin.json` | Claude Code compatible manifest with matching name, version, description, author, license, homepage, repository, and keywords. |
| `.claude-plugin/marketplace.json` | Single-plugin marketplace index with `source: "./"` pointing at the repository root; also read by Muse as a marketplace index. |
| `.agents/plugins/marketplace.json` | Codex-compatible marketplace index with `source.path: "./"`, installation/authentication policy, and category. |
| `docs/agent-plugin.md` | This document. |

The plugin files coexist with the Cargo workspace (`Cargo.toml`, `Cargo.lock`, `crates/`, `fixtures/`, `vendor/`); no Rust crate, build path, or test is modified by the plugin layout. The repository is licensed under the MIT License (`LICENSE`); the root `plugin.json`, `package.json`, `.codebuddy-plugin/plugin.json`, `.codebuddy-plugin/marketplace.json`, `.claude-plugin/plugin.json`, and every `skills/<name>/SKILL.md` frontmatter declare `license: MIT`. The Muse manifest follows its native schema and carries name, version, display name, author, and the twelve skill entries. The copyright notice is `Copyright (c) 2026 Uniterra Solutions`.

## Skills and boundaries

| Skill | Covers | Does not cover |
| --- | --- | --- |
| `uniclaviger-install` | `git clone` / update, Rust 2024 prerequisite check, locked release build of `uniclaviger` and `uniclaviger-signer`, install to `~/.local/bin` without unconfirmed overwrite, PATH guidance, version/help verification, failure handling. | Account operations, signer key handling, `cargo install` (workspace has `publish = false`), publishing the plugin. |
| `uniclaviger-account-binding` | Local read-only binding via `bind`, `view`/`show`, `unbind`/`clear`; `--config`/`--network` scope isolation; default `default`/`mainnet-beta`; binding file location; rebind confirmation; `--wallet` override on write commands without changing binding. | Portfolio queries, transactions, signer identity, ownership proof. |
| `uniclaviger-portfolio` | Read-only `query`/`positions` over the bound wallet; Portfolio/KLend/Metrics coverage; `--json` `cli-output/v1`; endpoint precedence; PnL/metrics gaps and conflict issues. | Binding changes, simulation, signing, submission, standalone farm operations. |
| `uniclaviger-collateral` | Only `deposit-collateral` and `withdraw-collateral`; Vanilla obligation creation on deposit; withdraw amount or `--all` closing warning; mainnet-only inputs; Scope/stale-Farm `SimulationOnly` outside the single verified market/reserve allowlist; simulate-first default and explicit digest execution gate. | `borrow`/`repay`, portfolio query, binding, standalone farm operations, signer unlock. |
| `uniclaviger-debt` | Only `borrow` and `repay`; first borrow of a new reserve allowed on an existing collateralized obligation; fixed-cap repay without `--all`; no automatic obligation creation; Scope/stale-Farm `SimulationOnly` outside the single verified market/reserve allowlist; simulate-first default and explicit digest execution gate. | `deposit-collateral`/`withdraw-collateral`, portfolio query, binding, standalone farm operations, signer unlock. |
| `uniclaviger-signer` | `uniclaviger-signer serve`/`unlock`/`lock`/`status`; encrypted Ed25519 (Solana slot) and secp256k1 (EVM slot) keys and Unix socket permissions; independent slots with `--slot solana_ed25519|evm_ecdsa`, separate unlock/idle timeout/lockout/cooldown/key-change locking; ephemeral Solana event-account capability; optional macOS Keychain unlock helper for pre-authorized legacy Solana unlock; explicit `--execute --confirm-digest <64 hex>` gate and `unknown` recovery. | Choosing operations/amounts, binding, read-only queries, hardware wallets, Linux Secret Service/TPM, standalone farm operations, creating ATAs/reclaiming rent/revoking allowances. |
| `uniclaviger-bridge-precheck` | Read-only bridge precheck: `routes`, `quote`, and `prepare` across the four approved native-USDC routes and Standard/Fast modes; public RPC disclosure; endpoint precedence; amount/fee-bound validation; ATA/allowance/balance gaps; read-only output `bridge-output/v1` and exit codes. | Signing/sending, approve/burn/receive execution, choosing a route/amount without user input, creating ATAs, bypassing public RPC disclosure. |
| `uniclaviger-bridge-approve` | Only the optional EVM-source `approve` step: exact native-USDC token and reviewed CCTP spender, allowance check/skip, per-step simulate-first default, explicit `--execute --confirm-digest <64 hex>` gate, residual allowance/risk guidance without auto-revoke. | Solana-source approve, burn/receive submission, unlimited approvals, arbitrary spender/token, automatic allowance cleanup. |
| `uniclaviger-bridge-burn` | `burn` for both directions: source precheck/allowance/ATA/balance/fee checks, irreversible-burn warning, Standard/Fast mode and fee bound, simulate-only default and explicit digest execution, unknown/no-auto-reburn, source-only result semantics. | Destination receive or completion claim, new burn after unknown result, auto-creating Solana ATA, refunds/arrival guarantees, other assets/routes/hooks. |
| `uniclaviger-bridge-status` | Strictly read-only `status` without signer/session/preview: lookup by transfer id or source chain transaction hash/signature, explicit `--message-id` when multiple candidates, source/attestation/destination/manual-intervention states, last-known facts, next step, retryability. | Signing, sending, re-burn, reattest request, guessing candidates, changing state or claiming destination arrival without credit evidence. |
| `uniclaviger-bridge-resume` | Read-only `resume`/`reattest`: restore completed steps from the durable record, no new approve/burn, bounded Iris re-check, explicit request-only `reattest` (Iris only), status lookup with locked signer, unknown-source manual handling, handoff to receive. | Signing/sending, redoing completed steps, auto-simulating/executing receive, trigger burn from status/resume entry, claiming refunds or cross-machine recovery from local request id alone. |
| `uniclaviger-bridge-receive` | Destination `receive`: `--transfer-id`/`--destination`/`--payer` + optional `--message-id`, proof/message binding and expired/mismatch/already-consumed refusal, third-party/credit-evidence distinction, simulate-first default and explicit digest execution, destination transaction identity/verification. | Burn/approve, accepting arbitrary proofs from chat/files/other transfers, resending consumed messages, ignoring missing destination gas, auto-claiming without ready proof. |

There is intentionally no dedicated farm skill: the CLI does not support standalone farm operations (no stake, unstake, claim, or reward command). Existing delegated collateral Farm V2 sync is only an automatic, simulation-only extension inside the Scope path of the collateral/debt commands; it has no Farm Init and repay/borrow refuse a configured target debt farm.

## Install and use

The skills assume `uniclaviger` and (for signed execution) `uniclaviger-signer` are installed on the user's machine by the `uniclaviger-install` skill. For a manual install from a clone:

```sh
git clone https://github.com/Uniterra-Solutions/uniclaviger.git
cd uniclaviger
bash skills/uniclaviger-install/scripts/install.sh
```

The script builds with `cargo build --locked --release --bin uniclaviger --bin uniclaviger-signer` and installs both binaries into `~/.local/bin`; it uses no `cargo install` and never touches keys, passphrases, or OS keychains. It refuses to replace an existing different binary unless the caller passes `--overwrite` or confirms on a TTY. Use `--cli-only` if OpenSSL development files are unavailable and only `uniclaviger` is needed.

After installation, verify:

```sh
uniclaviger --version
uniclaviger --help
uniclaviger borrow --help
uniclaviger-signer --version
uniclaviger-signer --help
```

Agent Plugins 1.0.0-compatible hosts can read `plugin.json` and `skills/` from the repository root. Claude Code-compatible hosts can use `.claude-plugin/plugin.json` and `.claude-plugin/marketplace.json`; Codex-compatible hosts can use `.claude-plugin/marketplace.json` or `.agents/plugins/marketplace.json`. No host-specific installation command is required to consume the skills from a local checkout.

Register all twelve skills with an agent runtime using the native command from the table above, or install them into the runtime's skills directory from a checkout:

```sh
# Symlink all twelve skills for one runtime
bash skills/uniclaviger-install/scripts/install-skills.sh --agent pi
bash skills/uniclaviger-install/scripts/install-skills.sh --agent opencode
bash skills/uniclaviger-install/scripts/install-skills.sh --agent muse
bash skills/uniclaviger-install/scripts/install-skills.sh --agent dsh
bash skills/uniclaviger-install/scripts/install-skills.sh --agent workbuddy
bash skills/uniclaviger-install/scripts/install-skills.sh --agent orca

# Copy instead of symlink, or install for all six runtimes (muse and orca share ~/.agents/skills)
bash skills/uniclaviger-install/scripts/install-skills.sh --agent pi --copy
bash skills/uniclaviger-install/scripts/install-skills.sh --agent all --link
```

The script prints every destination path, never edits runtime settings, and refuses in a non-interactive shell to replace an existing different file, directory, or symlink unless `--overwrite` is passed or the user confirms on a TTY. `--target-dir <dir>` overrides the destination for exactly one selected agent. For Orca, install with `--agent orca` (which targets `~/.agents/skills`) and verify with `orca skills installed --json`, where all twelve skills appear under provider `agent-skills` / source label `Agent skills home`.

## Safety model

- All write skills (Kamino position commands and bridge approve/burn/receive) start with simulate-only: default or `--simulate-only` only simulates, never signs or sends, and never opens a signer socket. Bridge read-only/status/resume/reattest need no signer; bridge status/resume never trigger a new burn/approve. Bridge write steps default to simulate-only and need explicit per-step confirmation; bridge output uses `bridge-output/v1` (never `tx-output/v2`), and previews are immutable by digest with a durable record current pointer (fixed 300000 ms / 300 seconds execution authority).
- Real submission (position-management or bridge write steps) requires the exact original command parameters plus both `--execute` and `--confirm-digest <64 hex>`, after the user explicitly confirms the digest. The preview execution-authority TTL is 300000 ms (300 seconds); expiry and clock regression are rejected, and a new preview never represents user consent.
- Scope and restricted stale/Farm plans are `SimulationOnly` and produce no executable preview (`--execute` refused with `ExecutionDisabled` before signing), except the single verified existing-position market/reserve Scope allowlist with TWAP-disabled spot shape and no Farm configuration; its matched plan can produce an executable digest/expiresAt under the normal explicit confirmation gate, while all other Scope/stale/Farm paths stay fail-closed.
- `uniclaviger` never reads keys or passphrases and does not link OpenSSL. Signing is isolated in `uniclaviger-signer` over a Unix sign socket with two separate encrypted-key slots (`solana_ed25519`, `evm_ecdsa`) that unlock independently; unlocking one never authorizes the other. Solana bridge burn uses a one-time in-memory event-account capability (no persistent event key; no rent reclaim in P0). No OS keychain signer provider or hardware wallet integration is implemented. The optional macOS-only `uniclaviger-signer` helper script reads a fixed macOS Keychain item only as passphrase storage and passes it to the legacy slot-less `uniclaviger-signer unlock` over an inherited fd (Solana slot only); it does not bypass the confirmation gate or same-UID limits.
- Never request a secret key, seed phrase, or passphrase in chat, CLI arguments, environment variables, or repository files. `unknown` outcomes retain the local signature/transaction identity and must not be re-signed or re-burned; for position management verify the same signature with `getSignatureStatuses` (`searchTransactionHistory: true`); for bridge preserve last-known facts and check status. Bridge mainnet real signing/sending/inclusion, actual destination receive, and public RPC stability are unproven/post-launch observations only; excluded/P1 features are not offered.
- All skills only guide an agent to call the local CLI. Do not reimplement liquidation, risk, quote, bridge message/proof verification, or confirmation digest logic in the agent. Bridge skills share both directions and only guide the user to unlock the needed independent signer slot; they never ask for keys/seed phrases/passphrases.

## Validation

Run the plugin structure and frontmatter check from the repository root:

```sh
python3 scripts/validate-agent-plugin.py
```

It checks the root manifest, Claude/Codex marketplaces, the pi package manifest (`package.json` version/license/author/`pi-package` keyword/`pi.skills`), the Muse manifest (version/name and all twelve expected skill entries), the WorkBuddy Code / CodeBuddy Code plugin and marketplace manifests, verifies every `skills/<name>/SKILL.md` (exactly the twelve expected skills, no missing/extra) uses the standard frontmatter fields, enforces lowercase kebab-case names matching directories, limits descriptions to 1024 characters, checks that skills are English, and verifies both `install.sh` and `install-skills.sh` exist and are executable, that `install-skills.sh` supports the `orca` runtime, and that the plugin docs document the Orca shared agent skills installation. Also run the repository checks documented in [CONTRIBUTING.md](../CONTRIBUTING.md) and [docs/development.md](development.md) (`cargo fmt --all -- --check`, `cargo check --workspace --locked`, `cargo clippy --workspace --all-targets --locked`, `cargo test --locked --workspace --all-targets`, `cargo test --locked --workspace --doc`); the JSON manifests and `package.json` do not change Cargo metadata or builds.
