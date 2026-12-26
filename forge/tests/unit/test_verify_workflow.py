from __future__ import annotations

import json
from pathlib import Path
from typing import Any, cast

import pytest

from nvim_forge.adapters import CommandRunner
from nvim_forge.adapters.base import CommandResult
from nvim_forge.config import AppConfig, ToolPaths
from nvim_forge.errors import (
    EXIT_ENVIRONMENT,
    EXIT_ERROR,
    EXIT_TEST,
    EXIT_USAGE,
    EnvironmentProblemError,
    UsageError,
)
from nvim_forge.scaffolding.naming import normalize_names
from nvim_forge.workflows.verify import (
    ENV_LAZY_PATH,
    ENV_MORPH_PATH,
    ENV_PLUG_PATH,
    ENV_VERIFY_TIMEOUT,
    LIBRARY_STAGES,
    PLUGIN_STAGES,
    VERIFY_PROTOCOL,
    run_verify,
)


class FakeRunner:
    def __init__(self, result: CommandResult | None = None, exc: Exception | None = None):
        self.result = result
        self.exc = exc
        self.calls: list[dict[str, Any]] = []

    def resolve(self, executable: str, env: dict[str, str] | None = None) -> str | None:
        return str(executable) if executable else None

    def run(self, argv: list[str], **kwargs: Any) -> CommandResult:
        self.calls.append({"argv": list(argv), **kwargs})
        if self.exc is not None:
            raise self.exc
        assert self.result is not None
        return self.result


def _project(
    tmp_path: Path,
    *,
    template: str = "basic",
    project_name: str = "demo.nvim",
    create_scripts: bool = True,
    metadata: bool = True,
) -> Path:
    root = tmp_path / project_name
    root.mkdir(parents=True, exist_ok=True)
    (root / "lux.toml").write_text('package = "demo"\n', encoding="utf-8")
    names = normalize_names(project_name)
    if metadata:
        payload = {
            "schema_version": "1",
            "template": template,
            "project_name": project_name,
            "names": names.to_dict(),
        }
        (root / ".nvim-forge.json").write_text(json.dumps(payload), encoding="utf-8")
    if create_scripts:
        (root / "scripts" / "verify").mkdir(parents=True, exist_ok=True)
        (root / "scripts" / "verify.lua").write_text("return {}\n", encoding="utf-8")
        (root / "scripts" / "verify" / "managers.lua").write_text("return {}\n", encoding="utf-8")
        (root / "scripts" / "verify" / "feature.lua").write_text("return {}\n", encoding="utf-8")
    return root


def _stage(
    name: str,
    status: str = "passed",
    *,
    reason: str | None = None,
    duration_ms: int = 1,
    details: dict[str, Any] | None = None,
) -> dict[str, Any]:
    return {
        "name": name,
        "status": status,
        "duration_ms": duration_ms,
        "reason": reason,
        "message": reason or "",
        "details": details or {},
    }


def _cleanup(status: str = "passed", reason: str | None = None) -> dict[str, Any]:
    return {
        "status": status,
        "reason": reason,
        "temp_root_removed": status == "passed",
        "managed_dir_removed": status == "passed",
        "residual": [],
    }


def _manager(
    name: str,
    *,
    source: str = "local",
    template: str = "basic",
    status: str = "passed",
    commit: str | None = None,
    failed_stage: str | None = None,
    failure_reason: str = "feature assertion failed",
    cleanup_status: str = "passed",
    diagnostics: list[dict[str, Any]] | None = None,
    duration_ms: int = 5,
) -> dict[str, Any]:
    required = LIBRARY_STAGES if template == "library" else PLUGIN_STAGES
    stages = []
    for stage_name in required:
        if status == "blocked" and stage_name == "prepare":
            stages.append(_stage(stage_name, "blocked", reason="manager path missing"))
        elif status == "blocked":
            stages.append(_stage(stage_name, "skipped", reason="manager path missing"))
        elif status == "failed" and stage_name == failed_stage:
            stages.append(_stage(stage_name, "failed", reason=failure_reason))
        elif status == "failed" and failed_stage and stage_name in required:
            stages.append(
                _stage(stage_name, "skipped", reason=f"previous stage failed: {failed_stage}")
            )
        else:
            stages.append(_stage(stage_name))
    if status == "blocked":
        cleanup = _cleanup("skipped", "manager path missing")
    else:
        cleanup = _cleanup(cleanup_status, "cleanup failed" if cleanup_status == "failed" else None)
    if source in {"git", "remote"} and commit is None and status == "passed":
        commit = "a" * 40
    diag = diagnostics
    if diag is None:
        if status == "failed":
            diag = [
                {
                    "level": "error",
                    "code": f"stage_{failed_stage}_failed" if failed_stage else "verify_failed",
                    "message": failure_reason,
                    "hint": "Fix the plugin or its assertions.",
                }
            ]
        elif status == "blocked":
            diag = [
                {
                    "level": "warning",
                    "code": "manager_path_missing",
                    "message": "manager path missing",
                    "hint": "Provide the explicit manager path.",
                }
            ]
        else:
            diag = []
    return {
        "manager": name,
        "manager_version": "1.0.0",
        "source": source,
        "commit": commit,
        "expected_commit": commit,
        "status": status,
        "duration_ms": duration_ms,
        "stages": stages,
        "diagnostics": diag,
        "cleanup": cleanup,
    }


