"""Plugin-manager verification workflow using the generated native entry point."""

from __future__ import annotations

import json
import os
import re
import time
from collections.abc import Mapping
from pathlib import Path
from typing import Any

from nvim_forge.adapters import CommandRunner, NeovimAdapter, minimal_env
from nvim_forge.config import AppConfig
from nvim_forge.errors import (
    EXIT_ENVIRONMENT,
    EXIT_ERROR,
    EXIT_OK,
    EXIT_TEST,
    EXIT_USAGE,
    EnvironmentProblemError,
    UsageError,
)
from nvim_forge.project import metadata_names, read_project_metadata
from nvim_forge.result import DiagnosticLevel, Result
from nvim_forge.workflows.isolated_env import nvim_isolation_error, resolve_project_root

VERIFY_PROTOCOL = "nvim-forge.verify/v1"
VERIFY_ENTRY = "scripts/verify.lua"
VERIFY_HELPERS = "scripts/verify/managers.lua"
VERIFY_FEATURE = "scripts/verify/feature.lua"
VERIFY_FILES = (VERIFY_ENTRY, VERIFY_HELPERS, VERIFY_FEATURE)
MANAGERS = ("lazy", "vim-plug", "all")
SOURCES = ("local", "git", "remote")
PLUGIN_STAGES = (
    "prepare",
    "install",
    "startup",
    "first_use",
    "config",
    "feature",
    "health",
    "uninstall",
    "post_uninstall",
    "cleanup",
)
LIBRARY_STAGES = (
    "prepare",
    "install",
    "startup",
    "feature",
    "uninstall",
    "post_uninstall",
    "cleanup",
)
VALID_TEMPLATES = {"basic", "library", "tui", "agent", "rpc", "cli"}
VALID_STATUS = {"passed", "failed", "blocked", "skipped"}
VALID_CLEANUP_STATUS = {"passed", "failed", "skipped"}
VALID_LEVELS = {"info", "warning", "error"}
DEFAULT_TIMEOUT = 180.0
ENV_LAZY_PATH = "NVIM_FORGE_LAZY_PATH"
ENV_PLUG_PATH = "NVIM_FORGE_PLUG_PATH"
ENV_MORPH_PATH = "NVIM_FORGE_MORPH_PATH"
ENV_VERIFY_TIMEOUT = "NVIM_FORGE_VERIFY_TIMEOUT"
_SECRET_KEY_RE = re.compile(r"(TOKEN|SECRET|PASSWORD|PASSWD|CREDENTIAL|API_KEY|_KEY$)", re.I)
_URL_CREDENTIAL_RE = re.compile(r"(https?://)[^/\s:@]+(?::[^/\s@]*)?@")
_COMMIT_RE = re.compile(r"^[0-9a-f]{40}$")


def redact_text(text: str, env: Mapping[str, str]) -> str:
    """Remove credential-bearing URLs and secret-looking environment values."""
    result = str(text)
    secrets = []
    for key, value in env.items():
        if not isinstance(value, str) or len(value) < 4:
            continue
        if _SECRET_KEY_RE.search(str(key)):
            secrets.append(value)
    for secret in sorted(set(secrets), key=len, reverse=True):
        result = result.replace(secret, "***")
    return _URL_CREDENTIAL_RE.sub(r"\1***@", result)


def redact_value(value: Any, env: Mapping[str, str]) -> Any:
    if isinstance(value, str):
        return redact_text(value, env)
    if isinstance(value, dict):
        return {redact_text(str(key), env): redact_value(item, env) for key, item in value.items()}
    if isinstance(value, list):
        return [redact_value(item, env) for item in value]
    if isinstance(value, tuple):
        return [redact_value(item, env) for item in value]
    return value


def _has_control(text: str) -> bool:
    return any(ord(ch) < 32 or ord(ch) == 127 for ch in text)


def _has_dotdot_component(raw: str) -> bool:
    if raw == "..":
        return True
    parts = re.split(r"[/\\]", raw)
    return ".." in parts or raw.startswith("../") or raw.startswith("..\\")


