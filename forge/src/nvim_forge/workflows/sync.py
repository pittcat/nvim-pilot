"""Explicit dependency synchronization workflow using Lux."""

from __future__ import annotations

import hashlib
import json
import os
import shutil
import tempfile
import tomllib
from pathlib import Path
from typing import Any

from nvim_forge.adapters import LuxAdapter
from nvim_forge.config import AppConfig
from nvim_forge.errors import (
    EXIT_ERROR,
    EXIT_OK,
    EnvironmentProblemError,
    PathSafetyError,
    UsageError,
)
from nvim_forge.paths import safe_join
from nvim_forge.result import Result
from nvim_forge.workflows.isolated_env import resolve_project_root

SUPPORTED_LUA_VERSIONS = frozenset({"5.1", "5.2", "5.3", "5.4", "5.5", "jit", "jit52"})
DEFAULT_LUA_VERSION = "5.1"
SYNC_PROTOCOL = "nvim-forge.sync/v1"


def validate_lua_version(lua_version: str) -> str:
    if lua_version not in SUPPORTED_LUA_VERSIONS:
        raise UsageError(
            f"unsupported Lua version: {lua_version!r}",
            hint=f"Supported Lua versions: {', '.join(sorted(SUPPORTED_LUA_VERSIONS))}",
        )
    return lua_version


def validate_manifest_for_sync(root: Path) -> dict[str, Any]:
    """Validate lux.toml before any Lux process is started."""
    lux_path = root / "lux.toml"
    if lux_path.is_symlink() or not lux_path.is_file():
        raise UsageError(
            "lux.toml is missing or is not a regular file",
            code="sync_manifest_invalid",
            hint="Run `nvim-forge init` or restore lux.toml before syncing.",
        )
    try:
        data = tomllib.loads(lux_path.read_text(encoding="utf-8"))
    except (OSError, tomllib.TOMLDecodeError) as exc:
        raise UsageError(
            f"lux.toml is invalid: {exc}",
            code="sync_manifest_invalid",
        ) from exc
    package = data.get("package")
    version = data.get("version")
    lua = data.get("lua")
    if not isinstance(package, str) or not package.strip():
        raise UsageError(
            "lux.toml package name is missing",
            code="sync_manifest_invalid",
        )
    if not isinstance(version, str) or not version.strip():
        raise UsageError(
            "lux.toml version is missing",
            code="sync_manifest_invalid",
        )
    if not isinstance(lua, str) or not lua.strip():
        raise UsageError(
            "lux.toml lua constraint is missing",
            code="sync_manifest_invalid",
        )
    for key in ("dependencies", "test_dependencies", "dev_dependencies"):
        value = data.get(key)
        if value is not None and not isinstance(value, dict):
            raise UsageError(
                f"lux.toml [{key}] must be a table",
                code="sync_manifest_invalid",
            )
    return data


def validate_lux_paths(root: Path) -> None:
    """Reject lock/tree paths that are symlinks or otherwise unsafe."""
    for rel in ("lux.lock", ".lux"):
        candidate = root / rel
        if os.path.lexists(candidate) and candidate.is_symlink():
            raise PathSafetyError(
                f"refusing to use symlinked {rel} in project root",
                code="path_safety_error",
                hint=f"Remove the symlink {candidate} and retry.",
            )
    lock = root / "lux.lock"
    if os.path.lexists(lock) and not lock.is_file():
        raise PathSafetyError("lux.lock exists and is not a regular file")
    lux_dir = root / ".lux"
    if os.path.lexists(lux_dir) and not lux_dir.is_dir():
        raise PathSafetyError(".lux exists and is not a directory")
    safe_join(root, "lux.lock")
    safe_join(root, ".lux")


def _file_digest(path: Path) -> tuple[bool, str | None]:
    if path.is_symlink() or not path.is_file():
        return False, None
    try:
        return True, hashlib.sha256(path.read_bytes()).hexdigest()
    except OSError:
        return False, None


def _install_tree_state(root: Path, lua_version: str) -> tuple[str, bool, int]:
    rel = f".lux/{lua_version}"
    path = root / rel
    if path.is_symlink():
        raise PathSafetyError(f"refusing to inspect symlinked {rel}")
    if not path.is_dir():
        return rel, False, 0
    try:
        count = len(list(path.iterdir()))
    except OSError:
        return rel, False, 0
    return rel, count > 0, count


