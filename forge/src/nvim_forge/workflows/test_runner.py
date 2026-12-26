"""Test workflow: runs the project's native Lua test runner in an isolated env."""

from __future__ import annotations

import json
import time
from pathlib import Path
from typing import Any

from nvim_forge.adapters import CommandRunner, minimal_env
from nvim_forge.config import AppConfig
from nvim_forge.errors import (
    EXIT_ENVIRONMENT,
    EXIT_OK,
    EXIT_TEST,
    EXIT_USAGE,
    EnvironmentProblemError,
    UsageError,
)
from nvim_forge.result import DiagnosticLevel, Result
from nvim_forge.workflows.isolated_env import create_isolated_env, resolve_project_root

SUITES = ("unit", "integration", "ui", "all", "smoke")
DEFAULT_TIMEOUT = 300.0
REPORT_PROTOCOL = "nvim-forge.test/v1"
SMOKE_PROTOCOL = "nvim-forge.smoke/v1"
SMOKE_MARKER = "smoke: ok"


def _project_root(config: AppConfig) -> Path:
    return resolve_project_root(config)


def _parse_timeout(config: AppConfig, override: float | None) -> float:
    if override is not None:
        if override <= 0:
            raise UsageError("test timeout must be positive")
        return override
    raw = config.env.get("NVIM_FORGE_TEST_TIMEOUT")
    if raw is None or not raw.strip():
        return DEFAULT_TIMEOUT
    try:
        value = float(raw)
    except ValueError as exc:
        raise UsageError(f"invalid NVIM_FORGE_TEST_TIMEOUT: {raw!r}") from exc
    if value <= 0:
        raise UsageError("NVIM_FORGE_TEST_TIMEOUT must be positive")
    return value


def _string_list_field(item: dict[str, Any], key: str, index: int) -> str | None:
    if key not in item:
        return None
    value = item[key]
    if not isinstance(value, list):
        return f"runner report case {index} has invalid {key}: expected a list of strings"
    for entry in value:
        if not isinstance(entry, str) or not entry.strip():
            return f"runner report case {index} has an empty or non-string entry in {key}"
    return None


def _validate_report(data: dict[str, Any], *, expected_suite: str, returncode: int) -> str | None:
    if data.get("suite") != expected_suite:
        return (
            f"runner report suite mismatch: expected {expected_suite!r}, got {data.get('suite')!r}"
        )
    cases = data.get("cases")
    counts = data.get("counts")
    if not isinstance(cases, list) or not isinstance(counts, dict):
        return "runner report is missing cases/counts"
    computed = {"passed": 0, "failed": 0, "skipped": 0, "total": 0}
    for index, item in enumerate(cases):
        if not isinstance(item, dict):
            return f"runner report case {index} is not an object"
        for key in ("name", "file", "suite"):
            value = item.get(key)
            if not isinstance(value, str) or not value.strip():
                return f"runner report case {index} has invalid {key}"
        state = item.get("state")
        if state not in {"passed", "failed", "skipped"}:
            return f"runner report case {index} has invalid state {state!r}"
        for key in ("fails", "notes"):
            error = _string_list_field(item, key, index)
            if error:
                return error
        computed[state] += 1
        computed["total"] += 1
    for key in ("passed", "failed", "skipped", "total"):
        value = counts.get(key)
        if isinstance(value, bool) or not isinstance(value, int) or value < 0:
            return f"runner report counts.{key} is not a non-negative integer"
        if value != computed[key]:
            return f"runner report counts.{key} is {value}, but cases contain {computed[key]}"
    report_exit = data.get("exit_code")
    if isinstance(report_exit, bool) or not isinstance(report_exit, int):
        return "runner report exit_code is not an integer"
    if report_exit != returncode:
        return (
            f"runner report exit_code {report_exit} does not match runner return code {returncode}"
        )
    if computed["failed"] > 0 and report_exit == 0:
        return "runner report exit_code is 0 despite failed cases"
    if computed["failed"] == 0 and computed["passed"] > 0 and report_exit != 0:
        return "runner report exit_code is non-zero despite passing cases and no failures"
    suites = data.get("suites")
    if suites is not None and not isinstance(suites, list):
        return "runner report suites must be a list when present"
    return None