def _report(
    *,
    requested_manager: str = "all",
    source: str = "local",
    template: str = "basic",
    project_name: str = "demo.nvim",
    managers: list[dict[str, Any]] | None = None,
    status: str | None = None,
    cleanup_status: str = "passed",
    duration_ms: int = 12,
) -> dict[str, Any]:
    names = normalize_names(project_name)
    if managers is None:
        selected = ["lazy", "vim-plug"] if requested_manager == "all" else [requested_manager]
        managers = [
            _manager(name, source=source, template=template, status="passed") for name in selected
        ]
    if status is None:
        if any(item["status"] == "failed" for item in managers) or cleanup_status == "failed":
            status = "failed"
        elif any(item["status"] in {"blocked", "skipped"} for item in managers):
            status = "blocked"
        else:
            status = "passed"
    top_cleanup = (
        _cleanup(cleanup_status, "cleanup failed" if cleanup_status == "failed" else None)
        if cleanup_status != "skipped"
        else _cleanup("skipped", "blocked")
    )
    diagnostics: list[dict[str, Any]] = []
    for item in managers:
        for entry in item["diagnostics"]:
            diagnostics.append(
                {
                    "level": entry["level"],
                    "code": entry["code"],
                    "message": f"[{item['manager']}] {entry['message']}",
                    "hint": entry.get("hint"),
                }
            )
    return {
        "schema_version": VERIFY_PROTOCOL,
        "template": template,
        "namespace": names.namespace,
        "project_name": project_name,
        "neovim_version": "0.13.0",
        "source": source,
        "requested_manager": requested_manager,
        "manager": requested_manager,
        "status": status,
        "duration_ms": duration_ms,
        "managers": managers,
        "diagnostics": diagnostics,
        "cleanup": top_cleanup,
    }


def _config(
    cwd: Path,
    *,
    env: dict[str, str] | None = None,
    nvim: str | None = "nvim",
) -> AppConfig:
    return AppConfig(
        cwd=cwd,
        env=env or {},
        tools=ToolPaths(nvim=nvim, git="git", lx=None, nvim_pilot=None),
    )


def _run_with(
    tmp_path: Path,
    report: dict[str, Any] | str,
    *,
    returncode: int = 0,
    stderr: str = "",
    timed_out: bool = False,
    exc: Exception | None = None,
    **kwargs: Any,
):
    root = _project(tmp_path)
    stdout = report if isinstance(report, str) else json.dumps(report)
    runner = FakeRunner(
        result=CommandResult(
            argv=("nvim",),
            returncode=returncode,
            stdout=stdout,
            stderr=stderr,
            timed_out=timed_out,
        ),
        exc=exc,
    )
    result = run_verify(_config(root), runner=cast(CommandRunner, runner), **kwargs)
    return result, runner


