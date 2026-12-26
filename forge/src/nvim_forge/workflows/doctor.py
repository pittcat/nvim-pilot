"""Doctor workflow: read-only diagnosis of native tools, MCP and project setup."""

from __future__ import annotations

import json
import platform
import shutil
import tomllib
from pathlib import Path
from typing import Any

from nvim_forge.adapters import (
    CommandRunner,
    GitAdapter,
    LuxAdapter,
    NeovimAdapter,
    NvimPilotAdapter,
    minimal_env,
)
from nvim_forge.adapters.nvim_pilot import (
    CORE_SKILLS,
    SKILL_PURPOSES,
    SkillListingResult,
)
from nvim_forge.config import AppConfig
from nvim_forge.errors import EXIT_ENVIRONMENT, EXIT_OK, PathSafetyError
from nvim_forge.paths import safe_join
from nvim_forge.result import DiagnosticLevel, Result
from nvim_forge.scaffolding.mcp import (
    project_skill_names,
    verify_skill_plan,
)

OPTIONAL_TOOLS: tuple[tuple[str, str, str], ...] = (
    ("stylua", "NVIM_FORGE_STYLUA", "Formatter used by `nvim-forge fmt` and `lx fmt`."),
    ("selene", "NVIM_FORGE_SELENE", "Static linter for Lua."),
    ("lua-language-server", "NVIM_FORGE_LUALS", "LuaLS language server for editor diagnostics."),
    ("emmylua_ls", "NVIM_FORGE_EMMYLUA", "EmmyLua language server (alternative to LuaLS)."),
)


def _resolve_tool(
    name: str,
    env_var: str,
    *,
    config: AppConfig,
    explicit: str | None = None,
) -> str | None:
    if explicit:
        return explicit
    override = config.env.get(env_var)
    if override:
        return override
    return shutil.which(name, path=config.env.get("PATH", ""))


def _probe_optional_tool(
    name: str,
    env_var: str,
    advice: str,
    *,
    config: AppConfig,
    runner: CommandRunner,
    probe_env: dict[str, str],
) -> dict[str, Any]:
    resolved = _resolve_tool(name, env_var, config=config)
    if not resolved:
        return {
            "name": name,
            "required": False,
            "status": "missing",
            "path": None,
            "version": None,
            "advice": advice,
        }
    result = runner.run([resolved, "--version"], env=probe_env, timeout=15)
    text = (result.stdout or result.stderr).strip().splitlines()
    version = text[0].strip() if text else None
    return {
        "name": name,
        "required": False,
        "status": "ok" if result.ok else "error",
        "path": resolved,
        "version": version,
        "advice": None if result.ok else result.summary(),
        "returncode": result.returncode,
    }


def _project_client_configs(root: Path) -> dict[str, Any]:
    claude_path = root / ".mcp.json"
    codex_path = root / ".codex" / "config.toml"
    claude: dict[str, Any] = {"path": ".mcp.json", "status": "missing", "server": None}
    if claude_path.is_file():
        try:
            data = json.loads(claude_path.read_text(encoding="utf-8"))
            servers = data.get("mcpServers") if isinstance(data, dict) else None
            server = servers.get("nvim") if isinstance(servers, dict) else None
            if isinstance(server, dict) and server.get("command") == "nvim-pilot":
                claude = {
                    "path": ".mcp.json",
                    "status": "ok",
                    "server": {
                        "command": server.get("command"),
                        "args": server.get("args", []),
                    },
                }
            else:
                claude = {
                    "path": ".mcp.json",
                    "status": "invalid",
                    "server": None,
                    "detail": "mcpServers.nvim.command must be 'nvim-pilot'",
                }
        except (OSError, json.JSONDecodeError) as exc:
            claude = {
                "path": ".mcp.json",
                "status": "invalid",
                "server": None,
                "detail": f"cannot parse JSON: {exc}",
            }

    codex: dict[str, Any] = {"path": ".codex/config.toml", "status": "missing", "server": None}
    if codex_path.is_file():
        try:
            data = tomllib.loads(codex_path.read_text(encoding="utf-8"))
            servers = data.get("mcp_servers")
            server = servers.get("nvim") if isinstance(servers, dict) else None
            if isinstance(server, dict) and server.get("command") == "nvim-pilot":
                codex = {
                    "path": ".codex/config.toml",
                    "status": "ok",
                    "server": {
                        "command": server.get("command"),
                        "args": server.get("args", []),
                    },
                }
            else:
                codex = {
                    "path": ".codex/config.toml",
                    "status": "invalid",
                    "server": None,
                    "detail": "mcp_servers.nvim.command must be 'nvim-pilot'",
                }
        except (OSError, tomllib.TOMLDecodeError) as exc:
            codex = {
                "path": ".codex/config.toml",
                "status": "invalid",
                "server": None,
                "detail": f"cannot parse TOML: {exc}",
            }
    return {"claude_code": claude, "codex": codex}


