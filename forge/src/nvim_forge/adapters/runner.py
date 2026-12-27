"""Subprocess execution: argv lists only, explicit cwd/env/timeout, no shell."""

from __future__ import annotations

import contextlib
import json
import os
import signal
import subprocess
import sys
import threading
import time
from collections.abc import Callable, Mapping, Sequence
from pathlib import Path
from typing import Any, TextIO, cast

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


INNER_CLEANUP_MARKER = "NVIM_FORGE_INNER_CLEANUP:"


class _BridgeTermination(BaseException):
    """SIGTERM from the outer bridge; run inner cleanup before exiting."""

    def __init__(self, signum: int) -> None:
        super().__init__(f"signal {signum}")
        self.signum = signum


def _group_live_pids(pgid: int) -> list[int]:
    """Non-zombie member PIDs of a dedicated child group; never group 0/1/self."""
    if pgid <= 1 or pgid == os.getpgrp():
        return []
    if os.name == "nt":  # pragma: no cover - Windows uses taskkill
        return []
    try:
        import shutil

        ps_path = shutil.which("ps") or "/bin/ps"
        out = subprocess.run(  # noqa: S603
            [ps_path, "-axo", "pgid=,stat=,pid="],
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
            text=True,
            timeout=5,
            check=False,
        ).stdout
    except (OSError, subprocess.SubprocessError):
        with contextlib.suppress(ProcessLookupError, PermissionError, OSError):
            os.killpg(pgid, 0)
            return [0]
        return []
    pids: list[int] = []
    for line in out.splitlines():
        fields = line.split()
        if len(fields) < 3:
            continue
        try:
            group = int(fields[0])
            pid = int(fields[2])
        except ValueError:
            continue
        if group == pgid and not fields[1].startswith("Z"):
            pids.append(pid)
    return pids


def _safe_owned_pgid(pgid: int) -> bool:
    return pgid > 1 and pgid != os.getpgrp()


def _terminate_process_tree(
    proc: subprocess.Popen[str],
    *,
    pgid: int | None = None,
    grace: float = 1.0,
) -> bool:
    """Terminate the child's session group (TERM grace then KILL) and reap.

    Returns True only when the process group has no live non-zombie members and
    the direct child has been reaped. Uses the pgid captured at spawn time, never
    a fresh os.getpgid on a possibly reaped PID.
    """
    target_pgid = pgid if pgid is not None else proc.pid
    confirmed = False
    if os.name == "nt":  # pragma: no cover - exercised on Windows CI
        with contextlib.suppress(OSError, subprocess.TimeoutExpired):
            subprocess.run(  # noqa: S603
                ["taskkill", "/F", "/T", "/PID", str(proc.pid)],  # noqa: S607
                capture_output=True,
                timeout=10,
                check=False,
            )
    elif _safe_owned_pgid(target_pgid):
        with contextlib.suppress(ProcessLookupError, PermissionError, OSError):
            os.killpg(target_pgid, signal.SIGTERM)
        deadline = time.monotonic() + grace
        while time.monotonic() < deadline:
            proc.poll()
            if not _group_live_pids(target_pgid):
                break
            time.sleep(0.05)
        if _group_live_pids(target_pgid):
            with contextlib.suppress(ProcessLookupError, PermissionError, OSError):
                os.killpg(target_pgid, signal.SIGKILL)
            kill_deadline = time.monotonic() + grace
            while time.monotonic() < kill_deadline:
                proc.poll()
                if not _group_live_pids(target_pgid):
                    break
                time.sleep(0.05)
        with contextlib.suppress(subprocess.TimeoutExpired):
            proc.wait(timeout=5)
        confirmed = not _group_live_pids(target_pgid) and proc.returncode is not None
    with contextlib.suppress(OSError):
        proc.kill()
    with contextlib.suppress(subprocess.TimeoutExpired):
        proc.wait(timeout=5)
    if os.name != "nt":
        confirmed = confirmed and not _group_live_pids(target_pgid)
    return confirmed and proc.returncode is not None


def _emit_inner_cleanup(pgid: int | None, confirmed: bool, returncode: int) -> None:
    line = INNER_CLEANUP_MARKER + json.dumps(
        {"pgid": pgid, "cleanup_confirmed": confirmed, "returncode": returncode}
    )
    stderr_text = f"{line}\n"
    with contextlib.suppress(OSError, ValueError):
        sys.stderr.write(stderr_text)
        sys.stderr.flush()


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
        terminated_by_signal = False
        cleanup_confirmed: bool | None = None
        pgid = proc.pid if os.name != "nt" else None
        previous_sigterm: Any | None = None
        can_handle_sigterm = (
            os.name != "nt" and threading.current_thread() is threading.main_thread()
        )
        if can_handle_sigterm:

            def _on_sigterm(signum: int, _frame: object) -> None:
                raise _BridgeTermination(signum)

            previous_sigterm = signal.signal(signal.SIGTERM, _on_sigterm)
        try:
            try:
                out, err = proc.communicate(input=stdin_text, timeout=timeout)
            except subprocess.TimeoutExpired:
                timed_out = True
                cleanup_confirmed = _terminate_process_tree(proc, pgid=pgid)
                try:
                    out, err = proc.communicate(timeout=5)
                except (subprocess.TimeoutExpired, ValueError):  # pragma: no cover
                    out, err = None, None
            except _BridgeTermination:
                terminated_by_signal = True
                cleanup_confirmed = _terminate_process_tree(proc, pgid=pgid)
                try:
                    out, err = proc.communicate(timeout=5)
                except (subprocess.TimeoutExpired, ValueError):  # pragma: no cover
                    out, err = None, None
            except KeyboardInterrupt:
                _terminate_process_tree(proc, pgid=pgid)
                raise
        finally:
            if previous_sigterm is not None:
                signal.signal(signal.SIGTERM, previous_sigterm)
        if terminated_by_signal:
            returncode = proc.returncode if proc.returncode is not None else -15
            _emit_inner_cleanup(pgid, bool(cleanup_confirmed), returncode)
            if os.name != "nt":
                signal.signal(signal.SIGTERM, signal.SIG_DFL)
                os.kill(os.getpid(), signal.SIGTERM)
            raise SystemExit(143)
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
            cleanup_confirmed=cleanup_confirmed,
            pgid=pgid,
        )
