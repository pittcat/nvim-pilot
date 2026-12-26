#!/usr/bin/env python3
"""Scripted developer-time comparison: native, Pilot, Pilot + Cockpit.

Fixed tasks, fixed input state, fixed acceptance oracle and rotated mode
order. Each sample is an independent temporary project copy and process set.
No model API is called in this environment, so token counts are reported as
unavailable; results measure the workflow/tool overhead of the three modes
and are not presented as a live Agent-model benchmark.
"""

from __future__ import annotations

import argparse
import json
import os
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
FIXTURE = ROOT / "tests" / "fixtures" / "cockpit" / "demo_project"
sys.path.insert(0, str(ROOT / "tests"))
import plugin_dev_oracle as oracle  # noqa: E402

MODES = ["native", "pilot", "cockpit"]
TASKS = {
    "ui_change": {
        "baseline": {"title": "Alpha", "label": "Enter: 2", "revision": "ui-v1"},
        "expected": {"title": "Bench UI", "label": "Bench: 2", "revision": "ui-change"},
        "initial_edit": None,
        "edit": {"title": "Bench UI", "prefix": "Bench: ", "revision": "ui-change"},
    },
    "async_fault": {
        "baseline": {
            "title": "Async Broken",
            "label": "Enter: 2",
            "revision": "ui-broken",
        },
        "expected": {
            "title": "Async Fixed",
            "label": "Async: 2",
            "revision": "ui-fixed",
        },
        "initial_edit": {
            "title": "Async Broken",
            "prefix": "Enter: ",
            "revision": "ui-broken",
        },
        "edit": {"title": "Async Fixed", "prefix": "Async: ", "revision": "ui-fixed"},
    },
}


def pilot_bin() -> str:
    for candidate in (
        os.environ.get("NVIM_PILOT_BIN"),
        str(ROOT / "target" / "debug" / "nvim-pilot"),
        str(ROOT / "target" / "release" / "nvim-pilot"),
        shutil.which("nvim-pilot"),
    ):
        if candidate and Path(candidate).is_file():
            return candidate
    raise SystemExit("nvim-pilot binary not found; build it or set NVIM_PILOT_BIN")


def nvim_bin() -> str:
    found = os.environ.get("NVIM_BIN") or shutil.which("nvim")
    if not found:
        raise SystemExit("nvim not found")
    return found


def apply_edit(project: Path, edit: dict) -> None:
    init = project / "lua" / "demo_panel" / "init.lua"
    source = init.read_text(encoding="utf-8")
    lines = source.splitlines()
    replaced = False
    for index, line in enumerate(lines):
        if line.startswith("M.default_title ="):
            lines[index] = f"M.default_title = {json.dumps(edit['title'])}"
            replaced = True
            break
    if not replaced:
        raise RuntimeError("default_title marker missing")
    init.write_text("\n".join(lines) + "\n", encoding="utf-8")
    ui = project / "lua" / "demo_panel" / "ui.lua"
    ui.write_text(
        "local M = {}\n\n"
        "function M.format_counter(count)\n"
        f"  return {json.dumps(edit['prefix'])} .. tostring(count)\n"
        "end\n\n"
        "function M.revision_label()\n"
        f"  return {json.dumps(edit['revision'])}\n"
        "end\n\n"
        "return M\n",
        encoding="utf-8",
    )