def _inspect_skills_dir(
    root: Path,
    relative: str,
    adapter: NvimPilotAdapter,
    preview_available: bool,
    listed_names: tuple[str, ...],
) -> dict[str, Any]:
    directory = root / relative
    if directory.is_symlink() or (directory.exists() and not directory.is_dir()):
        return {
            "path": relative,
            "status": "error",
            "complete": False,
            "method": "filesystem",
            "detail": "skills path is a symbolic link or not a directory",
            "visible_skills": [],
            "core_skills_missing": list(CORE_SKILLS),
            "limitations": "a symbolic link or non-directory cannot be verified or cleaned",
        }
    if not directory.is_dir():
        return {
            "path": relative,
            "status": "missing",
            "complete": False,
            "method": "none",
            "visible_skills": [],
            "core_skills_missing": list(CORE_SKILLS),
        }
    static = NvimPilotAdapter.static_check_skills_dir(directory)
    if not preview_available:
        return {
            "path": relative,
            "status": "unverified",
            "complete": False,
            "method": "static",
            "visible_skills": static["visible_skills"],
            "core_skills_missing": static["core_skills_missing"],
            "limitations": static["limitations"],
        }
    try:
        safe_directory = safe_join(root, relative)
    except PathSafetyError as exc:
        return {
            "path": relative,
            "status": "error",
            "complete": False,
            "method": "filesystem",
            "detail": str(exc),
            "visible_skills": static["visible_skills"],
            "core_skills_missing": static["core_skills_missing"],
            "limitations": static["limitations"],
        }
    project_names = project_skill_names(listed_names)
    plan = adapter.inspect_skills_dir(safe_directory, names=project_names or None)
    if not plan.valid:
        return {
            "path": relative,
            "status": "error",
            "complete": False,
            "method": "nvim-pilot-dry-run",
            "detail": plan.parse_error
            or plan.stderr.strip()
            or "install preview could not be confirmed",
            "missing_files": list(plan.creates),
            "conflicts": list(plan.conflicts),
            "managed_files": 0,
        }
    problems = [] if plan.conflicts else verify_skill_plan(safe_directory, plan, project_names)
    if plan.conflicts:
        status = "conflict"
    elif not plan.complete or problems:
        status = "incomplete"
    else:
        status = "complete"
    return {
        "path": relative,
        "status": status,
        "complete": status == "complete",
        "method": "nvim-pilot-dry-run",
        "missing_files": list(plan.creates),
        "replaces": list(plan.replaces),
        "conflicts": list(plan.conflicts),
        "managed_files": len(plan.managed_files),
        "problems": problems,
    }


