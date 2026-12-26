"""Unified error model and documented process exit codes."""

from __future__ import annotations

from typing import Any

EXIT_OK = 0
EXIT_ERROR = 1
EXIT_USAGE = 2
EXIT_ENVIRONMENT = 3
EXIT_TEST = 4
EXIT_BUILD = 5


class ForgeError(Exception):
    """Base class for all expected failures.

    Business layers raise these errors; the CLI layer is responsible for
    rendering them and converting them into process exit codes.
    """

    code: str = "error"
    exit_code: int = EXIT_ERROR

    def __init__(
        self,
        message: str,
        *,
        code: str | None = None,
        exit_code: int | None = None,
        hint: str | None = None,
        details: dict[str, Any] | None = None,
    ) -> None:
        super().__init__(message)
        self.message = message
        if code is not None:
            self.code = code
        if exit_code is not None:
            self.exit_code = exit_code
        self.hint = hint
        self.details = details or {}

    def to_dict(self) -> dict[str, Any]:
        payload: dict[str, Any] = {"code": self.code, "message": self.message}
        if self.hint:
            payload["hint"] = self.hint
        if self.details:
            payload["details"] = self.details
        return payload


class UsageError(ForgeError):
    """Invalid user input or CLI usage."""

    code = "usage_error"
    exit_code = EXIT_USAGE


class PathSafetyError(UsageError):
    """Unsafe or invalid path/name input."""

    code = "path_safety_error"


class ProjectExistsError(ForgeError):
    """Target already exists and overwriting is refused."""

    code = "target_exists"
    exit_code = EXIT_ERROR


class EnvironmentProblemError(ForgeError):
    """Required external environment or tooling is missing or incompatible."""

    code = "environment_error"
    exit_code = EXIT_ENVIRONMENT


class TestFailureError(ForgeError):
    """One or more generated project tests failed."""

    code = "test_failure"
    exit_code = EXIT_TEST


class BuildError(ForgeError):
    """Build or publish preparation failed."""

    code = "build_error"
    exit_code = EXIT_BUILD


class TemplateError(ForgeError):
    """Template rendering or validation failed."""

    code = "template_error"
    exit_code = EXIT_ERROR


class ScaffoldConflictError(ForgeError):
    """Init found conflicting existing files or unparseable configuration."""

    code = "scaffold_conflict"
    exit_code = EXIT_ERROR


class SkillConflictError(ForgeError):
    """Global skill install/uninstall found conflicting or unowned files."""

    code = "skill_conflict"
    exit_code = EXIT_ERROR


class NotImplementedCommandError(ForgeError):
    """Command is part of the planned contract but not implemented yet."""

    code = "not_implemented"
    exit_code = EXIT_ERROR
