"""Real-subprocess checks for the documented safe headless validation pattern."""

from __future__ import annotations

import contextlib
import os
import re
import shutil
import signal
import subprocess
import time
from dataclasses import dataclass
from pathlib import Path

import pytest

from nvim_forge.adapters import minimal_env
from nvim_forge.skill_bundle import skill_source_root

pytestmark = pytest.mark.real_tools

REPO_ROOT = Path(__file__).resolve().parents[2]


def _require_nvim() -> str:
    override = os.environ.get("NVIM_FORGE_NVIM")
    if override:
        return override
    nvim = shutil.which("nvim")
    if not nvim:
        pytest.skip("required real tool not available on PATH: nvim")
    return nvim


def _documented_wrapper() -> str:
    testing_doc = (skill_source_root() / "references" / "testing.md").read_text(encoding="utf-8")
    match = re.search(
        r"## Safe headless validation checks.*?```lua\n(.*?)```",
        testing_doc,
        flags=re.S,
    )
    assert match is not None, "testing.md must contain the canonical headless wrapper block"
    wrapper = match.group(1)
    assert "cquit 1" in wrapper and "qa!" in wrapper and "pcall" in wrapper
    return wrapper


def _isolated_env(root: Path, *, extra: dict[str, str] | None = None) -> dict[str, str]:
    home = root / "home"
    for sub in (".config", ".local/share", ".local/state", ".cache"):
        (home / sub).mkdir(parents=True, exist_ok=True)
    env = minimal_env(dict(os.environ))
    env.update(
        {
            "HOME": str(home),
            "XDG_CONFIG_HOME": str(home / ".config"),
            "XDG_DATA_HOME": str(home / ".local" / "share"),
            "XDG_STATE_HOME": str(home / ".local" / "state"),
            "XDG_CACHE_HOME": str(home / ".cache"),
        }
    )
    if extra:
        env.update(extra)
    return env


@dataclass
class HeadlessOutcome:
    returncode: int
    stdout: str
    stderr: str
    timed_out: bool
    duration: float
    pgid: int


def _pid_alive(pid: int) -> bool:
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return False
    except PermissionError:
        return True
    return True


def _wait_pid_gone(pid: int, timeout: float = 5.0) -> bool:
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if not _pid_alive(pid):
            return True
        time.sleep(0.05)
    return not _pid_alive(pid)


def _group_alive(pgid: int) -> bool:
    try:
        os.killpg(pgid, 0)
    except ProcessLookupError:
        return False
    except PermissionError:
        return True
    return True


def _wait_group_gone(pgid: int, timeout: float = 5.0) -> bool:
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if not _group_alive(pgid):
            return True
        time.sleep(0.05)
    return not _group_alive(pgid)


def _run_wrapped(
    nvim: str,
    project: Path,
    script_body: str,
    *,
    run_root: Path,
    timeout: float = 10.0,
    grace: float = 2.0,
    env_extra: dict[str, str] | None = None,
) -> tuple[HeadlessOutcome, Path, dict[str, str], bool]:
    """Run the wrapper in its own process group and clean only this run's temp dir."""
    run_dir = run_root / f"run-{time.monotonic_ns()}"
    script_dir = run_dir / "scripts"
    script_dir.mkdir(parents=True)
    wrapper = run_dir / "wrapper.lua"
    wrapper.write_text(_documented_wrapper(), encoding="utf-8")
    script = script_dir / "check.lua"
    script.write_text(script_body, encoding="utf-8")
    env = _isolated_env(run_root, extra=env_extra)
    argv = [
        nvim,
        "--headless",
        "-u",
        "tests/minimal_init.lua",
        "-l",
        str(wrapper),
        str(script),
    ]
    started = time.monotonic()
    proc = subprocess.Popen(
        argv,
        cwd=project,
        env=env,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        start_new_session=True,
    )
    timed_out = False
    try:
        try:
            stdout, stderr = proc.communicate(timeout=timeout)
        except subprocess.TimeoutExpired:
            timed_out = True
            # Terminate this process group first, then bounded force-kill, then reap.
            with contextlib.suppress(ProcessLookupError):
                os.killpg(proc.pid, signal.SIGTERM)
            try:
                stdout, stderr = proc.communicate(timeout=grace)
            except subprocess.TimeoutExpired:
                with contextlib.suppress(ProcessLookupError):
                    os.killpg(proc.pid, signal.SIGKILL)
                stdout, stderr = proc.communicate(timeout=5)
    except BaseException:
        with contextlib.suppress(ProcessLookupError):
            os.killpg(proc.pid, signal.SIGKILL)
        proc.wait(timeout=5)
        raise
    finally:
        shutil.rmtree(run_dir, ignore_errors=True)
    duration = time.monotonic() - started
    return (
        HeadlessOutcome(
            returncode=proc.returncode if proc.returncode is not None else -9,
            stdout=stdout,
            stderr=stderr,
            timed_out=timed_out,
            duration=duration,
            pgid=proc.pid,
        ),
        run_dir,
        env,
        timed_out,
    )