def _validate_path_arg(raw: str | os.PathLike[str] | None, label: str) -> str | None:
    if raw is None:
        return None
    text = os.fspath(raw)
    if not isinstance(text, str) or not text:
        raise UsageError(f"{label} must not be empty")
    if _has_control(text):
        raise UsageError(f"{label} must not contain control characters or newlines")
    if _has_dotdot_component(text):
        raise UsageError(
            f"{label} must not contain path traversal ('..'): {text}",
            code="path_traversal",
            hint="Pass an explicit absolute path without '..' components.",
        )
    return text


def _validate_remote_url(repo: str | None) -> str:
    if not isinstance(repo, str) or not repo:
        raise UsageError("--repo must be a non-empty HTTPS repository URL")
    if _has_control(repo) or any(ch.isspace() for ch in repo):
        raise UsageError("--repo must not contain whitespace or control characters")
    if "@" in repo:
        raise UsageError(
            "--repo must not contain credentials or userinfo ('@')",
            hint=(
                "Use a credential-free HTTPS URL; provide credentials through your Git "
                "credential helper if needed."
            ),
        )
    if not re.match(r"^https://[^/]+/.+", repo):
        raise UsageError("--repo must be an explicit trusted HTTPS URL (https://host/owner/repo)")
    if "?" in repo or "#" in repo:
        raise UsageError("--repo must not contain query or fragment components")
    path_part = re.sub(r"^https://[^/]+", "", repo)
    if _has_dotdot_component(path_part):
        raise UsageError("--repo path must not contain '..' components", code="path_traversal")
    return repo


def _validate_commit(commit: str | None) -> str:
    if not isinstance(commit, str):
        raise UsageError("--commit must be a full 40-character hexadecimal Git commit")
    lowered = commit.lower()
    if not _COMMIT_RE.match(lowered):
        raise UsageError("--commit must be a full 40-character hexadecimal Git commit")
    return lowered


def _validate_arguments(
    *,
    manager: str,
    source: str,
    repo: str | None,
    commit: str | None,
) -> tuple[str, str]:
    if manager not in MANAGERS:
        raise UsageError(
            f"unsupported manager: {manager!r}",
            hint="Supported managers: lazy, vim-plug, all",
        )
    if source not in SOURCES:
        raise UsageError(
            f"unsupported source: {source!r}",
            hint="Supported sources: local, git, remote",
        )
    if source == "remote":
        if repo is None or commit is None:
            raise UsageError(
                "--source remote requires both --repo and --commit",
                code="verify_missing_remote_inputs",
                hint="Pass a credential-free trusted HTTPS --repo and a full 40-hex --commit.",
            )
        _validate_remote_url(repo)
        commit = _validate_commit(commit)
    elif repo is not None or commit is not None:
        raise UsageError("--repo and --commit are only valid with --source remote")
    return source, commit or ""


def _resolve_timeout(config: AppConfig, timeout: float | None) -> float:
    if timeout is not None:
        value = float(timeout)
        if value <= 0:
            raise UsageError("verify timeout must be positive")
        return value
    raw = config.env.get(ENV_VERIFY_TIMEOUT)
    if raw is None or not str(raw).strip():
        return DEFAULT_TIMEOUT
    try:
        value = float(str(raw))
    except ValueError as exc:
        raise UsageError(f"invalid {ENV_VERIFY_TIMEOUT}: {raw!r}") from exc
    if value <= 0:
        raise UsageError(f"{ENV_VERIFY_TIMEOUT} must be positive")
    return value


def _resolve_optional_path(
    config: AppConfig, explicit: str | Path | None, env_name: str, label: str
) -> str | None:
    raw: str | Path | None = explicit
    if raw is None:
        env_value = config.env.get(env_name)
        if env_value is not None and str(env_value) != "":
            raw = str(env_value)
    text = _validate_path_arg(raw, label)
    if text is None:
        return None
    path = Path(text).expanduser()
    if not path.is_absolute():
        path = config.cwd / path
    return str(path)


