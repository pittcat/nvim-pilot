"""Safe path and name utilities for scaffolding.

Rules enforced here:

* Project names are single path components; no separators or traversal.
* Windows reserved device names and trailing dots/spaces are rejected.
* Generated relative paths can never escape their root, including via symlinks.
* Existing targets (including dangling symlinks) are never overwritten.
"""

from __future__ import annotations

import contextlib
import os
import tempfile
from collections.abc import Generator
from contextlib import contextmanager
from pathlib import Path

from nvim_forge.errors import PathSafetyError, ProjectExistsError

WINDOWS_RESERVED_NAMES = frozenset(
    {"CON", "PRN", "AUX", "NUL"}
    | {f"COM{i}" for i in range(1, 10)}
    | {f"LPT{i}" for i in range(1, 10)}
)
WINDOWS_ILLEGAL_CHARS = frozenset('<>:"|?*\\/')
MAX_NAME_LENGTH = 100


def _has_control_chars(value: str) -> bool:
    return any(ord(ch) < 0x20 or ord(ch) == 0x7F for ch in value)


def validate_project_name(name: str) -> str:
    """Validate and return a project name (single safe path component)."""
    if not isinstance(name, str):
        raise PathSafetyError("project name must be a string")
    if not name:
        raise PathSafetyError("project name must not be empty")
    if len(name) > MAX_NAME_LENGTH:
        raise PathSafetyError(f"project name must be at most {MAX_NAME_LENGTH} characters")
    if name in {".", ".."}:
        raise PathSafetyError("project name must not be '.' or '..'")
    if "/" in name or "\\" in name or os.sep in name or (os.altsep and os.altsep in name):
        raise PathSafetyError(
            "project name must not contain path separators",
            hint="Pass the parent directory with --path instead.",
        )
    if ".." in name:
        raise PathSafetyError("project name must not contain '..'")
    if _has_control_chars(name):
        raise PathSafetyError("project name must not contain control characters")
    if name.endswith(".") or name.endswith(" "):
        raise PathSafetyError("project name must not end with a dot or space")
    if name.startswith(" ") or name.startswith("."):
        raise PathSafetyError("project name must not start with a space or dot")
    for ch in name:
        if ch in WINDOWS_ILLEGAL_CHARS:
            raise PathSafetyError(f"project name contains illegal character: {ch!r}")
        if not (ch.isalnum() or ch in {"_", "-", "."}):
            raise PathSafetyError(
                f"project name contains unsupported character: {ch!r}",
                hint="Use letters, digits, '.', '_' or '-'.",
            )
    stem = name.split(".", 1)[0].upper()
    if stem in WINDOWS_RESERVED_NAMES or name.upper() in WINDOWS_RESERVED_NAMES:
        raise PathSafetyError(f"project name {name!r} is a reserved name on Windows")
    return name


def _lexists(path: Path) -> bool:
    return os.path.lexists(path)


def resolve_target_directory(base: str | os.PathLike[str], name: str) -> Path:
    """Resolve ``base/name`` and refuse to reuse an existing target."""
    validate_project_name(name)
    base_path = Path(base).expanduser()
    if not base_path.exists():
        raise PathSafetyError(f"target parent directory does not exist: {base_path}")
    if not base_path.is_dir():
        raise PathSafetyError(f"target parent is not a directory: {base_path}")
    resolved_base = base_path.resolve()
    target = resolved_base / name
    if _lexists(target):
        raise ProjectExistsError(
            f"target already exists: {target}",
            hint="Choose another name or directory; nvim-forge never overwrites existing projects.",
        )
    if not target.resolve().is_relative_to(resolved_base):
        raise PathSafetyError("target path escapes the selected parent directory")
    return target


