"""Focused tests for reproducible workflow contracts (U1-U9)."""

from __future__ import annotations

import hashlib
import importlib.util
import json
import os
import shutil
import sys
from pathlib import Path
from typing import Any

import pytest

from nvim_forge.adapters import CommandRunner, minimal_env
from nvim_forge.adapters.nvim_pilot import CORE_SKILLS, EXPECTED_SKILLS, NvimPilotAdapter
from nvim_forge.config import AppConfig, ToolPaths
from nvim_forge.errors import (
    EXIT_ENVIRONMENT,
    EXIT_OK,
    EXIT_TEST,
    EnvironmentProblemError,
    PathSafetyError,
    ScaffoldConflictError,
    UsageError,
)
from nvim_forge.result import Result
from nvim_forge.scaffolding.manifest import load_template
from nvim_forge.scaffolding.naming import normalize_names
from nvim_forge.scaffolding.render import render_project
from nvim_forge.workflows import build as build_mod
from nvim_forge.workflows import isolated_env as isolated_mod
from nvim_forge.workflows.doctor import run_doctor
from nvim_forge.workflows.publish import run_publish
from nvim_forge.workflows.release_source import (
    ReleaseSourceError,
    build_commit_source_archive,
    resolve_release_source,
    revalidate_release_source,
)
from nvim_forge.workflows.scaffold import _Transaction, run_init, run_new
from nvim_forge.workflows.sync import run_sync
from nvim_forge.workflows.test_runner import run_test


def _write_exec(path: Path, body: str) -> Path:
    path.write_text(f"#!{sys.executable}\n{body}", encoding="utf-8")
    path.chmod(0o755)
    return path


def _minimal_project(root: Path) -> Path:
    project = root / "demo.nvim"
    (project / "lua" / "demo").mkdir(parents=True)
    (project / "lua" / "demo" / "init.lua").write_text("return {}\n", encoding="utf-8")
    (project / "lux.toml").write_text(
        'package = "demo"\nversion = "0.1.0"\nlua = ">=5.1"\n\n'
        '[source]\nurl = "https://github.com/OWNER/demo/archive/refs/tags/$(REF).tar.gz"\n\n'
        '[build]\ntype = "builtin"\n\n[build.modules]\ndemo = "lua/demo/init.lua"\n',
        encoding="utf-8",
    )
    return project


def test_sync_creates_lock_and_install_state_without_lx_for_invalid_manifest(
    tmp_path: Path,
) -> None:
    project = _minimal_project(tmp_path)
    marker = tmp_path / "lx-called"
    lx = _write_exec(
        tmp_path / "lx",
        f"""
import json, pathlib, sys
pathlib.Path({str(marker)!r}).write_text("called")
if "--version" in sys.argv:
    print("lux-cli 0.55.10")
    sys.exit(0)
root = pathlib.Path.cwd()
lock = root / "lux.lock"
if not lock.exists():
    lock.write_text(json.dumps({{"version": "2.0.0"}}))
(root / ".lux" / "5.1" / "dep" / "src").mkdir(parents=True, exist_ok=True)
print("ok")
""",
    )
    env = minimal_env(dict(os.environ))
    config = AppConfig(
        cwd=project,
        env=env,
        tools=ToolPaths(nvim=None, lx=str(lx), git=None, nvim_pilot=None),
    )
    first = run_sync(config)
    assert first.ok
    assert first.data is not None
    assert first.data["schema"] == "nvim-forge.sync/v1"
    assert first.data["lock_changed"] is True
    assert first.data["installed"] is True
    assert "smoke" in first.data["next_step"]
    lock_bytes = (project / "lux.lock").read_bytes()
    second = run_sync(config)
    assert second.ok
    assert second.data is not None
    assert second.data["lock_changed"] is False
    assert (project / "lux.lock").read_bytes() == lock_bytes

    marker.unlink()
    bad = tmp_path / "bad.nvim"
    bad.mkdir()
    (bad / "lux.toml").write_text('package = "x"\n', encoding="utf-8")
    with pytest.raises(UsageError) as excinfo:
        run_sync(AppConfig(cwd=bad, env=env, tools=config.tools))
    assert excinfo.value.code == "sync_manifest_invalid"
    assert not marker.exists()

    missing = AppConfig(
        cwd=project,
        env=env,
        tools=ToolPaths(nvim=None, lx=None, git=None, nvim_pilot=None),
    )
    with pytest.raises(EnvironmentProblemError) as excinfo2:
        run_sync(missing)
    assert excinfo2.value.code == "lx_missing"
    assert excinfo2.value.exit_code == EXIT_ENVIRONMENT

    other = _minimal_project(tmp_path / "other")
    outside = tmp_path / "outside"
    outside.mkdir()
    (other / ".lux").symlink_to(outside)
    with pytest.raises(PathSafetyError):
        run_sync(AppConfig(cwd=other, env=env, tools=config.tools))


def test_discover_lux_paths_only_target_profile_and_runtime_group(tmp_path: Path) -> None:
    project = _minimal_project(tmp_path)
    profile = project / ".lux" / "5.1"
    runtime = profile / "abc-dkjson@2.11-1"
    (runtime / "src").mkdir(parents=True)
    test_dep = profile / "test_dependencies" / "5.1" / "f00d-mini@1"
    (test_dep / "src").mkdir(parents=True)
    build_dep = profile / "build_dependencies" / "5.1" / "dead-build@1"
    (build_dep / "src").mkdir(parents=True)
    other_profile = project / ".lux" / "5.2" / "ffff-other@1"
    (other_profile / "src").mkdir(parents=True)
    lua_paths, _c_paths = isolated_mod.discover_lux_paths(project)
    text = "\n".join(lua_paths)
    assert "dkjson" in text and "mini" in text
    assert "build_dependencies" not in text and "other@1" not in text
    runtime_only, _ = isolated_mod.discover_lux_paths(project, include_test_deps=False)
    assert "mini" not in "\n".join(runtime_only)
    isolated = isolated_mod.create_isolated_env(
        project,
        base_env={"PATH": os.environ.get("PATH", "")},
        include_test_deps=False,
    )
    try:
        assert isolated.env.get("NVIM_FORGE_RUNTIME_ONLY") == "1"
        assert "mini" not in isolated.env.get("LUA_PATH", "")
    finally:
        isolated.cleanup()


