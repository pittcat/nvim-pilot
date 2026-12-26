"""Real-tool integration tests for Phase 04 dev/test/check/fmt/docs workflows."""

from __future__ import annotations

import dataclasses
import hashlib
import json
import os
import shutil
import subprocess
import tempfile
from collections.abc import Mapping
from pathlib import Path

import pytest

from nvim_forge.adapters import CommandRunner, LuxAdapter, minimal_env
from nvim_forge.config import AppConfig, ToolPaths
from nvim_forge.errors import EXIT_ENVIRONMENT, EXIT_TEST, EXIT_USAGE
from nvim_forge.workflows.build import run_build
from nvim_forge.workflows.checks import run_check, run_docs, run_fmt
from nvim_forge.workflows.dev import run_dev
from nvim_forge.workflows.scaffold import run_new
from nvim_forge.workflows.test_runner import run_test

pytestmark = pytest.mark.real_tools

REPO_ROOT = Path(__file__).resolve().parents[2]


def _require(name: str) -> str:
    found = shutil.which(name)
    if not found:
        pytest.skip(f"required real tool not available on PATH: {name}")
    return found


def _optional_tool(name: str, env_var: str) -> str | None:
    if os.environ.get(env_var):
        return os.environ[env_var]
    found = shutil.which(name)
    return found


def _base_config(project: Path, tools: Mapping[str, str | None]) -> AppConfig:
    env = minimal_env(dict(os.environ))
    return AppConfig(
        cwd=project,
        env=env,
        tools=ToolPaths(
            nvim=tools.get("nvim"),
            lx=tools.get("lx"),
            git=tools.get("git"),
            nvim_pilot=tools.get("nvim_pilot"),
        ),
    )


def _snapshot(root: Path) -> dict[str, str]:
    result: dict[str, str] = {}
    if not root.exists():
        return result
    for dirpath, dirnames, filenames in os.walk(root):
        dirnames.sort()
        filenames.sort()
        for name in dirnames:
            result[os.path.relpath(Path(dirpath) / name, root)] = "dir"
        for name in filenames:
            path = Path(dirpath) / name
            rel = os.path.relpath(path, root)
            if path.is_symlink():
                result[rel] = "symlink:" + os.readlink(path)
            else:
                result[rel] = "file:" + hashlib.sha256(path.read_bytes()).hexdigest()
    return result


def _sandbox_env(root: Path) -> dict[str, str]:
    home = root / "home"
    for sub in (".config", ".local/share", ".local/state", ".cache"):
        (home / sub).mkdir(parents=True, exist_ok=True)
    env = minimal_env(dict(os.environ))
    env.update(
        {
            "HOME": str(home),
            "XDG_CONFIG_HOME": str(home / ".config"),
            "XDG_DATA_HOME": str(home / ".local/share"),
            "XDG_STATE_HOME": str(home / ".local/state"),
            "XDG_CACHE_HOME": str(home / ".cache"),
        }
    )
    return env


@pytest.fixture()
def tool_paths() -> dict[str, str]:
    return {
        "nvim": _require("nvim"),
        "lx": _require("lx"),
        "git": _require("git"),
        "nvim_pilot": shutil.which("nvim-pilot") or "",
    }


@pytest.fixture()
def synced_project(tmp_path: Path, tool_paths: dict[str, str]) -> Path:
    config = _base_config(tmp_path, tool_paths)
    result = run_new(config, name="workflow.nvim", path=tmp_path, no_mcp=True)
    assert result.ok, result.message
    project = tmp_path / "workflow.nvim"
    sandbox = tmp_path / "lux-sandbox"
    env = LuxAdapter.sandbox_env(sandbox, base=dict(os.environ), include_proxy=False)
    env["PATH"] = os.pathsep.join([str(Path(tool_paths["lx"]).parent), env.get("PATH", "")])
    sync = LuxAdapter(tool_paths["lx"], env=env, timeout=240).sync(project)
    assert sync.ok, sync.summary()
    assert (project / "lux.lock").is_file()
    git = tool_paths["git"]
    for args in (
        ["init", "-q"],
        ["add", "-A"],
        [
            "-c",
            "user.name=Forge Test",
            "-c",
            "user.email=forge@example.invalid",
            "commit",
            "-qm",
            "test snapshot",
        ],
        ["tag", "v0.1.0"],
    ):
        result = CommandRunner().run(
            [git, *args],
            cwd=project,
            env=minimal_env(dict(os.environ)),
            timeout=30,
        )
        assert result.ok, result.stderr
    return project


