"""Bundled global nvim-forge skill: loading, hashing, zip and safe install/uninstall."""

from __future__ import annotations

import contextlib
import hashlib
import json
import os
import tempfile
import zipfile
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

from nvim_forge import __version__
from nvim_forge.errors import (
    EnvironmentProblemError,
    PathSafetyError,
    ProjectExistsError,
    SkillConflictError,
    TemplateError,
    UsageError,
)
from nvim_forge.paths import atomic_write_bytes, validate_relative_path

SKILL_NAME = "nvim-forge"
MANIFEST_NAME = ".nvim-forge-manifest.json"
MANIFEST_SCHEMA_VERSION = "1"
REQUIRED_REFERENCES = (
    "references/cli.md",
    "references/composition.md",
    "references/templates.md",
    "references/project-layout.md",
    "references/dependencies.md",
    "references/development.md",
    "references/testing.md",
    "references/mcp-integration.md",
    "references/release.md",
)


@dataclass(frozen=True)
class BundleFile:
    path: str
    data: bytes
    sha256: str
    size: int


@dataclass(frozen=True)
class SkillBundle:
    name: str
    version: str
    description: str
    files: tuple[BundleFile, ...]
    bundle_hash: str

    def file_map(self) -> dict[str, BundleFile]:
        return {item.path: item for item in self.files}

    def skill_md(self) -> str:
        for item in self.files:
            if item.path == "SKILL.md":
                return item.data.decode("utf-8")
        raise TemplateError("bundled skill is missing SKILL.md")

    def manifest_dict(self) -> dict[str, Any]:
        return {
            "schema_version": MANIFEST_SCHEMA_VERSION,
            "skill": self.name,
            "version": self.version,
            "bundle_hash": self.bundle_hash,
            "files": [
                {"path": item.path, "sha256": item.sha256, "size": item.size} for item in self.files
            ],
        }

    def manifest_bytes(self) -> bytes:
        return (json.dumps(self.manifest_dict(), indent=2, ensure_ascii=False) + "\n").encode(
            "utf-8"
        )

    def metadata(self) -> dict[str, Any]:
        return {
            "name": self.name,
            "version": self.version,
            "description": self.description,
            "bundle_hash": self.bundle_hash,
            "files": [
                {"path": item.path, "sha256": item.sha256, "size": item.size} for item in self.files
            ],
        }


def _candidate_roots() -> list[Path]:
    here = Path(__file__).resolve()
    candidates = [here.parent / "skills" / SKILL_NAME]  # wheel package resource
    # Repository layouts: forge/skills while Forge is standalone or embedded
    # under nvim-pilot/forge, then the hosting nvim-pilot skills tree after the
    # skill is bundled there. Walk a bounded number of ancestors only.
    for parent in here.parents[1:5]:
        candidate = parent / "skills" / SKILL_NAME
        if candidate not in candidates:
            candidates.append(candidate)
    return candidates


def skill_source_root() -> Path:
    for candidate in _candidate_roots():
        if candidate.is_dir() and not candidate.is_symlink():
            return candidate
    raise EnvironmentProblemError(
        "bundled nvim-forge skill tree is missing from this installation",
        code="skill_bundle_missing",
    )


def _parse_frontmatter(text: str) -> dict[str, str]:
    lines = text.splitlines()
    if not lines or lines[0].strip() != "---":
        raise TemplateError("SKILL.md is missing YAML frontmatter start '---'")
    fields: dict[str, str] = {}
    current_key: str | None = None
    for line in lines[1:]:
        if line.strip() == "---":
            return fields
        if ":" in line and not line.startswith((" ", "\t")):
            key, value = line.split(":", 1)
            current_key = key.strip()
            fields[current_key] = value.strip()
        elif current_key and line.strip():
            fields[current_key] = (fields[current_key] + " " + line.strip()).strip()
    raise TemplateError("SKILL.md frontmatter is not terminated with '---'")