def _load_metadata(root: Path) -> dict[str, str] | None:
    payload, conflicts = read_project_metadata(root)
    if conflicts:
        raise UsageError(
            f"project metadata is invalid: {conflicts[0]['message']}",
            code="metadata_invalid",
            hint="Fix or remove .nvim-forge.json, or pass explicit project paths.",
            details={"conflicts": conflicts, "project_root": str(root)},
        )
    if payload is None:
        return None
    names = metadata_names(payload)
    if names is None:
        raise UsageError(
            "project metadata is missing complete project names",
            code="metadata_invalid",
        )
    template = str(payload["template"])
    if template not in VALID_TEMPLATES:
        raise UsageError(
            f"project metadata has unknown template: {template!r}",
            code="metadata_invalid",
        )
    return {
        "template": template,
        "namespace": names.namespace,
        "project_name": names.project_name,
    }


def _nonempty_str(value: Any) -> bool:
    return isinstance(value, str) and bool(value.strip())


def _is_number(value: Any) -> bool:
    return isinstance(value, int | float) and not isinstance(value, bool)


def _validate_diagnostics(value: Any, label: str, errors: list[str]) -> None:
    if not isinstance(value, list):
        errors.append(f"{label} must be a list")
        return
    for index, item in enumerate(value):
        if not isinstance(item, dict):
            errors.append(f"{label}[{index}] is not an object")
            continue
        if item.get("level") not in VALID_LEVELS:
            errors.append(f"{label}[{index}] has invalid level")
        if not _nonempty_str(item.get("code")):
            errors.append(f"{label}[{index}] has invalid code")
        if not isinstance(item.get("message"), str):
            errors.append(f"{label}[{index}] has invalid message")


def _validate_cleanup(value: Any, label: str, errors: list[str]) -> None:
    if not isinstance(value, dict):
        errors.append(f"{label} must be an object")
        return
    status = value.get("status")
    if status not in VALID_CLEANUP_STATUS:
        errors.append(f"{label} has invalid status: {status!r}")
    if status in {"failed", "skipped"} and not _nonempty_str(value.get("reason")):
        errors.append(f"{label} status {status} requires a reason")
    residual = value.get("residual", [])
    if residual is not None and not isinstance(residual, list):
        errors.append(f"{label} residual must be a list")


