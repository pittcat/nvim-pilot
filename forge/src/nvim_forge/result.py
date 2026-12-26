"""Structured result model shared by workflows and the CLI."""

from __future__ import annotations

from dataclasses import dataclass, field
from typing import Any, Literal

from nvim_forge.errors import EXIT_OK, ForgeError

SCHEMA_VERSION = "nvim-forge/v1"

DiagnosticLevel = Literal["info", "warning", "error"]


@dataclass(frozen=True)
class Diagnostic:
    """A non-fatal message attached to a command result."""

    level: DiagnosticLevel
    code: str
    message: str

    def to_dict(self) -> dict[str, str]:
        return {"level": self.level, "code": self.code, "message": self.message}


@dataclass
class Result[T]:
    """Outcome returned by every workflow function.

    Workflows never print or exit; they return a Result and let the CLI
    render it (human text or versioned JSON).
    """

    data: T | None = None
    diagnostics: list[Diagnostic] = field(default_factory=list)
    exit_code: int = EXIT_OK
    message: str | None = None

    @property
    def ok(self) -> bool:
        return self.exit_code == EXIT_OK

    def add_diagnostic(self, level: DiagnosticLevel, code: str, message: str) -> None:
        self.diagnostics.append(Diagnostic(level=level, code=code, message=message))

    def to_payload(self) -> dict[str, Any]:
        return {
            "schema_version": SCHEMA_VERSION,
            "status": "ok" if self.ok else "error",
            "message": self.message,
            "data": self.data,
            "diagnostics": [item.to_dict() for item in self.diagnostics],
        }


def success_payload(command: str, result: Result[Any]) -> dict[str, Any]:
    """Build the single versioned JSON document emitted for a workflow result."""
    return {
        "schema_version": SCHEMA_VERSION,
        "command": command,
        "status": "ok" if result.ok else "error",
        "error": None,
        "data": result.data,
        "diagnostics": [item.to_dict() for item in result.diagnostics],
        "message": result.message,
    }


def error_payload(command: str, error: ForgeError) -> dict[str, Any]:
    """Build the single versioned JSON document emitted for a CLI error."""
    return {
        "schema_version": SCHEMA_VERSION,
        "command": command,
        "status": "error",
        "data": None,
        "diagnostics": [],
        "error": error.to_dict(),
        "message": None,
    }
