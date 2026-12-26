#!/usr/bin/env python3
"""Validate the Agent Plugins 1.0.0 + Agent Skills layout of this repository.

Checks:
- plugin.json has the canonical 1.0.0 schema id, name kamino-agent-plugin, only
  allowed top-level fields, and no custom skills path.
- .claude-plugin/plugin.json, .claude-plugin/marketplace.json, and
  .agents/plugins/marketplace.json match the root manifest name/version and the
  required marketplace shape.
- every skills/<name>/SKILL.md has standard frontmatter fields only, a kebab-case
  name matching its directory, a description of 1..=1024 characters, an English
  body, and fewer than 500 lines.
- the install skill's script exists, is executable, and contains the expected
  locked release build command.
"""

from __future__ import annotations

import json
import os
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
EXPECTED_PLUGIN_NAME = "kamino-agent-plugin"
EXPECTED_SCHEMA = "https://agent-plugins.org/schemas/1.0.0/plugin.schema.json"
NAME_RE = re.compile(r"^[a-z0-9]+(?:-[a-z0-9]+)*$")
CJK_RE = re.compile(r"[\u3000-\u303f\u3400-\u4dbf\u4e00-\u9fff\uf900-\ufaff\uff00-\uffef]")

ALLOWED_MANIFEST_FIELDS = {
    "$schema",
    "name",
    "version",
    "description",
    "author",
    "homepage",
    "repository",
    "license",
    "keywords",
    "extensions",
}
ALLOWED_FRONTMATTER_FIELDS = {
    "name",
    "description",
    "license",
    "compatibility",
    "metadata",
    "allowed-tools",
}
EXPECTED_SKILLS = {
    "kamino-agent-install",
    "kamino-account-binding",
    "kamino-collateral",
    "kamino-debt",
    "kamino-portfolio",
    "kamino-signer",
}


def parse_frontmatter(text: str) -> tuple[dict[str, object], str, list[str]]:
    problems: list[str] = []
    if not text.startswith("---\n"):
        return {}, text, ["missing YAML frontmatter opening ---"]
    close = text.find("\n---", 4)
    if close == -1:
        return {}, text, ["unterminated YAML frontmatter"]
    head = text[4:close]
    body_start = text.find("\n", close + 1)
    body = "" if body_start == -1 else text[body_start + 1 :]
    data: dict[str, object] = {}
    current_map: dict[str, str] | None = None
    for raw_line in head.splitlines():
        if not raw_line.strip() or raw_line.lstrip().startswith("#"):
            continue
        if raw_line[:1].isspace():
            if current_map is None:
                problems.append(f"nested frontmatter without a mapping key: {raw_line!r}")
                continue
            key, sep, value = raw_line.strip().partition(":")
            if not sep or not key.strip():
                problems.append(f"invalid nested frontmatter line: {raw_line!r}")
                continue
            current_map[key.strip()] = value.strip().strip('"').strip("'")
            continue
        key, sep, value = raw_line.partition(":")
        if not sep or not key.strip():
            problems.append(f"invalid frontmatter line: {raw_line!r}")
            continue
        key = key.strip()
        value = value.strip()
        if value == "":
            current_map = {}
            data[key] = current_map
        else:
            current_map = None
            data[key] = value.strip('"').strip("'")
    return data, body, problems


def validate_manifest(problems: list[str]) -> tuple[str | None, str | None]:
    path = ROOT / "plugin.json"
    try:
        manifest = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as exc:
        problems.append(f"plugin.json: cannot parse ({exc})")
        return None, None
    if not isinstance(manifest, dict):
        problems.append("plugin.json: top level must be an object")
        return None, None
    unknown = sorted(set(manifest) - ALLOWED_MANIFEST_FIELDS)
    if unknown:
        problems.append(f"plugin.json: disallowed top-level fields {unknown}")
    if manifest.get("$schema") != EXPECTED_SCHEMA:
        problems.append(f"plugin.json: $schema must be {EXPECTED_SCHEMA}")
    name = manifest.get("name")
    if name != EXPECTED_PLUGIN_NAME:
        problems.append(
            f"plugin.json: name must be {EXPECTED_PLUGIN_NAME!r}, got {name!r}"
        )
    if "skills" in manifest:
        problems.append("plugin.json: must not declare a skills path field")
    for key in ("version", "description"):
        if not isinstance(manifest.get(key), str) or not manifest[key].strip():
            problems.append(f"plugin.json: {key} must be a non-empty string")
    author = manifest.get("author")
    if not isinstance(author, dict) or not isinstance(author.get("name"), str):
        problems.append("plugin.json: author must be an object with name")
    elif set(author) - {"name", "email", "url"}:
        problems.append("plugin.json: author has unsupported fields")
    keywords = manifest.get("keywords")
    if not isinstance(keywords, list) or not all(
        isinstance(item, str) and item.strip() for item in keywords
    ):
        problems.append("plugin.json: keywords must be an array of non-empty strings")
    return str(name), str(manifest.get("version"))