def _validate_report(
    report: Any,
    *,
    requested_manager: str,
    requested_source: str,
    metadata: dict[str, str] | None,
    expected_remote_commit: str = "",
) -> list[str]:
    errors: list[str] = []
    if not isinstance(report, dict):
        return ["report is not a JSON object"]
    if report.get("schema_version") != VERIFY_PROTOCOL:
        errors.append(f"unsupported schema_version: {report.get('schema_version')!r}")
    template = report.get("template")
    if not _nonempty_str(template) or template not in VALID_TEMPLATES:
        errors.append(f"invalid template: {template!r}")
        template = "basic"
    namespace = report.get("namespace")
    project_name = report.get("project_name")
    if not _nonempty_str(namespace):
        errors.append("namespace must be a non-empty string")
    if not _nonempty_str(project_name):
        errors.append("project_name must be a non-empty string")
    if not _nonempty_str(report.get("neovim_version")):
        errors.append("neovim_version must be a non-empty string")
    if metadata is not None:
        if report.get("template") != metadata["template"]:
            errors.append(
                f"template {report.get('template')!r} does not match project metadata "
                f"{metadata['template']!r}"
            )
        if report.get("namespace") != metadata["namespace"]:
            errors.append("namespace does not match project metadata")
        if report.get("project_name") != metadata["project_name"]:
            errors.append("project_name does not match project metadata")
    if report.get("source") != requested_source:
        errors.append(
            f"report source {report.get('source')!r} does not match requested source "
            f"{requested_source!r}"
        )
    if "requested_manager" in report and report.get("requested_manager") != requested_manager:
        errors.append("requested_manager does not match the requested manager selection")
    if report.get("manager") != requested_manager:
        errors.append("manager does not match the requested manager selection")
    status = report.get("status")
    if status not in VALID_STATUS:
        errors.append(f"invalid report status: {status!r}")
    if not _is_number(report.get("duration_ms")) or report.get("duration_ms") < 0:
        errors.append("duration_ms must be a non-negative number")
    _validate_diagnostics(report.get("diagnostics"), "diagnostics", errors)
    _validate_cleanup(report.get("cleanup"), "cleanup", errors)

    managers = report.get("managers")
    if not isinstance(managers, list):
        errors.append("managers must be a list")
        managers = []
    expected_names = {"lazy", "vim-plug"} if requested_manager == "all" else {requested_manager}
    seen: set[str] = set()
    required_stages = LIBRARY_STAGES if template == "library" else PLUGIN_STAGES
    manager_statuses: list[str] = []
    manager_cleanup_statuses: list[str] = []
    for index, item in enumerate(managers):
        if not isinstance(item, dict):
            errors.append(f"managers[{index}] is not an object")
            continue
        name = item.get("manager")
        if name not in {"lazy", "vim-plug"}:
            errors.append(f"managers[{index}] has invalid manager name: {name!r}")
            continue
        if name not in expected_names:
            errors.append(f"unexpected manager result: {name}")
        if name in seen:
            errors.append(f"duplicate manager result: {name}")
        seen.add(name)
        if not _nonempty_str(item.get("manager_version")):
            errors.append(f"manager {name} manager_version must be a non-empty string")
        if item.get("source") != requested_source:
            errors.append(f"manager {name} source does not match requested source")
        item_status = item.get("status")
        if item_status not in VALID_STATUS:
            errors.append(f"manager {name} has invalid status: {item_status!r}")
        else:
            manager_statuses.append(item_status)
        if not _is_number(item.get("duration_ms")) or item.get("duration_ms") < 0:
            errors.append(f"manager {name} duration_ms must be a non-negative number")
        _validate_diagnostics(item.get("diagnostics"), f"manager {name} diagnostics", errors)
        _validate_cleanup(item.get("cleanup"), f"manager {name} cleanup", errors)
        if isinstance(item.get("cleanup"), dict):
            manager_cleanup_statuses.append(str(item["cleanup"].get("status")))
        stages = item.get("stages")
        if not isinstance(stages, list):
            errors.append(f"manager {name} stages must be a list")
            stages = []
        stage_map: dict[str, dict[str, Any]] = {}
        for stage_index, stage in enumerate(stages):
            if not isinstance(stage, dict):
                errors.append(f"manager {name} stages[{stage_index}] is not an object")
                continue
            stage_name = stage.get("name")
            if not _nonempty_str(stage_name):
                errors.append(f"manager {name} stages[{stage_index}] has invalid name")
                continue
            if stage_name in stage_map:
                errors.append(f"manager {name} has duplicate stage {stage_name}")
            stage_map[stage_name] = stage
            stage_status = stage.get("status")
            if stage_status not in VALID_STATUS:
                errors.append(f"manager {name} stage {stage_name} has invalid status")
            if not _is_number(stage.get("duration_ms")) or stage.get("duration_ms") < 0:
                errors.append(
                    f"manager {name} stage {stage_name} duration_ms must be a non-negative number"
                )
            if stage_status in {"failed", "blocked", "skipped"} and not _nonempty_str(
                stage.get("reason")
            ):
                errors.append(
                    f"manager {name} stage {stage_name} skipped/failed/blocked without a reason"
                )
        for required in required_stages:
            stage = stage_map.get(required)
            if stage is None:
                errors.append(f"manager {name} is missing required stage {required}")
                continue
            if item_status == "passed" and stage.get("status") != "passed":
                errors.append(
                    f"manager {name} marked passed but stage {required} is {stage.get('status')}"
                )
            if stage.get("status") in {"skipped", "failed", "blocked"} and item_status == "passed":
                errors.append(f"manager {name} marked passed while stage {required} is not passed")
        cleanup = item.get("cleanup")
        if item_status == "passed":
            if not isinstance(cleanup, dict) or cleanup.get("status") != "passed":
                errors.append(f"manager {name} marked passed but cleanup is not passed")
            if requested_source in {"git", "remote"}:
                commit = item.get("commit")
                if not isinstance(commit, str) or not _COMMIT_RE.match(commit.lower()):
                    errors.append(
                        f"manager {name} passed {requested_source} verification without a "
                        "full commit"
                    )
                elif (
                    requested_source == "remote"
                    and expected_remote_commit
                    and commit.lower() != expected_remote_commit.lower()
                ):
                    errors.append(
                        f"manager {name} commit {commit} does not match requested remote commit"
                    )
        elif item_status == "failed":
            has_failed_stage = any(stage.get("status") == "failed" for stage in stage_map.values())
            cleanup_failed = isinstance(cleanup, dict) and cleanup.get("status") == "failed"
            if not has_failed_stage and not cleanup_failed:
                errors.append(
                    f"manager {name} marked failed without a failed stage or cleanup failure"
                )
    for missing_manager in sorted(expected_names - seen):
        errors.append(f"missing manager result for {missing_manager}")

    aggregate = "passed"
    if any(value == "failed" for value in manager_statuses) or any(
        value == "failed" for value in manager_cleanup_statuses
    ):
        aggregate = "failed"
    elif any(value in {"blocked", "skipped"} for value in manager_statuses):
        aggregate = "blocked"
    if isinstance(report.get("cleanup"), dict) and report["cleanup"].get("status") == "failed":
        aggregate = "failed"
    if status in VALID_STATUS and status != aggregate:
        errors.append(f"report status {status!r} does not match manager results ({aggregate!r})")
    if status == "passed" and aggregate != "passed":
        errors.append("report claims passed but required stages/cleanup are not all passed")
    return errors


