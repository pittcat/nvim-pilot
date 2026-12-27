#!/usr/bin/env python3
"""Cockpit CP01-CP24 evidence runner and report aggregator.

Public interface used by CI, nightly and release checks:

  python3 tests/accept_cockpit.py --dry-run --mode pr --platform linux
  python3 tests/accept_cockpit.py --run --mode pr --platform linux \
      --candidate-commit <sha> --out-dir <dir>
  python3 tests/accept_cockpit.py --validate-dir <dir> --mode nightly \
      --platform macos --candidate-commit <sha>

The runner executes real Cargo integration tests (one exact test per variant).
Each sample runs in a private TMPDIR/XDG root; external process and directory
observations are captured before any runner fallback cleanup. Report shards are
JSON files with schema `nvim-pilot-cockpit-evidence/v1`.
"""

from __future__ import annotations

import argparse
import copy
import json
import os
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time
import uuid
from concurrent.futures import ThreadPoolExecutor, as_completed
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
EVIDENCE_SCHEMA = "nvim-pilot-cockpit-evidence/v1"
VALID_STATUS = {"passed", "failed", "blocked", "incomplete", "skipped"}
MIN_NEXTEST_VERSION = (0, 9, 140)
MIN_NEXTEST_VERSION_STR = ".".join(str(part) for part in MIN_NEXTEST_VERSION)

# scenario -> (cargo test target, test-name prefix, variants)
MATRIX: dict[str, tuple[str, str, list[str]]] = {
    "CP01": ("cockpit_e2e", "cp01_", ["direct_atomic"]),
    "CP02": ("cockpit_e2e", "cp02_", ["batch"]),
    "CP03": ("cockpit_e2e", "cp03_", ["debounce", "save_during_reload"]),
    "CP04": ("cockpit_e2e", "cp04_", ["hundred_iterations"]),
    "CP05": ("cockpit_stress", "cp05_", ["thousand_reloads"]),
    "CP06": ("cockpit_faults", "cp06_", ["syntax_recovery"]),
    "CP07": ("cockpit_faults", "cp07_", ["partial_setup_recovered"]),
    "CP08": ("cockpit_faults", "cp08_", ["both_setup_fail", "recovery_health_fail"]),
    "CP09": ("cockpit_faults", "cp09_", ["stale_timer_schedule"]),
    "CP10": ("cockpit_e2e", "cp10_", ["mapping_float"]),
    "CP11": ("cockpit_e2e", "cp11_", ["host_private", "rebuild"]),
    "CP12": ("cockpit_faults", "cp12_", ["duplicate_conflict_concurrent"]),
    "CP13": ("cockpit_faults", "cp13_", ["lost_response"]),
    "CP14": ("cockpit_e2e", "cp14_", ["old_frame_ambiguous"]),
    "CP15": ("cockpit_faults", "cp15_", ["expiry_interrupted"]),
    "CP16": ("cockpit_faults", "cp16_", ["missing_capability", "restricted_group"]),
    "CP17": ("cockpit_faults", "cp17_", ["two_sessions"]),
    "CP18": ("cockpit_e2e", "cp18_", ["hot_cold"]),
    "CP19": ("cockpit_faults", "cp19_", ["same_prefix_symlink_preload"]),
    "CP20": ("cockpit_faults", "cp20_", ["freeze_eviction"]),
    "CP21": ("cockpit_e2e", "cp21_", ["loader_off", "loader_on"]),
    "CP22": ("cockpit_faults", "cp22_", ["cleanup_failure"]),
    "CP23": ("cockpit_faults", "cp23_", ["revoked_trace"]),
    "CP24": ("cockpit_real_plugin", "cp24_", ["picker_real"]),
}

# Explicit mapping from variant label to the exact Rust test function(s) that
# must execute. Several legacy variants share one combined Rust test function;
# each variant still executes in its own cargo process with a fresh execution_id
# so records can never be reused across variants silently.
_CP_TEST_NAMES: dict[str, str] = {
    "CP01": "cp01_external_direct_and_atomic_writes_wait_for_one_explicit_reload",
    "CP02": "cp02_batch_title_and_ui_submodule_are_loaded_from_one_generation",
    "CP03": "cp03_editor_watch_debounces_saves_and_coalesces_save_during_reload",
    "CP04": "cp04_hundred_iterations_keep_counter_selection_and_no_old_generation_resources",
    "CP05": "cp05_thousand_alternating_reloads_keep_resources_and_count_lightweight",
    "CP06": "cp06_syntax_error_fails_precheck_keeps_old_generation_and_recovers",
    "CP07": "cp07_setup_failure_after_partial_resources_recovers_old_revision",
    "CP08": "cp08_both_setups_fail_or_recovery_health_fails_requires_restart_and_stops_watch",
    "CP09": "cp09_old_generation_timer_and_schedule_callbacks_are_blocked_after_reload",
    "CP10": "cp10_rebuilt_float_and_mapping_assert_same_frame_and_focus",
    "CP11": "cp11_copy_target_ignores_host_edits_and_reads_host_only_after_rebuild",
    "CP12": "cp12_duplicate_replay_changed_params_and_concurrent_ids_do_not_double_reload",
    "CP13": "cp13_lost_response_is_resolved_by_querying_and_replaying_same_request_id",
    "CP14": "cp14_old_frame_text_and_ambiguous_window_locator_cannot_satisfy_input",
    "CP15": "cp15_expiry_and_interrupted_create_leave_no_residue_or_affect_other_experiments",
    "CP16": "cp16_missing_capability_and_restricted_groups_refuse_without_fallback",
    "CP17": "cp17_two_sessions_with_same_target_name_stay_isolated",
    "CP18": "cp18_hot_reload_and_fresh_instance_agree_after_replaying_actions",
    "CP19": "cp19_escape_symlink_same_prefix_and_preload_shadow_are_rejected_without_changes",
    "CP20": "cp20_frozen_blackbox_reports_gap_and_small_ring_eviction_stays_bounded",
    "CP21": "cp21_vim_loader_switch_preserves_hot_and_recovered_code_revisions",
    "CP22": "cp22_failing_cleanup_continues_release_keeps_side_resources_and_reports_failure",
    "CP23": "cp23_revoked_trace_authorization_never_publishes_and_iterate_still_works",
    "CP24": "cp24_real_picker_render_and_async_change_hot_and_cold_agree",
}

VARIANT_TESTS: dict[str, dict[str, list[str]]] = {
    cp: {variant: [_CP_TEST_NAMES[cp]] for variant in variants}
    for cp, (_, _, variants) in MATRIX.items()
}

PR_REPEAT_THREE = {
    "CP01", "CP02", "CP03", "CP04", "CP06", "CP07", "CP08", "CP09", "CP10",
    "CP11", "CP12", "CP13", "CP14", "CP16", "CP17", "CP18", "CP23",
}

CONDITIONAL = 1

_TEST_LINE_RE = re.compile(r"^test ([^\s]+) \.\.\. (ok|FAILED|ignored.*)$", re.M)
_SUMMARY_RE = re.compile(
    r"test result:\s*(\w+)\.\s*(\d+)\s+passed;\s*(\d+)\s+failed;\s*(\d+)\s+ignored"
)
_FAILURE_HINT_RE = re.compile(r"panicked|assertion|error", re.I)


def mode_spec(mode: str) -> dict[str, int]:
    """Return CP id -> expected independent repeats for the mode."""
    if mode == "pr":
        return {
            cp: (CONDITIONAL if cp == "CP05" else (3 if cp in PR_REPEAT_THREE else 1))
            for cp in MATRIX
        }
    if mode in {"nightly", "release"}:
        out: dict[str, int] = {}
        for cp in MATRIX:
            if cp == "CP05":
                out[cp] = 1
            elif cp == "CP24":
                out[cp] = 3
            else:
                out[cp] = 10
        return out
    raise ValueError(f"unknown mode: {mode}")


def expected_samples(mode: str, platform: str, scenarios: list[str] | None = None) -> list[dict]:
    samples = []
    for cp, repeats in mode_spec(mode).items():
        if scenarios and cp not in scenarios:
            continue
        _, _, variants = MATRIX[cp]
        for variant in variants:
            for attempt in range(1, repeats + 1):
                samples.append(
                    {
                        "sample_id": f"{platform}:{cp}:{variant}:r{attempt}",
                        "scenario": cp,
                        "variant": variant,
                        "platform": platform,
                        "repeat": attempt,
                    }
                )
    return samples


def sanitize_fragment(value: str) -> str:
    return "".join(ch if ch.isalnum() or ch in "-_." else "_" for ch in value)


