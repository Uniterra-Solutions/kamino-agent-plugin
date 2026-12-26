---
name: kamino-account-binding
description: "Manage the local read-only wallet binding for kamino-agent with bind, view/show, and unbind/clear, including --config/--network scope isolation, the local binding file location, and the rule that --wallet on write commands overrides the binding without changing it. Use when setting, inspecting, or clearing the public wallet address used for read-only queries."
license: "MIT"
compatibility: "macOS and Linux; requires the kamino-agent CLI on PATH."
metadata:
  author: "Uniterra Solutions"
  version: "0.1.0"
  tags: "kamino-agent, wallet, binding, config, read-only"
  related-skills: "kamino-portfolio, kamino-collateral, kamino-debt"
---

# Kamino Account Binding

Use this skill for the local, read-only wallet binding that `kamino-agent` stores in the user configuration directory.

## What this covers

- Setting a public wallet address with `kamino-agent bind`.
- Inspecting the current binding with `kamino-agent view` or `kamino-agent show`.
- Clearing the binding with `kamino-agent unbind` or `kamino-agent clear`.
- Scope isolation by `--config <id>` (default `default`) and `--network` (default `mainnet-beta`).
- Rebinding confirmation behavior and the local binding file location.
- Clarifying how `--wallet` on the write commands overrides the binding without modifying it.

## What this does not cover

- Reading positions or portfolio data (`kamino-portfolio`).
- Transaction operations (`kamino-collateral`, `kamino-debt`).
- Signer setup, key management, or unlocking (`kamino-signer`).
- Proving ownership of the address or granting signing authority. A binding is only a local read-only query target; the CLI output states that it does not prove ownership or grant signing authority.
- Binding for `kamino-signer`; signer identity comes from its configured public key, not from this local binding.

## Prechecks

- The CLI is installed: run `kamino-agent --version`.
- Decide the `--config <id>` and `--network` scope to use. The defaults are `--config default` and `--network mainnet-beta`; every command using the binding must use the same scope.
- Have the full canonical Base58 public Solana address. Validate that it is a public address, never a seed phrase, private key, or keypair JSON.
- Check the current state first:

```sh
kamino-agent view --network mainnet-beta --config default
```

- Real read-only queries only support `mainnet-beta`; other networks fail with `UnsupportedNetwork` before source requests. Use `--network mainnet-beta` for real work.
- Binding reads and writes only local files and performs no RPC or HTTP requests. It does not need a signer or a keychain.

## Commands and behavior

### Bind or rebind

`bind` prompts on stderr for one public address line read from stdin:

```text
Public Solana address (read-only query target; never enter a seed or secret key):
```

Interactive use:

```sh
kamino-agent bind --network mainnet-beta --config default
```

Non-interactive use with a public address (include a trailing newline):

```sh
printf '%s\n' 'Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r' \
  | kamino-agent bind --network mainnet-beta --config default --json
```

If the scope already has a different bound address, `bind` prompts for confirmation on stderr:

```text
Change the bound public address for configuration default on mainnet-beta?
Current: <old address>
Proposed: <new address>
This changes only the local read-only query target; it does not prove ownership or grant signing authority.
Type yes to confirm or no to cancel:
```

Only `yes` or `y` (case-insensitive) confirms a rebind. `no`, `n`, or any other answer leaves the existing binding unchanged and still exits 0; inspect `binding.wallet` in `--json` output. For a scripted confirmed rebind, provide both lines:

```sh
printf '%s\nyes\n' '4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a' \
  | kamino-agent bind --network mainnet-beta --config default --json
```

Binding to the same address again does not change to a new address and does not need confirmation.

### View

```sh
kamino-agent view --network mainnet-beta --config default
kamino-agent view --network mainnet-beta --config default --json
kamino-agent show --network mainnet-beta --config default --json
```

`view` and `show` are aliases. They never modify the binding or contact any network source.

### Unbind

```sh
kamino-agent unbind --network mainnet-beta --config default --json
kamino-agent clear --network mainnet-beta --config default --json
```

`unbind` and `clear` are aliases. They write an address-free `cleared` tombstone and increment the revision; they do not delete other config or network scopes.

