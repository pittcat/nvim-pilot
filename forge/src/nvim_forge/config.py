"""Runtime configuration resolved from explicit options and environment overrides."""

from __future__ import annotations

import os
import shutil
from collections.abc import Mapping
from dataclasses import dataclass, field
from pathlib import Path

ENV_NVIM = "NVIM_FORGE_NVIM"
ENV_LX = "NVIM_FORGE_LX"
ENV_GIT = "NVIM_FORGE_GIT"
ENV_NVIM_PILOT = "NVIM_FORGE_NVIM_PILOT"


@dataclass(frozen=True)
class ToolPaths:
    """Resolved executable locations. PATH is never modified."""

    nvim: str | None = None
    lx: str | None = None
    git: str | None = None
    nvim_pilot: str | None = None

    def to_dict(self) -> dict[str, str | None]:
        return {"nvim": self.nvim, "lx": self.lx, "git": self.git, "nvim_pilot": self.nvim_pilot}


def resolve_executable(
    *,
    explicit: str | os.PathLike[str] | None = None,
    env_var: str | None = None,
    default: str | None = None,
    env: Mapping[str, str] | None = None,
) -> str | None:
    """Resolve an executable without touching PATH.

    Order: explicit option, environment override, ``shutil.which(default)``.
    """
    if explicit is not None:
        return str(explicit)
    environ = env if env is not None else os.environ
    if env_var and environ.get(env_var):
        return environ[env_var]
    if default:
        return shutil.which(default, path=environ.get("PATH", ""))
    return None


@dataclass(frozen=True)
class AppConfig:
    """Configuration container passed into workflows."""

    cwd: Path = field(default_factory=Path.cwd)
    env: Mapping[str, str] = field(default_factory=lambda: dict(os.environ))
    tools: ToolPaths = field(default_factory=ToolPaths)

    @classmethod
    def from_environment(
        cls,
        *,
        cwd: Path | None = None,
        env: Mapping[str, str] | None = None,
        tools: ToolPaths | None = None,
    ) -> AppConfig:
        environ = env if env is not None else dict(os.environ)
        resolved_tools = tools or ToolPaths(
            nvim=resolve_executable(env_var=ENV_NVIM, default="nvim", env=environ),
            lx=resolve_executable(env_var=ENV_LX, default="lx", env=environ),
            git=resolve_executable(env_var=ENV_GIT, default="git", env=environ),
            nvim_pilot=resolve_executable(
                env_var=ENV_NVIM_PILOT, default="nvim-pilot", env=environ
            ),
        )
        return cls(cwd=(cwd or Path.cwd()).resolve(), env=dict(environ), tools=resolved_tools)