class Mcp:
    def __init__(self, pilot: str, env: dict[str, str], cwd: Path):
        self.proc = subprocess.Popen(
            [pilot, "--connect", "manual"],
            cwd=cwd,
            env=env,
            text=True,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
        )
        self.next_id = 1
        self.calls = 0
        self._send(
            {
                "jsonrpc": "2.0",
                "id": 0,
                "method": "initialize",
                "params": {
                    "protocolVersion": "2025-03-26",
                    "capabilities": {},
                    "clientInfo": {"name": "bench", "version": "1"},
                },
            }
        )
        assert self.proc.stdin is not None and self.proc.stdout is not None
        self.proc.stdin.write('{"jsonrpc":"2.0","method":"notifications/initialized"}\n')
        self.proc.stdin.flush()
        self._read_until(0)

    def _send(self, message: dict) -> None:
        assert self.proc.stdin is not None
        self.proc.stdin.write(json.dumps(message) + "\n")
        self.proc.stdin.flush()

    def _read_until(self, wanted: int) -> dict:
        assert self.proc.stdout is not None
        while True:
            line = self.proc.stdout.readline()
            if not line:
                raise RuntimeError("MCP server closed stdout")
            try:
                value = json.loads(line)
            except json.JSONDecodeError:
                continue
            if value.get("id") == wanted:
                return value

    def call(self, name: str, arguments: dict) -> dict:
        self.calls += 1
        request_id = self.next_id
        self.next_id += 1
        self._send(
            {
                "jsonrpc": "2.0",
                "id": request_id,
                "method": "tools/call",
                "params": {"name": name, "arguments": arguments},
            }
        )
        response = self._read_until(request_id)
        if "error" in response and response["error"]:
            raise RuntimeError(str(response["error"]))
        content = response.get("result", {}).get("content", [])
        text = content[0].get("text", "") if content else ""
        return json.loads(text)

    def close(self) -> None:
        try:
            if self.proc.stdin:
                self.proc.stdin.close()
        except Exception:  # noqa: BLE001
            pass
        try:
            self.proc.wait(timeout=5)
        except subprocess.TimeoutExpired:
            self.proc.kill()
            self.proc.wait(timeout=5)


PROBE_LUA = r"""
local ok, init = pcall(require, "demo_panel")
local ok2, ui = pcall(require, "demo_panel.ui")
return {
  title = ok and init.default_title or nil,
  label = ok2 and ui.format_counter(2) or nil,
  revision = ok2 and ui.revision_label() or nil,
}
"""


def sandbox_probe(mcp: Mcp, experiment_id: str) -> dict:
    response = mcp.call(
        "debug_sandbox",
        {
            "action": "run",
            "experiment_id": experiment_id,
            "steps": [{"type": "lua", "code": PROBE_LUA}],
            "timeout_ms": 5000,
        },
    )
    return response["data"]["run"]["steps"][0]["result"]["returned"]


def start_mcp(temp: Path) -> Mcp:
    env = dict(os.environ)
    env["TMPDIR"] = str(temp)
    env["XDG_DATA_HOME"] = str(temp / "data")
    (temp / "data").mkdir(exist_ok=True)
    env["NVIM_PILOT_FORGE_DIR"] = str(ROOT / "forge")
    return Mcp(pilot_bin(), env, temp)


def create_sandbox(mcp: Mcp, project: Path) -> str:
    plan = mcp.call(
        "debug_sandbox",
        {
            "action": "plan",
            "mode": "custom",
            "plugin_dirs": [str(project)],
            "plugin_source": "link",
            "ui_backend": "persistent",
            "rows": 30,
            "cols": 100,
            "confirm_trusted": True,
            "allow_network": False,
        },
    )
    digest = plan["data"]["plan"]["trust_digest"]
    created = mcp.call(
        "debug_sandbox",
        {
            "action": "create",
            "mode": "custom",
            "plugin_dirs": [str(project)],
            "plugin_source": "link",
            "ui_backend": "persistent",
            "rows": 30,
            "cols": 100,
            "confirm_trusted": True,
            "trust_digest": digest,
            "allow_network": False,
        },
    )
    return created["data"]["experiment_id"]


def create_managed(mcp: Mcp, project: Path) -> str:
    plan = mcp.call(
        "debug_sandbox",
        {
            "action": "plan",
            "mode": "custom",
            "plugin_source": "link",
            "ui_backend": "persistent",
            "rows": 30,
            "cols": 100,
            "managed": {"target": str(project)},
            "confirm_trusted": True,
            "allow_network": False,
        },
    )
    digest = plan["data"]["plan"]["trust_digest"]
    created = mcp.call(
        "debug_sandbox",
        {
            "action": "create",
            "mode": "custom",
            "plugin_source": "link",
            "ui_backend": "persistent",
            "rows": 30,
            "cols": 100,
            "managed": {"target": str(project)},
            "confirm_trusted": True,
            "trust_digest": digest,
            "allow_network": False,
        },
    )
    return created["data"]["experiment_id"]


