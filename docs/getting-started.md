# Getting started

This guide takes you from a fresh checkout to your first read-only query, your first simulate-only position-management command, and your first simulate-only cross-chain bridge command.

## Prerequisites

- **Rust stable with Rust 2024 edition support**: `rustc >= 1.85` and Cargo (for example via rustup). Also install `rustfmt` and Clippy.
- **git** for cloning and updating the repository.
- **A writable bin directory**, normally `~/.local/bin`. No `sudo` is needed.
- **For `uniclaviger-signer` only**: a C toolchain, `pkg-config`, and OpenSSL 1.1.1 or newer development files with Ed25519 support. `uniclaviger` itself does not link OpenSSL and does not read keys.
- **No secrets** are needed for installation, read-only queries, or simulate-only commands. Never place secret keys, seed phrases, or passphrases in CLI arguments, environment variables, or files.

Check the toolchain:

```sh
git --version
rustc --version
cargo --version
```

## Clone and build

```sh
git clone https://github.com/Uniterra-Solutions/uniclaviger.git
cd uniclaviger
```

### Install with the installer script

```sh
bash skills/uniclaviger-install/scripts/install.sh
```

The script checks Rust 2024 support, runs `cargo build --locked --release --bin uniclaviger --bin uniclaviger-signer`, and installs both binaries into `~/.local/bin` without overwriting existing different binaries unless confirmed or `--overwrite` is passed. It never reads keys, passphrases, or OS keychains.

Useful options:

```sh
# Build and install only uniclaviger (no OpenSSL development files needed)
bash skills/uniclaviger-install/scripts/install.sh --cli-only

# Install into a different user-owned prefix
bash skills/uniclaviger-install/scripts/install.sh --prefix "$HOME/.local/bin"

# Replace existing different binaries after explicit confirmation
bash skills/uniclaviger-install/scripts/install.sh --overwrite
```

### Manual build

```sh
cargo build --locked --release --bin uniclaviger --bin uniclaviger-signer
# CLI only:
cargo build --locked --release --bin uniclaviger
```

The release binaries are `target/release/uniclaviger` and `target/release/uniclaviger-signer`. Copy them into a directory on your `PATH` only after confirming destination files may be created or replaced.

## PATH and version verification

If `~/.local/bin` is not on your `PATH`:

```sh
export PATH="$HOME/.local/bin:$PATH"
command -v uniclaviger
command -v uniclaviger-signer
```

Add that `export` line to `~/.zshrc` or `~/.bashrc` to persist it, then open a new shell.

Verify the installation:

```sh
uniclaviger --version
uniclaviger --help
uniclaviger repay --help
uniclaviger-signer --version
uniclaviger-signer --help
```

Expected forms:

- `uniclaviger 0.2.0-beta.1` (or the current version).
- Root help lists `bind`, `view`, `show`, `unbind`, `clear`, `query`, plus `deposit-collateral`, `withdraw-collateral`, `repay`, and `borrow`.
- Position command help lists `--market`, `--reserve`, `--json`, `--network`, `--simulate-only`, `--execute --confirm-digest <64 hex>`, and `--signer-socket`.
- `uniclaviger-signer --version` prints `uniclaviger-signer 0.2.0-beta.1 (signer_unlock_flow)` (or the current version string), and `uniclaviger-signer --help` lists `serve`, `unlock`, `lock`, and `status`, including the optional `--evm-key`/`--evm-public-key`/`--evm-address` EVM slot flags and `--slot solana_ed25519|evm_ecdsa` control option.
- Bridge command help (`uniclaviger routes --help`, `uniclaviger burn --help`) lists the nine bridge commands, endpoint keys, mode/digest syntax, and public RPC disclosure.

`uniclaviger` with no arguments prints usage to stderr and exits 2. `uniclaviger --help`, `-h`, and `help` exit 0.

## First read-only steps

Read-only commands use `cli-output/v1` and never sign or submit transactions. Use `--network mainnet-beta` (the default); `devnet` and `testnet` are rejected for live queries with `UnsupportedNetwork` before any source request.

