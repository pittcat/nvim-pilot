"""Release artifact validation, manifest generation and transactional dist writes."""

from __future__ import annotations

import contextlib
import hashlib
import json
import os
import re
import tempfile
from pathlib import Path
from typing import Any

from nvim_forge import __version__
from nvim_forge.paths import atomic_write_bytes

ARTIFACT_MANIFEST_SCHEMA = "nvim-forge-artifacts/v1"


class DistTransactionError(Exception):
    """Structured dist transaction failure translated by the build workflow."""

    def __init__(self, code: str, message: str, *, stage_detail: str | None = None) -> None:
        super().__init__(message)
        self.code = code
        self.message = message
        self.stage_detail = stage_detail


def normalize_rockspec(text: str) -> str:
    """Sort generated module entries so repeated builds are byte-deterministic.

    Lux emits builtin module tables in hash-map order, which changes between
    runs; Lua table ordering is not semantically significant.
    """
    pattern = re.compile(r"(modules\s*=\s*\{\n)(.*?)(\n\t\},)", re.S)

    def sort_modules(match: re.Match[str]) -> str:
        lines = [line for line in match.group(2).splitlines() if line.strip()]
        if any(line.rstrip().endswith(("{", "}")) for line in lines):
            return match.group(0)
        return match.group(1) + "\n".join(sorted(lines)) + match.group(3)

    return pattern.sub(sort_modules, text, count=1)


def validate_rockspec_text(
    text: str,
    *,
    package: str,
    version: str,
    tag: str,
    modules: dict[str, str],
    runtime_rocks: list[str],
    test_dependency_names: list[str],
) -> tuple[list[str], bool]:
    """Validate a generated rockspec, returning (problems, owner_placeholder)."""
    problems: list[str] = []
    if 'rockspec_format = "3.1"' not in text:
        problems.append("rockspec_format is not 3.1")
    if f'package = "{package}"' not in text:
        problems.append(f"package name does not match {package!r}")
    if f'version = "{version}-1"' not in text:
        problems.append(f"version does not match {version}-1")
    if "$(REF)" in text:
        problems.append("source URL still contains unresolved $(REF)")
    tag_markers = (f"/tags/{tag}.tar.gz", f'tag = "{tag}"')
    if not any(marker in text for marker in tag_markers):
        problems.append(f"source tag {tag!r} is not present in the rockspec source")
    modules_block = re.search(r"modules\s*=\s*\{(.*?)\}", text, re.S)
    if not modules_block:
        problems.append("build.modules block is missing")
    else:
        for rel_path in sorted(set(modules.values())):
            if f'"{rel_path}"' not in modules_block.group(1):
                problems.append(f"rock spec modules do not install {rel_path}")
    dependencies_match = re.search(r"\ndependencies\s*=\s*\{(.*?)\}", text, re.S)
    deps_block = dependencies_match.group(1) if dependencies_match else ""
    for name in runtime_rocks:
        if not re.search(rf"(?<![A-Za-z0-9_-]){re.escape(name)}(?![A-Za-z0-9_-])", deps_block):
            problems.append(f"runtime dependency {name!r} is missing from rockspec dependencies")
    for name in test_dependency_names:
        if re.search(rf"(?<![A-Za-z0-9_-]){re.escape(name)}(?![A-Za-z0-9_-])", deps_block):
            problems.append(f"test dependency {name!r} leaked into rockspec dependencies")
    return problems, "OWNER" in text