def test_ci_matrix_checker_rejects_missing_platform(tmp_path: Path) -> None:
    script = Path(__file__).resolve().parents[2] / ".github" / "scripts" / "check_ci_matrix.py"
    spec = importlib.util.spec_from_file_location("check_ci_matrix", script)
    assert spec and spec.loader
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    assert (
        module.check_workflow(Path(__file__).resolve().parents[2] / ".github/workflows/ci.yml")
        == []
    )
    broken = tmp_path / "ci.yml"
    text = (Path(__file__).resolve().parents[2] / ".github/workflows/ci.yml").read_text(
        encoding="utf-8"
    )
    broken.write_text(
        text.replace("windows-latest", "ubuntu-latest").replace("macos-14", "ubuntu-latest"),
        encoding="utf-8",
    )
    problems = module.check_workflow(broken)
    assert any("macOS" in problem or "Windows" in problem for problem in problems)


def test_doctor_reports_isolated_startup_failure(tmp_path: Path) -> None:
    home = tmp_path / "realhome"
    project = tmp_path / "project"
    project.mkdir()
    launcher = _write_exec(
        tmp_path / "nvim",
        f"""
import json, os, sys
joined = " ".join(sys.argv[1:])
required = {str(home)!r}
if "--version" in sys.argv:
    print("NVIM v0.11.0")
    sys.exit(0)
if "vim.json.encode(info)" in joined:
    print(json.dumps({{"version": {{"major": 0, "minor": 11, "patch": 0}},
        "jit": "LuaJIT 2.1", "lua_version": "Lua 5.1", "api_level": 13,
        "has_uv": True, "has_0_10": True, "has_0_9": True,
        "has_unix": True, "has_win32": False, "cpath": ""}}))
    sys.exit(0)
if os.environ.get("HOME") != required:
    sys.stderr.write("launcher requires original HOME\\n")
    sys.exit(1)
print("ok")
""",
    )
    lx = _write_exec(tmp_path / "lx", 'print("lux-cli 0.55.10")\n')
    config = AppConfig(
        cwd=project,
        env={"PATH": "", "HOME": str(home)},
        tools=ToolPaths(nvim=str(launcher), lx=str(lx), git=None, nvim_pilot=None),
    )
    result = run_doctor(config)
    assert result.exit_code == EXIT_ENVIRONMENT
    assert result.data is not None
    nvim = result.data["native_tools"]["nvim"]
    assert nvim["discoverable"] is True
    assert nvim["version_compatible"] is True
    assert nvim["isolated_ok"] is False
    assert nvim["isolated_startup"]["status"] == "failed"
    assert "NVIM_FORGE_NVIM" in (nvim["advice"] or "")
    assert any(d.code == "nvim_isolated_failed" for d in result.diagnostics)


def test_smoke_suite_marker_environment_and_runtime_only(tmp_path: Path) -> None:
    project = _minimal_project(tmp_path)
    (project / "tests").mkdir()

    (project / "tests" / "minimal_init.lua").write_text("return 1\n", encoding="utf-8")
    (project / "tests" / "smoke.lua").write_text("-- smoke\n", encoding="utf-8")
    test_dep = project / ".lux" / "5.1" / "test_dependencies" / "5.1" / "mini" / "src"
    test_dep.mkdir(parents=True)
    mode_file = tmp_path / "smoke-mode"
    nvim = _write_exec(
        tmp_path / "nvim",
        f"""
import os, pathlib, sys
mode = pathlib.Path({str(mode_file)!r}).read_text(encoding="utf-8").strip()
if "test_dependencies" in os.environ.get("LUA_PATH", ""):
    sys.stderr.write("test deps leaked\\n")
    sys.exit(1)
if mode == "ok":
    print("smoke: ok")
    sys.exit(0)
if mode == "empty":
    sys.exit(0)
if mode == "morph":
    sys.stderr.write("morph.nvim is required\\n")
    sys.exit(1)
sys.stderr.write("smoke failure: boom\\n")
sys.exit(1)
""",
    )
    base_env = {"PATH": os.environ.get("PATH", ""), "HOME": str(tmp_path / "home")}

    def config(mode: str) -> AppConfig:
        mode_file.write_text(mode, encoding="utf-8")
        return AppConfig(
            cwd=project,
            env=base_env,
            tools=ToolPaths(nvim=str(nvim), lx=None, git=None, nvim_pilot=None),
        )

    passed = run_test(config("ok"), suite="smoke")
    assert passed.exit_code == EXIT_OK
    assert passed.data is not None
    assert passed.data["schema"] == "nvim-forge.smoke/v1"
    assert passed.data["marker_seen"] is True
    empty = run_test(config("empty"), suite="smoke")
    assert empty.exit_code == EXIT_TEST
    assert any(d.code == "smoke_marker_missing" for d in empty.diagnostics)
    failed = run_test(config("fail"), suite="smoke")
    assert failed.exit_code == EXIT_TEST
    assert any(d.code == "smoke_failed" for d in failed.diagnostics)
    morph = run_test(config("morph"), suite="smoke")
    assert morph.exit_code == EXIT_ENVIRONMENT
    assert any("morph.nvim" in d.message for d in morph.diagnostics)