def native_probe(project: Path, temp: Path) -> dict:
    script = temp / "native_probe.lua"
    script.write_text(
        'vim.opt.rtp:prepend(vim.env.BENCH_PROJECT)\n'
        'local init = require("demo_panel")\n'
        'local ui = require("demo_panel.ui")\n'
        'io.stdout:write(vim.json.encode({title=init.default_title, '
        'label=ui.format_counter(2), revision=ui.revision_label()}) .. "\\n")\n',
        encoding="utf-8",
    )
    env = dict(os.environ)
    env["BENCH_PROJECT"] = str(project)
    env["XDG_DATA_HOME"] = str(temp / "data")
    proc = subprocess.run(
        [nvim_bin(), "--headless", "-u", "NONE", "-n", "-i", "NONE", "-l", str(script)],
        cwd=temp,
        env=env,
        text=True,
        capture_output=True,
        timeout=30,
        check=False,
    )
    if proc.returncode != 0:
        return {"error": proc.stderr or proc.stdout}
    for line in reversed(proc.stdout.splitlines()):
        try:
            return json.loads(line)
        except json.JSONDecodeError:
            continue
    return {"error": "no probe output"}


def run_attempt(mode: str, task_name: str) -> dict:
    task = TASKS[task_name]
    started_prep = time.time()
    temp = Path(tempfile.mkdtemp(prefix="b-", dir="/tmp"))
    project = temp / "project"
    shutil.copytree(FIXTURE, project)
    if task["initial_edit"]:
        apply_edit(project, task["initial_edit"])
    prep_ms = int((time.time() - started_prep) * 1000)
    record = {
        "mode": mode,
        "task": task_name,
        "prep_ms": prep_ms,
        "total_ms": None,
        "hot_ms": None,
        "correct": False,
        "tool_calls": 0,
        "instance_starts": 0,
        "tokens": None,
        "error": None,
        "cleanup": {"process_reaped": False, "directory_removed": False},
    }
    t0 = time.time()
    mcp = None
    try:
        if mode == "native":
            baseline = native_probe(project, temp)
            record["tool_calls"] += 1
            record["instance_starts"] += 1
            apply_edit(project, task["edit"])
            final = native_probe(project, temp)
            record["tool_calls"] += 1
            record["instance_starts"] += 1
            if not oracle.benchmark_contract_ok(baseline, task["baseline"]):
                raise RuntimeError(f"baseline mismatch: {baseline}")
            if not oracle.benchmark_contract_ok(final, task["expected"]):
                raise RuntimeError(f"final mismatch: {final}")
            record["cleanup"]["process_reaped"] = True
            record["correct"] = True
        elif mode == "pilot":
            mcp = start_mcp(temp)
            base_id = create_sandbox(mcp, project)
            record["instance_starts"] += 1
            baseline = sandbox_probe(mcp, base_id)
            if not oracle.benchmark_contract_ok(baseline, task["baseline"]):
                raise RuntimeError(f"baseline mismatch: {baseline}")
            apply_edit(project, task["edit"])
            mcp.call("debug_sandbox", {"action": "destroy", "experiment_id": base_id})
            final_id = create_sandbox(mcp, project)
            record["instance_starts"] += 1
            final = sandbox_probe(mcp, final_id)
            if not oracle.benchmark_contract_ok(final, task["expected"]):
                raise RuntimeError(f"final mismatch: {final}")
            mcp.call("debug_sandbox", {"action": "destroy", "experiment_id": final_id})
            record["correct"] = True
            record["tool_calls"] = mcp.calls
        else:
            mcp = start_mcp(temp)
            base_id = create_managed(mcp, project)
            record["instance_starts"] += 1
            baseline = sandbox_probe(mcp, base_id)
            if not oracle.benchmark_contract_ok(baseline, task["baseline"]):
                raise RuntimeError(f"baseline mismatch: {baseline}")
            apply_edit(project, task["edit"])
            hot_started = time.time()
            outcome = mcp.call(
                "cockpit",
                {
                    "action": "iterate",
                    "experiment_id": base_id,
                    "target": "demo_panel",
                    "request_id": f"bench-{task_name}",
                    "marker": task["expected"]["title"],
                    "visible_marker": "Title: " + task["expected"]["title"],
                    "timeout_ms": 5000,
                },
            )
            record["hot_ms"] = int((time.time() - hot_started) * 1000)
            if outcome.get("verdict") != "passed":
                raise RuntimeError(f"iterate failed: {outcome}")
            mcp.call("debug_sandbox", {"action": "destroy", "experiment_id": base_id})
            final_id = create_managed(mcp, project)
            record["instance_starts"] += 1
            final = sandbox_probe(mcp, final_id)
            if not oracle.benchmark_contract_ok(final, task["expected"]):
                raise RuntimeError(f"final mismatch: {final}")
            mcp.call("debug_sandbox", {"action": "destroy", "experiment_id": final_id})
            record["correct"] = True
            record["tool_calls"] = mcp.calls
    except Exception as error:  # noqa: BLE001
        record["error"] = str(error)
    finally:
        if mcp is not None:
            mcp.close()
            record["cleanup"]["process_reaped"] = True
        shutil.rmtree(temp, ignore_errors=True)
        record["cleanup"]["directory_removed"] = not temp.exists()
        record["total_ms"] = int((time.time() - t0) * 1000)
    return record