def _manager_problem(manager: dict[str, Any]) -> str:
    for stage in manager.get("stages", []):
        if stage.get("status") in {"failed", "blocked"} and stage.get("reason"):
            return f"stage {stage.get('name')} {stage.get('status')}: {stage.get('reason')}"
    cleanup = manager.get("cleanup")
    if isinstance(cleanup, dict) and cleanup.get("status") == "failed":
        return f"cleanup failed: {cleanup.get('reason')}"
    if manager.get("status") == "blocked":
        return "blocked"
    if manager.get("status") == "failed":
        return "failed"
    return str(manager.get("status"))


def _summary_report(report: dict[str, Any]) -> str:
    parts: list[str] = []
    for manager in report.get("managers", []):
        name = manager.get("manager", "unknown")
        if manager.get("status") == "passed":
            parts.append(f"{name}: passed")
        else:
            problem = str(_manager_problem(manager))
            if len(problem) > 240:
                problem = problem[:240] + "..."
            parts.append(f"{name}: {manager.get('status')} ({problem})")
    duration = report.get("duration_ms", 0)
    return f"verify: {report.get('status')} — " + ", ".join(parts) + f" ({duration} ms)"


def _collect_diagnostics(report: dict[str, Any]) -> list[tuple[DiagnosticLevel, str, str]]:
    collected: list[tuple[DiagnosticLevel, str, str]] = []
    seen: set[tuple[DiagnosticLevel, str, str]] = set()

    def add(level: Any, code: Any, message: Any, hint: Any = None) -> None:
        normalized_level: DiagnosticLevel = level if level in VALID_LEVELS else "info"
        text = str(message or "")
        if isinstance(hint, str) and hint:
            text = f"{text} (hint: {hint})"
        key = (normalized_level, str(code or "verify_diagnostic"), text)
        if key not in seen:
            seen.add(key)
            collected.append(key)

    for item in report.get("diagnostics", []):
        if isinstance(item, dict):
            add(item.get("level"), item.get("code"), item.get("message"), item.get("hint"))
    for manager in report.get("managers", []):
        name = manager.get("manager", "unknown")
        for item in manager.get("diagnostics", []):
            if isinstance(item, dict):
                message = f"[{name}] {item.get('message', '')}"
                add(item.get("level"), item.get("code"), message, item.get("hint"))
    has_error = any(level == "error" for level, _code, _message in collected)
    if report.get("status") == "failed" and not has_error:
        add("error", "verify_failed", "verification failed without a structured error diagnostic")
    if report.get("status") == "blocked" and not collected:
        add("warning", "verify_blocked", "verification was blocked by missing prerequisites")
    return collected


