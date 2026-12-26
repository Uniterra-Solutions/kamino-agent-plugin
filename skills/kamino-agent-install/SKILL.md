---
name: kamino-agent-install
description: "Install the kamino-agent CLI and its optional signer binary from a git clone of the kamino-agent-plugin repository: check prerequisites, build locked release binaries, install into a user PATH directory without overwriting unconfirmed files, and verify version and help output. Use when the user wants to install, update, or health-check the kamino-agent CLI on their machine."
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

## What this does not cover

- Account binding, portfolio queries, collateral operations, debt operations, or signer key handling. Use `kamino-account-binding`, `kamino-portfolio`, `kamino-collateral`, `kamino-debt`, or `kamino-signer` after installation.
- Generating or unlocking signing keys. The installer never reads keys, passphrases, or OS keychains.
- Publishing to crates.io or running `cargo install`; this workspace has `publish = false` and is installed from release build binaries.
- Hosting or publishing the agent plugin itself; the repository root is already the Agent Plugins 1.0.0 plugin package.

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

## Failure handling

- `cargo: command not found` or `rustc` older than 1.85: install a stable Rust toolchain with rustup, reopen the shell, and rerun `rustc --version` and `cargo --version`.
- `cargo build --locked` fails on dependency access: check network access or Cargo cache permissions; keep `Cargo.lock` unchanged and use `--locked`.
- OpenSSL / build failure while compiling `kamino-signer`: install the platform's OpenSSL 1.1.1+ development package and `pkg-config` plus a C compiler, or run the installer with `--cli-only` when only `kamino-agent` is needed. Never substitute plaintext keys or bypass key permissions.
- `installed binary failed verification`: inspect the reported output, confirm `target/release/kamino-agent --version` prints a version, and re-run the build; do not silently keep an older or corrupt binary.
- Existing destination binaries: the script exits 1 when it cannot confirm replacement. Ask the user before using `--overwrite`; the script then atomically replaces only the selected binaries.
- `kamino-agent: command not found` after install: the prefix is not on `PATH`; run `export PATH="$HOME/.local/bin:$PATH"` and `command -v kamino-agent`, or reinstall with `--prefix` pointing to a directory already on `PATH`.
- Version mismatch against the expected checkout: confirm `git -C <checkout> rev-parse --short HEAD`, update with `git pull --ff-only`, and rerun the installer.
- Never ask for or handle private keys, seed phrases, or passphrases during installation. Signer unlock is handled only through `kamino-signer` using the `kamino-signer` skill.