def _load_report(
    path: Path, *, expected_suite: str, returncode: int
) -> tuple[dict[str, Any] | None, str | None]:
    if not path.is_file():
        return None, "runner report file was not created"
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as exc:
        return None, f"runner report is not valid JSON: {exc}"
    if not isinstance(data, dict):
        return None, "runner report is not a JSON object"
    if data.get("protocol") != REPORT_PROTOCOL:
        return None, f"runner report protocol mismatch: {data.get('protocol')!r}"
    if not isinstance(data.get("cases"), list) or not isinstance(data.get("counts"), dict):
        return None, "runner report is missing cases/counts"
    error = _validate_report(data, expected_suite=expected_suite, returncode=returncode)
    if error:
        return None, error
    return data, None


def _normalize_cases(raw_cases: list[Any]) -> tuple[list[dict[str, Any]], dict[str, int]]:
    cases: list[dict[str, Any]] = []
    counts = {"passed": 0, "failed": 0, "skipped": 0, "total": 0}
    for item in raw_cases:
        state = str(item.get("state") or "unknown")
        normalized = {
            "name": str(item.get("name") or ""),
            "file": str(item.get("file") or ""),
            "suite": str(item.get("suite") or ""),
            "state": state,
            "fails": [str(f) for f in item.get("fails", []) if isinstance(f, str)],
            "notes": [str(n) for n in item.get("notes", []) if isinstance(n, str)],
        }
        cases.append(normalized)
        counts["total"] += 1
        if state == "passed":
            counts["passed"] += 1
        elif state == "skipped":
            counts["skipped"] += 1
        else:
            counts["failed"] += 1
    return cases, counts


def _smoke_failure(
    *,
    suite: str,
    state: str,
    exit_code: int,
    duration_ms: int,
    code: str,
    detail: str,
    marker_seen: bool,
    artifacts: dict[str, Any],
    returncode: int,
) -> Result[dict[str, Any]]:
    result: Result[dict[str, Any]] = Result(data={}, exit_code=exit_code)
    result.add_diagnostic("error", code, detail[:4000])
    result.data = {
        "schema": SMOKE_PROTOCOL,
        "protocol": SMOKE_PROTOCOL,
        "suite": suite,
        "runner": "smoke",
        "state": state,
        "exit_code": exit_code,
        "native_exit_code": returncode,
        "duration_ms": duration_ms,
        "marker": SMOKE_MARKER,
        "marker_seen": marker_seen,
        "artifacts": artifacts,
    }
    result.message = f"test [{suite}]: {state} ({detail.splitlines()[0][:240]})"
    return result


