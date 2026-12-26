"""Real native verification entry tests (independent of nvim-forge)."""

from __future__ import annotations

import json
import shutil
from pathlib import Path

import pytest

from tests.support.verify_helpers import (
    generate_project,
    make_consumer_bin,
    make_user_home,
    manager_map,
    parse_single_json,
    require_tool,
    resolve_real_nvim,
    run_native,
    stage_map,
    tree_hashes,
    verify_temp_roots,
)

pytestmark = pytest.mark.real_tools

BASIC_STAGES = [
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
]


def test_basic_local_verify_works_for_both_managers_without_forge(
    tmp_path: Path, verify_assets: dict[str, Path]
) -> None:
    nvim = resolve_real_nvim()
    git = require_tool("git")
    parent = tmp_path / "space dir" / "projects"
    project = generate_project(
        parent,
        "basic",
        "My-Verify.nvim",
        nvim=nvim,
        git=git,
    )
    user_home = make_user_home(tmp_path)
    bin_dir = make_consumer_bin(tmp_path, nvim, git)
    tmpdir = tmp_path / "verify-tmp"
    before = tree_hashes(project)

    assert shutil.which("nvim-forge", path=str(bin_dir)) is None
    assert shutil.which("uv", path=str(bin_dir)) is None
    assert shutil.which("lx", path=str(bin_dir)) is None
    assert not (project / ".lux").exists()

    proc = run_native(
        project,
        [
            "--manager",
            "all",
            "--source",
            "local",
            "--lazy-path",
            str(verify_assets["lazy_path"]),
            "--plug-path",
            str(verify_assets["plug_path"]),
            "--json",
        ],
        nvim=nvim,
        bin_dir=bin_dir,
        home=user_home,
        tmpdir=tmpdir,
    )
    assert proc.returncode == 0, proc.stdout + proc.stderr
    assert proc.stdout.count("\n") == 1
    report = parse_single_json(proc.stdout)
    assert report["schema_version"] == "nvim-forge.verify/v1"
    assert report["template"] == "basic"
    assert report["namespace"] == "my_verify"
    assert report["project_name"] == "My-Verify.nvim"
    assert report["source"] == "local"
    assert report["status"] == "passed"
    assert report["neovim_version"].startswith(tuple("0123456789"))
    assert report["cleanup"]["status"] == "passed"
    assert report["cleanup"]["temp_root_removed"] is True
    managers = manager_map(report)
    assert set(managers) == {"lazy", "vim-plug"}
    for name, manager in managers.items():
        assert manager["status"] == "passed", (name, manager)
        assert manager["manager_version"]
        assert manager["source"] == "local"
        assert manager["commit"] is None
        stages = stage_map(manager)
        assert stages.keys() == set(BASIC_STAGES), (name, stages.keys())
        for stage in stages.values():
            assert stage["status"] == "passed", (name, stage)
        assert manager["cleanup"]["status"] == "passed"
        assert manager["cleanup"]["temp_root_removed"] is True
    notification = managers["lazy"]["stages"][3]["details"]
    assert notification["command"] == "MyVerifyStatus"
    feature_evidence = stage_map(managers["lazy"])["feature"]["details"]
    assert "My-Verify.nvim" in feature_evidence["notification"]
    assert "prefix: verify-prefix" in feature_evidence["notification"]

    assert tree_hashes(project) == before
    assert verify_temp_roots(tmpdir) == []


