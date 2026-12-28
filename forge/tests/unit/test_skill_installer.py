from __future__ import annotations

import json
import os
import zipfile
from pathlib import Path
from typing import Any

import pytest

from nvim_forge import __version__
from nvim_forge.errors import (
    EnvironmentProblemError,
    PathSafetyError,
    ProjectExistsError,
    SkillConflictError,
    UsageError,
)
from nvim_forge.skill_bundle import (
    MANIFEST_NAME,
    REQUIRED_REFERENCES,
    SKILL_NAME,
    create_skill_zip,
    install_skill,
    list_bundled_skills,
    load_bundle,
    plan_install,
    uninstall_skill,
)
from nvim_forge.workflows.skill import (
    run_skill_install,
    run_skill_list,
    run_skill_show,
    run_skill_uninstall,
)


def _snapshot(root: Path) -> dict[str, str]:
    result: dict[str, str] = {}
    if not root.exists():
        return result
    for path in sorted(root.rglob("*")):
        rel = str(path.relative_to(root))
        if path.is_symlink():
            result[rel] = "symlink:" + os.readlink(path)
        elif path.is_dir():
            result[rel] = "dir"
        else:
            result[rel] = path.read_text(encoding="utf-8", errors="replace")
    return result


def test_bundle_loads_frontmatter_references_and_hash() -> None:
    bundle = load_bundle()
    assert bundle.name == SKILL_NAME
    assert bundle.version == __version__
    assert "nvim-forge" in bundle.description
    paths = {item.path for item in bundle.files}
    assert "SKILL.md" in paths
    for ref in REQUIRED_REFERENCES:
        assert ref in paths, ref
    assert len(bundle.files) == 1 + len(REQUIRED_REFERENCES)
    skill_md = bundle.skill_md()
    assert skill_md.startswith("---\n")
    assert "name: nvim-forge" in skill_md
    assert "references/cli.md" in skill_md
    assert "nvim-plugin-dev" in skill_md
    assert len(bundle.bundle_hash) == 64
    assert [item.name for item in list_bundled_skills()] == ["nvim-forge"]
    manifest = bundle.manifest_dict()
    assert manifest["skill"] == "nvim-forge"
    assert manifest["version"] == __version__
    assert manifest["bundle_hash"] == bundle.bundle_hash
    assert len(manifest["files"]) == len(bundle.files)


def test_workflow_list_and_show(tmp_path: Path) -> None:
    listed = run_skill_list()
    assert listed.data is not None
    assert listed.data["skills"][0]["name"] == "nvim-forge"
    assert listed.data["skills"][0]["version"] == __version__
    assert "nvim-forge" in (listed.message or "")
    shown = run_skill_show("nvim-forge")
    assert shown.data is not None
    assert shown.data["name"] == "nvim-forge"
    assert shown.data["skill_md"].startswith("---")
    assert len(shown.data["files"]) == 10
    assert shown.data["manifest"]["skill"] == "nvim-forge"
    with pytest.raises(UsageError):
        run_skill_show("nope")


def test_create_skill_zip_complete_and_deterministic(tmp_path: Path) -> None:
    bundle = load_bundle()
    first = tmp_path / "nvim-forge-skill.zip"
    info = create_skill_zip(first)
    assert first.is_file()
    with zipfile.ZipFile(first) as archive:
        names = set(archive.namelist())
        assert "nvim-forge/SKILL.md" in names
        for ref in REQUIRED_REFERENCES:
            assert f"nvim-forge/{ref}" in names
        assert f"nvim-forge/{MANIFEST_NAME}" in names
        manifest = json.loads(archive.read(f"nvim-forge/{MANIFEST_NAME}").decode("utf-8"))
        assert manifest["version"] == __version__
        assert manifest["bundle_hash"] == bundle.bundle_hash
    assert info["bundle_hash"] == bundle.bundle_hash
    assert info["version"] == __version__
    second = tmp_path / "second.zip"
    info2 = create_skill_zip(second)
    assert info2["sha256"] == info["sha256"]
    with pytest.raises(ProjectExistsError):
        create_skill_zip(first)


def test_install_dry_run_has_no_side_effects(tmp_path: Path) -> None:
    target = tmp_path / "skills"
    result = install_skill(target, dry_run=True)
    assert result["dry_run"] is True
    assert result["status"] == "planned"
    assert result["installed"] is False
    counts = result["plan"]["counts"]
    assert counts["create"] == 10
    assert counts["update"] == 0
    assert not target.exists()


