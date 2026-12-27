"""Adapter boundary: external programs are invoked here, not in business logic."""

from __future__ import annotations

from abc import ABC, abstractmethod
from dataclasses import dataclass, field


@dataclass(frozen=True)
class CommandResult:
    """Structured outcome of an external command invocation."""

    argv: tuple[str, ...]
    returncode: int
    stdout: str = ""
    stderr: str = ""
    timed_out: bool = False
    duration_seconds: float = 0.0
    failure_kind: str | None = None
    extra: dict[str, str] = field(default_factory=dict)
    cleanup_confirmed: bool | None = None
    pgid: int | None = None

    @property
    def ok(self) -> bool:
        return self.returncode == 0 and not self.timed_out and self.failure_kind is None

    def summary(self, *, max_chars: int = 400) -> str:
        """Reproducible one-line description without environment dumps."""
        text = (self.stderr or self.stdout).strip().replace("\n", " ")
        if len(text) > max_chars:
            text = text[:max_chars] + "..."
        reason = self.failure_kind or f"exit {self.returncode}"
        return text or reason


class Adapter(ABC):
    """Base class for tool adapters."""

    name: str

    @abstractmethod
    def is_available(self) -> bool:
        """Return whether the backing executable is resolvable."""