def test_run_verify_single_manager_builds_native_arguments(tmp_path: Path) -> None:
    report = _report(requested_manager="lazy", source="git")
    result, runner = _run_with(
        tmp_path,
        report,
        manager="lazy",
        source="git",
        lazy_path=tmp_path / "lazy.nvim",
        plug_path=tmp_path / "plug.vim",
        timeout=15,
    )
    assert result.ok
    assert result.exit_code == 0
    assert result.data is not None
    assert result.data["report_valid"] is True
    assert result.data["state"] == "passed"
    assert result.data["managers"] == report["managers"]
    assert len(runner.calls) == 1
    call = runner.calls[0]
    argv = call["argv"]
    assert argv[0] == "nvim"
    assert argv[1] == "-l"
    assert argv[2].endswith("scripts/verify.lua")
    assert argv[3:5] == ["--json", "--manager"]
    assert "lazy" in argv
    assert argv[argv.index("--source") + 1] == "git"
    assert argv[argv.index("--timeout") + 1] == "15"
    assert argv[argv.index("--lazy-path") + 1] == str(tmp_path / "lazy.nvim")
    assert argv[argv.index("--plug-path") + 1] == str(tmp_path / "plug.vim")
    assert call["cwd"] == tmp_path / "demo.nvim"
    assert call["timeout"] >= 60
    assert "verify: passed" in (result.message or "")


def test_run_verify_all_managers_preserves_partial_failure(tmp_path: Path) -> None:
    report = _report(
        managers=[
            _manager(
                "lazy",
                status="failed",
                failed_stage="feature",
                failure_reason="lazy feature broke",
            ),
            _manager("vim-plug", status="passed"),
        ]
    )
    result, _runner = _run_with(tmp_path, report, returncode=EXIT_TEST)
    assert result.exit_code == EXIT_TEST
    assert result.data is not None
    assert result.data["status"] == "failed"
    assert [item["manager"] for item in result.data["managers"]] == ["lazy", "vim-plug"]
    assert [item["status"] for item in result.data["managers"]] == ["failed", "passed"]
    codes = {item.code for item in result.diagnostics}
    assert "stage_feature_failed" in codes
    messages = [item.message for item in result.diagnostics]
    assert any("lazy feature broke" in item and "hint" in item for item in messages)
    assert "lazy: failed" in (result.message or "")
    assert "vim-plug: passed" in (result.message or "")


def test_run_verify_blocked_mixed_and_cleanup_exit_codes(tmp_path: Path) -> None:
    blocked = _report(
        managers=[
            _manager("lazy", status="blocked"),
            _manager("vim-plug", status="blocked"),
        ],
        cleanup_status="skipped",
    )
    result, _ = _run_with(tmp_path, blocked, returncode=EXIT_ENVIRONMENT)
    assert result.exit_code == EXIT_ENVIRONMENT
    assert result.data is not None
    assert result.data["state"] == "blocked"
    assert result.diagnostics

    mixed = _report(
        managers=[
            _manager(
                "lazy", status="failed", failed_stage="startup", failure_reason="startup broke"
            ),
            _manager("vim-plug", status="blocked"),
        ]
    )
    mixed_result, _ = (
        _run_with(tmp_path / "mixed", mixed, returncode=EXIT_TEST) if False else (None, None)
    )
    root = tmp_path / "mixed"
    root.mkdir()
    (root / "lux.toml").write_text('package = "demo"\n', encoding="utf-8")
    (root / "scripts" / "verify").mkdir(parents=True)
    for rel in ("scripts/verify.lua", "scripts/verify/managers.lua", "scripts/verify/feature.lua"):
        (root / rel).write_text("return {}\n", encoding="utf-8")
    runner = FakeRunner(
        result=CommandResult(argv=("nvim",), returncode=EXIT_TEST, stdout=json.dumps(mixed))
    )
    mixed_result = run_verify(_config(root), runner=cast(CommandRunner, runner))
    assert mixed_result.exit_code == EXIT_TEST
    assert mixed_result.data is not None
    assert mixed_result.data["state"] == "failed"

    cleanup_failed = _report(
        managers=[
            _manager(
                "lazy",
                status="failed",
                failed_stage="cleanup",
                failure_reason="cleanup failed",
                cleanup_status="failed",
            ),
            _manager("vim-plug", status="passed"),
        ],
        cleanup_status="failed",
    )
    cleanup_result, _ = _run_with(tmp_path / "cleanup", cleanup_failed, returncode=EXIT_TEST)
    assert cleanup_result.exit_code == EXIT_TEST
    assert cleanup_result.data is not None
    assert cleanup_result.data["cleanup"]["status"] == "failed"


