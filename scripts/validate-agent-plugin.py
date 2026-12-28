#!/usr/bin/env python3
"""Validate the Agent Plugins 1.0.0 + Agent Skills layout of this repository.

Checks:
- plugin.json has the canonical 1.0.0 schema id, name uniclaviger, only
  allowed top-level fields, and no custom skills path.
- .claude-plugin/plugin.json, .claude-plugin/marketplace.json, and
  .agents/plugins/marketplace.json match the root manifest name/version and the
  required marketplace shape.
- package.json is a valid pi package manifest with version/license/author
  metadata, the pi-package keyword, pi.skills: ["./skills"], and repository URL.
- .muse-plugin/plugin.json is a Muse schemaVersion 1 native manifest listing all
  twelve skills with matching paths.
- .codebuddy-plugin/plugin.json and .codebuddy-plugin/marketplace.json are valid
  WorkBuddy Code / CodeBuddy Code manifests with matching name/version/license
  metadata and skills from the repository-root skills/ directory.
- every skills/<name>/SKILL.md has standard frontmatter fields only, a kebab-case
  name matching its directory, a description of 1..=1024 characters, an English
  body, and fewer than 500 lines.
- the install skill's scripts exist, are executable, and contain the expected
  locked release build command and skills-only agent runtime installer options,
  including the orca shared agent skills target, and the plugin docs document
  the Orca shared agent skills installation path.
"""

from __future__ import annotations

