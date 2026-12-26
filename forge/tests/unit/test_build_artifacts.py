from __future__ import annotations

import os
import shutil
from pathlib import Path
from typing import Any

import pytest

from nvim_forge.adapters import CommandRunner, minimal_env
from nvim_forge.config import AppConfig, ToolPaths
from nvim_forge.workflows.build import _BuildRun, _BuildStop


def _run(root: Path, *, force: bool = True, git: str | None = None) -> _BuildRun:
    run = _BuildRun(
        config=AppConfig(cwd=root, env={"PATH": ""}, tools=ToolPaths(git=git)),
        root=root,
        requested_version=None,
        lua_version="5.1",
        run_sync=False,
        run_tests=False,
        run_check=False,
        verify_install=False,
        force=force,
    )
    run.package = "demo"
    run.version = "0.1.0"
    run.rock_version = "0.1.0-1"
    run.publishable = True
    return run


def _snapshot(root: Path) -> dict[str, bytes]:
    return {
        path.name: path.read_bytes()
        for path in sorted(root.iterdir())
        if path.is_file() and not path.is_symlink()
    }


def _seed_dist(root: Path) -> None:
    dist = root / "dist"
    dist.mkdir()
    (dist / "demo-0.1.0-1.rockspec").write_bytes(b"old rockspec\n")
    (dist / "demo-0.1.0.tar.gz").write_bytes(b"old archive\n")
    (dist / "manifest.json").write_text(
        '{"schema_version": "nvim-forge-artifacts/v1", "old": true}\n',
        encoding="utf-8",
    )


@pytest.mark.parametrize("fail_at", [1, 2, 3])
def test_build_write_dist_restores_old_artifacts_on_replace_failure(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, fail_at: int
) -> None:
    _seed_dist(tmp_path)
    before = _snapshot(tmp_path / "dist")
    original_replace = os.replace
    calls = {"count": 0}

    def failing_replace(src: Any, dst: Any) -> None:
        calls["count"] += 1
        if calls["count"] == fail_at:
            raise OSError(f"injected replace failure at {fail_at}")
        original_replace(src, dst)

    monkeypatch.setattr(os, "replace", failing_replace)
    run = _run(tmp_path)
    with pytest.raises(_BuildStop) as excinfo:
        run.write_dist(b"new rockspec\n", b"new archive\n")
    assert excinfo.value.code == "artifact_write_failed"
    assert _snapshot(tmp_path / "dist") == before
    assert not list((tmp_path / "dist").glob(".*.tmp-*"))


def test_build_write_dist_cleans_new_dist_when_first_write_fails(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    original_replace = os.replace

    def failing_replace(_src: Any, _dst: Any) -> None:
        raise OSError("injected failure")

    monkeypatch.setattr(os, "replace", failing_replace)
    run = _run(tmp_path)
    with pytest.raises(_BuildStop):
        run.write_dist(b"rockspec\n", b"archive\n")
    assert not (tmp_path / "dist").exists()
    monkeypatch.setattr(os, "replace", original_replace)


def test_build_write_dist_does_not_follow_predictable_temp_symlink(
    tmp_path: Path,
) -> None:
    dist = tmp_path / "dist"
    dist.mkdir()
    outside = tmp_path / "outside-target"
    outside.write_text("untouched\n", encoding="utf-8")
    predictable = dist / f".demo-0.1.0-1.rockspec.tmp-{os.getpid()}"
    try:
        predictable.symlink_to(outside)
    except OSError:
        pytest.skip("symlinks unavailable on this platform")
    run = _run(tmp_path)
    run.write_dist(b"rockspec\n", b"archive\n")
    assert outside.read_text(encoding="utf-8") == "untouched\n"
    assert (dist / "demo-0.1.0-1.rockspec").read_bytes() == b"rockspec\n"


def _git(cwd: Path, git: str, *args: str) -> str:
    result = CommandRunner().run(
        [git, *args],
        cwd=cwd,
        env=minimal_env(dict(os.environ)),
        timeout=30,
    )
    assert result.ok, result.stderr
    return result.stdout.strip()


def test_build_resolve_tag_rejects_tag_behind_head_and_records_commit(tmp_path: Path) -> None:
    git = shutil.which("git")
    if not git:
        pytest.skip("git executable not available")
    repo = tmp_path / "repo"
    repo.mkdir()
    _git(repo, git, "init", "-q")
    (repo / "file.txt").write_text("one\n", encoding="utf-8")
    _git(repo, git, "add", "-A")
    _git(
        repo,
        git,
        "-c",
        "user.name=Forge Test",
        "-c",
        "user.email=forge@example.invalid",
        "commit",
        "-qm",
        "first",
    )
    _git(repo, git, "tag", "v0.1.0")
    tagged_sha = _git(repo, git, "rev-parse", "HEAD")
    (repo / "file.txt").write_text("two\n", encoding="utf-8")
    _git(repo, git, "add", "-A")
    _git(
        repo,
        git,
        "-c",
        "user.name=Forge Test",
        "-c",
        "user.email=forge@example.invalid",
        "commit",
        "-qm",
        "second",
    )

    run = _run(repo, git=git)
    run.version = "0.1.0"
    with pytest.raises(_BuildStop) as excinfo:
        run._resolve_tag()
    assert excinfo.value.code == "source_tag_mismatch"
    assert any(
        stage["name"] == "source_tag" and stage["status"] == "failed" for stage in run.stages
    )

    _git(repo, git, "checkout", "-q", "v0.1.0")
    run2 = _run(repo, git=git)
    run2.version = "0.1.0"
    run2._resolve_tag()
    assert run2.tag == "v0.1.0"
    assert run2.commit_sha == tagged_sha
    source_stage = next(stage for stage in run2.stages if stage["name"] == "source_tag")
    assert source_stage["commit"] == tagged_sha