@pytest.mark.parametrize(
    ("kwargs", "expected_code"),
    [
        ({"manager": "bogus"}, "usage_error"),
        ({"source": "bogus"}, "usage_error"),
        ({"source": "remote"}, "verify_missing_remote_inputs"),
        (
            {"source": "remote", "repo": "https://example.invalid/demo.git"},
            "verify_missing_remote_inputs",
        ),
        ({"source": "remote", "commit": "a" * 40}, "verify_missing_remote_inputs"),
        (
            {
                "source": "remote",
                "repo": "http://example.invalid/demo.git",
                "commit": "a" * 40,
            },
            "usage_error",
        ),
        (
            {
                "source": "remote",
                "repo": "https://user:pass@example.invalid/demo.git",
                "commit": "a" * 40,
            },
            "usage_error",
        ),
        (
            {
                "source": "remote",
                "repo": "https://example.invalid/demo.git",
                "commit": "abc123",
            },
            "usage_error",
        ),
        (
            {
                "source": "local",
                "repo": "https://example.invalid/demo.git",
                "commit": "a" * 40,
            },
            "usage_error",
        ),
        ({"lazy_path": "../lazy.nvim"}, "path_traversal"),
        ({"plug_path": "../plug.vim"}, "path_traversal"),
        ({"morph_path": "../morph.nvim"}, "path_traversal"),
        ({"timeout": 0}, "usage_error"),
    ],
)
def test_run_verify_rejects_invalid_arguments(
    tmp_path: Path, kwargs: dict[str, Any], expected_code: str
) -> None:
    root = _project(tmp_path)
    with pytest.raises(UsageError) as excinfo:
        run_verify(_config(root), **kwargs)
    assert excinfo.value.exit_code == EXIT_USAGE
    assert excinfo.value.code == expected_code


def test_run_verify_outside_project_and_missing_scripts_or_nvim(tmp_path: Path) -> None:
    outside = tmp_path / "outside"
    outside.mkdir()
    with pytest.raises(UsageError):
        run_verify(_config(outside))
    missing = _project(tmp_path / "missing", create_scripts=False)
    (missing / "scripts").mkdir(parents=True, exist_ok=True)
    with pytest.raises(EnvironmentProblemError) as excinfo:
        run_verify(_config(missing))
    assert excinfo.value.code == "verify_script_missing"
    assert "scripts/verify.lua" in excinfo.value.message
    assert "scripts/verify/feature.lua" in excinfo.value.message
    assert "nvim-forge init" in (excinfo.value.hint or "")
    assert sorted(excinfo.value.details["missing"]) == sorted(
        ["scripts/verify.lua", "scripts/verify/managers.lua", "scripts/verify/feature.lua"]
    )
    root = _project(tmp_path / "no-nvim")
    with pytest.raises(EnvironmentProblemError) as nvim_exc:
        run_verify(_config(root, nvim=None))
    assert nvim_exc.value.code == "nvim_missing"
    assert nvim_exc.value.exit_code == EXIT_ENVIRONMENT


@pytest.mark.parametrize(
    ("stdout", "returncode"),
    [
        ("not json", 0),
        ("{} {}", 0),
        ("", 0),
        ("[]", 0),
    ],
)
def test_run_verify_rejects_broken_json_report(
    tmp_path: Path, stdout: str, returncode: int
) -> None:
    result, _ = _run_with(tmp_path, stdout, returncode=returncode)
    assert result.exit_code == EXIT_ERROR
    assert result.data is not None
    assert result.data["state"] == "report_invalid"
    assert result.data["report_valid"] is False
    assert any(item.code == "verify_report_invalid" for item in result.diagnostics)


