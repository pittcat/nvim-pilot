"""Single read-only interpretation of generated project metadata and markers."""

from __future__ import annotations

import json
import os
import re
from dataclasses import dataclass
from pathlib import Path
from typing import Any

from nvim_forge.errors import PathSafetyError, ScaffoldConflictError, UsageError
from nvim_forge.scaffolding.manifest import list_templates
from nvim_forge.scaffolding.naming import ProjectNames, normalize_names
from nvim_forge.scaffolding.render import GENERATOR_VERSION

PROJECT_METADATA = ".nvim-forge.json"
METADATA_SCHEMA_VERSION = "1"
NAMES_FIELDS = (
    "project_name",
    "repo_name",
    "namespace",
    "module",
    "plugin_file",
    "command_name",
    "rock_package",
    "entry_module",
)
_NAMESPACE_RE = re.compile(r"^[a-z_][a-z0-9_]*$")
_COMMAND_RE = re.compile(r"^[A-Z][A-Za-z0-9]*$")
_ROCK_RE = re.compile(r"^[a-z0-9][a-z0-9-]*$")

# Marker files that distinguish non-basic templates created without metadata.
TEMPLATE_MARKERS: tuple[tuple[str, str], ...] = (
    ("library", "tests/pure_lua_spec.lua"),
    ("tui", "lua/{namespace}/panel.lua"),
    ("agent", "lua/{namespace}/session.lua"),
    ("rpc", "lua/{namespace}/framing.lua"),
    ("cli", "scripts/mock_cli.lua"),
)


@dataclass(frozen=True)
class ProjectSelection:
    """Resolved template/names selection for an existing project directory."""

    template: str
    names: ProjectNames
    metadata: dict[str, Any] | None
    conflicts: tuple[dict[str, str], ...] = ()
    variant: str | None = None


def metadata_content(
    manifest_id: str,
    names: ProjectNames,
    *,
    generator_version: str = GENERATOR_VERSION,
    variant: str | None = None,
) -> str:
    payload: dict[str, Any] = {
        "schema_version": METADATA_SCHEMA_VERSION,
        "generator": f"nvim-forge {generator_version}",
        "template": manifest_id,
        "project_name": names.project_name,
        "names": names.to_dict(),
    }
    if variant is not None:
        payload["variant"] = variant
    return json.dumps(payload, indent=2, ensure_ascii=False) + "\n"


def _valid_names(names: ProjectNames) -> str | None:
    values = names.to_dict()
    for key in NAMES_FIELDS:
        value = values.get(key)
        if not isinstance(value, str) or not value:
            return f"project metadata is missing complete project names ({key})"
    try:
        normalize_names(names.project_name)
    except PathSafetyError as exc:
        return f"project metadata has an unsafe project name: {exc}"
    if not _NAMESPACE_RE.match(names.namespace):
        return "project metadata has an unsafe Lua namespace"
    if names.module != names.namespace or names.entry_module != names.namespace:
        return "project metadata module fields must match the Lua namespace"
    if not _COMMAND_RE.match(names.command_name):
        return "project metadata has an invalid command name"
    if not _ROCK_RE.match(names.rock_package):
        return "project metadata has an invalid rock package name"
    expected_plugin = f"plugin/{names.namespace}.lua"
    if names.plugin_file != expected_plugin:
        return "project metadata plugin_file does not match the Lua namespace"
    return None


def metadata_names(payload: dict[str, Any]) -> ProjectNames | None:
    names = payload.get("names")
    if not isinstance(names, dict):
        return None
    if not all(isinstance(names.get(key), str) and names[key] for key in NAMES_FIELDS):
        return None
    candidate = ProjectNames(**{key: str(names[key]) for key in NAMES_FIELDS})
    if _valid_names(candidate) is not None:
        return None
    return candidate