def _error_result(
    root: Path,
    *,
    state: str,
    code: str,
    message: str,
    exit_code: int,
    duration_ms: int,
    requested_manager: str,
    requested_source: str,
    metadata: dict[str, str] | None,
    extra: dict[str, Any] | None = None,
) -> Result[dict[str, Any]]:
    data: dict[str, Any] = {
        "schema": VERIFY_PROTOCOL,
        "schema_version": VERIFY_PROTOCOL,
        "template": metadata["template"] if metadata else None,
        "namespace": metadata["namespace"] if metadata else None,
        "project_name": metadata["project_name"] if metadata else None,
        "source": requested_source,
        "requested_manager": requested_manager,
        "manager": requested_manager,
        "status": "failed",
        "state": state,
        "exit_code": exit_code,
        "native_exit_code": None,
        "duration_ms": duration_ms,
        "managers": [],
        "diagnostics": [],
        "cleanup": {
            "status": "skipped",
            "reason": message,
            "residual": [],
            "temp_root_removed": None,
            "managed_dir_removed": None,
        },
        "report_valid": False,
        "entry": VERIFY_ENTRY,
        "project_root": str(root),
    }
    if extra:
        data.update(extra)
    result: Result[dict[str, Any]] = Result(
        data=data,
        exit_code=exit_code,
        message=f"verify: {state}: {message}",
    )
    result.add_diagnostic("error", code, message)
    return result


def _script_usage_message(stdout: str, stderr: str) -> str:
    text = stdout.strip()
    if text:
        try:
            payload = json.loads(text)
        except json.JSONDecodeError:
            payload = None
        if isinstance(payload, dict):
            error = payload.get("error")
            if isinstance(error, dict) and isinstance(error.get("message"), str):
                return error["message"]
            diagnostics = payload.get("diagnostics")
            if isinstance(diagnostics, list) and diagnostics:
                first = diagnostics[0]
                if isinstance(first, dict) and isinstance(first.get("message"), str):
                    return first["message"]
    if stderr.strip():
        return stderr.strip()
    return "verification script rejected its arguments"