def test_install_list_show_install_and_idempotent(tmp_path: Path) -> None:
    target = tmp_path / "skills"
    installed = install_skill(target)
    assert installed["status"] == "installed"
    assert installed["installed"] is True
    skill_dir = target / SKILL_NAME
    manifest = json.loads((skill_dir / MANIFEST_NAME).read_text(encoding="utf-8"))
    assert manifest["version"] == __version__
    bundle = load_bundle()
    for item in bundle.files:
        installed_file = skill_dir / item.path
        assert installed_file.is_file()
        assert installed_file.read_bytes() == item.data
    assert (skill_dir / "SKILL.md").read_text(encoding="utf-8").startswith("---")
    before = _snapshot(target)
    again = install_skill(target)
    assert again["status"] == "unchanged"
    assert again["installed"] is False
    assert _snapshot(target) == before
    dry_again = install_skill(target, dry_run=True)
    assert dry_again["plan"]["counts"]["unchanged"] == 10
    assert dry_again["plan"]["manifest_action"] == "unchanged"


def test_install_upgrade_updates_owned_files_and_preserves_extras(tmp_path: Path) -> None:
    target = tmp_path / "skills"
    install_skill(target)
    skill_dir = target / SKILL_NAME
    # Simulate an older managed version: old content + matching manifest hash.
    old_content = b"---\nname: nvim-forge\ndescription: old version\n---\nold\n"
    import hashlib

    old_sha = hashlib.sha256(old_content).hexdigest()
    (skill_dir / "SKILL.md").write_bytes(old_content)
    manifest = json.loads((skill_dir / MANIFEST_NAME).read_text(encoding="utf-8"))
    for entry in manifest["files"]:
        if entry["path"] == "SKILL.md":
            entry["sha256"] = old_sha
            entry["size"] = len(old_content)
    manifest["version"] = "0.0.1"
    (skill_dir / MANIFEST_NAME).write_text(json.dumps(manifest), encoding="utf-8")
    extra = skill_dir / "my-notes.md"
    extra.write_text("keep me\n", encoding="utf-8")
    plan = plan_install(target)
    assert not plan.has_conflicts
    actions = {item["path"]: item["status"] for item in plan.actions}
    assert actions["SKILL.md"] == "update"
    assert actions["references/cli.md"] == "unchanged"
    assert plan.manifest_action == "update"
    assert "my-notes.md" in plan.preserved_extra_files
    upgraded = install_skill(target)
    assert upgraded["status"] == "updated"
    assert upgraded["installed"] is True
    bundle = load_bundle()
    assert (skill_dir / "SKILL.md").read_bytes() == bundle.file_map()["SKILL.md"].data
    assert extra.read_text(encoding="utf-8") == "keep me\n"
    assert (
        json.loads((skill_dir / MANIFEST_NAME).read_text(encoding="utf-8"))["version"]
        == __version__
    )


def test_install_conflict_does_not_overwrite_user_changes(tmp_path: Path) -> None:
    target = tmp_path / "skills"
    install_skill(target)
    skill_dir = target / SKILL_NAME
    changed = skill_dir / "SKILL.md"
    changed.write_text("user local edit\n", encoding="utf-8")
    before = _snapshot(target)
    plan = plan_install(target)
    assert plan.has_conflicts
    assert plan.conflicts[0]["path"] == "SKILL.md"
    with pytest.raises(SkillConflictError) as excinfo:
        install_skill(target)
    assert excinfo.value.code == "skill_conflict"
    assert excinfo.value.details["plan"]["conflicts"][0]["path"] == "SKILL.md"
    assert _snapshot(target) == before
    with pytest.raises(SkillConflictError):
        install_skill(target, dry_run=True)
    assert _snapshot(target) == before


def test_install_conflicts_on_symlinks_and_unsafe_targets(tmp_path: Path) -> None:
    target = tmp_path / "skills"
    skill_dir = target / SKILL_NAME
    skill_dir.mkdir(parents=True)
    outside = tmp_path / "outside.md"
    outside.write_text("outside\n", encoding="utf-8")
    try:
        (skill_dir / "SKILL.md").symlink_to(outside)
    except OSError:
        pytest.skip("symlinks unavailable on this platform")
    with pytest.raises(SkillConflictError) as excinfo:
        install_skill(target)
    assert any(c["path"] == "SKILL.md" for c in excinfo.value.details["plan"]["conflicts"])
    assert outside.read_text(encoding="utf-8") == "outside\n"

    link_target = tmp_path / "link-target"
    link_target.mkdir()
    link = tmp_path / "skills-link"
    try:
        link.symlink_to(link_target, target_is_directory=True)
    except OSError:
        pytest.skip("symlinks unavailable on this platform")
    with pytest.raises(PathSafetyError):
        install_skill(link)

    not_dir = tmp_path / "file-target"
    not_dir.write_text("x", encoding="utf-8")
    with pytest.raises(UsageError):
        install_skill(not_dir)


