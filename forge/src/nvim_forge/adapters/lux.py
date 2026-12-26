"""Lux (lx) adapter. Forge orchestrates; Lux owns dependency resolution."""

from __future__ import annotations

import os
from collections.abc import Mapping
from pathlib import Path

from nvim_forge.adapters.base import Adapter, CommandResult
from nvim_forge.adapters.runner import CommandRunner
from nvim_forge.adapters.versions import format_version, parse_version, version_at_least

TESTED_VERSION = (0, 55, 10)
MINIMUM_VERSION = (0, 55, 10)
DEFAULT_LUA_VERSION = "5.1"


class LuxAdapter(Adapter):
    name = "lx"

    def __init__(
        self,
        executable: str | None,
        *,
        runner: CommandRunner | None = None,
        env: Mapping[str, str] | None = None,
        timeout: float = 600.0,
    ) -> None:
        self.executable = executable
        self.runner = runner or CommandRunner()
        self.env = dict(env) if env is not None else None
        self.timeout = timeout

    def is_available(self) -> bool:
        if not self.executable:
            return False
        return self.runner.resolve(self.executable, env=self.env) is not None

    def _run(
        self,
        args: list[str],
        *,
        cwd: Path | None = None,
        env: Mapping[str, str] | None = None,
        timeout: float | None = None,
    ) -> CommandResult:
        if not self.executable:
            return CommandResult(
                argv=("lx", *args),
                returncode=127,
                stderr="lx executable not resolved",
                failure_kind="missing_executable",
            )
        effective_env = env if env is not None else self.env
        return self.runner.run(
            [self.executable, *args],
            cwd=cwd,
            env=effective_env,
            timeout=timeout if timeout is not None else self.timeout,
        )

    def version(self) -> str | None:
        result = self._run(["--version"], timeout=30)
        if not result.ok:
            return None
        lines = result.stdout.strip().splitlines()
        if not lines:
            return None
        # Output: "lux-cli 0.55.10"
        return lines[0].strip()

    def compatibility(self) -> tuple[bool, str | None]:
        raw = self.version()
        if raw is None:
            return False, None
        parsed = parse_version(raw)
        if parsed is None:
            return False, "unparseable version"
        if not version_at_least(parsed, MINIMUM_VERSION):
            return (
                False,
                f"lx {format_version(parsed)} is older than tested minimum "
                f"{format_version(MINIMUM_VERSION)}",
            )
        return True, None

    def sync(
        self,
        cwd: Path,
        *,
        lua_version: str = DEFAULT_LUA_VERSION,
        env: Mapping[str, str] | None = None,
    ) -> CommandResult:
        return self._run(
            ["sync", "--lua-version", lua_version, "--no-progress"],
            cwd=cwd,
            env=env,
        )

    def build(
        self,
        cwd: Path,
        *,
        lua_version: str = DEFAULT_LUA_VERSION,
        env: Mapping[str, str] | None = None,
    ) -> CommandResult:
        return self._run(
            ["build", "--lua-version", lua_version, "--no-progress"],
            cwd=cwd,
            env=env,
        )

    def generate_lockfile(
        self,
        cwd: Path,
        *,
        lua_version: str = DEFAULT_LUA_VERSION,
        env: Mapping[str, str] | None = None,
    ) -> CommandResult:
        return self._run(
            ["generate-lockfile", "--lua-version", lua_version, "--no-progress"],
            cwd=cwd,
            env=env,
        )

    def add(
        self,
        cwd: Path,
        spec: str,
        *,
        lua_version: str = DEFAULT_LUA_VERSION,
        test: bool = False,
        dev: bool = False,
        env: Mapping[str, str] | None = None,
    ) -> CommandResult:
        args = ["add", spec, "--lua-version", lua_version, "--no-progress"]
        if test:
            args.append("--test")
        if dev:
            args.append("--dev")
        return self._run(args, cwd=cwd, env=env)

    def test(
        self,
        cwd: Path,
        *,
        lua_version: str = DEFAULT_LUA_VERSION,
        env: Mapping[str, str] | None = None,
    ) -> CommandResult:
        return self._run(["test", "--lua-version", lua_version], cwd=cwd, env=env)

    def path_lua(
        self,
        cwd: Path,
        *,
        lua_version: str = DEFAULT_LUA_VERSION,
        tree: Path | None = None,
        env: Mapping[str, str] | None = None,
    ) -> str:
        args = ["path", "lua", "--lua-version", lua_version]
        if tree is not None:
            args.extend(["--tree", str(tree)])
        result = self._run(args, cwd=cwd, env=env, timeout=60)
        if not result.ok:
            return ""
        return result.stdout.strip()

    def path_c(self, cwd: Path, *, lua_version: str = DEFAULT_LUA_VERSION) -> str:
        result = self._run(["path", "c", "--lua-version", lua_version], cwd=cwd, timeout=60)
        if not result.ok:
            return ""
        return result.stdout.strip()

    def install_rockspec(
        self,
        rockspec: Path,
        *,
        lua_version: str = DEFAULT_LUA_VERSION,
        tree: Path | None = None,
        cwd: Path | None = None,
        env: Mapping[str, str] | None = None,
    ) -> CommandResult:
        args = [
            "install-rockspec",
            str(rockspec),
            "--lua-version",
            lua_version,
            "--no-progress",
            "--no-prompt",
        ]
        if tree is not None:
            args.extend(["--tree", str(tree)])
        return self._run(args, cwd=cwd, env=env, timeout=240)

    def generate_rockspec(
        self,
        cwd: Path,
        *,
        version: str | None = None,
        output_format: str | None = None,
        lua_version: str = DEFAULT_LUA_VERSION,
        env: Mapping[str, str] | None = None,
    ) -> CommandResult:
        args = ["generate-rockspec", "--lua-version", lua_version]
        if version:
            args.extend(["--version", version])
        if output_format:
            args.extend(["--output-format", output_format])
        return self._run(args, cwd=cwd, env=env, timeout=120)

    def run_lua(
        self,
        cwd: Path,
        lua_args: list[str],
        *,
        lua_version: str = DEFAULT_LUA_VERSION,
        env: Mapping[str, str] | None = None,
    ) -> CommandResult:
        return self._run(
            ["lua", "--lua-version", lua_version, "--", *lua_args],
            cwd=cwd,
            env=env,
        )

    @staticmethod
    def sandbox_env(
        sandbox_root: Path,
        *,
        base: Mapping[str, str] | None = None,
        include_proxy: bool = True,
    ) -> dict[str, str]:
        """Environment that keeps Lux caches and trees inside ``sandbox_root``."""
        from nvim_forge.adapters.runner import minimal_env

        env = minimal_env(base)
        if not include_proxy:
            for key in (
                "HTTP_PROXY",
                "HTTPS_PROXY",
                "ALL_PROXY",
                "NO_PROXY",
                "http_proxy",
                "https_proxy",
                "all_proxy",
                "no_proxy",
            ):
                env.pop(key, None)
        env["HOME"] = str(sandbox_root / "home")
        env["XDG_CACHE_HOME"] = str(sandbox_root / "home" / ".cache")
        env["XDG_DATA_HOME"] = str(sandbox_root / "home" / ".local" / "share")
        env["XDG_CONFIG_HOME"] = str(sandbox_root / "home" / ".config")
        if os.name == "nt":  # pragma: no cover - Windows branch
            env["USERPROFILE"] = str(sandbox_root / "home")
            env["LOCALAPPDATA"] = str(sandbox_root / "home" / "AppData" / "Local")
            env["APPDATA"] = str(sandbox_root / "home" / "AppData" / "Roaming")
        return env