1. Check the local binding scope (defaults: `--config default --network mainnet-beta`):

```sh
uniclaviger view --network mainnet-beta --config default --json
```

2. Bind a public wallet address (read one line from stdin; a rebind asks for an explicit `yes`/`y` confirmation):

```sh
printf '%s\n' 'Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r' \
  | uniclaviger bind --network mainnet-beta --config default --json
```

`bind` stores only a local read-only query target and does not prove ownership or grant signing authority. Binding files live under `$XDG_CONFIG_HOME/uniclaviger` (or `$HOME/.config/uniclaviger`) at `<config-id>/<network>.json`. `show` is an alias for `view`; `clear` is an alias for `unbind`.

3. Query the bound wallet:

```sh
uniclaviger query --network mainnet-beta --config default
uniclaviger positions --network mainnet-beta --config default --json
```

`query` and `positions` are aliases. A `complete` or `partial` report exits 0; `error` (including an unbound wallet) exits 1. `partial` means some sources failed or were missing and never means empty. To use different read-only endpoints:

```sh
uniclaviger query --network mainnet-beta --config default --json \
  --rpc-url https://api.mainnet-beta.solana.com \
  --portfolio-url https://api.kamino.finance \
  --metrics-url https://api.kamino.finance
```

Endpoint precedence for read-only commands is CLI flag > environment variable (`UNICLAVIGER_RPC_URL`, `UNICLAVIGER_PORTFOLIO_URL`, `UNICLAVIGER_METRICS_URL`) > built-in defaults. Blank values are skipped. See [docs/cli.md](cli.md) for output fields, gaps, and error handling.

## First simulate-only write commands

The four position-management commands are `deposit-collateral`, `withdraw-collateral`, `borrow`, and `repay`.

**The default is simulate only.** Running any of them without a mode flag is identical to `--simulate-only`: the CLI reads the single mainnet RPC endpoint, builds the plan, estimates fees and rent, runs exactly one `simulateTransaction`, writes one `tx-output/v2` document, and exits. It never signs, never sends, never opens a signer socket, and never writes an executable preview for `SimulationOnly` plans.

All four commands require `--market <account>` and `--reserve <account>`, and one amount form:

- `deposit-collateral --liquidity-base-units <N>`
- `withdraw-collateral --collateral-base-units <N>` or `withdraw-collateral --all`
- `repay --liquidity-base-units <N>` (fixed maximum debit cap; no `--all`)
- `borrow --liquidity-base-units <N>`

Amounts are canonical ASCII decimal integers in `1..=18446744073709551614` (base units). Use `--wallet <address>` to override the local binding for one invocation without changing it, and `--obligation <account>` to select an obligation explicitly. Only `mainnet-beta` is accepted for these commands.

Public sample addresses used in the examples below:

- Wallet: `Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r`
- Market `7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF`
- USDC deposit reserve `D6q6wuQSrifJKZYpR1M8R4YawnLDtDsMmWM1NbBmgJ59`
- cbBTC borrow reserve `37Jk2zkz23vkAYBT66HM2gaqJuNg2nYLsCreQAVt5MWK`
- Obligation `FWNcAvZnAqR8LAjv7YSjKtRq9MYieuNvxXMseLZRqFNh`

### Simulate a deposit

```sh
uniclaviger deposit-collateral \
  --market 7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF \
  --reserve D6q6wuQSrifJKZYpR1M8R4YawnLDtDsMmWM1NbBmgJ59 \
  --obligation FWNcAvZnAqR8LAjv7YSjKtRq9MYieuNvxXMseLZRqFNh \
  --wallet Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r \
  --liquidity-base-units 100 \
  --network mainnet-beta --config default --json
```

`deposit-collateral` may atomically create a Vanilla obligation when no obligation exists and `--obligation` is omitted. The other three commands never auto-create an obligation.

### Simulate a withdrawal

