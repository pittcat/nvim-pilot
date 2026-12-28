"""Neovim adapter: version/capability probing and native ABI diagnostics."""

from __future__ import annotations

import json
import os
import shutil
import tempfile
from collections.abc import Mapping, Sequence
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

from nvim_forge.adapters.base import Adapter, CommandResult
from nvim_forge.adapters.runner import CommandRunner, minimal_env
from nvim_forge.adapters.versions import format_version, parse_version, version_at_least

MINIMUM_VERSION = (0, 10, 0)
TESTED_VERSION = (0, 13, 0)

PROBE_LUA = (
    "local ok,v=pcall(vim.version);"
    "local jit_t=rawget(_G,'jit');"
    "local uv=vim.uv or vim.loop;"
    "local function has(f) return vim.fn.has(f)==1 end;"
    "local info={"
    "version=ok and {major=v.major,minor=v.minor,patch=v.patch,"
    "prerelease=v.prerelease or '',build=v.build or ''} or nil,"
    "jit=(type(jit_t)=='table' and jit_t.version) or nil,"
    "lua_version=_VERSION,"
    "api_level=vim.fn.api_info().api_level,"
    "has_uv=uv~=nil,"
    "has_0_10=has('nvim-0.10'),"
    "has_0_9=has('nvim-0.9'),"
    "has_unix=has('unix'),"
    "has_win32=has('win32'),"
    "cpath=package.cpath,"
    "};"
    "io.stdout:write(vim.json.encode(info));io.stdout:flush()"
)

LOADLIB_LUA_TEMPLATE = (
    "local ok,fn,err=package.loadlib({path},{symbol});"
    "io.stdout:write(vim.json.encode({{ok=ok,error=err and tostring(err) or nil}}));"
    "io.stdout:flush()"
)


def classify_native_load_error(error: str | None) -> str:
    """Classify errors loading native Lua modules for actionable diagnostics."""
    if not error:
        return "ok"
    lowered = error.lower()
    if (
        "no such file or directory" in lowered
        or "cannot find specified module" in lowered
        or "the specified module could not be found" in lowered
    ):
        return "missing_file"
    abi_markers = (
        "undefined symbol",
        "wrong elf class",
        "incompatible",
        "not a valid win32 application",
        "module was compiled for",
        "abi",
        "bad image",
        "the specified procedure could not be found",
    )
    if any(marker in lowered for marker in abi_markers):
        return "abi_mismatch"
    return "other"


@dataclass(frozen=True)
class NeovimProbe:
    path: str
    version: str | None
    version_tuple: tuple[int, int, int] | None
    lua_version: str
    lua_implementation: str
    api_level: int | None
    features: dict[str, bool] = field(default_factory=dict)
    cpath: str = ""
    compatible: bool = False
    issues: tuple[str, ...] = ()

    @property
    def lua_abi(self) -> str:
        """ABI expected for native Lua C modules inside Neovim."""
        return "5.1" if self.lua_implementation == "luajit" else "unknown"

    def to_dict(self) -> dict[str, Any]:
        return {
            "path": self.path,
            "version": self.version,
            "lua_version": self.lua_version,
            "lua_implementation": self.lua_implementation,
            "lua_abi": self.lua_abi,
            "api_level": self.api_level,
            "features": dict(self.features),
            "compatible": self.compatible,
            "issues": list(self.issues),
        }


@dataclass(frozen=True)
class NativeModuleProbe:
    module_path: str
    symbol: str
    category: str
    ok: bool
    error: str | None
    command_result: CommandResult

    def to_dict(self) -> dict[str, Any]:
        return {
            "module_path": self.module_path,
            "symbol": self.symbol,
            "category": self.category,
            "ok": self.ok,
            "error": self.error,
        }