def write_dist_artifacts(
    root: Path,
    *,
    package: str,
    version: str,
    rock_version: str,
    lua_version: str,
    publishable: bool,
    restrictions: list[str],
    rockspec_bytes: bytes,
    source_bytes: bytes,
    force: bool,
    extra_manifest: dict[str, Any] | None = None,
) -> tuple[list[dict[str, Any]], bytes]:
    """Validate, prepare and atomically commit dist/ artifacts and manifest."""
    dist = root / "dist"
    if os.path.lexists(dist):
        if dist.is_symlink():
            raise DistTransactionError("build_path_unsafe", "dist must not be a symlink")
        if not dist.is_dir():
            raise DistTransactionError("build_path_unsafe", "dist exists and is not a directory")
    rockspec_name = f"{package}-{version}-1.rockspec"
    source_name = f"{package}-{version}.tar.gz"
    payloads: list[tuple[str, str, bytes]] = [
        (rockspec_name, "luarocks-rockspec", rockspec_bytes),
        (source_name, "source-archive", source_bytes),
    ]
    artifact_entries: list[dict[str, Any]] = []
    for name, purpose, payload in payloads:
        artifact_entries.append(
            {
                "name": name,
                "version": version,
                "sha256": hashlib.sha256(payload).hexdigest(),
                "size": len(payload),
                "purpose": purpose,
                "path": f"dist/{name}",
                "publishable": publishable if purpose == "luarocks-rockspec" else True,
            }
        )
    manifest_doc: dict[str, Any] = {
        "schema_version": ARTIFACT_MANIFEST_SCHEMA,
        "generator": f"nvim-forge {__version__}",
        "package": package,
        "project_name": root.name,
        "version": version,
        "rock_version": rock_version,
        "lua_version": lua_version,
        "luarocks_publishable": publishable,
        "restrictions": list(restrictions),
        "artifacts": artifact_entries,
    }
    if extra_manifest:
        manifest_doc.update(extra_manifest)
    manifest_bytes = (json.dumps(manifest_doc, indent=2, ensure_ascii=False) + "\n").encode("utf-8")

    conflicts: list[str] = []
    operations: list[tuple[Path, bytes, bool]] = []
    for name, _purpose, payload in payloads:
        target = dist / name
        if os.path.lexists(target):
            if target.is_symlink() or not target.is_file():
                raise DistTransactionError(
                    "build_path_unsafe", f"refusing to replace non-file: dist/{name}"
                )
            existing = target.read_bytes()
            if existing == payload:
                operations.append((target, payload, False))
            elif force:
                operations.append((target, payload, True))
            else:
                conflicts.append(f"dist/{name}")
        else:
            operations.append((target, payload, True))
    manifest_target = dist / "manifest.json"
    manifest_existing: bytes | None = None
    if os.path.lexists(manifest_target):
        if manifest_target.is_symlink() or not manifest_target.is_file():
            raise DistTransactionError(
                "build_path_unsafe", "refusing to replace non-file: dist/manifest.json"
            )
        manifest_existing = manifest_target.read_bytes()
        if manifest_existing != manifest_bytes:
            try:
                parsed = json.loads(manifest_existing.decode("utf-8"))
                valid_manifest = (
                    isinstance(parsed, dict)
                    and parsed.get("schema_version") == ARTIFACT_MANIFEST_SCHEMA
                )
            except (UnicodeDecodeError, json.JSONDecodeError):
                valid_manifest = False
            if not valid_manifest and not force:
                raise DistTransactionError(
                    "artifact_conflict",
                    "dist/manifest.json exists and was not created by nvim-forge; "
                    "pass --force to overwrite it",
                )
            if valid_manifest and not force:
                conflicts.append("dist/manifest.json")
            else:
                operations.append((manifest_target, manifest_bytes, True))
    elif manifest_existing is None:
        operations.append((manifest_target, manifest_bytes, True))
    if conflicts:
        raise DistTransactionError(
            "artifact_conflict",
            "refusing to overwrite existing build artifacts without --force: "
            + ", ".join(sorted(conflicts)),
            stage_detail="existing artifacts differ",
        )

    dist_existed = dist.exists()
    dist.mkdir(parents=True, exist_ok=True)
    pending: list[tuple[Path, bytes, bytes | None, Path]] = []
    committed: list[tuple[Path, bytes, bool, bytes | None]] = []
    try:
        for target, payload, should_write in operations:
            if not should_write:
                continue
            fd, temp_name = tempfile.mkstemp(prefix=f".{target.name}.tmp-", dir=str(dist))
            temp = Path(temp_name)
            try:
                with os.fdopen(fd, "wb") as handle:
                    handle.write(payload)
                    handle.flush()
                    os.fsync(handle.fileno())
            except BaseException:
                temp.unlink(missing_ok=True)
                raise
            backup = target.read_bytes() if os.path.lexists(target) else None
            pending.append((target, payload, backup, temp))
        for target, payload, backup, temp in pending:
            existed = backup is not None
            os.replace(temp, target)
            committed.append((target, payload, existed, backup))
    except Exception as exc:
        for target, payload, existed, backup in reversed(committed):
            try:
                if target.is_symlink() or not target.is_file():
                    continue
                if (
                    hashlib.sha256(target.read_bytes()).hexdigest()
                    != hashlib.sha256(payload).hexdigest()
                ):
                    continue
                if existed and backup is not None:
                    atomic_write_bytes(target, backup, overwrite=True)
                else:
                    target.unlink(missing_ok=True)
            except OSError:
                continue
        for _target, _payload, _backup, temp in pending:
            temp.unlink(missing_ok=True)
        if not dist_existed and dist.is_dir():
            with contextlib.suppress(OSError):
                dist.rmdir()
        raise DistTransactionError(
            "artifact_write_failed",
            f"failed to write build artifacts: {exc}",
            stage_detail=f"artifact write failed: {exc}",
        ) from exc
    finally:
        for _target, _payload, _backup, temp in pending:
            temp.unlink(missing_ok=True)
    return artifact_entries, manifest_bytes