def _run_smoke_suite(
    config: AppConfig,
    *,
    root: Path,
    keep_artifacts: bool,
    timeout: float | None,
) -> Result[dict[str, Any]]:
    smoke_entry = root / "tests" / "smoke.lua"
    minimal_init = root / "tests" / "minimal_init.lua"
    if not smoke_entry.is_file():
        raise EnvironmentProblemError(
            "tests/smoke.lua is missing in this project",
            code="smoke_entry_missing",
            hint="Run `nvim-forge init` or restore tests/smoke.lua.",
        )
    if not minimal_init.is_file():
        raise EnvironmentProblemError(
            "tests/minimal_init.lua is missing in this project",
            code="minimal_init_missing",
            hint="Run `nvim-forge init` or restore tests/minimal_init.lua.",
        )
    effective_timeout = _parse_timeout(config, timeout)
    nvim = config.tools.nvim
    if not nvim:
        raise EnvironmentProblemError(
            "nvim is required to run tests",
            code="nvim_missing",
            hint="Install Neovim >= 0.10 or set NVIM_FORGE_NVIM.",
        )
    runner = CommandRunner()
    if runner.resolve(nvim, env=minimal_env(config.env)) is None:
        raise EnvironmentProblemError("nvim executable not found", code="nvim_missing")
    isolated = create_isolated_env(
        root,
        base_env=config.env,
        keep=keep_artifacts,
        include_test_deps=False,
    )
    artifacts_dir = isolated.root / "artifacts"
    artifacts_dir.mkdir(parents=True, exist_ok=True)
    log_path = artifacts_dir / "test.log"
    argv = [
        nvim,
        "--headless",
        "--clean",
        "-u",
        str(minimal_init),
        "-l",
        str(smoke_entry),
    ]
    started = time.monotonic()
    try:
        run = runner.run(argv, cwd=root, env=isolated.env, timeout=effective_timeout)
        duration = time.monotonic() - started
        duration_ms = round(duration * 1000)
        log_text = (
            f"argv: {json.dumps(argv)}\n"
            f"suite: smoke\n"
            f"returncode: {run.returncode}\n"
            f"timed_out: {run.timed_out}\n"
            f"duration_seconds: {run.duration_seconds:.3f}\n"
            f"--- stdout ---\n{run.stdout}\n"
            f"--- stderr ---\n{run.stderr}\n"
        )
        log_path.write_text(log_text, encoding="utf-8")
        artifacts = {
            "kept": keep_artifacts,
            "dir": str(artifacts_dir) if keep_artifacts else None,
            "report": None,
            "log": str(log_path) if keep_artifacts else None,
        }
        combined = run.stdout + "\n" + run.stderr
        marker_seen = SMOKE_MARKER in run.stdout
        if run.timed_out:
            return _smoke_failure(
                suite="smoke",
                state="timeout",
                exit_code=EXIT_TEST,
                duration_ms=duration_ms,
                code="test_timeout",
                detail=f"smoke timed out after {effective_timeout}s; child process tree was killed",
                marker_seen=marker_seen,
                artifacts=artifacts,
                returncode=run.returncode,
            )
        lowered = combined.lower()
        missing_runtime = (
            "morph.nvim is required" in lowered
            or "module 'morph' not found" in lowered
            or "module 'morph' not found" in combined
            or ("module '" in lowered and "not found" in lowered)
            or "nvim-forge: target profile" in lowered
            or "no dependencies installed for profile" in lowered
        )
        if run.returncode == EXIT_ENVIRONMENT or (run.returncode != 0 and missing_runtime):
            hint = (
                "run `lx sync --lua-version 5.1` to install runtime dependencies "
                "(for tui this includes pinned morph.nvim v0.2.4)"
            )
            detail = (run.stderr or run.stdout or run.summary()).strip()[:2000]
            return _smoke_failure(
                suite="smoke",
                state="environment_error",
                exit_code=EXIT_ENVIRONMENT,
                duration_ms=duration_ms,
                code="test_environment_error",
                detail=f"{detail} ({hint})",
                marker_seen=marker_seen,
                artifacts=artifacts,
                returncode=run.returncode,
            )
        if run.returncode == EXIT_USAGE or run.returncode == 2:
            return _smoke_failure(
                suite="smoke",
                state="usage_error",
                exit_code=EXIT_USAGE,
                duration_ms=duration_ms,
                code="test_usage_error",
                detail=run.summary(),
                marker_seen=marker_seen,
                artifacts=artifacts,
                returncode=run.returncode,
            )
        if run.returncode != 0:
            detail = (run.stderr or run.stdout or run.summary()).strip() or run.summary()
            return _smoke_failure(
                suite="smoke",
                state="failed",
                exit_code=EXIT_TEST,
                duration_ms=duration_ms,
                code="smoke_failed",
                detail=detail,
                marker_seen=marker_seen,
                artifacts=artifacts,
                returncode=run.returncode,
            )
        if not marker_seen:
            return _smoke_failure(
                suite="smoke",
                state="failed",
                exit_code=EXIT_TEST,
                duration_ms=duration_ms,
                code="smoke_marker_missing",
                detail=(
                    "smoke exited 0 without the explicit completion marker "
                    f"{SMOKE_MARKER!r}; not counted as pass"
                ),
                marker_seen=marker_seen,
                artifacts=artifacts,
                returncode=run.returncode,
            )
        return Result(
            data={
                "schema": SMOKE_PROTOCOL,
                "protocol": SMOKE_PROTOCOL,
                "suite": "smoke",
                "runner": "smoke",
                "state": "passed",
                "exit_code": EXIT_OK,
                "native_exit_code": run.returncode,
                "duration_ms": duration_ms,
                "marker": SMOKE_MARKER,
                "marker_seen": True,
                "artifacts": artifacts,
            },
            exit_code=EXIT_OK,
            message=f"test [smoke]: passed ({duration_ms} ms)",
        )
    finally:
        isolated.cleanup()