```sh
uniclaviger withdraw-collateral \
  --market 7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF \
  --reserve D6q6wuQSrifJKZYpR1M8R4YawnLDtDsMmWM1NbBmgJ59 \
  --obligation FWNcAvZnAqR8LAjv7YSjKtRq9MYieuNvxXMseLZRqFNh \
  --wallet Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r \
  --collateral-base-units 1000 \
  --network mainnet-beta --json
```

Use `--all` to withdraw all existing collateral base units for that reserve. `--all` is not a computed safe maximum when debt exists, and it does not silently close the position; inspect the report warnings and `quote.closesObligation`.

### Simulate a borrow

```sh
uniclaviger borrow \
  --market 7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF \
  --reserve 37Jk2zkz23vkAYBT66HM2gaqJuNg2nYLsCreQAVt5MWK \
  --obligation FWNcAvZnAqR8LAjv7YSjKtRq9MYieuNvxXMseLZRqFNh \
  --wallet Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r \
  --liquidity-base-units 100 \
  --network mainnet-beta --config default --json
```

`borrow` requires an existing collateralized obligation owned by the wallet. It may add a first debt slot for a new reserve when the slot is free, but it never creates a new obligation.

### Simulate a repay

```sh
uniclaviger repay \
  --market 7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF \
  --reserve 37Jk2zkz23vkAYBT66HM2gaqJuNg2nYLsCreQAVt5MWK \
  --obligation FWNcAvZnAqR8LAjv7YSjKtRq9MYieuNvxXMseLZRqFNh \
  --wallet Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r \
  --liquidity-base-units 40 \
  --network mainnet-beta --simulate-only --json
```

`repay` is fixed-amount repayment: `--liquidity-base-units <N>` is the maximum debit cap for the execution. `repay --all` is unsupported and rejected.

Actual acceptance depends on current on-chain state. A refusal is a complete `tx-output/v2` report with `status=refused` and a fixed `error` code; never treat a refusal as success.

### From simulation to explicit execution

Inspect the simulated report first. A normal executable simulation returns a 64-hex `confirmationDigest` and an RFC3339 UTC `expiresAt`. Preview TTL is fixed at 300000 ms (300 seconds); expiry and clock regression are rejected.

Real submission requires the user to explicitly confirm the exact digest, then rerunning the **exact same command with the same parameters** plus:

```text
--execute --confirm-digest <64 hex>
```

There is no `--yes`, TTY, stdin, or environment authorization, no single-flag form, and no mode that skips simulation. Execution re-plans and re-simulates, checks signer identity over the sign socket, claims the local preview once, signs once, verifies locally, freezes the signed bytes, and sends once (at most two explicit resends of the same frozen bytes). See [docs/cli.md](cli.md) and [docs/security.md](security.md) for the complete flow.

`Scope`-priced and stale/Farm restricted plans are `SimulationOnly`, except the single verified existing-position market/reserve Scope allowlist whose stale-only refresh without Farm sync may produce an executable digest/expiresAt under the normal explicit confirmation gate. All other Scope plans have `confirmationDigest=null` and `expiresAt=null`, write no executable preview, and `--execute` returns `ExecutionDisabled` before signing.

## First simulate-only bridge commands

Bridge commands use Circle CCTP V2 native USDC on Ethereum Mainnet, Arbitrum One, and Solana mainnet-beta. They are independent of the Kamino commands, never change old outputs, and return `bridge-output/v1` (not `tx-output/v2`). Full details are in [docs/bridge.md](bridge.md).

Write commands (`approve`, `burn`, `receive`) are simulate-only by default, exactly like `--simulate-only`: no signer is opened, nothing is signed or sent, and `submitted` is `"false"`. Read-only commands (`routes`, `quote`, `prepare`, `status`, `resume`, `reattest`) never need a signer.

```sh
# List supported routes and modes (read-only)
uniclaviger routes --json

# Quote Ethereum Mainnet -> Solana mainnet-beta Standard or Fast (read-only)
uniclaviger quote \
  --source ethereum-mainnet --destination solana-mainnet-beta \
  --amount 100 --mode standard --json

# Simulate a source burn (no signer, no broadcast)
uniclaviger burn \
  --source ethereum-mainnet --destination solana-mainnet-beta \
  --payer 0x1111111111111111111111111111111111111111 \
  --recipient Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r \
  --amount 100 --fee-bound 0.5 --mode standard --json

# Track or resume an existing transfer without the signer or a local preview
uniclaviger status --transfer-id <transfer-id> --json
uniclaviger resume --transfer-id <transfer-id> --json
```

