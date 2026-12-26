from __future__ import annotations

import os
from pathlib import Path

import pytest

from nvim_forge.errors import PathSafetyError, ProjectExistsError
from nvim_forge.paths import (
    ensure_within_root,
    resolve_target_directory,
    safe_join,
    temporary_directory,
    validate_project_name,
    validate_relative_path,
)


@pytest.mark.parametrize(
    "name",
    ["awesome.nvim", "plugin_1", "My-Plugin", "插件测试", "a.b.c", "x"],
)
def test_validate_project_name_accepts(name: str) -> None:
    assert validate_project_name(name) == name


@pytest.mark.parametrize(
    "name",
    [
        "",
        ".",
        "..",
        "../evil",
        "a/b",
        "a\\b",
        "foo\nbar",
        "CON",
        "con.nvim",
        "NUL",
        "COM1",
        "lpt9",
        "trail.",
        "trail ",
        " leading",
        ".hidden",
        "bad:name",
        "bad?name",
        "bad*name",
        "semi;name",
        "$(rm -rf /)",
        "a" * 101,
    ],
)
def test_validate_project_name_rejects(name: str) -> None:
    with pytest.raises(PathSafetyError):
        validate_project_name(name)


def test_resolve_target_directory_creates_child_of_existing_parent(tmp_path: Path) -> None:
    target = resolve_target_directory(tmp_path, "demo.nvim")
    assert target == tmp_path.resolve() / "demo.nvim"
    assert not target.exists()


def test_resolve_target_directory_rejects_existing(tmp_path: Path) -> None:
    (tmp_path / "demo.nvim").mkdir()
    with pytest.raises(ProjectExistsError):
        resolve_target_directory(tmp_path, "demo.nvim")


def test_resolve_target_directory_rejects_existing_symlink(tmp_path: Path) -> None:
    link = tmp_path / "link.nvim"
    try:
        link.symlink_to(tmp_path / "missing-target")
    except OSError:
        pytest.skip("symlinks unavailable on this platform")
    with pytest.raises(ProjectExistsError):
        resolve_target_directory(tmp_path, "link.nvim")


def test_resolve_target_directory_rejects_traversal(tmp_path: Path) -> None:
    with pytest.raises(PathSafetyError):
        resolve_target_directory(tmp_path, "../outside")


def test_resolve_target_directory_requires_parent(tmp_path: Path) -> None:
    with pytest.raises(PathSafetyError):
        resolve_target_directory(tmp_path / "missing", "demo")


@pytest.mark.parametrize(
    "relative",
    [
        "",
        "/abs/path",
        "~/home",
        "../escape",
        "a/../../escape",
        "a//b",
        "./a",
        "CON",
        "dir/NUL.txt",
        "dir/trailing.",
        "dir/trailing ",
        "dir/bad:char",
        "dir/with\\backslash",
    ],
)
def test_validate_relative_path_rejects(relative: str) -> None:
    with pytest.raises(PathSafetyError):
        validate_relative_path(relative)


def test_validate_relative_path_accepts_nested_and_unicode() -> None:
    assert validate_relative_path("lua/插件/init.lua") == Path("lua", "插件", "init.lua")
    assert validate_relative_path("docs/a-b_c.md") == Path("docs", "a-b_c.md")


def test_safe_join_rejects_symlink_escape(tmp_path: Path) -> None:
    outside = tmp_path / "outside"
    outside.mkdir()
    root = tmp_path / "root"
    root.mkdir()
    link = root / "lua"
    try:
        link.symlink_to(outside, target_is_directory=True)
    except OSError:
        pytest.skip("symlinks unavailable on this platform")
    with pytest.raises(PathSafetyError):
        safe_join(root, "lua/evil.lua")


def test_safe_join_accepts_normal_nested(tmp_path: Path) -> None:
    joined = safe_join(tmp_path, "lua/demo/init.lua")
    assert joined == tmp_path.resolve() / "lua" / "demo" / "init.lua"


def test_ensure_within_root_rejects_escape(tmp_path: Path) -> None:
    root = tmp_path / "root"
    root.mkdir()
    with pytest.raises(PathSafetyError):
        ensure_within_root(root, tmp_path / "other")
    assert ensure_within_root(root, root / "a" / "b") == (root / "a" / "b").resolve()


def test_temporary_directory_cleans_up() -> None:
    with temporary_directory(prefix="nvim-forge-test-") as temp:
        probe = temp / "file.txt"
        probe.write_text("data", encoding="utf-8")
        assert probe.exists()
        saved = temp
    assert not saved.exists()


def test_temporary_directory_can_be_kept() -> None:
    with temporary_directory(prefix="nvim-forge-keep-", keep=True) as temp:
        probe = temp / "file.txt"
        probe.write_text("data", encoding="utf-8")
        saved = temp
    try:
        assert saved.exists()
    finally:
        import shutil

        shutil.rmtree(saved, ignore_errors=True)


def test_safe_join_uses_os_sep_independently(tmp_path: Path) -> None:
    joined = safe_join(tmp_path, "a/b.txt")
    assert os.sep in str(joined)