def validate_relative_path(relative: str | os.PathLike[str]) -> Path:
    """Validate a portable relative path (used for template output manifests)."""
    raw = str(relative)
    if not raw:
        raise PathSafetyError("relative path must not be empty")
    if _has_control_chars(raw) or "\x00" in raw:
        raise PathSafetyError("relative path must not contain control characters")
    if "\\" in raw:
        raise PathSafetyError(f"relative path must use '/' separators: {raw!r}")
    if raw.startswith("/") or raw.startswith("~"):
        raise PathSafetyError(f"relative path must not be absolute: {raw!r}")
    parts = raw.split("/")
    for part in parts:
        if part in {"", ".", ".."}:
            raise PathSafetyError(f"relative path contains unsafe component: {raw!r}")
        if part.endswith(".") or part.endswith(" "):
            raise PathSafetyError(f"path component must not end with dot or space: {part!r}")
        if any(ch in WINDOWS_ILLEGAL_CHARS for ch in part):
            raise PathSafetyError(f"path component contains illegal character: {part!r}")
        stem = part.split(".", 1)[0].upper()
        if stem in WINDOWS_RESERVED_NAMES or part.upper() in WINDOWS_RESERVED_NAMES:
            raise PathSafetyError(f"path component is a reserved name: {part!r}")
    return Path(*parts)


def _assert_no_symlink_components(root: Path, relative: Path) -> None:
    current = root
    for part in relative.parts:
        current = current / part
        if current.is_symlink():
            raise PathSafetyError(
                f"refusing to write through symlink: {relative}",
                hint="Remove the symlink or choose a different target.",
            )


def safe_join(root: str | os.PathLike[str], relative: str | os.PathLike[str]) -> Path:
    """Join a validated relative path under ``root`` without escaping it."""
    root_path = Path(root).resolve()
    rel = validate_relative_path(relative)
    candidate = (root_path / rel).resolve()
    if not candidate.is_relative_to(root_path):
        raise PathSafetyError(f"path escapes project root: {relative}")
    if rel.is_absolute():
        raise PathSafetyError(f"path must be relative: {relative}")
    _assert_no_symlink_components(root_path, rel)
    return root_path / rel


def ensure_within_root(root: str | os.PathLike[str], candidate: str | os.PathLike[str]) -> Path:
    """Ensure an already-built candidate path stays inside ``root``."""
    root_path = Path(root).resolve()
    target = Path(candidate)
    if not target.is_absolute():
        target = root_path / target
    resolved = target.resolve()
    if not resolved.is_relative_to(root_path):
        raise PathSafetyError(f"path escapes project root: {candidate}")
    return resolved


def atomic_write_bytes(
    path: str | os.PathLike[str], data: bytes, *, overwrite: bool = True
) -> Path:
    """Write ``data`` through an exclusively created sibling temp file descriptor.

    Replacement never follows a symlink at ``path``: ``os.replace`` swaps the
    directory entry itself. When ``overwrite`` is false, the destination is
    published with a hard link so an existing file (including a dangling
    symlink) is never replaced and no partial file becomes visible.
    """
    target = Path(path)
    fd, temp_name = tempfile.mkstemp(prefix=f".{target.name}.tmp-", dir=str(target.parent))
    temp = Path(temp_name)
    try:
        with os.fdopen(fd, "wb") as handle:
            handle.write(data)
            handle.flush()
            os.fsync(handle.fileno())
        if overwrite:
            os.replace(temp, target)
        else:
            try:
                os.link(temp, target)
            except FileExistsError as exc:
                raise ProjectExistsError(
                    f"refusing to overwrite existing file: {target}",
                ) from exc
            except OSError as exc:
                raise PathSafetyError(f"cannot publish new file {target}: {exc}") from exc
            temp.unlink()
    except BaseException:
        with contextlib.suppress(OSError):
            temp.unlink()
        raise
    return target


@contextmanager
def temporary_directory(
    *, prefix: str = "nvim-forge-", keep: bool = False
) -> Generator[Path, None, None]:
    """Create a temporary directory that is removed unless ``keep`` is true."""
    base = Path(tempfile.mkdtemp(prefix=prefix))
    try:
        yield base
    finally:
        if not keep:
            import shutil

            shutil.rmtree(base, ignore_errors=True)
