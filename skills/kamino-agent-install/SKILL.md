---
name: kamino-agent-install
description: "Install the kamino-agent CLI and its optional signer binary from a git clone of the kamino-agent-plugin repository: check prerequisites, build locked release binaries, install into a user PATH directory without overwriting unconfirmed files, verify version and help output, and register the six Agent Skills with pi agent, opencode, muse, dsh, workbuddy, or orca (Orca) using native package or plugin commands, Orca's shared agent skills directory, or the skills-only installer. Use when the user wants to install, update, register, or health-check the kamino-agent CLI and its skills on their machine."
license: "MIT"
compatibility: "macOS and Linux; requires git, a shell, and a stable Rust toolchain with Rust 2024 edition support (rustc >= 1.85)."
metadata:
  author: "Uniterra Solutions"
  version: "0.1.0"
  tags: "install, cli, rust, kamino-agent, kamino-signer"
  related-skills: "kamino-account-binding, kamino-portfolio, kamino-collateral, kamino-debt, kamino-signer"
---

# Install Kamino Agent CLI

Use this skill to install the `kamino-agent` CLI (and the optional independent `kamino-signer` host) from a local checkout of `https://github.com/Uniterra-Solutions/kamino-agent-plugin` on a macOS or Linux machine.

## What this covers

- Cloning or updating the repository.
- Checking Rust prerequisites for the workspace's Rust 2024 edition.
- Building locked release binaries for `kamino-agent` (package `kamino-agent-host`) and `kamino-signer` (package `kamino-agent-host-signer`).
- Installing both binaries into `~/.local/bin` (or a chosen prefix) without overwriting unconfirmed existing files.
- Updating `PATH` guidance and verifying `--version` and `--help`.
- Registering the six Agent Skills in pi agent, opencode, muse, dsh, workbuddy, or orca, either through each runtime's native package or plugin command, through Orca's shared agent skills directory, or through the skills-only installer script.

## What this does not cover

- Account binding, portfolio queries, collateral operations, debt operations, or signer key handling. Use `kamino-account-binding`, `kamino-portfolio`, `kamino-collateral`, `kamino-debt`, or `kamino-signer` after installation.
- Generating or unlocking signing keys. The installer never reads keys, passphrases, or OS keychains.
- Publishing to crates.io or running `cargo install`; this workspace has `publish = false` and is installed from release build binaries.
- Publishing the plugin to an external marketplace; the repository root is already the Agent Plugins 1.0.0 plugin package and carries the native manifests for pi agent, Muse, and WorkBuddy Code / CodeBuddy Code. Orca uses the official shared agent skills directory instead of a native skill plugin manifest because Orca's `orca-plugin.json` currently reserves `skills`.
- Editing agent runtime settings files or installing runtime binaries; register skills with native runtime commands or with `install-skills.sh` after the runtime itself is installed.

## Prerequisites

Check these before building:

```sh
git --version
rustc --version
cargo --version
```

- Rust stable with Rust 2024 edition support: `rustc >= 1.85` (the workspace uses `edition = "2024"`). If missing or older, install a stable Rust toolchain with rustup and open a new shell; do not use an old system Rust.
- `git` for cloning and updating.
- Network access or a populated Cargo cache for locked dependencies.
- For `kamino-signer` only: a C toolchain, `pkg-config`, and OpenSSL development files (OpenSSL 1.1.1 or newer with Ed25519 support). `kamino-agent` itself does not link OpenSSL and does not read keys.
- A writable install directory, normally `~/.local/bin`. No root or `sudo` is needed.
- No keychain, private key, seed phrase, or passphrase is needed for installation or for read-only/simulate-only use.

## Clone or update

Starting from a git clone:

```sh
git clone https://github.com/Uniterra-Solutions/kamino-agent-plugin.git
cd kamino-agent-plugin
```

To update an existing clone before reinstalling:

```sh
git -C kamino-agent-plugin pull --ff-only
cd kamino-agent-plugin
```

Verify that the checkout contains the workspace and lockfile:

```sh
test -f Cargo.toml && test -f Cargo.lock && echo checkout-ok
```