def test_mcp_static_resources_list_visible_entries_without_claiming_complete(
    tmp_path: Path,
) -> None:
    skills = tmp_path / "skills"
    for name in EXPECTED_SKILLS:
        directory = skills / name
        (directory / "references").mkdir(parents=True)
        (directory / "SKILL.md").write_text(
            "# skill\n\nSee `references/guide.md`.\n", encoding="utf-8"
        )
    extra = skills / EXPECTED_SKILLS[0] / "references" / "extra.md"
    extra.write_text("extra\n", encoding="utf-8")
    viewed = NvimPilotAdapter.static_check_skills_dir(skills)
    assert viewed["complete"] is False
    assert set(viewed["visible_skills"]) == set(EXPECTED_SKILLS)
    assert viewed["core_skills_missing"] == []
    assert "limitations" in viewed
    # Markdown-referenced resource paths are not inferred or reported by static
    # checks; nvim-pilot's install preview is the source of managed files.
    assert "missing_resources" not in viewed
    assert "cannot confirm managed files" in viewed["limitations"]


def _git(cwd: Path, git: str, *args: str) -> str:
    result = CommandRunner().run(
        [git, *args], cwd=cwd, env=minimal_env(dict(os.environ)), timeout=30
    )
    assert result.ok, result.stderr
    return result.stdout.strip()


def _tagged_repo(tmp_path: Path) -> tuple[Path, str, str]:
    git = shutil.which("git")
    if not git:
        pytest.skip("git executable not available")
    project = _minimal_project(tmp_path)
    lux_path = project / "lux.toml"
    lux_path.write_text(
        lux_path.read_text(encoding="utf-8").replace("OWNER", "acme"), encoding="utf-8"
    )
    (project / "lux.lock").write_text('{"version": "2.0.0"}\n', encoding="utf-8")
    (project / "README.md").write_text("# demo\n", encoding="utf-8")
    (project / ".gitignore").write_text("dist/\n", encoding="utf-8")
    _git(project, git, "init", "-q")
    _git(project, git, "add", "-A")
    _git(
        project,
        git,
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.invalid",
        "commit",
        "-qm",
        "snapshot",
    )
    _git(
        project,
        git,
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.invalid",
        "tag",
        "-a",
        "v0.1.0",
        "-m",
        "annotated",
    )
    commit = _git(project, git, "rev-parse", "HEAD")
    return project, git, commit


def test_release_source_snapshot_tag_move_symlink_and_determinism(tmp_path: Path) -> None:
    project, git, commit = _tagged_repo(tmp_path)
    env = minimal_env(dict(os.environ))
    source = resolve_release_source(env, git, project, "0.1.0")
    assert source.tag == "v0.1.0"
    assert source.commit == commit
    assert "lua/demo/init.lua" in source.files
    archive1 = build_commit_source_archive(source, epoch=1704067200)
    archive2 = build_commit_source_archive(source, epoch=1704067200)
    assert archive1 == archive2
    ignored = project / "lua" / "demo" / "extra.lua"
    ignored.write_text("return {}\n", encoding="utf-8")
    # Untracked file is ignored by the commit snapshot, while the dirty worktree
    # is rejected by strict source resolution.
    assert "lua/demo/extra.lua" not in source.files
    with pytest.raises(ReleaseSourceError) as excinfo:
        resolve_release_source(env, git, project, "0.1.0")
    assert excinfo.value.code == "release_worktree_dirty"
    ignored.unlink()
    _git(
        project,
        git,
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.invalid",
        "tag",
        "-f",
        "v0.1.0",
        "HEAD",
    )
    (project / "note.txt").write_text("new\n", encoding="utf-8")
    _git(project, git, "add", "-A")
    _git(
        project,
        git,
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.invalid",
        "commit",
        "-qm",
        "second",
    )
    _git(
        project,
        git,
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.invalid",
        "tag",
        "-f",
        "v0.1.0",
        "HEAD",
    )
    with pytest.raises(ReleaseSourceError) as excinfo2:
        revalidate_release_source(env, git, project, source, "0.1.0")
    assert excinfo2.value.code == "release_source_changed"

    symlink_target = tmp_path / "outside.lua"
    symlink_target.write_text("return {}\n", encoding="utf-8")
    (project / "link.lua").symlink_to(symlink_target)
    _git(project, git, "add", "-A")
    _git(
        project,
        git,
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.invalid",
        "commit",
        "-qm",
        "symlink",
    )
    _git(
        project,
        git,
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.invalid",
        "tag",
        "-f",
        "v0.1.0",
        "HEAD",
    )
    with pytest.raises(ReleaseSourceError) as excinfo3:
        resolve_release_source(env, git, project, "0.1.0")
    assert excinfo3.value.code == "release_source_symlink"


