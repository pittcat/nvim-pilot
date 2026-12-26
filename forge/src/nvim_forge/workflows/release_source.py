"""Strict release source resolution and commit snapshot extraction."""

from __future__ import annotations

import gzip
import hashlib
import io
import os
import tarfile
from collections.abc import Mapping
from dataclasses import dataclass
from pathlib import Path
from typing import Any

from nvim_forge.adapters import GitAdapter, minimal_env
from nvim_forge.errors import PathSafetyError
from nvim_forge.paths import validate_relative_path

ALLOWED_MODES = {"100644", "100755"}
DEFAULT_SOURCE_MTIME = 1704067200


def release_tag_candidates(version: str) -> list[str]:
    return [f"v{version}", str(version)]


class ReleaseSourceError(Exception):
    """Structured strict-release source failure."""

    def __init__(self, code: str, message: str, *, details: dict[str, Any] | None = None) -> None:
        super().__init__(message)
        self.code = code
        self.message = message
        self.details = details or {}


@dataclass(frozen=True)
class ReleaseSource:
    tag: str
    commit: str
    files: dict[str, bytes]
    lock_sha256: str
    lua_version: str = "5.1"


def _tree_entries(
    adapter: GitAdapter, root: Path, commit: str, env: Mapping[str, str]
) -> list[tuple[str, str, str]]:
    listing = adapter.list_tree(root, commit, env=env)
    if not listing.ok:
        raise ReleaseSourceError(
            "release_source_unreadable",
            f"failed to read Git tree for {commit}: {listing.summary()}",
        )
    entries: list[tuple[str, str, str]] = []
    for record in listing.stdout.split("\0"):
        if not record:
            continue
        header, separator, path = record.partition("\t")
        if not separator:
            raise ReleaseSourceError(
                "release_source_unreadable",
                f"malformed git ls-tree entry: {record!r}",
            )
        parts = header.split()
        if len(parts) != 3:
            raise ReleaseSourceError(
                "release_source_unreadable",
                f"malformed git ls-tree header: {header!r}",
            )
        mode, obj_type, object_id = parts
        try:
            rel = validate_relative_path(path)
        except PathSafetyError as exc:
            raise ReleaseSourceError(
                "release_source_unsafe_path",
                f"tracked path escapes the project root: {path!r}: {exc}",
            ) from exc
        if obj_type == "commit" or mode == "160000":
            raise ReleaseSourceError(
                "release_source_submodule",
                f"submodule entries are not supported in strict release builds: {rel.as_posix()}",
            )
        if mode == "120000" or obj_type != "blob":
            raise ReleaseSourceError(
                "release_source_symlink",
                "symlink/non-blob tracked entry is not supported: "
                f"{rel.as_posix()} ({mode} {obj_type})",
            )
        if mode not in ALLOWED_MODES:
            raise ReleaseSourceError(
                "release_source_mode",
                f"unsupported tracked file mode {mode} for {rel.as_posix()}",
            )
        entries.append((rel.as_posix(), object_id, mode))
    return entries


def snapshot_commit_files(
    adapter: GitAdapter, root: Path, commit: str, *, env: Mapping[str, str]
) -> dict[str, bytes]:
    contents: dict[str, bytes] = {}
    for rel, object_id, _mode in _tree_entries(adapter, root, commit, env):
        blob = adapter.read_blob(root, object_id, env=env)
        if not blob.ok:
            raise ReleaseSourceError(
                "release_source_unreadable",
                f"failed to read {rel} at {commit}: {blob.summary()}",
            )
        contents[rel] = blob.stdout.encode("utf-8")
    return contents


def resolve_tag_commit(
    adapter: GitAdapter,
    root: Path,
    version: str,
    *,
    env: Mapping[str, str],
) -> tuple[str, str]:
    """Resolve vX.Y.Z then X.Y.Z to a commit matching HEAD."""
    if not adapter.is_repo(root, env=env):
        raise ReleaseSourceError(
            "source_tag_missing",
            "project is not a git repository; initialize Git and tag a release first",
        )
    head = adapter.rev_parse(root, env=env)
    if not head:
        raise ReleaseSourceError("source_tag_missing", "cannot resolve HEAD commit")
    candidates = release_tag_candidates(version)
    for candidate in candidates:
        if not adapter.tag_exists(root, candidate, env=env):
            continue
        tag_commit = adapter.tag_commit(root, candidate, env=env)
        if not tag_commit:
            raise ReleaseSourceError(
                "source_tag_unresolved",
                f"cannot resolve the commit for git tag {candidate}",
            )
        if tag_commit != head:
            raise ReleaseSourceError(
                "source_tag_mismatch",
                f"git tag {candidate} points at {tag_commit[:12]} but HEAD is "
                f"{head[:12]}; check out the tagged commit or create a tag at HEAD",
                details={"tag": candidate, "tag_commit": tag_commit, "head": head},
            )
        return candidate, tag_commit
    raise ReleaseSourceError(
        "source_tag_missing",
        f"git tag for release {version} not found "
        f"(expected v{version} or {version}); create it with `git tag v{version}`",
    )


