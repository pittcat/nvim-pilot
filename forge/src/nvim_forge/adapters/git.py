"""Git adapter: explicit argv, no credential prompts, structured results."""

from __future__ import annotations

from collections.abc import Mapping
from pathlib import Path

from nvim_forge.adapters.base import Adapter, CommandResult
from nvim_forge.adapters.runner import CommandRunner


class GitAdapter(Adapter):
    name = "git"

    def __init__(
        self,
        executable: str | None,
        *,
        runner: CommandRunner | None = None,
        env: Mapping[str, str] | None = None,
        timeout: float = 120.0,
    ) -> None:
        self.executable = executable
        self.runner = runner or CommandRunner()
        self.env = dict(env) if env is not None else None
        self.timeout = timeout

    def is_available(self) -> bool:
        if not self.executable:
            return False
        return self.runner.resolve(self.executable, env=self.env) is not None

    def _run(
        self,
        cwd: Path,
        args: list[str],
        *,
        env: Mapping[str, str] | None = None,
        timeout: float | None = None,
    ) -> CommandResult:
        if not self.executable:
            return CommandResult(
                argv=("git", *args),
                returncode=127,
                stderr="git executable not resolved",
                failure_kind="missing_executable",
            )
        # Never allow interactive credential prompts in automated runs.
        merged: dict[str, str] = dict(env if env is not None else (self.env or {}))
        merged.setdefault("GIT_TERMINAL_PROMPT", "0")
        return self.runner.run(
            [self.executable, *args],
            cwd=cwd,
            env=merged or None,
            timeout=timeout if timeout is not None else self.timeout,
        )

    def version(self) -> str | None:
        result = self.runner.run(
            [self.executable or "git", "--version"],
            env=self.env,
            timeout=20,
        )
        if not result.ok:
            return None
        return result.stdout.strip()

    def compatibility(self) -> tuple[bool, str | None]:
        return (self.version() is not None), None

    def init(self, cwd: Path, *, env: Mapping[str, str] | None = None) -> CommandResult:
        return self._run(cwd, ["init", "-q"], env=env)

    def is_repo(self, cwd: Path, *, env: Mapping[str, str] | None = None) -> bool:
        result = self._run(cwd, ["rev-parse", "--is-inside-work-tree"], env=env, timeout=20)
        return result.ok and result.stdout.strip() == "true"

    def rev_parse(self, cwd: Path, *, env: Mapping[str, str] | None = None) -> str | None:
        result = self._run(cwd, ["rev-parse", "HEAD"], env=env, timeout=20)
        if not result.ok:
            return None
        return result.stdout.strip() or None

    def status_porcelain(self, cwd: Path, *, env: Mapping[str, str] | None = None) -> CommandResult:
        return self._run(cwd, ["status", "--porcelain"], env=env, timeout=30)

    def tag_exists(self, cwd: Path, tag: str, *, env: Mapping[str, str] | None = None) -> bool:
        if not tag or tag.startswith("-") or "\n" in tag or "\r" in tag or "\x00" in tag:
            return False
        result = self._run(
            cwd,
            ["rev-parse", "-q", "--verify", f"refs/tags/{tag}"],
            env=env,
            timeout=20,
        )
        return result.ok

    def tag_commit(
        self, cwd: Path, tag: str, *, env: Mapping[str, str] | None = None
    ) -> str | None:
        if not tag or tag.startswith("-") or "\n" in tag or "\r" in tag or "\x00" in tag:
            return None
        result = self._run(
            cwd,
            ["rev-parse", "-q", "--verify", f"refs/tags/{tag}^{{commit}}"],
            env=env,
            timeout=20,
        )
        if not result.ok:
            return None
        return result.stdout.strip() or None

    def is_work_tree_dirty(self, cwd: Path, *, env: Mapping[str, str] | None = None) -> bool:
        result = self.status_porcelain(cwd, env=env)
        return result.ok and bool(result.stdout.strip())

    def list_tree(
        self, cwd: Path, commit: str, *, env: Mapping[str, str] | None = None
    ) -> CommandResult:
        """List tracked entries at an exact commit without touching the worktree."""
        if not commit or commit.startswith("-") or any(ch in commit for ch in "\r\n\x00"):
            return CommandResult(
                argv=("git", "ls-tree", commit),
                returncode=2,
                stderr="invalid commit reference",
                failure_kind="invalid_argv",
            )
        return self._run(cwd, ["ls-tree", "-r", "-z", "--full-tree", commit], env=env, timeout=120)

    def read_blob(
        self, cwd: Path, blob: str, *, env: Mapping[str, str] | None = None
    ) -> CommandResult:
        """Read a Git blob by object id."""
        if not blob or blob.startswith("-") or any(ch in blob for ch in "\r\n\x00"):
            return CommandResult(
                argv=("git", "cat-file", blob),
                returncode=2,
                stderr="invalid blob reference",
                failure_kind="invalid_argv",
            )
        return self._run(cwd, ["cat-file", "blob", blob], env=env, timeout=120)

    def clone(
        self,
        url: str,
        target: Path,
        *,
        depth: int | None = None,
        env: Mapping[str, str] | None = None,
    ) -> CommandResult:
        args = ["clone", "--quiet"]
        if depth is not None:
            args.extend(["--depth", str(depth)])
        args.extend(["--", url, str(target)])
        return self._run(target.parent, args, env=env)
