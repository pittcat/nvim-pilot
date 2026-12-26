"""Isolated runtime environment for development and test workflows."""

from __future__ import annotations

import os
import shutil
import tempfile
import tomllib
import uuid
from collections.abc import Mapping
from dataclasses import dataclass, field
from pathlib import Path

from nvim_forge.adapters.neovim import NeovimAdapter
from nvim_forge.adapters.runner import minimal_env
from nvim_forge.config import AppConfig
from nvim_forge.errors import EnvironmentProblemError, UsageError

PROFILE_DIRS = {"5.1", "5.2", "5.3", "5.4", "5.5", "jit", "jit52"}
DEP_GROUP_DIRS = {"test_dependencies", "build_dependencies"}


def _project_package_name(project_root: Path) -> str | None:
    lux_toml = project_root / "lux.toml"
    if not lux_toml.is_file():
        return None
    try:
        data = tomllib.loads(lux_toml.read_text(encoding="utf-8"))
    except (OSError, tomllib.TOMLDecodeError):
        return None
    package = data.get("package")
    return package if isinstance(package, str) else None


def _scan_single_entry(
    entry: Path, package: str | None, lua_patterns: list[str], c_patterns: list[str]
) -> None:
    if not entry.is_dir():
        return
    if package and f"-{package}@" in entry.name:
        return
    src = entry / "src"
    if src.is_dir():
        lua_patterns.append(f"{src}/?.lua")
        lua_patterns.append(f"{src}/?/init.lua")
    lib = entry / "lib"
    if lib.is_dir():
        c_patterns.append(f"{lib}/?.so")
        c_patterns.append(f"{lib}/?.dll")


def _scan_entries(
    base: Path, package: str | None, lua_patterns: list[str], c_patterns: list[str]
) -> None:
    if not base.is_dir():
        return
    for entry in sorted(base.iterdir()):
        _scan_single_entry(entry, package, lua_patterns, c_patterns)


def discover_lux_paths(
    project_root: Path,
    *,
    lua_version: str = "5.1",
    include_test_deps: bool = True,
    include_build_deps: bool = False,
) -> tuple[list[str], list[str]]:
    """Return Lua/C search patterns for the target Lux profile only.

    Only ``.lux/<lua_version>`` is inspected. Test dependencies are included
    only for mini.test modes; build dependencies and the project's own installed
    snapshot are always excluded. ``include_build_deps`` is retained for
    backwards compatibility and intentionally ignored.
    """
    _ = include_build_deps
    if lua_version not in PROFILE_DIRS:
        return [], []
    profile_dir = project_root / ".lux" / lua_version
    if not profile_dir.is_dir():
        return [], []
    package = _project_package_name(project_root)
    lua_patterns: list[str] = []
    c_patterns: list[str] = []
    for entry in sorted(profile_dir.iterdir()):
        if entry.is_dir() and entry.name not in DEP_GROUP_DIRS:
            _scan_single_entry(entry, package, lua_patterns, c_patterns)
    if include_test_deps:
        group_dir = profile_dir / "test_dependencies"
        if group_dir.is_dir():
            nested = group_dir / lua_version
            if nested.is_dir():
                _scan_entries(nested, package, lua_patterns, c_patterns)
            else:
                for child in sorted(group_dir.iterdir()):
                    if child.is_dir() and child.name not in PROFILE_DIRS:
                        _scan_entries(group_dir, package, lua_patterns, c_patterns)
                        break
    unique_lua = list(dict.fromkeys(lua_patterns))
    unique_c = list(dict.fromkeys(c_patterns))
    return unique_lua, unique_c


@dataclass
class IsolatedEnv:
    """Dedicated sandbox with isolated HOME/XDG, temp dirs and RPC address."""

    root: Path
    home: Path
    xdg_config_home: Path
    xdg_data_home: Path
    xdg_state_home: Path
    xdg_cache_home: Path
    tmpdir: Path
    runtime_dir: Path
    rpc_address: str
    project_root: Path
    env: dict[str, str]
    keep: bool = False
    lua_patterns: list[str] = field(default_factory=list)
    c_patterns: list[str] = field(default_factory=list)

    def cleanup(self) -> None:
        if not self.keep:
            shutil.rmtree(self.root, ignore_errors=True)

    def to_dict(self) -> dict[str, object]:
        return {
            "root": str(self.root),
            "rpc_address": self.rpc_address,
            "keep": self.keep,
            "project_root": str(self.project_root),
            "lua_path_entries": len(self.lua_patterns),
            "cpath_entries": len(self.c_patterns),
            "env_keys": sorted(self.env),
        }