def find_first_diff(expected: object, actual: object, path: str = "") -> dict | None:
    """Exact field comparison (order-sensitive lists, exact strings), first diff only."""
    label = path or "$"
    if type(expected) is not type(actual):
        return {"path": label, "expected": expected, "actual": actual}
    if isinstance(expected, dict):
        missing = sorted(set(expected) - set(actual))
        if missing:
            return {"path": f"{label}.{missing[0]}" if path else missing[0], "expected": expected[missing[0]], "actual": "<missing>"}
        extra = sorted(set(actual) - set(expected))
        if extra:
            return {"path": f"{label}.{extra[0]}" if path else extra[0], "expected": "<absent>", "actual": actual[extra[0]]}
        for key in sorted(expected):
            sub_path = f"{label}.{key}" if path else str(key)
            diff = find_first_diff(expected[key], actual[key], sub_path)
            if diff is not None:
                return diff
        return None
    if isinstance(expected, list):
        if len(expected) != len(actual):
            return {"path": label, "expected": expected, "actual": actual}
        for index, (exp_item, act_item) in enumerate(zip(expected, actual)):
            diff = find_first_diff(exp_item, act_item, f"{label}[{index}]")
            if diff is not None:
                return diff
        return None
    if expected != actual:
        return {"path": label, "expected": expected, "actual": actual}
    return None


def expected_tests_for(scenario: str, variant: str) -> list[str]:
    return VARIANT_TESTS.get(scenario, {}).get(variant, [])


def parse_cargo_test_output(output: str) -> dict:
    test_results: dict[str, str] = {}
    for name, outcome in _TEST_LINE_RE.findall(output):
        if outcome == "ok":
            test_results[name] = "passed"
        elif outcome == "FAILED":
            test_results[name] = "failed"
        else:
            test_results[name] = "ignored"
    summaries = _SUMMARY_RE.findall(output)
    passed = sum(int(s[1]) for s in summaries)
    failed = sum(int(s[2]) for s in summaries)
    ignored = sum(int(s[3]) for s in summaries)
    executed_tests = sorted(
        name for name, state in test_results.items() if state != "ignored"
    )
    return {
        "executed_tests": executed_tests,
        "test_results": test_results,
        "passed_count": passed,
        "failed_count": failed,
        "ignored_count": ignored,
        "has_summary": bool(summaries),
        "parse_error": None,
        "failure_output": "",
    }


def parse_nextest_libtest_output(output: str) -> dict:
    """Parse nextest's experimental libtest-json event stream from stdout.

    libtest-json emits one JSON object per line. Suite summary events carry
    passed/failed/ignored counters; ignored tests may only appear as
    started-only test events whose ignored state is counted in the suite
    summary. Any malformed line or unexpected event is recorded as explicit
    parse_error so the sample fails instead of being silently accepted.
    """
    states: dict[str, str] = {}
    test_names: dict[str, str] = {}
    suite_summaries: list[dict] = []
    suites: set[str] = set()
    failure_texts: list[str] = []
    errors: list[str] = []

    for line_no, raw_line in enumerate(output.splitlines(), 1):
        line = raw_line.strip()
        if not line:
            continue
        try:
            event = json.loads(line)
        except json.JSONDecodeError as error:
            errors.append(f"line {line_no}: invalid JSON: {error}")
            continue
        if not isinstance(event, dict):
            errors.append(f"line {line_no}: event is not an object")
            continue
        kind = event.get("type")
        if kind == "suite":
            action = event.get("event")
            if action == "started":
                continue
            if action not in {"ok", "failed"}:
                errors.append(f"line {line_no}: unknown suite event {action!r}")
                continue
            for field in ("passed", "failed", "ignored"):
                value = event.get(field)
                if not isinstance(value, int) or isinstance(value, bool) or value < 0:
                    errors.append(f"line {line_no}: suite event missing integer {field}")
                    break
            else:
                suite_summaries.append(event)
            continue
        if kind == "test":
            action = event.get("event")
            full_name = event.get("name")
            if not isinstance(full_name, str) or not full_name:
                errors.append(f"line {line_no}: test event missing name")
                continue
            suite_name, sep, test_name = full_name.rpartition("$")
            if not sep:
                suite_name, test_name = "", full_name
            if suite_name:
                suites.add(suite_name)
            if not test_name:
                errors.append(f"line {line_no}: test event has empty test name")
                continue
            if action == "started":
                if full_name in states:
                    errors.append(f"line {line_no}: duplicate start for {full_name}")
                else:
                    states[full_name] = "started"
                    test_names[full_name] = test_name
            elif action in {"ok", "failed", "ignored"}:
                mapped = {"ok": "passed", "failed": "failed", "ignored": "ignored"}[action]
                if states.get(full_name) in {"passed", "failed", "ignored"}:
                    errors.append(f"line {line_no}: duplicate terminal event for {full_name}")
                else:
                    states[full_name] = mapped
                    test_names[full_name] = test_name
                if action == "failed":
                    captured = event.get("stdout")
                    if isinstance(captured, str) and captured.strip():
                        failure_texts.append(captured)
            else:
                errors.append(f"line {line_no}: unknown test event {action!r}")
            continue
        errors.append(f"line {line_no}: unknown event type {kind!r}")

    bare_names: dict[str, str] = {}
    for full_name, test_name in test_names.items():
        if test_name in bare_names and bare_names[test_name] != full_name:
            errors.append(
                f"duplicate test name across suites: {test_name!r} "
                f"({bare_names[test_name]!r}, {full_name!r})"
            )
        bare_names[test_name] = full_name

    if suite_summaries:
        passed_count = sum(int(item["passed"]) for item in suite_summaries)
        failed_count = sum(int(item["failed"]) for item in suite_summaries)
        # nextest repeats the binary's ignored count in each per-suite summary
        # batch, so the maximum matches the unique ignored test count.
        ignored_count = max(int(item["ignored"]) for item in suite_summaries)
        observed_ignored = [name for name, state in states.items() if state == "ignored"]
        started_only = sorted(name for name, state in states.items() if state == "started")
        missing_ignored = ignored_count - len(observed_ignored)
        if missing_ignored > 0:
            if len(started_only) < missing_ignored:
                errors.append(
                    f"suite summaries claim {ignored_count} ignored tests but only "
                    f"{len(observed_ignored) + len(started_only)} candidates were reported"
                )
            else:
                for full_name in started_only[:missing_ignored]:
                    states[full_name] = "ignored"
        elif len(observed_ignored) > ignored_count:
            errors.append(
                f"ignored test events ({len(observed_ignored)}) exceed suite summary count ({ignored_count})"
            )
        event_passed = sum(1 for state in states.values() if state == "passed")
        event_failed = sum(1 for state in states.values() if state == "failed")
        event_ignored = sum(1 for state in states.values() if state == "ignored")
        if passed_count != event_passed or failed_count != event_failed:
            errors.append(
                "suite summary counts disagree with test events: "
                f"summary passed={passed_count} failed={failed_count}; "
                f"events passed={event_passed} failed={event_failed}"
            )
        if ignored_count != event_ignored:
            errors.append(
                f"ignored count mismatch: suite summary={ignored_count}, events={event_ignored}"
            )
    else:
        passed_count = sum(1 for state in states.values() if state == "passed")
        failed_count = sum(1 for state in states.values() if state == "failed")
        ignored_count = sum(1 for state in states.values() if state == "ignored")

    test_results = {
        test_names[full_name]: state
        for full_name, state in states.items()
        if state in {"passed", "failed", "ignored"}
    }
    executed_tests = sorted(
        test_names[full_name]
        for full_name, state in states.items()
        if state in {"passed", "failed"}
    )
    return {
        "executed_tests": executed_tests,
        "test_results": test_results,
        "passed_count": passed_count,
        "failed_count": failed_count,
        "ignored_count": ignored_count,
        "has_summary": bool(suite_summaries),
        "parse_error": "; ".join(errors) if errors else None,
        "failure_output": "\n".join(failure_texts),
        "suites": sorted(suites),
    }


def _business_ok(exit_code: int | None, timed_out: bool, parsed: dict, expected_tests: list[str]) -> bool:
    executed = parsed.get("executed_tests") or []
    return (
        exit_code == 0
        and not timed_out
        and parsed.get("parse_error") is None
        and parsed.get("has_summary") is True
        and parsed.get("failed_count") == 0
        and parsed.get("passed_count", 0) >= 1
        and parsed.get("ignored_count", 0) == 0
        and bool(executed)
        and sorted(executed) == sorted(expected_tests)
        and parsed.get("passed_count") == len(executed)
    )


def _extract_first_failure(combined_output: str, failure_output: str = "") -> str:
    for source in (failure_output, combined_output):
        if not source:
            continue
        lines = [line.strip() for line in source.splitlines() if _FAILURE_HINT_RE.search(line)]
        if lines:
            return lines[0][:1500]
    return (combined_output[-1500:] if combined_output else "").strip()[:1500]


def _extract_neovim_version() -> str | None:
    try:
        proc = subprocess.run(
            ["nvim", "--version"], text=True, capture_output=True, timeout=10, check=False
        )
    except OSError:
        return None
    first = (proc.stdout or "").splitlines()[:1]
    if not first:
        return None
    match = re.search(r"(\d+\.\d+\.\d+)", first[0])
    return match.group(1) if match else first[0].strip()


def _git_head() -> str:
    proc = subprocess.run(
        ["git", "rev-parse", "HEAD"], cwd=ROOT, text=True, capture_output=True, check=False
    )
    return proc.stdout.strip() if proc.returncode == 0 and proc.stdout.strip() else "unknown"


