"""Template manifest loading from packaged resources."""

from __future__ import annotations

import json
from dataclasses import dataclass, field
from importlib.resources import files
from importlib.resources.abc import Traversable
from typing import Any

from nvim_forge.errors import UsageError
from nvim_forge.paths import validate_relative_path

MANIFEST_SCHEMA_VERSION = "1"
VALID_ROLES = {"implementation", "engineering", "config"}
TEMPLATES_PACKAGE = "nvim_forge.templates"


@dataclass(frozen=True)
class TemplateFile:
    source: str
    output: str
    role: str


@dataclass(frozen=True)
class TemplateVariant:
    """An explicit optional variant adding rendered files to a template."""

    name: str
    description: str
    files: tuple[TemplateFile, ...]

    def to_public_dict(self) -> dict[str, Any]:
        return {
            "description": self.description,
            "files": [{"output": item.output, "role": item.role} for item in self.files],
        }


@dataclass(frozen=True)
class TemplateManifest:
    schema_version: str
    id: str
    description: str
    min_nvim: str
    lua_constraint: str
    entry_module: str
    capabilities: tuple[str, ...]
    requirements: dict[str, Any]
    files: tuple[TemplateFile, ...]
    mcp_files: tuple[str, ...]
    mcp_skill_dirs: tuple[str, ...]
    rules: tuple[str, ...]
    features: dict[str, Any]
    template_vars: dict[str, Any]
    variants: dict[str, TemplateVariant] = field(default_factory=dict)

    def variant(self, name: str) -> TemplateVariant:
        try:
            return self.variants[name]
        except KeyError as exc:
            available = ", ".join(sorted(self.variants)) or "(none)"
            raise UsageError(
                f"template {self.id!r} does not support variant {name!r}",
                code="variant_unsupported",
                hint=f"Available variants for {self.id}: {available}",
            ) from exc

    def to_public_dict(self) -> dict[str, Any]:
        public: dict[str, Any] = {
            "schema_version": self.schema_version,
            "id": self.id,
            "description": self.description,
            "min_nvim": self.min_nvim,
            "lua": self.lua_constraint,
            "entry_module": self.entry_module,
            "capabilities": list(self.capabilities),
            "requirements": dict(self.requirements),
            "files": [{"output": item.output, "role": item.role} for item in self.files],
            "mcp_files": list(self.mcp_files),
            "mcp_skill_dirs": list(self.mcp_skill_dirs),
            "rules": list(self.rules),
            "features": dict(self.features),
        }
        if self.variants:
            public["variants"] = {
                name: variant.to_public_dict() for name, variant in sorted(self.variants.items())
            }
        return public


def _templates_root() -> Traversable:
    return files(TEMPLATES_PACKAGE)