def run_test(
    config: AppConfig,
    *,
    suite: str = "all",
    keep_artifacts: bool = False,
    timeout: float | None = None,
) -> Result[dict[str, Any]]:
    """Run the selected real test suites via scripts/test.lua and mini.test."""
    if suite not in SUITES:
        raise UsageError(
            f"unsupported test suite: {suite!r}",
            hint=f"Supported suites: {', '.join(SUITES)}",
        )
    root = _project_root(config)
    if not config.tools.nvim:
        raise EnvironmentProblemError(
            "nvim is required to run tests",
            code="nvim_missing",
            hint="Install Neovim >= 0.10 or set NVIM_FORGE_NVIM.",
        )
    if suite == "smoke":
        return _run_smoke_suite(
            config,
            root=root,
            keep_artifacts=keep_artifacts,
            timeout=timeout,
        )
    test_entry = root / "scripts" / "test.lua"
    minimal_init = root / "tests" / "minimal_init.lua"
    if not test_entry.is_file():
        raise EnvironmentProblemError(
            "scripts/test.lua is missing in this project",
            code="test_entry_missing",
            hint="Run `nvim-forge init` or restore scripts/test.lua.",
        )
    if not minimal_init.is_file():
        raise EnvironmentProblemError(
            "tests/minimal_init.lua is missing in this project",
            code="minimal_init_missing",
            hint="Run `nvim-forge init` or restore tests/minimal_init.lua.",
        )
    effective_timeout = _parse_timeout(config, timeout)
    nvim = config.tools.nvim
    if not nvim:
        raise EnvironmentProblemError(
            "nvim is required to run tests",
            code="nvim_missing",
            hint="Install Neovim >= 0.10 or set NVIM_FORGE_NVIM.",
        )
    runner = CommandRunner()
    if runner.resolve(nvim, env=minimal_env(config.env)) is None:
        raise EnvironmentProblemError("nvim executable not found", code="nvim_missing")

    isolated = create_isolated_env(root, base_env=config.env, keep=keep_artifacts)
    artifacts_dir = isolated.root / "artifacts"
    artifacts_dir.mkdir(parents=True, exist_ok=True)
    report_path = artifacts_dir / "runner-report.json"
    log_path = artifacts_dir / "test.log"
    argv = [
        nvim,
        "--headless",
        "--clean",
        "-u",
        str(minimal_init),
        "-l",
        str(test_entry),
        "--suite",
        suite,
        "--report",
        str(report_path),
    ]
    started = time.monotonic()
    try:
        run = runner.run(argv, cwd=root, env=isolated.env, timeout=effective_timeout)
        duration = time.monotonic() - started
        log_text = (
            f"argv: {json.dumps(argv)}\n"
            f"suite: {suite}\n"
            f"returncode: {run.returncode}\n"
            f"timed_out: {run.timed_out}\n"
            f"duration_seconds: {run.duration_seconds:.3f}\n"
            f"--- stdout ---\n{run.stdout}\n"
            f"--- stderr ---\n{run.stderr}\n"
        )
        log_path.write_text(log_text, encoding="utf-8")
        report, report_error = _load_report(
            report_path, expected_suite=suite, returncode=run.returncode
        )

        result: Result[dict[str, Any]] = Result(data={})
        diagnostics: list[tuple[DiagnosticLevel, str, str]] = []
        cases: list[dict[str, Any]] = []
        counts: dict[str, int] | None = None
        fine_grained = report is not None
        state = "failed"
        exit_code = EXIT_TEST
        message = ""

        if report is not None:
            cases, counts = _normalize_cases(report["cases"])
        if run.timed_out:
            state = "timeout"
            exit_code = EXIT_TEST
            diagnostics.append(
                (
                    "error",
                    "test_timeout",
                    f"test suite timed out after {effective_timeout}s; "
                    "child process tree was killed",
                )
            )
            message = f"test [{suite}]: timed out after {effective_timeout}s"
        elif run.returncode == EXIT_USAGE or run.returncode == 2:
            state = "usage_error"
            exit_code = EXIT_USAGE
            diagnostics.append(("error", "test_usage_error", run.summary()))
            message = f"test [{suite}]: usage error: {run.summary()}"
        elif run.returncode == EXIT_ENVIRONMENT or run.returncode == 3:
            state = "environment_error"
            exit_code = EXIT_ENVIRONMENT
            diagnostics.append(
                (
                    "error",
                    "test_environment_error",
                    run.summary() + " (run `lx sync --lua-version 5.1` to install test "
                    "dependencies such as mini.nvim)",
                )
            )
            message = f"test [{suite}]: environment error: {run.summary()}"
        else:
            if run.returncode != 0:
                exit_code = EXIT_TEST
                state = "failed"
                reason = report_error if report is None and report_error else run.summary()
                diagnostics.append(("error", "test_runner_failed", reason))
            elif report is None or counts is None:
                exit_code = EXIT_TEST
                state = "failed"
                diagnostics.append(
                    (
                        "error",
                        "test_report_missing",
                        report_error
                        or "runner exited 0 without a valid report; not counted as pass",
                    )
                )
            elif counts["total"] == 0:
                exit_code = EXIT_TEST
                state = "failed"
                diagnostics.append(
                    (
                        "error",
                        "test_no_cases",
                        "no test cases were collected; not counted as pass",
                    )
                )
            elif counts["failed"] > 0:
                exit_code = EXIT_TEST
                state = "failed"
            elif counts["passed"] == 0:
                exit_code = EXIT_TEST
                state = "failed"
                diagnostics.append(
                    (
                        "error",
                        "test_no_passed_cases",
                        "no test case passed (all skipped or invalid); not counted as pass",
                    )
                )
            else:
                exit_code = EXIT_OK
                state = "passed"
            elapsed_ms = round(duration * 1000)
            if state == "passed" and counts is not None:
                message = (
                    f"test [{suite}]: passed — {counts['passed']} passed, "
                    f"{counts['failed']} failed, {counts['skipped']} skipped "
                    f"({elapsed_ms} ms)"
                )
            elif counts is not None:
                message = (
                    f"test [{suite}]: {state} — {counts['passed']} passed, "
                    f"{counts['failed']} failed, {counts['skipped']} skipped "
                    f"({elapsed_ms} ms)"
                )
            else:
                message = f"test [{suite}]: {state} (exit {run.returncode})"

        for case in cases:
            if case["state"] not in {"passed", "skipped"}:
                first_fail = case["fails"][0].splitlines()[0] if case["fails"] else "failed"
                diagnostics.append(
                    (
                        "error",
                        "test_case_failed",
                        f"{case['name']}: {first_fail}",
                    )
                )
        suites = report.get("suites") if report is not None else None
        result.data = {
            "schema": "nvim-forge.test/v1",
            "suite": suite,
            "runner": "mini.test",
            "fine_grained_cases": fine_grained,
            "state": state,
            "exit_code": exit_code,
            "duration_ms": round(duration * 1000),
            "counts": counts,
            "cases": cases,
            "suites": suites,
            "report_error": report_error,
            "artifacts": {
                "kept": keep_artifacts,
                "dir": str(artifacts_dir) if keep_artifacts else None,
                "report": str(report_path) if keep_artifacts else None,
                "log": str(log_path) if keep_artifacts else None,
            },
        }
        result.exit_code = exit_code
        result.message = message
        for level, code, detail in diagnostics:
            result.add_diagnostic(level, code, detail)
        return result
    finally:
        isolated.cleanup()