- Endpoint resolution is per network: `--ethereum-rpc-url`/`UNICLAVIGER_ETHEREUM_RPC_URL` > `https://ethereum-rpc.publicnode.com`, `--arbitrum-rpc-url`/`UNICLAVIGER_ARBITRUM_RPC_URL` > `https://arb1.arbitrum.io/rpc`, and `--iris-url`/`UNICLAVIGER_IRIS_URL` > `https://iris-api.circle.com`. Blank values are skipped; the first non-blank invalid value exits 2 without falling back. The bridge grammar rejects `--rpc-url`, `--config`, and `--network`, and Solana `UNICLAVIGER_RPC_URL` never resolves EVM/Iris endpoints.
- Public RPCs can see your public address and transaction intent before simulation or submission. The source burn is irreversible; the destination Solana USDC ATA must already exist (this version does not create ATAs). Approve is EVM-source only, approves only the exact needed native-USDC amount to the reviewed CCTP spender, and is skipped when allowance is sufficient.
- Real execution requires the exact original command and parameters plus both `--execute --confirm-digest <64 hex>` after explicit user confirmation. The `uniclaviger-bridge-confirmation/v1` digest TTL is fixed at 300000 ms (300 seconds); previews are immutable by digest under `bridge-previews/v1/<digest>` and the durable transfer record under `bridge-transfers/v1/<transfer-id>` tracks the current pointer. A re-simulation creates a new preview; CAS conflicts/claimed previews/unknown broadcasts never sign or resend. Read `docs/bridge.md` for status/resume/reattest/receive and error codes.
- Bridge mainnet real signing/sending/on-chain inclusion, actual destination receive/credit, live Fast capacity, real chain fees, live Iris behavior, and public RPC stability are **unproven / post-launch observations**, not release gates. No refund or arrival-time guarantee exists.

## Signer setup next steps

`uniclaviger` never reads key files or passphrases. Real execution uses the independent `uniclaviger-signer` process over a local Unix sign socket:

```sh
uniclaviger-signer serve \
  --socket "$HOME/.uniclaviger-signer/sign.sock" \
  --control-socket "$HOME/.uniclaviger-signer/control.sock" \
  --key "$HOME/.uniclaviger-signer/key.pem" \
  --public-key '<base58-ed25519-public-key>' \
  --idle-timeout 300

uniclaviger-signer unlock --control-socket "$HOME/.uniclaviger-signer/control.sock"
uniclaviger-signer status --control-socket "$HOME/.uniclaviger-signer/control.sock"
```

Generate the encrypted Solana Ed25519 key (and optionally a separate encrypted secp256k1 EVM slot key with `--evm-key`, `--evm-public-key`, and `--evm-address`) and set permissions following [docs/signing/key-generation.md](signing/key-generation.md), and read [docs/signing/signer-host.md](signing/signer-host.md) and [docs/signing/limits.md](signing/limits.md) before using a signer. The two slots are independent: unlock only the slot needed (`--slot solana_ed25519` or `--slot evm_ecdsa`); unlocking one never authorizes the other. Solana bridge burn execution uses a one-time in-memory event-account capability from Signer Host; no persistent event key exists.

## Next steps

- [Agent plugin and skills](agent-plugin.md): install the twelve skills (six Kamino/signer and six bridge) into pi, opencode, muse, dsh, workbuddy, or orca.
- [CLI reference](cli.md) and [Cross-chain bridge](bridge.md): every command, flag, output field, status, exit code, refusal code, bridge endpoints, dual-slot signer, and honest limits.
- [Security model](security.md): confirmation flow, signer boundary, privacy, and honest limitations.
- [Plans index](../plans/README.md): historical design records.