def _read_manifest(template_dir: Traversable) -> TemplateManifest:
    manifest_path = template_dir.joinpath("manifest.json")
    try:
        raw = json.loads(manifest_path.read_text(encoding="utf-8"))
    except FileNotFoundError as exc:  # pragma: no cover - packaged resource error
        raise UsageError(f"template manifest missing: {template_dir.name}") from exc
    except json.JSONDecodeError as exc:
        raise UsageError(f"invalid template manifest for {template_dir.name}: {exc}") from exc
    required = {
        "schema_version",
        "id",
        "description",
        "min_nvim",
        "lua",
        "entry_module",
        "capabilities",
        "requirements",
        "files",
    }
    missing = sorted(required - set(raw))
    if missing:
        raise UsageError(
            f"template {template_dir.name} manifest missing keys: {', '.join(missing)}"
        )
    if str(raw["schema_version"]) != MANIFEST_SCHEMA_VERSION:
        raise UsageError(f"unsupported template manifest schema_version: {raw['schema_version']!r}")

    def parse_files(entries: Any, label: str) -> list[TemplateFile]:
        items: list[TemplateFile] = []
        if not isinstance(entries, list):
            raise UsageError(f"template {template_dir.name} {label} must be a list")
        for entry in entries:
            if not isinstance(entry, dict):
                raise UsageError(f"template {template_dir.name} has an invalid {label} entry")
            source = str(entry.get("source", ""))
            output = str(entry.get("output", ""))
            role = str(entry.get("role", "engineering"))
            if not source or not output:
                raise UsageError(f"template {template_dir.name} has an incomplete file entry")
            validate_relative_path(source)
            validate_relative_path(output.replace("{{ namespace }}", "placeholder"))
            if "{{" in output and "{{ namespace }}" not in output:
                raise UsageError(f"unsupported placeholder in output path: {output!r}")
            if role not in VALID_ROLES:
                raise UsageError(f"unsupported file role {role!r} in template {template_dir.name}")
            items.append(TemplateFile(source=source, output=output, role=role))
        return items

    file_items = parse_files(raw["files"], "files")
    if not file_items:
        raise UsageError(f"template {template_dir.name} has no files")
    variants: dict[str, TemplateVariant] = {}
    raw_variants = raw.get("variants", {})
    if not isinstance(raw_variants, dict):
        raise UsageError(f"template {template_dir.name} variants must be an object")
    for name, body in raw_variants.items():
        if (
            not isinstance(name, str)
            or not name
            or not all(ch.isalnum() or ch == "_" for ch in name)
        ):
            raise UsageError(f"invalid variant name {name!r} in template {template_dir.name}")
        if not isinstance(body, dict):
            raise UsageError(f"variant {name!r} in template {template_dir.name} must be an object")
        description = str(body.get("description", ""))
        if not description:
            raise UsageError(f"variant {name!r} in template {template_dir.name} lacks description")
        variant_files = parse_files(body.get("files", []), f"variants.{name}.files")
        if not variant_files:
            raise UsageError(f"variant {name!r} in template {template_dir.name} has no files")
        variants[name] = TemplateVariant(
            name=name, description=description, files=tuple(variant_files)
        )
    return TemplateManifest(
        schema_version=str(raw["schema_version"]),
        id=str(raw["id"]),
        description=str(raw["description"]),
        min_nvim=str(raw["min_nvim"]),
        lua_constraint=str(raw["lua"]),
        entry_module=str(raw["entry_module"]),
        capabilities=tuple(str(item) for item in raw["capabilities"]),
        requirements=dict(raw["requirements"]),
        files=tuple(file_items),
        mcp_files=tuple(str(item) for item in raw.get("mcp_files", [])),
        mcp_skill_dirs=tuple(str(item) for item in raw.get("mcp_skill_dirs", [])),
        rules=tuple(str(item) for item in raw.get("rules", [])),
        features=dict(raw.get("features", {})),
        template_vars=dict(raw.get("template_vars", {})),
        variants=variants,
    )


def list_templates() -> list[TemplateManifest]:
    """Return all packaged templates in sorted ID order."""
    root = _templates_root()
    manifests: list[TemplateManifest] = []
    for entry in root.iterdir():
        if entry.is_dir() and entry.joinpath("manifest.json").is_file():
            manifests.append(_read_manifest(entry))
    return sorted(manifests, key=lambda item: item.id)


def load_template(template_id: str) -> TemplateManifest:
    available = {manifest.id: manifest for manifest in list_templates()}
    if template_id not in available:
        raise UsageError(
            f"unknown template: {template_id!r}",
            hint=f"Available templates: {', '.join(sorted(available)) or '(none)'}",
        )
    return available[template_id]


def read_template_source(template_id: str, source: str) -> str:
    rel = validate_relative_path(source)
    if rel.parts[0] == "shared":
        target = _templates_root().joinpath("_shared", *rel.parts[1:])
    else:
        target = _templates_root().joinpath(template_id, *rel.parts)
    try:
        return target.read_text(encoding="utf-8")
    except FileNotFoundError as exc:
        raise UsageError(f"template {template_id} is missing source file: {source}") from exc