## Scope and binding file location

- Each `--config <id>` + `--network <value>` pair has an independent binding file.
- Default config id is `default`; default network is `mainnet-beta`.
- The local store root is resolved outside the repository:
  - If `XDG_CONFIG_HOME` is set to an absolute path: `$XDG_CONFIG_HOME/kamino-agent-plugin`
  - Otherwise, if `HOME` is absolute: `$HOME/.config/kamino-agent-plugin`
- The binding file is `<store-root>/<config-id>/<network>.json` (for example `$HOME/.config/kamino-agent-plugin/default/mainnet-beta.json`) with a sibling `.lock` file. Files are user-private (directory 0700, file 0600). The store contains public addresses and revisions, never key material.

## Output format

Both text and JSON use the read-only `cli-output/v1` schema. JSON always includes `schemaVersion`, `command` (`bind`, `rebind`, `view_binding`, or `unbind`), `binding` (`{ "revision", "state": "unbound" | "bound" | "cleared", "wallet" }`), `scope` (`{ "configId", "network" }`), and `status` (`complete` | `partial` | `error`), plus `issues` on failures.

Example bound JSON fields:

```json
{
  "schemaVersion": "cli-output/v1",
  "command": "bind",
  "binding": {
    "revision": 1,
    "state": "bound",
    "wallet": "Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r"
  },
  "scope": { "configId": "default", "network": "mainnet-beta" },
  "status": "complete",
  "issues": []
}
```

## Interaction with `--wallet` on write commands

- `kamino-portfolio` queries (`query`/`positions`) use the local binding and do not accept `--wallet`; bind an address first.
- `kamino-collateral` and `kamino-debt` commands accept `--wallet <address>`. An explicit `--wallet` overrides the local binding for that invocation and does not change or create any binding. When `--wallet` is omitted, the write commands may read the current scope binding as the wallet address, but signing still requires the independent signer's public key to match that wallet.
- `--wallet` is not a write-binding command; it never stores the address.

## Simulation-first and confirmation

Binding, viewing, and clearing are local read-only-target management commands. They do not build, simulate, sign, or submit transactions, and no confirmation digest applies.

- There is no simulate-first or execute mode for binding.
- Rebinding to a different address is a local mutation guarded by the interactive `yes`/`y` confirmation described above.
- Any transaction action still follows the simulate-first workflow in `kamino-collateral` or `kamino-debt`: default or `--simulate-only` only simulates, and real submission requires the exact original arguments plus `--execute --confirm-digest <64 hex>`.
- Never ask for a private key, seed phrase, or passphrase to change a binding.

## Example workflow

```sh
# 1. Check current scope
kamino-agent view --network mainnet-beta --config default --json

# 2. Bind a public wallet address
printf '%s\n' 'Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r' \
  | kamino-agent bind --network mainnet-beta --config default --json

# 3. Confirm binding before a read-only query
kamino-agent show --network mainnet-beta --config default --json

# 4. Rebinding requires an explicit yes confirmation
printf '%s\nyes\n' '4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a' \
  | kamino-agent bind --network mainnet-beta --config default --json

# 5. Clear only this scope when done
kamino-agent clear --network mainnet-beta --config default --json
```

## Error handling

- Invalid public address or EOF at the prompt: exit 1, `status: "error"`, issue code `invalid_input`; the raw input is never echoed. Provide a single canonical Base58 32-byte public address, never a secret key or seed phrase.
- Rebinding declined or unanswered: the old binding remains; check `binding.wallet` and `binding.revision`. This is not a transaction or ownership approval.
- Unreadable, corrupt, or unsupported-version binding file: exit 1 with a setting error issue; inspect file permissions/format and repair or remove only the affected scope after checking with the user; do not silently overwrite.
- Missing or empty option value, unknown flag, unsupported network name, or extra positional argument: exit 2 with a fixed error on stderr and no output document.
- A non-mainnet scope can be viewed or bound locally, but `kamino-portfolio` queries on it fail with `UnsupportedNetwork` before source requests; use `--network mainnet-beta` for real queries.
- If `kamino-agent` is not found, complete `kamino-agent-install` first.