def load_bundle() -> SkillBundle:
    root = skill_source_root()
    files: list[BundleFile] = []
    for path in sorted(root.rglob("*")):
        if path.is_symlink():
            raise TemplateError(f"bundled skill must not contain symlinks: {path.name}")
        if not path.is_file():
            continue
        rel = validate_relative_path(str(path.relative_to(root)).replace(os.sep, "/"))
        data = path.read_bytes()
        files.append(
            BundleFile(
                path=rel.as_posix(),
                data=data,
                sha256=hashlib.sha256(data).hexdigest(),
                size=len(data),
            )
        )
    paths = {item.path for item in files}
    if "SKILL.md" not in paths:
        raise TemplateError("bundled skill is missing SKILL.md")
    missing_refs = [ref for ref in REQUIRED_REFERENCES if ref not in paths]
    if missing_refs:
        raise TemplateError(f"bundled skill missing references: {', '.join(missing_refs)}")
    skill_md = next(item.data for item in files if item.path == "SKILL.md").decode("utf-8")
    frontmatter = _parse_frontmatter(skill_md)
    if frontmatter.get("name") != SKILL_NAME:
        raise TemplateError(f"SKILL.md frontmatter name must be {SKILL_NAME!r}")
    description = frontmatter.get("description", "").strip()
    if not description:
        raise TemplateError("SKILL.md frontmatter description must not be empty")
    digest = hashlib.sha256()
    for item in files:
        digest.update(f"{item.path}\0{item.sha256}\n".encode())
    return SkillBundle(
        name=SKILL_NAME,
        version=__version__,
        description=description,
        files=tuple(files),
        bundle_hash=digest.hexdigest(),
    )


def list_bundled_skills() -> list[SkillBundle]:
    return [load_bundle()]


def create_skill_zip(dest: str | os.PathLike[str], *, overwrite: bool = False) -> dict[str, Any]:
    """Create a standalone reproducible zip containing the complete skill tree + manifest."""
    bundle = load_bundle()
    destination = Path(dest).expanduser()
    if os.path.lexists(destination) and not overwrite:
        raise ProjectExistsError(f"refusing to overwrite existing skill archive: {destination}")
    destination.parent.mkdir(parents=True, exist_ok=True)
    entries = [(item.path, item.data) for item in bundle.files]
    entries.append((MANIFEST_NAME, bundle.manifest_bytes()))
    fd, temp_name = tempfile.mkstemp(
        prefix=f".{destination.name}.tmp-", dir=str(destination.parent)
    )
    temp = Path(temp_name)
    try:
        with os.fdopen(fd, "wb") as handle:
            with zipfile.ZipFile(handle, "w", compression=zipfile.ZIP_DEFLATED) as archive:
                for rel_path, data in sorted(entries):
                    info = zipfile.ZipInfo(f"{SKILL_NAME}/{rel_path}")
                    info.date_time = (2026, 1, 1, 0, 0, 0)
                    info.compress_type = zipfile.ZIP_DEFLATED
                    info.external_attr = 0o644 << 16
                    archive.writestr(info, data)
            handle.flush()
            os.fsync(handle.fileno())
        if overwrite:
            os.replace(temp, destination)
        else:
            try:
                os.link(temp, destination)
            except FileExistsError as exc:
                raise ProjectExistsError(
                    f"refusing to overwrite existing skill archive: {destination}"
                ) from exc
            temp.unlink()
    except BaseException:
        with contextlib.suppress(OSError):
            temp.unlink()
        raise
    digest = hashlib.sha256(destination.read_bytes()).hexdigest()
    return {
        "path": str(destination),
        "sha256": digest,
        "version": bundle.version,
        "bundle_hash": bundle.bundle_hash,
        "files": [item.path for item in bundle.files],
    }


@dataclass
class InstallPlan:
    target_dir: Path
    skill_dir: Path
    actions: list[dict[str, str]] = field(default_factory=list)
    conflicts: list[dict[str, str]] = field(default_factory=list)
    manifest_action: str = "create"
    preserved_extra_files: list[str] = field(default_factory=list)

    @property
    def has_conflicts(self) -> bool:
        return bool(self.conflicts)

    @property
    def has_changes(self) -> bool:
        statuses = {item["status"] for item in self.actions}
        return bool(statuses & {"create", "update"}) or self.manifest_action in {"create", "update"}

    def to_dict(self) -> dict[str, Any]:
        counts = {"create": 0, "update": 0, "unchanged": 0}
        for item in self.actions:
            counts[item["status"]] = counts.get(item["status"], 0) + 1
        return {
            "target_dir": str(self.target_dir),
            "skill_dir": str(self.skill_dir),
            "actions": [{"path": item["path"], "status": item["status"]} for item in self.actions],
            "counts": counts,
            "manifest_action": self.manifest_action,
            "conflicts": [dict(item) for item in self.conflicts],
            "preserved_extra_files": list(self.preserved_extra_files),
            "has_changes": self.has_changes,
        }