def _ps_lines_referencing(token: str) -> list[dict]:
    proc = subprocess.run(
        ["ps", "-axo", "pid=,args="], text=True, capture_output=True, check=False
    )
    found: list[dict] = []
    for line in (proc.stdout or "").splitlines():
        stripped = line.strip()
        if not stripped or token not in line:
            continue
        parts = stripped.split(None, 1)
        if len(parts) < 2 or not parts[0].isdigit():
            continue
        pid = int(parts[0])
        if pid == os.getpid() or "ps -axo" in parts[1]:
            continue
        found.append({"pid": pid, "command": parts[1][:300]})
    return found


def _find_leftover_sandbox_dirs(root: Path) -> list[str]:
    found: list[str] = []
    if not root.exists():
        return found
    stack = [root]
    while stack:
        current = stack.pop()
        try:
            entries = list(current.iterdir())
        except OSError:
            continue
        for entry in entries:
            if entry.is_dir() and not entry.is_symlink():
                if entry.name.startswith("nvim-pilot-dbg-"):
                    found.append(str(entry))
                else:
                    stack.append(entry)
    return sorted(found)


def _sample_group_live_pids(pgid: int) -> list[int]:
    if pgid <= 1 or pgid == os.getpgrp():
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
            group, pid = int(fields[0]), int(fields[2])
        except ValueError:
            continue
        if group == pgid and not fields[1].startswith("Z"):
            pids.append(pid)
    return pids


def _signal_sample_group(proc: subprocess.Popen[str], signum: int) -> None:
    pgid = proc.pid
    if pgid > 1 and pgid != os.getpgrp():
        try:
            os.killpg(pgid, signum)
            return
        except (ProcessLookupError, PermissionError, OSError):
            pass
    try:
        if signum == signal.SIGTERM:
            proc.terminate()
        else:
            proc.kill()
    except (ProcessLookupError, OSError):
        pass


def _terminate_process_group(proc: subprocess.Popen[str], grace: float = 2.0) -> bool:
    """TERM grace then KILL on the sample's own session group; verify empty."""
    _signal_sample_group(proc, signal.SIGTERM)
    deadline = time.monotonic() + grace
    while time.monotonic() < deadline:
        proc.poll()
        if not _sample_group_live_pids(proc.pid):
            break
        time.sleep(0.05)
    if _sample_group_live_pids(proc.pid):
        _signal_sample_group(proc, signal.SIGKILL)
        kill_deadline = time.monotonic() + grace
        while time.monotonic() < kill_deadline:
            proc.poll()
            if not _sample_group_live_pids(proc.pid):
                break
            time.sleep(0.05)
    try:
        proc.wait(timeout=5)
    except (subprocess.TimeoutExpired, OSError):
        pass
    return not _sample_group_live_pids(proc.pid)


_ACTIVE_LOCK = threading.Lock()
_ACTIVE_SAMPLES: dict[int, tuple[subprocess.Popen[str], Path, Path]] = {}


def _register_active_sample(proc: subprocess.Popen[str], sample_tmp: Path, xdg: Path) -> None:
    with _ACTIVE_LOCK:
        _ACTIVE_SAMPLES[id(proc)] = (proc, sample_tmp, xdg)


def _unregister_active_sample(proc: subprocess.Popen[str]) -> None:
    with _ACTIVE_LOCK:
        _ACTIVE_SAMPLES.pop(id(proc), None)


def _terminate_active_samples() -> None:
    with _ACTIVE_LOCK:
        active = [item[0] for item in _ACTIVE_SAMPLES.values()]
    for proc in active:
        _terminate_process_group(proc, grace=1.5)


class _TerminationRequested(BaseException):
    def __init__(self, signum: int) -> None:
        super().__init__(f"signal {signum}")
        self.signum = signum


def run_sample(
    sample: dict,
    candidate_commit: str,
    neovim_version: str | None = None,
    *,
    runner: str = "nextest",
    log_dir: Path | None = None,
) -> dict:
    cp = sample["scenario"]
    variant = sample["variant"]
    target, _, _ = MATRIX[cp]
    expected_tests = expected_tests_for(cp, variant)
    started = time.time()
    authorization_env_verified = True
    if cp == "CP24":
        authorization_env_verified = os.environ.get("NVIM_PILOT_CP24_AUTHORIZED") == "1"
    if not authorization_env_verified:
        duration_ms = int((time.time() - started) * 1000)
        return {
            **sample,
            "runner": runner,
            "status": "blocked",
            "business_ok": False,
            "candidate_commit": candidate_commit,
            "neovim_version": neovim_version,
            "exit_code": None,
            "timed_out": False,
            "duration_ms": duration_ms,
            "command": [],
            "executed_tests": [],
            "expected_tests": expected_tests,
            "execution_id": f"blocked-{uuid.uuid4().hex}",
            "cp24_authorization": {"env": "NVIM_PILOT_CP24_AUTHORIZED", "verified": False},
            "cleanup": {
                "process_reaped": False,
                "directory_removed": False,
                "verified": False,
                "source": "external_observation",
            },
            "first_failure": "CP24 requires NVIM_PILOT_CP24_AUTHORIZED=1 in an authorized fixed environment",
            "first_diff": None,
        }

    # Keep TMPDIR short so inner sockets stay well below the 104-byte sun_path limit.
    short_base = Path(os.path.realpath("/tmp"))
    sample_tmp = Path(tempfile.mkdtemp(prefix="cp-", dir=str(short_base)))
    xdg = Path(tempfile.mkdtemp(prefix="cpxdg-", dir=str(short_base)))
    env = dict(os.environ)
    env["TMPDIR"] = str(sample_tmp)
    env["XDG_DATA_HOME"] = str(xdg)

    if runner == "nextest":
        env["NEXTEST_EXPERIMENTAL_LIBTEST_JSON"] = "1"
        filter_expr = " | ".join(f"test(={name})" for name in expected_tests) or "none()"
        command = [
            "cargo",
            "nextest",
            "run",
            "--locked",
            "--profile",
            "accept",
            "--test",
            target,
            "-E",
            filter_expr,
            "--message-format",
            "libtest-json",
            "--no-fail-fast",
            "--retries",
            "0",
        ]
    else:
        command = ["cargo", "test", "--locked", "--test", target]
        if len(expected_tests) == 1:
            command.append(expected_tests[0])
        else:
            command.append(MATRIX[cp][1])
        command += ["--", "--test-threads=1"]
        if len(expected_tests) == 1:
            command.insert(command.index("--") + 1, "--exact")

    proc: subprocess.Popen[str] | None = None
    timed_out = False
    stdout = ""
    stderr = ""
    exit_code: int | None = None
    cargo_pid: int | None = None
    try:
        try:
            proc = subprocess.Popen(
                command,
                cwd=ROOT,
                env=env,
                text=True,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                start_new_session=True,
            )
            cargo_pid = proc.pid
            _register_active_sample(proc, sample_tmp, xdg)
            group_clean = False
            try:
                stdout, stderr = proc.communicate(timeout=600)
                exit_code = proc.returncode
                group_clean = not _sample_group_live_pids(proc.pid)
                if not group_clean:
                    group_clean = _terminate_process_group(proc)
            except subprocess.TimeoutExpired:
                timed_out = True
                group_clean = _terminate_process_group(proc)
                try:
                    stdout, stderr = proc.communicate(timeout=15)
                except subprocess.TimeoutExpired:
                    stdout, stderr = "", ""
                exit_code = proc.returncode
        except OSError as error:
            stderr = str(error)
            exit_code = -1
            group_clean = False
        finally:
            # Keep the sample registered until its group is verified clean so
            # signal-driven interruption can still find and terminate it.
            if proc is not None:
                if proc.poll() is None or _sample_group_live_pids(proc.pid):
                    _terminate_process_group(proc)
                _unregister_active_sample(proc)

        output = (stdout or "") + (stderr or "")
        if runner == "nextest":
            parsed = parse_nextest_libtest_output(stdout or "")
        else:
            parsed = parse_cargo_test_output(output)

        log_fields: dict[str, str] = {}
        if log_dir is not None:
            log_dir.mkdir(parents=True, exist_ok=True)
            stem = sanitize_fragment(sample["sample_id"])
            stdout_name = f"{stem}.stdout.log"
            stderr_name = f"{stem}.stderr.log"
            (log_dir / stdout_name).write_text(
                stdout or "", encoding="utf-8", errors="replace"
            )
            (log_dir / stderr_name).write_text(
                stderr or "", encoding="utf-8", errors="replace"
            )
            log_fields = {
                "stdout_log": f"logs/{stdout_name}",
                "stderr_log": f"logs/{stderr_name}",
            }

        duration_ms = int((time.time() - started) * 1000)
        executed_tests = parsed["executed_tests"]

        # First external observation BEFORE any runner fallback cleanup.
        leftover_dirs_before = _find_leftover_sandbox_dirs(sample_tmp)
        remaining_entries_before = (
            [p.name for p in sample_tmp.iterdir()] if sample_tmp.exists() else []
        )
        leftover_procs_before = _ps_lines_referencing(str(sample_tmp))
        cargo_exited = proc is None or proc.poll() is not None

        directory_removed = len(leftover_dirs_before) == 0 and not remaining_entries_before
        process_reaped = (
            len(leftover_procs_before) == 0 and cargo_exited and not timed_out
        )
        verified = directory_removed and process_reaped and not timed_out
        cleanup = {
            "process_reaped": process_reaped,
            "directory_removed": directory_removed,
            "verified": verified,
            "source": "external_observation",
            "timed_out": timed_out,
            "pgid": proc.pid if proc is not None else None,
            "group_empty": group_clean,
            "leftover_sandbox_dirs": leftover_dirs_before,
            "remaining_entries_before_runner_cleanup": remaining_entries_before,
            "leftover_processes": leftover_procs_before,
        }

        # Runner fallback cleanup is recorded separately and never overwrites first observation.
        fallback_pids: list[int] = []
        for item in leftover_procs_before:
            try:
                os.kill(item["pid"], signal.SIGKILL)
                fallback_pids.append(item["pid"])
            except OSError:
                pass
        shutil.rmtree(sample_tmp, ignore_errors=True)
        shutil.rmtree(xdg, ignore_errors=True)
        runner_fallback = {
            "used": bool(fallback_pids)
            or bool(leftover_dirs_before)
            or bool(remaining_entries_before)
            or sample_tmp.exists(),
            "killed_pids": fallback_pids,
            "dir_exists_after_fallback": sample_tmp.exists(),
        }

        business_ok = _business_ok(exit_code, timed_out, parsed, expected_tests)
        if timed_out:
            status = "incomplete"
        elif business_ok and cleanup["verified"]:
            status = "passed"
        else:
            status = "failed"

        first_diff = None
        first_failure = None
        if not business_ok:
            first_failure = _extract_first_failure(
                output, parsed.get("failure_output") or ""
            )
            if parsed.get("parse_error"):
                first_failure = (
                    parsed["parse_error"]
                    + (f"; {first_failure}" if first_failure else "")
                )[:1500]
            if expected_tests and sorted(executed_tests) != sorted(expected_tests):
                first_diff = {
                    "path": "executed_tests",
                    "expected": sorted(expected_tests),
                    "actual": executed_tests,
                }
        elif not cleanup["verified"]:
            first_failure = "external cleanup observation failed despite business pass"
            first_diff = {
                "path": "cleanup",
                "expected": "no leftover experiment processes/directories",
                "actual": {
                    "leftover_dirs": leftover_dirs_before,
                    "remaining_entries": remaining_entries_before,
                    "leftover_processes": leftover_procs_before,
                },
            }

        return {
            **sample,
            **log_fields,
            "runner": runner,
            "candidate_commit": candidate_commit,
            "neovim_version": neovim_version,
            "status": status,
            "business_ok": business_ok,
            "exit_code": exit_code,
            "timed_out": timed_out,
            "duration_ms": duration_ms,
            "command": command,
            "executed_tests": executed_tests,
            "expected_tests": expected_tests,
            "test_results": parsed["test_results"],
            "passed_count": parsed["passed_count"],
            "failed_count": parsed["failed_count"],
            "ignored_count": parsed["ignored_count"],
            "cargo_pid": cargo_pid,
            "execution_id": f"exec-{uuid.uuid4().hex}-{cargo_pid}",
            "cp24_authorization": {
                "env": "NVIM_PILOT_CP24_AUTHORIZED",
                "verified": authorization_env_verified,
            },
            "cleanup": cleanup,
            "runner_fallback": runner_fallback,
            "first_failure": first_failure,
            "first_diff": first_diff,
        }
    finally:
        if proc is not None and proc.poll() is None:
            _terminate_process_group(proc)
        if sample_tmp.exists():
            shutil.rmtree(sample_tmp, ignore_errors=True)
        if xdg.exists():
            shutil.rmtree(xdg, ignore_errors=True)