def _project_section(
    root: Path,
    adapter: NvimPilotAdapter,
    preview_available: bool,
    listed_names: tuple[str, ...],
) -> dict[str, Any]:
    detected = (
        (root / "lux.toml").is_file()
        or (root / ".agents" / "rules").is_dir()
        or (root / "lua").is_dir()
        or (root / ".mcp.json").is_file()
    )
    section: dict[str, Any] = {
        "root": str(root),
        "detected": detected,
        "client_configs": None,
        "skills": None,
        "trust": (
            "Client trust/approval must be confirmed inside each client; a static "
            "config check cannot prove the MCP server is connected or tools callable."
        ),
    }
    if not detected:
        return section
    section["client_configs"] = _project_client_configs(root)
    section["skills"] = {
        "agents": _inspect_skills_dir(
            root, ".agents/skills", adapter, preview_available, listed_names
        ),
        "claude_code": _inspect_skills_dir(
            root, ".claude/skills", adapter, preview_available, listed_names
        ),
    }
    return section


def run_doctor(config: AppConfig) -> Result[dict[str, Any]]:
    """Collect tool and project diagnostics without writing any user configuration."""
    runner = CommandRunner()
    probe_env = minimal_env(config.env)
    report_diagnostics = Result[dict[str, Any]]()

    def diag(level: DiagnosticLevel, code: str, message: str) -> None:
        report_diagnostics.add_diagnostic(level, code, message)

    # --- Required native toolchain ---
    nvim_adapter = NeovimAdapter(config.tools.nvim, runner=runner, env=probe_env)
    nvim_info: dict[str, Any]
    if not nvim_adapter.is_available():
        nvim_info = {
            "name": "nvim",
            "required": True,
            "status": "missing",
            "path": None,
            "version": None,
            "compatible": False,
            "discoverable": False,
            "version_compatible": False,
            "isolated_ok": False,
            "isolated_startup": {
                "status": "skipped",
                "ok": False,
                "returncode": None,
                "reason": "nvim executable was not found",
            },
            "advice": "Install Neovim >= 0.10 and ensure `nvim` is on PATH or set NVIM_FORGE_NVIM.",
        }
        diag("error", "nvim_missing", nvim_info["advice"])
    else:
        probe = nvim_adapter.probe(env=probe_env)
        resolved = runner.resolve(config.tools.nvim or "nvim", env=probe_env)
        compatible = probe.compatible and probe.version_tuple is not None
        isolated_result = nvim_adapter.probe_isolated(base_env=config.env)
        isolated_reason: str | None = None
        if not isolated_result.ok:
            detail = (isolated_result.stderr or isolated_result.stdout).strip()
            isolated_reason = detail[:500] if detail else isolated_result.summary()
        isolated_info = {
            "status": "ok" if isolated_result.ok else "failed",
            "ok": isolated_result.ok,
            "returncode": isolated_result.returncode,
            "reason": isolated_reason,
        }
        status = (
            "ok"
            if compatible and isolated_result.ok
            else ("incompatible" if not compatible else "isolated_failed")
        )
        advice: str | None
        if not compatible:
            advice = (
                "; ".join(probe.issues)
                or "Use Neovim >= 0.10 with LuaJIT for Neovim plugin development."
            )
        elif not isolated_result.ok:
            advice = (
                "nvim starts with your real HOME but failed in an isolated HOME/XDG sandbox; "
                "set NVIM_FORGE_NVIM to the real Neovim binary instead of a launcher shim "
                f"(reason: {isolated_reason})"
            )
        else:
            advice = None
        nvim_info = {
            "name": "nvim",
            "required": True,
            "status": status,
            "path": resolved,
            "discoverable": True,
            "version_compatible": compatible,
            "isolated_ok": isolated_result.ok,
            "isolated_startup": isolated_info,
            **probe.to_dict(),
            "advice": advice,
        }
        if not compatible:
            diag("error", "nvim_incompatible", f"nvim incompatible: {nvim_info['advice']}")
        elif not isolated_result.ok:
            diag(
                "error",
                "nvim_isolated_failed",
                f"nvim failed isolated startup: {isolated_reason or isolated_result.summary()}",
            )

    lx_adapter = LuxAdapter(config.tools.lx, runner=runner, env=probe_env)
    lx_info: dict[str, Any]
    if not lx_adapter.is_available():
        lx_info = {
            "name": "lx",
            "required": True,
            "status": "missing",
            "path": None,
            "version": None,
            "compatible": False,
            "advice": (
                "Install Lux (lx >= 0.55.10) and ensure `lx` is on PATH or set NVIM_FORGE_LX."
            ),
        }
        diag("error", "lx_missing", lx_info["advice"])
    else:
        lx_version = lx_adapter.version()
        compatible, reason = lx_adapter.compatibility()
        lx_info = {
            "name": "lx",
            "required": True,
            "status": "ok" if compatible else "incompatible",
            "path": runner.resolve(config.tools.lx or "lx", env=probe_env),
            "version": lx_version,
            "compatible": compatible,
            "advice": None if compatible else (reason or "Upgrade Lux to >= 0.55.10."),
        }
        if not compatible:
            diag("error", "lx_incompatible", f"lx incompatible: {lx_info['advice']}")

    git_adapter = GitAdapter(config.tools.git, runner=runner, env=probe_env)
    git_info: dict[str, Any]
    if not git_adapter.is_available():
        git_info = {
            "name": "git",
            "required": False,
            "conditional_required": True,
            "status": "missing",
            "path": None,
            "version": None,
            "advice": "Git is required when fetching dependencies or initializing repositories.",
        }
        diag("warning", "git_missing", git_info["advice"])
    else:
        git_info = {
            "name": "git",
            "required": False,
            "conditional_required": True,
            "status": "ok",
            "path": runner.resolve(config.tools.git or "git", env=probe_env),
            "version": git_adapter.version(),
            "advice": None,
        }

    # --- Optional formatting/lint/LSP tools ---
    optional_tools: dict[str, Any] = {}
    for name, env_var, advice in OPTIONAL_TOOLS:
        info = _probe_optional_tool(
            name, env_var, advice, config=config, runner=runner, probe_env=probe_env
        )
        optional_tools[name] = info
        if info["status"] == "missing":
            diag("warning", f"{name}_missing", f"optional tool missing: {name} ({advice})")

    # --- nvim-pilot section (does not fail plain doctor when absent) ---
    mcp_adapter = NvimPilotAdapter(config.tools.nvim_pilot, env=probe_env, runner=runner)
    mcp_info: dict[str, Any]
    listing: SkillListingResult | None = None
    preview_available = False
    if not mcp_adapter.is_available():
        mcp_info = {
            "name": "nvim-pilot",
            "required": False,
            "status": "missing",
            "available": False,
            "path": None,
            "version": None,
            "skills_subcommand": False,
            "skills": [],
            "skills_list_ok": False,
            "core_skills_missing": [],
            "optional_skills_missing": [],
            "advice": (
                "Install nvim-pilot >= 0.8.0 for automatic project client config and skills. "
                "Plain native checks work without it; new/init require it unless --no-mcp."
            ),
        }
        diag("warning", "nvim_pilot_missing", mcp_info["advice"])
    else:
        compatible, reason = mcp_adapter.compatibility()
        listing = mcp_adapter.inspect_skills_list()
        command_available = listing.command_available
        preview_available = listing.ok
        entries: list[dict[str, str]] = (
            [entry.to_dict() for entry in listing.entries] if listing.ok else []
        )
        project_names = list(listing.project_names) if listing.ok else []
        global_only = list(listing.global_only_names) if listing.ok else []
        core_missing = list(listing.core_missing) if listing.ok else []
        optional_missing = list(listing.optional_missing) if listing.ok else []
        status = "ok"
        advice: str | None = None
        if not compatible:
            status = "incompatible"
            advice = reason or "Upgrade nvim-pilot."
        elif not command_available:
            status = "incompatible"
            advice = f"skills subcommand unavailable: {listing.error or 'unknown error'}"
        elif not listing.ok:
            status = "incompatible"
            advice = f"skills list could not be confirmed: {listing.error or 'unknown output'}"
        elif core_missing:
            status = "incomplete"
            advice = "missing core skills: " + ", ".join(core_missing)
        mcp_info = {
            "name": "nvim-pilot",
            "required": False,
            "status": status,
            "available": True,
            "path": mcp_adapter.executable_path(),
            "version": mcp_adapter.version(),
            "compatible": compatible,
            "skills_subcommand": command_available,
            "skills": entries,
            "project_skills": project_names,
            "global_only_skills": global_only,
            "skills_list_ok": listing.ok,
            "core_skills_missing": core_missing,
            "optional_skills_missing": optional_missing,
            "advice": advice,
        }
        if not compatible or not command_available or not listing.ok:
            diag("warning", "nvim_pilot_incompatible", f"nvim-pilot issue: {advice}")
        elif core_missing:
            diag(
                "warning",
                "nvim_pilot_core_skills_missing",
                f"nvim-pilot missing core skills: {', '.join(core_missing)}",
            )
        if listing.ok and optional_missing:
            details = "; ".join(
                f"{name} ({SKILL_PURPOSES.get(name, 'known skill')})" for name in optional_missing
            )
            diag(
                "warning",
                "nvim_pilot_optional_skills_missing",
                "optional nvim-pilot skill entry not provided: "
                f"{details}. Related task entries are unavailable; native commands remain usable.",
            )

    project_info = _project_section(
        config.cwd,
        mcp_adapter,
        preview_available,
        listing.project_names if listing is not None and listing.ok else (),
    )

    required_ok = nvim_info["status"] == "ok" and lx_info["status"] == "ok"
    report: dict[str, Any] = {
        "schema": "nvim-forge.doctor/v1",
        "platform": {
            "system": platform.system(),
            "release": platform.release(),
            "machine": platform.machine(),
            "python": platform.python_version(),
        },
        "native_tools": {"nvim": nvim_info, "lx": lx_info, "git": git_info},
        "optional_tools": optional_tools,
        "nvim_pilot": mcp_info,
        "project": project_info,
        "required_ok": required_ok,
        "tested_tool_versions": {
            "nvim": "0.13.0-dev (local), minimum 0.10.0",
            "lux": "0.55.10",
            "nvim-pilot": "0.8.0",
        },
    }
    result = Result(
        data=report,
        diagnostics=report_diagnostics.diagnostics,
        exit_code=EXIT_OK if required_ok else EXIT_ENVIRONMENT,
    )

    lines = [
        f"nvim: {nvim_info['status']}"
        + (f" ({nvim_info.get('version')})" if nvim_info.get("version") else "")
        + (f" at {nvim_info.get('path')}" if nvim_info.get("path") else ""),
        f"lx: {lx_info['status']}"
        + (f" ({lx_info.get('version')})" if lx_info.get("version") else "")
        + (f" at {lx_info.get('path')}" if lx_info.get("path") else ""),
        f"git: {git_info['status']}",
        f"nvim-pilot: {mcp_info['status']}"
        + (f" ({mcp_info.get('version')})" if mcp_info.get("version") else "")
        + (
            " skills="
            + (
                "ok"
                if listing is not None and listing.ok
                else (
                    "error" if listing is not None and listing.command_available else "unavailable"
                )
            )
        ),
        "optional: "
        + ", ".join(
            f"{name}={'ok' if info['status'] == 'ok' else info['status']}"
            for name, info in optional_tools.items()
        ),
    ]
    if project_info["detected"]:
        configs = project_info["client_configs"] or {}
        skills = project_info["skills"] or {}
        lines.append(
            "project: "
            f"claude={configs['claude_code']['status']}, "
            f"codex={configs['codex']['status']}, "
            f".agents/skills={skills['agents']['status']}, "
            f".claude/skills={skills['claude_code']['status']}"
        )
        lines.append(
            "trust: client approval is still required; static checks cannot prove MCP connectivity"
        )
    else:
        lines.append("project: no generated project detected in current directory")
    if not required_ok:
        lines.append("result: required tools missing or incompatible (exit 3)")
    else:
        lines.append("result: required toolchain OK")
    result.message = "\n".join(lines)
    return result
