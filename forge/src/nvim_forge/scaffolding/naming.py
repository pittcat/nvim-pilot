"""Normalize project identifiers into repo, Lua namespace, command and rock names."""

from __future__ import annotations

import re
from dataclasses import dataclass

from nvim_forge.errors import PathSafetyError
from nvim_forge.paths import validate_project_name

_ASCII_NS_RE = re.compile(r"^[a-z_][a-z0-9_]*$")
_ASCII_ALNUM_RE = re.compile(r"[^a-z0-9]+")


@dataclass(frozen=True)
class ProjectNames:
    """All derived names for a generated project; shown to users before writing."""

    project_name: str
    repo_name: str
    namespace: str
    module: str
    plugin_file: str
    command_name: str
    rock_package: str
    entry_module: str

    def to_dict(self) -> dict[str, str]:
        return {
            "project_name": self.project_name,
            "repo_name": self.repo_name,
            "namespace": self.namespace,
            "module": self.module,
            "plugin_file": self.plugin_file,
            "command_name": self.command_name,
            "rock_package": self.rock_package,
            "entry_module": self.entry_module,
        }


def _strip_nvim_suffix(name: str) -> str:
    base = name[: -len(".nvim")] if name.lower().endswith(".nvim") else name
    if not base:
        raise PathSafetyError(
            f"project name {name!r} has no usable stem",
            hint="Use a name such as 'my-plugin' or 'my-plugin.nvim'.",
        )
    return base


def normalize_names(project_name: str) -> ProjectNames:
    """Validate ``project_name`` and derive all project identifiers.

    Repo/project name keeps the user input (including an optional ``.nvim``
    suffix). The Lua namespace is lower snake case composed of ASCII letters,
    digits and underscores. The Vim user command is PascalCase ending in
    ``Status``. The LuaRocks package name is lowercase kebab case.
    """
    validate_project_name(project_name)
    base = _strip_nvim_suffix(project_name)

    if not base.isascii():
        raise PathSafetyError(
            f"project name {project_name!r} must be ASCII for generated Lua identifiers",
            hint="Use ASCII letters, digits, '.', '_' or '-' (Unicode is allowed in parent paths).",
        )

    namespace = base.lower().replace("-", "_").replace(".", "_")
    namespace = re.sub(r"_+", "_", namespace).strip("_")
    if not namespace:
        raise PathSafetyError(f"project name {project_name!r} produces an empty Lua namespace")
    if namespace[0].isdigit():
        namespace = "nvim_" + namespace
    if not _ASCII_NS_RE.match(namespace):
        raise PathSafetyError(
            f"cannot derive a valid Lua namespace from {project_name!r}: {namespace!r}"
        )

    parts = [part for part in re.split(r"[-_.]+", base) if part]
    command_stem = "".join(part[:1].upper() + part[1:].lower() for part in parts)
    if not command_stem or not command_stem[0].isalpha():
        raise PathSafetyError(
            f"cannot derive a valid Vim user command from {project_name!r}",
            hint="Start the name with an ASCII letter.",
        )
    command_name = f"{command_stem}Status"

    rock_package = _ASCII_ALNUM_RE.sub("-", base.lower()).strip("-")
    if not rock_package:
        raise PathSafetyError(f"cannot derive a valid LuaRocks package name from {project_name!r}")

    return ProjectNames(
        project_name=project_name,
        repo_name=project_name,
        namespace=namespace,
        module=namespace,
        plugin_file=f"plugin/{namespace}.lua",
        command_name=command_name,
        rock_package=rock_package,
        entry_module=namespace,
    )
