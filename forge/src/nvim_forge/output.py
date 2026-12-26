"""Output interface: human text and versioned JSON, stdout vs stderr."""

from __future__ import annotations

import json
import sys
from collections.abc import Mapping
from typing import Any, TextIO

from rich.console import Console

from nvim_forge.errors import ForgeError
from nvim_forge.result import SCHEMA_VERSION, Result


def json_default(value: Any) -> Any:
    """Serialize common dataclass/path values for JSON output."""
    if isinstance(value, Mapping):
        return dict(value)
    if hasattr(value, "__fspath__"):
        return str(value)
    if hasattr(value, "__dataclass_fields__"):
        from dataclasses import asdict

        return asdict(value)
    if isinstance(value, set | frozenset):
        return sorted(value)
    raise TypeError(f"Object of type {type(value).__name__} is not JSON serializable")


class Output:
    """Renders command results.

    JSON payloads go to stdout; human diagnostics and error summaries go to
    stderr so machine protocols never mix with prose.
    """

    def __init__(
        self,
        *,
        json_mode: bool = False,
        stdout: TextIO | None = None,
        stderr: TextIO | None = None,
    ) -> None:
        self.json_mode = json_mode
        self.stdout = stdout if stdout is not None else sys.stdout
        self.stderr = stderr if stderr is not None else sys.stderr

    def _print_stdout(self, text: str) -> None:
        print(text, file=self.stdout)

    def _print_stderr(self, text: str) -> None:
        print(text, file=self.stderr)

    def emit_success(self, command: str, result: Result[Any]) -> None:
        if self.json_mode:
            payload = {
                "schema_version": SCHEMA_VERSION,
                "command": command,
                "status": "ok" if result.ok else "error",
                "error": None,
                "data": result.data,
                "diagnostics": [item.to_dict() for item in result.diagnostics],
                "message": result.message,
            }
            self._print_stdout(json.dumps(payload, ensure_ascii=False, default=json_default))
            return
        for diag in result.diagnostics:
            self._print_stderr(f"{diag.level}: {diag.code}: {diag.message}")
        if result.message:
            self._print_stdout(result.message)
        elif result.data is not None:
            self._print_stdout(
                json.dumps(result.data, ensure_ascii=False, indent=2, default=json_default)
            )

    def emit_error(self, command: str, error: ForgeError) -> None:
        if self.json_mode:
            payload = {
                "schema_version": SCHEMA_VERSION,
                "command": command,
                "status": "error",
                "data": None,
                "diagnostics": [],
                "error": error.to_dict(),
                "message": None,
            }
            self._print_stdout(json.dumps(payload, ensure_ascii=False, default=json_default))
        detail = f"error: {error.code}: {error.message}"
        if error.hint:
            detail += f"\nhint: {error.hint}"
        self._print_stderr(detail)

    def emit_human(self, text: str) -> None:
        """Write plain human output (help-like displays) to stdout."""
        self._print_stdout(text)

    def rich_console(self) -> Console:
        return Console(file=self.stdout, highlight=False, soft_wrap=True)