def read_project_metadata(root: Path) -> tuple[dict[str, Any] | None, list[dict[str, str]]]:
    """Read and validate ``.nvim-forge.json`` without following unsafe links."""
    path = root / PROJECT_METADATA
    if not os.path.lexists(path):
        return None, []
    if path.is_symlink() or not path.is_file():
        return None, [
            {
                "path": PROJECT_METADATA,
                "kind": "path_type_conflict",
                "message": "project metadata is a symlink or not a regular file",
            }
        ]
    try:
        resolved = path.resolve()
        if not resolved.is_relative_to(root.resolve()):
            raise PathSafetyError("project metadata escapes the project root")
        payload = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, UnicodeDecodeError, json.JSONDecodeError, PathSafetyError) as exc:
        return None, [
            {
                "path": PROJECT_METADATA,
                "kind": "metadata_invalid",
                "message": f"project metadata is not valid JSON: {exc}",
            }
        ]
    if not isinstance(payload, dict):
        return None, [
            {
                "path": PROJECT_METADATA,
                "kind": "metadata_invalid",
                "message": "project metadata must be a JSON object",
            }
        ]
    template_id = payload.get("template")
    available = {manifest.id for manifest in list_templates()}
    if not isinstance(template_id, str) or template_id not in available:
        return None, [
            {
                "path": PROJECT_METADATA,
                "kind": "metadata_invalid",
                "message": "project metadata has an unknown template identifier",
            }
        ]
    names = metadata_names(payload)
    if names is None:
        return None, [
            {
                "path": PROJECT_METADATA,
                "kind": "metadata_invalid",
                "message": "project metadata is missing complete or safe project names",
            }
        ]
    variant = payload.get("variant")
    if variant is not None and (
        not isinstance(variant, str)
        or not variant
        or not all(ch.isalnum() or ch == "_" for ch in variant)
    ):
        return None, [
            {
                "path": PROJECT_METADATA,
                "kind": "metadata_invalid",
                "message": "project metadata has an invalid variant identifier",
            }
        ]
    return payload, []


def template_candidates(root: Path, names: ProjectNames) -> list[str]:
    """Return non-basic template IDs whose marker files exist in ``root``."""
    matches: list[str] = []
    for template_id, pattern in TEMPLATE_MARKERS:
        rel = pattern.format(namespace=names.namespace)
        try:
            candidate = root / rel
            if candidate.is_file() and not candidate.is_symlink():
                resolved = candidate.resolve()
                if resolved.is_relative_to(root.resolve()):
                    matches.append(template_id)
        except OSError:
            continue
    return matches


def detect_template_id(root: Path, names: ProjectNames) -> str:
    """Infer a template for a legacy project; ambiguous markers require --template."""
    matches = template_candidates(root, names)
    if len(matches) > 1:
        raise UsageError(
            "cannot determine template: multiple project markers found ("
            + ", ".join(sorted(matches))
            + ")",
            code="template_ambiguous",
            hint="Re-run with an explicit --template basic|library|tui|agent|rpc|cli.",
        )
    if len(matches) == 1:
        return matches[0]
    return "basic"


def resolve_project_selection(
    root: Path,
    *,
    explicit_template: str | None = None,
    existing_name: str | None = None,
) -> ProjectSelection:
    """Resolve template and names from metadata, explicit input or markers."""
    metadata, conflicts = read_project_metadata(root)
    if explicit_template is not None:
        available = {manifest.id for manifest in list_templates()}
        if explicit_template not in available:
            raise UsageError(
                f"unknown template: {explicit_template!r}",
                hint=f"Available templates: {', '.join(sorted(available))}",
            )
        if metadata is not None and metadata.get("template") != explicit_template:
            raise ScaffoldConflictError(
                "explicit template conflicts with existing project metadata",
                hint=(
                    f"Project metadata records template {metadata.get('template')!r} but "
                    f"--template {explicit_template!r} was requested; no files were written."
                ),
                details={
                    "conflicts": [
                        {
                            "path": PROJECT_METADATA,
                            "kind": "metadata_template_mismatch",
                            "message": (
                                f"metadata template {metadata.get('template')!r} differs from "
                                f"requested template {explicit_template!r}"
                            ),
                        }
                    ],
                    "project_root": str(root),
                },
            )
        template_id = explicit_template
    elif metadata is not None:
        template_id = str(metadata["template"])
    else:
        fallback = existing_name or root.name
        try:
            names = normalize_names(fallback)
        except PathSafetyError:
            names = normalize_names(root.name)
        template_id = detect_template_id(root, names)

    if metadata is not None:
        stored = metadata_names(metadata)
        assert stored is not None
        names = stored
    else:
        fallback = existing_name or root.name
        try:
            names = normalize_names(fallback)
        except PathSafetyError as exc:
            raise UsageError(str(exc), code="project_name_invalid") from exc
    variant = None
    if metadata is not None and isinstance(metadata.get("variant"), str):
        variant = metadata["variant"]
    return ProjectSelection(
        template=template_id,
        names=names,
        metadata=metadata,
        conflicts=tuple(conflicts),
        variant=variant,
    )


__all__ = [
    "METADATA_SCHEMA_VERSION",
    "NAMES_FIELDS",
    "PROJECT_METADATA",
    "TEMPLATE_MARKERS",
    "ProjectSelection",
    "detect_template_id",
    "metadata_content",
    "metadata_names",
    "read_project_metadata",
    "resolve_project_selection",
    "template_candidates",
]
