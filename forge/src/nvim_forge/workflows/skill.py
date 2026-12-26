"""Global nvim-forge skill workflows."""

from __future__ import annotations

from pathlib import Path
from typing import Any

from nvim_forge.errors import UsageError
from nvim_forge.result import DiagnosticLevel, Result
from nvim_forge.skill_bundle import (
    SKILL_NAME,
    create_skill_zip,
    install_skill,
    list_bundled_skills,
    load_bundle,
    uninstall_skill,
)


def run_skill_list() -> Result[dict[str, Any]]:
    bundles = list_bundled_skills()
    skills = [
        {
            "name": bundle.name,
            "version": bundle.version,
            "description": bundle.description,
            "bundle_hash": bundle.bundle_hash,
            "files": len(bundle.files),
        }
        for bundle in bundles
    ]
    lines: list[str] = []
    for item in skills:
        digest = str(item["bundle_hash"])[:12]
        lines.append(
            f"{item['name']} {item['version']} ({item['files']} files, "
            f"hash {digest}…) — {item['description']}"
        )
    return Result(data={"skills": skills}, message="\n".join(lines))


def run_skill_show(name: str) -> Result[dict[str, Any]]:
    if name != SKILL_NAME:
        bundles = {bundle.name for bundle in list_bundled_skills()}
        raise UsageError(
            f"unknown skill: {name!r}",
            hint=f"Available bundled skills: {', '.join(sorted(bundles))}",
        )
    bundle = load_bundle()
    metadata = bundle.metadata()
    metadata["manifest"] = bundle.manifest_dict()
    metadata["skill_md"] = bundle.skill_md()
    return Result(
        data=metadata,
        message=bundle.skill_md(),
    )


def run_skill_install(
    target_dir: Path,
    *,
    dry_run: bool = False,
) -> Result[dict[str, Any]]:
    data = install_skill(target_dir, dry_run=dry_run)
    data["global_skills_modified"] = False
    plan = data.get("plan", {})
    counts = plan.get("counts", {})
    if dry_run:
        message = (
            f"skill install dry-run for {SKILL_NAME}: "
            f"{counts.get('create', 0)} create, {counts.get('update', 0)} update, "
            f"{counts.get('unchanged', 0)} unchanged (no files written)"
        )
    elif data.get("status") == "unchanged":
        message = f"skill {SKILL_NAME} is already up to date in {plan.get('skill_dir')}"
    else:
        message = (
            f"skill {SKILL_NAME} {data.get('version')} installed to {data.get('skill_dir')} "
            f"({counts.get('create', 0)} created, {counts.get('update', 0)} updated)"
        )
    return Result(data=data, message=message)


def run_skill_uninstall(target_dir: Path) -> Result[dict[str, Any]]:
    data = uninstall_skill(target_dir)
    diagnostics: list[tuple[DiagnosticLevel, str, str]] = []
    result = Result(data=data)
    if data["status"] == "not_installed":
        result.message = f"skill {SKILL_NAME} is not installed under {target_dir}"
        return result
    if data["kept_modified"]:
        diagnostics.append(
            (
                "warning",
                "skill_files_kept",
                "kept modified files: " + ", ".join(data["kept_modified"]),
            )
        )
    if data["kept_untracked"]:
        diagnostics.append(
            (
                "warning",
                "skill_untracked_kept",
                "kept untracked files: " + ", ".join(data["kept_untracked"]),
            )
        )
    for level, code, message in diagnostics:
        result.add_diagnostic(level, code, message)
    result.message = (
        f"skill {SKILL_NAME} uninstalled from {target_dir}: "
        f"{len(data['removed_files'])} file(s) removed, "
        f"{len(data['kept_modified'])} modified kept, "
        f"{len(data['kept_untracked'])} untracked kept"
    )
    return result


def run_skill_export(output: Path, *, overwrite: bool = False) -> Result[dict[str, Any]]:
    """Write a standalone, reproducible zip of the bundled global skill."""
    data = create_skill_zip(output, overwrite=overwrite)
    data["purpose"] = "global-skill-archive"
    return Result(
        data=data,
        message=(
            f"exported skill {SKILL_NAME} {data.get('version')} to {data.get('path')} "
            f"(sha256 {str(data.get('sha256'))[:12]}…, {len(data.get('files', []))} files)"
        ),
    )
