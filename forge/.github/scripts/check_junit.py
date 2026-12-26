#!/usr/bin/env python3
"""Fail the CI gate when a required JUnit run has failures, errors, skips or no tests.

Any skipped test case in a required run fails the gate, so narrowing a matrix or
silently skipping a required scenario cannot turn CI green.
"""

from __future__ import annotations

import sys
import xml.etree.ElementTree as ET
from pathlib import Path


def main(paths: list[str]) -> int:
    if not paths:
        print("junit gate failed: no JUnit XML files supplied", file=sys.stderr)
        return 1
    total = failures = errors = skipped = 0
    for raw in paths:
        path = Path(raw)
        if not path.is_file():
            print(f"junit gate failed: missing report {path}", file=sys.stderr)
            return 1
        root = ET.parse(path).getroot()  # noqa: S314 - CI-generated JUnit files
        suites = [root] if root.tag == "testsuite" else list(root.iter("testsuite"))
        for suite in suites:
            total += int(suite.get("tests", "0"))
            failures += int(suite.get("failures", "0"))
            errors += int(suite.get("errors", "0"))
            skipped += int(suite.get("skipped", "0"))
    print(f"junit gate: {total} tests, {failures} failures, {errors} errors, {skipped} skipped")
    if total == 0:
        print("junit gate failed: no tests were executed", file=sys.stderr)
        return 1
    if failures or errors:
        print("junit gate failed: test failures or errors present", file=sys.stderr)
        return 1
    if skipped:
        print("junit gate failed: required tests were skipped", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