def test_missing_manager_paths_block_with_preparation_steps(
    tmp_path: Path, verify_assets: dict[str, Path]
) -> None:
    nvim = resolve_real_nvim()
    git = require_tool("git")
    project = generate_project(tmp_path / "projects", "basic", "blocked.nvim", nvim=nvim, git=git)
    user_home = make_user_home(tmp_path)
    bin_dir = make_consumer_bin(tmp_path, nvim, git)
    tmpdir = tmp_path / "verify-tmp"

    proc = run_native(
        project,
        ["--manager", "all", "--source", "local", "--json"],
        nvim=nvim,
        bin_dir=bin_dir,
        home=user_home,
        tmpdir=tmpdir,
    )
    assert proc.returncode == 3, proc.stdout + proc.stderr
    report = parse_single_json(proc.stdout)
    assert report["status"] == "blocked"
    managers = manager_map(report)
    assert set(managers) == {"lazy", "vim-plug"}
    for name, manager in managers.items():
        assert manager["status"] == "blocked"
        stages = stage_map(manager)
        assert set(stages) == set(BASIC_STAGES)
        assert stages["prepare"]["status"] == "blocked"
        assert stages["prepare"]["reason"]
        for stage_name in BASIC_STAGES[1:]:
            assert stages[stage_name]["status"] == "skipped"
            assert stages[stage_name]["reason"]
        codes = {item["code"] for item in manager["diagnostics"]}
        assert "manager_path_missing" in codes
        hints = " ".join(str(item.get("hint") or "") for item in manager["diagnostics"]).lower()
        if name == "lazy":
            assert "lazy-path" in hints or "lazy.nvim" in hints
        else:
            assert "plug-path" in hints or "plug.vim" in hints
    assert report["cleanup"]["status"] == "skipped"
    assert report["cleanup"]["reason"]
    assert verify_temp_roots(tmpdir) == []

    invalid_dir = tmp_path / "not-lazy"
    invalid_dir.mkdir()
    proc = run_native(
        project,
        ["--manager", "lazy", "--lazy-path", str(invalid_dir), "--json"],
        nvim=nvim,
        bin_dir=bin_dir,
        home=user_home,
        tmpdir=tmpdir,
    )
    assert proc.returncode == 3
    invalid_report = parse_single_json(proc.stdout)
    lazy = manager_map(invalid_report)["lazy"]
    assert lazy["status"] == "blocked"
    assert any(item["code"] == "manager_path_invalid" for item in lazy["diagnostics"])


@pytest.mark.parametrize(
    "extra_args",
    [
        ["--manager", "bogus"],
        ["--source", "bogus"],
        ["--source", "remote"],
        ["--source", "remote", "--repo", "https://example.invalid/demo.git"],
        ["--source", "remote", "--commit", "a" * 40],
        ["--source", "remote", "--repo", "http://example.invalid/demo.git", "--commit", "a" * 40],
        [
            "--source",
            "remote",
            "--repo",
            "https://user:secret@example.invalid/demo.git",
            "--commit",
            "a" * 40,
        ],
        [
            "--source",
            "remote",
            "--repo",
            "https://example.invalid/demo.git",
            "--commit",
            "abc123",
        ],
        ["--source", "local", "--repo", "https://example.invalid/demo.git", "--commit", "a" * 40],
        ["--manager", "lazy", "--lazy-path", "../escape"],
        ["--manager", "vim-plug", "--plug-path", "../plug.vim"],
        ["--morph-path", "../../morph"],
        ["--timeout", "0"],
    ],
)
def test_invalid_configuration_is_usage_error(
    tmp_path: Path, verify_assets: dict[str, Path], extra_args: list[str]
) -> None:
    nvim = resolve_real_nvim()
    git = require_tool("git")
    project = generate_project(tmp_path / "projects", "basic", "usage.nvim", nvim=nvim, git=git)
    user_home = make_user_home(tmp_path)
    bin_dir = make_consumer_bin(tmp_path, nvim, git)
    tmpdir = tmp_path / "verify-tmp"
    proc = run_native(
        project,
        [*extra_args, "--json"],
        nvim=nvim,
        bin_dir=bin_dir,
        home=user_home,
        tmpdir=tmpdir,
    )
    assert proc.returncode == 2, (extra_args, proc.stdout, proc.stderr)
    payload = parse_single_json(proc.stdout)
    assert payload["status"] == "failed"
    assert payload["error"]["code"] in {"usage_error", "path_traversal"}
    assert payload["error"]["message"]
    assert payload["schema_version"] == "nvim-forge.verify/v1"

    # Human mode writes the message to stderr and nothing to stdout.
    human = run_native(
        project,
        extra_args,
        nvim=nvim,
        bin_dir=bin_dir,
        home=user_home,
        tmpdir=tmpdir,
    )
    assert human.returncode == 2
    assert human.stdout == ""
    assert "verify:" in human.stderr or "usage_error" in human.stderr