def validate_claude_compat(problems: list[str], name: str | None, version: str | None) -> None:
    plugin_path = ROOT / ".claude-plugin" / "plugin.json"
    try:
        plugin = json.loads(plugin_path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as exc:
        problems.append(f".claude-plugin/plugin.json: cannot parse ({exc})")
    else:
        if plugin.get("name") != name:
            problems.append(".claude-plugin/plugin.json: name must match plugin.json")
        if plugin.get("version") != version:
            problems.append(".claude-plugin/plugin.json: version must match plugin.json")
        for key in ("description", "author", "repository"):
            if key not in plugin:
                problems.append(f".claude-plugin/plugin.json: missing {key}")

    marketplace_path = ROOT / ".claude-plugin" / "marketplace.json"
    try:
        marketplace = json.loads(marketplace_path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as exc:
        problems.append(f".claude-plugin/marketplace.json: cannot parse ({exc})")
    else:
        if not isinstance(marketplace.get("name"), str) or not marketplace["name"]:
            problems.append(".claude-plugin/marketplace.json: missing name")
        owner = marketplace.get("owner")
        if not isinstance(owner, dict) or not isinstance(owner.get("name"), str):
            problems.append(".claude-plugin/marketplace.json: missing owner.name")
        entries = marketplace.get("plugins")
        if not isinstance(entries, list) or len(entries) != 1:
            problems.append(".claude-plugin/marketplace.json: plugins must contain one entry")
        else:
            entry = entries[0]
            if not isinstance(entry, dict):
                problems.append(".claude-plugin/marketplace.json: plugin entry must be an object")
            else:
                if entry.get("name") != name:
                    problems.append(".claude-plugin/marketplace.json: plugin name mismatch")
                if entry.get("source") != "./":
                    problems.append('.claude-plugin/marketplace.json: source must be "./"')
                if entry.get("version") != version:
                    problems.append(".claude-plugin/marketplace.json: plugin version mismatch")


def validate_agents_marketplace(problems: list[str], name: str | None) -> None:
    path = ROOT / ".agents" / "plugins" / "marketplace.json"
    try:
        marketplace = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as exc:
        problems.append(f".agents/plugins/marketplace.json: cannot parse ({exc})")
        return
    if not isinstance(marketplace.get("name"), str) or not marketplace["name"]:
        problems.append(".agents/plugins/marketplace.json: missing name")
    owner = marketplace.get("owner")
    if not isinstance(owner, dict) or not isinstance(owner.get("name"), str):
        problems.append(".agents/plugins/marketplace.json: missing owner.name")
    entries = marketplace.get("plugins")
    if not isinstance(entries, list) or len(entries) != 1:
        problems.append(".agents/plugins/marketplace.json: plugins must contain one entry")
        return
    entry = entries[0]
    if not isinstance(entry, dict):
        problems.append(".agents/plugins/marketplace.json: plugin entry must be an object")
        return
    if entry.get("name") != name:
        problems.append(".agents/plugins/marketplace.json: plugin name mismatch")
    source = entry.get("source")
    if not isinstance(source, dict) or source.get("path") != "./":
        problems.append('.agents/plugins/marketplace.json: source.path must be "./"')
    policy = entry.get("policy")
    if (
        not isinstance(policy, dict)
        or not isinstance(policy.get("installation"), str)
        or not isinstance(policy.get("authentication"), str)
    ):
        problems.append(
            ".agents/plugins/marketplace.json: policy.installation and policy.authentication are required"
        )
    if not isinstance(entry.get("category"), str) or not entry["category"]:
        problems.append(".agents/plugins/marketplace.json: missing category")


def validate_skills(problems: list[str]) -> None:
    skills_dir = ROOT / "skills"
    if not skills_dir.is_dir():
        problems.append("missing skills/ directory")
        return
    skill_dirs = sorted(
        child.name
        for child in skills_dir.iterdir()
        if child.is_dir() and not child.name.startswith(".")
    )
    found = set(skill_dirs)
    missing = sorted(EXPECTED_SKILLS - found)
    extra = sorted(found - EXPECTED_SKILLS)
    if missing:
        problems.append(f"skills/: missing expected skills {missing}")
    if extra:
        problems.append(f"skills/: unexpected skills {extra}")
    seen_names: set[str] = set()
    for directory in skill_dirs:
        skill_md = skills_dir / directory / "SKILL.md"
        if not skill_md.is_file():
            problems.append(f"skills/{directory}: missing SKILL.md")
            continue
        text = skill_md.read_text(encoding="utf-8")
        frontmatter, body, fm_problems = parse_frontmatter(text)
        for issue in fm_problems:
            problems.append(f"skills/{directory}/SKILL.md: {issue}")
        unknown = sorted(set(frontmatter) - ALLOWED_FRONTMATTER_FIELDS)
        if unknown:
            problems.append(
                f"skills/{directory}/SKILL.md: non-standard frontmatter fields {unknown}"
            )
        name = frontmatter.get("name")
        if not isinstance(name, str) or not name:
            problems.append(f"skills/{directory}/SKILL.md: frontmatter missing name")
        else:
            if name != directory:
                problems.append(
                    f"skills/{directory}/SKILL.md: name {name!r} does not match directory"
                )
            if not NAME_RE.match(name) or len(name) > 64:
                problems.append(
                    f"skills/{directory}/SKILL.md: name must be lowercase kebab-case of 1..=64 characters"
                )
            if name in seen_names:
                problems.append(f"skills/{directory}/SKILL.md: duplicate name {name!r}")
            seen_names.add(name)
        description = frontmatter.get("description")
        if not isinstance(description, str) or not description.strip():
            problems.append(f"skills/{directory}/SKILL.md: frontmatter missing description")
        elif len(description) > 1024:
            problems.append(
                f"skills/{directory}/SKILL.md: description exceeds 1024 characters"
            )
        for field in ("compatibility", "license"):
            value = frontmatter.get(field)
            if value is not None and (not isinstance(value, str) or not value.strip()):
                problems.append(f"skills/{directory}/SKILL.md: {field} must be non-empty text")
        metadata = frontmatter.get("metadata")
        if metadata is not None and not isinstance(metadata, dict):
            problems.append(f"skills/{directory}/SKILL.md: metadata must be a mapping")
        if not body.strip():
            problems.append(f"skills/{directory}/SKILL.md: missing body")
        if CJK_RE.search(text):
            problems.append(f"skills/{directory}/SKILL.md: must be written in English (found CJK text)")
        line_count = len(text.splitlines())
        if line_count >= 500:
            problems.append(
                f"skills/{directory}/SKILL.md: has {line_count} lines; keep it under 500"
            )
        if not (skills_dir / directory / "SKILL.md").is_file():
            problems.append(f"skills/{directory}: missing main SKILL.md")


def validate_install_script(problems: list[str]) -> None:
    script = ROOT / "skills" / "kamino-agent-install" / "scripts" / "install.sh"
    if not script.is_file():
        problems.append("missing skills/kamino-agent-install/scripts/install.sh")
        return
    if not os.access(script, os.X_OK):
        problems.append("install.sh is not executable")
    text = script.read_text(encoding="utf-8")
    for required in (
        "cargo \"${build_args[@]}\"",
        "build --locked --release --bin kamino-agent",
        "--bin kamino-signer",
        "--version",
    ):
        if required not in text:
            problems.append(f"install.sh missing expected content: {required!r}")
    if "cargo install" in text:
        problems.append("install.sh must not use cargo install (workspace has publish = false)")


def main() -> int:
    problems: list[str] = []
    name, version = validate_manifest(problems)
    validate_claude_compat(problems, name, version)
    validate_agents_marketplace(problems, name)
    validate_skills(problems)
    validate_install_script(problems)
    if problems:
        print("\n".join(f"error: {problem}" for problem in problems))
        return 1
    print(
        "ok: plugin.json, marketplace manifests, 6 skills, and install script pass Agent Plugins 1.0.0 checks"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
