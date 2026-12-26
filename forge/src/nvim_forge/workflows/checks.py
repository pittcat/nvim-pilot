"""Static check, formatting and documentation workflows."""

from __future__ import annotations

import json
import os
import shutil
import tomllib
from pathlib import Path
from typing import Any

from nvim_forge.adapters import CommandRunner, LuxAdapter, NeovimAdapter, minimal_env
from nvim_forge.config import AppConfig, resolve_executable
from nvim_forge.errors import (
    EXIT_ENVIRONMENT,
    EXIT_ERROR,
    EXIT_OK,
    EnvironmentProblemError,
    PathSafetyError,
)
from nvim_forge.paths import atomic_write_bytes, safe_join
from nvim_forge.project import read_project_metadata
from nvim_forge.result import Result
from nvim_forge.workflows.isolated_env import create_isolated_env, resolve_project_root

LUA_DIRS = ("lua", "plugin", "tests", "scripts")
OPTIONAL_TOOL_ENV = {
    "stylua": "NVIM_FORGE_STYLUA",
    "selene": "NVIM_FORGE_SELENE",
}


def _project_root(config: AppConfig) -> Path:
    return resolve_project_root(config)


def _resolve_optional(config: AppConfig, name: str) -> str | None:
    env_var = OPTIONAL_TOOL_ENV.get(name, f"NVIM_FORGE_{name.upper()}")
    return resolve_executable(env_var=env_var, default=name, env=config.env)


def _required_optional_tools(config: AppConfig) -> set[str]:
    raw = config.env.get("NVIM_FORGE_REQUIRE_OPTIONAL", "")
    return {part.strip() for part in raw.split(",") if part.strip()}


def _walk_regular_files(project_root: Path, base: Path, *, suffix: str | None = None) -> list[Path]:
    """Walk under ``base`` without following symlinks and reject any link entry."""
    files: list[Path] = []
    for dirpath, dirnames, filenames in os.walk(base, followlinks=False):
        current = Path(dirpath)
        for name in sorted(dirnames):
            candidate = current / name
            if candidate.is_symlink():
                raise PathSafetyError(
                    f"refusing to traverse symlink directory: {candidate.relative_to(project_root)}"
                )
        for name in sorted(filenames):
            candidate = current / name
            if candidate.is_symlink():
                raise PathSafetyError(
                    f"refusing to use symlink file: {candidate.relative_to(project_root)}"
                )
            if suffix is not None and not candidate.name.endswith(suffix):
                continue
            if not candidate.is_file():
                continue
            safe_join(project_root, candidate.relative_to(project_root))
            files.append(candidate)
    return sorted(files)


def _collect_lua_files(project_root: Path) -> list[Path]:
    files: list[Path] = []
    for directory in LUA_DIRS:
        base = project_root / directory
        if not os.path.lexists(base):
            continue
        safe_join(project_root, directory)
        if not base.is_dir():
            continue
        files.extend(_walk_regular_files(project_root, base, suffix=".lua"))
    return files


def _rel(project_root: Path, path: Path) -> str:
    try:
        return str(path.relative_to(project_root))
    except ValueError:
        return str(path)