def sample_key(sample: dict) -> str:
    return f"{sample['scenario']}:{sample['variant']}"


def group_samples_by_key(samples: list[dict]) -> dict[str, list[dict]]:
    groups: dict[str, list[dict]] = {}
    for sample in samples:
        groups.setdefault(sample_key(sample), []).append(sample)
    return groups


def aggregate_records(samples: list[dict], records: list[dict]) -> dict[str, list[dict]]:
    by_id: dict[str, dict] = {}
    for record in records:
        sample_id = record.get("sample_id")
        if sample_id in by_id:
            raise ValueError(f"duplicate record for sample {sample_id!r}")
        by_id[sample_id] = record
    missing = [sample["sample_id"] for sample in samples if sample["sample_id"] not in by_id]
    if missing:
        raise ValueError(f"missing sample records: {missing}")
    grouped: dict[str, list[dict]] = {}
    for sample in samples:
        grouped.setdefault(sample_key(sample), []).append(by_id[sample["sample_id"]])
    return grouped


def run_samples_parallel(
    samples: list[dict],
    jobs: int,
    runner_fn,
    on_record=None,
) -> list[dict]:
    if not samples:
        return []
    if jobs <= 1:
        records: list[dict] = []
        for sample in samples:
            record = runner_fn(sample)
            records.append(record)
            if on_record is not None:
                on_record(record)
        return records
    groups = group_samples_by_key(samples)
    record_lock = threading.Lock()

    def run_group(group: list[dict]) -> list[dict]:
        local: list[dict] = []
        for sample in group:
            record = runner_fn(sample)
            local.append(record)
            if on_record is not None:
                with record_lock:
                    on_record(record)
        return local

    executor = ThreadPoolExecutor(max_workers=min(jobs, len(groups)))
    futures = [executor.submit(run_group, group) for group in groups.values()]
    records = []
    try:
        for future in as_completed(futures):
            records.extend(future.result())
    except BaseException:
        _terminate_active_samples()
        for future in futures:
            future.cancel()
        executor.shutdown(wait=True, cancel_futures=True)
        raise
    else:
        executor.shutdown(wait=True)
    return records