def test_run_verify_rejects_structurally_corrupted_reports(tmp_path: Path) -> None:
    missing_stage = _report()
    del missing_stage["managers"][0]["stages"][0]
    result, _ = _run_with(tmp_path / "missing-stage", missing_stage)
    assert result.exit_code == EXIT_ERROR
    assert any("missing required stage" in error for error in result.data["report_errors"])

    skipped_no_reason = _report()
    skipped_no_reason["managers"][0]["stages"][1]["status"] = "skipped"
    skipped_no_reason["managers"][0]["stages"][1]["reason"] = None
    result, _ = _run_with(tmp_path / "no-reason", skipped_no_reason)
    assert result.exit_code == EXIT_ERROR
    assert any("without a reason" in error for error in result.data["report_errors"])

    inconsistent = _report()
    inconsistent["managers"][0]["status"] = "passed"
    inconsistent["managers"][0]["stages"][3]["status"] = "failed"
    inconsistent["managers"][0]["stages"][3]["reason"] = "boom"
    result, _ = _run_with(tmp_path / "inconsistent", inconsistent)
    assert result.exit_code == EXIT_ERROR
    assert any("marked passed" in error for error in result.data["report_errors"])

    exit_mismatch = _report()
    result, _ = _run_with(tmp_path / "exit-mismatch", exit_mismatch, returncode=EXIT_TEST)
    assert result.exit_code == EXIT_ERROR
    assert any(
        "does not match report conclusion" in error for error in result.data["report_errors"]
    )

    missing_manager = _report()
    missing_manager["managers"] = [missing_manager["managers"][0]]
    result, _ = _run_with(tmp_path / "missing-manager", missing_manager)
    assert result.exit_code == EXIT_ERROR
    assert any("missing manager result" in error for error in result.data["report_errors"])

    stale_source = _report(requested_manager="lazy")
    result, _ = _run_with(tmp_path / "source-mismatch", stale_source, manager="lazy", source="git")
    assert result.exit_code == EXIT_ERROR
    assert any("requested source" in error for error in result.data["report_errors"])


def test_run_verify_report_exit_code_and_subprocess_errors(tmp_path: Path) -> None:
    report = _report()
    with pytest.raises(UsageError) as usage_exc:
        _run_with(tmp_path / "usage", report, returncode=EXIT_USAGE)
    assert usage_exc.value.code == "verify_usage_error"

    root = _project(tmp_path / "usage-root")
    runner = FakeRunner(
        result=CommandResult(
            argv=("nvim",),
            returncode=EXIT_USAGE,
            stdout=json.dumps(
                {
                    "schema_version": VERIFY_PROTOCOL,
                    "error": {"code": "usage_error", "message": "bad manager flag"},
                }
            ),
        )
    )
    with pytest.raises(UsageError) as excinfo:
        run_verify(_config(root), runner=cast(CommandRunner, runner))
    assert excinfo.value.code == "verify_usage_error"
    assert "bad manager flag" in excinfo.value.message

    result, _ = _run_with(tmp_path / "unexpected", report, returncode=5)
    assert result.exit_code == EXIT_ERROR
    assert result.data["state"] == "report_invalid" or result.data["state"] == "internal_error"

    result, _ = _run_with(tmp_path / "exc", report, exc=OSError("child failed"))
    assert result.exit_code == EXIT_ERROR
    assert result.data["state"] == "internal_error"
    assert any(item.code == "verify_internal_error" for item in result.diagnostics)

    failure = CommandResult(
        argv=("nvim",),
        returncode=127,
        stderr="nvim executable not found",
        failure_kind="missing_executable",
    )
    runner = FakeRunner(result=failure)
    result = run_verify(_config(_project(tmp_path / "failure")), runner=cast(CommandRunner, runner))
    assert result.exit_code == EXIT_ERROR
    assert result.data is not None
    assert result.data["state"] == "internal_error"


def test_run_verify_timeout_reports_cleanup_status(tmp_path: Path) -> None:
    result, _ = _run_with(
        tmp_path,
        _report(),
        timed_out=True,
        returncode=-9,
        stderr="killed",
    )
    assert result.exit_code == EXIT_TEST
    assert result.data is not None
    assert result.data["state"] == "timeout"
    assert result.data["cleanup"]["status"] == "failed"
    assert "cleanup could not be confirmed" in result.data["cleanup"]["reason"]
    assert result.data["cleanup"]["temp_root_removed"] is False
    assert any(item.code == "verify_timeout" for item in result.diagnostics)