## Build and install

The repository provides an installer script that builds the offline-locked release binaries and installs them into `~/.local/bin`:

```sh
bash skills/kamino-agent-install/scripts/install.sh
```

What the script does:

1. Checks `cargo`/`rustc` and rejects Rust versions older than 1.85.
2. Runs `cargo build --locked --release --bin kamino-agent --bin kamino-signer` from the checkout root.
3. Copies the built binaries into `${HOME}/.local/bin` (or the `--prefix <dir>` directory) using a temporary file and rename.
4. Refuses to overwrite an existing different binary unless `--overwrite` is passed or the user explicitly confirms `y`/`yes` on an interactive TTY; in a non-interactive shell it exits 1 without writing.
5. Runs `<prefix>/kamino-agent --version` and `<prefix>/kamino-signer --version` to verify the installed binaries.

Useful script options:

```sh
# Install only kamino-agent when OpenSSL development files are unavailable
bash skills/kamino-agent-install/scripts/install.sh --cli-only

# Install into a different user-owned prefix
bash skills/kamino-agent-install/scripts/install.sh --prefix "$HOME/.local/bin"

# Replace existing different binaries after explicitly confirming with the user
bash skills/kamino-agent-install/scripts/install.sh --overwrite
```

Manual build path (if you do not use the script):

```sh
cargo build --locked --release --bin kamino-agent --bin kamino-signer
# Or CLI only:
cargo build --locked --release --bin kamino-agent
```

The release binaries are `target/release/kamino-agent` and `target/release/kamino-signer`. Copy them only after confirming that the destination files do not exist or may be replaced; do not copy `target/debug` binaries.

## PATH setup

If `~/.local/bin` is not already in your shell `PATH`:

```sh
export PATH="$HOME/.local/bin:$PATH"
command -v kamino-agent
command -v kamino-signer
```