def resolve_release_source(
    config_env: Mapping[str, str],
    git_executable: str | None,
    root: Path,
    version: str,
) -> ReleaseSource:
    if not git_executable:
        raise ReleaseSourceError(
            "git_missing",
            "git is required for strict --release builds",
        )
    env = minimal_env(config_env)
    adapter = GitAdapter(git_executable, env=env)
    if not adapter.is_available():
        raise ReleaseSourceError("git_missing", "git executable not found")
    tag, commit = resolve_tag_commit(adapter, root, version, env=env)
    if adapter.is_work_tree_dirty(root, env=env):
        raise ReleaseSourceError(
            "release_worktree_dirty",
            "git work tree has uncommitted changes; strict --release requires a clean "
            "working tree matching the tagged commit",
        )
    files = snapshot_commit_files(adapter, root, commit, env=env)
    if "lux.lock" not in files:
        raise ReleaseSourceError(
            "release_lock_missing",
            "lux.lock is not tracked at the release commit (run `nvim-forge sync` "
            "and commit lux.lock before releasing)",
        )
    lock_sha = hashlib.sha256(files["lux.lock"]).hexdigest()
    return ReleaseSource(tag=tag, commit=commit, files=files, lock_sha256=lock_sha)


def revalidate_release_source(
    config_env: Mapping[str, str],
    git_executable: str | None,
    root: Path,
    source: ReleaseSource,
    version: str,
) -> None:
    if not git_executable:
        raise ReleaseSourceError("git_missing", "git is required for strict --release builds")
    env = minimal_env(config_env)
    adapter = GitAdapter(git_executable, env=env)
    if not adapter.is_available():
        raise ReleaseSourceError("git_missing", "git executable not found")
    tag, commit = resolve_tag_commit(adapter, root, version, env=env)
    if tag != source.tag or commit != source.commit:
        raise ReleaseSourceError(
            "release_source_changed",
            f"release reference changed during build: was {source.tag}@{source.commit[:12]}, "
            f"now {tag}@{commit[:12]}; refusing to write artifacts",
        )
    if adapter.is_work_tree_dirty(root, env=env):
        raise ReleaseSourceError(
            "release_source_changed",
            "working tree became dirty during strict release build; refusing to write artifacts",
        )


def materialize_snapshot(files: Mapping[str, bytes], destination: Path) -> None:
    destination.mkdir(parents=True, exist_ok=True)
    root = destination.resolve()
    for rel, payload in sorted(files.items()):
        validated = validate_relative_path(rel)
        target = root / validated
        if not target.resolve().is_relative_to(root):
            raise ReleaseSourceError(
                "release_source_unsafe_path",
                f"tracked path escapes snapshot root: {rel!r}",
            )
        target.parent.mkdir(parents=True, exist_ok=True)
        if target.is_symlink() or target.exists():
            raise ReleaseSourceError(
                "release_source_unsafe_path",
                f"refusing to overwrite snapshot path: {rel}",
            )
        target.write_bytes(payload)


def _runtime_paths(files: Mapping[str, bytes]) -> list[str]:
    selected: list[str] = []
    for rel in sorted(files):
        if (
            rel.startswith(("lua/", "plugin/"))
            or (rel.startswith("doc/") and rel.endswith(".txt") and rel.count("/") == 1)
            or rel in {"README.md", "LICENSE", "LICENSE.md", "LICENSE.txt"}
        ):
            selected.append(rel)
    return selected


def build_commit_source_archive(
    source: ReleaseSource,
    *,
    epoch: int | None = None,
) -> bytes:
    resolved_epoch = epoch
    if resolved_epoch is None:
        raw = os.environ.get("SOURCE_DATE_EPOCH", "")
        resolved_epoch = int(raw) if raw.isdigit() else DEFAULT_SOURCE_MTIME
    raw_buffer = io.BytesIO()
    with (
        gzip.GzipFile(filename="", mode="wb", fileobj=raw_buffer, mtime=0) as gz,
        tarfile.open(fileobj=gz, mode="w", format=tarfile.PAX_FORMAT) as archive,
    ):
        for rel in _runtime_paths(source.files):
            payload = source.files[rel]
            info = tarfile.TarInfo(rel)
            info.size = len(payload)
            info.mtime = resolved_epoch
            info.mode = 0o644
            info.uid = 0
            info.gid = 0
            info.uname = ""
            info.gname = ""
            archive.addfile(info, io.BytesIO(payload))
    return raw_buffer.getvalue()


__all__ = [
    "ReleaseSource",
    "ReleaseSourceError",
    "build_commit_source_archive",
    "materialize_snapshot",
    "release_tag_candidates",
    "resolve_release_source",
    "resolve_tag_commit",
    "revalidate_release_source",
    "snapshot_commit_files",
]