def _make_project(tmp_path: Path) -> Path:
    project = tmp_path / "headless-project"
    (project / "tests").mkdir(parents=True)
    (project / "tests" / "minimal_init.lua").write_text(
        "vim.g.headless_init_loaded = true\n",
        encoding="utf-8",
    )
    return project


def test_headless_wrapper_ok_load_error_and_assertion_error_keep_locations(
    tmp_path: Path,
) -> None:
    nvim = _require_nvim()
    project = _make_project(tmp_path)
    run_root = tmp_path / "runs"
    run_root.mkdir()

    ok, ok_dir, _, _ = _run_wrapped(
        nvim,
        project,
        'assert(vim.g.headless_init_loaded == true)\nio.stdout:write("HEADLESS_OK\\n")\n'
        "io.stdout:flush()\n",
        run_root=run_root,
    )
    assert ok.timed_out is False
    assert ok.returncode == 0, ok.stderr
    assert "HEADLESS_OK" in ok.stdout
    assert not ok_dir.exists()

    load_error, load_dir, _, _ = _run_wrapped(
        nvim,
        project,
        "local broken = \n",
        run_root=run_root,
    )
    assert load_error.timed_out is False
    assert load_error.returncode != 0
    assert re.search(r"check\.lua:\d+:", load_error.stderr), load_error.stderr
    assert "headless validation failed" in load_error.stderr
    assert not load_dir.exists()

    assertion, assertion_dir, _, _ = _run_wrapped(
        nvim,
        project,
        'assert(false, "fixture assertion failed")\n',
        run_root=run_root,
    )
    assert assertion.timed_out is False
    assert assertion.returncode != 0
    assert re.search(r"check\.lua:\d+:", assertion.stderr), assertion.stderr
    assert "fixture assertion failed" in assertion.stderr
    assert not assertion_dir.exists()

    missing_arg = tmp_path / "missing-arg"
    missing_arg.mkdir()
    wrapper = missing_arg / "wrapper.lua"
    wrapper.write_text(_documented_wrapper(), encoding="utf-8")
    env = _isolated_env(missing_arg)
    result = subprocess.run(
        [nvim, "--headless", "-u", "NONE", "-l", str(wrapper)],
        cwd=project,
        env=env,
        capture_output=True,
        text=True,
        timeout=20,
        check=False,
    )
    assert result.returncode != 0
    assert "missing script path argument" in result.stderr


def test_headless_timeout_reaps_group_and_child_while_side_nvim_survives(
    tmp_path: Path,
) -> None:
    nvim = _require_nvim()
    project = _make_project(tmp_path)
    run_root = tmp_path / "runs"
    run_root.mkdir()
    sentinel = tmp_path / "unrelated-temp"
    sentinel.mkdir()
    (sentinel / "keep.txt").write_text("keep\n", encoding="utf-8")

    side_env = _isolated_env(tmp_path / "side")
    side = subprocess.Popen(
        [
            nvim,
            "--headless",
            "-u",
            "NONE",
            "-i",
            "NONE",
            "-c",
            "lua local marker = vim.fn.tempname(); vim.wait(30000, function() return false end)",
            "-c",
            "qa!",
        ],
        cwd=project,
        env=side_env,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
        text=True,
        start_new_session=True,
    )
    child_pid_file = tmp_path / "child.pid"
    script = (
        "local child, child_pid = vim.uv.spawn('sleep', { args = { '30' } }, function() end)\n"
        "assert(child and child_pid)\n"
        "local fh = assert(io.open(os.getenv('FORGE_CHILD_PID_FILE'), 'w'))\n"
        "fh:write(tostring(child_pid))\nfh:close()\n"
        "vim.wait(30000, function() return false end)\n"
    )
    try:
        time.sleep(0.3)
        assert side.poll() is None
        outcome, run_dir, _, timed_out = _run_wrapped(
            nvim,
            project,
            script,
            run_root=run_root,
            timeout=1.5,
            grace=2.0,
            env_extra={"FORGE_CHILD_PID_FILE": str(child_pid_file)},
        )
        assert timed_out is True
        assert outcome.timed_out is True
        assert outcome.returncode != 0
        assert outcome.duration < 12.0
        assert child_pid_file.is_file(), outcome.stderr
        child_pid = int(child_pid_file.read_text(encoding="utf-8").strip())
        assert _wait_pid_gone(child_pid), f"child process {child_pid} survived timeout cleanup"
        assert _wait_group_gone(outcome.pgid), "wrapper process group must be fully gone"
        assert not run_dir.exists(), "this run's temporary directory must be removed"
        assert side.poll() is None, "unrelated working Neovim must remain alive"
        assert sentinel.is_dir() and (sentinel / "keep.txt").read_text(encoding="utf-8") == "keep\n"
    finally:
        if side.poll() is None:
            side.terminate()
            try:
                side.wait(timeout=5)
            except subprocess.TimeoutExpired:
                side.kill()
                side.wait(timeout=5)
        sentinel_keep = sentinel / "keep.txt"
        assert not sentinel_keep.exists() or sentinel_keep.read_text(encoding="utf-8") == "keep\n"