def run_check(config: AppConfig) -> Result[dict[str, Any]]:
    """Static validation and health checks for the current plugin project."""
    root = _project_root(config)
    runner = CommandRunner()
    probe_env = minimal_env(config.env)
    result: Result[dict[str, Any]] = Result(data={}, exit_code=EXIT_OK)
    checks: list[dict[str, Any]] = []
    required_tools: dict[str, Any] = {}
    optional_tools: dict[str, Any] = {}
    required_ok = True

    def add_check(name: str, ok: bool, detail: str = "", *, skipped: bool = False) -> None:
        status = "skipped" if skipped else ("pass" if ok else "fail")
        checks.append({"name": name, "status": status, "detail": detail})
        if not ok and not skipped:
            result.add_diagnostic("error", "check_failed", f"{name}: {detail}")

    # --- Required tools ---
    nvim_adapter = NeovimAdapter(config.tools.nvim, runner=runner, env=probe_env)
    if not nvim_adapter.is_available():
        required_ok = False
        required_tools["nvim"] = {
            "status": "missing",
            "path": None,
            "version": None,
            "required": True,
        }
        result.add_diagnostic("error", "nvim_missing", "required tool missing: nvim")
    else:
        probe = nvim_adapter.probe(env=probe_env)
        status = "ok" if probe.compatible else "incompatible"
        isolated_ok = True
        isolated_reason: str | None = None
        if status == "ok":
            isolated = nvim_adapter.probe_isolated(base_env=config.env)
            isolated_ok = isolated.ok
            if not isolated.ok:
                status = "isolated_failed"
                detail = (isolated.stderr or isolated.stdout).strip()
                isolated_reason = detail[:500] if detail else isolated.summary()
        if status != "ok":
            required_ok = False
        required_tools["nvim"] = {
            "status": status,
            "path": runner.resolve(config.tools.nvim or "nvim", env=probe_env),
            "version": probe.version,
            "lua": probe.lua_version,
            "required": True,
            "isolated_ok": isolated_ok,
            "isolated_error": isolated_reason,
        }
        if not probe.compatible:
            result.add_diagnostic(
                "error", "nvim_incompatible", "nvim incompatible: " + "; ".join(probe.issues)
            )
        elif not isolated_ok:
            result.add_diagnostic(
                "error",
                "nvim_isolated_failed",
                "nvim failed isolated startup: "
                + (isolated_reason or "launcher depends on real HOME; set NVIM_FORGE_NVIM"),
            )

    lux_adapter = LuxAdapter(config.tools.lx, runner=runner, env=probe_env)
    if not lux_adapter.is_available():
        required_ok = False
        required_tools["lx"] = {
            "status": "missing",
            "path": None,
            "version": None,
            "required": True,
        }
        result.add_diagnostic("error", "lx_missing", "required tool missing: lx")
    else:
        lux_version = lux_adapter.version()
        compatible, reason = lux_adapter.compatibility()
        required_tools["lx"] = {
            "status": "ok" if compatible else "incompatible",
            "path": runner.resolve(config.tools.lx or "lx", env=probe_env),
            "version": lux_version,
            "required": True,
        }
        if not compatible:
            required_ok = False
            result.add_diagnostic("error", "lx_incompatible", reason or "lx incompatible")

    # --- Static project files ---
    lux_path = root / "lux.toml"
    if not lux_path.is_file():
        add_check("lux.toml", False, "missing lux.toml")
    else:
        try:
            tomllib.loads(lux_path.read_text(encoding="utf-8"))
            add_check("lux.toml", True, "parsed")
        except tomllib.TOMLDecodeError as exc:
            add_check("lux.toml", False, f"invalid TOML: {exc}")

    project_metadata, metadata_conflicts = read_project_metadata(root)
    template_id: str | None = None
    if metadata_conflicts:
        add_check("project metadata", False, metadata_conflicts[0]["message"])
    elif project_metadata is not None:
        template_id = str(project_metadata["template"])
        add_check("project metadata", True, f"template: {template_id}")
    else:
        add_check("project metadata", True, "absent (legacy project)", skipped=True)

    lock_path = root / "lux.lock"
    if not lock_path.is_file():
        add_check("lux.lock", False, "missing lux.lock; run `lx sync --lua-version 5.1`")
    else:
        try:
            lock_data = json.loads(lock_path.read_text(encoding="utf-8"))
            ok = isinstance(lock_data, dict) and "version" in lock_data
            add_check("lux.lock", ok, "parsed" if ok else "missing version field")
        except json.JSONDecodeError as exc:
            add_check("lux.lock", False, f"invalid JSON: {exc}")

    for rel, kind in (
        (".luarc.json", "json"),
        ("stylua.toml", "toml"),
        ("selene.toml", "toml"),
        (".mcp.json", "json"),
        (".codex/config.toml", "toml"),
    ):
        path = root / rel
        if not path.is_file():
            add_check(rel, True, "absent (optional)", skipped=True)
            continue
        try:
            text = path.read_text(encoding="utf-8")
            if kind == "json":
                json.loads(text)
            else:
                tomllib.loads(text)
            add_check(rel, True, "parsed")
        except (json.JSONDecodeError, tomllib.TOMLDecodeError) as exc:
            add_check(rel, False, f"invalid {kind}: {exc}")

    entry_modules = (
        sorted(p.parent.name for p in (root / "lua").glob("*/init.lua") if p.is_file())
        if (root / "lua").is_dir()
        else []
    )
    add_check(
        "lua entry module",
        bool(entry_modules),
        f"found: {', '.join(entry_modules)}" if entry_modules else "no lua/<namespace>/init.lua",
    )
    plugin_dir = root / "plugin"
    if template_id == "library":
        add_check("plugin entry", True, "not required for library template", skipped=True)
    elif not plugin_dir.is_dir():
        add_check("plugin entry", True, "no plugin directory (library-style)", skipped=True)
    else:
        plugin_files = sorted(plugin_dir.glob("*.lua"))
        add_check(
            "plugin entry",
            bool(plugin_files),
            ", ".join(_rel(root, p) for p in plugin_files) if plugin_files else "no plugin/*.lua",
        )
    for required_file in ("tests/minimal_init.lua", "tests/smoke.lua", "scripts/test.lua"):
        add_check(
            required_file,
            (root / required_file).is_file(),
            "present" if (root / required_file).is_file() else "missing",
        )

    lua_files = _collect_lua_files(root)
    add_check("lua files discovered", bool(lua_files), f"{len(lua_files)} file(s)")

    # --- Lua syntax via real Neovim LuaJIT ---
    if required_tools["nvim"]["status"] == "ok" and lua_files:
        syntax = nvim_adapter.check_lua_syntax(lua_files, env=probe_env)
        add_check(
            "lua syntax (Neovim LuaJIT)",
            syntax.ok,
            "all files parse" if syntax.ok else syntax.summary(),
        )
    else:
        add_check("lua syntax (Neovim LuaJIT)", False, "skipped: nvim unavailable", skipped=True)

    # --- Health check via minimal isolated init ---
    namespace = entry_modules[0] if entry_modules else None
    health_module = root / "lua" / namespace / "health.lua" if namespace else None
    isolated = create_isolated_env(root, base_env=config.env, keep=False)
    try:
        if health_module is None or not health_module.is_file():
            add_check("health check", True, "no health module in template", skipped=True)
        elif required_tools["nvim"]["status"] == "ok" and namespace:
            health_script = (
                "local ns=" + json.dumps(namespace) + ";"
                "local ok,mod=pcall(require,ns..'.health');"
                "if not ok or type(mod)~='table' or type(mod.check)~='function' then "
                "io.stderr:write('health module missing');os.exit(1) end;"
                "local errs={};local orig=vim.health;"
                "vim.health={start=function() end,ok=function() end,info=function() end,"
                "warn=function(m) end,error=function(m) table.insert(errs,tostring(m)) end};"
                "local ran,err=pcall(mod.check);vim.health=orig;"
                "if not ran then io.stderr:write(tostring(err));os.exit(1) end;"
                "if #errs>0 then io.stderr:write(table.concat(errs,'\\n'));os.exit(1) end;"
                "io.stdout:write('health: ok');io.stdout:flush()"
            )
            init_path = root / "tests" / "minimal_init.lua"
            if init_path.is_file():
                health_result = runner.run(
                    [
                        config.tools.nvim or "nvim",
                        "--headless",
                        "-u",
                        str(init_path),
                        "-i",
                        "NONE",
                        "-c",
                        f"lua {health_script}",
                        "-c",
                        "qa!",
                    ],
                    cwd=root,
                    env=isolated.env,
                    timeout=60,
                )
                add_check(
                    "health check",
                    health_result.ok and "health: ok" in health_result.stdout,
                    "ok" if health_result.ok else health_result.summary(),
                )
            else:
                add_check("health check", False, "tests/minimal_init.lua missing", skipped=True)
        else:
            add_check("health check", False, "skipped: nvim/namespace unavailable", skipped=True)
    finally:
        isolated.cleanup()

    # --- Optional tools ---
    required_optional = _required_optional_tools(config)
    for name in ("stylua", "selene"):
        executable = _resolve_optional(config, name)
        if not executable:
            optional_tools[name] = {
                "status": "missing",
                "path": None,
                "version": None,
                "required": name in required_optional,
            }
            if name in required_optional:
                required_ok = False
                result.add_diagnostic(
                    "error", f"{name}_missing", f"CI-required optional tool missing: {name}"
                )
            else:
                result.add_diagnostic(
                    "warning", f"{name}_missing", f"optional tool missing: {name}"
                )
            continue
        version_result = runner.run([executable, "--version"], env=probe_env, timeout=15)
        version = (version_result.stdout or version_result.stderr).strip().splitlines()
        tool_check: dict[str, Any] = {
            "status": "ok",
            "path": executable,
            "version": version[0].strip() if version else None,
            "required": name in required_optional,
        }
        lua_rel = [_rel(root, p) for p in lua_files]
        if lua_rel:
            if name == "stylua":
                tool_result = runner.run(
                    [executable, "--check", *lua_rel],
                    cwd=root,
                    env=probe_env,
                    timeout=120,
                )
            else:
                tool_result = runner.run(
                    [executable, *lua_rel],
                    cwd=root,
                    env=probe_env,
                    timeout=120,
                )
            tool_check["returncode"] = tool_result.returncode
            if not tool_result.ok:
                tool_check["status"] = "fail"
                add_check(f"{name} check", False, tool_result.summary())
            else:
                add_check(f"{name} check", True, "ok")
        optional_tools[name] = tool_check

    failed = sum(1 for c in checks if c["status"] == "fail")
    skipped = sum(1 for c in checks if c["status"] == "skipped")
    passed = sum(1 for c in checks if c["status"] == "pass")
    exit_code = EXIT_OK
    if not required_ok:
        exit_code = EXIT_ENVIRONMENT
    elif failed > 0:
        exit_code = EXIT_ERROR
    result.exit_code = exit_code
    result.data = {
        "project_root": str(root),
        "required_ok": required_ok,
        "required_tools": required_tools,
        "optional_tools": optional_tools,
        "checks": checks,
        "counts": {"passed": passed, "failed": failed, "skipped": skipped},
        "exit_code": exit_code,
    }
    state = "ok" if exit_code == EXIT_OK else "failed"
    lines = [f"check: {state} ({passed} passed, {failed} failed, {skipped} skipped)"]
    for check in checks:
        if check["status"] != "pass":
            lines.append(f"- {check['status']}: {check['name']} ({check['detail']})")
    if not required_ok:
        missing = [k for k, v in required_tools.items() if v["status"] != "ok"]
        lines.append(f"required tool issue: {', '.join(missing)}")
    result.message = "\n".join(lines)
    return result


