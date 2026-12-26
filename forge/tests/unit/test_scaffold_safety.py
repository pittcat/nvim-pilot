from __future__ import annotations

import sys
from pathlib import Path

import pytest

from nvim_forge.config import AppConfig, ToolPaths
from nvim_forge.errors import EnvironmentProblemError
from nvim_forge.scaffolding.manifest import load_template
from nvim_forge.scaffolding.naming import normalize_names
from nvim_forge.workflows.scaffold import (
    PROJECT_METADATA,
    _detect_template_id,
    _metadata_content,
    _read_project_metadata,
    _require_neovim,
    _Transaction,
)


def _probe_payload(major: int, minor: int, patch: int) -> dict[str, object]:
    return {
        "version": {"major": major, "minor": minor, "patch": patch, "prerelease": "", "build": ""},
        "jit": "LuaJIT 2.1.1700000000",
        "lua_version": "Lua 5.1",
        "api_level": 13,
        "has_uv": True,
        "has_0_10": True,
        "has_0_9": True,
        "has_unix": True,
        "has_win32": False,
        "cpath": "./?.so",
    }


def _fake_nvim(tmp_path: Path, major: int, minor: int, patch: int) -> Path:
    payload = _probe_payload(major, minor, patch)
    script = tmp_path / f"nvim-{major}.{minor}.{patch}"
    script.write_text(
        f"#!{sys.executable}\nimport json, sys\nprint(json.dumps({payload!r}))\n",
        encoding="utf-8",
    )
    script.chmod(0o755)
    return script


def _config(tmp_path: Path, nvim: Path) -> AppConfig:
    return AppConfig(
        cwd=tmp_path,
        env={"PATH": "", "HOME": str(tmp_path / "home")},
        tools=ToolPaths(nvim=str(nvim), lx=None, git=None, nvim_pilot=None),
    )


def test_transaction_write_new_does_not_delete_concurrent_file(tmp_path: Path) -> None:
    path = tmp_path / "AGENTS.md"
    path.write_text("user content\n", encoding="utf-8")
    tx = _Transaction(tmp_path)
    with pytest.raises(FileExistsError):
        tx.write_new(path, "generated\n")
    tx.rollback()
    assert path.read_text(encoding="utf-8") == "user content\n"


def test_transaction_rollback_keeps_replaced_and_modified_files(tmp_path: Path) -> None:
    created = tmp_path / "created.lua"
    tx = _Transaction(tmp_path)
    tx.write_new(created, "ours\n")
    created.write_text("concurrent edit\n", encoding="utf-8")
    replaced = tmp_path / "replaced.lua"
    tx.write_new(replaced, "ours\n")
    replaced.unlink()
    replaced.write_text("replacement\n", encoding="utf-8")
    tx.rollback()
    assert created.read_text(encoding="utf-8") == "concurrent edit\n"
    assert replaced.read_text(encoding="utf-8") == "replacement\n"

    existing = tmp_path / "existing.txt"
    existing.write_text("original\n", encoding="utf-8")
    tx2 = _Transaction(tmp_path)
    tx2.write_replace(existing, "updated\n")
    existing.write_text("user changed again\n", encoding="utf-8")
    tx2.rollback()
    assert existing.read_text(encoding="utf-8") == "user changed again\n"


def test_transaction_rollback_removes_only_installed_skill_files(tmp_path: Path) -> None:
    skills = tmp_path / ".agents" / "skills"
    tx = _Transaction(tmp_path)
    tx.record_skill_dir(
        skills,
        set(),
        False,
        managed_files=("nvim-pilot/SKILL.md", "new-upstream-skill/SKILL.md"),
        before_dirs=set(),
    )
    managed = skills / "nvim-pilot" / "SKILL.md"
    managed.parent.mkdir(parents=True)
    managed.write_text("installed\n", encoding="utf-8")
    new_skill = skills / "new-upstream-skill" / "SKILL.md"
    new_skill.parent.mkdir(parents=True)
    new_skill.write_text("new upstream\n", encoding="utf-8")
    tx.finish_skill_dir(skills)
    third_party = skills / "third-party" / "SKILL.md"
    third_party.parent.mkdir(parents=True)
    third_party.write_text("keep me\n", encoding="utf-8")
    tx.rollback()
    assert not managed.exists()
    assert not new_skill.exists()
    assert not (skills / "nvim-pilot").exists()
    assert third_party.read_text(encoding="utf-8") == "keep me\n"