def test_real_full_test_workflow_failures_and_artifacts(
    synced_project: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    project = synced_project
    temp_root = tmp_path / "worktmp"
    temp_root.mkdir()
    monkeypatch.setattr(tempfile, "tempdir", str(temp_root))
    config = _base_config(project, {"nvim": _require("nvim")})

    unit = run_test(config, suite="unit")
    assert unit.ok, unit.message
    assert unit.data is not None
    assert unit.data["state"] == "passed"
    assert unit.data["counts"] == {"passed": 7, "failed": 0, "skipped": 0, "total": 7}
    assert unit.data["fine_grained_cases"] is True
    assert list(temp_root.iterdir()) == []

    integration = run_test(config, suite="integration")
    assert integration.ok, integration.message
    assert integration.data is not None
    assert integration.data["counts"]["total"] == 3
    assert integration.data["counts"]["failed"] == 0

    baseline_path = project / "tests" / "screenshots" / "status_ui.txt"
    baseline_before = baseline_path.read_bytes()
    ui = run_test(config, suite="ui")
    assert ui.ok, ui.message
    assert ui.data is not None
    assert ui.data["counts"] == {"passed": 1, "failed": 0, "skipped": 0, "total": 1}
    assert baseline_path.read_bytes() == baseline_before, (
        "passing UI test must not rewrite baseline"
    )

    all_result = run_test(config, suite="all")
    assert all_result.ok, all_result.message
    assert all_result.data is not None
    assert all_result.data["counts"]["total"] == 11
    assert all_result.data["counts"]["failed"] == 0
    assert list(temp_root.iterdir()) == []

    # Inject a failing and a skipped case.
    injected = project / "tests" / "unit" / "test_injected.lua"
    injected.write_text(
        'local MiniTest = require("mini.test")\n'
        "local T = MiniTest.new_set()\n"
        'T["injected failure"] = function() MiniTest.expect.equality(1, 2) end\n'
        'T["injected skip"] = function() MiniTest.skip("intentional skip") end\n'
        "return T\n",
        encoding="utf-8",
    )
    try:
        failed = run_test(config, suite="unit")
        assert failed.exit_code == EXIT_TEST
        assert failed.data is not None
        assert failed.data["state"] == "failed"
        assert failed.data["counts"]["failed"] == 1
        assert failed.data["counts"]["skipped"] == 1
        states = {case["name"]: case["state"] for case in failed.data["cases"]}
        assert states["tests/unit/test_injected.lua / injected failure"] == "failed"
        assert states["tests/unit/test_injected.lua / injected skip"] == "skipped"
        assert any(d.code == "test_case_failed" for d in failed.diagnostics)
    finally:
        injected.unlink(missing_ok=True)
    recovered = run_test(config, suite="unit")
    assert recovered.ok, recovered.message

    # All-skipped suite must fail in both Lua and Python layers and still clean up.
    unit_config = project / "tests" / "unit" / "test_config.lua"
    original_unit = unit_config.read_bytes()
    skip_only = project / "tests" / "unit" / "test_only_skip.lua"
    skip_only.write_text(
        'local MiniTest = require("mini.test")\n'
        "local T = MiniTest.new_set()\n"
        'T["only skip"] = function() MiniTest.skip("not applicable") end\n'
        "return T\n",
        encoding="utf-8",
    )
    unit_config.unlink()
    try:
        all_skipped = run_test(config, suite="unit")
        assert all_skipped.exit_code == EXIT_TEST
        assert all_skipped.data is not None
        assert all_skipped.data["state"] == "failed"
        assert all_skipped.data["counts"] == {
            "passed": 0,
            "failed": 0,
            "skipped": 1,
            "total": 1,
        }
        assert any(
            d.code in {"test_runner_failed", "test_no_passed_cases"}
            for d in all_skipped.diagnostics
        )
        assert list(temp_root.iterdir()) == []
    finally:
        skip_only.unlink(missing_ok=True)
        unit_config.write_bytes(original_unit)

    # UI baseline mismatch must fail and must not overwrite; explicit update repairs it.
    original = baseline_path.read_bytes()
    baseline_path.write_text("--|corrupted baseline\n", encoding="utf-8")
    try:
        mismatch = run_test(config, suite="ui")
        assert mismatch.exit_code == EXIT_TEST
        assert mismatch.data is not None
        assert mismatch.data["state"] == "failed"
        assert baseline_path.read_text(encoding="utf-8") == "--|corrupted baseline\n"
        update_config = dataclasses.replace(
            config,
            env={**config.env, "NVIM_FORGE_UPDATE_SCREENSHOTS": "1"},
        )
        updated = run_test(update_config, suite="ui")
        assert updated.ok, updated.message
        assert updated.data is not None
        assert updated.data["state"] == "passed"
        updated_baseline = baseline_path.read_bytes()
        assert original != updated_baseline
        assert b"corrupted" not in updated_baseline
        compare = run_test(config, suite="ui")
        assert compare.ok, compare.message
        assert baseline_path.read_bytes() == updated_baseline
    finally:
        baseline_path.write_bytes(original)

    # Timeout kills the child process tree and cleans the isolated env.
    slow = project / "tests" / "unit" / "test_slow.lua"
    slow.write_text(
        'local MiniTest = require("mini.test")\n'
        "local T = MiniTest.new_set()\n"
        'T["slow"] = function() vim.wait(10000, function() return false end) end\n'
        "return T\n",
        encoding="utf-8",
    )
    try:
        timed = run_test(config, suite="unit", timeout=0.5)
        assert timed.exit_code == EXIT_TEST
        assert timed.data is not None
        assert timed.data["state"] == "timeout"
        assert any(d.code == "test_timeout" for d in timed.diagnostics)
        assert list(temp_root.iterdir()) == []
    finally:
        slow.unlink(missing_ok=True)

    # Kept artifacts contain log and report.
    kept = run_test(config, suite="unit", keep_artifacts=True)
    try:
        assert kept.ok
        assert kept.data is not None
        artifacts = kept.data["artifacts"]
        assert artifacts["kept"] is True
        assert Path(artifacts["log"]).is_file()
        report = json.loads(Path(artifacts["report"]).read_text(encoding="utf-8"))
        assert report["protocol"] == "nvim-forge.test/v1"
        assert report["counts"]["total"] == 7
    finally:
        if kept.data and kept.data["artifacts"]["dir"]:
            shutil.rmtree(Path(kept.data["artifacts"]["dir"]).parent, ignore_errors=True)
    assert list(temp_root.iterdir()) == []


def test_real_missing_test_dependency_is_environment_error(
    tmp_path: Path, tool_paths: dict[str, str]
) -> None:
    config = _base_config(tmp_path, tool_paths)
    new_result = run_new(config, name="nosync.nvim", path=tmp_path, no_mcp=True)
    assert new_result.ok, new_result.message
    project = tmp_path / "nosync.nvim"
    project_config = dataclasses.replace(config, cwd=project)
    result = run_test(project_config, suite="unit")
    assert result.exit_code == EXIT_ENVIRONMENT
    assert result.data is not None
    assert result.data["state"] == "environment_error"
    assert any("lx sync" in d.message for d in result.diagnostics)


def test_real_dev_docs_build_check_workflows_and_user_config_unchanged(
    synced_project: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    project = synced_project
    tool_paths = {
        "nvim": _require("nvim"),
        "lx": _require("lx"),
        "git": _require("git"),
        "nvim_pilot": shutil.which("nvim-pilot") or "",
    }
    temp_root = tmp_path / "worktmp"
    temp_root.mkdir()
    monkeypatch.setattr(tempfile, "tempdir", str(temp_root))
    home = Path.home()
    watched = [
        home / ".config" / "nvim",
        home / ".config" / "lux",
        home / ".local" / "share" / "lux",
        home / ".cache" / "lux",
        home / ".agents" / "skills",
    ]
    before = {str(p): _snapshot(p) if p.exists() else None for p in watched}

    stylua = _optional_tool("stylua", "NVIM_FORGE_STYLUA")
    config = _base_config(project, tool_paths)
    if stylua:
        config = dataclasses.replace(config, env={**config.env, "NVIM_FORGE_STYLUA": stylua})

    dev = run_dev(config, headless=True)
    assert dev.ok, dev.message
    assert "dev: ready" in (dev.message or "")
    assert list(temp_root.iterdir()) == []
    minimal_init = project / "tests" / "minimal_init.lua"
    original_init = minimal_init.read_bytes()
    minimal_init.write_text('error("boom-init-failure")\n', encoding="utf-8")
    try:
        broken_dev = run_dev(config, headless=True)
        assert broken_dev.exit_code != 0
        assert broken_dev.data is not None
        assert "dev: ready" not in (broken_dev.message or "")
        assert any(
            d.code == "dev_failed" and "boom-init-failure" in d.message
            for d in broken_dev.diagnostics
        )
        assert list(temp_root.iterdir()) == []
    finally:
        minimal_init.write_bytes(original_init)
    dev_keep = run_dev(config, headless=True, keep_env=True)
    assert dev_keep.ok
    assert dev_keep.data is not None
    kept_dir = Path(str(dev_keep.data["env_dir"]))
    assert kept_dir.is_dir()
    assert (kept_dir / "home").is_dir()
    shutil.rmtree(kept_dir, ignore_errors=True)

    build = run_build(config)
    assert build.ok, build.message
    assert build.data is not None
    assert build.data["stage"] == "build"
    assert build.data["package"] == "workflow"
    assert [item["purpose"] for item in build.data["artifacts"]] == [
        "luarocks-rockspec",
        "source-archive",
    ]
    assert (project / "dist" / "manifest.json").is_file()
    assert build.data["manifest_sha256"]

    tags_path = project / "doc" / "tags"
    tags_path.unlink(missing_ok=True)
    docs_check_missing = run_docs(config, check=True)
    assert docs_check_missing.exit_code == 1
    docs = run_docs(config, check=False)
    assert docs.ok, docs.message
    assert tags_path.is_file()
    docs_check = run_docs(config, check=True)
    assert docs_check.ok, docs_check.message
    tags_path.unlink(missing_ok=True)
    docs_check_after_delete = run_docs(config, check=True)
    assert docs_check_after_delete.exit_code == 1
    assert not tags_path.exists(), "--check must not write doc/tags"
    assert run_docs(config, check=False).ok

    check = run_check(config)
    assert check.exit_code == 0, check.message
    assert check.data is not None
    assert check.data["counts"]["failed"] == 0
    if stylua:
        assert check.data["optional_tools"]["stylua"]["status"] == "ok"
    else:
        assert check.data["optional_tools"]["stylua"]["status"] == "missing"

    missing_required = dataclasses.replace(
        config,
        tools=ToolPaths(nvim=None, lx=None, git=None, nvim_pilot=None),
    )
    check_missing = run_check(missing_required)
    assert check_missing.exit_code == EXIT_ENVIRONMENT

    after = {str(p): _snapshot(p) if p.exists() else None for p in watched}
    assert after == before, "Phase 04 workflows modified user configuration directories"


def test_real_docs_special_filename_has_no_extra_side_effects(
    tmp_path: Path, tool_paths: dict[str, str]
) -> None:
    config = _base_config(tmp_path, tool_paths)
    created = run_new(config, name="docargs.nvim", path=tmp_path, no_mcp=True)
    assert created.ok, created.message
    project = tmp_path / "docargs.nvim"
    weird = project / "doc" / '00 "quote" | semicolon;.txt'
    weird.write_text("*weird-help*\n", encoding="utf-8")
    project_config = dataclasses.replace(config, cwd=project)
    result = run_docs(project_config, check=False)
    assert result.exit_code in {0, 1}
    assert not (project / "pwned").exists()
    assert not (tmp_path / "pwned").exists()
    assert weird.is_file()
    assert (project / "doc" / "tags").is_file()
    if result.exit_code != 0:
        assert any(d.code == "help_lookup_failed" for d in result.diagnostics)
    check = run_docs(project_config, check=True)
    assert check.exit_code in {0, 1}


def test_real_stylua_fmt_workflow(tmp_path: Path) -> None:
    stylua = _optional_tool("stylua", "NVIM_FORGE_STYLUA")
    if not stylua:
        pytest.skip("stylua not available (set NVIM_FORGE_STYLUA to run)")
    tool_paths = {
        "nvim": _require("nvim"),
        "lx": _require("lx"),
        "git": _require("git"),
        "nvim_pilot": shutil.which("nvim-pilot") or "",
    }
    config = _base_config(tmp_path, tool_paths)
    assert run_new(config, name="fmtcheck.nvim", path=tmp_path, no_mcp=True).ok
    project = tmp_path / "fmtcheck.nvim"
    fmt_config = dataclasses.replace(
        config, cwd=project, env={**config.env, "NVIM_FORGE_STYLUA": stylua}
    )
    fresh_check = run_fmt(fmt_config, check=True)
    assert fresh_check.ok, fresh_check.message

    unformatted = project / "lua" / "fmtcheck" / "extra.lua"
    unformatted.write_text("local x=1\nreturn {x=x}\n", encoding="utf-8")
    failing_check = run_fmt(fmt_config, check=True)
    assert failing_check.exit_code == 1
    formatted = run_fmt(fmt_config, check=False)
    assert formatted.ok, formatted.message
    assert "local x = 1" in unformatted.read_text(encoding="utf-8")
    assert run_fmt(fmt_config, check=True).ok
    unformatted.unlink()


def test_real_cli_subprocess_workflows(synced_project: Path, tool_paths: dict[str, str]) -> None:
    project = synced_project
    console = REPO_ROOT / ".venv" / "bin" / "nvim-forge"
    if not console.exists():
        console = Path(shutil.which("nvim-forge") or "")
    assert console.exists()
    env = minimal_env(dict(os.environ))
    tool_dirs = [str(Path(path).parent) for path in tool_paths.values()]
    stylua = _optional_tool("stylua", "NVIM_FORGE_STYLUA")
    if stylua:
        env["NVIM_FORGE_STYLUA"] = stylua
    env["PATH"] = os.pathsep.join([*tool_dirs, env.get("PATH", "")])

    def run_cli(*args: str, extra_env: dict[str, str] | None = None):
        full_env = dict(env)
        if extra_env:
            full_env.update(extra_env)
        return subprocess.run(
            [str(console), *args],
            cwd=project,
            env=full_env,
            capture_output=True,
            text=True,
            timeout=180,
            check=False,
        )

    unit = run_cli("test", "--suite", "unit", "--json")
    assert unit.returncode == 0, unit.stderr
    payload = json.loads(unit.stdout)
    assert payload["status"] == "ok"
    assert payload["data"]["counts"]["total"] == 7
    assert payload["data"]["state"] == "passed"

    bad_suite = run_cli("test", "--suite", "bogus", "--json")
    assert bad_suite.returncode == EXIT_USAGE
    assert json.loads(bad_suite.stdout)["error"]["code"] == "usage_error"

    check = run_cli("check", "--json")
    assert check.returncode == 0, check.stderr
    assert json.loads(check.stdout)["data"]["counts"]["failed"] == 0

    docs = run_cli("docs")
    assert docs.returncode == 0, docs.stderr
    docs_check = run_cli("docs", "--check")
    assert docs_check.returncode == 0, docs_check.stderr

    dev = run_cli("dev", "--headless")
    assert dev.returncode == 0, dev.stderr
    assert "dev: ready" in dev.stdout

    build = run_cli("build", "--json")
    assert build.returncode == 0, build.stderr
    build_payload = json.loads(build.stdout)
    assert build_payload["data"]["stage"] == "build"
    assert len(build_payload["data"]["artifacts"]) == 2

    if stylua:
        fmt_check = run_cli("fmt", "--check")
        assert fmt_check.returncode == 0, fmt_check.stderr
    else:
        fmt_missing = run_cli("fmt", "--check", extra_env={"NVIM_FORGE_STYLUA": ""})
        assert fmt_missing.returncode == EXIT_ENVIRONMENT

    injected = project / "tests" / "unit" / "test_cli_failure.lua"
    injected.write_text(
        'local MiniTest = require("mini.test")\n'
        "local T = MiniTest.new_set()\n"
        'T["cli failure"] = function() MiniTest.expect.equality("a", "b") end\n'
        "return T\n",
        encoding="utf-8",
    )
    try:
        failed = run_cli("test", "--suite", "unit", "--json")
        assert failed.returncode == EXIT_TEST
        payload_failed = json.loads(failed.stdout)
        assert payload_failed["status"] == "error"
        assert payload_failed["data"]["state"] == "failed"
        assert payload_failed["data"]["counts"]["failed"] == 1
        assert payload_failed["error"] is None
    finally:
        injected.unlink(missing_ok=True)


def test_real_native_workflow_without_forge_and_from_other_cwd(
    synced_project: Path, tmp_path: Path, tool_paths: dict[str, str]
) -> None:
    project = synced_project
    nvim = tool_paths["nvim"]
    # Copy to a path containing spaces and Unicode to prove cwd/path independence.
    copied = tmp_path / "拷贝 space" / "native.nvim"
    copied.parent.mkdir(parents=True)
    shutil.copytree(project, copied, ignore=shutil.ignore_patterns(".git"))

    sandbox = tmp_path / "native-sandbox"
    env = _sandbox_env(sandbox)
    runner = CommandRunner()

    def run_native(argv: list[str], cwd: Path):
        return runner.run(argv, cwd=cwd, env=env, timeout=180)

    # Run from an unrelated cwd using absolute paths; scripts resolve their root.
    smoke = run_native(
        [
            nvim,
            "--headless",
            "-u",
            str(copied / "tests" / "minimal_init.lua"),
            "-c",
            f"lua dofile({json.dumps(str(copied / 'tests' / 'smoke.lua'), ensure_ascii=False)})",
            "-c",
            "qa!",
        ],
        tmp_path,
    )
    assert smoke.ok, smoke.stderr
    assert "smoke: ok" in smoke.stdout

    unit = run_native(
        [
            nvim,
            "--headless",
            "-u",
            str(copied / "tests" / "minimal_init.lua"),
            "-l",
            str(copied / "scripts" / "test.lua"),
            "--suite",
            "all",
        ],
        tmp_path,
    )
    assert unit.ok, unit.stdout + unit.stderr
    assert "Fails (0)" in unit.stdout

    # Deliberate failure propagates to the native process exit code.
    failing = copied / "tests" / "integration" / "test_deliberate_failure.lua"
    failing.write_text(
        'local MiniTest = require("mini.test")\n'
        "local T = MiniTest.new_set()\n"
        'T["deliberate failure"] = function() MiniTest.expect.equality(1, 2) end\n'
        "return T\n",
        encoding="utf-8",
    )
    try:
        failed = run_native(
            [
                nvim,
                "--headless",
                "-u",
                str(copied / "tests" / "minimal_init.lua"),
                "-l",
                str(copied / "scripts" / "test.lua"),
                "--suite",
                "integration",
            ],
            tmp_path,
        )
        assert failed.returncode == 1
        assert "deliberate failure" in failed.stdout
    finally:
        failing.unlink(missing_ok=True)

    # Native dev script works with isolated sandbox from the copied path.
    dev = run_native([nvim, "-l", str(copied / "scripts" / "dev.lua"), "--headless"], copied)
    assert dev.ok, dev.stderr
    assert "dev: ready" in dev.stdout

    # Help tags work natively.
    tags = run_native([nvim, "--headless", "-u", "NONE", "-c", "helptags doc", "-c", "qa!"], copied)
    assert tags.ok, tags.stderr
    assert (copied / "doc" / "tags").is_file()

    # No project-level Forge skill exists in the generated tree.
    assert not list(copied.rglob("nvim-forge/SKILL.md"))