import json
import os
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
EXPECTED_PLUGIN_NAME = "uniclaviger"
EXPECTED_VERSION = "0.2.0-beta.1"
EXPECTED_LICENSE = "MIT"
EXPECTED_AUTHOR = "Uniterra Solutions"
EXPECTED_HOMEPAGE = "https://github.com/Uniterra-Solutions/uniclaviger"
EXPECTED_REPOSITORY = "https://github.com/Uniterra-Solutions/uniclaviger"
EXPECTED_ORG_URL = "https://github.com/Uniterra-Solutions"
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
    "uniclaviger-install",
    "uniclaviger-account-binding",
    "uniclaviger-collateral",
    "uniclaviger-debt",
    "uniclaviger-portfolio",
    "uniclaviger-signer",
    "uniclaviger-bridge-precheck",
    "uniclaviger-bridge-approve",
    "uniclaviger-bridge-burn",
    "uniclaviger-bridge-status",
    "uniclaviger-bridge-resume",
    "uniclaviger-bridge-receive",
}
ALLOWED_MUSE_FIELDS = {
    "schemaVersion",
    "name",
    "displayName",
    "version",
    "description",
    "author",
    "compat",
    "capabilities",
}
ALLOWED_MUSE_CAPABILITIES = {
    "skills",
    "commands",
    "hooks",
    "mcpServers",
    "reminders",
}
ALLOWED_CODEBUDDY_PLUGIN_FIELDS = {
    "name",
    "version",
    "description",
    "author",
    "homepage",
    "repository",
    "license",
    "keywords",
    "commands",
    "agents",
    "skills",
    "hooks",
    "mcpServers",
    "outputStyles",
    "lspServers",
    "defaultEnabled",
    "dependencies",
    "experimental",
    "userConfig",
    "channels",
}
ALLOWED_CODEBUDDY_MARKETPLACE_FIELDS = {
    "name",
    "owner",
    "description",
    "version",
    "plugins",
    "allowCrossMarketplaceDependenciesOn",
}
ALLOWED_CODEBUDDY_MARKETPLACE_PLUGIN_FIELDS = {
    "name",
    "source",
    "description",
    "version",
    "author",
    "homepage",
    "repository",
    "license",
    "keywords",
    "category",
    "strict",
    "commands",
    "agents",
    "skills",
    "hooks",
    "mcpServers",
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
    else:
        require_author(problems, "plugin.json", author)
    if manifest.get("license") != EXPECTED_LICENSE:
        problems.append(f"plugin.json: license must be {EXPECTED_LICENSE}")
    if manifest.get("version") != EXPECTED_VERSION:
        problems.append(f"plugin.json: version must be {EXPECTED_VERSION}")
    if manifest.get("homepage") != EXPECTED_HOMEPAGE:
        problems.append(f"plugin.json: homepage must be {EXPECTED_HOMEPAGE}")
    if manifest.get("repository") != EXPECTED_REPOSITORY:
        problems.append(f"plugin.json: repository must be {EXPECTED_REPOSITORY}")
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



def require_string(problems: list[str], label: str, obj: dict, key: str) -> str | None:
    value = obj.get(key)
    if not isinstance(value, str) or not value.strip():
        problems.append(f"{label}: {key} must be a non-empty string")
        return None
    return value


def require_author(
    problems: list[str],
    label: str,
    value: object,
    *,
    require_url: bool = False,
) -> None:
    if not isinstance(value, dict):
        problems.append(f"{label}: author must be an object")
        return
    allowed = {"name", "email", "url"}
    unknown = sorted(set(value) - allowed)
    if unknown:
        problems.append(f"{label}: author has unsupported fields {unknown}")
    if value.get("name") != EXPECTED_AUTHOR:
        problems.append(f"{label}: author.name must be {EXPECTED_AUTHOR!r}")
    if require_url and value.get("url") != EXPECTED_ORG_URL:
        problems.append(f"{label}: author.url must be {EXPECTED_ORG_URL}")
    if "url" in value and value["url"] != EXPECTED_ORG_URL:
        problems.append(f"{label}: author.url must be {EXPECTED_ORG_URL}")


def require_keywords(problems: list[str], label: str, value: object) -> list[str]:
    if not isinstance(value, list) or not all(
        isinstance(item, str) and item.strip() for item in value
    ):
        problems.append(f"{label}: keywords must be an array of non-empty strings")
        return []
    return list(value)


def validate_pi_package(problems: list[str], name: str | None, version: str | None) -> None:
    path = ROOT / "package.json"
    try:
        package = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as exc:
        problems.append(f"package.json: cannot parse ({exc})")
        return
    if not isinstance(package, dict):
        problems.append("package.json: top level must be an object")
        return
    label = "package.json"
    if package.get("name") != name:
        problems.append(f"{label}: name must match plugin.json")
    if package.get("version") != version:
        problems.append(f"{label}: version must match plugin.json")
    require_string(problems, label, package, "description")
    if package.get("license") != EXPECTED_LICENSE:
        problems.append(f"{label}: license must be {EXPECTED_LICENSE}")
    require_author(problems, label, package.get("author"), require_url=True)
    if package.get("homepage") != EXPECTED_HOMEPAGE:
        problems.append(f"{label}: homepage must be {EXPECTED_HOMEPAGE}")
    repository = package.get("repository")
    if isinstance(repository, dict):
        if repository.get("url") not in {
            f"{EXPECTED_REPOSITORY}.git",
            EXPECTED_REPOSITORY,
        }:
            problems.append(f"{label}: repository.url must point to {EXPECTED_REPOSITORY}")
    else:
        problems.append(f"{label}: repository must be an object with a git url")
    keywords = require_keywords(problems, label, package.get("keywords"))
    if "pi-package" not in keywords:
        problems.append(f'{label}: keywords must include "pi-package"')
    pi_manifest = package.get("pi")
    if not isinstance(pi_manifest, dict):
        problems.append(f"{label}: pi must be an object")
    else:
        skills = pi_manifest.get("skills")
        if not isinstance(skills, list) or "./skills" not in skills:
            problems.append(f'{label}: pi.skills must include "./skills"')
        for entry in skills if isinstance(skills, list) else []:
            if not isinstance(entry, str):
                problems.append(f"{label}: pi.skills entries must be strings")
            elif entry.startswith("./") and not (ROOT / entry).is_dir():
                problems.append(f"{label}: pi.skills path does not exist: {entry!r}")
    files = package.get("files")
    if files is not None:
        if not isinstance(files, list) or not all(
            isinstance(item, str) and item.strip() for item in files
        ):
            problems.append(f"{label}: files must be an array of non-empty strings")


def validate_muse_manifest(problems: list[str], name: str | None, version: str | None) -> None:
    path = ROOT / ".muse-plugin" / "plugin.json"
    try:
        manifest = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as exc:
        problems.append(f".muse-plugin/plugin.json: cannot parse ({exc})")
        return
    if not isinstance(manifest, dict):
        problems.append(".muse-plugin/plugin.json: top level must be an object")
        return
    label = ".muse-plugin/plugin.json"
    unknown = sorted(set(manifest) - ALLOWED_MUSE_FIELDS)
    if unknown:
        problems.append(f"{label}: disallowed top-level fields {unknown}")
    if manifest.get("schemaVersion") != 1:
        problems.append(f"{label}: schemaVersion must be 1")
    if manifest.get("name") != name:
        problems.append(f"{label}: name must match plugin.json")
    if manifest.get("version") != version:
        problems.append(f"{label}: version must match plugin.json")
    require_string(problems, label, manifest, "displayName")
    require_string(problems, label, manifest, "description")
    require_author(problems, label, manifest.get("author"))
    compat = manifest.get("compat")
    if not isinstance(compat, dict):
        problems.append(f"{label}: compat must be an object")
    else:
        if compat.get("source") != "native":
            problems.append(f'{label}: compat.source must be "native"')
        if compat.get("manifestDir") != ".muse-plugin":
            problems.append(f'{label}: compat.manifestDir must be ".muse-plugin"')
    capabilities = manifest.get("capabilities")
    if not isinstance(capabilities, dict):
        problems.append(f"{label}: capabilities must be an object")
        return
    unknown_caps = sorted(set(capabilities) - ALLOWED_MUSE_CAPABILITIES)
    if unknown_caps:
        problems.append(f"{label}: disallowed capabilities fields {unknown_caps}")
    for capability in ("commands", "hooks", "mcpServers", "reminders"):
        value = capabilities.get(capability)
        if not isinstance(value, list):
            problems.append(f"{label}: capabilities.{capability} must be an array")
        elif value:
            problems.append(
                f"{label}: capabilities.{capability} must be empty (skills-only plugin)"
            )
    skills = capabilities.get("skills")
    if not isinstance(skills, list):
        problems.append(f"{label}: capabilities.skills must be an array")
        return
    seen: set[str] = set()
    for entry in skills:
        if not isinstance(entry, dict):
            problems.append(f"{label}: capabilities.skills entries must be objects")
            continue
        skill_id = entry.get("id")
        if not isinstance(skill_id, str) or skill_id not in EXPECTED_SKILLS:
            problems.append(f"{label}: unknown or missing skill id {skill_id!r}")
            continue
        if skill_id in seen:
            problems.append(f"{label}: duplicate skill id {skill_id!r}")
        seen.add(skill_id)
        expected_path = f"skills/{skill_id}/SKILL.md"
        if entry.get("path") != expected_path:
            problems.append(f"{label}: skill {skill_id!r} path must be {expected_path!r}")
        elif not (ROOT / expected_path).is_file():
            problems.append(f"{label}: skill path does not exist: {expected_path!r}")
        if entry.get("enabledDefault") is not True:
            problems.append(f"{label}: skill {skill_id!r} enabledDefault must be true")
    missing = sorted(EXPECTED_SKILLS - seen)
    if missing:
        problems.append(f"{label}: capabilities.skills missing {missing}")


def validate_codebuddy_manifests(
    problems: list[str], name: str | None, version: str | None
) -> None:
    plugin_path = ROOT / ".codebuddy-plugin" / "plugin.json"
    try:
        plugin = json.loads(plugin_path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as exc:
        problems.append(f".codebuddy-plugin/plugin.json: cannot parse ({exc})")
    else:
        if not isinstance(plugin, dict):
            problems.append(".codebuddy-plugin/plugin.json: top level must be an object")
        else:
            label = ".codebuddy-plugin/plugin.json"
            unknown = sorted(set(plugin) - ALLOWED_CODEBUDDY_PLUGIN_FIELDS)
            if unknown:
                problems.append(f"{label}: disallowed fields {unknown}")
            if plugin.get("name") != name:
                problems.append(f"{label}: name must match plugin.json")
            if plugin.get("version") != version:
                problems.append(f"{label}: version must match plugin.json")
            require_string(problems, label, plugin, "description")
            require_author(problems, label, plugin.get("author"), require_url=True)
            if plugin.get("homepage") != EXPECTED_HOMEPAGE:
                problems.append(f"{label}: homepage must be {EXPECTED_HOMEPAGE}")
            if plugin.get("repository") != EXPECTED_REPOSITORY:
                problems.append(f"{label}: repository must be {EXPECTED_REPOSITORY}")
            if plugin.get("license") != EXPECTED_LICENSE:
                problems.append(f"{label}: license must be {EXPECTED_LICENSE}")
            require_keywords(problems, label, plugin.get("keywords"))
            if "skills" in plugin and plugin["skills"] not in ("./skills/", ["./skills/"]):
                problems.append(
                    f'{label}: skills must be omitted (root skills/) or "./skills/"'
                )

    marketplace_path = ROOT / ".codebuddy-plugin" / "marketplace.json"
    try:
        marketplace = json.loads(marketplace_path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as exc:
        problems.append(f".codebuddy-plugin/marketplace.json: cannot parse ({exc})")
        return
    if not isinstance(marketplace, dict):
        problems.append(".codebuddy-plugin/marketplace.json: top level must be an object")
        return
    label = ".codebuddy-plugin/marketplace.json"
    unknown = sorted(set(marketplace) - ALLOWED_CODEBUDDY_MARKETPLACE_FIELDS)
    if unknown:
        problems.append(f"{label}: disallowed top-level fields {unknown}")
    if marketplace.get("name") != name:
        problems.append(f"{label}: name must match plugin.json")
    if "version" in marketplace and marketplace.get("version") != version:
        problems.append(f"{label}: version must match plugin.json")
    if "description" in marketplace:
        require_string(problems, label, marketplace, "description")
    require_author(problems, label, marketplace.get("owner"), require_url=True)
    entries = marketplace.get("plugins")
    if not isinstance(entries, list) or len(entries) != 1:
        problems.append(f"{label}: plugins must contain one entry")
        return
    entry = entries[0]
    if not isinstance(entry, dict):
        problems.append(f"{label}: plugin entry must be an object")
        return
    entry_label = f"{label} plugins[0]"
    unknown_entry = sorted(
        set(entry) - ALLOWED_CODEBUDDY_MARKETPLACE_PLUGIN_FIELDS
    )
    if unknown_entry:
        problems.append(f"{entry_label}: disallowed fields {unknown_entry}")
    if entry.get("name") != name:
        problems.append(f"{entry_label}: name mismatch")
    if entry.get("source") != "./":
        problems.append(f'{entry_label}: source must be "./"')
    require_string(problems, entry_label, entry, "description")
    if entry.get("version") != version:
        problems.append(f"{entry_label}: version must match plugin.json")
    if entry.get("license") != EXPECTED_LICENSE:
        problems.append(f"{entry_label}: license must be {EXPECTED_LICENSE}")
    require_author(problems, entry_label, entry.get("author"), require_url=True)
    if entry.get("homepage") != EXPECTED_HOMEPAGE:
        problems.append(f"{entry_label}: homepage must be {EXPECTED_HOMEPAGE}")
    if entry.get("repository") != EXPECTED_REPOSITORY:
        problems.append(f"{entry_label}: repository must be {EXPECTED_REPOSITORY}")
    require_keywords(problems, entry_label, entry.get("keywords"))
    require_string(problems, entry_label, entry, "category")

    unexpected = sorted(
        child.name
        for child in (ROOT / ".codebuddy-plugin").iterdir()
        if child.name not in {"plugin.json", "marketplace.json"}
    )
    if unexpected:
        problems.append(
            f".codebuddy-plugin/: unexpected entries {unexpected}; components must live at the plugin root"
        )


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
    script = ROOT / "skills" / "uniclaviger-install" / "scripts" / "install.sh"
    if not script.is_file():
        problems.append("missing skills/uniclaviger-install/scripts/install.sh")
        return
    if not os.access(script, os.X_OK):
        problems.append("install.sh is not executable")
    text = script.read_text(encoding="utf-8")
    for required in (
        "cargo \"${build_args[@]}\"",
        "build --locked --release --bin uniclaviger",
        "--bin uniclaviger-signer",
        "--version",
    ):
        if required not in text:
            problems.append(f"install.sh missing expected content: {required!r}")
    if "cargo install" in text:
        problems.append("install.sh must not use cargo install (workspace has publish = false)")

    skills_script = (
        ROOT
        / "skills"
        / "uniclaviger-install"
        / "scripts"
        / "install-skills.sh"
    )
    if not skills_script.is_file():
        problems.append("missing skills/uniclaviger-install/scripts/install-skills.sh")
        return
    if not os.access(skills_script, os.X_OK):
        problems.append("install-skills.sh is not executable")
    skills_text = skills_script.read_text(encoding="utf-8")
    for required in (
        "--agent",
        "--skill-agent",
        "--copy",
        "--link",
        "--overwrite",
        "--target-dir",
        "pi|opencode|muse|dsh|workbuddy|orca",
        "opencode",
        "muse",
        "dsh",
        "workbuddy",
        "orca",
        "for item in pi opencode muse dsh workbuddy orca",
        "$HOME/.config/opencode/skills",
        "$HOME/.codebuddy/skills",
        ".agents/skills",
    ):
        if required not in skills_text:
            problems.append(
                f"install-skills.sh missing expected content: {required!r}"
            )
    if "cargo install" in skills_text:
        problems.append("install-skills.sh must not use cargo install")

    for relative, needles in (
        (
            "README.md",
            ("--agent orca", "orca skills installed", "orca-plugin.json"),
        ),
        (
            "docs/agent-plugin.md",
            ("--agent orca", "orca skills installed", "orca-plugin.json"),
        ),
        (
            "skills/uniclaviger-install/SKILL.md",
            ("--agent orca", "orca skills installed", "orca-plugin.json"),
        ),
    ):
        doc = ROOT / relative
        if not doc.is_file():
            problems.append(f"missing Orca installation documentation: {relative}")
            continue
        doc_text = doc.read_text(encoding="utf-8")
        for needle in needles:
            if needle not in doc_text:
                problems.append(
                    f"{relative} missing expected Orca documentation: {needle!r}"
                )


def main() -> int:
    problems: list[str] = []
    name, version = validate_manifest(problems)
    validate_claude_compat(problems, name, version)
    validate_agents_marketplace(problems, name)
    validate_pi_package(problems, name, version)
    validate_muse_manifest(problems, name, version)
    validate_codebuddy_manifests(problems, name, version)
    validate_skills(problems)
    validate_install_script(problems)
    if problems:
        print("\n".join(f"error: {problem}" for problem in problems))
        return 1
    print(
        "ok: plugin.json, pi package.json, Muse manifest, CodeBuddy/WorkBuddy manifests, "
        "Claude/Codex marketplaces, 12 skills, and install scripts pass checks"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
