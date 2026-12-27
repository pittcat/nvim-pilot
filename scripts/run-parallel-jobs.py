#!/usr/bin/env python3
"""Run independent verification jobs with a bounded concurrency pool.

Each job gets its own log file, the scheduler waits for every started job and
records every exit code, and the final report is printed in the fixed order of
the job specification. A failure in one job never hides another job's output.

This helper is intentionally Python 3 standard-library only and works with the
macOS system Bash 3.2 callers in scripts/.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import signal
import subprocess
import sys
import tempfile
import threading
import time
from concurrent.futures import ThreadPoolExecutor, as_completed
from pathlib import Path
from typing import Any


class _Interrupt(BaseException):
    """Signal raised in the main thread to cancel active process groups."""

    def __init__(self, signum: int) -> None:
        super().__init__(f"signal {signum}")
        self.signum = signum


def default_jobs() -> int:
    raw = os.environ.get("NVIM_PILOT_JOBS")
    if raw is not None and raw.strip() != "":
        return parse_jobs(raw)
    cpu = os.cpu_count() or 2
    return min(4, max(1, cpu // 2))


def parse_jobs(raw: Any) -> int:
    try:
        value = int(str(raw).strip())
    except ValueError as error:
        raise ValueError(f"--jobs / NVIM_PILOT_JOBS must be a positive integer: {raw!r}") from error
    if value < 1:
        raise ValueError(f"--jobs / NVIM_PILOT_JOBS must be >= 1: {value}")
    return value


def load_spec(path: str | None) -> list[dict[str, str]]:
    if path:
        text = Path(path).read_text(encoding="utf-8")
    else:
        text = sys.stdin.read()
    try:
        data = json.loads(text)
    except json.JSONDecodeError as error:
        raise ValueError(f"invalid job spec JSON: {error}") from error
    if not isinstance(data, list) or not data:
        raise ValueError("job spec must be a non-empty JSON array")
    jobs: list[dict[str, str]] = []
    names: set[str] = set()
    for index, item in enumerate(data):
        if not isinstance(item, dict):
            raise ValueError(f"job spec item {index} must be an object")
        name = item.get("name")
        command = item.get("command")
        if not isinstance(name, str) or not name.strip():
            raise ValueError(f"job spec item {index} requires a non-empty name")
        if not isinstance(command, str) or not command.strip():
            raise ValueError(f"job {name!r} requires a non-empty command")
        if name in names:
            raise ValueError(f"duplicate job name in spec: {name!r}")
        names.add(name)
        job: dict[str, str] = {"name": name, "command": command}
        cwd = item.get("cwd")
        if cwd is not None:
            if not isinstance(cwd, str) or not cwd:
                raise ValueError(f"job {name!r} cwd must be a non-empty string")
            job["cwd"] = cwd
        jobs.append(job)
    return jobs


def sanitize_log_stem(name: str) -> str:
    stem = re.sub(r"[^A-Za-z0-9_.-]+", "_", name).strip("_")
    return stem or "job"


def assign_log_paths(jobs: list[dict[str, str]], log_dir: Path) -> dict[str, Path]:
    used: set[str] = set()
    paths: dict[str, Path] = {}
    for job in jobs:
        stem = sanitize_log_stem(job["name"])
        candidate = stem
        suffix = 2
        while candidate.lower() in used:
            candidate = f"{stem}-{suffix}"
            suffix += 1
        used.add(candidate.lower())
        paths[job["name"]] = log_dir / f"{candidate}.log"
    return paths


def _safe_group(pgid: int) -> bool:
    return pgid > 1 and pgid != os.getpgrp()


def _group_live_pids(pgid: int) -> list[int]:
    """Non-zombie member PIDs of a job group; never targets host/self group."""
    if not _safe_group(pgid):
        return []
    try:
        out = subprocess.run(
            ["/bin/ps", "-axo", "pgid=,stat=,pid="],
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
            text=True,
            timeout=5,
            check=False,
        ).stdout
    except (OSError, subprocess.SubprocessError):
        try:
            os.killpg(pgid, 0)
            return [0]
        except OSError:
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


def _signal_group(proc: subprocess.Popen[Any], pgid: int, signum: int) -> bool:
    if _safe_group(pgid):
        try:
            os.killpg(pgid, signum)
            return True
        except (ProcessLookupError, PermissionError, OSError):
            pass
    try:
        if signum == signal.SIGTERM:
            proc.terminate()
        else:
            proc.kill()
        return True
    except OSError:
        return False


def _cleanup_group(
    pgid: int,
    proc: subprocess.Popen[Any],
    grace: float = 1.0,
    *,
    already_termed: bool = False,
) -> dict[str, Any]:
    term_sent = already_termed or _signal_group(proc, pgid, signal.SIGTERM)
    kill_sent = False
    deadline = time.monotonic() + grace
    while time.monotonic() < deadline:
        proc.poll()
        if not _group_live_pids(pgid):
            break
        time.sleep(0.05)
    if _group_live_pids(pgid):
        kill_sent = _signal_group(proc, pgid, signal.SIGKILL)
        kill_deadline = time.monotonic() + grace
        while time.monotonic() < kill_deadline:
            proc.poll()
            if not _group_live_pids(pgid):
                break
            time.sleep(0.05)
    try:
        proc.wait(timeout=2)
    except (subprocess.TimeoutExpired, OSError):
        pass
    remaining = _group_live_pids(pgid)
    return {
        "pgid": pgid,
        "pid": proc.pid,
        "exit_code": proc.poll(),
        "term_sent": term_sent,
        "kill_sent": kill_sent,
        "group_empty": not remaining,
        "remaining_pids": remaining,
    }


def _terminate_active_procs(
    active: dict[int, subprocess.Popen[Any]],
    lock: threading.Lock,
    grace: float = 2.0,
    cleanup_log: list[dict[str, Any]] | None = None,
) -> None:
    # Snapshot groups once; never rely on the mutable `active` dict to decide
    # when escalation stops because a leader exiting drops its entry early.
    with lock:
        snapshot = list(active.items())
    if not snapshot:
        return
    for pgid, proc in snapshot:
        _signal_group(proc, pgid, signal.SIGTERM)
    deadline = time.monotonic() + grace
    while time.monotonic() < deadline:
        for _, proc in snapshot:
            proc.poll()
        if all(not _group_live_pids(pgid) for pgid, _ in snapshot):
            break
        time.sleep(0.05)
    killed: set[int] = set()
    for pgid, proc in snapshot:
        if _group_live_pids(pgid):
            if _signal_group(proc, pgid, signal.SIGKILL):
                killed.add(pgid)
    for pgid, proc in snapshot:
        try:
            proc.wait(timeout=2)
        except (subprocess.TimeoutExpired, OSError):
            pass
        verify_deadline = time.monotonic() + grace
        while time.monotonic() < verify_deadline and _group_live_pids(pgid):
            time.sleep(0.05)
        remaining = _group_live_pids(pgid)
        record = {
            "pgid": pgid,
            "pid": proc.pid,
            "exit_code": proc.poll(),
            "term_sent": True,
            "kill_sent": pgid in killed,
            "group_empty": not remaining,
            "remaining_pids": remaining,
        }
        if cleanup_log is not None:
            cleanup_log.append(record)


def run_pool(jobs: list[dict[str, str]], jobs_count: int, log_dir: Path) -> dict[str, Any]:
    log_dir.mkdir(parents=True, exist_ok=True)
    log_paths = assign_log_paths(jobs, log_dir)
    results: dict[str, dict[str, Any]] = {}
    active: dict[int, subprocess.Popen[Any]] = {}
    lock = threading.Lock()
    stop_event = threading.Event()
    completion_counter = {"value": 0}
    group_cleanups: list[dict[str, Any]] = []

    def run_job(job: dict[str, str]) -> dict[str, Any]:
        name = job["name"]
        log_path = log_paths[name]
        started = time.monotonic()
        exit_code: int | None = None
        pgid: int | None = None
        group_cleanup_confirmed = True
        try:
            with open(log_path, "wb") as log_file:
                proc = subprocess.Popen(
                    ["/bin/bash", "-c", job["command"]],
                    cwd=job.get("cwd"),
                    stdout=log_file,
                    stderr=subprocess.STDOUT,
                    start_new_session=True,
                )
                pgid = proc.pid
                with lock:
                    active[proc.pid] = proc
                try:
                    exit_code = proc.wait()
                finally:
                    # Keep the group registered until residual members are
                    # cleaned and verified, so an interrupt snapshot never
                    # misses a group whose leader already exited. Cleanup is
                    # idempotent and group-scoped, so racing the interrupt
                    # cleaner on the same group is safe.
                    leftover = _group_live_pids(proc.pid)
                    if leftover:
                        cleanup_record = _cleanup_group(proc.pid, proc)
                        group_cleanup_confirmed = bool(cleanup_record["group_empty"])
                        with lock:
                            group_cleanups.append({**cleanup_record, "job": name})
                    with lock:
                        active.pop(proc.pid, None)
        except OSError as error:
            exit_code = 127
            try:
                log_path.write_text(f"failed to start job: {error}\n", encoding="utf-8")
            except OSError:
                pass
        duration_ms = int((time.monotonic() - started) * 1000)
        with lock:
            completion_counter["value"] += 1
            finished_seq = completion_counter["value"]
        return {
            "name": name,
            "command": job["command"],
            "log_path": str(log_path),
            "exit_code": exit_code if exit_code is not None else 1,
            "duration_ms": duration_ms,
            "finished_seq": finished_seq,
            "status": "passed" if exit_code == 0 else "failed",
            "pgid": pgid,
            "group_cleanup_confirmed": group_cleanup_confirmed,
        }

    interrupted_signum: int | None = None
    old_handlers: dict[int, Any] = {}

    def handle_signal(signum: int, _frame: Any) -> None:
        raise _Interrupt(signum)

    for sig in (signal.SIGINT, signal.SIGTERM):
        try:
            old_handlers[sig] = signal.getsignal(sig)
            signal.signal(sig, handle_signal)
        except ValueError:
            old_handlers.pop(sig, None)

    executor = ThreadPoolExecutor(max_workers=jobs_count)
    futures = {}
    try:
        futures = {executor.submit(run_job, job): job for job in jobs}
        try:
            for future in as_completed(futures):
                result = future.result()
                results[result["name"]] = result
        except _Interrupt as exc:
            interrupted_signum = exc.signum
            stop_event.set()
            for future in futures:
                future.cancel()
            _terminate_active_procs(active, lock, cleanup_log=group_cleanups)
            executor.shutdown(wait=True, cancel_futures=True)
        except BaseException:
            stop_event.set()
            for future in futures:
                future.cancel()
            _terminate_active_procs(active, lock, cleanup_log=group_cleanups)
            executor.shutdown(wait=True, cancel_futures=True)
            raise
        else:
            executor.shutdown(wait=True)
    finally:
        for sig, handler in old_handlers.items():
            try:
                signal.signal(sig, handler)
            except ValueError:
                pass

    if interrupted_signum is not None:
        for future in futures:
            if future.done() and not future.cancelled():
                try:
                    result = future.result()
                except Exception:  # noqa: BLE001
                    continue
                results.setdefault(result["name"], result)

    return {
        "jobs": jobs,
        "jobs_count": jobs_count,
        "log_paths": {name: str(path) for name, path in log_paths.items()},
        "results": results,
        "interrupted_signum": interrupted_signum,
        "log_dir": str(log_dir),
        "group_cleanups": group_cleanups,
    }


def normalized_exit_code(code: int) -> int:
    if code < 0:
        return 128 + (-code)
    if code > 255:
        return 1
    return code


def render_report(pool: dict[str, Any]) -> tuple[str, int, str | None]:
    jobs: list[dict[str, str]] = pool["jobs"]
    results: dict[str, dict[str, Any]] = pool["results"]
    lines: list[str] = []
    for job in jobs:
        name = job["name"]
        result = results.get(name)
        if result is None:
            lines.append(f"===== job {name} NOT RUN log={pool['log_paths'][name]} =====")
            continue
        lines.append(
            f"===== job {name} exit={result['exit_code']} duration_ms={result['duration_ms']} "
            f"log={result['log_path']} ====="
        )
        try:
            content = Path(result["log_path"]).read_text(encoding="utf-8", errors="replace")
        except OSError as error:
            content = f"<cannot read log: {error}>\n"
        if content:
            lines.append(content.rstrip("\n"))
    lines.append(
        f"parallel-jobs summary: total={len(jobs)} concurrency={pool['jobs_count']} "
        f"interrupted={pool['interrupted_signum']} logs={pool['log_dir']}"
    )
    group_cleanups = pool.get("group_cleanups", [])
    if group_cleanups:
        all_empty = all(item.get("group_empty") for item in group_cleanups)
        lines.append(
            f"parallel-jobs group-cleanups: count={len(group_cleanups)} all_empty={str(all_empty).lower()}"
        )
    failures: list[dict[str, Any]] = []
    for job in jobs:
        name = job["name"]
        result = results.get(name)
        if result is None:
            lines.append(f"job {name}: NOT_RUN exit=none duration_ms=none log={pool['log_paths'][name]}")
            continue
        lines.append(
            f"job {name}: {result['status'].upper()} exit={result['exit_code']} "
            f"duration_ms={result['duration_ms']} log={result['log_path']}"
        )
        if result["exit_code"] != 0:
            failures.append(result)
    failures.sort(key=lambda item: item["finished_seq"])
    first_failure = failures[0]["name"] if failures else None
    if first_failure:
        sample = failures[0]
        lines.append(
            f"first_failure: {first_failure} exit={sample['exit_code']} "
            f"duration_ms={sample['duration_ms']} log={sample['log_path']}"
        )
    else:
        lines.append("first_failure: none")

    interrupted = pool["interrupted_signum"]
    if interrupted is not None:
        return "\n".join(lines) + "\n", 128 + interrupted, first_failure
    if failures:
        return "\n".join(lines) + "\n", normalized_exit_code(failures[0]["exit_code"]), first_failure
    not_run = [job["name"] for job in jobs if job["name"] not in results]
    if not_run:
        return "\n".join(lines) + "\n", 1, first_failure
    return "\n".join(lines) + "\n", 0, None


def self_test() -> int:
    failures: list[str] = []

    def check(condition: bool, message: str) -> None:
        if not condition:
            failures.append(message)
            print(f"FAIL {message}")
        else:
            print(f"ok   {message}")

    script = str(Path(__file__).resolve())
    with tempfile.TemporaryDirectory(prefix="parallel-jobs-selftest-") as temp:
        root = Path(temp)
        logs = root / "logs"
        spec_path = root / "spec.json"
        done_file = root / "waited.txt"
        spec = [
            {"name": "slow ok", "command": f"sleep 0.1; echo done > {done_file}"},
            {"name": "failing/one", "command": "echo boom >&2; exit 3"},
            {"name": "fast ok", "command": "echo fine"},
        ]
        spec_path.write_text(json.dumps(spec), encoding="utf-8")
        proc = subprocess.run(
            [sys.executable, script, "--jobs", "2", "--log-dir", str(logs), "--spec", str(spec_path)],
            text=True,
            capture_output=True,
            timeout=30,
            check=False,
        )
        output = proc.stdout
        check(proc.returncode == 3, f"failure exit code preserved (got {proc.returncode})")
        check(done_file.read_text(encoding="utf-8").strip() == "done", "remaining jobs still waited after first failure")
        check(output.find("job slow ok") < output.find("job failing/one") < output.find("job fast ok"), "summary keeps declared order")
        check("first_failure: failing/one exit=3" in output, "first failure reported")
        check((logs / "failing_one.log").read_text(encoding="utf-8").strip() == "boom", "failure log preserved")
        check((logs / "fast_ok.log").read_text(encoding="utf-8").strip() == "fine", "success log preserved")

        # Interrupt handling: a scheduler SIGINT must kill child process groups.
        child_pid_file = root / "child.pid"
        int_spec_path = root / "interrupt.json"
        int_spec = [
            {
                "name": "long",
                "command": f"echo started; sleep 30 & echo $! > {child_pid_file}; wait",
            }
        ]
        int_spec_path.write_text(json.dumps(int_spec), encoding="utf-8")
        int_proc = subprocess.Popen(
            [sys.executable, script, "--jobs", "2", "--log-dir", str(root / "int-logs"), "--spec", str(int_spec_path)],
            text=True,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
        )
        deadline = time.monotonic() + 5
        child_pid: int | None = None
        while time.monotonic() < deadline:
            if child_pid_file.exists():
                try:
                    child_pid = int(child_pid_file.read_text(encoding="utf-8").strip())
                    break
                except ValueError:
                    pass
            time.sleep(0.05)
        check(child_pid is not None, "interrupt fixture child started")
        int_proc.send_signal(signal.SIGINT)
        try:
            stdout, stderr = int_proc.communicate(timeout=10)
        except subprocess.TimeoutExpired:
            int_proc.kill()
            stdout, stderr = int_proc.communicate()
            check(False, "scheduler exits after SIGINT")
        else:
            check(int_proc.returncode == 130, f"interrupt exit code 130 (got {int_proc.returncode})")
            check("interrupted=2" in stdout, "interrupt summary records signal")
        if child_pid is not None:
            alive = True
            for _ in range(40):
                try:
                    os.kill(child_pid, 0)
                except ProcessLookupError:
                    alive = False
                    break
                except PermissionError:
                    break
                time.sleep(0.05)
            check(not alive, f"child process group terminated (pid {child_pid})")

        # Leader exits on TERM while a group descendant ignores TERM: cleanup
        # must escalate on the group rather than stop when the leader exits.
        stubborn_pid_file = root / "stubborn.pid"
        term_spec_path = root / "term-escalation.json"
        sibling_marker = root / "sibling_done"
        leader_py = root / "leader.py"
        leader_py.write_text(
            "import signal, subprocess, sys, time\n"
            "signal.signal(signal.SIGTERM, lambda s, f: sys.exit(0))\n"
            "c = subprocess.Popen([sys.executable, '-c', "
            "'import signal,time; signal.signal(signal.SIGTERM, signal.SIG_IGN); time.sleep(30)'])\n"
            "open(sys.argv[1], 'w').write(str(c.pid))\n"
            "time.sleep(30)\n",
            encoding="utf-8",
        )
        term_spec = [
            {
                "name": "stubborn descendant",
                "command": f"{sys.executable} {leader_py} {stubborn_pid_file}; echo leader-exited",
            },
            {
                "name": "sibling",
                "command": f"echo ok > {sibling_marker}",
            },
        ]
        term_spec_path.write_text(json.dumps(term_spec), encoding="utf-8")
        tproc = subprocess.Popen(
            [sys.executable, script, "--jobs", "2", "--log-dir", str(root / "term-logs"), "--spec", str(term_spec_path)],
            text=True,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
        )
        stubborn_pid: int | None = None
        deadline = time.monotonic() + 5
        while time.monotonic() < deadline:
            if stubborn_pid_file.exists() and sibling_marker.exists():
                try:
                    stubborn_pid = int(stubborn_pid_file.read_text(encoding="utf-8").strip())
                    time.sleep(0.05)
                    break
                except ValueError:
                    pass
            time.sleep(0.05)
        check(stubborn_pid is not None, "TERM-escalation fixture descendant started")
        tproc.send_signal(signal.SIGTERM)
        try:
            t_out, t_err = tproc.communicate(timeout=15)
        except subprocess.TimeoutExpired:
            tproc.kill()
            t_out, t_err = tproc.communicate()
            check(False, "scheduler exits after SIGTERM with stubborn descendant")
        else:
            check(tproc.returncode == 143, f"SIGTERM exit code 143 (got {tproc.returncode}, out={t_out}, err={t_err})")
        if stubborn_pid is not None:
            gone = False
            for _ in range(50):
                try:
                    os.kill(stubborn_pid, 0)
                    ps = subprocess.run(["/bin/ps", "-o", "stat=", "-p", str(stubborn_pid)], capture_output=True, text=True).stdout.strip()
                    if not ps or ps.startswith("Z"):
                        gone = True
                        break
                except ProcessLookupError:
                    gone = True
                    break
                time.sleep(0.05)
            check(gone, f"TERM-ignoring descendant killed even after leader exited (pid {stubborn_pid})")
        check(sibling_marker.exists() and sibling_marker.read_text(encoding="utf-8").strip() == "ok", "sibling job finished cleanly")
    return 1 if failures else 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--jobs", default=None, help="maximum concurrent jobs")
    parser.add_argument("--log-dir", default=None, help="directory for per-job logs")
    parser.add_argument("--spec", default=None, help="JSON job spec (default: stdin)")
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()
    if args.self_test:
        return self_test()
    if not args.log_dir:
        parser.error("--log-dir is required")
    try:
        jobs_count = parse_jobs(args.jobs) if args.jobs is not None else default_jobs()
        jobs = load_spec(args.spec)
    except ValueError as error:
        print(f"run-parallel-jobs: {error}", file=sys.stderr)
        return 2
    pool = run_pool(jobs, jobs_count, Path(args.log_dir))
    report, exit_code, _ = render_report(pool)
    sys.stdout.write(report)
    sys.stdout.flush()
    return exit_code


if __name__ == "__main__":
    sys.exit(main())