def run_fmt(config: AppConfig, *, check: bool = False) -> Result[dict[str, Any]]:
    """Format project Lua files with StyLua (or verify with --check)."""
    root = _project_root(config)
    executable = _resolve_optional(config, "stylua")
    if not executable:
        raise EnvironmentProblemError(
            "stylua is required for `nvim-forge fmt`",
            code="stylua_missing",
            hint=(
                "Install StyLua or set NVIM_FORGE_STYLUA; `fmt --check` never writes files. "
                "Lux's formatter also depends on StyLua."
            ),
        )
    try:
        lua_files = _collect_lua_files(root)
    except PathSafetyError as exc:
        result = Result(
            data={"check": check, "files": [], "status": "failed"},
            exit_code=EXIT_ERROR,
        )
        result.add_diagnostic("error", "fmt_path_unsafe", str(exc))
        result.message = f"fmt: refused unsafe path: {exc}"
        return result
    if not lua_files:
        result = Result(data={"check": check, "files": [], "returncode": 1}, exit_code=EXIT_ERROR)
        result.add_diagnostic("error", "no_lua_files", "no Lua files found under project")
        result.message = "fmt: no Lua files found"
        return result
    rel_files = [_rel(root, path) for path in lua_files]
    argv = [executable]
    if check:
        argv.append("--check")
    argv.extend(rel_files)
    runner = CommandRunner()
    run_result = runner.run(
        argv,
        cwd=root,
        env=minimal_env(config.env),
        timeout=180,
    )
    if run_result.ok:
        message = (
            f"fmt --check: ok ({len(rel_files)} file(s))"
            if check
            else f"fmt: formatted {len(rel_files)} file(s)"
        )
        return Result(
            data={
                "check": check,
                "files": rel_files,
                "returncode": 0,
                "duration_ms": round(run_result.duration_seconds * 1000),
            },
            message=message,
        )
    result = Result(
        data={
            "check": check,
            "files": rel_files,
            "returncode": run_result.returncode,
            "stdout": run_result.stdout[:4000],
            "stderr": run_result.stderr[:4000],
            "failure_kind": run_result.failure_kind,
        },
        exit_code=EXIT_ERROR,
    )
    result.add_diagnostic("error", "fmt_failed", f"stylua failed: {run_result.summary()}")
    result.message = f"fmt{' --check' if check else ''}: failed ({run_result.summary()})"
    return result


