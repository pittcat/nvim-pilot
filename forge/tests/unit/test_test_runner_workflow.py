from __future__ import annotations

import json
import sys
import tempfile
from pathlib import Path

import pytest

from nvim_forge.config import AppConfig, ToolPaths
from nvim_forge.errors import EXIT_ENVIRONMENT, EXIT_TEST, EXIT_USAGE, UsageError
from nvim_forge.workflows.test_runner import run_test


def _make_project(tmp_path: Path) -> Path:
    project = tmp_path / "demo.nvim"
    (project / "lua" / "demo").mkdir(parents=True)
    (project / "tests").mkdir()
    (project / "scripts").mkdir()
    (project / "lux.toml").write_text('package = "demo"\nversion = "0.1.0"\n', encoding="utf-8")
    (project / "tests" / "minimal_init.lua").write_text("return 1\n", encoding="utf-8")
    (project / "scripts" / "test.lua").write_text("-- fake\n", encoding="utf-8")
    return project


def _fake_nvim(project: Path, body: str) -> Path:
    script = project / "fake_nvim.py"
    script.write_text(f"#!{sys.executable}\n{body}", encoding="utf-8")
    script.chmod(0o755)
    return script


def _config(project: Path, nvim: Path, *, env_extra: dict[str, str] | None = None) -> AppConfig:
    env = {"PATH": "", "HOME": str(project / "home")}
    if env_extra:
        env.update(env_extra)
    return AppConfig(
        cwd=project,
        env=env,
        tools=ToolPaths(nvim=str(nvim), lx=None, git=None, nvim_pilot=None),
    )


REPORT_TEMPLATE = {
    "protocol": "nvim-forge.test/v1",
    "runner": "mini.test",
    "suite": "unit",
    "cases": [
        {"name": "a", "file": "tests/unit/test_a.lua", "suite": "unit", "state": "passed"},
        {"name": "b", "file": "tests/unit/test_a.lua", "suite": "unit", "state": "passed"},
    ],
    "counts": {"passed": 2, "failed": 0, "skipped": 0, "total": 2},
    "suites": [{"name": "unit", "files": ["tests/unit/test_a.lua"]}],
    "duration_ms": 5,
    "exit_code": 0,
}


def _writer_body(report: dict, exit_code: int) -> str:
    payload = json.dumps(report)
    return (
        "import json, sys\n"
        "args = sys.argv[1:]\n"
        "report_path = args[args.index('--report') + 1] if '--report' in args else None\n"
        f"payload = {payload!r}\n"
        "if report_path:\n"
        "    open(report_path, 'w', encoding='utf-8').write(payload)\n"
        f"sys.exit({exit_code})\n"
    )


def test_run_test_passes_with_fine_grained_report(tmp_path: Path, monkeypatch) -> None:
    project = _make_project(tmp_path)
    temp_root = tmp_path / "tempdir"
    temp_root.mkdir()
    monkeypatch.setattr(tempfile, "tempdir", str(temp_root))
    nvim = _fake_nvim(project, _writer_body(REPORT_TEMPLATE, 0))
    result = run_test(_config(project, nvim), suite="unit")
    assert result.ok
    assert result.data is not None
    assert result.data["state"] == "passed"
    assert result.data["fine_grained_cases"] is True
    assert result.data["counts"] == {"passed": 2, "failed": 0, "skipped": 0, "total": 2}
    assert len(result.data["cases"]) == 2
    assert result.data["artifacts"]["kept"] is False
    assert list(temp_root.iterdir()) == []