def test_create_skill_zip_handles_symlink_targets_and_preserves_old_on_failure(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    outside = tmp_path / "outside.txt"
    outside.write_text("untouched\n", encoding="utf-8")
    link_dest = tmp_path / "linked.zip"
    try:
        link_dest.symlink_to(outside)
    except OSError:
        pytest.skip("symlinks unavailable on this platform")
    with pytest.raises(ProjectExistsError):
        create_skill_zip(link_dest)
    assert outside.read_text(encoding="utf-8") == "untouched\n"
    assert link_dest.is_symlink()

    create_skill_zip(link_dest, overwrite=True)
    assert outside.read_text(encoding="utf-8") == "untouched\n"
    assert not link_dest.is_symlink()
    assert zipfile.is_zipfile(link_dest)

    dest = tmp_path / "existing.zip"
    create_skill_zip(dest)
    old_bytes = dest.read_bytes()
    import nvim_forge.skill_bundle as bundle_mod

    original_replace = bundle_mod.os.replace

    def failing_replace(src: Any, dst: Any) -> None:
        if str(dst).endswith("existing.zip"):
            raise OSError("simulated replace failure")
        original_replace(src, dst)

    monkeypatch.setattr(bundle_mod.os, "replace", failing_replace)
    with pytest.raises(OSError):
        create_skill_zip(dest, overwrite=True)
    assert dest.read_bytes() == old_bytes
    assert not list(tmp_path.glob(".existing.zip.tmp-*"))


def test_install_skill_ignores_predictable_temp_symlink(tmp_path: Path) -> None:
    target = tmp_path / "skills"
    skill_dir = target / SKILL_NAME
    skill_dir.mkdir(parents=True)
    outside = tmp_path / "outside.md"
    outside.write_text("untouched\n", encoding="utf-8")
    predictable = skill_dir / f".SKILL.md.tmp-{os.getpid()}"
    try:
        predictable.symlink_to(outside)
    except OSError:
        pytest.skip("symlinks unavailable on this platform")
    install_skill(target)
    assert outside.read_text(encoding="utf-8") == "untouched\n"
    assert predictable.is_symlink()
    assert (skill_dir / "SKILL.md").read_text(encoding="utf-8").startswith("---\n")
    assert sorted(p.name for p in skill_dir.glob(".*.tmp-*")) == [predictable.name]


def test_install_rollback_on_write_failure_for_fresh_and_update(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    import nvim_forge.skill_bundle as bundle_mod

    original_write = bundle_mod._write_atomic
    calls = {"count": 0}

    def failing_write(path: Path, data: bytes) -> None:
        calls["count"] += 1
        if calls["count"] == 2:
            raise OSError("simulated disk failure")
        original_write(path, data)

    target = tmp_path / "fresh-skills"
    monkeypatch.setattr(bundle_mod, "_write_atomic", failing_write)
    with pytest.raises(EnvironmentProblemError) as excinfo:
        install_skill(target)
    assert "rolled back" in str(excinfo.value)
    assert not target.exists()
    assert list(tmp_path.iterdir()) == []

    monkeypatch.setattr(bundle_mod, "_write_atomic", original_write)
    target2 = tmp_path / "update-skills"
    install_skill(target2)
    # Make SKILL.md an owned older file so an update + rewrite occurs.
    skill_dir = target2 / SKILL_NAME
    old = b"old managed content\n"
    import hashlib

    (skill_dir / "SKILL.md").write_bytes(old)
    manifest = json.loads((skill_dir / MANIFEST_NAME).read_text(encoding="utf-8"))
    for entry in manifest["files"]:
        if entry["path"] == "SKILL.md":
            entry["sha256"] = hashlib.sha256(old).hexdigest()
            entry["size"] = len(old)
    (skill_dir / MANIFEST_NAME).write_text(json.dumps(manifest), encoding="utf-8")
    manifest_before = (skill_dir / MANIFEST_NAME).read_bytes()
    # Fail when writing the updated manifest; rollback must restore SKILL.md and manifest.
    calls["count"] = 0

    def fail_on_manifest(path: Path, data: bytes) -> None:
        if path.name == MANIFEST_NAME:
            raise OSError("simulated manifest write failure")
        original_write(path, data)

    monkeypatch.setattr(bundle_mod, "_write_atomic", fail_on_manifest)
    with pytest.raises(EnvironmentProblemError):
        install_skill(target2)
    assert (skill_dir / "SKILL.md").read_bytes() == old
    assert (skill_dir / MANIFEST_NAME).read_bytes() == manifest_before
    assert not list(skill_dir.glob(".*.tmp-*"))


def test_uninstall_and_workflow_wrappers(tmp_path: Path) -> None:
    target = tmp_path / "skills"
    missing = uninstall_skill(target)
    assert missing["status"] == "not_installed"

    installed = run_skill_install(target)
    assert installed.data is not None
    assert installed.data["status"] == "installed"
    removed = run_skill_uninstall(target)
    assert removed.data is not None
    assert removed.data["status"] == "removed"
    assert len(removed.data["removed_files"]) == 10
    assert removed.data["manifest_removed"] is True
    assert not (target / SKILL_NAME).exists()
    assert uninstall_skill(target)["status"] == "not_installed"


def test_uninstall_keeps_modified_and_untracked_files(tmp_path: Path) -> None:
    target = tmp_path / "skills"
    install_skill(target)
    skill_dir = target / SKILL_NAME
    modified = skill_dir / "SKILL.md"
    modified.write_text("user modified\n", encoding="utf-8")
    untracked = skill_dir / "notes.txt"
    untracked.write_text("my notes\n", encoding="utf-8")
    result = run_skill_uninstall(target)
    assert result.data is not None
    assert result.data["status"] == "partially_removed"
    assert "SKILL.md" in result.data["kept_modified"]
    assert "notes.txt" in result.data["kept_untracked"]
    assert "references/cli.md" in result.data["removed_files"]
    assert modified.read_text(encoding="utf-8") == "user modified\n"
    assert untracked.read_text(encoding="utf-8") == "my notes\n"
    assert not (skill_dir / MANIFEST_NAME).exists()
    assert any(d.code == "skill_files_kept" for d in result.diagnostics)
    assert any(d.code == "skill_untracked_kept" for d in result.diagnostics)


def test_uninstall_requires_manifest_and_never_follows_symlinks(tmp_path: Path) -> None:
    target = tmp_path / "skills"
    skill_dir = target / SKILL_NAME
    skill_dir.mkdir(parents=True)
    (skill_dir / "SKILL.md").write_text("unmanaged\n", encoding="utf-8")
    before = _snapshot(target)
    with pytest.raises(SkillConflictError) as excinfo:
        uninstall_skill(target)
    assert excinfo.value.code == "skill_not_managed"
    assert _snapshot(target) == before

    target2 = tmp_path / "skills2"
    install_skill(target2)
    dir2 = target2 / SKILL_NAME
    outside = tmp_path / "secret.txt"
    outside.write_text("secret\n", encoding="utf-8")
    recorded = dir2 / "references" / "cli.md"
    recorded.unlink()
    try:
        recorded.symlink_to(outside)
    except OSError:
        pytest.skip("symlinks unavailable on this platform")
    result = uninstall_skill(target2)
    assert "references/cli.md" in result["kept_modified"]
    assert outside.read_text(encoding="utf-8") == "secret\n"
    assert recorded.is_symlink()


def test_skill_export_zip_is_standalone_deterministic_and_refuses_overwrite(
    tmp_path: Path,
) -> None:
    from nvim_forge.workflows.skill import run_skill_export

    dest = tmp_path / "out" / "nvim-forge-skill.zip"
    exported = run_skill_export(dest)
    assert exported.ok
    assert exported.data is not None
    assert dest.is_file()
    first = dest.read_bytes()
    assert exported.data["sha256"] == __import__("hashlib").sha256(first).hexdigest()
    assert exported.data["purpose"] == "global-skill-archive"
    assert exported.data["version"] == __version__
    assert len(exported.data["files"]) == 10

    with zipfile.ZipFile(dest) as archive:
        names = sorted(archive.namelist())
        assert f"{SKILL_NAME}/SKILL.md" in names
        assert f"{SKILL_NAME}/{MANIFEST_NAME}" in names
        for ref in REQUIRED_REFERENCES:
            assert f"{SKILL_NAME}/{ref}" in names
        manifest = json.loads(archive.read(f"{SKILL_NAME}/{MANIFEST_NAME}"))
        assert manifest["skill"] == SKILL_NAME
        assert manifest["version"] == __version__
        assert len(manifest["files"]) == 10
        extracted = tmp_path / "extracted"
        archive.extractall(extracted)
    skill_md = (extracted / SKILL_NAME / "SKILL.md").read_text(encoding="utf-8")
    assert "name: nvim-forge" in skill_md

    before = dest.read_bytes()
    with pytest.raises(ProjectExistsError):
        run_skill_export(dest)
    assert dest.read_bytes() == before

    again = run_skill_export(dest, overwrite=True)
    assert again.ok
    assert dest.read_bytes() == first
