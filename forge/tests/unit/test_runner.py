from __future__ import annotations

import io
import os
import sys
import time
from pathlib import Path

from nvim_forge.adapters.base import CommandResult
from nvim_forge.adapters.runner import CommandRunner, minimal_env

PYTHON = sys.executable


def test_arguments_with_spaces_unicode_and_shell_metacharacters_are_literal(tmp_path: Path) -> None:
    args = ["a b", "插件 测试", "$(echo hacked)", "; rm -rf /", "`id`", "x|y&z", "*"]
    result = CommandRunner().run(
        [PYTHON, "-c", "import json,sys; print(json.dumps(sys.argv[1:]))", *args],
        cwd=tmp_path,
        timeout=20,
    )
    assert result.ok, result.stderr
    import json

    assert json.loads(result.stdout) == args
    assert result.duration_seconds >= 0


def test_stdout_stderr_separated_and_returncode_captured() -> None:
    result = CommandRunner().run(
        [PYTHON, "-c", "import sys; print('out'); print('err', file=sys.stderr); sys.exit(7)"],
        timeout=20,
    )
    assert result.returncode == 7
    assert result.stdout.strip() == "out"
    assert result.stderr.strip() == "err"
    assert not result.ok


def test_minimal_env_excludes_secret_environment_variables() -> None:
    base = {
        "PATH": os.environ.get("PATH", ""),
        "SECRET_API_TOKEN": "must-not-leak",
        "AWS_SECRET_ACCESS_KEY": "also-secret",
    }
    env = minimal_env(base, extra={"EXTRA_FLAG": "1"})
    assert "SECRET_API_TOKEN" not in env
    assert "AWS_SECRET_ACCESS_KEY" not in env
    assert env["EXTRA_FLAG"] == "1"
    result = CommandRunner().run(
        [PYTHON, "-c", "import os; print(sorted(k for k in os.environ if 'SECRET' in k))"],
        env=env,
        timeout=20,
    )
    assert result.ok
    assert result.stdout.strip() == "[]"


def test_custom_env_is_used_verbatim() -> None:
    env = {"PATH": os.environ.get("PATH", ""), "MARKER": "present"}
    result = CommandRunner().run(
        [PYTHON, "-c", "import os; print(os.environ.get('MARKER', 'missing'))"],
        env=env,
        timeout=20,
    )
    assert result.ok
    assert result.stdout.strip() == "present"


def test_missing_executable_reports_structured_failure(tmp_path: Path) -> None:
    result = CommandRunner().run(["definitely-not-a-real-tool-xyz"], cwd=tmp_path, timeout=5)
    assert result.returncode == 127
    assert result.failure_kind == "missing_executable"
    assert "not found" in result.stderr
    assert not result.ok


def test_non_executable_file_reports_failure(tmp_path: Path) -> None:
    script = tmp_path / "not-exec"
    script.write_text("#!/bin/sh\necho hi\n", encoding="utf-8")
    script.chmod(0o644)
    result = CommandRunner().run([str(script)], timeout=5)
    assert not result.ok
    assert result.failure_kind in {"not_executable", "exec_failed", "missing_executable"}


def test_empty_argv_is_invalid() -> None:
    result = CommandRunner().run([], timeout=5)
    assert result.returncode == 2
    assert result.failure_kind == "invalid_argv"


def test_nul_byte_in_argument_is_rejected() -> None:
    result = CommandRunner().run([PYTHON, "bad\x00arg"], timeout=5)
    assert result.failure_kind == "invalid_argv"


def test_stdin_text_is_passed() -> None:
    result = CommandRunner().run(
        [PYTHON, "-c", "import sys; print(sys.stdin.read().strip().upper())"],
        stdin_text="hello\n",
        timeout=20,
    )
    assert result.ok
    assert result.stdout.strip() == "HELLO"


def test_timeout_kills_process_tree(tmp_path: Path) -> None:
    pid_file = tmp_path / "child.pid"
    script = (
        "import subprocess, sys, time\n"
        "child = subprocess.Popen([sys.executable, '-c', 'import time; time.sleep(60)'])\n"
        "open(sys.argv[1], 'w').write(str(child.pid))\n"
        "time.sleep(60)\n"
    )
    result = CommandRunner().run(
        [PYTHON, "-c", script, str(pid_file)],
        timeout=1.0,
    )
    assert result.timed_out
    assert result.failure_kind == "timeout"
    assert not result.ok
    assert "timed out" in result.stderr
    assert pid_file.exists()
    child_pid = int(pid_file.read_text(encoding="utf-8"))
    deadline = time.monotonic() + 5
    alive = True
    while time.monotonic() < deadline:
        try:
            os.kill(child_pid, 0)
        except OSError:
            alive = False
            break
        # A zombie still answers kill(0); check /proc state on Linux. Reading
        # /proc can race with the process exiting and raise ESRCH.
        proc_stat = Path(f"/proc/{child_pid}/stat")
        try:
            state = proc_stat.read_text(encoding="utf-8").split()[2]
        except FileNotFoundError:
            if Path("/proc").is_dir():
                alive = False
                break
            state = ""
        except (OSError, IndexError):
            alive = False
            break
        if state == "Z":
            alive = False
            break
        time.sleep(0.05)
    assert not alive, f"child process {child_pid} survived timeout"


def test_stream_mode_writes_to_provided_streams(tmp_path: Path) -> None:
    stdout_file = tmp_path / "out.txt"
    stderr_file = tmp_path / "err.txt"
    with (
        stdout_file.open("w", encoding="utf-8") as out,
        stderr_file.open("w", encoding="utf-8") as err,
    ):
        result = CommandRunner().run(
            [
                PYTHON,
                "-c",
                "import sys; print('streamed-out'); print('streamed-err', file=sys.stderr)",
            ],
            stream=True,
            stdout_stream=out,
            stderr_stream=err,
            timeout=20,
        )
    assert result.ok
    assert "streamed-out" in stdout_file.read_text(encoding="utf-8")
    assert "streamed-err" in stderr_file.read_text(encoding="utf-8")


def test_result_summary_truncates() -> None:
    result = CommandResult(argv=("x",), returncode=1, stderr="a" * 1000)
    summary = result.summary(max_chars=20)
    assert len(summary) == 23
    assert summary.endswith("...")


def test_non_ascii_output_is_decoded() -> None:
    result = CommandRunner().run(
        [PYTHON, "-c", "print('中文输出')"],
        timeout=20,
    )
    assert result.ok
    assert "中文输出" in result.stdout


def test_runner_resolve_uses_provided_env() -> None:
    runner = CommandRunner()
    assert runner.resolve("python3", env={"PATH": os.path.dirname(PYTHON)}) is not None
    assert runner.resolve("not-a-real-tool", env={"PATH": ""}) is None


def test_stream_mode_rejects_stringio_without_fileno() -> None:
    out = io.StringIO()
    result = CommandRunner().run(
        [PYTHON, "-c", "print('x')"],
        stream=True,
        stdout_stream=out,
        stderr_stream=io.StringIO(),
        timeout=5,
    )
    assert not result.ok
    assert result.failure_kind == "exec_failed"