def percentile(values: list[float], fraction: float) -> float:
    ordered = sorted(values)
    if not ordered:
        return 0.0
    index = max(0, min(len(ordered) - 1, int(round((len(ordered) - 1) * fraction))))
    return ordered[index]


def summarize(samples: list[dict]) -> dict:
    summary: dict[str, dict] = {}
    for task in TASKS:
        summary[task] = {}
        for mode in MODES:
            rows = [s for s in samples if s["task"] == task and s["mode"] == mode]
            totals = [float(s["total_ms"] or 0) for s in rows]
            summary[task][mode] = {
                "attempts": len(rows),
                "correct": sum(1 for s in rows if s["correct"]),
                "correct_rate": (sum(1 for s in rows if s["correct"]) / len(rows)) if rows else 0.0,
                "timeouts": sum(1 for s in rows if "timeout" in str(s.get("error") or "").lower()),
                "median_total_ms": statistics.median(totals) if totals else None,
                "p95_total_ms": percentile(totals, 0.95) if totals else None,
                "min_total_ms": min(totals) if totals else None,
                "max_total_ms": max(totals) if totals else None,
                "median_prep_ms": statistics.median(
                    [float(s["prep_ms"]) for s in rows]
                )
                if rows
                else None,
                "hot_samples": [
                    s["hot_ms"] for s in rows if s.get("hot_ms") is not None
                ],
                "median_tool_calls": statistics.median(
                    [float(s["tool_calls"]) for s in rows]
                )
                if rows
                else None,
                "median_instance_starts": statistics.median(
                    [float(s["instance_starts"]) for s in rows]
                )
                if rows
                else None,
                "tokens": "unavailable (scripted operator, no model API)",
                "cleanup_ok": all(
                    s["cleanup"]["process_reaped"] and s["cleanup"]["directory_removed"]
                    for s in rows
                )
                if rows
                else False,
            }
    return summary


def speedup_observed(summary: dict) -> bool:
    for task in TASKS:
        native = summary[task]["native"]
        pilot = summary[task]["pilot"]
        cockpit = summary[task]["cockpit"]
        if not (
            cockpit["correct_rate"] >= native["correct_rate"]
            and cockpit["correct_rate"] >= pilot["correct_rate"]
            and cockpit["median_total_ms"] is not None
            and cockpit["median_total_ms"] < native["median_total_ms"]
            and cockpit["median_total_ms"] < pilot["median_total_ms"]
        ):
            return False
    return True


