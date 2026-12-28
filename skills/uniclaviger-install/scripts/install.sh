#!/usr/bin/env bash
# Build the locked release binaries from a uniclaviger checkout and
# install them into a user-owned bin directory without overwriting an existing
# different binary unless the caller confirms it.
set -euo pipefail

usage() {
  cat <<'EOF'
usage: install.sh [--prefix <dir>] [--repo <checkout>] [--cli-only] [--overwrite]

Builds uniclaviger and uniclaviger-signer with:
  cargo build --locked --release --bin uniclaviger --bin uniclaviger-signer

Options:
  --prefix <dir>   Install directory (default: $HOME/.local/bin)
  --repo <dir>     Repository checkout (default: derived from this script)
  --cli-only       Build and install only uniclaviger (no OpenSSL build needed)
  --overwrite      Replace existing different binaries; without this flag the
                   script asks on a TTY or exits 1 without writing anything.
  -h, --help       Show this help.

This script never reads or writes keys, passphrases, or OS keychains.
EOF
}

script_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
repo_dir="$(cd -- "$script_dir/../../.." && pwd)"
prefix="${HOME}/.local/bin"
cli_only=0
overwrite=0

while [ "$#" -gt 0 ]; do
  case "$1" in
    --prefix)
      if [ "$#" -lt 2 ] || [ -z "$2" ]; then
        echo "error: --prefix requires a directory" >&2
        exit 2
      fi
      prefix="$2"
      shift 2
      ;;
    --repo)
      if [ "$#" -lt 2 ] || [ -z "$2" ]; then
        echo "error: --repo requires a directory" >&2
        exit 2
      fi
      repo_dir="$2"
      shift 2
      ;;
    --cli-only)
      cli_only=1
      shift
      ;;
    --overwrite)
      overwrite=1
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "error: unknown option: $1" >&2
      usage >&2
      exit 2
      ;;
  esac
done

if [ ! -f "$repo_dir/Cargo.toml" ] || [ ! -f "$repo_dir/Cargo.lock" ]; then
  echo "error: not a uniclaviger checkout (missing Cargo.toml or Cargo.lock): $repo_dir" >&2
  exit 1
fi

if ! command -v cargo >/dev/null 2>&1 || ! command -v rustc >/dev/null 2>&1; then
  echo "error: Rust stable with Rust 2024 edition support is required (rustc >= 1.85, cargo). Install a stable toolchain with rustup and retry." >&2
  exit 1
fi

rust_version="$(rustc --version | awk '{print $2}')"
rust_major="${rust_version%%.*}"
rust_rest="${rust_version#*.}"
rust_minor="${rust_rest%%.*}"
case "$rust_major:$rust_minor" in
  *[!0-9:]*)
    echo "error: could not parse rustc version: $rust_version" >&2
    exit 1
    ;;
esac
if [ "$rust_major" -lt 1 ] || { [ "$rust_major" -eq 1 ] && [ "$rust_minor" -lt 85 ]; }; then
  echo "error: rustc $rust_version is too old; this workspace uses edition 2024 and needs Rust 1.85 or newer." >&2
  exit 1
fi

cd "$repo_dir"

if [ -n "${CARGO_TARGET_DIR:-}" ]; then
  case "$CARGO_TARGET_DIR" in
    /*) target_dir="$CARGO_TARGET_DIR" ;;
    *) target_dir="$repo_dir/$CARGO_TARGET_DIR" ;;
  esac
else
  target_dir="$repo_dir/target"
fi

binaries="uniclaviger"
if [ "$cli_only" -eq 0 ]; then
  binaries="$binaries uniclaviger-signer"
fi

build_args=(build --locked --release --bin uniclaviger)
if [ "$cli_only" -eq 0 ]; then
  build_args+=(--bin uniclaviger-signer)
fi

echo "Building locked release binaries in $repo_dir ..."
if ! cargo "${build_args[@]}"; then
  echo "error: cargo build failed. Check the Rust toolchain, network or Cargo cache access, and (for uniclaviger-signer) OpenSSL development files. Use --cli-only if only uniclaviger is needed." >&2
  exit 1
fi

for name in $binaries; do
  if [ ! -x "$target_dir/release/$name" ]; then
    echo "error: expected built binary was not found: $target_dir/release/$name" >&2
    exit 1
  fi
done

conflicts=""
for name in $binaries; do
  src="$target_dir/release/$name"
  dest="$prefix/$name"
  if [ -L "$dest" ] || [ -e "$dest" ]; then
    if [ ! -L "$dest" ] && [ -f "$dest" ] && cmp -s "$src" "$dest"; then
      continue
    fi
    conflicts="$conflicts $name"
  fi
done

if [ -n "$conflicts" ]; then
  if [ "$overwrite" -ne 1 ]; then
    if [ -t 0 ]; then
      printf 'Existing different binaries in %s:%s\nOverwrite them? [y/N] ' "$prefix" "$conflicts" >&2
      read -r answer || answer=""
      case "$answer" in
        y|Y|yes|YES) overwrite=1 ;;
        *)
          echo "error: not overwriting existing binaries; nothing was installed." >&2
          exit 1
          ;;
      esac
    else
      echo "error: existing different binaries in $prefix:$conflicts. Re-run with --overwrite only after confirming replacement." >&2
      exit 1
    fi
  fi
fi

mkdir -p "$prefix"

tmp=""
trap 'if [ -n "${tmp:-}" ]; then rm -f "$tmp"; fi' EXIT

for name in $binaries; do
  src="$target_dir/release/$name"
  dest="$prefix/$name"
  if [ -L "$dest" ] || [ -e "$dest" ]; then
    if [ ! -L "$dest" ] && [ -f "$dest" ] && cmp -s "$src" "$dest"; then
      echo "$name is already up to date at $dest"
      continue
    fi
  fi
  tmp="$prefix/.$name.tmp.$$"
  cp "$src" "$tmp"
  chmod 0755 "$tmp"
  mv -f "$tmp" "$dest"
  tmp=""
  echo "Installed $name -> $dest"
done

for name in $binaries; do
  installed="$prefix/$name"
  if ! output="$("$installed" --version 2>&1)"; then
    echo "error: installed binary failed verification: $installed --version" >&2
    echo "$output" >&2
    exit 1
  fi
  case "$name:$output" in
    uniclaviger:uniclaviger\ *)
      ;;
    uniclaviger-signer:uniclaviger-signer\ *)
      ;;
    *)
      echo "error: unexpected version output from $installed: $output" >&2
      exit 1
      ;;
  esac
  echo "$output"
done

case ":${PATH:-}:" in
  *":$prefix:"*)
    ;;
  *)
    echo "note: $prefix is not on PATH in this shell."
    echo "      Add it with: export PATH=\"$prefix:\$PATH\""
    echo "      To keep it, add that line to ~/.zshrc or ~/.bashrc and open a new shell."
    ;;
esac

echo "Install complete. Run 'uniclaviger --help' to inspect the CLI."