def test_native_script_reports_missing_managers_library_without_feature(
    tmp_path: Path, verify_assets: dict[str, Path]
) -> None:
    nvim = resolve_real_nvim()
    git = require_tool("git")
    project = generate_project(tmp_path / "projects", "basic", "broken.nvim", nvim=nvim, git=git)
    user_home = make_user_home(tmp_path)
    bin_dir = make_consumer_bin(tmp_path, nvim, git)
    tmpdir = tmp_path / "verify-tmp"
    (project / "scripts" / "verify" / "feature.lua").write_text(
        "return { error = 'broken feature module' }\n", encoding="utf-8"
    )
    proc = run_native(
        project,
        [
            "--manager",
            "lazy",
            "--source",
            "local",
            "--lazy-path",
            str(verify_assets["lazy_path"]),
            "--json",
        ],
        nvim=nvim,
        bin_dir=bin_dir,
        home=user_home,
        tmpdir=tmpdir,
    )
    assert proc.returncode == 4, proc.stdout + proc.stderr
    report = parse_single_json(proc.stdout)
    lazy = manager_map(report)["lazy"]
    assert lazy["status"] == "failed"
    stages = stage_map(lazy)
    assert stages["first_use"]["status"] == "failed"
    assert stages["first_use"]["reason"]
    assert stages["cleanup"]["status"] == "passed"
    assert lazy["cleanup"]["status"] == "passed"
    assert verify_temp_roots(tmpdir) == []
    assert json.loads(proc.stdout)["status"] == "failed"


def test_forge_verify_matches_native_stages(tmp_path: Path, verify_assets: dict[str, Path]) -> None:
    from nvim_forge.config import AppConfig, ToolPaths
    from nvim_forge.workflows.verify import run_verify

    nvim = resolve_real_nvim()
    git = require_tool("git")
    project = generate_project(tmp_path / "projects", "basic", "parity.nvim", nvim=nvim, git=git)
    user_home = make_user_home(tmp_path)
    bin_dir = make_consumer_bin(tmp_path, nvim, git)
    tmpdir = tmp_path / "verify-tmp"
    native = run_native(
        project,
        [
            "--manager",
            "all",
            "--source",
            "local",
            "--lazy-path",
            str(verify_assets["lazy_path"]),
            "--plug-path",
            str(verify_assets["plug_path"]),
            "--json",
        ],
        nvim=nvim,
        bin_dir=bin_dir,
        home=user_home,
        tmpdir=tmpdir,
    )
    assert native.returncode == 0, native.stdout + native.stderr
    native_report = parse_single_json(native.stdout)

    config = AppConfig(
        cwd=project,
        env={
            "PATH": str(bin_dir),
            "HOME": str(user_home),
            "TMPDIR": str(tmpdir),
            "LANG": "C.UTF-8",
            "TERM": "dumb",
            "NO_COLOR": "1",
        },
        tools=ToolPaths(nvim=nvim, git=git, lx=None, nvim_pilot=None),
    )
    result = run_verify(
        config,
        manager="all",
        source="local",
        lazy_path=verify_assets["lazy_path"],
        plug_path=verify_assets["plug_path"],
    )
    assert result.ok, result.message
    assert result.data is not None
    assert result.data["report_valid"] is True
    assert result.data["schema_version"] == native_report["schema_version"]
    assert result.data["template"] == native_report["template"]
    assert result.data["namespace"] == native_report["namespace"]
    assert result.data["source"] == native_report["source"]
    assert result.data["status"] == native_report["status"]
    native_managers = {item["manager"]: item for item in native_report["managers"]}
    cli_managers = {item["manager"]: item for item in result.data["managers"]}
    assert set(cli_managers) == set(native_managers)
    for name, cli_manager in cli_managers.items():
        native_manager = native_managers[name]
        assert cli_manager["status"] == native_manager["status"]
        assert cli_manager["commit"] == native_manager["commit"]
        assert cli_manager["cleanup"]["status"] == native_manager["cleanup"]["status"]
        cli_stages = {item["name"]: item for item in cli_manager["stages"]}
        native_stages = {item["name"]: item for item in native_manager["stages"]}
        assert list(cli_stages) == list(native_stages)
        for stage_name, cli_stage in cli_stages.items():
            native_stage = native_stages[stage_name]
            assert cli_stage["status"] == native_stage["status"], (name, stage_name)
            assert cli_stage["reason"] == native_stage["reason"], (name, stage_name)
    assert verify_temp_roots(tmpdir) == []