class NeovimAdapter(Adapter):
    name = "nvim"

    def __init__(
        self,
        executable: str | None,
        *,
        runner: CommandRunner | None = None,
        env: Mapping[str, str] | None = None,
    ) -> None:
        self.executable = executable
        self.runner = runner or CommandRunner()
        self.env = dict(env) if env is not None else None

    def is_available(self) -> bool:
        if not self.executable:
            return False
        return self.runner.resolve(self.executable, env=self.env) is not None

    def _run(
        self,
        args: list[str],
        *,
        cwd: str | Path | None = None,
        env: Mapping[str, str] | None = None,
        timeout: float = 60.0,
        stream: bool = False,
    ) -> CommandResult:
        if not self.executable:
            return CommandResult(
                argv=("nvim", *args),
                returncode=127,
                stderr="nvim executable not resolved",
                failure_kind="missing_executable",
            )
        return self.runner.run(
            [self.executable, *args],
            cwd=cwd,
            env=env if env is not None else self.env,
            timeout=timeout,
            stream=stream,
        )

    def version(self) -> str | None:
        result = self._run(["--version"], timeout=20)
        if not result.ok:
            return None
        for line in result.stdout.splitlines():
            stripped = line.strip()
            if stripped.lower().startswith("nvim "):
                return stripped.split(" ", 1)[1].strip().removeprefix("v")
        return None

    def probe_isolated(
        self,
        *,
        base_env: Mapping[str, str] | None = None,
        timeout: float = 30.0,
    ) -> CommandResult:
        """Verify the launcher can start in a fresh HOME/XDG sandbox.

        Uses an empty working directory and no project files so launcher shims
        depending on the user's real home are classified before real workflows.
        """
        sandbox = Path(tempfile.mkdtemp(prefix="nvim-forge-probe-")).resolve()
        try:
            home = sandbox / "home"
            for directory in (
                home / ".config",
                home / ".local" / "share",
                home / ".local" / "state",
                home / ".cache",
                sandbox / "tmp",
                sandbox / "run",
            ):
                directory.mkdir(parents=True, exist_ok=True)
            env = minimal_env(base_env)
            env.update(
                {
                    "HOME": str(home),
                    "USERPROFILE": str(home),
                    "XDG_CONFIG_HOME": str(home / ".config"),
                    "XDG_DATA_HOME": str(home / ".local" / "share"),
                    "XDG_STATE_HOME": str(home / ".local" / "state"),
                    "XDG_CACHE_HOME": str(home / ".cache"),
                    "XDG_RUNTIME_DIR": str(sandbox / "run"),
                    "TMPDIR": str(sandbox / "tmp"),
                    "TEMP": str(sandbox / "tmp"),
                    "TMP": str(sandbox / "tmp"),
                    "NVIM_APPNAME": "nvim-forge-probe",
                    "NVIM_FORGE_ISOLATED": "1",
                }
            )
            if os.name == "nt":  # pragma: no cover - Windows branch
                env["LOCALAPPDATA"] = str(home / "AppData" / "Local")
                env["APPDATA"] = str(home / "AppData" / "Roaming")
            env.pop("LUA_INIT", None)
            env.pop("VIMINIT", None)
            command = "io.stdout:write('nvim-forge.isolated/v1\\n');io.stdout:flush()"
            result = self._run(
                [
                    "--headless",
                    "--clean",
                    "-u",
                    "NONE",
                    "-i",
                    "NONE",
                    "--cmd",
                    "set noswapfile",
                    "-c",
                    f"lua {command}",
                    "-c",
                    "qa!",
                ],
                cwd=sandbox,
                env=env,
                timeout=timeout,
            )
            return result
        finally:
            shutil.rmtree(sandbox, ignore_errors=True)

    def compatibility(self) -> tuple[bool, str | None]:
        raw = self.version()
        if raw is None:
            return False, None
        parsed = parse_version(raw)
        if parsed is None:
            return False, "unparseable version"
        if not version_at_least(parsed, MINIMUM_VERSION):
            return False, (
                f"nvim {format_version(parsed)} is older than minimum "
                f"{format_version(MINIMUM_VERSION)}"
            )
        return True, None

    def probe(self, *, env: Mapping[str, str] | None = None) -> NeovimProbe:
        result = self._run(
            [
                "--headless",
                "--clean",
                "-u",
                "NONE",
                "-i",
                "NONE",
                "-c",
                f"lua {PROBE_LUA}",
                "-c",
                "qa!",
            ],
            env=env,
            timeout=30,
        )
        if not result.ok:
            return NeovimProbe(
                path=self.executable or "nvim",
                version=None,
                version_tuple=None,
                lua_version="",
                lua_implementation="unknown",
                api_level=None,
                compatible=False,
                issues=(f"probe failed: {result.summary()}",),
            )
        payload: dict[str, Any] = {}
        for line in result.stdout.splitlines():
            line = line.strip()
            if line.startswith("{") and line.endswith("}"):
                try:
                    payload = json.loads(line)
                except json.JSONDecodeError:
                    continue
        version_obj = payload.get("version") or {}
        version_tuple = None
        version_text = None
        if isinstance(version_obj, dict) and "major" in version_obj:
            version_tuple = (
                int(version_obj.get("major", 0)),
                int(version_obj.get("minor", 0)),
                int(version_obj.get("patch", 0)),
            )
            version_text = format_version(version_tuple)
            if version_obj.get("prerelease"):
                version_text += f"-{version_obj['prerelease']}"
        lua_version = str(payload.get("lua_version") or "")
        jit_version = payload.get("jit")
        implementation = "luajit" if jit_version else "lua"
        features = {
            "uv": bool(payload.get("has_uv")),
            "nvim-0.10": bool(payload.get("has_0_10")),
            "nvim-0.9": bool(payload.get("has_0_9")),
            "unix": bool(payload.get("has_unix")),
            "win32": bool(payload.get("has_win32")),
        }
        issues: list[str] = []
        compatible = True
        if version_tuple is None:
            compatible = False
            issues.append("could not determine Neovim version")
        elif not version_at_least(version_tuple, MINIMUM_VERSION):
            compatible = False
            issues.append(
                f"nvim {version_text} is older than minimum {format_version(MINIMUM_VERSION)}"
            )
        if implementation != "luajit":
            issues.append("Neovim is not running LuaJIT; native module ABI checks assume Lua 5.1")
        return NeovimProbe(
            path=self.executable or "nvim",
            version=version_text,
            version_tuple=version_tuple,
            lua_version=str(jit_version) if jit_version else lua_version,
            lua_implementation=implementation,
            api_level=int(payload["api_level"]) if payload.get("api_level") is not None else None,
            features=features,
            cpath=str(payload.get("cpath") or ""),
            compatible=compatible,
            issues=tuple(issues),
        )

    def run_lua_script(
        self,
        script: str | Path,
        args: Sequence[str],
        *,
        cwd: str | Path | None = None,
        env: Mapping[str, str] | None = None,
        timeout: float = 60.0,
    ) -> CommandResult:
        """Run a Lua entry point via ``nvim -l`` with explicit argv/cwd/env."""
        if not self.executable:
            return CommandResult(
                argv=("nvim", "-l", str(script), *(str(item) for item in args)),
                returncode=127,
                stderr="nvim executable not resolved",
                failure_kind="missing_executable",
            )
        return self.runner.run(
            [self.executable, "-l", str(script), *(str(item) for item in args)],
            cwd=cwd,
            env=env,
            timeout=timeout,
        )

    def check_lua_syntax(
        self,
        paths: Sequence[str | Path],
        *,
        env: Mapping[str, str] | None = None,
    ) -> CommandResult:
        """Parse Lua files with Neovim's LuaJIT via ``loadfile`` (no execution)."""
        lua_paths = ", ".join(json.dumps(str(path), ensure_ascii=False) for path in paths)
        script = (
            f"local files={{{lua_paths}}};local failed={{}};"
            "for _,f in ipairs(files) do "
            "local chunk,err=loadfile(f);"
            "if not chunk then failed[#failed+1]=f..': '..tostring(err) end end;"
            "if #failed>0 then io.stderr:write(table.concat(failed,'\\n'));os.exit(1) end;"
            "io.stdout:write('OK');io.stdout:flush()"
        )
        return self._run(
            [
                "--headless",
                "--clean",
                "-u",
                "NONE",
                "-i",
                "NONE",
                "-c",
                f"lua {script}",
                "-c",
                "qa!",
            ],
            env=env,
            timeout=60,
        )

    def probe_native_module(
        self,
        module_path: str,
        symbol: str,
        *,
        env: Mapping[str, str] | None = None,
    ) -> NativeModuleProbe:
        """Attempt to load a native module inside headless Neovim and classify failures."""
        lua = LOADLIB_LUA_TEMPLATE.format(path=json.dumps(module_path), symbol=json.dumps(symbol))
        result = self._run(
            [
                "--headless",
                "--clean",
                "-u",
                "NONE",
                "-i",
                "NONE",
                "-c",
                f"lua {lua}",
                "-c",
                "qa!",
            ],
            env=env,
            timeout=30,
        )
        payload: dict[str, Any] = {}
        for line in result.stdout.splitlines():
            line = line.strip()
            if line.startswith("{") and line.endswith("}"):
                try:
                    payload = json.loads(line)
                except json.JSONDecodeError:
                    continue
        if not payload:
            error = result.summary()
            return NativeModuleProbe(
                module_path=module_path,
                symbol=symbol,
                category=classify_native_load_error(error),
                ok=False,
                error=error,
                command_result=result,
            )
        ok = bool(payload.get("ok"))
        error = payload.get("error")
        category = "ok" if ok else classify_native_load_error(str(error) if error else None)
        return NativeModuleProbe(
            module_path=module_path,
            symbol=symbol,
            category=category,
            ok=ok,
            error=str(error) if error else None,
            command_result=result,
        )