To persist it, add the `export PATH="$HOME/.local/bin:$PATH"` line to `~/.zshrc` or `~/.bashrc` (matching the user's shell) and open a new shell. The installer never edits shell profile files automatically.

## Version and health verification

```sh
kamino-agent --version
# Expected form: kamino-agent 0.1.0

kamino-signer --version
# Expected form: kamino-signer 0.1.0 (signer_unlock_flow)

kamino-agent --help
# Expected: usage lines listing bind, view, show, unbind, clear, query plus
# deposit-collateral, withdraw-collateral, repay, and borrow.

kamino-agent borrow --help
# Expected: position-management help listing --simulate-only,
# --execute --confirm-digest <64 hex>, --market, --reserve, --json, and --network.

kamino-signer --help
# Expected: usage for serve, unlock, lock, status, and --version.
```

Optional local-only health check (no network, no keys, and no binding changes):

```sh
kamino-agent view --json
```

Expected: one `cli-output/v1` JSON document with `binding.state` either `unbound`/`bound`/`cleared`; syntax is valid and exit code is 0. `kamino-agent` with no arguments prints usage to stderr and exits 2; that is expected, not an install failure.

## Install the skills into an agent runtime

After installing the CLI binaries, register the six Agent Skills with one or more agent runtimes. Every runtime supports either its native package/plugin mechanism or a direct skills directory. The repository provides `skills/kamino-agent-install/scripts/install-skills.sh` for the skills-only path:

```sh
# Symlink the six skills into the default directory for one runtime
bash skills/kamino-agent-install/scripts/install-skills.sh --agent pi

# Copy instead of symlinking
bash skills/kamino-agent-install/scripts/install-skills.sh --agent opencode --copy

# Install for all six runtimes (muse and orca share ~/.agents/skills)
bash skills/kamino-agent-install/scripts/install-skills.sh --agent all --link
```

Script behavior:

- `--agent <pi|opencode|muse|dsh|workbuddy|orca|all>` is required and repeatable; `--skill-agent` is an alias.
- `--link` (default) creates one symlink per skill directory; `--copy` copies each skill directory.
- `--target-dir <dir>` overrides the destination for exactly one selected agent; `--repo <dir>` selects another checkout.
- It never edits runtime settings, never uses `sudo`, and never touches keys or passphrases.
- It refuses to replace existing different files, directories, or symlinks in a non-interactive shell unless `--overwrite` is passed or the user explicitly confirms on a TTY.
- It prints every installed destination path.

### pi agent

Native package install (recommended):

```sh
pi install git:github.com/Uniterra-Solutions/kamino-agent-plugin
pi list
```

The repository root is an ordinary pi package: `package.json` declares `keywords` including `pi-package` and `pi.skills` as `["./skills"]`. To try a local checkout instead, run `pi install ./kamino-agent-plugin`; personal installs are recorded in `~/.pi/agent/settings.json`.

Skills-only install: pi scans `~/.pi/agent/skills/` recursively and also reads shared `~/.agents/skills/`. Use `bash skills/kamino-agent-install/scripts/install-skills.sh --agent pi` (targets `${PI_CODING_AGENT_DIR:-$HOME/.pi/agent}/skills`), or copy/symlink the six `skills/<name>/` directories into `~/.pi/agent/skills/` or `~/.agents/skills/`.

### opencode

opencode discovers global skills in `~/.config/opencode/skills` and compatibility directories `~/.claude/skills` and `~/.agents/skills`; project skills live in `.opencode/skills`, `.claude/skills`, or `.agents/skills`. Skills-only install:

```sh
bash skills/kamino-agent-install/scripts/install-skills.sh --agent opencode
```

This targets `~/.config/opencode/skills`. Alternatively, point the `skills` array in `opencode.json` or `opencode.jsonc` at the checkout's `skills/` directory using an absolute path (relative paths resolve from the active working directory, not the config file):

```json
{
  "skills": ["/absolute/path/to/kamino-agent-plugin/skills"]
}
```

### muse (Meta Muse Code)

The repository root carries a native Muse plugin manifest at `.muse-plugin/plugin.json` (`schemaVersion: 1`) that lists all six skills under `capabilities.skills`.

```sh
export MUSE_EXPERIMENTAL_PLUGINS=1   # older Muse builds; plugins are enabled by default in current builds
muse plugins marketplace add kamino-agent-plugin https://github.com/Uniterra-Solutions/kamino-agent-plugin
muse plugins install kamino-agent-plugin@kamino-agent-plugin
muse plugins approve kamino-agent-plugin
muse skills list
```

Approval is required before the plugin's skills become active. Skills-only alternative: Muse reads project and user `.agents/skills/` and `.claude/skills/`. Run `bash skills/kamino-agent-install/scripts/install-skills.sh --agent muse` (targets `~/.agents/skills`), then `muse skills list`.

### dsh (DeepSeek Harness)

dsh's official filesystem skills provider scans project `<projectRoot>/.dsh/skills` and `<projectRoot>/.agents/skills`, and user `<dshHome>/skills` (default `~/.dsh/skills`, skipping `.system`) and `<agentsHome>/skills` (default `~/.agents/skills`). Each skill is a directory bundle `<name>/SKILL.md` with `name` and `description` frontmatter, which this repository already follows. No custom JS plugin is required.

```sh
bash skills/kamino-agent-install/scripts/install-skills.sh --agent dsh
```

This targets `${DSH_HOME:-$HOME/.dsh}/skills`. Projects can instead copy or symlink the six skill directories into `<projectRoot>/.dsh/skills` or `.agents/skills`, or configure `customSkillDirs` in the `@deepseek-ai/dsh-skill-filesystem` provider.

### workbuddy (WorkBuddy / WorkBuddy Code CLI)

The repository root is a native CodeBuddy/WorkBuddy plugin: `.codebuddy-plugin/plugin.json` holds the metadata and `.codebuddy-plugin/marketplace.json` indexes the single plugin with `source: "./"`; skills are discovered from the root `skills/<name>/SKILL.md`.

WorkBuddy Code CLI / CodeBuddy Code CLI plugin install:

```text
/plugin marketplace add Uniterra-Solutions/kamino-agent-plugin
/plugin install kamino-agent-plugin@kamino-agent-plugin
/reload-plugins
```

Skills-only CLI install: the CLI scans project `.codebuddy/skills` and `.agents/skills`, and personal `~/.codebuddy/skills` and `~/.agents/skills`. Run `bash skills/kamino-agent-install/scripts/install-skills.sh --agent workbuddy` (targets `~/.codebuddy/skills`).

WorkBuddy desktop app: open the Skills manager, choose **Upload Skill** (or the app's local skill package import), and import a local skill package. Each skill in this repository is a directory `skills/<name>/` containing `SKILL.md` and any supporting files; archive or select one skill directory per import according to the import dialog, then review the app's security check before enabling it. The app's marketplace or import flow performs the actual installation; this repository's shared-directory or CLI plugin paths above remain available for project and user-wide use.

### orca (Orca)

Orca discovers shared agent skills from `~/.agents/skills/`. The supported installation path for this repository is the official shared agent-skills directory: `install-skills.sh` targets `~/.agents/skills`, and Orca lists the skills through its `agent-skills` provider (source label `Agent skills home`). Orca's native plugin format (`orca-plugin.json`) currently reserves `skills` (it must stay an empty array, along with `agentHarnesses`, `taskSources`, `connections`, and `sidebarCards`), and Orca's authoring guide states that skill plugins cannot be built yet; this repository therefore ships no `orca-plugin.json` and relies on shared agent skills instead.

```sh
bash skills/kamino-agent-install/scripts/install-skills.sh --agent orca
orca skills installed
orca skills installed --json
```

The JSON output lists the six `kamino-*` skills with provider `agent-skills` and source label `Agent skills home`. `orca skills install` only installs the skills bundled with Orca itself; it does not install this repository's skills. Because `orca` and `muse` share the same `~/.agents/skills` target, `--agent all` installs the shared entries once and reports the already-installed entries for the second target.

## Failure handling

- Agent runtime not detected or skills not listed after install: confirm the runtime version supports the skill or plugin mechanism described above, confirm the target directory printed by `install-skills.sh` is one the runtime scans, restart the runtime (or run its reload command such as `/reload-plugins` for WorkBuddy Code or a fresh session for pi/opencode/dsh), and re-check the runtime's skill list command where available (`muse skills list`, `orca skills installed`, `/skills` in WorkBuddy Code).
- `install-skills.sh` refuses with `existing different entries`: inspect the reported paths; rerun with `--overwrite` only after the user confirms replacing the existing entries, or pass `--copy`/`--link` or `--target-dir` to choose a different layout. Never use `sudo` or overwrite unrelated skills.
- Muse plugin stays in `review_needed`: run `muse plugins approve kamino-agent-plugin` after installing it.

- `cargo: command not found` or `rustc` older than 1.85: install a stable Rust toolchain with rustup, reopen the shell, and rerun `rustc --version` and `cargo --version`.
- `cargo build --locked` fails on dependency access: check network access or Cargo cache permissions; keep `Cargo.lock` unchanged and use `--locked`.
- OpenSSL / build failure while compiling `kamino-signer`: install the platform's OpenSSL 1.1.1+ development package and `pkg-config` plus a C compiler, or run the installer with `--cli-only` when only `kamino-agent` is needed. Never substitute plaintext keys or bypass key permissions.
- `installed binary failed verification`: inspect the reported output, confirm `target/release/kamino-agent --version` prints a version, and re-run the build; do not silently keep an older or corrupt binary.
- Existing destination binaries: the script exits 1 when it cannot confirm replacement. Ask the user before using `--overwrite`; the script then atomically replaces only the selected binaries.
- `kamino-agent: command not found` after install: the prefix is not on `PATH`; run `export PATH="$HOME/.local/bin:$PATH"` and `command -v kamino-agent`, or reinstall with `--prefix` pointing to a directory already on `PATH`.
- Version mismatch against the expected checkout: confirm `git -C <checkout> rev-parse --short HEAD`, update with `git pull --ff-only`, and rerun the installer.
- Never ask for or handle private keys, seed phrases, or passphrases during installation. Signer unlock is handled only through `kamino-signer` using the `kamino-signer` skill.