def _sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def _load_existing_manifest(
    skill_dir: Path,
) -> tuple[dict[str, str] | None, bytes | None, str | None]:
    manifest_path = skill_dir / MANIFEST_NAME
    if not manifest_path.exists():
        return None, None, None
    if manifest_path.is_symlink() or not manifest_path.is_file():
        return None, None, "manifest path is not a regular file"
    data = manifest_path.read_bytes()
    try:
        parsed = json.loads(data.decode("utf-8"))
    except (UnicodeDecodeError, json.JSONDecodeError) as exc:
        return None, data, f"manifest is not valid JSON: {exc}"
    if not isinstance(parsed, dict) or parsed.get("skill") != SKILL_NAME:
        return None, data, "manifest has an unexpected skill name"
    files = parsed.get("files")
    if not isinstance(files, list):
        return None, data, "manifest files list is missing"
    hashes: dict[str, str] = {}
    for entry in files:
        if not isinstance(entry, dict):
            return None, data, "manifest file entry is invalid"
        path = entry.get("path")
        sha = entry.get("sha256")
        if not isinstance(path, str) or not isinstance(sha, str):
            return None, data, "manifest file entry is missing path/sha256"
        try:
            validate_relative_path(path)
        except PathSafetyError:
            return None, data, f"manifest contains unsafe path: {path!r}"
        hashes[path] = sha
    return hashes, data, None


def _has_symlink_parent(root: Path, relative: Path) -> bool:
    current = root
    for part in relative.parts[:-1]:
        current = current / part
        if current.is_symlink():
            return True
    candidate = root / relative
    return candidate.is_symlink()


def plan_install(
    target_dir: str | os.PathLike[str], bundle: SkillBundle | None = None
) -> InstallPlan:
    bundle = bundle or load_bundle()
    target = Path(target_dir).expanduser()
    if target.is_symlink():
        raise PathSafetyError(f"refusing to install into symlink target directory: {target}")
    if target.exists() and not target.is_dir():
        raise UsageError(f"skill target is not a directory: {target}")
    skill_dir = target / SKILL_NAME
    plan = InstallPlan(target_dir=target, skill_dir=skill_dir)

    if skill_dir.is_symlink():
        raise PathSafetyError(f"refusing to access skill directory through symlink: {skill_dir}")
    if skill_dir.exists() and not skill_dir.is_dir():
        plan.conflicts.append(
            {
                "path": SKILL_NAME,
                "kind": "path_type_conflict",
                "message": "skill path is not a directory",
            }
        )
        return plan

    manifest_hashes: dict[str, str] | None = None
    manifest_raw: bytes | None = None
    if skill_dir.is_dir():
        manifest_hashes, manifest_raw, error = _load_existing_manifest(skill_dir)
        if error:
            plan.conflicts.append(
                {"path": MANIFEST_NAME, "kind": "manifest_invalid", "message": error}
            )
            return plan

    for item in bundle.files:
        rel = validate_relative_path(item.path)
        if skill_dir.is_dir() and _has_symlink_parent(skill_dir, rel):
            plan.conflicts.append(
                {
                    "path": item.path,
                    "kind": "symlink_conflict",
                    "message": "refusing to write through an existing symlink",
                }
            )
            continue
        dest = skill_dir / rel
        if not dest.exists():
            plan.actions.append({"path": item.path, "status": "create"})
            continue
        if dest.is_symlink() or not dest.is_file():
            plan.conflicts.append(
                {
                    "path": item.path,
                    "kind": "path_type_conflict",
                    "message": "existing path is a symlink or directory",
                }
            )
            continue
        existing = dest.read_bytes()
        if existing == item.data:
            plan.actions.append({"path": item.path, "status": "unchanged"})
        elif manifest_hashes is not None and manifest_hashes.get(item.path) == _sha256_bytes(
            existing
        ):
            plan.actions.append({"path": item.path, "status": "update"})
        else:
            plan.conflicts.append(
                {
                    "path": item.path,
                    "kind": "file_conflict",
                    "message": "existing file differs and is not an unmodified managed file",
                }
            )

    if skill_dir.is_dir():
        managed = {item.path for item in bundle.files} | {MANIFEST_NAME}
        for path in sorted(skill_dir.rglob("*")):
            if path.is_symlink() or path.is_file():
                rel = path.relative_to(skill_dir).as_posix()
                if rel not in managed:
                    plan.preserved_extra_files.append(rel)

    new_manifest_bytes = bundle.manifest_bytes()
    if manifest_raw is None:
        plan.manifest_action = "create"
    elif manifest_raw == new_manifest_bytes:
        plan.manifest_action = "unchanged"
    else:
        plan.manifest_action = "update"
    return plan


