#!/usr/bin/env bash
# Install the six Kamino Agent Skills into supported agent runtime skill
# directories by symlink or copy, without overwriting existing unconfirmed
# entries.
set -euo pipefail

usage() {
  cat <<'EOF'
usage: install-skills.sh --agent <pi|opencode|muse|dsh|workbuddy|orca|all>
                         [--agent <agent> ...] [--link|--copy] [--overwrite]
                         [--target-dir <dir>] [--repo <checkout>]

Installs the six skills under skills/ into an agent runtime skills directory.

Agents and default target directories:
  pi         ${PI_CODING_AGENT_DIR:-$HOME/.pi/agent}/skills
  opencode   $HOME/.config/opencode/skills
  muse       $HOME/.agents/skills
  dsh        ${DSH_HOME:-$HOME/.dsh}/skills
  workbuddy  $HOME/.codebuddy/skills
  orca       $HOME/.agents/skills (shared agent skills directory read by Orca)
  all        Select pi, opencode, muse, dsh, workbuddy, and orca

Options:
  --agent <name>       Agent runtime to install for; repeatable, or use all.
  --skill-agent <name> Alias for --agent.
  --link               Create one symlink per skill directory (default).
  --copy               Copy each skill directory instead of symlinking.
  --target-dir <dir>   Override the target skills directory; requires exactly
                       one selected agent.
  --repo <dir>         Repository checkout (default: derived from this script)
  --overwrite          Replace existing different entries; without this flag
                       the script asks on a TTY or exits 1 without writing.
  -h, --help           Show this help.

Existing entries pointing at or matching the checkout are left untouched.
muse and orca both default to $HOME/.agents/skills, so selecting both is
idempotent and reports the shared entries as already installed for the second.
This script never edits agent settings, never uses sudo, and never reads or
writes keys, passphrases, or OS keychains.
EOF
}

script_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
repo_dir="$(cd -- "$script_dir/../../.." && pwd)"
mode="link"
mode_set=""
overwrite=0
target_dir=""
selected_agents=""

require_value() {
  if [ "$#" -lt 2 ] || [ -z "$2" ]; then
    echo "error: $1 requires a value" >&2
    exit 2
  fi
}

add_agent() {
  local agent="$1"
  case "$agent" in
    pi|opencode|muse|dsh|workbuddy|orca)
      ;;
    all)
      for item in pi opencode muse dsh workbuddy orca; do
        add_agent "$item"
      done
      return
      ;;
    *)
      echo "error: unsupported agent: $agent (expected pi, opencode, muse, dsh, workbuddy, orca, or all)" >&2
      exit 2
      ;;
  esac
  case " $selected_agents " in
    *" $agent "*) ;;
    *) selected_agents="${selected_agents:+$selected_agents }$agent" ;;
  esac
}

set_mode() {
  local new_mode="$1"
  if [ -n "$mode_set" ] && [ "$mode_set" != "$new_mode" ]; then
    echo "error: --link and --copy are mutually exclusive" >&2
    exit 2
  fi
  mode="$new_mode"
  mode_set="$new_mode"
}

while [ "$#" -gt 0 ]; do
  case "$1" in
    --agent|--skill-agent)
      require_value "$@"
      add_agent "$2"
      shift 2
      ;;
    --link)
      set_mode link
      shift
      ;;
    --copy)
      set_mode copy
      shift
      ;;
    --target-dir)
      require_value "$@"
      target_dir="$2"
      shift 2
      ;;
    --repo)
      require_value "$@"
      repo_dir="$2"
      shift 2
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

if [ -z "$selected_agents" ]; then
  echo "error: select at least one agent with --agent <pi|opencode|muse|dsh|workbuddy|orca|all>" >&2
  usage >&2
  exit 2
fi

if [ ! -d "$repo_dir/skills" ]; then
  echo "error: not a kamino-agent-plugin checkout (missing skills/): $repo_dir" >&2
  exit 1
fi

skills=""
for skill_path in "$repo_dir"/skills/*; do
  [ -d "$skill_path" ] || continue
  skill_name="${skill_path##*/}"
  case "$skill_name" in
    .*|scripts) continue ;;
  esac
  if [ -f "$skill_path/SKILL.md" ]; then
    skills="${skills:+$skills }$skill_name"
  fi