def run_docs(config: AppConfig, *, check: bool = False) -> Result[dict[str, Any]]:
    """Generate or validate help documentation and helptags."""
    root = _project_root(config)

    def unsafe_failure(exc: Exception) -> Result[dict[str, Any]]:
        result = Result(
            data={"check": check, "doc_files": [], "status": "failed"},
            exit_code=EXIT_ERROR,
        )
        result.add_diagnostic("error", "docs_path_unsafe", str(exc))
        result.message = f"docs: refused unsafe path: {exc}"
        return result

    doc_dir = root / "doc"
    try:
        if os.path.lexists(doc_dir):
            safe_join(root, "doc")
        if doc_dir.is_dir() and not doc_dir.is_symlink():
            for entry in sorted(doc_dir.iterdir()):
                if entry.is_symlink():
                    raise PathSafetyError(f"refusing symlink in doc directory: doc/{entry.name}")
        doc_files = (
            sorted(doc_dir.glob("*.txt")) if doc_dir.is_dir() and not doc_dir.is_symlink() else []
        )
        tags_path = doc_dir / "tags"
        if os.path.lexists(tags_path):
            safe_join(root, "doc/tags")
            if tags_path.is_symlink() or not tags_path.is_file():
                raise PathSafetyError("doc/tags is a symlink or not a regular file")
    except PathSafetyError as exc:
        return unsafe_failure(exc)
    if not doc_files:
        result = Result(
            data={"check": check, "doc_files": [], "status": "failed"},
            exit_code=EXIT_ERROR,
        )
        result.add_diagnostic("error", "docs_missing", "no doc/*.txt files found")
        result.message = "docs: no doc/*.txt files found"
        return result
    if not config.tools.nvim:
        raise EnvironmentProblemError(
            "nvim is required for docs validation",
            code="nvim_missing",
            hint="Install Neovim >= 0.10 or set NVIM_FORGE_NVIM.",
        )
    runner = CommandRunner()
    isolated = create_isolated_env(root, base_env=config.env, keep=False)
    try:
        nvim = config.tools.nvim
        probe_env = minimal_env(config.env)
        if runner.resolve(nvim, env=probe_env) is None:
            raise EnvironmentProblemError("nvim executable not found", code="nvim_missing")
        tags_path = doc_dir / "tags"
        temp_doc = isolated.root / "doc"
        temp_doc.mkdir(parents=True, exist_ok=True)
        for path in doc_files:
            shutil.copy2(path, temp_doc / path.name)
        gen = runner.run(
            [nvim, "--headless", "-u", "NONE", "-i", "NONE", "-c", "helptags doc", "-c", "qa!"],
            cwd=isolated.root,
            env=isolated.env,
            timeout=60,
        )
        if not gen.ok:
            result = Result(
                data={"check": check, "doc_files": [], "status": "failed"},
                exit_code=EXIT_ERROR,
            )
            result.add_diagnostic("error", "helptags_failed", gen.summary())
            result.message = f"docs{' --check' if check else ''}: helptags failed: {gen.summary()}"
            return result
        generated_path = temp_doc / "tags"
        if not generated_path.is_file():
            result = Result(
                data={"check": check, "doc_files": [_rel(root, p) for p in doc_files]},
                exit_code=EXIT_ERROR,
            )
            result.add_diagnostic("error", "helptags_missing", "helptags generated no tags file")
            result.message = f"docs{' --check' if check else ''}: helptags generated no tags file"
            return result
        generated_tags = generated_path.read_text(encoding="utf-8", errors="replace")
        if check:
            if not tags_path.is_file():
                result = Result(
                    data={
                        "check": True,
                        "doc_files": [_rel(root, p) for p in doc_files],
                        "status": "failed",
                    },
                    exit_code=EXIT_ERROR,
                )
                result.add_diagnostic(
                    "error",
                    "helptags_missing",
                    "doc/tags is missing; run `nvim-forge docs` to generate it",
                )
                result.message = "docs --check: doc/tags missing"
                return result
            existing_tags = tags_path.read_text(encoding="utf-8", errors="replace")
            if generated_tags != existing_tags:
                result = Result(
                    data={
                        "check": True,
                        "doc_files": [_rel(root, p) for p in doc_files],
                        "status": "out_of_date",
                    },
                    exit_code=EXIT_ERROR,
                )
                result.add_diagnostic(
                    "error",
                    "helptags_outdated",
                    "doc/tags is out of date; run `nvim-forge docs` (check mode writes nothing)",
                )
                result.message = "docs --check: doc/tags out of date"
                return result
        else:
            try:
                safe_join(root, "doc/tags")
            except PathSafetyError as exc:
                return unsafe_failure(exc)
            try:
                atomic_write_bytes(tags_path, generated_tags.encode("utf-8"), overwrite=True)
            except OSError as exc:
                result = Result(
                    data={"check": False, "doc_files": [_rel(root, p) for p in doc_files]},
                    exit_code=EXIT_ERROR,
                )
                result.add_diagnostic("error", "helptags_write_failed", str(exc))
                result.message = f"docs: failed to write doc/tags: {exc}"
                return result

        # Verify :help resolves the first doc file via runtimepath.
        topic = doc_files[0].name
        verify_script = (
            "local ok,err=pcall(vim.api.nvim_cmd,{cmd='help',args={" + json.dumps(topic) + "}},{});"
            "if not ok then io.stderr:write(tostring(err));os.exit(1) end;"
            "local name=vim.fn.expand('%:t');io.stdout:write(name);io.stdout:flush()"
        )
        verify = runner.run(
            [
                nvim,
                "--headless",
                "-u",
                "NONE",
                "-i",
                "NONE",
                "-c",
                f"lua vim.opt.rtp:append({json.dumps(str(root), ensure_ascii=False)})",
                "-c",
                f"lua {verify_script}",
                "-c",
                "qa!",
            ],
            cwd=root,
            env=isolated.env,
            timeout=60,
        )
        help_ok = verify.ok and topic in verify.stdout
        if not help_ok:
            result = Result(
                data={
                    "check": check,
                    "doc_files": [_rel(root, p) for p in doc_files],
                    "status": "failed",
                },
                exit_code=EXIT_ERROR,
            )
            result.add_diagnostic(
                "error",
                "help_lookup_failed",
                f":help {topic} failed: {verify.summary()}",
            )
            result.message = f"docs: :help {topic} verification failed"
            return result
        return Result(
            data={
                "check": check,
                "doc_files": [_rel(root, p) for p in doc_files],
                "helptags": _rel(root, tags_path),
                "help_topic": topic,
                "status": "ok",
            },
            message=(
                f"docs --check: ok ({topic} resolved, helptags up to date)"
                if check
                else f"docs: generated {_rel(root, tags_path)} and verified :help {topic}"
            ),
        )
    finally:
        isolated.cleanup()