def test_run_test_failure_exit_code_and_diagnostics(tmp_path: Path) -> None:
    project = _make_project(tmp_path)
    failed = {
        **REPORT_TEMPLATE,
        "cases": [
            {"name": "a", "file": "tests/unit/test_a.lua", "suite": "unit", "state": "passed"},
            {
                "name": "b",
                "file": "tests/unit/test_a.lua",
                "suite": "unit",
                "state": "failed",
                "fails": ["boom\ntraceback..."],
            },
        ],
        "counts": {"passed": 1, "failed": 1, "skipped": 0, "total": 2},
        "exit_code": 1,
    }
    nvim = _fake_nvim(project, _writer_body(failed, 1))
    result = run_test(_config(project, nvim), suite="unit")
    assert result.exit_code == EXIT_TEST
    assert result.data is not None
    assert result.data["state"] == "failed"
    assert result.data["counts"]["failed"] == 1
    codes = [d.code for d in result.diagnostics]
    assert "test_case_failed" in codes
    assert any("b: boom" in d.message for d in result.diagnostics)


def test_run_test_skipped_cases_distinguished(tmp_path: Path) -> None:
    project = _make_project(tmp_path)
    report = {
        **REPORT_TEMPLATE,
        "cases": [
            {"name": "a", "file": "tests/unit/test_a.lua", "suite": "unit", "state": "passed"},
            {
                "name": "b",
                "file": "tests/unit/test_a.lua",
                "suite": "unit",
                "state": "skipped",
                "notes": ["not on this platform"],
            },
        ],
        "counts": {"passed": 1, "failed": 0, "skipped": 1, "total": 2},
    }
    nvim = _fake_nvim(project, _writer_body(report, 0))
    result = run_test(_config(project, nvim), suite="unit")
    assert result.ok
    assert result.data is not None
    assert result.data["counts"]["skipped"] == 1
    states = [case["state"] for case in result.data["cases"]]
    assert states == ["passed", "skipped"]


def test_run_test_rejects_all_skipped_cases(tmp_path: Path) -> None:
    project = _make_project(tmp_path)
    report = {
        **REPORT_TEMPLATE,
        "cases": [
            {
                "name": "a",
                "file": "tests/unit/test_a.lua",
                "suite": "unit",
                "state": "skipped",
                "notes": ["not applicable"],
            }
        ],
        "counts": {"passed": 0, "failed": 0, "skipped": 1, "total": 1},
    }
    nvim = _fake_nvim(project, _writer_body(report, 0))
    result = run_test(_config(project, nvim), suite="unit")
    assert result.exit_code == EXIT_TEST
    assert result.data is not None
    assert result.data["state"] == "failed"
    assert result.data["counts"] == {"passed": 0, "failed": 0, "skipped": 1, "total": 1}
    assert any(d.code == "test_no_passed_cases" for d in result.diagnostics)


def test_run_test_rejects_empty_cases(tmp_path: Path) -> None:
    project = _make_project(tmp_path)
    report = {
        **REPORT_TEMPLATE,
        "cases": [],
        "counts": {"passed": 0, "failed": 0, "skipped": 0, "total": 0},
    }
    nvim = _fake_nvim(project, _writer_body(report, 0))
    result = run_test(_config(project, nvim), suite="unit")
    assert result.exit_code == EXIT_TEST
    assert result.data is not None
    assert result.data["state"] == "failed"
    assert any(d.code == "test_no_cases" for d in result.diagnostics)


@pytest.mark.parametrize(
    "case_name",
    [
        "fails_null",
        "fails_empty_string",
        "counts_mismatch",
        "suite_mismatch",
        "exit_code_mismatch",
        "missing_name",
        "invalid_state",
    ],
)
def test_run_test_rejects_malformed_report_with_exit_4(tmp_path: Path, case_name: str) -> None:
    project = _make_project(tmp_path)
    report = json.loads(json.dumps(REPORT_TEMPLATE))
    exit_code = 0
    if case_name == "fails_null":
        report["cases"][0]["fails"] = None
    elif case_name == "fails_empty_string":
        report["cases"][0]["fails"] = [""]
    elif case_name == "counts_mismatch":
        report["counts"]["passed"] = 3
    elif case_name == "suite_mismatch":
        report["suite"] = "integration"
    elif case_name == "exit_code_mismatch":
        report["exit_code"] = 1
    elif case_name == "missing_name":
        report["cases"][0]["name"] = ""
    elif case_name == "invalid_state":
        report["cases"][0]["state"] = "unknown"
    nvim = _fake_nvim(project, _writer_body(report, exit_code))
    result = run_test(_config(project, nvim), suite="unit")
    assert result.exit_code == EXIT_TEST
    assert result.data is not None
    assert result.data["state"] == "failed"
    assert result.data["fine_grained_cases"] is False
    assert result.data["report_error"]
    assert any(d.code == "test_report_missing" for d in result.diagnostics)


