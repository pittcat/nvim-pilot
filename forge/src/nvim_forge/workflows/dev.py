"""Isolated development instance workflow."""

from __future__ import annotations

import json
from pathlib import Path
from typing import Any

from nvim_forge.adapters import CommandRunner
from nvim_forge.config import AppConfig
from nvim_forge.errors import (
    EXIT_ERROR,
    UsageError,
)
from nvim_forge.result import Result
from nvim_forge.workflows.isolated_env import (
    create_isolated_env,
    require_isolated_nvim,
    resolve_project_root,
)


def _project_root(config: AppConfig) -> Path:
    return resolve_project_root(config)


def run_dev(
    config: AppConfig,
    *,
    headless: bool = False,
    keep_env: bool = False,
) -> Result[dict[str, Any]]:
    """Launch an isolated Neovim instance for the current project."""
    root = _project_root(config)
    minimal_init = root / "tests" / "minimal_init.lua"
    if not minimal_init.is_file():
        raise UsageError(
            "tests/minimal_init.lua is missing in this project",
            hint="Run `nvim-forge init` or restore tests/minimal_init.lua.",
        )
    nvim_adapter = require_isolated_nvim(config, role="dev")
    nvim_executable = nvim_adapter.executable or config.tools.nvim or "nvim"
    runner = CommandRunner()
    isolated = create_isolated_env(root, base_env=config.env, keep=keep_env)
    bootstrap = isolated.root / "dev-bootstrap.lua"
    bootstrap.write_text(
        "local ok, err = pcall(dofile, " + json.dumps(str(minimal_init), ensure_ascii=False) + ")\n"
        "if not ok then\n"
        '  io.stderr:write("dev: init failed: " .. tostring(err) .. "\\n")\n'
        "  io.stderr:flush()\n"
        "  os.exit(1)\n"
        "end\n",
        encoding="utf-8",
    )
    cmd = [
        nvim_executable,
        "--clean",
        "-u",
        str(bootstrap),
        "-i",
        "NONE",
        "--cmd",
        "set noswapfile",
        "--listen",
        isolated.rpc_address,
    ]
    result_holder: Result[dict[str, Any]]
    try:
        if headless:
            cmd.extend(
                [
                    "--headless",
                    "-c",
                    "lua io.stdout:write('dev: ready\\n');io.stdout:flush()",
                    "-c",
                    "qa!",
                ]
            )
            proc = runner.run(cmd, cwd=root, env=isolated.env, timeout=60)
            ok = proc.ok and "dev: ready" in proc.stdout
            data: dict[str, Any] = {
                "headless": True,
                "project_root": str(root),
                "rpc_address": isolated.rpc_address,
                "isolated": isolated.to_dict(),
                "exit_code": proc.returncode,
                "artifact_kept": keep_env,
                "env_dir": str(isolated.root) if keep_env else None,
            }
            if ok:
                message = "dev: ready (isolated headless instance exited cleanly)"
                if keep_env:
                    message += f"\ndev environment kept: {isolated.root}"
                result_holder = Result(data=data, message=message)
            else:
                result_holder = Result(data=data, exit_code=EXIT_ERROR)
                detail = (proc.stderr or proc.stdout).strip() or proc.summary()
                result_holder.add_diagnostic("error", "dev_failed", detail[:2000])
                result_holder.message = f"dev: failed ({proc.summary()})"
        else:
            proc = runner.run(
                cmd,
                cwd=root,
                env=isolated.env,
                inherit_stdio=True,
                timeout=None,
            )
            data = {
                "headless": False,
                "project_root": str(root),
                "rpc_address": isolated.rpc_address,
                "isolated": isolated.to_dict(),
                "exit_code": proc.returncode,
                "artifact_kept": keep_env,
                "env_dir": str(isolated.root) if keep_env else None,
            }
            if proc.ok:
                message = "dev: session ended"
                if keep_env:
                    message += f"\ndev environment kept: {isolated.root}"
                result_holder = Result(data=data, message=message)
            else:
                result_holder = Result(data=data, exit_code=EXIT_ERROR)
                result_holder.add_diagnostic("error", "dev_failed", proc.summary())
                result_holder.message = f"dev: session failed ({proc.summary()})"
    finally:
        isolated.cleanup()
    return result_holder