def test_require_neovim_enforces_template_minimum(tmp_path: Path) -> None:
    below = _config(tmp_path, _fake_nvim(tmp_path, 0, 11, 4))
    with pytest.raises(EnvironmentProblemError) as excinfo:
        _require_neovim(below, minimum_version="0.12.0")
    assert excinfo.value.code == "nvim_incompatible"
    assert "0.12.0" in excinfo.value.message

    equal = _config(tmp_path, _fake_nvim(tmp_path, 0, 12, 0))
    assert _require_neovim(equal, minimum_version="0.12.0").is_available()

    above = _config(tmp_path, _fake_nvim(tmp_path, 0, 13, 0))
    assert _require_neovim(above, minimum_version="0.12.0").is_available()


def test_project_metadata_roundtrip_and_template_detection(tmp_path: Path) -> None:
    manifest = load_template("tui")
    names = normalize_names("panel.nvim")
    (tmp_path / PROJECT_METADATA).write_text(_metadata_content(manifest, names), encoding="utf-8")
    payload, conflicts = _read_project_metadata(tmp_path)
    assert conflicts == []
    assert payload is not None
    assert payload["template"] == "tui"
    assert payload["names"] == names.to_dict()

    project = tmp_path / "old"
    (project / "lua" / "panel").mkdir(parents=True)
    (project / "lua" / "panel" / "panel.lua").write_text("return {}\n", encoding="utf-8")
    assert _detect_template_id(project, names) == "tui"


def test_transaction_skill_rollback_never_follows_symlink_or_escapes(tmp_path: Path) -> None:
    outside = tmp_path / "outside"
    outside.mkdir()
    outside_file = outside / "SKILL.md"
    outside_file.write_text("outside\\n", encoding="utf-8")
    skills = tmp_path / "project" / ".agents" / "skills"
    (skills / "nvim-pilot").mkdir(parents=True)
    linked_dir = skills / "linked-skill"
    linked_dir.symlink_to(outside, target_is_directory=True)
    tx = _Transaction(tmp_path / "project")
    tx.record_skill_dir(
        skills,
        set(),
        True,
        managed_files=("nvim-pilot/SKILL.md", "linked-skill/SKILL.md", "../outside/SKILL.md"),
        before_dirs=set(),
    )
    created = skills / "nvim-pilot" / "SKILL.md"
    created.write_text("installed\\n", encoding="utf-8")
    tx.finish_skill_dir(skills)
    tx.rollback()
    assert not created.exists()
    assert linked_dir.is_symlink()
    assert outside_file.read_text(encoding="utf-8") == "outside\\n"


def test_transaction_skill_rollback_skips_symlink_directory(tmp_path: Path) -> None:
    outside = tmp_path / "outside-skills"
    outside.mkdir()
    outside_file = outside / "nvim-pilot" / "SKILL.md"
    outside_file.parent.mkdir(parents=True)
    outside_file.write_text("outside\\n", encoding="utf-8")
    skills = tmp_path / "project" / ".agents" / "skills"
    skills.parent.mkdir(parents=True)
    skills.symlink_to(outside, target_is_directory=True)
    tx = _Transaction(tmp_path / "project")
    tx.record_skill_dir(skills, set(), True, managed_files=("nvim-pilot/SKILL.md",))
    tx.finish_skill_dir(skills)
    tx.rollback()
    assert outside_file.read_text(encoding="utf-8") == "outside\\n"
    assert skills.is_symlink()


def test_transaction_rollback_keeps_pre_existing_empty_skill_dirs(tmp_path: Path) -> None:
    skills = tmp_path / "project" / ".agents" / "skills"
    keep = skills / "keep-empty"
    keep.mkdir(parents=True)
    tx = _Transaction(tmp_path / "project")
    tx.record_skill_dir(
        skills,
        set(),
        True,
        managed_files=("nvim-pilot/SKILL.md",),
        before_dirs={"keep-empty"},
    )
    file = skills / "nvim-pilot" / "SKILL.md"
    file.parent.mkdir(parents=True)
    file.write_text("installed\\n", encoding="utf-8")
    tx.finish_skill_dir(skills)
    tx.rollback()
    assert not file.exists()
    assert keep.is_dir()