def _write_atomic(path: Path, data: bytes) -> None:
    atomic_write_bytes(path, data, overwrite=True)


class _SkillTransaction:
    def __init__(self, target_dir: Path) -> None:
        self.target_dir = target_dir
        self.created_files: dict[Path, str] = {}
        self.created_dirs: list[Path] = []
        self.backups: dict[Path, tuple[bytes, str]] = {}

    def ensure_dir(self, directory: Path) -> None:
        if directory.exists():
            return
        missing: list[Path] = []
        current = directory
        while not current.exists():
            missing.append(current)
            if current.parent == current:
                break
            current = current.parent
        for item in reversed(missing):
            item.mkdir()
            self.created_dirs.append(item)

    @staticmethod
    def _current_sha(path: Path) -> str | None:
        if path.is_symlink() or not path.is_file():
            return None
        try:
            return _sha256_bytes(path.read_bytes())
        except OSError:
            return None

    def write(self, path: Path, data: bytes, *, existed: bool) -> None:
        self.ensure_dir(path.parent)
        if existed:
            self.backups[path] = (path.read_bytes(), _sha256_bytes(data))
        _write_atomic(path, data)
        if not existed:
            self.created_files[path] = _sha256_bytes(data)

    def rollback(self) -> None:
        for path, (data, written_sha) in self.backups.items():
            if self._current_sha(path) == written_sha:
                with contextlib.suppress(OSError):
                    _write_atomic(path, data)
        for path, written_sha in reversed(list(self.created_files.items())):
            if self._current_sha(path) == written_sha:
                path.unlink(missing_ok=True)
        for directory in sorted(set(self.created_dirs), key=lambda p: len(p.parts), reverse=True):
            with contextlib.suppress(OSError):
                directory.rmdir()
        self.backups.clear()
        self.created_files.clear()
        self.created_dirs.clear()


def install_skill(
    target_dir: str | os.PathLike[str],
    *,
    dry_run: bool = False,
) -> ResultData:
    bundle = load_bundle()
    plan = plan_install(target_dir, bundle)
    if plan.has_conflicts:
        raise SkillConflictError(
            f"skill install stopped: {len(plan.conflicts)} conflict(s); no files were written",
            hint="Remove or resolve conflicting entries, or choose another --target-dir.",
            details={
                "plan": plan.to_dict(),
                "dry_run": dry_run,
                "target_dir": str(plan.target_dir),
            },
        )
    if dry_run:
        return {
            "status": "planned",
            "dry_run": True,
            "installed": False,
            "version": bundle.version,
            "bundle_hash": bundle.bundle_hash,
            "plan": plan.to_dict(),
        }
    if not plan.has_changes:
        return {
            "status": "unchanged",
            "dry_run": False,
            "installed": False,
            "version": bundle.version,
            "bundle_hash": bundle.bundle_hash,
            "plan": plan.to_dict(),
            "skill_dir": str(plan.skill_dir),
        }

    tx = _SkillTransaction(plan.target_dir)
    try:
        tx.ensure_dir(plan.skill_dir)
        file_map = bundle.file_map()
        for action in plan.actions:
            if action["status"] not in {"create", "update"}:
                continue
            rel = validate_relative_path(action["path"])
            dest = plan.skill_dir / rel
            tx.write(dest, file_map[action["path"]].data, existed=action["status"] == "update")
        manifest_path = plan.skill_dir / MANIFEST_NAME
        if plan.manifest_action in {"create", "update"}:
            tx.write(
                manifest_path,
                bundle.manifest_bytes(),
                existed=plan.manifest_action == "update",
            )
    except Exception as exc:
        tx.rollback()
        if isinstance(exc, (PathSafetyError, UsageError, SkillConflictError)):
            raise
        raise EnvironmentProblemError(
            f"skill install failed and was rolled back: {exc}",
            code="skill_install_failed",
        ) from exc

    return {
        "status": "installed" if any(a["status"] == "create" for a in plan.actions) else "updated",
        "dry_run": False,
        "installed": True,
        "version": bundle.version,
        "bundle_hash": bundle.bundle_hash,
        "plan": plan.to_dict(),
        "skill_dir": str(plan.skill_dir),
        "manifest": str(manifest_path),
    }


