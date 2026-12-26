"""Version parsing helpers for external tools."""

from __future__ import annotations

import re

_VERSION_RE = re.compile(r"(\d+)\.(\d+)(?:\.(\d+))?")


def parse_version(text: str) -> tuple[int, int, int] | None:
    """Parse the first ``major.minor[.patch]`` found in ``text``."""
    match = _VERSION_RE.search(text)
    if not match:
        return None
    return (int(match.group(1)), int(match.group(2)), int(match.group(3) or 0))


def version_at_least(version: tuple[int, int, int], minimum: tuple[int, int, int]) -> bool:
    return version >= minimum


def format_version(version: tuple[int, int, int]) -> str:
    return ".".join(str(part) for part in version)