def test_run_verify_redacts_secrets_from_logs_report_and_diagnostics(tmp_path: Path) -> None:
    secret = "SUPER_SECRET_TOKEN_12345"
    report = _report()
    report["diagnostics"] = [
        {
            "level": "error",
            "code": "stage_feature_failed",
            "message": f"failed with {secret} at https://user:password@example.invalid/repo.git",
            "hint": f"remove {secret}",
        }
    ]
    report["status"] = "failed"
    report["managers"][0]["status"] = "failed"
    report["managers"][0]["stages"][3]["status"] = "failed"
    report["managers"][0]["stages"][3]["reason"] = f"secret {secret} leaked"
    report["managers"][0]["diagnostics"] = [
        {
            "level": "error",
            "code": "stage_feature_failed",
            "message": f"secret {secret} leaked",
            "hint": None,
        }
    ]
    root = _project(tmp_path / "redact", project_name="demo.nvim", create_scripts=True)
    (root / ".nvim-forge.json").write_text(
        json.dumps(
            {
                "schema_version": "1",
                "template": "basic",
                "project_name": "demo.nvim",
                "names": normalize_names("demo.nvim").to_dict(),
            }
        ),
        encoding="utf-8",
    )
    runner = FakeRunner(
        result=CommandResult(
            argv=("nvim",),
            returncode=EXIT_TEST,
            stdout=json.dumps(report),
            stderr=f"log with {secret} and https://user:password@example.invalid/repo.git",
        )
    )
    config = AppConfig(
        cwd=root,
        env={"SECRET_API_TOKEN": secret, "PATH": "/usr/bin"},
        tools=ToolPaths(nvim="nvim", git="git"),
    )
    result = run_verify(config, runner=cast(CommandRunner, runner))
    assert result.exit_code == EXIT_TEST
    serialized = json.dumps(result.to_payload(), ensure_ascii=False, default=str)
    assert secret not in serialized
    assert "user:password" not in serialized
    assert "***" in serialized
    assert result.data is not None
    assert result.data["managers"][0]["stages"][3]["status"] == "failed"
    assert result.data["managers"][0]["stages"][3]["reason"].find(secret) == -1


def test_run_verify_uses_environment_manager_paths_and_timeout(tmp_path: Path) -> None:
    root = _project(tmp_path)
    report = _report(requested_manager="lazy")
    runner = FakeRunner(
        result=CommandResult(argv=("nvim",), returncode=0, stdout=json.dumps(report))
    )
    env = {
        ENV_LAZY_PATH: str(tmp_path / "env-lazy"),
        ENV_PLUG_PATH: str(tmp_path / "env-plug.vim"),
        ENV_MORPH_PATH: str(tmp_path / "env-morph"),
        ENV_VERIFY_TIMEOUT: "25",
    }
    result = run_verify(_config(root, env=env), manager="lazy", runner=cast(CommandRunner, runner))
    assert result.ok
    argv = runner.calls[0]["argv"]
    assert argv[argv.index("--lazy-path") + 1] == str(tmp_path / "env-lazy")
    assert argv[argv.index("--plug-path") + 1] == str(tmp_path / "env-plug.vim")
    assert argv[argv.index("--morph-path") + 1] == str(tmp_path / "env-morph")
    assert argv[argv.index("--timeout") + 1] == "25"
    assert runner.calls[0]["timeout"] >= 60

    invalid_env = _config(root, env={ENV_VERIFY_TIMEOUT: "nope"})
    with pytest.raises(UsageError):
        run_verify(invalid_env, runner=cast(CommandRunner, FakeRunner(result=runner.result)))
    traversal_env = _config(root, env={ENV_LAZY_PATH: "../escape"})
    with pytest.raises(UsageError) as excinfo:
        run_verify(traversal_env, runner=cast(CommandRunner, FakeRunner(result=runner.result)))
    assert excinfo.value.code == "path_traversal"


def test_run_verify_local_commit_null_and_library_stages(tmp_path: Path) -> None:
    root = _project(
        tmp_path,
        template="library",
        project_name="calc.nvim",
    )
    report = _report(
        requested_manager="lazy",
        source="local",
        template="library",
        project_name="calc.nvim",
        managers=[_manager("lazy", source="local", template="library", status="passed")],
    )
    (root / "scripts/verify.lua").write_text("return {}\n", encoding="utf-8")
    runner = FakeRunner(
        result=CommandResult(argv=("nvim",), returncode=0, stdout=json.dumps(report))
    )
    result = run_verify(
        _config(root),
        manager="lazy",
        source="local",
        runner=cast(CommandRunner, runner),
    )
    assert result.ok
    assert result.data is not None
    stages = [item["name"] for item in result.data["managers"][0]["stages"]]
    assert stages == list(LIBRARY_STAGES)
    assert result.data["template"] == "library"
