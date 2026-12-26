"""Subprocess execution: argv lists only, explicit cwd/env/timeout, no shell."""

from __future__ import annotations

import contextlib
import os
import signal
import subprocess
import sys
import time
from collections.abc import Callable, Mapping, Sequence
from pathlib import Path
from typing import TextIO, cast

from nvim_forge.adapters.base import CommandResult

# Minimal environment keys passed to child processes. Secrets (tokens, keys)
# and unrelated user configuration are intentionally excluded.
SAFE_ENV_KEYS = (
    "PATH",
    "HOME",
    "USERPROFILE",
    "USER",
    "LOGNAME",
    "USERNAME",
    "SYSTEMROOT",
    "SYSTEMDRIVE",
    "COMSPEC",
    "PATHEXT",
    "TMPDIR",
    "TMP",
    "TEMP",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "TERM",
    "NO_COLOR",
    "XDG_CACHE_HOME",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_RUNTIME_DIR",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "ALL_PROXY",
    "NO_PROXY",
    "http_proxy",
    "https_proxy",
    "all_proxy",
    "no_proxy",
    "NVIM_FORGE_UPDATE_SCREENSHOTS",
)


def minimal_env(
    base: Mapping[str, str] | None = None,
    extra: Mapping[str, str] | None = None,
) -> dict[str, str]:
    """Build a minimal child environment from the current process environment."""
    source = base if base is not None else os.environ
    env: dict[str, str] = {}
    for key in SAFE_ENV_KEYS:
        value = source.get(key)
        if value is None and os.name == "nt":
            value = source.get(key.lower()) or source.get(key.upper())
        if value:
            env[key] = value
    if extra:
        for key, value in extra.items():
            env[key] = value
    return env


def _terminate_process_tree(proc: subprocess.Popen[str]) -> None:
    """Kill the child and its descendants using platform-specific mechanisms."""
    if os.name == "nt":  # pragma: no cover - exercised on Windows CI
        with contextlib.suppress(OSError, subprocess.TimeoutExpired):
            subprocess.run(  # noqa: S603
                ["taskkill", "/F", "/T", "/PID", str(proc.pid)],  # noqa: S607
                capture_output=True,
                timeout=10,
                check=False,
            )
    else:
        with contextlib.suppress(ProcessLookupError, PermissionError, OSError):
            os.killpg(os.getpgid(proc.pid), signal.SIGKILL)
    with contextlib.suppress(OSError):
        proc.kill()
    with contextlib.suppress(subprocess.TimeoutExpired):  # pragma: no cover - stubborn child
        proc.wait(timeout=5)


class CommandRunner:
    """Runs external commands without a shell and with bounded lifetime."""

    def __init__(
        self,
        *,
        default_env: Mapping[str, str] | None = None,
        which=None,
    ) -> None:
        self._default_env = dict(default_env) if default_env is not None else None
        self._which = which

    def _resolve(self, executable: str, env: Mapping[str, str]) -> str | None:
        if self._which is not None:
            return str(self._which(executable, path=env.get("PATH", "")))
        import shutil

        return shutil.which(executable, path=env.get("PATH", ""))

    def resolve(self, executable: str, env: Mapping[str, str] | None = None) -> str | None:
        full_env = self._prepare_env(env)
        return self._resolve(executable, full_env)

    def _prepare_env(self, env: Mapping[str, str] | None) -> dict[str, str]:
        if env is not None:
            return dict(env)
        if self._default_env is not None:
            return dict(self._default_env)
        return minimal_env()

    def run(
        self,
        argv: Sequence[str],
        *,
        cwd: str | os.PathLike[str] | None = None,
        env: Mapping[str, str] | None = None,
        timeout: float | None = None,
        stream: bool = False,
        stdout_stream: TextIO | None = None,
        stderr_stream: TextIO | None = None,
        stdin_text: str | None = None,
        inherit_stdio: bool = False,
    ) -> CommandResult:
        """Run ``argv`` and return a structured result.

        Scheduled flags like ``--json`` are passed by callers as separate list
        items; shell metacharacters are passed literally, never interpreted.
        """
        args = [str(item) for item in argv]
        if not args:
            return CommandResult(
                argv=(),
                returncode=2,
                stderr="empty command",
                failure_kind="invalid_argv",
            )
        full_env = self._prepare_env(env)
        executable = args[0]
        resolved = self._resolve(executable, full_env)
        if resolved is None:
            return CommandResult(
                argv=tuple(args),
                returncode=127,
                stderr=f"executable not found: {executable}",
                failure_kind="missing_executable",
            )
        args[0] = resolved
        if "\x00" in "".join(args) or (stdin_text is not None and "\x00" in stdin_text):
            return CommandResult(
                argv=tuple(args),
                returncode=2,
                stderr="arguments must not contain NUL bytes",
                failure_kind="invalid_argv",
            )

        popen_kwargs: dict[str, object] = {
            "args": args,
            "cwd": str(Path(cwd)) if cwd is not None else None,
            "env": full_env,
            "text": True,
            "encoding": "utf-8",
            "errors": "replace",
        }
        if inherit_stdio:
            popen_kwargs["stdin"] = None
            popen_kwargs["stdout"] = None
            popen_kwargs["stderr"] = None
        else:
            popen_kwargs["stdin"] = (
                subprocess.PIPE if stdin_text is not None else subprocess.DEVNULL
            )
        if os.name == "nt":  # pragma: no cover - Windows branch
            popen_kwargs["creationflags"] = subprocess.CREATE_NEW_PROCESS_GROUP
        else:
            popen_kwargs["start_new_session"] = True

        if inherit_stdio:
            pass
        elif stream:
            popen_kwargs["stdout"] = stdout_stream if stdout_stream is not None else sys.stdout
            popen_kwargs["stderr"] = stderr_stream if stderr_stream is not None else sys.stderr
        else:
            popen_kwargs["stdout"] = subprocess.PIPE
            popen_kwargs["stderr"] = subprocess.PIPE

        started = time.monotonic()
        try:
            popen_factory = cast(Callable[..., subprocess.Popen[str]], subprocess.Popen)
            proc = popen_factory(**popen_kwargs)
        except PermissionError:
            return CommandResult(
                argv=tuple(args),
                returncode=126,
                stderr=f"permission denied executing: {executable}",
                failure_kind="not_executable",
            )
        except OSError as exc:
            return CommandResult(
                argv=tuple(args),
                returncode=127,
                stderr=f"failed to execute: {executable}: {exc.strerror or exc}",
                failure_kind="exec_failed",
            )

        timed_out = False
        try:
            out, err = proc.communicate(input=stdin_text, timeout=timeout)
        except subprocess.TimeoutExpired:
            timed_out = True
            _terminate_process_tree(proc)
            try:
                out, err = proc.communicate(timeout=5)
            except (subprocess.TimeoutExpired, ValueError):  # pragma: no cover
                out, err = None, None
        except KeyboardInterrupt:
            _terminate_process_tree(proc)
            raise
        duration = time.monotonic() - started
        returncode = proc.returncode if proc.returncode is not None else -9
        stderr_text = err or "" if isinstance(err, str) else ""
        stdout_text = out or "" if isinstance(out, str) else ""
        if timed_out:
            marker = f"command timed out after {timeout}s"
            stderr_text = f"{stderr_text}\n{marker}".strip() if stderr_text else marker
        return CommandResult(
            argv=tuple(args),
            returncode=returncode,
            stdout=stdout_text,
            stderr=stderr_text,
            timed_out=timed_out,
            duration_seconds=duration,
            failure_kind="timeout" if timed_out else None,
        )