done

if [ -z "$skills" ]; then
  echo "error: no skills with SKILL.md found under $repo_dir/skills" >&2
  exit 1
fi

agent_count=0
for agent in $selected_agents; do
  agent_count=$((agent_count + 1))
done
if [ -n "$target_dir" ] && [ "$agent_count" -ne 1 ]; then
  echo "error: --target-dir requires exactly one selected agent" >&2
  exit 2
fi

if [ -z "${HOME:-}" ] && { [ -z "$target_dir" ] || [ -z "${PI_CODING_AGENT_DIR:-}" ] || [ -z "${DSH_HOME:-}" ]; }; then
  echo "error: HOME must be set for default agent skill paths" >&2
  exit 1
fi

target_for_agent() {
  local agent="$1"
  if [ -n "$target_dir" ]; then
    printf '%s\n' "$target_dir"
    return
  fi
  case "$agent" in
    pi)
      printf '%s\n' "${PI_CODING_AGENT_DIR:-$HOME/.pi/agent}/skills"
      ;;
    opencode)
      printf '%s\n' "$HOME/.config/opencode/skills"
      ;;
    muse)
      printf '%s\n' "$HOME/.agents/skills"
      ;;
    dsh)
      printf '%s\n' "${DSH_HOME:-$HOME/.dsh}/skills"
      ;;
    workbuddy)
      printf '%s\n' "$HOME/.codebuddy/skills"
      ;;
    orca)
      printf '%s\n' "$HOME/.agents/skills"
      ;;
  esac
}

entry_matches_source() {
  local source="$1"
  local dest="$2"
  if [ "$mode" = "link" ]; then
    [ -L "$dest" ] && [ "$(readlink "$dest")" = "$source" ]
  else
    [ -d "$dest" ] && [ ! -L "$dest" ] && diff -r "$source" "$dest" >/dev/null 2>&1
  fi
}

conflicts=""
for agent in $selected_agents; do
  dest_dir="$(target_for_agent "$agent")"
  for skill in $skills; do
    source="$repo_dir/skills/$skill"
    dest="$dest_dir/$skill"
    if [ -L "$dest" ] || [ -e "$dest" ]; then
      if ! entry_matches_source "$source" "$dest"; then
        conflicts="${conflicts}${agent}:$dest"$'\n'
      fi
    fi
  done
done

if [ -n "$conflicts" ] && [ "$overwrite" -ne 1 ]; then
  if [ -t 0 ]; then
    printf 'Existing different entries:\n%sOverwrite them? [y/N] ' "$conflicts" >&2
    read -r answer || answer=""
    case "$answer" in
      y|Y|yes|YES) overwrite=1 ;;
      *)
        echo "error: not overwriting existing entries; nothing was installed." >&2
        exit 1
        ;;
    esac
  else
    printf 'error: existing different entries; re-run with --overwrite only after confirming replacement:\n%s' "$conflicts" >&2
    exit 1
  fi
fi

tmp=""
trap 'if [ -n "${tmp:-}" ]; then rm -rf "$tmp"; fi' EXIT

for agent in $selected_agents; do
  dest_dir="$(target_for_agent "$agent")"
  mkdir -p "$dest_dir"
  installed_count=0
  for skill in $skills; do
    source="$repo_dir/skills/$skill"
    dest="$dest_dir/$skill"
    if [ -L "$dest" ] || [ -e "$dest" ]; then
      if entry_matches_source "$source" "$dest"; then
        echo "Already installed for $agent: $dest"
        continue
      fi
      rm -rf -- "$dest"
    fi
    if [ "$mode" = "link" ]; then
      ln -s "$source" "$dest"
      echo "Linked for $agent: $dest -> $source"
    else
      tmp="$dest_dir/.$skill.tmp.$$"
      rm -rf -- "$tmp"
      cp -R "$source" "$tmp"
      mv "$tmp" "$dest"
      tmp=""
      echo "Copied for $agent: $dest"
    fi
    installed_count=$((installed_count + 1))
  done
  if [ "$installed_count" -gt 0 ]; then
    echo "Installed $installed_count skill(s) for $agent into $dest_dir"
  else
    echo "All selected skills for $agent are already installed in $dest_dir"
  fi
done