def uninstall_skill(target_dir: str | os.PathLike[str]) -> ResultData:
    target = Path(target_dir).expanduser()
    if target.is_symlink():
        raise PathSafetyError(f"refusing to uninstall from symlink directory: {target}")
    if target.exists() and not target.is_dir():
        raise UsageError(f"skill target is not a directory: {target}")
    skill_dir = target / SKILL_NAME
    if not skill_dir.exists():
        return {
            "status": "not_installed",
            "removed_files": [],
            "kept_modified": [],
            "kept_untracked": [],
            "manifest_removed": False,
            "skill_dir": str(skill_dir),
        }
    if skill_dir.is_symlink() or not skill_dir.is_dir():
        raise PathSafetyError(
            f"refusing to uninstall non-directory or symlink skill path: {skill_dir}"
        )
    manifest_path = skill_dir / MANIFEST_NAME
    if not manifest_path.exists():
        raise SkillConflictError(
            f"cannot verify ownership of {skill_dir}: {MANIFEST_NAME} is missing",
            code="skill_not_managed",
            hint="Only skills installed by `nvim-forge skill install` are managed.",
            details={"skill_dir": str(skill_dir)},
        )
    manifest_hashes, _raw, error = _load_existing_manifest(skill_dir)
    if error or manifest_hashes is None:
        raise SkillConflictError(
            f"skill manifest is invalid: {error or 'unknown error'}",
            code="skill_manifest_invalid",
            details={"skill_dir": str(skill_dir)},
        )
    removed: list[str] = []
    kept_modified: list[str] = []
    for rel_path, expected_sha in sorted(manifest_hashes.items()):
        rel = validate_relative_path(rel_path)
        if _has_symlink_parent(skill_dir, rel):
            kept_modified.append(rel_path)
            continue
        candidate = skill_dir / rel
        if not candidate.exists():
            continue
        if candidate.is_symlink() or not candidate.is_file():
            kept_modified.append(rel_path)
            continue
        data = candidate.read_bytes()
        if _sha256_bytes(data) == expected_sha:
            candidate.unlink()
            removed.append(rel_path)
        else:
            kept_modified.append(rel_path)
    managed_rel = {validate_relative_path(path).as_posix() for path in manifest_hashes}
    managed_rel.add(MANIFEST_NAME)
    kept_untracked: list[str] = []
    for path in sorted(skill_dir.rglob("*")):
        if path.is_symlink() or path.is_file():
            rel = path.relative_to(skill_dir).as_posix()
            if rel not in managed_rel and path.exists() and rel not in kept_modified:
                kept_untracked.append(rel)
    manifest_removed = False
    if manifest_path.is_file() and not manifest_path.is_symlink():
        manifest_path.unlink()
        manifest_removed = True
    for directory in sorted(
        (p for p in skill_dir.rglob("*") if p.is_dir() and not p.is_symlink()),
        key=lambda p: len(p.parts),
        reverse=True,
    ):
        with contextlib.suppress(OSError):
            directory.rmdir()
    with contextlib.suppress(OSError):
        skill_dir.rmdir()
    status = "removed" if not kept_modified and not kept_untracked else "partially_removed"
    return {
        "status": status,
        "removed_files": removed,
        "kept_modified": kept_modified,
        "kept_untracked": kept_untracked,
        "manifest_removed": manifest_removed,
        "skill_dir": str(skill_dir),
    }


ResultData = dict[str, Any]