def sync_project(
    config: AppConfig,
    *,
    root: Path | None = None,
    lua_version: str = DEFAULT_LUA_VERSION,
    sandbox_root: Path | None = None,
) -> Result[dict[str, Any]]:
    """Create/update lux.lock and the target .lux profile via Lux."""
    validate_lua_version(lua_version)
    project_root = (root or resolve_project_root(config)).resolve()
    validate_manifest_for_sync(project_root)
    validate_lux_paths(project_root)
    lock_path = project_root / "lux.lock"
    existed_before, digest_before = _file_digest(lock_path)
    _tree_rel, installed_before, _entries_before = _install_tree_state(project_root, lua_version)

    if not config.tools.lx:
        raise EnvironmentProblemError(
            "lx is required for dependency sync",
            code="lx_missing",
            hint="Install Lux (lx >= 0.55.10) or set NVIM_FORGE_LX.",
        )
    cleanup_sandbox: Path | None = None
    if sandbox_root is not None:
        sandbox_root.mkdir(parents=True, exist_ok=True)
        (sandbox_root / "home").mkdir(parents=True, exist_ok=True)
        sandbox_env = LuxAdapter.sandbox_env(sandbox_root, base=config.env)
    else:
        cleanup_sandbox = Path(tempfile.mkdtemp(prefix="nvim-forge-sync-")).resolve()
        sandbox_env = LuxAdapter.sandbox_env(cleanup_sandbox, base=config.env)
    adapter = LuxAdapter(config.tools.lx, env=sandbox_env, timeout=600.0)
    try:
        if not adapter.is_available():
            raise EnvironmentProblemError(
                "lx executable not found",
                code="lx_missing",
                hint="Install Lux (lx >= 0.55.10) or set NVIM_FORGE_LX.",
            )
        result = adapter.sync(project_root, lua_version=lua_version)
        existed_after, digest_after = _file_digest(lock_path)
        tree_rel, installed_after, entries_after = _install_tree_state(project_root, lua_version)
        lock_changed = existed_before != existed_after or digest_before != digest_after
        data: dict[str, Any] = {
            "schema": SYNC_PROTOCOL,
            "project_root": str(project_root),
            "lua_version": lua_version,
            "lock_path": "lux.lock",
            "lock_exists": existed_after,
            "lock_exists_before": existed_before,
            "lock_sha256": digest_after,
            "lock_sha256_before": digest_before,
            "lock_changed": lock_changed,
            "install_tree": tree_rel,
            "installed": installed_after,
            "install_entries": entries_after,
            "installed_before": installed_before,
            "partial_writes": {
                "lock_exists": existed_after,
                "lock_written": existed_before != existed_after or bool(lock_changed),
                "install_tree": tree_rel,
                "install_entries": entries_after,
            },
            "lux": {
                "returncode": result.returncode,
                "failure_kind": result.failure_kind,
                "duration_ms": round(result.duration_seconds * 1000),
            },
        }
        if result.ok:
            next_step = (
                "run `nvim-forge test --suite smoke --json` or the native smoke command "
                "documented in README.md"
            )
            data.update({"state": "synced", "status": "synced", "next_step": next_step})
            return Result(
                data=data,
                exit_code=EXIT_OK,
                message=(
                    f"sync: {lua_version} ready — lock "
                    f"{'updated' if lock_changed else 'unchanged'}, "
                    f"install tree {tree_rel} {'ok' if installed_after else 'empty'}; "
                    f"next: {next_step}"
                ),
            )
        detail = (result.stderr or result.stdout or result.summary()).strip()
        detail = detail[:4000] if detail else result.summary()
        data.update(
            {
                "state": "failed",
                "status": "failed",
                "next_step": "fix the Lux error above, then rerun `nvim-forge sync`",
                "error": detail,
            }
        )
        output = Result(
            data=data,
            exit_code=EXIT_ERROR,
            message=f"sync failed ({result.summary()}); existing lock/tree were not deleted",
        )
        output.add_diagnostic(
            "error",
            "lux_sync_failed",
            detail,
        )
        if lock_changed or existed_after:
            output.add_diagnostic(
                "warning",
                "partial_writes_preserved",
                "partial Lux writes were preserved; existing dependencies were not cleared",
            )
        return output
    finally:
        if cleanup_sandbox is not None:
            shutil.rmtree(cleanup_sandbox, ignore_errors=True)


def run_sync(
    config: AppConfig,
    *,
    lua_version: str = DEFAULT_LUA_VERSION,
) -> Result[dict[str, Any]]:
    """Explicit user-facing sync command."""
    return sync_project(config, lua_version=lua_version)


def lock_sha256(root: Path) -> str | None:
    return _file_digest(root / "lux.lock")[1]


def load_lock_json(root: Path) -> tuple[dict[str, Any] | None, str | None]:
    """Read and validate lux.lock; returns (data, error)."""
    lock_path = root / "lux.lock"
    if lock_path.is_symlink():
        return None, "lux.lock must not be a symlink"
    if not lock_path.is_file():
        return None, "lux.lock is missing (run `nvim-forge sync` or `lx sync --lua-version 5.1`)"
    try:
        data = json.loads(lock_path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as exc:
        return None, f"lux.lock is invalid JSON: {exc}"
    if not isinstance(data, dict) or "version" not in data:
        return None, "lux.lock is missing its version field"
    return data, None


__all__ = [
    "DEFAULT_LUA_VERSION",
    "SUPPORTED_LUA_VERSIONS",
    "SYNC_PROTOCOL",
    "load_lock_json",
    "lock_sha256",
    "run_sync",
    "sync_project",
    "validate_lua_version",
    "validate_lux_paths",
    "validate_manifest_for_sync",
]