def create_isolated_env(
    project_root: Path,
    *,
    base_env: Mapping[str, str],
    keep: bool = False,
    include_test_deps: bool = True,
    include_build_deps: bool = False,
) -> IsolatedEnv:
    """Create an isolated environment without touching the user's config or PATH."""
    project_root = project_root.resolve()
    root = Path(tempfile.mkdtemp(prefix="nvim-forge-env-")).resolve()
    home = root / "home"
    config_home = home / ".config"
    data_home = home / ".local" / "share"
    state_home = home / ".local" / "state"
    cache_home = home / ".cache"
    tmpdir = root / "tmp"
    runtime_dir = root / "run"
    for directory in (config_home, data_home, state_home, cache_home, tmpdir, runtime_dir):
        directory.mkdir(parents=True, exist_ok=True)
    if os.name == "nt":  # pragma: no cover - Windows branch
        rpc_address = rf"\\.\pipe\nvim-forge-{uuid.uuid4().hex}"
    else:
        rpc_address = str(runtime_dir / "nvim.sock")
    env = minimal_env(base_env)
    if not include_test_deps:
        env["NVIM_FORGE_RUNTIME_ONLY"] = "1"
    env.update(
        {
            "HOME": str(home),
            "USERPROFILE": str(home),
            "XDG_CONFIG_HOME": str(config_home),
            "XDG_DATA_HOME": str(data_home),
            "XDG_STATE_HOME": str(state_home),
            "XDG_CACHE_HOME": str(cache_home),
            "XDG_RUNTIME_DIR": str(runtime_dir),
            "TMPDIR": str(tmpdir),
            "TEMP": str(tmpdir),
            "TMP": str(tmpdir),
            "LOCALAPPDATA": str(home / "AppData" / "Local"),
            "APPDATA": str(home / "AppData" / "Roaming"),
            "NVIM_APPNAME": "nvim-forge-isolated",
            "NVIM_FORGE_ISOLATED": "1",
        }
    )
    env.pop("LUA_INIT", None)
    env.pop("VIMINIT", None)
    lua_patterns, c_patterns = discover_lux_paths(
        project_root,
        include_test_deps=include_test_deps,
        include_build_deps=include_build_deps,
    )
    if lua_patterns:
        env["LUA_PATH"] = ";".join(lua_patterns) + ";;"
    if c_patterns:
        env["LUA_CPATH"] = ";".join(c_patterns) + ";;"
    return IsolatedEnv(
        root=root,
        home=home,
        xdg_config_home=config_home,
        xdg_data_home=data_home,
        xdg_state_home=state_home,
        xdg_cache_home=cache_home,
        tmpdir=tmpdir,
        runtime_dir=runtime_dir,
        rpc_address=rpc_address,
        project_root=project_root,
        env=env,
        keep=keep,
        lua_patterns=lua_patterns,
        c_patterns=c_patterns,
    )


def find_project_root(start: Path) -> Path:
    """Resolve the plugin project root from a directory (must contain project markers)."""
    root = start.resolve()
    if (root / "lux.toml").is_file() or (root / "lua").is_dir() or (root / ".agents").is_dir():
        return root
    raise ValueError(f"not a Neovim plugin project directory: {root}")


def resolve_project_root(config: AppConfig) -> Path:
    """Resolve the current project root or raise the documented usage error."""
    try:
        return find_project_root(config.cwd)
    except ValueError as exc:
        raise UsageError(str(exc), hint="Run this command from the plugin project root.") from exc


def nvim_isolation_error(adapter: NeovimAdapter, result: object) -> EnvironmentProblemError:
    summary = getattr(result, "summary", lambda: "isolated startup failed")()
    return EnvironmentProblemError(
        f"nvim failed to start in an isolated HOME/XDG environment: {summary}",
        code="nvim_isolated_failed",
        hint=(
            "The launcher may depend on your real HOME. Set NVIM_FORGE_NVIM to the real "
            "Neovim binary (for example the path printed by `nvim --headless -c "
            '"lua io.stdout:write(vim.v.progpath)" -c qa!`) and retry.'
        ),
        details={"nvim": adapter.executable, "isolated": True},
    )


def require_isolated_nvim(config: AppConfig, *, role: str) -> NeovimAdapter:
    """Resolve nvim and prove it can start in an isolated sandbox before use."""
    if not config.tools.nvim:
        raise EnvironmentProblemError(
            f"nvim is required for {role}",
            code="nvim_missing",
            hint="Install Neovim >= 0.10 or set NVIM_FORGE_NVIM.",
        )
    adapter = NeovimAdapter(config.tools.nvim, env=minimal_env(config.env))
    if not adapter.is_available():
        raise EnvironmentProblemError(
            f"nvim executable not found for {role}",
            code="nvim_missing",
            hint="Install Neovim >= 0.10 or set NVIM_FORGE_NVIM.",
        )
    probe = adapter.probe_isolated(base_env=config.env)
    if not probe.ok:
        raise nvim_isolation_error(adapter, probe)
    return adapter