def test_publish_readiness_requires_strict_manifest_and_rechecks_tag_and_lock(
    tmp_path: Path,
) -> None:
    project, git, commit = _tagged_repo(tmp_path)
    lock_sha = hashlib.sha256((project / "lux.lock").read_bytes()).hexdigest()
    dist = project / "dist"
    dist.mkdir()
    rockspec = b'rockspec_format = "3.1"\n'
    archive = b"archive-bytes"
    (dist / "demo-0.1.0-1.rockspec").write_bytes(rockspec)
    (dist / "demo-0.1.0.tar.gz").write_bytes(archive)
    artifacts = [
        {
            "name": "demo-0.1.0-1.rockspec",
            "version": "0.1.0",
            "sha256": hashlib.sha256(rockspec).hexdigest(),
            "size": len(rockspec),
            "purpose": "luarocks-rockspec",
            "path": "dist/demo-0.1.0-1.rockspec",
            "publishable": True,
        },
        {
            "name": "demo-0.1.0.tar.gz",
            "version": "0.1.0",
            "sha256": hashlib.sha256(archive).hexdigest(),
            "size": len(archive),
            "purpose": "source-archive",
            "path": "dist/demo-0.1.0.tar.gz",
            "publishable": True,
        },
    ]
    stages = [
        {"name": name, "status": "passed"}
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
    ]
    verification: dict[str, Any] = {
        "source": "git",
        "manager": "all",
        "commit": commit,
        "status": "passed",
        "managers": [
            {
                "manager": name,
                "status": "passed",
                "source": "git",
                "commit": commit,
                "manager_version": "1.0.0",
                "stages": stages,
                "cleanup": {"status": "passed"},
            }
            for name in ("lazy", "vim-plug")
        ],
    }
    manifest: dict[str, Any] = {
        "schema_version": "nvim-forge-artifacts/v1",
        "package": "demo",
        "version": "0.1.0",
        "artifacts": artifacts,
        "luarocks_publishable": True,
        "restrictions": [],
        "source_mode": "git",
        "source_tag": "v0.1.0",
        "source_commit": commit,
        "strict_release": True,
        "lock": {"path": "lux.lock", "sha256": lock_sha, "unchanged": True},
        "verification": verification,
        "stages": {
            name: "passed"
            for name in ("validate", "sync", "check", "smoke", "tests", "rockspec", "verify")
        },
    }
    (dist / "manifest.json").write_text(json.dumps(manifest), encoding="utf-8")
    env = minimal_env(dict(os.environ))
    config = AppConfig(
        cwd=project,
        env=env,
        tools=ToolPaths(nvim=None, lx=None, git=git, nvim_pilot=None),
    )
    ready = run_publish(config)
    assert ready.exit_code == EXIT_OK
    assert ready.data is not None
    assert ready.data["ready"] is True
    assert ready.data["blocking_reasons"] == []

    other_commit = _git(
        project,
        git,
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.invalid",
        "commit-tree",
        "HEAD^{tree}",
        "-p",
        "HEAD",
        "-m",
        "other commit",
    )
    _git(project, git, "tag", "-f", "v0.1.0", other_commit)
    moved = run_publish(config)
    assert moved.exit_code == EXIT_OK
    assert moved.data is not None
    assert moved.data["ready"] is False
    assert any("release tag v0.1.0" in reason for reason in moved.data["blocking_reasons"])
    _git(
        project,
        git,
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.invalid",
        "tag",
        "-f",
        "v0.1.0",
        "HEAD",
    )
    (project / "lux.lock").write_text('{"version": "2.0.0", "changed": true}\n', encoding="utf-8")
    drift = run_publish(config)
    assert drift.data is not None
    assert drift.data["ready"] is False
    assert any("lux.lock sha256 mismatch" in reason for reason in drift.data["blocking_reasons"])

    (project / "lux.lock").write_text((project / "lux.lock").read_text(encoding="utf-8"))
    (dist / "demo-0.1.0.tar.gz").write_bytes(b"tampered")
    tampered = run_publish(config)
    assert tampered.exit_code != EXIT_OK
    assert any(d.code == "artifacts_invalid" for d in tampered.diagnostics)


