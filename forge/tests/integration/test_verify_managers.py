"""Real plugin-manager install, cold-start and uninstall verification tests."""

from __future__ import annotations

import contextlib
import json
import os
import re
import shutil
import subprocess
from pathlib import Path

import pytest

from nvim_forge.scaffolding.naming import normalize_names
from tests.support.git_http import GitHttpServer
from tests.support.verify_helpers import (
    bare_repo_from_project,
    commit_all,
    generate_project,
    git_head,
    make_consumer_bin,
    make_tls_cert,
    make_user_home,
    manager_args,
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

DEAD_PROXY = "http://127.0.0.1:9"


def _dead_proxy_env() -> dict[str, str]:
    env = {
        "HTTP_PROXY": DEAD_PROXY,
        "HTTPS_PROXY": DEAD_PROXY,
        "ALL_PROXY": DEAD_PROXY,
        "http_proxy": DEAD_PROXY,
        "https_proxy": DEAD_PROXY,
        "all_proxy": DEAD_PROXY,
        "NO_PROXY": "",
        "no_proxy": "",
    }
    return env


def _context(tmp_path: Path) -> dict[str, Path]:
    nvim = resolve_real_nvim()
    git = require_tool("git")
    return {
        "nvim": Path(nvim),
        "git": Path(git),
        "bin_dir": make_consumer_bin(tmp_path, nvim, git),
        "home": make_user_home(tmp_path),
        "tmpdir": tmp_path / "verify-tmp",
    }


def _run(
    project: Path,
    ctx: dict[str, Path],
    assets: dict[str, Path],
    *,
    source: str,
    manager: str = "all",
    extra_args: list[str] | None = None,
    extra_env: dict[str, str] | None = None,
):
    args = [*manager_args(assets, manager=manager), "--source", source]
    if extra_args:
        args += extra_args
    args.append("--json")
    return run_native(
        project,
        args,
        nvim=str(ctx["nvim"]),
        bin_dir=ctx["bin_dir"],
        home=ctx["home"],
        tmpdir=ctx["tmpdir"],
        extra_env=extra_env,
    )


def _failed_stage_names(manager: dict) -> set[str]:
    return {stage["name"] for stage in manager["stages"] if stage["status"] == "failed"}


def _clear_locked_temp(tmpdir: Path) -> None:
    if not tmpdir.exists():
        return
    for root, dirs, files in os.walk(tmpdir):
        for name in dirs:
            with contextlib.suppress(OSError):
                os.chmod(Path(root) / name, 0o700)
        for name in files:
            with contextlib.suppress(OSError):
                os.chmod(Path(root) / name, 0o600)
    shutil.rmtree(tmpdir, ignore_errors=True)


def test_git_install_both_managers_verify_commit_and_uninstall(
    tmp_path: Path, verify_assets: dict[str, Path]
) -> None:
    ctx = _context(tmp_path)
    project = generate_project(
        tmp_path / "projects",
        "basic",
        "git-verify.nvim",
        nvim=str(ctx["nvim"]),
        git=str(ctx["git"]),
        commit=True,
    )
    sha = git_head(project, str(ctx["git"]))
    before = tree_hashes(project)

    proc = _run(project, ctx, verify_assets, source="git")
    assert proc.returncode == 0, proc.stdout + proc.stderr
    report = parse_single_json(proc.stdout)
    assert report["status"] == "passed"
    assert report["source"] == "git"
    managers = manager_map(report)
    assert set(managers) == {"lazy", "vim-plug"}
    for name, manager in managers.items():
        assert manager["status"] == "passed", (name, manager)
        assert manager["commit"] == sha
        stages = stage_map(manager)
        assert stages["install"]["status"] == "passed"
        assert stages["install"]["details"]["actual_commit"] == sha
        assert stages["install"]["details"]["managed_root_independent"] is True
        assert stages["uninstall"]["status"] == "passed"
        assert stages["uninstall"]["details"]["mode"] == "manager_clean"
        assert stages["uninstall"]["details"]["managed_dir_removed"] is True
        assert stages["post_uninstall"]["status"] == "passed"
        assert stage_map(manager)["cleanup"]["status"] == "passed"
        assert manager["cleanup"]["status"] == "passed"
        assert manager["cleanup"]["managed_dir_removed"] is True
    assert report["cleanup"]["status"] == "passed"
    assert report["cleanup"]["managed_dir_removed"] is True
    assert report["cleanup"]["temp_root_removed"] is True
    assert tree_hashes(project) == before
    assert verify_temp_roots(ctx["tmpdir"]) == []


@pytest.mark.parametrize(
    ("removed_rel", "expected_stage", "expected_code"),
    [
        ("lua/{namespace}/init.lua", "install", "missing_module"),
        ("plugin/{namespace}.lua", "install", "missing_entry"),
        ("scripts/verify/feature.lua", "first_use", "feature_script_missing"),
    ],
)
def test_git_install_rejects_missing_committed_files(
    tmp_path: Path,
    verify_assets: dict[str, Path],
    removed_rel: str,
    expected_stage: str,
    expected_code: str,
) -> None:
    ctx = _context(tmp_path)
    project = generate_project(
        tmp_path / "projects",
        "basic",
        "missing-file.nvim",
        nvim=str(ctx["nvim"]),
        git=str(ctx["git"]),
    )
    names = normalize_names("missing-file.nvim")
    target = project / removed_rel.format(namespace=names.namespace)
    target.unlink()
    commit_all(project, str(ctx["git"]))

    proc = _run(project, ctx, verify_assets, source="git")
    assert proc.returncode == 4, proc.stdout + proc.stderr
    report = parse_single_json(proc.stdout)
    assert report["status"] == "failed"
    managers = manager_map(report)
    for name, manager in managers.items():
        assert manager["status"] == "failed", name
        stages = stage_map(manager)
        assert stages[expected_stage]["status"] == "failed", (name, stages[expected_stage])
        assert stages[expected_stage]["reason"]
        codes = {item["code"] for item in manager["diagnostics"]}
        assert expected_code in codes, (name, codes)
        assert stages["cleanup"]["status"] == "passed"
        assert manager["cleanup"]["status"] == "passed"
    assert verify_temp_roots(ctx["tmpdir"]) == []


def test_git_install_reports_broken_entry_after_proxy_command(
    tmp_path: Path, verify_assets: dict[str, Path]
) -> None:
    ctx = _context(tmp_path)
    project = generate_project(
        tmp_path / "projects",
        "basic",
        "broken-entry.nvim",
        nvim=str(ctx["nvim"]),
        git=str(ctx["git"]),
    )
    names = normalize_names("broken-entry.nvim")
    init_path = project / "lua" / names.namespace / "init.lua"
    original = init_path.read_text(encoding="utf-8")
    init_path.write_text('error("intentional broken entry")\n' + original, encoding="utf-8")
    commit_all(project, str(ctx["git"]))

    proc = _run(project, ctx, verify_assets, source="git")
    assert proc.returncode == 4, proc.stdout + proc.stderr
    report = parse_single_json(proc.stdout)
    managers = manager_map(report)
    for name, manager in managers.items():
        assert manager["status"] == "failed", name
        stages = stage_map(manager)
        failed = [
            stage
            for stage in stages.values()
            if stage["status"] == "failed" and str(stage["reason"]).strip()
        ]
        assert failed, (name, stages)
        if name == "lazy":
            assert stages["startup"]["status"] == "passed"
            assert stages["startup"]["details"]["command_exists"] is True
            assert stages["first_use"]["status"] == "failed"
            assert "broken" in str(stages["first_use"]["reason"])
        else:
            assert stages["startup"]["status"] == "failed"
            assert "intentional broken entry" in str(stages["startup"]["reason"])
        assert stages["cleanup"]["status"] == "passed"
        assert manager["cleanup"]["status"] == "passed"
    assert verify_temp_roots(ctx["tmpdir"]) == []


def test_remote_https_install_verifies_head_and_rejects_wrong_commit(
    tmp_path: Path, verify_assets: dict[str, Path]
) -> None:
    ctx = _context(tmp_path)
    project = generate_project(
        tmp_path / "projects",
        "basic",
        "remote-verify.nvim",
        nvim=str(ctx["nvim"]),
        git=str(ctx["git"]),
        commit=True,
    )
    sha = git_head(project, str(ctx["git"]))
    mirror_root = tmp_path / "mirror-root"
    bare_repo_from_project(project, str(ctx["git"]), mirror_root)
    cert, key = make_tls_cert(tmp_path)
    with GitHttpServer(mirror_root, certfile=cert, keyfile=key) as server:
        repo_url = f"{server.base_url}/project.git"
        trusted_env = {
            "GIT_SSL_CAINFO": str(cert),
            "NO_PROXY": "127.0.0.1,localhost",
            "no_proxy": "127.0.0.1,localhost",
        }
        proc = _run(
            project,
            ctx,
            verify_assets,
            source="remote",
            extra_args=["--repo", repo_url, "--commit", sha],
            extra_env=trusted_env,
        )
        assert proc.returncode == 0, proc.stdout + proc.stderr
        report = parse_single_json(proc.stdout)
        assert report["status"] == "passed"
        for name, manager in manager_map(report).items():
            assert manager["status"] == "passed", (name, manager)
            assert manager["commit"] == sha
            assert manager["expected_commit"] == sha
            assert stage_map(manager)["install"]["details"]["actual_commit"] == sha
            assert manager["cleanup"]["status"] == "passed"
        assert verify_temp_roots(ctx["tmpdir"]) == []

        wrong = "0" * 40
        bad = _run(
            project,
            ctx,
            verify_assets,
            source="remote",
            extra_args=["--repo", repo_url, "--commit", wrong],
            extra_env=trusted_env,
        )
        assert bad.returncode == 4, bad.stdout + bad.stderr
        bad_report = parse_single_json(bad.stdout)
        assert bad_report["status"] == "failed"
        for name, manager in manager_map(bad_report).items():
            assert manager["status"] == "failed", name
            assert manager["expected_commit"] == wrong
            assert stage_map(manager)["install"]["status"] == "failed"
            assert stage_map(manager)["cleanup"]["status"] == "passed"
            assert manager["cleanup"]["status"] == "passed"
        assert verify_temp_roots(ctx["tmpdir"]) == []


def test_git_source_and_offline_manager_install_work_with_dead_proxy(
    tmp_path: Path, verify_assets: dict[str, Path]
) -> None:
    ctx = _context(tmp_path)
    project = generate_project(
        tmp_path / "projects",
        "basic",
        "offline-verify.nvim",
        nvim=str(ctx["nvim"]),
        git=str(ctx["git"]),
        commit=True,
    )
    proc = _run(
        project,
        ctx,
        verify_assets,
        source="git",
        extra_env=_dead_proxy_env(),
    )
    assert proc.returncode == 0, proc.stdout + proc.stderr
    report = parse_single_json(proc.stdout)
    assert report["status"] == "passed"
    assert all(item["status"] == "passed" for item in report["managers"])
    assert verify_temp_roots(ctx["tmpdir"]) == []

    # Remote clone must fail cleanly under the dead proxy and must not fall back.
    dead_remote = _run(
        project,
        ctx,
        verify_assets,
        source="remote",
        extra_args=[
            "--repo",
            "https://github.com/jrop/morph.nvim.git",
            "--commit",
            "3d3d5ca1dfa52f3bad8cb90c18eb1c2c6baca6ba",
        ],
        extra_env=_dead_proxy_env(),
    )
    assert dead_remote.returncode == 4, dead_remote.stdout + dead_remote.stderr
    dead_report = parse_single_json(dead_remote.stdout)
    assert dead_report["status"] == "failed"
    for name, manager in manager_map(dead_report).items():
        assert manager["status"] == "failed", name
        stages = stage_map(manager)
        assert stages["install"]["status"] == "failed"
        assert stages["first_use"]["status"] == "skipped"
        assert stages["cleanup"]["status"] == "passed"
    assert verify_temp_roots(ctx["tmpdir"]) == []


def test_timeout_kills_feature_process_and_still_cleans_up(
    tmp_path: Path, verify_assets: dict[str, Path]
) -> None:
    ctx = _context(tmp_path)
    project = generate_project(
        tmp_path / "projects",
        "basic",
        "timeout-verify.nvim",
        nvim=str(ctx["nvim"]),
        git=str(ctx["git"]),
    )
    names = normalize_names("timeout-verify.nvim")
    init_path = project / "lua" / names.namespace / "init.lua"
    content = init_path.read_text(encoding="utf-8")
    content = content.replace(
        "function M.show()",
        "function M.show()\n  vim.wait(10000, function()\n    return false\n  end)",
        1,
    )
    init_path.write_text(content, encoding="utf-8")
    commit_all(project, str(ctx["git"]))

    proc = _run(
        project,
        ctx,
        verify_assets,
        source="git",
        extra_args=["--timeout", "3"],
    )
    assert proc.returncode == 4, proc.stdout + proc.stderr
    report = parse_single_json(proc.stdout)
    assert report["status"] == "failed"
    for name, manager in manager_map(report).items():
        assert manager["status"] == "failed", name
        stages = stage_map(manager)
        assert stages["first_use"]["status"] == "failed", (name, stages["first_use"])
        assert "timed out" in str(stages["first_use"]["reason"]).lower()
        codes = {item["code"] for item in manager["diagnostics"]}
        assert "process_timeout" in codes, (name, codes)
        assert stages["cleanup"]["status"] == "passed"
        assert manager["cleanup"]["status"] == "passed"
        assert manager["cleanup"]["temp_root_removed"] is True
    assert verify_temp_roots(ctx["tmpdir"]) == []


def test_cleanup_failure_is_reported_separately_and_cleaned_by_test(
    tmp_path: Path, verify_assets: dict[str, Path]
) -> None:
    ctx = _context(tmp_path)
    project = generate_project(
        tmp_path / "projects",
        "basic",
        "cleanup-fail.nvim",
        nvim=str(ctx["nvim"]),
        git=str(ctx["git"]),
    )
    names = normalize_names("cleanup-fail.nvim")
    init_path = project / "lua" / names.namespace / "init.lua"
    content = init_path.read_text(encoding="utf-8")
    lock_code = (
        "function M.show()\n"
        '  local locked = vim.fs.joinpath(vim.env.TMPDIR or "/tmp", "locked-dir")\n'
        '  vim.fn.mkdir(locked, "p")\n'
        '  local handle = io.open(locked .. "/file.txt", "w")\n'
        '  if handle then handle:write("locked"); handle:close() end\n'
        "  local uv = vim.uv or vim.loop\n"
        "  uv.fs_chmod(locked, 320)"
    )
    content = content.replace("function M.show()", lock_code, 1)
    init_path.write_text(content, encoding="utf-8")
    try:
        proc = _run(project, ctx, verify_assets, source="local", manager="lazy")
        assert proc.returncode == 4, proc.stdout + proc.stderr
        report = parse_single_json(proc.stdout)
        assert report["status"] == "failed"
        lazy = manager_map(report)["lazy"]
        assert lazy["status"] == "failed"
        stages = stage_map(lazy)
        assert stages["first_use"]["status"] == "passed"
        assert stages["cleanup"]["status"] == "failed"
        assert lazy["cleanup"]["status"] == "failed"
        assert lazy["cleanup"]["temp_root_removed"] is False
        assert lazy["cleanup"]["residual"]
        codes = {item["code"] for item in lazy["diagnostics"]}
        assert "cleanup_failed" in codes
        assert report["cleanup"]["status"] == "failed"
        assert verify_temp_roots(ctx["tmpdir"]), "expected residual isolated root"
    finally:
        _clear_locked_temp(ctx["tmpdir"])
    assert verify_temp_roots(ctx["tmpdir"]) == []


def test_symlink_module_escape_is_rejected(tmp_path: Path, verify_assets: dict[str, Path]) -> None:
    ctx = _context(tmp_path)
    project = generate_project(
        tmp_path / "projects",
        "basic",
        "symlink-escape.nvim",
        nvim=str(ctx["nvim"]),
        git=str(ctx["git"]),
    )
    names = normalize_names("symlink-escape.nvim")
    outside = tmp_path / "outside.lua"
    outside.write_text("return { setup = function() end }\n", encoding="utf-8")
    init_path = project / "lua" / names.namespace / "init.lua"
    init_path.unlink()
    init_path.symlink_to(outside)

    proc = _run(project, ctx, verify_assets, source="local")
    assert proc.returncode == 4, proc.stdout + proc.stderr
    report = parse_single_json(proc.stdout)
    for name, manager in manager_map(report).items():
        stages = stage_map(manager)
        assert stages["install"]["status"] == "failed", (name, stages["install"])
        assert "symlink" in str(stages["install"]["reason"]).lower()
        codes = {item["code"] for item in manager["diagnostics"]}
        assert "path_escape" in codes, (name, codes)
        assert stages["cleanup"]["status"] == "passed"
    assert outside.read_text(encoding="utf-8") == "return { setup = function() end }\n"


def test_same_name_global_plugin_in_inherited_home_is_isolated(
    tmp_path: Path, verify_assets: dict[str, Path]
) -> None:
    ctx = _context(tmp_path)
    project = generate_project(
        tmp_path / "projects",
        "basic",
        "shadow-safe.nvim",
        nvim=str(ctx["nvim"]),
        git=str(ctx["git"]),
    )
    names = normalize_names("shadow-safe.nvim")
    decoy_root = (
        ctx["home"]
        / ".local"
        / "share"
        / "nvim"
        / "site"
        / "pack"
        / "global"
        / "start"
        / "decoy.nvim"
    )
    decoy = decoy_root / "lua" / names.namespace / "init.lua"
    decoy.parent.mkdir(parents=True)
    decoy.write_text('error("decoy global plugin must not be loaded")\n', encoding="utf-8")
    (ctx["home"] / ".config" / "nvim" / "init.lua").write_text(
        f"vim.opt.runtimepath:prepend({str(decoy_root)!r})\n", encoding="utf-8"
    )
    decoy_before = decoy.read_text(encoding="utf-8")

    proc = _run(project, ctx, verify_assets, source="local")
    assert proc.returncode == 0, proc.stdout + proc.stderr
    report = parse_single_json(proc.stdout)
    assert report["status"] == "passed"
    for name, manager in manager_map(report).items():
        stages = stage_map(manager)
        assert stages["startup"]["status"] == "passed", name
        assert stages["first_use"]["status"] == "passed", name
        assert stages["config"]["details"]["module_source"].startswith(str(project.resolve()))
    assert decoy.read_text(encoding="utf-8") == decoy_before


def test_consecutive_verification_runs_are_independent(
    tmp_path: Path, verify_assets: dict[str, Path]
) -> None:
    ctx = _context(tmp_path)
    project = generate_project(
        tmp_path / "projects",
        "basic",
        "repeat-verify.nvim",
        nvim=str(ctx["nvim"]),
        git=str(ctx["git"]),
    )
    reports = []
    for _ in range(2):
        proc = _run(project, ctx, verify_assets, source="local")
        assert proc.returncode == 0, proc.stdout + proc.stderr
        reports.append(parse_single_json(proc.stdout))
        assert verify_temp_roots(ctx["tmpdir"]) == []
    for report in reports:
        assert report["status"] == "passed"
        for manager in report["managers"]:
            stages = stage_map(manager)
            assert all(
                stages[name]["status"] == "passed"
                for name in (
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
            )
    first_managers = manager_map(reports[0])
    second_managers = manager_map(reports[1])
    for name in ("lazy", "vim-plug"):
        assert first_managers[name]["manager_version"] == second_managers[name]["manager_version"]
        assert list(stage_map(first_managers[name])) == list(stage_map(second_managers[name]))


@pytest.mark.parametrize("template", ["basic", "tui", "agent", "rpc", "library", "cli"])
def test_verify_matrix_local_and_git_both_managers(
    tmp_path: Path, verify_assets: dict[str, Path], template: str
) -> None:
    ctx = _context(tmp_path)
    project = generate_project(
        tmp_path / "projects",
        template,
        f"{template}-matrix.nvim",
        nvim=str(ctx["nvim"]),
        git=str(ctx["git"]),
        commit=True,
    )
    sha = git_head(project, str(ctx["git"]))
    before = tree_hashes(project)
    morph_args = ["--morph-path", str(verify_assets["morph_path"])] if template == "tui" else []
    expected_stages = (
        ["prepare", "install", "startup", "feature", "uninstall", "post_uninstall", "cleanup"]
        if template == "library"
        else [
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
    )
    for source in ("local", "git"):
        proc = _run(
            project,
            ctx,
            verify_assets,
            source=source,
            extra_args=morph_args,
        )
        assert proc.returncode == 0, (template, source, proc.stdout + proc.stderr)
        report = parse_single_json(proc.stdout)
        assert report["status"] == "passed", (template, source)
        assert report["template"] == template
        for name, manager in manager_map(report).items():
            assert manager["status"] == "passed", (template, source, name)
            stages = stage_map(manager)
            assert set(stages) == set(expected_stages), (template, source, name)
            for stage in stages.values():
                assert stage["status"] == "passed", (template, source, name, stage)
            feature_details = stages["feature"]["details"]
            if template == "basic":
                assert "prefix: verify-prefix" in feature_details["notification"]
            elif template == "tui":
                assert feature_details["closed"] is True
                assert feature_details["window_cleaned"] is True
                assert feature_details["buffer_cleaned"] is True
            elif template == "agent":
                assert feature_details["terminal_state"] == "completed"
                assert feature_details["response"] == "Verify stream"
            elif template == "rpc":
                assert feature_details["response"] == {"value": 42, "text": "verify"}
                assert feature_details["subprocess_exited"] is True
            elif template == "cli":
                assert feature_details["response"] == {"text": feature_details["echoed"]}
                assert "verify" in feature_details["echoed"]
                assert "中文" in feature_details["echoed"]
                assert feature_details["subprocess_exited"] is True
            elif template == "library":
                assert feature_details["clamp"] == {"upper": 5, "lower": 0, "inside": 2}
                assert feature_details["no_plugin_command"] is True
            if source == "git":
                assert manager["commit"] == sha
            else:
                assert manager["commit"] is None
            assert manager["cleanup"]["status"] == "passed"
        assert report["cleanup"]["status"] == "passed"
        assert report["cleanup"]["temp_root_removed"] is True
        assert verify_temp_roots(ctx["tmpdir"]) == []
    assert tree_hashes(project) == before


def test_tui_missing_pinned_morph_fails_without_fallback(
    tmp_path: Path, verify_assets: dict[str, Path]
) -> None:
    ctx = _context(tmp_path)
    project = generate_project(
        tmp_path / "projects",
        "tui",
        "tui-no-morph.nvim",
        nvim=str(ctx["nvim"]),
        git=str(ctx["git"]),
    )
    proc = _run(
        project,
        ctx,
        verify_assets,
        source="local",
        extra_env=_dead_proxy_env(),
    )
    assert proc.returncode == 4, proc.stdout + proc.stderr
    report = parse_single_json(proc.stdout)
    assert report["status"] == "failed"
    for name, manager in manager_map(report).items():
        stages = stage_map(manager)
        assert manager["status"] == "failed", name
        assert stages["install"]["status"] == "failed"
        assert "morph" in str(stages["install"]["reason"]).lower()
        assert stages["first_use"]["status"] == "skipped"
        assert stages["cleanup"]["status"] == "passed"
    assert verify_temp_roots(ctx["tmpdir"]) == []


def test_agent_transport_interruption_fails_verification(
    tmp_path: Path, verify_assets: dict[str, Path]
) -> None:
    ctx = _context(tmp_path)
    project = generate_project(
        tmp_path / "projects",
        "agent",
        "agent-interrupt.nvim",
        nvim=str(ctx["nvim"]),
        git=str(ctx["git"]),
    )
    names = normalize_names("agent-interrupt.nvim")
    transport_path = project / "lua" / names.namespace / "transport.lua"
    content = transport_path.read_text(encoding="utf-8")
    assert "local fail_at = opts.fail_at" in content
    transport_path.write_text(
        content.replace("local fail_at = opts.fail_at", "local fail_at = opts.fail_at or 1", 1),
        encoding="utf-8",
    )
    proc = _run(project, ctx, verify_assets, source="local")
    assert proc.returncode == 4, proc.stdout + proc.stderr
    report = parse_single_json(proc.stdout)
    for name, manager in manager_map(report).items():
        stages = stage_map(manager)
        assert manager["status"] == "failed", name
        assert stages["first_use"]["status"] == "failed"
        assert "fixture transport failure" in str(stages["first_use"]["reason"])
        assert stages["feature"]["status"] == "skipped"
        assert stages["cleanup"]["status"] == "passed"
    assert verify_temp_roots(ctx["tmpdir"]) == []


def test_rpc_server_timeout_fails_verification(
    tmp_path: Path, verify_assets: dict[str, Path]
) -> None:
    ctx = _context(tmp_path)
    project = generate_project(
        tmp_path / "projects",
        "rpc",
        "rpc-timeout.nvim",
        nvim=str(ctx["nvim"]),
        git=str(ctx["git"]),
    )
    server_path = project / "scripts" / "mock_rpc_server.lua"
    content = server_path.read_text(encoding="utf-8")
    marker = "local stdout = io.stdout"
    assert marker in content
    server_path.write_text(
        content.replace(
            marker,
            marker + "\nvim.wait(2000, function()\n  return false\nend)",
            1,
        ),
        encoding="utf-8",
    )
    proc = _run(project, ctx, verify_assets, source="local")
    assert proc.returncode == 4, proc.stdout + proc.stderr
    report = parse_single_json(proc.stdout)
    for name, manager in manager_map(report).items():
        stages = stage_map(manager)
        assert stages["first_use"]["status"] == "passed", name
        assert stages["config"]["status"] == "passed", name
        assert stages["feature"]["status"] == "failed", (name, stages["feature"])
        assert "echo request failed" in str(stages["feature"]["reason"])
        assert stages["cleanup"]["status"] == "passed"
    assert verify_temp_roots(ctx["tmpdir"]) == []


def test_library_shadowed_by_same_name_file_fails_verification(
    tmp_path: Path, verify_assets: dict[str, Path]
) -> None:
    ctx = _context(tmp_path)
    project = generate_project(
        tmp_path / "projects",
        "library",
        "lib-shadow.nvim",
        nvim=str(ctx["nvim"]),
        git=str(ctx["git"]),
    )
    names = normalize_names("lib-shadow.nvim")
    shadow = project / "lua" / f"{names.namespace}.lua"
    shadow.write_text(
        "return { clamp = function() return -1 end, version = function() return 'shadow' end }\n",
        encoding="utf-8",
    )
    proc = _run(project, ctx, verify_assets, source="local")
    assert proc.returncode == 4, proc.stdout + proc.stderr
    report = parse_single_json(proc.stdout)
    for name, manager in manager_map(report).items():
        stages = stage_map(manager)
        assert stages["feature"]["status"] == "failed", (name, stages["feature"])
        reason = str(stages["feature"]["reason"])
        assert (
            "shadow" in reason.lower() or "mismatch" in reason.lower() or "clamp" in reason.lower()
        )
        assert stages["cleanup"]["status"] == "passed"
    assert verify_temp_roots(ctx["tmpdir"]) == []


def _extract_install_snippet(readme: str, marker: str) -> str:
    match = re.search(
        rf"<!-- install-config:{re.escape(marker)} -->\s*```lua\n(.*?)```",
        readme,
        re.DOTALL,
    )
    assert match is not None, f"missing README install snippet marker: {marker}"
    return match.group(1)


def _replay_operation_script(template: str, namespace: str, project_name: str, command: str) -> str:
    if template == "basic":
        body = f"""
local notes = {{}}
local original = vim.notify
vim.notify = function(message)
  notes[#notes + 1] = tostring(message)
end
local ok, err = pcall(vim.cmd, {json.dumps(command)})
vim.notify = original
assert(ok, tostring(err))
local message = notes[1] or ""
assert(message:find({json.dumps(project_name)}, 1, true), message)
assert(message:find("prefix: my_prefix", 1, true), message)
assert(require({json.dumps(namespace)}).status().config.prefix == "my_prefix")
"""
    elif template == "tui":
        panel_module = namespace + ".panel"
        body = f"""
vim.cmd({json.dumps(command)})
local plugin = require({json.dumps(namespace)})
assert(plugin.is_open(), "panel did not open")
local panel = require({json.dumps(panel_module)})
local state = panel.state()
assert(state.open == true and state.winid and state.bufnr)
local rendered = vim.wait(1500, function()
  if not vim.api.nvim_buf_is_valid(state.bufnr) then return false end
  local text = table.concat(vim.api.nvim_buf_get_lines(state.bufnr, 0, -1, false), "\\n")
  return text:find("My Panel", 1, true) ~= nil and text:find("Count: 0", 1, true) ~= nil
end, 10)
assert(rendered, "panel did not render documented title/count")
vim.api.nvim_set_current_win(state.winid)
local keys = vim.api.nvim_replace_termcodes("+", true, true, true)
vim.api.nvim_feedkeys(keys, "x", false)
assert(vim.wait(1500, function() return plugin.status().count == 1 end, 10))
local close = vim.api.nvim_replace_termcodes("q", true, true, true)
vim.api.nvim_feedkeys(close, "x", false)
assert(vim.wait(2000, function() return not plugin.is_open() end, 10))
assert(not vim.api.nvim_win_is_valid(state.winid))
assert(not vim.api.nvim_buf_is_valid(state.bufnr))
"""
    elif template == "agent":
        body = f"""
vim.cmd({json.dumps(command)})
local plugin = require({json.dumps(namespace)})
local session = plugin.active_session()
assert(type(session) == "table", "session did not start")
assert(vim.wait(5000, function()
  local state = session:state()
  return state == "completed" or state == "failed" or state == "cancelled"
end, 10))
assert(session:state() == "completed", "state=" .. tostring(session:state()))
assert(session:response() == "Hello world", tostring(session:response()))
plugin.close()
assert(plugin.active_session() == nil)
"""
    elif template == "rpc":
        body = f"""
local notes = {{}}
local original = vim.notify
vim.notify = function(message)
  notes[#notes + 1] = tostring(message)
end
vim.cmd({json.dumps(command)})
vim.notify = original
assert(#notes >= 1, "status command did not notify")
local rpc = require({json.dumps(namespace)})
local server = vim.api.nvim_get_runtime_file("scripts/mock_rpc_server.lua", false)[1]
assert(server, "mock server missing from installed runtimepath")
local client = rpc.new_client({{
  argv = {{ vim.v.progpath, "--headless", "-u", "NONE", "-l", server }},
  timeout_ms = 1000,
}})
local echoed, err = client:request_sync("echo", {{ value = 42 }}, 1000)
assert(err == nil, vim.inspect(err))
assert(echoed.value == 42)
local _, shutdown_err = client:shutdown()
assert(shutdown_err == nil, vim.inspect(shutdown_err))
assert(vim.wait(2000, function() return client:is_exited() end, 10))
"""
    elif template == "cli":
        body = f"""
local plugin = require({json.dumps(namespace)})
local done, got, run_err = false, nil, nil
plugin.run("replay 中文 query", {{
  on_done = function(result, err)
    done = true
    got = result
    run_err = err
  end,
}})
local finished = vim.wait(5000, function() return done end, 10)
assert(finished and run_err == nil, tostring(run_err and run_err.message))
assert(got and got.text == "replay 中文 query", vim.inspect(got))
assert(plugin.status().state == "success", plugin.status().state)
assert(plugin.teardown({{ wait_ms = 1000 }}) == true)
"""
    else:
        body = f"""
local lib = require({json.dumps(namespace)})
assert(lib.clamp(9, 0, 5) == 5)
assert(lib.clamp(-3, 0, 5) == 0)
assert(lib.chunk({{ 1, 2, 3 }}, 2)[2][1] == 3)
"""
    return (
        "local function main()\n" + body + "\n  io.stdout:write('REPLAY_OK\\n')\n"
        "  io.stdout:flush()\n"
        "end\n"
        "local ok, err = xpcall(main, debug.traceback)\n"
        "if not ok then\n"
        "  io.stderr:write(tostring(err) .. '\\n')\n"
        "  vim.cmd('cquit 1')\n"
        "else\n"
        "  vim.cmd('cquit 0')\n"
        "end\n"
    )


@pytest.mark.parametrize("template", ["basic", "tui", "agent", "rpc", "library", "cli"])
@pytest.mark.parametrize("manager", ["lazy", "vim-plug"])
@pytest.mark.parametrize("source", ["local", "remote"])
def test_readme_install_snippets_replay_in_isolated_neovim(
    tmp_path: Path,
    verify_assets: dict[str, Path],
    template: str,
    manager: str,
    source: str,
) -> None:
    from tests.support.verify_helpers import native_env

    ctx = _context(tmp_path)
    project_name = f"{template}-doc.nvim"
    project = generate_project(
        tmp_path / "projects",
        template,
        project_name,
        nvim=str(ctx["nvim"]),
        git=str(ctx["git"]),
        commit=source == "remote",
    )
    readme = (project / "README.md").read_text(encoding="utf-8")
    snippet = _extract_install_snippet(readme, f"{manager}-{source}")
    morph_path = str(verify_assets["morph_path"])
    if source == "remote":
        bare = bare_repo_from_project(project, str(ctx["git"]), tmp_path / "mirror")
        if manager == "lazy":
            old = f'    "OWNER/{project_name}",'
            assert old in snippet
            snippet = snippet.replace(old, f'    url = "file://{bare}",')
        else:
            old = f'"https://github.com/OWNER/{project_name}.git"'
            assert old in snippet
            snippet = snippet.replace(old, f'"file://{bare}"')
    if template == "tui":
        if manager == "lazy":
            if source == "remote":
                old_dep = 'dependencies = { { "jrop/morph.nvim", tag = "v0.2.4" } },'
                assert old_dep in snippet
                snippet = snippet.replace(
                    old_dep, f'dependencies = {{ {{ dir = "{morph_path}" }} }},'
                )
            else:
                snippet = snippet.replace("/absolute/path/to/morph.nvim", morph_path)
        else:
            if source == "remote":
                old_dep = (
                    'vim.fn["plug#"]("https://github.com/jrop/morph.nvim.git", { tag = "v0.2.4" })'
                )
                assert old_dep in snippet
                snippet = snippet.replace(old_dep, f'vim.fn["plug#"]("{morph_path}")')
            else:
                snippet = snippet.replace("/absolute/path/to/morph.nvim", morph_path)
    snippet = snippet.replace(f"/absolute/path/to/{project_name}", str(project.resolve()))

    replay_root = tmp_path / "replay"
    home = make_user_home(replay_root, "home")
    tmpdir = replay_root / "tmp"
    tmpdir.mkdir(parents=True, exist_ok=True)
    plug_autoload = home / ".local" / "share" / "nvim" / "site" / "autoload"
    plug_autoload.mkdir(parents=True, exist_ok=True)
    if manager == "vim-plug":
        shutil.copy2(verify_assets["plug_path"], plug_autoload / "plug.vim")
    init_path = home / ".config" / "nvim" / "init.lua"
    init_text = snippet
    if manager == "lazy":
        init_text = (
            f"vim.opt.rtp:prepend({json.dumps(str(verify_assets['lazy_path']))})\n" + snippet
        )
    init_path.write_text(init_text, encoding="utf-8")
    replay_env = native_env(
        bin_dir=ctx["bin_dir"],
        home=home,
        tmpdir=tmpdir,
        extra={
            "GIT_CONFIG_NOSYSTEM": "1",
            "GIT_TERMINAL_PROMPT": "0",
        },
    )
    if source == "remote":
        install_command = "Lazy! install" if manager == "lazy" else "PlugInstall --sync"
        installed = subprocess.run(
            [
                str(ctx["nvim"]),
                "--headless",
                "-u",
                str(init_path),
                "-i",
                "NONE",
                "--cmd",
                "set noswapfile",
                "-c",
                install_command,
                "-c",
                "qa!",
            ],
            cwd=tmpdir,
            env=replay_env,
            capture_output=True,
            text=True,
            timeout=120,
            check=False,
        )
        assert installed.returncode == 0, installed.stdout + installed.stderr

    names = normalize_names(project_name)
    op_script = replay_root / "operation.lua"
    op_script.write_text(
        _replay_operation_script(template, names.namespace, project_name, names.command_name),
        encoding="utf-8",
    )
    operation = subprocess.run(
        [
            str(ctx["nvim"]),
            "--headless",
            "-u",
            str(init_path),
            "-i",
            "NONE",
            "--cmd",
            "set noswapfile",
            "-l",
            str(op_script),
        ],
        cwd=tmpdir,
        env=replay_env,
        capture_output=True,
        text=True,
        timeout=60,
        check=False,
    )
    assert operation.returncode == 0, (
        template,
        manager,
        source,
        operation.stdout + operation.stderr,
    )
    assert "REPLAY_OK" in operation.stdout


def _run_gate(
    project: Path,
    ctx: dict[str, Path],
    reports: list[Path],
    expected_commit: str,
):
    args = ["--gate"]
    for report in reports:
        args += ["--report", str(report)]
    args += ["--expected-commit", expected_commit, "--json"]
    return run_native(
        project,
        args,
        nvim=str(ctx["nvim"]),
        bin_dir=ctx["bin_dir"],
        home=ctx["home"],
        tmpdir=ctx["tmpdir"],
    )


def test_release_gate_requires_both_managers_on_candidate_commit(
    tmp_path: Path, verify_assets: dict[str, Path]
) -> None:
    ctx = _context(tmp_path)
    project = generate_project(
        tmp_path / "projects",
        "basic",
        "release-gate.nvim",
        nvim=str(ctx["nvim"]),
        git=str(ctx["git"]),
        commit=True,
    )
    sha = git_head(project, str(ctx["git"]))
    git_proc = _run(project, ctx, verify_assets, source="git")
    assert git_proc.returncode == 0, git_proc.stdout + git_proc.stderr
    git_report = tmp_path / "verify-git.json"
    git_report.write_text(git_proc.stdout, encoding="utf-8")

    gate = _run_gate(project, ctx, [git_report], sha)
    assert gate.returncode == 0, gate.stdout + gate.stderr
    evidence = parse_single_json(gate.stdout)
    assert evidence["schema_version"] == "nvim-forge.verify-evidence/v1"
    assert evidence["status"] == "passed"
    assert evidence["expected_commit"] == sha
    assert evidence["problems"] == []
    assert {item["manager"] for item in evidence["managers"]} == {"lazy", "vim-plug"}
    assert all(item["commit"] == sha for item in evidence["managers"])

    # Two separate single-manager reports are also accepted together.
    lazy_proc = _run(project, ctx, verify_assets, source="git", manager="lazy")
    plug_proc = _run(project, ctx, verify_assets, source="git", manager="vim-plug")
    assert lazy_proc.returncode == 0 and plug_proc.returncode == 0
    lazy_report = tmp_path / "lazy.json"
    plug_report = tmp_path / "vim-plug.json"
    lazy_report.write_text(lazy_proc.stdout, encoding="utf-8")
    plug_report.write_text(plug_proc.stdout, encoding="utf-8")
    combined = _run_gate(project, ctx, [lazy_report, plug_report], sha)
    assert combined.returncode == 0, combined.stdout + combined.stderr
    assert parse_single_json(combined.stdout)["status"] == "passed"

    # Missing one manager is not release evidence.
    missing = _run_gate(project, ctx, [lazy_report], sha)
    assert missing.returncode == 4, missing.stdout + missing.stderr
    missing_evidence = parse_single_json(missing.stdout)
    assert missing_evidence["status"] == "failed"
    assert any("missing manager result for vim-plug" in p for p in missing_evidence["problems"])

    # Stale report / commit mismatch is not release evidence.
    stale = _run_gate(project, ctx, [git_report], "b" * 40)
    assert stale.returncode == 4, stale.stdout + stale.stderr
    stale_evidence = parse_single_json(stale.stdout)
    assert stale_evidence["status"] == "failed"
    assert any("does not match expected candidate commit" in p for p in stale_evidence["problems"])

    # Local-only pass is not release evidence.
    local_proc = _run(project, ctx, verify_assets, source="local")
    assert local_proc.returncode == 0
    local_report = tmp_path / "local.json"
    local_report.write_text(local_proc.stdout, encoding="utf-8")
    local_gate = _run_gate(project, ctx, [local_report], sha)
    assert local_gate.returncode == 4
    local_evidence = parse_single_json(local_gate.stdout)
    assert local_evidence["status"] == "failed"
    assert any("not git" in p for p in local_evidence["problems"])

    # Cleanup failure in a report is never release evidence.
    tampered = json.loads(git_report.read_text(encoding="utf-8"))
    tampered["managers"][0]["cleanup"]["status"] = "failed"
    tampered["cleanup"]["status"] = "failed"
    tampered_report = tmp_path / "cleanup-failed.json"
    tampered_report.write_text(json.dumps(tampered), encoding="utf-8")
    cleanup_gate = _run_gate(project, ctx, [tampered_report], sha)
    assert cleanup_gate.returncode == 4, cleanup_gate.stdout + cleanup_gate.stderr
    cleanup_evidence = parse_single_json(cleanup_gate.stdout)
    assert cleanup_evidence["status"] == "failed"
    assert any("cleanup status" in p for p in cleanup_evidence["problems"])

    # Corrupted/missing report files are internal/report errors (exit 1).
    broken = tmp_path / "broken.json"
    broken.write_text("{not json", encoding="utf-8")
    broken_gate = _run_gate(project, ctx, [broken], sha)
    assert broken_gate.returncode == 1, broken_gate.stdout + broken_gate.stderr
    missing_file_gate = _run_gate(project, ctx, [tmp_path / "absent.json"], sha)
    assert missing_file_gate.returncode == 1


def test_cli_verify_from_unrelated_cwd_and_run_verify_workflow(
    tmp_path: Path, verify_assets: dict[str, Path]
) -> None:
    from nvim_forge.adapters import minimal_env
    from nvim_forge.config import AppConfig, ToolPaths
    from nvim_forge.workflows.verify import run_verify
    from tests.support.verify_helpers import native_env

    ctx = _context(tmp_path)
    project = generate_project(
        tmp_path / "projects",
        "cli",
        "cli-cwd.nvim",
        nvim=str(ctx["nvim"]),
        git=str(ctx["git"]),
        commit=True,
    )
    unrelated = tmp_path / "unrelated-cwd"
    unrelated.mkdir()
    script = str(project / "scripts" / "verify.lua")
    env = native_env(
        bin_dir=ctx["bin_dir"],
        home=ctx["home"],
        tmpdir=ctx["tmpdir"],
    )
    for source in ("local", "git"):
        proc = subprocess.run(
            [
                str(ctx["nvim"]),
                "-l",
                script,
                *manager_args(verify_assets, manager="all"),
                "--source",
                source,
                "--json",
            ],
            cwd=unrelated,
            env=env,
            capture_output=True,
            text=True,
            timeout=180,
            check=False,
        )
        assert proc.returncode == 0, (source, proc.stdout + proc.stderr)
        report = parse_single_json(proc.stdout)
        assert report["status"] == "passed"
        assert report["template"] == "cli"

    verify_cfg = AppConfig(
        cwd=project,
        env=minimal_env(dict(os.environ)),
        tools=ToolPaths(
            nvim=str(ctx["nvim"]),
            git=str(ctx["git"]),
            nvim_pilot=None,
        ),
    )
    wf = run_verify(
        verify_cfg,
        manager="all",
        source="local",
        lazy_path=str(verify_assets["lazy_path"]),
        plug_path=str(verify_assets["plug_path"]),
    )
    assert wf.ok, wf.message
    assert wf.data is not None
    assert wf.data["template"] == "cli"
    assert wf.data["report_valid"] is True
    assert wf.data["status"] == "passed"


def test_cli_tampered_mock_script_fails_verify(
    tmp_path: Path, verify_assets: dict[str, Path]
) -> None:
    ctx = _context(tmp_path)
    project = generate_project(
        tmp_path / "projects",
        "cli",
        "cli-tampered.nvim",
        nvim=str(ctx["nvim"]),
        git=str(ctx["git"]),
    )
    mock_path = project / "scripts" / "mock_cli.lua"
    text = mock_path.read_text(encoding="utf-8")
    marker = 'emit_text(query or "hello from mock cli")'
    assert marker in text
    mock_path.write_text(text.replace(marker, "os.exit(9)", 1), encoding="utf-8")

    proc = _run(project, ctx, verify_assets, source="local")
    assert proc.returncode == 4, proc.stdout + proc.stderr
    report = parse_single_json(proc.stdout)
    assert report["status"] == "failed"
    for name, manager in manager_map(report).items():
        stages = stage_map(manager)
        assert manager["status"] == "failed", name
        assert stages["first_use"]["status"] == "failed", name
        assert stages["feature"]["status"] == "skipped", name
        assert manager["cleanup"]["status"] == "passed", name
    assert report["cleanup"]["status"] == "passed"
    assert verify_temp_roots(ctx["tmpdir"]) == []


@pytest.mark.parametrize("manager", ["lazy", "vim-plug"])
def test_cli_missing_installed_mock_script_fails_without_source_readback(
    tmp_path: Path, verify_assets: dict[str, Path], manager: str
) -> None:
    from tests.support.verify_helpers import native_env

    ctx = _context(tmp_path)
    project = generate_project(
        tmp_path / "projects",
        "cli",
        "cli-installed-missing.nvim",
        nvim=str(ctx["nvim"]),
        git=str(ctx["git"]),
    )
    names = normalize_names("cli-installed-missing.nvim")
    source_script = project / "scripts" / "mock_cli.lua"
    assert source_script.is_file()

    replay_root = tmp_path / "replay"
    installed_copy = replay_root / "managed" / project.name
    installed_copy.parent.mkdir(parents=True)
    shutil.copytree(project, installed_copy, ignore=shutil.ignore_patterns(".git", ".lux"))
    (installed_copy / "scripts" / "mock_cli.lua").unlink()
    assert not (installed_copy / "scripts" / "mock_cli.lua").exists()
    assert source_script.is_file()

    home = make_user_home(replay_root, "home")
    tmpdir = replay_root / "tmp"
    tmpdir.mkdir(parents=True, exist_ok=True)
    plug_autoload = home / ".local" / "share" / "nvim" / "site" / "autoload"
    plug_autoload.mkdir(parents=True, exist_ok=True)
    if manager == "vim-plug":
        shutil.copy2(verify_assets["plug_path"], plug_autoload / "plug.vim")

    if manager == "lazy":
        init_body = (
            f"vim.opt.rtp:prepend({json.dumps(str(verify_assets['lazy_path']))})\n"
            "require('lazy').setup({ { "
            f"dir = {json.dumps(str(installed_copy))}, "
            f"name = {json.dumps(names.namespace)}, main = {json.dumps(names.namespace)}, "
            "lazy = false } })\n"
        )
    else:
        plug_dir = home / "plugs"
        init_body = (
            f"vim.fn['plug#begin']({json.dumps(str(plug_dir))})\n"
            f"vim.fn['plug#']({json.dumps(str(installed_copy))})\n"
            "vim.fn['plug#end']()\n"
        )
    init_path = home / ".config" / "nvim" / "init.lua"
    init_path.parent.mkdir(parents=True, exist_ok=True)
    init_path.write_text(init_body, encoding="utf-8")

    op_script = replay_root / "check_missing.lua"
    op_script.write_text(
        f"""
local function main()
  local plugin = require({json.dumps(names.namespace)})
  local src = debug.getinfo(plugin.setup, 'S').source or ''
  if src:sub(1, 1) == '@' then src = src:sub(2) end
  local real = vim.uv.fs_realpath(src) or vim.fs.normalize(src)
  local copy_real = vim.uv.fs_realpath({json.dumps(str(installed_copy))})
  assert(real:sub(1, #copy_real) == copy_real, 'module not loaded from installed copy: ' .. real)
  assert(plugin.status().state == 'idle', 'loading plugin started a process')

  local done, got, run_err = false, nil, nil
  local id = plugin.run('query-not-in-source', {{
    notify = false,
    on_done = function(res, err)
      done = true
      got = res
      run_err = err
    end,
  }})
  assert(type(id) == 'number')
  assert(vim.wait(5000, function() return done end, 10), 'run did not finish')
  assert(got == nil, 'missing demo script unexpectedly produced a result')
  assert(run_err ~= nil and run_err.state == 'exit_error',
    'expected exit_error, got ' .. vim.inspect(run_err))
  assert(plugin.status().state == 'exit_error', 'status did not record exit_error')
  assert(plugin.result() == nil, 'last result should be nil after failed run')
  assert(plugin.teardown({{ wait_ms = 1000 }}) == true)
  io.stdout:write('MISSING_SCRIPT_OK\\n')
  io.stdout:flush()
end
local ok, err = xpcall(main, debug.traceback)
if ok then
  vim.cmd('cquit 0')
else
  io.stderr:write(tostring(err) .. '\\n')
  vim.cmd('cquit 1')
end
""",
        encoding="utf-8",
    )
    unrelated_cwd = tmp_path / "unrelated-run-cwd"
    unrelated_cwd.mkdir()
    run_env = native_env(
        bin_dir=ctx["bin_dir"],
        home=home,
        tmpdir=tmpdir,
        extra={"GIT_TERMINAL_PROMPT": "0"},
    )
    proc = subprocess.run(
        [
            str(ctx["nvim"]),
            "--headless",
            "-u",
            str(init_path),
            "-i",
            "NONE",
            "--cmd",
            "set noswapfile",
            "-l",
            str(op_script),
        ],
        cwd=unrelated_cwd,
        env=run_env,
        capture_output=True,
        text=True,
        timeout=60,
        check=False,
    )
    assert proc.returncode == 0, proc.stdout + proc.stderr
    assert "MISSING_SCRIPT_OK" in proc.stdout
    assert not (installed_copy / "scripts" / "mock_cli.lua").exists()
    assert source_script.is_file()