def write_report(path: Path, payload: dict) -> None:
    summary = payload["summary"]
    lines = [
        "# Pilot development benchmark (scripted oracle)",
        "",
        f"- Commit: `{payload['commit']}`",
        f"- Attempts per task/mode: {payload['attempts']}",
        f"- Tasks: {', '.join(f'`{name}`' for name in TASKS)}",
        "- Modes: `native`, `pilot`, `cockpit` (Pilot + managed Cockpit)",
        "- Oracle: `tests/plugin_dev_oracle.py::benchmark_contract_ok`",
        "- Tokens: unavailable (scripted operator, no model API configured)",
        "- Speedup claim condition: cockpit correctness not lower and median",
        "  total time lower than both other modes for both tasks.",
        f"- Speedup observed: **{str(payload['speedup_observed']).lower()}**",
        "",
        "## Summary",
        "",
        "| Task | Mode | Correct | Attempts | Median ms | P95 ms | Min/Max ms | Median prep ms | Hot ms samples | Median calls | Instances | Cleanup |",
        "| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |",
    ]
    for task in TASKS:
        for mode in MODES:
            row = summary[task][mode]
            lines.append(
                f"| {task} | {mode} | {row['correct']}/{row['attempts']} | "
                f"{row['attempts']} | {row['median_total_ms']} | {row['p95_total_ms']} | "
                f"{row['min_total_ms']}/{row['max_total_ms']} | {row['median_prep_ms']} | "
                f"{row['hot_samples']} | {row['median_tool_calls']} | "
                f"{row['median_instance_starts']} | {row['cleanup_ok']} |"
            )
    lines.extend(
        [
            "",
            "## Method and limitations",
            "",
            "- Each sample uses a fresh fixture copy, isolated `TMPDIR`/`XDG_DATA_HOME`",
            "  and new processes; cleanup is verified before scoring.",
            "- Mode order is rotated per attempt to reduce ordering bias.",
            "- Total time runs from the start of baseline verification through the",
            "  final clean verification, process teardown and directory removal;",
            "  fixture preparation is listed separately and hot iteration time is",
            "  also listed for Cockpit.",
            "- The `async_fault` task injects a broken revision before timing and",
            "  fixes it in the scripted edit; acceptance checks the module contract",
            "  (title, counter label and revision). This measures workflow overhead,",
            "  not human/Agent reasoning time or token cost.",
        ]
    )
    if payload["samples"]:
        first_failure = next((s for s in payload["samples"] if not s["correct"]), None)
        lines.append(f"- First failure retained: `{first_failure}`" if first_failure else "- First failures: none")
    path.write_text("\n".join(lines) + "\n", encoding="utf-8")


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--attempts", type=int, default=10)
    parser.add_argument("--tasks", default=",".join(TASKS))
    parser.add_argument("--modes", default=",".join(MODES))
    parser.add_argument("--json", action="store_true")
    parser.add_argument("--write-report", default=None)
    args = parser.parse_args()
    tasks = [item for item in args.tasks.split(",") if item]
    modes = [item for item in args.modes.split(",") if item]
    for name in tasks:
        if name not in TASKS:
            raise SystemExit(f"unknown task: {name}")
    for name in modes:
        if name not in MODES:
            raise SystemExit(f"unknown mode: {name}")
    samples: list[dict] = []
    for attempt in range(args.attempts):
        rotation = modes[attempt % len(modes):] + modes[: attempt % len(modes)]
        for task_name in tasks:
            for mode in rotation:
                record = run_attempt(mode, task_name)
                record["attempt"] = attempt + 1
                samples.append(record)
                print(
                    f"{record['correct']!s:5} {mode:7} {task_name:11} "
                    f"attempt={attempt + 1} total={record['total_ms']}ms "
                    f"hot={record.get('hot_ms')}ms calls={record['tool_calls']}"
                    + (f" error={record['error']}" if record["error"] else ""),
                    flush=True,
                )
    summary = summarize(samples)
    payload = {
        "schema_version": "nvim-pilot-dev-benchmark/v1",
        "commit": subprocess.run(
            ["git", "-C", str(ROOT), "rev-parse", "HEAD"],
            text=True,
            capture_output=True,
            check=False,
        ).stdout.strip(),
        "attempts": args.attempts,
        "tasks": tasks,
        "modes": modes,
        "samples": samples,
        "summary": summary,
        "speedup_observed": speedup_observed(summary) if set(tasks) == set(TASKS) else False,
        "tokens": "unavailable (scripted operator, no model API)",
    }
    if args.write_report:
        write_report(Path(args.write_report), payload)
    if args.json:
        print(json.dumps(payload, indent=2))
    else:
        print(json.dumps(payload["summary"], indent=2))
    all_ok = all(s["correct"] and s["cleanup"]["process_reaped"] and s["cleanup"]["directory_removed"] for s in samples)
    return 0 if all_ok else 1


if __name__ == "__main__":
    sys.exit(main())