def run_verify(
    config: AppConfig,
    *,
    manager: str = "all",
    source: str = "local",
    lazy_path: str | Path | None = None,
    plug_path: str | Path | None = None,
    morph_path: str | Path | None = None,
    repo: str | None = None,
    commit: str | None = None,
    timeout: float | None = None,
    runner: CommandRunner | None = None,
) -> Result[dict[str, Any]]:
    """Run scripts/verify.lua and normalize/validate its JSON report."""
    source, commit = _validate_arguments(manager=manager, source=source, repo=repo, commit=commit)
    lazy = _resolve_optional_path(config, lazy_path, ENV_LAZY_PATH, "--lazy-path")
    plug = _resolve_optional_path(config, plug_path, ENV_PLUG_PATH, "--plug-path")
    morph = _resolve_optional_path(config, morph_path, ENV_MORPH_PATH, "--morph-path")
    step_timeout = _resolve_timeout(config, timeout)
    root = resolve_project_root(config)
    metadata = _load_metadata(root)
    missing = [
        rel for rel in VERIFY_FILES if not (root / rel).is_file() or (root / rel).is_symlink()
    ]
    if missing:
        raise EnvironmentProblemError(
            f"verification scripts are missing: {', '.join(missing)}",
            code="verify_script_missing",
            hint=(
                "Run `nvim-forge init` to add missing verification files without "
                "overwriting existing files, or merge scripts/verify.lua, "
                "scripts/verify/managers.lua and scripts/verify/feature.lua from the "
                "current template."
            ),
            details={"missing": missing, "project_root": str(root)},
        )
    command_runner = runner or CommandRunner()
    probe_env = minimal_env(config.env)
    adapter = NeovimAdapter(config.tools.nvim, runner=command_runner, env=probe_env)
    if not adapter.is_available():
        raise EnvironmentProblemError(
            "nvim executable not found for verification",
            code="nvim_missing",
            hint="Install Neovim >= 0.10 or set NVIM_FORGE_NVIM.",
        )
    if runner is None:
        isolated_probe = adapter.probe_isolated(base_env=config.env)
        if not isolated_probe.ok:
            raise nvim_isolation_error(adapter, isolated_probe)
    args = [
        "--json",
        "--manager",
        manager,
        "--source",
        source,
        "--timeout",
        f"{step_timeout:g}",
    ]
    if lazy is not None:
        args += ["--lazy-path", lazy]
    if plug is not None:
        args += ["--plug-path", plug]
    if morph is not None:
        args += ["--morph-path", morph]
    if source == "remote":
        assert repo is not None
        args += ["--repo", repo, "--commit", commit]
    selected_count = 2 if manager == "all" else 1
    outer_timeout = max(60.0, step_timeout * selected_count + 30.0)
    started = time.monotonic()
    try:
        run = adapter.run_lua_script(
            root / VERIFY_ENTRY,
            args,
            cwd=root,
            env=probe_env,
            timeout=outer_timeout,
        )
    except Exception as exc:
        elapsed_ms = round((time.monotonic() - started) * 1000)
        message = redact_text(f"verify invocation failed: {type(exc).__name__}: {exc}", config.env)
        return _error_result(
            root,
            state="internal_error",
            code="verify_internal_error",
            message=message,
            exit_code=EXIT_ERROR,
            duration_ms=elapsed_ms,
            requested_manager=manager,
            requested_source=source,
            metadata=metadata,
        )
    elapsed_ms = round((time.monotonic() - started) * 1000)
    stderr_tail = redact_text(run.stderr[-2000:], config.env)
    if run.timed_out:
        message = f"verification timed out after {outer_timeout:g}s; cleanup could not be confirmed"
        return _error_result(
            root,
            state="timeout",
            code="verify_timeout",
            message=message,
            exit_code=EXIT_TEST,
            duration_ms=elapsed_ms,
            requested_manager=manager,
            requested_source=source,
            metadata=metadata,
            extra={
                "native_exit_code": run.returncode,
                "stderr_tail": stderr_tail,
                "cleanup": {
                    "status": "failed",
                    "reason": message,
                    "residual": [],
                    "temp_root_removed": False,
                    "managed_dir_removed": None,
                },
            },
        )
    if run.failure_kind:
        message = redact_text(
            f"failed to run verification script: {run.failure_kind}: {run.summary()}",
            config.env,
        )
        return _error_result(
            root,
            state="internal_error",
            code="verify_internal_error",
            message=message,
            exit_code=EXIT_ERROR,
            duration_ms=elapsed_ms,
            requested_manager=manager,
            requested_source=source,
            metadata=metadata,
            extra={"native_exit_code": run.returncode, "stderr_tail": stderr_tail},
        )
    if run.returncode == EXIT_USAGE:
        message = redact_text(_script_usage_message(run.stdout, run.stderr), config.env)
        raise UsageError(message, code="verify_usage_error")
    if run.returncode not in {EXIT_OK, EXIT_ERROR, EXIT_ENVIRONMENT, EXIT_TEST}:
        message = f"verification script exited with unexpected code {run.returncode}"
        return _error_result(
            root,
            state="internal_error",
            code="verify_internal_error",
            message=message,
            exit_code=EXIT_ERROR,
            duration_ms=elapsed_ms,
            requested_manager=manager,
            requested_source=source,
            metadata=metadata,
            extra={"native_exit_code": run.returncode, "stderr_tail": stderr_tail},
        )
    stdout = run.stdout.strip()
    if not stdout:
        message = "verification script produced no JSON report on stdout"
        return _error_result(
            root,
            state="report_invalid",
            code="verify_report_invalid",
            message=message,
            exit_code=EXIT_ERROR,
            duration_ms=elapsed_ms,
            requested_manager=manager,
            requested_source=source,
            metadata=metadata,
            extra={
                "native_exit_code": run.returncode,
                "stderr_tail": stderr_tail,
                "report_errors": [message],
            },
        )
    try:
        decoded = json.loads(stdout)
    except json.JSONDecodeError as exc:
        message = redact_text(
            f"verification stdout is not a single JSON object: {exc.msg}", config.env
        )
        return _error_result(
            root,
            state="report_invalid",
            code="verify_report_invalid",
            message=message,
            exit_code=EXIT_ERROR,
            duration_ms=elapsed_ms,
            requested_manager=manager,
            requested_source=source,
            metadata=metadata,
            extra={
                "native_exit_code": run.returncode,
                "stderr_tail": stderr_tail,
                "report_errors": [message],
            },
        )
    validation_errors = _validate_report(
        decoded,
        requested_manager=manager,
        requested_source=source,
        metadata=metadata,
        expected_remote_commit=commit,
    )
    if validation_errors:
        redacted_errors = [redact_text(item, config.env) for item in validation_errors]
        message = f"verify report is invalid: {redacted_errors[0]}"
        if len(redacted_errors) > 1:
            message += f" (+{len(redacted_errors) - 1} more)"
        return _error_result(
            root,
            state="report_invalid",
            code="verify_report_invalid",
            message=message,
            exit_code=EXIT_ERROR,
            duration_ms=elapsed_ms,
            requested_manager=manager,
            requested_source=source,
            metadata=metadata,
            extra={
                "native_exit_code": run.returncode,
                "stderr_tail": stderr_tail,
                "report_errors": redacted_errors,
            },
        )

    report = redact_value(decoded, config.env)
    has_failed = any(
        item.get("status") == "failed"
        or (isinstance(item.get("cleanup"), dict) and item["cleanup"].get("status") == "failed")
        for item in report["managers"]
    ) or (isinstance(report.get("cleanup"), dict) and report["cleanup"].get("status") == "failed")
    has_blocked = any(item.get("status") in {"blocked", "skipped"} for item in report["managers"])
    if has_failed:
        expected_exit = EXIT_TEST
        state = "failed"
    elif has_blocked:
        expected_exit = EXIT_ENVIRONMENT
        state = "blocked"
    elif report.get("status") == "passed":
        expected_exit = EXIT_OK
        state = "passed"
    elif report.get("status") == "blocked":
        expected_exit = EXIT_ENVIRONMENT
        state = "blocked"
    else:
        expected_exit = EXIT_TEST
        state = "failed"
    if run.returncode != expected_exit:
        message = (
            f"verification exit code {run.returncode} does not match report conclusion "
            f"{expected_exit} ({state})"
        )
        return _error_result(
            root,
            state="report_invalid",
            code="verify_report_invalid",
            message=message,
            exit_code=EXIT_ERROR,
            duration_ms=elapsed_ms,
            requested_manager=manager,
            requested_source=source,
            metadata=metadata,
            extra={
                "native_exit_code": run.returncode,
                "stderr_tail": stderr_tail,
                "report_errors": [message],
            },
        )
    data = dict(report)
    data.update(
        {
            "schema": VERIFY_PROTOCOL,
            "state": state,
            "exit_code": expected_exit,
            "native_exit_code": run.returncode,
            "report_valid": True,
            "entry": VERIFY_ENTRY,
            "project_root": str(root),
            "native_duration_ms": elapsed_ms,
            "stderr_tail": stderr_tail,
        }
    )
    result: Result[dict[str, Any]] = Result(
        data=data,
        exit_code=expected_exit,
        message=_summary_report(report),
    )
    for level, code, message_text in _collect_diagnostics(report):
        diagnostic_level: DiagnosticLevel = (
            "error" if level == "error" else ("warning" if level == "warning" else "info")
        )
        result.add_diagnostic(diagnostic_level, code, message_text)
    return result


__all__ = [
    "ENV_LAZY_PATH",
    "ENV_MORPH_PATH",
    "ENV_PLUG_PATH",
    "ENV_VERIFY_TIMEOUT",
    "VERIFY_PROTOCOL",
    "redact_text",
    "redact_value",
    "run_verify",
]
