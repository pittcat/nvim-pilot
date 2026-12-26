#!/usr/bin/env python3
"""Verify the CI workflow keeps required Linux, macOS and Windows coverage."""

from __future__ import annotations

import sys
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[2]
DEFAULT_WORKFLOW = REPO_ROOT / ".github" / "workflows" / "ci.yml"


def check_workflow(path: Path) -> list[str]:
    if not path.is_file():
        return [f"CI workflow not found: {path}"]
    text = path.read_text(encoding="utf-8")
    problems: list[str] = []
    requirements = {
        "Linux smoke matrix": ("ubuntu-latest", "smoke:", "linux-full-nvim-stable"),
        "Linux-only MCP build job": ("mcp-binary:", "nvim-pilot-linux"),
        "macOS native job": ("platform-smoke:", "macos-14", "macos-arm64"),
        "Windows native job": ("platform-smoke:", "windows-latest", "windows-x64"),
        "Platform no-MCP flow": (
            "--no-mcp",
            "--suite smoke",
            "test --suite smoke",
            "dev --headless",
        ),
        "JUnit skip gate": ("check_junit.py",),
        "Matrix consistency gate": ("check_ci_matrix.py",),
    }
    for label, needles in requirements.items():
        missing = [needle for needle in needles if needle not in text]
        if missing:
            problems.append(f"{label}: missing {', '.join(missing)}")
    if "windows-latest" in text and "macos-14" in text and "platform-smoke:" not in text:
        problems.append("platform-smoke job definition was removed")
    return problems


def main(argv: list[str]) -> int:
    path = Path(argv[1]) if len(argv) > 1 else DEFAULT_WORKFLOW
    problems = check_workflow(path)
    if problems:
        for problem in problems:
            print(f"ci matrix check failed: {problem}", file=sys.stderr)
        return 1
    print("ci matrix check: required Linux, macOS and Windows coverage present")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv))