def test_strict_release_build_uses_snapshot_and_records_evidence(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    git = shutil.which("git")
    if not git:
        pytest.skip("git executable not available")
    project = tmp_path / "demo.nvim"
    project.mkdir()
    names = normalize_names("demo.nvim")
    rendered = render_project(load_template("basic"), names)
    for item in rendered.files:
        dest = project / item.path
        dest.parent.mkdir(parents=True, exist_ok=True)
        dest.write_text(item.content, encoding="utf-8")
    (project / "lux.lock").write_text('{"version": "2.0.0"}\n', encoding="utf-8")
    _git(project, git, "init", "-q")
    _git(project, git, "add", "-A")
    _git(
        project,
        git,
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.invalid",
        "commit",
        "-qm",
        "snapshot",
    )
    _git(
        project,
        git,
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.invalid",
        "tag",
        "-a",
        "v0.1.0",
        "-m",
        "annotated",
    )
    commit = _git(project, git, "rev-parse", "HEAD")
    lock_before = (project / "lux.lock").read_bytes()

    def fake_sync(config: AppConfig, **kwargs: Any) -> Result[dict[str, Any]]:
        return Result(data={"lua_version": "5.1"}, message="sync ok")

    def fake_check(config: AppConfig) -> Result[dict[str, Any]]:
        return Result(data={"counts": {"passed": 1, "failed": 0, "skipped": 0}}, message="ok")

    def fake_test(
        config: AppConfig, *, suite: str = "all", **kwargs: Any
    ) -> Result[dict[str, Any]]:
        if suite == "smoke":
            return Result(
                data={"schema": "nvim-forge.smoke/v1", "state": "passed"},
                message="smoke ok",
            )
        return Result(
            data={"counts": {"passed": 11, "failed": 0, "skipped": 0, "total": 11}},
            message="tests ok",
        )

    def fake_verify(config: AppConfig, **kwargs: Any) -> Result[dict[str, Any]]:
        stages = [
            {"name": name, "status": "passed"}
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
        ]
        return Result(
            data={
                "status": "passed",
                "source": "git",
                "manager": "all",
                "commit": commit,
                "managers": [
                    {
                        "manager": name,
                        "status": "passed",
                        "source": "git",
                        "commit": commit,
                        "manager_version": "1.0.0",
                        "stages": stages,
                        "cleanup": {"status": "passed"},
                    }
                    for name in ("lazy", "vim-plug")
                ],
            },
            message="verify ok",
        )

    def fake_generate(self: Any) -> bytes:
        self.tag = self.release_source.tag
        self.commit_sha = self.release_source.commit
        self.stage("source_tag", "passed", tag=self.tag, commit=self.commit_sha)
        self.stage("rockspec", "passed", file="demo-0.1.0-1.rockspec")
        return (
            b'rockspec_format = "3.1"\npackage = "demo"\nversion = "0.1.0-1"\n'
            b'source = { url = "https://example.invalid/tags/v0.1.0.tar.gz", tag = "v0.1.0" }\n'
            b'build = { type = "builtin", modules = { demo = "lua/demo/init.lua" } }\n'
            b"dependencies = {}\n"
        )

    monkeypatch.setattr(build_mod, "sync_project", fake_sync)
    monkeypatch.setattr(build_mod, "run_check", fake_check)
    monkeypatch.setattr(build_mod, "run_test", fake_test)
    monkeypatch.setattr(build_mod, "run_verify", fake_verify)
    monkeypatch.setattr(build_mod._BuildRun, "generate_rockspec", fake_generate)
    env = minimal_env(dict(os.environ))
    config = AppConfig(
        cwd=project,
        env=env,
        tools=ToolPaths(nvim=shutil.which("nvim"), lx=None, git=git, nvim_pilot=None),
    )
    result = build_mod.run_build(config, release=True)
    assert result.exit_code == EXIT_OK, result.message
    assert result.data is not None
    stages = {stage["name"]: stage["status"] for stage in result.data["stages"]}
    assert {"validate", "sync", "check", "smoke", "tests", "source_tag", "rockspec"} <= set(stages)
    assert stages["source_tag"] == "passed"
    assert stages["verify"] == "passed"
    manifest = json.loads((project / "dist" / "manifest.json").read_text(encoding="utf-8"))
    assert manifest["strict_release"] is True
    assert manifest["source_mode"] == "git"
    assert manifest["source_tag"] == "v0.1.0"
    assert manifest["source_commit"] == commit
    assert manifest["verification"]["status"] == "passed"
    assert {item["manager"] for item in manifest["verification"]["managers"]} == {
        "lazy",
        "vim-plug",
    }
    assert (project / "lux.lock").read_bytes() == lock_before
    assert not (project / "demo-0.1.0-1.rockspec").exists()


# --- U4: skill routing, install preview verification and rollback ---


def _fake_scaffold_tools(
    tmp_path: Path, state: dict[str, Any]
) -> tuple[dict[str, Path], AppConfig]:
    bindir = tmp_path / "bin"
    bindir.mkdir(parents=True, exist_ok=True)
    state_path = bindir / "pilot-state.json"
    state_path.write_text(json.dumps(state), encoding="utf-8")
    nvim = _write_exec(
        bindir / "nvim",
        """
import json, sys
joined = " ".join(sys.argv[1:])
if "--version" in sys.argv:
    print("NVIM v0.11.0")
    sys.exit(0)
if "vim.json.encode(info)" in joined:
    print(json.dumps({"version": {"major": 0, "minor": 11, "patch": 0,
        "prerelease": "", "build": ""},
        "jit": "LuaJIT 2.1.1700000000", "lua_version": "Lua 5.1", "api_level": 13,
        "has_uv": True, "has_0_10": True, "has_0_9": True,
        "has_unix": True, "has_win32": False, "cpath": "./?.so"}))
    sys.exit(0)
if "nvim-forge.isolated/v1" in joined:
    print("nvim-forge.isolated/v1")
    sys.exit(0)
if "loadfile(f)" in joined:
    print("OK")
    sys.exit(0)
sys.exit(0)
""",
    )
    pilot = _write_exec(
        bindir / "nvim-pilot",
        f"""
import json, os, pathlib, sys
state_path = pathlib.Path({str(state_path)!r})
state = json.loads(state_path.read_text(encoding="utf-8"))
marker = state.get("call_marker")
if marker:
    with open(marker, "a", encoding="utf-8") as handle:
        handle.write(" ".join(sys.argv[1:]) + "\\n")
args = sys.argv[1:]
if "--version" in args:
    print("nvim-pilot 0.8.0 (sha:test)")
    sys.exit(0)

def available_skills():
    skills = dict(state.get("skills", {{}}))
    for name in state.get("omit_from_list", []):
        skills.pop(name, None)
    for extra in state.get("list_extra", []):
        skills[extra["name"]] = extra.get("files", {{}})
    return skills

if args[:2] == ["skills", "list"]:
    if "list_raw" in state:
        sys.stdout.write(state["list_raw"])
        sys.exit(int(state.get("list_exit", 0)))
    if state.get("list_error"):
        sys.stderr.write("unknown subcommand: skills\\n")
        sys.exit(1)
    for name in available_skills():
        print(f"{{name}}\\t{{state.get('descriptions', {{}}).get(name, name + ' purpose')}}")
    sys.exit(0)

if args[:2] == ["skills", "install"]:
    rest = args[2:]
    dry_run = "--dry-run" in rest
    if "--dir" not in rest:
        sys.stderr.write("missing --dir\\n")
        sys.exit(2)
    directory = rest[rest.index("--dir") + 1]
    if dry_run and state.get("preview_garbage"):
        print("this is not parseable output")
        sys.exit(0)
    if dry_run and state.get("preview_empty"):
        sys.exit(0)
    skills = dict(state.get("skills", {{}}))
    for name in state.get("omit_from_install", []):
        skills.pop(name, None)
    entries = []
    if state.get("path_escape"):
        entries.append((pathlib.Path(state["path_escape"]), "escaped\\n"))
    else:
        for name in sorted(skills):
            files = skills[name]
            for rel in sorted(files):
                entries.append((pathlib.Path(directory) / name / rel, files[rel]))
    lines = []
    conflicts = []
    for path, content in entries:
        rel = None
        try:
            rel = str(path.relative_to(directory)).replace(os.sep, "/")
        except ValueError:
            rel = str(path)
        if path.exists():
            if state.get("dry_run_skip_without_comparing") and dry_run:
                lines.append(("skip", str(path)))
            elif path.is_file() and path.read_text(encoding="utf-8") == content:
                lines.append(("skip", str(path)))
            else:
                conflicts.append((str(path), rel))
                lines.append(("conflict", str(path)))
        else:
            lines.append(("create", str(path)))
    if conflicts:
        print(f"skills directory: {{directory}}")
        for token, path in lines:
            print(f"{{token:<9}} {{path}}")
        print("summary: 0 create, 0 replace, 0 skip, %d conflict" % len(conflicts))
        sys.stderr.write("conflicting files\\n")
        sys.exit(1)
    fail_suffix = state.get("install_fail_dir_suffix")
    if not dry_run and fail_suffix and directory.endswith(fail_suffix):
        print(f"skills directory: {{directory}}")
        written = 0
        for token, path in lines:
            if token != "create":
                continue
            if written >= int(state.get("install_fail_after", 1)):
                break
            target = pathlib.Path(path)
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_text("partial\\n", encoding="utf-8")
            print(f"create    {{path}}")
            written += 1
        sys.stderr.write("simulated mid-install failure\\n")
        sys.exit(1)
    if not dry_run:
        for token, path in lines:
            if token != "create":
                continue
            target = pathlib.Path(path)
            rel = target.relative_to(pathlib.Path(directory)).as_posix()
            if rel in state.get("skip_write", []):
                continue
            target.parent.mkdir(parents=True, exist_ok=True)
            content = state.get("files_content", {{}}).get(rel, "installed\\n")
            if (
                state.get("differ_dir_suffix")
                and directory.endswith(state["differ_dir_suffix"])
                and rel == state.get("differ_file")
            ):
                content = "different copy\\n"
            target.write_text(content, encoding="utf-8")
        concurrent = state.get("concurrent")
        if concurrent and directory.endswith(concurrent.get("dir_suffix", "")):
            target = pathlib.Path(directory) / concurrent["file"]
            if target.is_file():
                target.write_text(concurrent["content"], encoding="utf-8")
    print(f"skills directory: {{directory}}")
    for token, path in lines:
        if token == "create" and not dry_run and str(path) not in [
            str(pathlib.Path(directory) / name / rel)
            for name in state.get("omit_from_install", [])
            for rel in []
        ]:
            pass
        print(f"{{token:<9}} {{path}}")
    print(
        "summary: %d create, 0 replace, %d skip, 0 conflict"
        % (
            sum(1 for token, _ in lines if token == "create"),
            sum(1 for token, _ in lines if token == "skip"),
        )
    )
    sys.exit(0)

sys.stderr.write("unsupported arguments\\n")
sys.exit(2)
""",
    )
    lx = _write_exec(
        bindir / "lx",
        """
import sys
if "--version" in sys.argv:
    print("lux-cli 0.55.10")
else:
    print("ok")
""",
    )
    env = minimal_env(dict(os.environ))
    env["PATH"] = str(bindir)
    env["HOME"] = str(tmp_path / "home")
    config = AppConfig(
        cwd=tmp_path,
        env=env,
        tools=ToolPaths(nvim=str(nvim), lx=str(lx), git=None, nvim_pilot=str(pilot)),
    )
    return {"nvim": nvim, "nvim_pilot": pilot, "lx": lx}, config


def _base_skill_state(
    *, omit_list: tuple[str, ...] = (), omit_install: tuple[str, ...] = ()
) -> dict[str, Any]:
    skills: dict[str, dict[str, str]] = {}
    for name in EXPECTED_SKILLS:
        skills[name] = {
            "SKILL.md": f"# {name}\n",
            "references/guide.md": f"guide for {name}\n",
        }
    return {
        "skills": skills,
        "omit_from_list": list(omit_list),
        "omit_from_install": list(omit_install),
        "files_content": {
            f"{name}/{rel}": content
            for name, files in skills.items()
            for rel, content in files.items()
        },
    }


def _minimal_no_mcp_project(tmp_path: Path, name: str = "demo.nvim") -> Path:
    tool_root = tmp_path / "_no_mcp_tools"
    tool_root.mkdir(exist_ok=True)
    _, tool_config = _fake_scaffold_tools(tool_root, _base_skill_state())
    config = AppConfig(cwd=tmp_path, env=tool_config.env, tools=tool_config.tools)
    result = run_new(config, name=name, path=tmp_path, no_mcp=True)
    assert result.ok, result.message
    return tmp_path / name


def _tree_digest(root: Path) -> dict[str, str]:
    return {
        path.relative_to(root).as_posix(): hashlib.sha256(path.read_bytes()).hexdigest()
        for path in sorted(root.rglob("*"))
        if path.is_file() or path.is_symlink()
    }


def test_scaffold_tolerates_unknown_skill_description_change_and_reorder(
    tmp_path: Path,
) -> None:
    state = _base_skill_state()
    state["skills"]["nvim-future"] = {"SKILL.md": "# nvim-future\n"}
    state["files_content"]["nvim-future/SKILL.md"] = "# nvim-future\n"
    state["descriptions"] = {name: "changed description " + name for name in state["skills"]}
    _, config = _fake_scaffold_tools(tmp_path, state)
    created = run_new(config, name="unknown-skill.nvim", path=tmp_path)
    assert created.ok, created.message
    project = tmp_path / "unknown-skill.nvim"
    for rel in (".agents/skills", ".claude/skills"):
        assert (project / rel / "nvim-future" / "SKILL.md").is_file()
        assert (project / rel / "nvim-pilot" / "references" / "guide.md").is_file()
    assert {
        (project / ".agents/skills" / rel).read_text(encoding="utf-8")
        for rel in ("nvim-pilot/SKILL.md", "nvim-future/SKILL.md")
    } == {"# nvim-pilot\n", "# nvim-future\n"}
    before = _tree_digest(project)
    again = run_init(config, path=project)
    assert again.ok, again.message
    assert _tree_digest(project) == before


def test_scaffold_warns_missing_optional_skill_and_doctor_keeps_command_available(
    tmp_path: Path,
) -> None:
    state = _base_skill_state(omit_list=("nvim-performance",), omit_install=("nvim-performance",))
    _tools, config = _fake_scaffold_tools(tmp_path, state)
    created = run_new(config, name="no-perf.nvim", path=tmp_path)
    assert created.ok, created.message
    assert any(
        d.code == "optional_skill_missing" and "nvim-performance" in d.message
        for d in created.diagnostics
    )
    existing = _minimal_no_mcp_project(tmp_path, "no-perf-old.nvim")
    initialized = run_init(config, path=existing)
    assert initialized.ok, initialized.message
    assert any(
        d.code == "optional_skill_missing" and "nvim-performance" in d.message
        for d in initialized.diagnostics
    )
    doctor = run_doctor(config)
    assert doctor.ok, doctor.message
    assert doctor.data is not None
    info = doctor.data["nvim_pilot"]
    assert info["status"] == "ok"
    assert info["skills_subcommand"] is True
    assert info["skills_list_ok"] is True
    assert "nvim-performance" in info["optional_skills_missing"]
    assert any(d.code == "nvim_pilot_optional_skills_missing" for d in doctor.diagnostics)
    assert not any(d.code == "nvim_pilot_incompatible" for d in doctor.diagnostics)


@pytest.mark.parametrize("core_skill", CORE_SKILLS)
def test_scaffold_blocks_missing_core_skill_before_writing_and_no_mcp_skips_pilot(
    tmp_path: Path, core_skill: str
) -> None:
    state = _base_skill_state(omit_list=(core_skill,), omit_install=(core_skill,))
    _, config = _fake_scaffold_tools(tmp_path, state)
    with pytest.raises(EnvironmentProblemError) as excinfo:
        run_new(config, name=f"missing-{core_skill}.nvim", path=tmp_path)
    assert excinfo.value.code == "nvim_pilot_core_skills_missing"
    assert core_skill in excinfo.value.message
    assert "--no-mcp" in (excinfo.value.hint or "")
    assert not (tmp_path / f"missing-{core_skill}.nvim").exists()

    project = tmp_path / "existing.nvim"
    project.mkdir()
    (project / "AGENTS.md").write_text("# custom\n", encoding="utf-8")
    before = _tree_digest(project)
    with pytest.raises(EnvironmentProblemError) as init_exc:
        run_init(config, path=project)
    assert init_exc.value.code == "nvim_pilot_core_skills_missing"
    assert "AGENTS.md" in init_exc.value.message or core_skill in init_exc.value.message
    assert _tree_digest(project) == before

    marker = tmp_path / f"pilot-called-{core_skill}"
    no_mcp_state = _base_skill_state()
    no_mcp_state["call_marker"] = str(marker)
    _, no_mcp_config = _fake_scaffold_tools(tmp_path / core_skill, no_mcp_state)
    skipped = run_new(no_mcp_config, name="skip-pilot.nvim", path=tmp_path, no_mcp=True)
    assert skipped.ok, skipped.message
    assert not marker.exists()
    init_skipped = run_init(no_mcp_config, path=tmp_path / "skip-pilot.nvim", no_mcp=True)
    assert init_skipped.ok, init_skipped.message
    assert not marker.exists()


@pytest.mark.parametrize(
    ("state_update", "expected_code"),
    [
        ({"preview_garbage": True}, "skill_preview_failed"),
        ({"omit_from_install": ["nvim-performance"]}, "skill_install_incomplete"),
        ({"skip_write": ["nvim-pilot/references/guide.md"]}, "skill_install_incomplete"),
        (
            {
                "dry_run_skip_without_comparing": True,
                "differ_dir_suffix": ".claude/skills",
                "differ_file": "nvim-pilot/SKILL.md",
            },
            "skill_install_incomplete",
        ),
    ],
)
def test_scaffold_rejects_unconfirmable_or_incomplete_skill_install(
    tmp_path: Path, state_update: dict[str, Any], expected_code: str
) -> None:
    state = _base_skill_state()
    state.update(state_update)
    _, config = _fake_scaffold_tools(tmp_path, state)
    with pytest.raises(EnvironmentProblemError) as excinfo:
        run_new(config, name="bad-skills.nvim", path=tmp_path)
    assert excinfo.value.code == expected_code
    assert not (tmp_path / "bad-skills.nvim").exists()

    project_tmp = tmp_path / "init-case"
    project_tmp.mkdir()
    # Build a no-MCP project with healthy tools, then run failing init with bad state.
    healthy_state = _base_skill_state()
    healthy_tools, healthy_config = _fake_scaffold_tools(project_tmp, healthy_state)
    _ = healthy_tools
    created = run_new(healthy_config, name="existing.nvim", path=project_tmp, no_mcp=True)
    assert created.ok, created.message
    project = project_tmp / "existing.nvim"
    before = _tree_digest(project)
    with pytest.raises(EnvironmentProblemError) as init_exc:
        run_init(config, path=project)
    assert init_exc.value.code in {expected_code, "skill_inspect_failed"}
    assert _tree_digest(project) == before


def test_scaffold_conflict_preserves_old_file_while_new_project_uses_new_content(
    tmp_path: Path,
) -> None:
    state = _base_skill_state()
    _, config = _fake_scaffold_tools(tmp_path, state)
    project = _minimal_no_mcp_project(tmp_path, "conflict.nvim")
    old_file = project / ".agents/skills/nvim-pilot/SKILL.md"
    old_file.parent.mkdir(parents=True)
    old_file.write_text("# old upstream\n", encoding="utf-8")
    before = _tree_digest(project)
    with pytest.raises(ScaffoldConflictError) as excinfo:
        run_init(config, path=project)
    assert excinfo.value.code == "scaffold_conflict"
    conflicts = excinfo.value.details["conflicts"]
    assert any(
        item["kind"] == "skill_conflict" and item["path"].endswith("nvim-pilot/SKILL.md")
        for item in conflicts
    )
    assert old_file.read_text(encoding="utf-8") == "# old upstream\n"
    assert _tree_digest(project) == before

    fresh = run_new(config, name="fresh.nvim", path=tmp_path)
    assert fresh.ok, fresh.message
    assert (tmp_path / "fresh.nvim/.agents/skills/nvim-pilot/SKILL.md").read_text(
        encoding="utf-8"
    ) == "# nvim-pilot\n"


def test_init_rolls_back_second_skill_dir_failure_and_keeps_existing_and_third_party(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    project = _minimal_no_mcp_project(tmp_path, "rollback.nvim")
    state = _base_skill_state()
    state["install_fail_dir_suffix"] = ".claude/skills"
    state["install_fail_after"] = 2
    _, config = _fake_scaffold_tools(tmp_path, state)
    skills_root = project / ".agents/skills"
    original_finish = _Transaction.finish_skill_dir

    def finish_with_concurrent_edit(self: _Transaction, directory: Path) -> None:
        original_finish(self, directory)
        if directory == skills_root:
            target = directory / "nvim-debug/SKILL.md"
            target.write_text("concurrent edit\n", encoding="utf-8")

    monkeypatch.setattr(_Transaction, "finish_skill_dir", finish_with_concurrent_edit)
    (skills_root / "nvim-pilot").mkdir(parents=True)
    existing = skills_root / "nvim-pilot/SKILL.md"
    existing.write_text("# nvim-pilot\n", encoding="utf-8")
    third_party = skills_root / "third-party/SKILL.md"
    third_party.parent.mkdir(parents=True)
    third_party.write_text("# third party\n", encoding="utf-8")
    empty_keep = skills_root / "keep-empty"
    empty_keep.mkdir()
    before_non_skill = {
        rel: digest
        for rel, digest in _tree_digest(project).items()
        if not rel.startswith(".agents/skills/")
    }
    with pytest.raises(EnvironmentProblemError) as excinfo:
        run_init(config, path=project)
    assert excinfo.value.code == "skill_install_failed"
    assert existing.read_text(encoding="utf-8") == "# nvim-pilot\n"
    assert third_party.read_text(encoding="utf-8") == "# third party\n"
    assert empty_keep.is_dir()
    # Concurrent user edit to a newly installed file is kept, never deleted.
    concurrent = skills_root / "nvim-debug/SKILL.md"
    assert concurrent.read_text(encoding="utf-8") == "concurrent edit\n"
    # Other newly created managed files and directories are rolled back.
    assert not (skills_root / "nvim-plugin-dev").exists()
    assert not (skills_root / "nvim-context").exists()
    assert not (project / ".claude").exists()
    after_non_skill = {
        rel: digest
        for rel, digest in _tree_digest(project).items()
        if not rel.startswith(".agents/skills/")
    }
    assert after_non_skill == before_non_skill


def test_scaffold_rejects_out_of_bounds_and_symlink_skill_paths(tmp_path: Path) -> None:
    outside = tmp_path / "outside-target"
    outside.mkdir()
    project = _minimal_no_mcp_project(tmp_path, "symlink.nvim")
    state = _base_skill_state()
    state["path_escape"] = str(outside / "escaped.md")
    _, config = _fake_scaffold_tools(tmp_path, state)
    with pytest.raises(EnvironmentProblemError) as excinfo:
        run_new(config, name="escape.nvim", path=tmp_path)
    assert excinfo.value.code == "skill_preview_failed"
    assert not (outside / "escaped.md").exists()
    assert not (tmp_path / "escape.nvim").exists()
    link = project / ".agents/skills/nvim-pilot"
    link.parent.mkdir(parents=True)
    link.symlink_to(outside, target_is_directory=True)
    before = _tree_digest_excluding_symlink(project)
    with pytest.raises((EnvironmentProblemError, ScaffoldConflictError)):
        run_init(config, path=project)
    assert link.is_symlink()
    assert list(outside.iterdir()) == []
    assert _tree_digest_excluding_symlink(project) == before


def _tree_digest_excluding_symlink(root: Path) -> dict[str, str]:
    result: dict[str, str] = {}
    for path in sorted(root.rglob("*")):
        if path.is_symlink():
            result[path.relative_to(root).as_posix()] = "symlink:" + os.readlink(path)
        elif path.is_file():
            result[path.relative_to(root).as_posix()] = hashlib.sha256(
                path.read_bytes()
            ).hexdigest()
    return result