def resolve_jobs(value: int | None) -> int:
    if value is not None:
        if value < 1:
            raise ValueError(f"--jobs must be >= 1: {value}")
        return value
    raw = os.environ.get("NVIM_PILOT_JOBS")
    if raw is not None and raw.strip():
        try:
            parsed = int(raw)
        except ValueError as error:
            raise ValueError(f"NVIM_PILOT_JOBS must be a positive integer: {raw!r}") from error
        if parsed < 1:
            raise ValueError(f"NVIM_PILOT_JOBS must be >= 1: {parsed}")
        return parsed
    cpu = os.cpu_count() or 2
    return min(4, max(1, cpu // 2))


def _nextest_version() -> tuple[str | None, str | None]:
    try:
        proc = subprocess.run(
            ["cargo", "nextest", "--version"],
            cwd=ROOT,
            text=True,
            capture_output=True,
            timeout=30,
            check=False,
        )
    except OSError as error:
        return None, f"cannot run cargo nextest: {error}"
    first_lines = (proc.stdout or "").splitlines()[:1]
    if proc.returncode != 0 or not first_lines:
        detail = (proc.stderr or "").strip() or "no output"
        return None, f"cargo nextest --version failed: {detail}"
    match = re.search(r"(\d+)\.(\d+)\.(\d+)", first_lines[0])
    if not match:
        return None, f"unexpected cargo-nextest version output: {first_lines[0]!r}"
    version = tuple(int(part) for part in match.groups())
    version_str = ".".join(str(part) for part in version)
    if version < MIN_NEXTEST_VERSION:
        return None, (
            f"cargo-nextest {version_str} is older than required "
            f"{MIN_NEXTEST_VERSION_STR}"
        )
    return version_str, None


def _precompile_nextest() -> tuple[bool, str | None]:
    try:
        proc = subprocess.run(
            ["cargo", "nextest", "list", "--locked", "--tests", "--message-format", "json"],
            cwd=ROOT,
            text=True,
            capture_output=True,
            check=False,
        )
    except OSError as error:
        return False, str(error)
    if proc.returncode != 0:
        detail = (proc.stderr or "").strip() or (proc.stdout or "").strip() or "no output"
        return False, detail
    try:
        data = json.loads(proc.stdout or "")
    except json.JSONDecodeError as error:
        return False, f"cargo nextest list returned invalid JSON: {error}"
    if not isinstance(data, dict) or not isinstance(data.get("rust-suites"), dict):
        return False, "cargo nextest list JSON lacks rust-suites metadata"
    return True, None


def run_mode(args: argparse.Namespace) -> int:
    scenarios = split_scenarios(args.scenarios)
    samples = expected_samples(args.mode, args.platform, scenarios)
    candidate_commit = args.candidate_commit
    if candidate_commit in (None, "", "unknown"):
        candidate_commit = _git_head()
    neovim_version = args.neovim_version or _extract_neovim_version()
    if args.dry_run:
        print(
            json.dumps(
                {
                    "schema_version": EVIDENCE_SCHEMA,
                    "mode": args.mode,
                    "platform": args.platform,
                    "candidate_commit": candidate_commit,
                    "neovim_version": neovim_version,
                    "expected_count": len(samples),
                    "variant_tests": {
                        item["sample_id"]: expected_tests_for(item["scenario"], item["variant"])
                        for item in samples
                    },
                    "samples": samples,
                },
                indent=2,
            )
        )
        return 0
    runner = args.runner
    try:
        jobs_count = resolve_jobs(args.jobs)
    except ValueError as error:
        print(f"accept_cockpit: {error}", file=sys.stderr)
        return 2
    nextest_version = None
    if runner == "nextest":
        nextest_version, error = _nextest_version()
        if error:
            print(f"accept_cockpit: {error}", file=sys.stderr)
            return 1
        ok, error = _precompile_nextest()
        if not ok:
            print(f"accept_cockpit: nextest precompile failed: {error}", file=sys.stderr)
            return 1
    out_dir = Path(args.out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    log_dir = out_dir / "logs"
    log_dir.mkdir(parents=True, exist_ok=True)
    print(
        f"runner={runner} jobs={jobs_count} cargo-nextest={nextest_version or 'not-used'}",
        flush=True,
    )

    def run_one(sample: dict) -> dict:
        return run_sample(
            sample,
            candidate_commit,
            neovim_version,
            runner=runner,
            log_dir=log_dir,
        )

    def on_record(record: dict) -> None:
        print(
            f"{record['status']:8} {record['sample_id']} ({record['duration_ms']} ms)",
            flush=True,
        )

    old_int = signal.getsignal(signal.SIGINT)
    old_term = signal.getsignal(signal.SIGTERM)
    handlers_installed = False

    def handle_signal(signum: int, _frame: object) -> None:
        _terminate_active_samples()
        raise _TerminationRequested(signum)

    try:
        signal.signal(signal.SIGINT, handle_signal)
        signal.signal(signal.SIGTERM, handle_signal)
        handlers_installed = True
    except ValueError:
        pass
    try:
        records = run_samples_parallel(samples, jobs_count, run_one, on_record)
    except _TerminationRequested as exc:
        print(
            f"interrupted by signal {exc.signum}; terminated active samples and cleaned temporary directories",
            file=sys.stderr,
            flush=True,
        )
        return 128 + exc.signum
    except KeyboardInterrupt:
        _terminate_active_samples()
        print(
            "interrupted; terminated active samples and cleaned temporary directories",
            file=sys.stderr,
            flush=True,
        )
        return 130
    finally:
        if handlers_installed:
            signal.signal(signal.SIGINT, old_int)
            signal.signal(signal.SIGTERM, old_term)

    try:
        group = aggregate_records(samples, records)
    except ValueError as error:
        print(f"accept_cockpit: {error}", file=sys.stderr)
        return 1
    failures = 0
    for key, records in group.items():
        for record in records:
            if record["status"] != "passed":
                failures += 1
        shard = {
            "schema_version": EVIDENCE_SCHEMA,
            "shard_id": f"{args.platform}-{sanitize_fragment(key)}",
            "mode": args.mode,
            "platform": args.platform,
            "candidate_commit": candidate_commit,
            "neovim_version": neovim_version,
            "runner": runner,
            "samples": records,
        }
        if nextest_version is not None:
            shard["cargo_nextest_version"] = nextest_version
        path = out_dir / f"{sanitize_fragment(shard['shard_id'])}.json"
        path.write_text(json.dumps(shard, indent=2) + "\n", encoding="utf-8")
    print(f"wrote {len(group)} shards to {out_dir}; failed={failures}")
    return 1 if failures else 0


def split_scenarios(raw: str | None) -> list[str] | None:
    if not raw:
        return None
    items = [item.strip() for item in raw.split(",") if item.strip()]
    unknown = [item for item in items if item not in MATRIX]
    if unknown:
        raise SystemExit(f"unknown scenarios: {unknown}")
    return items


def load_report_shards(directory: Path) -> list[dict]:
    shards = []
    for path in sorted(directory.glob("*.json")):
        try:
            data = json.loads(path.read_text(encoding="utf-8"))
        except Exception as error:  # noqa: BLE001
            raise SystemExit(f"invalid report shard {path.name}: {error}")
        if isinstance(data, dict) and isinstance(data.get("samples"), list):
            shard = dict(data)
            shard["_source"] = path.name
            shards.append(shard)
        else:
            raise SystemExit(f"invalid report shard schema: {path.name}")
    return shards


def _non_empty_string(value: object) -> bool:
    return isinstance(value, str) and bool(value.strip())


def _cleanup_verified(sample: dict) -> bool:
    cleanup = sample.get("cleanup")
    if not isinstance(cleanup, dict):
        return False
    if cleanup.get("source") != "external_observation":
        return False
    return (
        cleanup.get("process_reaped") is True
        and cleanup.get("directory_removed") is True
        and cleanup.get("verified") is True
    )


def _validate_sample_consistency(sample: dict, sample_id: str) -> list[dict]:
    """Business/evidence consistency checks; returns list of first diffs."""
    diffs: list[dict] = []
    status = sample.get("status")

    if sample.get("business_ok") is False and status == "passed":
        diffs.append({"path": "business_ok", "expected": True, "actual": False})

    if "expected" in sample and "actual" in sample:
        diff = find_first_diff(sample["expected"], sample["actual"])
        if diff is not None and status == "passed":
            diffs.append({"path": f"business.{diff['path']}", "detail": diff})

    batch = sample.get("batch_digest")
    evidence = sample.get("evidence")
    if isinstance(evidence, dict) and status == "passed":
        if batch is not None and evidence.get("batch_digest") != batch:
            diffs.append(
                {
                    "path": "evidence.batch_digest",
                    "expected": batch,
                    "actual": evidence.get("batch_digest"),
                }
            )
        run = sample.get("run")
        if isinstance(run, dict) and evidence.get("run_id") is not None and run.get("run_id") is not None:
            if evidence.get("run_id") != run.get("run_id"):
                diffs.append(
                    {
                        "path": "evidence.run_id",
                        "expected": run.get("run_id"),
                        "actual": evidence.get("run_id"),
                    }
                )

    ui = sample.get("ui")
    if isinstance(ui, dict) and status == "passed":
        baseline_frame = ui.get("baseline_frame_id")
        if baseline_frame is not None and ui.get("frame_id") == baseline_frame:
            diffs.append(
                {
                    "path": "ui.frame_id",
                    "expected": "new frame distinct from baseline",
                    "actual": baseline_frame,
                }
            )

    # Preserve first timeout observation separately from late terminal result.
    if sample.get("initial_timed_out") is True:
        first_obs = sample.get("first_observation")
        first_status = isinstance(first_obs, dict) and first_obs.get("status")
        if first_status != "timeout":
            diffs.append(
                {
                    "path": "first_observation.status",
                    "expected": "timeout",
                    "actual": first_status if first_status is not None else first_obs,
                }
            )
        elif status == "passed" and sample.get("late_completed") is not True:
            diffs.append(
                {
                    "path": "late_completed",
                    "expected": True,
                    "actual": sample.get("late_completed"),
                }
            )

    # Project provenance: old project cannot masquerade as newly generated one.
    project = sample.get("project")
    if isinstance(project, dict):
        expected_origin = project.get("expected_origin", "generated_in_sample")
        if project.get("origin") != expected_origin:
            diffs.append(
                {
                    "path": "project.origin",
                    "expected": expected_origin,
                    "actual": project.get("origin"),
                }
            )
        if (
            project.get("preexisting_sha256") is not None
            and project.get("initial_sha256") == project.get("preexisting_sha256")
        ):
            diffs.append(
                {
                    "path": "project.initial_sha256",
                    "expected": "distinct from pre-existing project",
                    "actual": project.get("initial_sha256"),
                }
            )
    return diffs


def validate_reports(
    shards: list[dict],
    *,
    mode: str,
    platform: str,
    candidate_commit: str,
    neovim_version: str | None = None,
    scenarios: list[str] | None = None,
) -> dict:
    expected = expected_samples(mode, platform, scenarios)
    expected_by_id = {item["sample_id"]: item for item in expected}
    seen: dict[str, dict] = {}
    seen_execution_ids: dict[str, str] = {}
    duplicates_deduped = 0
    conflicts: list[str] = []
    wrong_context: list[str] = []
    business_mismatches: list[dict] = []
    provenance_or_evidence: list[dict] = []
    first_failures: list[dict] = []
    diagnostic_retries: list[dict] = []
    cleanup_failures: list[str] = []
    unknown_processes: list[str] = []

    for shard in shards:
        source_label = shard.get("_source") or shard.get("shard_id")
        shard_id = shard.get("shard_id")
        shard_commit = shard.get("candidate_commit")
        shard_platform = shard.get("platform")
        shard_nv = shard.get("neovim_version")
        if not _non_empty_string(shard_id):
            conflicts.append(f"{source_label}: shard_id missing")
        if not _non_empty_string(shard_nv):
            wrong_context.append(f"{source_label}: neovim_version missing or empty")
        if not _non_empty_string(candidate_commit) or candidate_commit == "unknown":
            wrong_context.append(f"{source_label}: candidate_commit is unknown/empty")
        if shard_commit != candidate_commit:
            wrong_context.append(
                f"{source_label}: candidate_commit {shard_commit!r} != {candidate_commit!r}"
            )
        if shard_platform != platform:
            wrong_context.append(
                f"{source_label}: platform {shard_platform!r} != {platform!r}"
            )
        if neovim_version and shard_nv != neovim_version:
            wrong_context.append(
                f"{source_label}: neovim_version {shard_nv!r} != {neovim_version!r}"
            )
        seen_in_shard: set[str] = set()
        for sample in shard.get("samples", []):
            sample_id = sample.get("sample_id")
            if not _non_empty_string(sample_id):
                conflicts.append(f"{source_label}: sample without id")
                continue
            if sample_id in seen_in_shard:
                conflicts.append(f"{source_label}: duplicate sample id inside shard: {sample_id}")
                continue
            seen_in_shard.add(sample_id)
            if sample.get("retry_of"):
                if not _non_empty_string(sample.get("retry_of")):
                    conflicts.append(f"{sample_id}: retry_of must be a non-empty sample id")
                diagnostic_retries.append(
                    {
                        "sample_id": sample_id,
                        "retry_of": sample.get("retry_of"),
                        "status": sample.get("status"),
                    }
                )
                continue
            if sample_id not in expected_by_id:
                conflicts.append(f"unexpected or cross-commit sample: {sample_id}")
                continue
            if sample.get("candidate_commit") != candidate_commit:
                wrong_context.append(f"{sample_id}: cross-commit or missing sample candidate_commit")
                continue
            if sample.get("platform") != platform:
                wrong_context.append(f"{sample_id}: wrong or missing platform payload")
                continue
            sample_nv = sample.get("neovim_version")
            if not _non_empty_string(sample_nv):
                wrong_context.append(f"{sample_id}: missing sample neovim_version")
            elif sample_nv != shard_nv:
                wrong_context.append(f"{sample_id}: sample neovim_version differs from shard")

            expected_scenario = expected_by_id[sample_id]["scenario"]
            expected_variant = expected_by_id[sample_id]["variant"]
            if sample.get("scenario") != expected_scenario or sample.get("variant") != expected_variant:
                conflicts.append(
                    f"{sample_id}: scenario/variant mismatch ({sample.get('scenario')}/{sample.get('variant')})"
                )
                continue

            expected_tests = expected_tests_for(expected_scenario, expected_variant)
            executed_tests = sample.get("executed_tests")
            sample_is_blocked = sample.get("status") == "blocked"
            if not sample_is_blocked and (
                not isinstance(executed_tests, list)
                or not executed_tests
                or sorted(executed_tests) != sorted(expected_tests)
            ):
                conflicts.append(
                    f"{sample_id}: executed_tests {executed_tests!r} != expected {expected_tests!r}"
                )

            execution_id = sample.get("execution_id")
            if not _non_empty_string(execution_id):
                conflicts.append(f"{sample_id}: missing execution_id")
            elif execution_id in seen_execution_ids and seen_execution_ids[execution_id] != sample_id:
                conflicts.append(
                    f"{sample_id}: execution record {execution_id} reused from {seen_execution_ids[execution_id]}"
                )
            else:
                seen_execution_ids[execution_id] = sample_id

            if expected_scenario == "CP24":
                auth = sample.get("cp24_authorization")
                if not (isinstance(auth, dict) and auth.get("verified") is True and sample.get("status") == "passed"):
                    if sample.get("status") == "passed" or not isinstance(auth, dict):
                        conflicts.append(f"{sample_id}: CP24 passed without verified authorization")

            if sample_id in seen:
                previous = seen[sample_id]
                prev_shard = previous.get("_shard_id")
                comparable_a = {
                    k: v
                    for k, v in previous.items()
                    if k not in {"duration_ms", "first_failure", "_shard_id"}
                }
                comparable_b = {
                    k: v for k, v in sample.items() if k not in {"duration_ms", "first_failure"}
                }
                if prev_shard == shard_id and comparable_a == comparable_b:
                    duplicates_deduped += 1
                else:
                    conflicts.append(f"conflicting duplicate sample id: {sample_id}")
                continue
            sample_copy = dict(sample)
            sample_copy["_shard_id"] = shard_id
            seen[sample_id] = sample_copy

            cleanup = sample.get("cleanup") or {}
            if sample.get("status") != "blocked" and not _cleanup_verified(sample):
                cleanup_failures.append(sample_id)
                if isinstance(cleanup, dict) and (
                    cleanup.get("timed_out") is True
                    or sample.get("timed_out") is True
                    or cleanup.get("leftover_processes") is None
                ):
                    unknown_processes.append(sample_id)
            status = sample.get("status", "incomplete")
            if status != "passed":
                first_failures.append(
                    {
                        "sample_id": sample_id,
                        "scenario": sample.get("scenario"),
                        "status": status,
                        "retry_of": sample.get("retry_of"),
                        "first_failure": sample.get("first_failure"),
                        "first_diff": sample.get("first_diff"),
                    }
                )
            consistency_diffs = _validate_sample_consistency(sample, sample_id)
            for item in consistency_diffs:
                entry = {"sample_id": sample_id, "first_diff": item, "all": consistency_diffs}
                if "detail" in item:
                    business_mismatches.append(entry)
                else:
                    provenance_or_evidence.append(entry)

    missing = sorted(set(expected_by_id) - set(seen))
    status_counts: dict[str, int] = {}
    business_ok_count = 0
    normal_success_samples: list[str] = []
    for sample_id, sample in seen.items():
        status = sample.get("status", "incomplete")
        status_counts[status] = status_counts.get(status, 0) + 1
        if status not in VALID_STATUS:
            conflicts.append(f"{sample_id}: invalid status {status!r}")
        if sample.get("business_ok") is True or (sample.get("business_ok") is None and status == "passed"):
            business_ok_count += 1
        if status == "passed" and _cleanup_verified(sample):
            normal_success_samples.append(sample_id)

    ok = not (
        missing
        or conflicts
        or wrong_context
        or cleanup_failures
        or first_failures
        or business_mismatches
        or provenance_or_evidence
    )
    return {
        "schema_version": EVIDENCE_SCHEMA,
        "ok": ok,
        "mode": mode,
        "platform": platform,
        "candidate_commit": candidate_commit,
        "expected_samples": len(expected_by_id),
        "observed_samples": len(seen),
        "status_counts": status_counts,
        "business_ok_count": business_ok_count,
        "normal_success_samples": sorted(normal_success_samples),
        "duplicates_deduped": duplicates_deduped,
        "missing": missing,
        "conflicts": conflicts,
        "wrong_context": wrong_context,
        "cleanup_failures": cleanup_failures,
        "unknown_process_samples": sorted(set(unknown_processes)),
        "business_mismatches": business_mismatches,
        "evidence_or_provenance_mismatches": provenance_or_evidence,
        "first_failures": first_failures,
        "diagnostic_retries": diagnostic_retries,
    }


def _self_test_shard(samples: list[dict], *, commit: str = "candidate-sha", platform: str = "linux", nv: str | None = "0.13.0") -> dict:
    return {
        "schema_version": EVIDENCE_SCHEMA,
        "shard_id": "test-shard",
        "platform": platform,
        "candidate_commit": commit,
        "neovim_version": nv,
        "samples": samples,
    }


def _sample(sample_id: str, scenario: str, variant: str, *, status: str = "passed", commit: str = "candidate-sha", platform: str = "linux", execution_id: str | None = None) -> dict:
    cleanup = {
        "process_reaped": status == "passed",
        "directory_removed": status == "passed",
        "verified": status == "passed",
        "source": "external_observation",
    }
    return {
        "sample_id": sample_id,
        "scenario": scenario,
        "variant": variant,
        "candidate_commit": commit,
        "platform": platform,
        "neovim_version": "0.13.0",
        "status": status,
        "business_ok": status == "passed",
        "exit_code": 0 if status == "passed" else 1,
        "timed_out": False,
        "executed_tests": expected_tests_for(scenario, variant),
        "execution_id": execution_id or f"exec-{sample_id}",
        "cp24_authorization": {"env": "NVIM_PILOT_CP24_AUTHORIZED", "verified": True},
        "cleanup": cleanup,
        "first_failure": None if status == "passed" else "first assertion diff",
        "first_diff": None if status == "passed" else {"path": "probe.snapshot.title", "expected": "A", "actual": "B"},
    }


def self_test() -> int:
    mode = "pr"
    platform = "linux"
    commit = "candidate-sha"
    expected = expected_samples(mode, platform, ["CP01"])
    passed = [_sample(item["sample_id"], "CP01", "direct_atomic") for item in expected]

    def run(samples: list[dict] | list[list[dict]], **kwargs: object) -> dict:
        shards = [
            _self_test_shard(group, nv=kwargs.get("shard_nv", "0.13.0"))  # type: ignore[arg-type]
            for group in (samples if samples and isinstance(samples[0], list) else [samples])
        ]
        return validate_reports(
            shards,
            mode=mode,
            platform=platform,
            candidate_commit=str(kwargs.get("commit", commit)),
            neovim_version=kwargs.get("nv", None),  # type: ignore[arg-type]
            scenarios=["CP01"],
        )

    cases: list[tuple[str, bool, object]] = []

    result = run(passed)
    cases.append(("complete expected samples pass (normal control)", result["ok"], result))

    duplicated = run([passed, passed])
    cases.append(
        ("duplicate identical shard replay is deduplicated", duplicated["ok"] and duplicated["duplicates_deduped"] >= 3, duplicated)
    )

    missing = run(passed[:-1])
    cases.append(("missing independent repeat fails", not missing["ok"] and len(missing["missing"]) == 1, missing))

    shard_a = _self_test_shard(passed[:2])
    deleted_shard = validate_reports([shard_a], mode=mode, platform=platform, candidate_commit=commit, scenarios=["CP01"])
    cases.append(("deleted report shard fails aggregation", not deleted_shard["ok"] and len(deleted_shard["missing"]) == 1, deleted_shard))

    conflict_samples = [dict(passed[0]), dict(passed[0], status="failed")]
    conflicting = run(conflict_samples)
    cases.append(("conflicting duplicate sample id fails", not conflicting["ok"] and bool(conflicting["conflicts"]), conflicting))

    failed_first = [dict(passed[0], status="failed"), passed[1], passed[2]]
    retry = _sample("linux:CP01:direct_atomic:r1:retry1", "CP01", "direct_atomic", status="passed")
    retry["retry_of"] = passed[0]["sample_id"]
    first_failure = run([failed_first, [retry]])
    cases.append(
        (
            "retry success keeps original first failure",
            not first_failure["ok"]
            and any(item["sample_id"] == passed[0]["sample_id"] for item in first_failure["first_failures"])
            and any(item["retry_of"] == passed[0]["sample_id"] for item in first_failure["diagnostic_retries"]),
            first_failure,
        )
    )

    old_commit = [_sample(item["sample_id"], "CP01", "direct_atomic", commit="old-sha") for item in expected]
    stale = run(old_commit)
    cases.append(("old commit green report cannot pass new candidate", not stale["ok"] and bool(stale["wrong_context"]), stale))

    dirty = [dict(passed[0], cleanup={"process_reaped": False, "directory_removed": False, "verified": False, "source": "external_observation"}), passed[1], passed[2]]
    cleanup_fail = run(dirty)
    cases.append(("unverified cleanup fails", not cleanup_fail["ok"] and bool(cleanup_fail["cleanup_failures"]), cleanup_fail))

    # AE4 and U5 adversarial additions (each is also a KTD5 error control).
    zero_match = run([dict(passed[0], executed_tests=[]), passed[1], passed[2]])
    cases.append(("zero matched tests despite exit 0 rejected", not zero_match["ok"] and bool(zero_match["conflicts"]), zero_match))

    wrong_tests = run([dict(passed[0], executed_tests=["cp06_wrong_test"]), passed[1], passed[2]])
    cases.append(("variant/test mismatch rejected", not wrong_tests["ok"] and bool(wrong_tests["conflicts"]), wrong_tests))

    reused_exec = run([passed[0], dict(passed[1], execution_id=passed[0]["execution_id"]), passed[2]])
    cases.append(("two variants reusing one execution record rejected", not reused_exec["ok"] and any("reused" in c for c in reused_exec["conflicts"]), reused_exec))

    dup_inside_shard = run([passed[0], passed[0], passed[1], passed[2]])
    cases.append(("duplicate sample id inside one shard rejected", not dup_inside_shard["ok"] and any("duplicate sample id inside shard" in c for c in dup_inside_shard["conflicts"]), dup_inside_shard))

    no_version_shard = validate_reports([_self_test_shard(passed, nv=None)], mode=mode, platform=platform, candidate_commit=commit, scenarios=["CP01"])
    cases.append(("missing neovim version on shard rejected", not no_version_shard["ok"] and bool(no_version_shard["wrong_context"]), no_version_shard))

    no_sample_version = run([dict(passed[0], neovim_version=""), passed[1], passed[2]])
    cases.append(("missing neovim version on sample rejected", not no_sample_version["ok"] and bool(no_sample_version["wrong_context"]), no_sample_version))

    skipped_case = run([dict(passed[0], status="skipped"), passed[1], passed[2]])
    cases.append(("skipped required sample rejected", not skipped_case["ok"] and skipped_case["status_counts"].get("skipped") == 1, skipped_case))

    self_report_cleanup = run([dict(passed[0], cleanup={"process_reaped": True, "directory_removed": True, "verified": True, "source": "self_report"}), passed[1], passed[2]])
    cases.append(("self-reported-only cleanup proof rejected", not self_report_cleanup["ok"] and bool(self_report_cleanup["cleanup_failures"]), self_report_cleanup))

    # Business vs cleanup matrix: only business ok + cleanup ok is normal success.
    m1 = _sample("linux:CP01:direct_atomic:r1", "CP01", "direct_atomic")
    m2 = _sample("linux:CP01:direct_atomic:r2", "CP01", "direct_atomic")
    m3 = _sample("linux:CP01:direct_atomic:r3", "CP01", "direct_atomic")
    matrix_ok = run([m1, m2, m3])
    cases.append(("business ok + cleanup ok is the only normal success", matrix_ok["ok"] and len(matrix_ok["normal_success_samples"]) == 3, matrix_ok))

    m_dirty_dir = copy.deepcopy(m1)
    m_dirty_dir["cleanup"]["directory_removed"] = False
    m_dirty_dir["cleanup"]["verified"] = False
    matrix_dirty = run([m_dirty_dir, m2, m3])
    cases.append(
        (
            "business ok + directory still present rejected with business/cleanup separated",
            not matrix_dirty["ok"]
            and matrix_dirty["cleanup_failures"] == [m1["sample_id"]]
            and not matrix_dirty["first_failures"]
            and matrix_dirty["business_ok_count"] == 3,
            matrix_dirty,
        )
    )

    m_biz_fail = copy.deepcopy(m1)
    m_biz_fail["status"] = "failed"
    m_biz_fail["business_ok"] = False
    m_biz_fail["first_failure"] = "business probe mismatch"
    matrix_biz_fail = run([m_biz_fail, m2, m3])
    cases.append(
        (
            "business failed + cleanup ok separated in reports",
            not matrix_biz_fail["ok"]
            and not matrix_biz_fail["cleanup_failures"]
            and len(matrix_biz_fail["first_failures"]) == 1
            and len(matrix_biz_fail["normal_success_samples"]) == 2,
            matrix_biz_fail,
        )
    )

    m_timeout = copy.deepcopy(m1)
    m_timeout.update({"status": "incomplete", "business_ok": False, "timed_out": True, "exit_code": None})
    m_timeout["cleanup"] = {"process_reaped": False, "directory_removed": True, "verified": False, "source": "external_observation", "timed_out": True}
    matrix_timeout = run([m_timeout, m2, m3])
    cases.append(
        (
            "exit timeout with unknown process state rejected and not counted normal",
            not matrix_timeout["ok"] and m1["sample_id"] not in matrix_timeout["normal_success_samples"] and m1["sample_id"] in matrix_timeout["unknown_process_samples"],
            matrix_timeout,
        )
    )

    # First diff localization: correct title + empty items, stale frame, wrong install source.
    expected_biz = {"title": "JointV2", "selected": 2, "items": ["One", "Two", "Three"]}
    diff_items = find_first_diff(expected_biz, {"title": "JointV2", "selected": 2, "items": []})
    cases.append(("correct title with empty items finds items first diff", diff_items is not None and diff_items["path"] == "items", diff_items))
    diff_list = find_first_diff(expected_biz, {"title": "JointV2", "selected": 2, "items": ["One", "Three", "Two"]})
    cases.append(("reordered items caught by exact ordered comparison", diff_list is not None and str(diff_list["path"]).startswith("items["), diff_list))

    items_sample = copy.deepcopy(m1)
    items_sample["expected"] = expected_biz
    items_sample["actual"] = {"title": "JointV2", "selected": 2, "items": []}
    items_agg = run([items_sample, m2, m3])
    cases.append(("aggregator rejects passing sample with business first diff", not items_agg["ok"] and bool(items_agg["business_mismatches"]), items_agg))

    stale_frame = copy.deepcopy(m1)
    stale_frame["ui"] = {"frame_id": "frame-1", "baseline_frame_id": "frame-1", "matched": True}
    stale_agg = run([stale_frame, m2, m3])
    cases.append(("stale frame matching text cannot satisfy passing sample", not stale_agg["ok"] and bool(stale_agg["evidence_or_provenance_mismatches"]), stale_agg))

    wrong_src = find_first_diff({"path": "/tree/lib/lua/joint/init.lua", "sha256": "b-sha"}, {"path": "/old/lib/lua/joint/init.lua", "sha256": "a-sha"})
    cases.append(("wrong install module source found as first diff", wrong_src is not None and wrong_src["path"] == "path", wrong_src))

    # A digest paired with B run record / evidence mismatch.
    a_digest_b_run = copy.deepcopy(m1)
    a_digest_b_run.update({"batch_digest": "digest-A", "evidence": {"batch_digest": "digest-B", "run_id": 7}, "run": {"run_id": 7}})
    a_b_agg = run([a_digest_b_run, m2, m3])
    cases.append(("A summary digest with B run evidence rejected", not a_b_agg["ok"] and bool(a_b_agg["evidence_or_provenance_mismatches"]), a_b_agg))

    # Timeout then late success overwriting first timeout.
    overwritten_timeout = copy.deepcopy(m1)
    overwritten_timeout.update({"initial_timed_out": True, "first_observation": {"status": "ok"}, "late_completed": True})
    overwrite_agg = run([overwritten_timeout, m2, m3])
    cases.append(("late success overwriting first timeout rejected", not overwrite_agg["ok"] and bool(overwrite_agg["evidence_or_provenance_mismatches"]), overwrite_agg))

    preserved_timeout = copy.deepcopy(m1)
    preserved_timeout.update({"initial_timed_out": True, "first_observation": {"status": "timeout", "reason": "deadline"}, "late_completed": True})
    preserved_agg = run([preserved_timeout, m2, m3])
    cases.append(("preserved first timeout plus explicit late record accepted by evidence check", preserved_agg["ok"], preserved_agg))

    # Old project masquerading as newly generated project.
    old_proj = copy.deepcopy(m1)
    old_proj["project"] = {"origin": "preexisting", "expected_origin": "generated_in_sample", "initial_sha256": "same", "preexisting_sha256": "same"}
    old_proj_agg = run([old_proj, m2, m3])
    cases.append(("pre-existing old project masquerading as new rejected", not old_proj_agg["ok"] and any(item["first_diff"]["path"] == "project.origin" for item in old_proj_agg["evidence_or_provenance_mismatches"]), old_proj_agg))

    # Cargo output parser KTD5 control: real ok line vs zero-match/ignored/failure lines.
    sample_out = parse_cargo_test_output("test cp01_a ... ok\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured\n")
    empty_out = parse_cargo_test_output("running 0 tests\ntest result: ok. 0 passed; 0 failed; 0 ignored\n")
    eleven_out = parse_cargo_test_output("test result: ok. 11 passed; 0 failed; 0 ignored\n")
    cases.append(
        (
            "cargo output parser distinguishes zero and 11 from 1 and records test names",
            sample_out["executed_tests"] == ["cp01_a"] and sample_out["passed_count"] == 1 and empty_out["passed_count"] == 0 and eleven_out["passed_count"] == 11,
            {"one": sample_out, "zero": empty_out, "eleven": eleven_out},
        )
    )

    fixture_dir = ROOT / "tests" / "fixtures" / "nextest"

    def nextest_fixture(name: str) -> str:
        return (fixture_dir / name).read_text(encoding="utf-8")

    nextest_pass = parse_nextest_libtest_output(nextest_fixture("pass.jsonl"))
    cases.append(
        (
            "nextest libtest-json pass fixture parsed and accepted",
            nextest_pass["executed_tests"] == ["cp_fixture_passes"]
            and nextest_pass["passed_count"] == 1
            and nextest_pass["failed_count"] == 0
            and nextest_pass["ignored_count"] == 0
            and nextest_pass["has_summary"] is True
            and nextest_pass["parse_error"] is None
            and _business_ok(0, False, nextest_pass, ["cp_fixture_passes"]),
            nextest_pass,
        )
    )

    nextest_failed = parse_nextest_libtest_output(nextest_fixture("failed.jsonl"))
    cases.append(
        (
            "nextest libtest-json failed fixture keeps first panic text and fails",
            nextest_failed["executed_tests"] == ["cp_fixture_fails"]
            and nextest_failed["failed_count"] == 1
            and nextest_failed["parse_error"] is None
            and "boom fixture failure" in nextest_failed["failure_output"]
            and not _business_ok(100, False, nextest_failed, ["cp_fixture_fails"])
            and not _business_ok(0, False, nextest_failed, ["cp_fixture_fails"]),
            nextest_failed,
        )
    )

    nextest_ignored = parse_nextest_libtest_output(nextest_fixture("ignored.jsonl"))
    cases.append(
        (
            "nextest libtest-json ignored fixture fails despite zero failures",
            nextest_ignored["executed_tests"] == []
            and nextest_ignored["ignored_count"] == 1
            and nextest_ignored["test_results"].get("cp_fixture_ignored") == "ignored"
            and nextest_ignored["has_summary"] is True
            and nextest_ignored["parse_error"] is None
            and not _business_ok(0, False, nextest_ignored, ["cp_fixture_ignored"]),
            nextest_ignored,
        )
    )

    nextest_no_match = parse_nextest_libtest_output(nextest_fixture("no_match.jsonl"))
    cases.append(
        (
            "nextest zero matched tests cannot pass",
            nextest_no_match["has_summary"] is False
            and nextest_no_match["parse_error"] is None
            and nextest_no_match["executed_tests"] == []
            and not _business_ok(4, False, nextest_no_match, ["cp_fixture_passes"])
            and not _business_ok(0, False, nextest_no_match, ["cp_fixture_passes"]),
            nextest_no_match,
        )
    )

    nextest_no_summary = parse_nextest_libtest_output(nextest_fixture("no_summary.jsonl"))
    cases.append(
        (
            "nextest missing suite summary cannot pass",
            nextest_no_summary["has_summary"] is False
            and nextest_no_summary["parse_error"] is None
            and not _business_ok(0, False, nextest_no_summary, ["cp_fixture_passes"]),
            nextest_no_summary,
        )
    )

    nextest_corrupt = parse_nextest_libtest_output(nextest_fixture("corrupt.jsonl"))
    cases.append(
        (
            "nextest corrupt JSON line is rejected explicitly",
            nextest_corrupt["parse_error"] is not None
            and not nextest_corrupt["has_summary"]
            and not _business_ok(0, False, nextest_corrupt, ["cp_fixture_passes"]),
            nextest_corrupt,
        )
    )

    cases.append(
        (
            "nextest timed out run is never accepted as business pass",
            not _business_ok(0, True, nextest_pass, ["cp_fixture_passes"])
            and not _business_ok(None, True, nextest_pass, ["cp_fixture_passes"]),
            nextest_pass,
        )
    )

    aggregate_samples = expected_samples("pr", platform, ["CP01", "CP03"])
    aggregate_out_of_order = [
        _sample(item["sample_id"], item["scenario"], item["variant"])
        for item in reversed(aggregate_samples)
    ]
    aggregated = aggregate_records(aggregate_samples, aggregate_out_of_order)
    expected_group_keys: list[str] = []
    for item in aggregate_samples:
        key = sample_key(item)
        if key not in expected_group_keys:
            expected_group_keys.append(key)
    cases.append(
        (
            "out-of-order completions aggregate into original sample order",
            list(aggregated.keys()) == expected_group_keys
            and all(
                [record["sample_id"] for record in aggregated[key]]
                == [item["sample_id"] for item in aggregate_samples if sample_key(item) == key]
                for key in expected_group_keys
            ),
            {key: [record["sample_id"] for record in records] for key, records in aggregated.items()},
        )
    )

    serial_samples = expected_samples("pr", platform, ["CP01"])
    serial_lock = threading.Lock()
    serial_active: dict[str, int] = {}
    serial_overlap = [False]
    serial_intervals: dict[str, list[tuple[float, float]]] = {}

    def fake_serial_runner(sample: dict) -> dict:
        key = sample_key(sample)
        started_at = time.monotonic()
        with serial_lock:
            serial_active[key] = serial_active.get(key, 0) + 1
            if serial_active[key] > 1:
                serial_overlap[0] = True
        time.sleep(0.02)
        with serial_lock:
            serial_active[key] -= 1
            serial_intervals.setdefault(key, []).append((started_at, time.monotonic()))
        return {
            "sample_id": sample["sample_id"],
            "scenario": sample["scenario"],
            "variant": sample["variant"],
        }

    serial_records = run_samples_parallel(serial_samples, 3, fake_serial_runner)
    serial_aggregated = aggregate_records(serial_samples, serial_records)
    serial_key = sample_key(serial_samples[0])
    serial_ok = (
        not serial_overlap[0]
        and len(serial_intervals.get(serial_key, [])) == len(serial_samples)
        and [record["sample_id"] for record in serial_aggregated[serial_key]]
        == [sample["sample_id"] for sample in serial_samples]
    )
    cases.append(
        (
            "same scenario/variant repeats run serially and aggregate in order",
            serial_ok,
            {"intervals": serial_intervals, "overlap": serial_overlap[0]},
        )
    )

    failed = 0
    for name, ok, detail in cases:
        if ok:
            print(f"ok   {name}")
        else:
            failed += 1
            print(f"FAIL {name}: {detail}")
    print(f"{len(cases) - failed}/{len(cases)} evidence gate self-tests passed")
    return 1 if failed else 0


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--mode", choices=["pr", "nightly", "release"], default="pr")
    parser.add_argument("--platform", default="macos")
    parser.add_argument("--candidate-commit", default="unknown")
    parser.add_argument("--neovim-version", default=None)
    parser.add_argument("--scenarios", default=None)
    parser.add_argument("--out-dir", default="cockpit-evidence")
    parser.add_argument("--jobs", type=int, default=None)
    parser.add_argument("--runner", choices=["nextest", "cargo-test"], default="nextest")
    parser.add_argument("--dry-run", action="store_true")
    parser.add_argument("--run", action="store_true")
    parser.add_argument("--validate-dir", default=None)
    parser.add_argument("--json", action="store_true")
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()
    if args.self_test:
        return self_test()
    if args.validate_dir:
        scenarios = split_scenarios(args.scenarios)
        summary = validate_reports(
            load_report_shards(Path(args.validate_dir)),
            mode=args.mode,
            platform=args.platform,
            candidate_commit=args.candidate_commit,
            neovim_version=args.neovim_version,
            scenarios=scenarios,
        )
        print(json.dumps(summary, indent=2))
        return 0 if summary["ok"] else 1
    return run_mode(args)


if __name__ == "__main__":
    sys.exit(main())