def test_run_test_missing_or_invalid_report_not_pass(tmp_path: Path) -> None:
    project = _make_project(tmp_path)
    missing = _fake_nvim(project, "import sys; sys.exit(0)\n")
    result = run_test(_config(project, missing), suite="unit")
    assert result.exit_code == EXIT_TEST
    assert result.data is not None
    assert result.data["state"] == "failed"
    assert result.data["fine_grained_cases"] is False
    assert any(d.code == "test_report_missing" for d in result.diagnostics)

    invalid = _fake_nvim(
        project,
        "import sys\n"
        "args=sys.argv[1:]\n"
        "p=args[args.index('--report')+1]\n"
        "open(p,'w').write('{not json')\n"
        "sys.exit(0)\n",
    )
    result2 = run_test(_config(project, invalid), suite="unit")
    assert result2.exit_code == EXIT_TEST
    assert result2.data is not None
    assert result2.data["state"] == "failed"
    assert any(d.code == "test_report_missing" for d in result2.diagnostics)


def test_run_test_environment_error_and_usage(tmp_path: Path) -> None:
    project = _make_project(tmp_path)
    env_fail = _fake_nvim(
        project,
        "import sys; sys.stderr.write('mini.test is not available\\n'); sys.exit(3)\n",
    )
    result = run_test(_config(project, env_fail), suite="unit")
    assert result.exit_code == EXIT_ENVIRONMENT
    assert result.data is not None
    assert result.data["state"] == "environment_error"
    assert any("lx sync" in d.message for d in result.diagnostics)

    with pytest.raises(UsageError):
        run_test(_config(project, env_fail), suite="bogus")

    usage_fail = _fake_nvim(project, "import sys; sys.exit(2)\n")
    result2 = run_test(_config(project, usage_fail), suite="unit")
    assert result2.exit_code == EXIT_USAGE


def test_run_test_timeout_kills_and_cleans_up(tmp_path: Path, monkeypatch) -> None:
    project = _make_project(tmp_path)
    temp_root = tmp_path / "tempdir"
    temp_root.mkdir()
    monkeypatch.setattr(tempfile, "tempdir", str(temp_root))
    sleeper = _fake_nvim(project, "import time; time.sleep(30)\n")
    result = run_test(_config(project, sleeper), suite="unit", timeout=0.4)
    assert result.exit_code == EXIT_TEST
    assert result.data is not None
    assert result.data["state"] == "timeout"
    assert any(d.code == "test_timeout" for d in result.diagnostics)
    assert result.data["artifacts"]["kept"] is False
    assert list(temp_root.iterdir()) == []


def test_run_test_keep_artifacts_preserves_log_and_report(tmp_path: Path, monkeypatch) -> None:
    project = _make_project(tmp_path)
    temp_root = tmp_path / "tempdir"
    temp_root.mkdir()
    monkeypatch.setattr(tempfile, "tempdir", str(temp_root))
    nvim = _fake_nvim(project, _writer_body(REPORT_TEMPLATE, 0))
    result = run_test(_config(project, nvim), suite="unit", keep_artifacts=True)
    try:
        assert result.ok
        assert result.data is not None
        artifacts = result.data["artifacts"]
        assert artifacts["kept"] is True
        assert Path(artifacts["log"]).is_file()
        assert Path(artifacts["report"]).is_file()
        log_text = Path(artifacts["log"]).read_text(encoding="utf-8")
        assert "--suite" in log_text
    finally:
        import shutil

        if result.data and result.data["artifacts"]["dir"]:
            shutil.rmtree(Path(result.data["artifacts"]["dir"]).parent, ignore_errors=True)
