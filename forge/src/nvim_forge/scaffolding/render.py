"""Render templates with Jinja2 StrictUndefined and validate output manifests."""

from __future__ import annotations

import re
from dataclasses import dataclass
from pathlib import Path
from typing import Any

from jinja2 import BaseLoader, Environment, StrictUndefined, TemplateNotFound

from nvim_forge.errors import TemplateError, UsageError
from nvim_forge.paths import validate_relative_path
from nvim_forge.scaffolding.manifest import TemplateManifest, read_template_source
from nvim_forge.scaffolding.naming import ProjectNames

GENERATOR_VERSION = "0.1.0"
DEFAULT_VERSION = "0.1.0"
_RESIDUE_RE = re.compile(r"\{\{|\{%|\{#")


@dataclass(frozen=True)
class RenderedFile:
    path: str
    content: str
    role: str

    def to_dict(self) -> dict[str, str]:
        return {"path": self.path, "role": self.role}


@dataclass(frozen=True)
class RenderedProject:
    manifest: TemplateManifest
    names: ProjectNames
    context: dict[str, Any]
    files: tuple[RenderedFile, ...]

    def to_manifest_dict(self) -> dict[str, Any]:
        return {
            "template": self.manifest.id,
            "schema_version": self.manifest.schema_version,
            "project_name": self.names.project_name,
            "namespace": self.names.namespace,
            "entry_module": self.names.entry_module,
            "command_name": self.names.command_name,
            "rock_package": self.names.rock_package,
            "files": [item.to_dict() for item in self.files],
        }


def _normalize_text(text: str) -> str:
    text = text.replace("\r\n", "\n").replace("\r", "\n")
    if text and not text.endswith("\n"):
        text += "\n"
    return text


def build_context(
    manifest: TemplateManifest,
    names: ProjectNames,
    *,
    generator_version: str = GENERATOR_VERSION,
    version: str = DEFAULT_VERSION,
    extra: dict[str, Any] | None = None,
) -> dict[str, Any]:
    context: dict[str, Any] = {
        "project_name": names.project_name,
        "repo_name": names.repo_name,
        "namespace": names.namespace,
        "module": names.module,
        "plugin_file": names.plugin_file,
        "command_name": names.command_name,
        "rock_package": names.rock_package,
        "entry_module": names.entry_module,
        "template_id": manifest.id,
        "template_description": manifest.description,
        "min_nvim": manifest.min_nvim,
        "lua_constraint": manifest.lua_constraint,
        "capabilities": list(manifest.capabilities),
        "version": version,
        "generator_version": generator_version,
    }
    if manifest.template_vars:
        context.update(manifest.template_vars)
    if extra:
        context.update(extra)
    return context


def render_project(
    manifest: TemplateManifest,
    names: ProjectNames,
    *,
    generator_version: str = GENERATOR_VERSION,
    version: str = DEFAULT_VERSION,
    variant: str | None = None,
    extra_context: dict[str, Any] | None = None,
) -> RenderedProject:
    """Render all files in memory and verify manifest/path/text invariants."""
    extra = dict(extra_context or {})
    if variant is not None:
        extra.setdefault("variant", variant)
    context = build_context(
        manifest, names, generator_version=generator_version, version=version, extra=extra
    )
    entries = list(manifest.files)
    if variant is not None:
        entries.extend(manifest.variant(variant).files)
    template_sources: dict[str, str] = {}
    for entry in entries:
        if entry.source not in template_sources:
            source = read_template_source(manifest.id, entry.source)
            template_sources[entry.source] = _normalize_text(source)

    class _TemplateLoader(BaseLoader):
        def __init__(self, template_id: str, sources: dict[str, str]) -> None:
            self.template_id = template_id
            self.sources = sources

        def get_source(self, environment: Environment, template: str) -> tuple[str, None, Any]:
            if template not in self.sources:
                try:
                    source_text = read_template_source(self.template_id, template)
                except UsageError as exc:
                    raise TemplateNotFound(template) from exc
                self.sources[template] = _normalize_text(source_text)
            return self.sources[template], None, lambda: True

    env = Environment(
        loader=_TemplateLoader(manifest.id, template_sources),
        undefined=StrictUndefined,
        autoescape=False,  # noqa: S701 - generates code/config text, not HTML
        keep_trailing_newline=True,
        trim_blocks=False,
        lstrip_blocks=False,
        newline_sequence="\n",
    )
    outputs: list[RenderedFile] = []
    seen: dict[str, str] = {}
    home_marker = str(Path.home())
    for entry in entries:
        try:
            output_path = env.from_string(entry.output).render(**context)
            rendered = env.get_template(entry.source).render(**context)
        except Exception as exc:
            raise TemplateError(
                f"failed to render template {manifest.id} ({entry.source}): {exc}"
            ) from exc
        validate_relative_path(output_path)
        content = _normalize_text(rendered)
        if not content:
            raise TemplateError(f"rendered file is empty: {output_path}")
        residual = _RESIDUE_RE.search(content)
        if residual:
            snippet = content[max(0, residual.start() - 20) : residual.end() + 20].replace(
                "\n", " "
            )
            raise TemplateError(f"template variable residue in {output_path}: {snippet!r}")
        if home_marker and home_marker != "/" and home_marker in content:
            raise TemplateError(f"rendered file {output_path} contains a hardcoded home path")
        if output_path in seen:
            raise TemplateError(
                "duplicate rendered output path "
                f"{output_path} from {seen[output_path]} and {entry.source}"
            )
        seen[output_path] = entry.source
        outputs.append(RenderedFile(path=output_path, content=content, role=entry.role))

    paths = {item.path for item in outputs}
    expected_entry = f"lua/{names.namespace}/init.lua"
    if expected_entry not in paths:
        raise TemplateError(f"template {manifest.id} did not render entry module {expected_entry}")
    if manifest.features.get("plugin_entry", True) and names.plugin_file not in paths:
        raise TemplateError(
            f"template {manifest.id} did not render plugin entry {names.plugin_file}"
        )
    for rule_path in manifest.rules:
        rendered_rule = rule_path.replace("{{ namespace }}", names.namespace)
        if rendered_rule not in paths and not any(p.startswith(rendered_rule) for p in paths):
            raise TemplateError(f"template {manifest.id} missing declared rule file {rule_path}")
    return RenderedProject(manifest=manifest, names=names, context=context, files=tuple(outputs))
