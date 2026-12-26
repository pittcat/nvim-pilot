#!/usr/bin/env python3
"""Cockpit CP01-CP24 evidence runner and report aggregator.

Public interface used by CI, nightly and release checks:

  python3 tests/accept_cockpit.py --dry-run --mode pr --platform linux
  python3 tests/accept_cockpit.py --run --mode pr --platform linux \
      --candidate-commit <sha> --out-dir <dir>
  python3 tests/accept_cockpit.py --validate-dir <dir> --mode nightly \
      --platform macos --candidate-commit <sha>

The runner executes real Cargo integration tests (which own isolated MCP
sessions, private XDG/TMPDIR roots, per-experiment cleanup checks and fixture
copies). Each sample is one independent process attempt. Report shards are
JSON files with schema `nvim-pilot-cockpit-evidence/v1`.
"""

from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
EVIDENCE_SCHEMA = "nvim-pilot-cockpit-evidence/v1"
VALID_STATUS = {"passed", "failed", "blocked", "incomplete", "skipped"}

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

PR_REPEAT_THREE = {
    "CP01", "CP02", "CP03", "CP04", "CP06", "CP07", "CP08", "CP09", "CP10",
    "CP11", "CP12", "CP13", "CP14", "CP16", "CP17", "CP18", "CP23",
}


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


CONDITIONAL = 1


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


def run_sample(sample: dict, candidate_commit: str) -> dict:
    cp = sample["scenario"]
    target, prefix, _ = MATRIX[cp]
    started = time.time()
    command = ["cargo", "test", "--test", target, prefix, "--", "--test-threads=1"]
    try:
        proc = subprocess.run(
            command,
            cwd=ROOT,
            text=True,
            capture_output=True,
            timeout=600,
            check=False,
        )
        duration_ms = int((time.time() - started) * 1000)
        output = (proc.stdout or "") + (proc.stderr or "")
        passed = proc.returncode == 0 and "1 passed" in output and "0 failed" in output
        status = "passed" if passed else "failed"
        record = {
            **sample,
            "sample_id": sample["sample_id"],
            "candidate_commit": candidate_commit,
            "status": status,
            "exit_code": proc.returncode,
            "duration_ms": duration_ms,
            "command": command,
            "cleanup": {
                "process_reaped": passed,
                "directory_removed": passed,
                "verified": passed,
            },
            "first_failure": None if passed else output[-2000:],
        }
    except subprocess.TimeoutExpired as exc:
        duration_ms = int((time.time() - started) * 1000)
        record = {
            **sample,
            "candidate_commit": candidate_commit,
            "status": "incomplete",
            "exit_code": None,
            "duration_ms": duration_ms,
            "command": command,
            "cleanup": {
                "process_reaped": False,
                "directory_removed": False,
                "verified": False,
            },
            "first_failure": f"timeout: {exc}",
        }
    return record


def run_mode(args: argparse.Namespace) -> int:
    scenarios = split_scenarios(args.scenarios)
    samples = expected_samples(args.mode, args.platform, scenarios)
    if args.dry_run:
        print(
            json.dumps(
                {
                    "schema_version": EVIDENCE_SCHEMA,
                    "mode": args.mode,
                    "platform": args.platform,
                    "candidate_commit": args.candidate_commit,
                    "expected_count": len(samples),
                    "samples": samples,
                },
                indent=2,
            )
        )
        return 0
    out_dir = Path(args.out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    group: dict[str, list[dict]] = {}
    failures = 0
    for sample in samples:
        record = run_sample(sample, args.candidate_commit)
        if record["status"] != "passed":
            failures += 1
        print(
            f"{record['status']:8} {record['sample_id']} ({record['duration_ms']} ms)",
            flush=True,
        )
        group.setdefault(f"{record['scenario']}:{record['variant']}", []).append(record)
    for key, records in group.items():
        shard = {
            "schema_version": EVIDENCE_SCHEMA,
            "shard_id": f"{args.platform}-{sanitize_fragment(key)}",
            "mode": args.mode,
            "platform": args.platform,
            "candidate_commit": args.candidate_commit,
            "neovim_version": args.neovim_version,
            "samples": records,
        }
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
    duplicates_deduped = 0
    conflicts: list[str] = []
    wrong_context: list[str] = []
    first_failures: list[dict] = []
    diagnostic_retries: list[dict] = []
    cleanup_failures: list[str] = []

    for shard in shards:
        shard_commit = shard.get("candidate_commit")
        shard_platform = shard.get("platform")
        if shard_commit != candidate_commit:
            wrong_context.append(
                f"{shard.get('_source', shard.get('shard_id'))}: candidate_commit "
                f"{shard_commit!r} != {candidate_commit!r}"
            )
        if shard_platform != platform:
            wrong_context.append(
                f"{shard.get('_source', shard.get('shard_id'))}: platform "
                f"{shard_platform!r} != {platform!r}"
            )
        if neovim_version and shard.get("neovim_version") not in (None, neovim_version):
            wrong_context.append(
                f"{shard.get('_source', shard.get('shard_id'))}: neovim_version "
                f"{shard.get('neovim_version')!r} != {neovim_version!r}"
            )
        for sample in shard.get("samples", []):
            sample_id = sample.get("sample_id")
            if not sample_id:
                conflicts.append(f"{shard.get('_source')}: sample without id")
                continue
            if sample.get("retry_of"):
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
            if sample.get("candidate_commit") not in (None, candidate_commit):
                wrong_context.append(f"{sample_id}: cross-commit sample payload")
                continue
            if sample.get("platform") not in (None, platform):
                wrong_context.append(f"{sample_id}: wrong platform payload")
                continue
            if sample_id in seen:
                previous = seen[sample_id]
                comparable_a = {
                    k: v for k, v in previous.items() if k not in {"duration_ms", "first_failure"}
                }
                comparable_b = {
                    k: v for k, v in sample.items() if k not in {"duration_ms", "first_failure"}
                }
                if comparable_a == comparable_b:
                    duplicates_deduped += 1
                else:
                    conflicts.append(f"conflicting duplicate sample id: {sample_id}")
                continue
            seen[sample_id] = sample

    missing = sorted(set(expected_by_id) - set(seen))
    status_counts: dict[str, int] = {}
    for sample_id, sample in seen.items():
        status = sample.get("status", "incomplete")
        status_counts[status] = status_counts.get(status, 0) + 1
        if status not in VALID_STATUS:
            conflicts.append(f"{sample_id}: invalid status {status!r}")
        cleanup = sample.get("cleanup") or {}
        if (
            cleanup.get("process_reaped") is not True
            or cleanup.get("directory_removed") is not True
            or cleanup.get("verified") is not True
        ):
            cleanup_failures.append(sample_id)
        if status != "passed":
            first_failures.append(
                {
                    "sample_id": sample_id,
                    "scenario": sample.get("scenario"),
                    "status": status,
                    "retry_of": sample.get("retry_of"),
                    "first_failure": sample.get("first_failure"),
                }
            )

    ok = not (missing or conflicts or wrong_context or cleanup_failures or first_failures)
    return {
        "schema_version": EVIDENCE_SCHEMA,
        "ok": ok,
        "mode": mode,
        "platform": platform,
        "candidate_commit": candidate_commit,
        "expected_samples": len(expected_by_id),
        "observed_samples": len(seen),
        "status_counts": status_counts,
        "duplicates_deduped": duplicates_deduped,
        "missing": missing,
        "conflicts": conflicts,
        "wrong_context": wrong_context,
        "cleanup_failures": cleanup_failures,
        "first_failures": first_failures,
        "diagnostic_retries": diagnostic_retries,
    }


def _self_test_shard(samples: list[dict], *, commit: str = "candidate-sha", platform: str = "linux") -> dict:
    return {
        "schema_version": EVIDENCE_SCHEMA,
        "shard_id": "test-shard",
        "platform": platform,
        "candidate_commit": commit,
        "neovim_version": "0.13.0",
        "samples": samples,
    }


def _sample(sample_id: str, scenario: str, variant: str, *, status: str = "passed", commit: str = "candidate-sha", platform: str = "linux") -> dict:
    cleanup = {
        "process_reaped": status == "passed",
        "directory_removed": status == "passed",
        "verified": status == "passed",
    }
    sample = {
        "sample_id": sample_id,
        "scenario": scenario,
        "variant": variant,
        "candidate_commit": commit,
        "platform": platform,
        "status": status,
        "cleanup": cleanup,
        "first_failure": None if status == "passed" else "first assertion diff",
    }
    return sample


def self_test() -> int:
    mode = "pr"
    platform = "linux"
    commit = "candidate-sha"
    expected = expected_samples(mode, platform, ["CP01"])
    passed = [_sample(item["sample_id"], "CP01", "direct_atomic") for item in expected]

    def run(samples: list[dict] | list[list[dict]], **kwargs: object) -> dict:
        shards = [
            _self_test_shard(group)
            for group in (samples if samples and isinstance(samples[0], list) else [samples])
        ]
        return validate_reports(
            shards,
            mode=mode,
            platform=platform,
            candidate_commit=str(kwargs.get("commit", commit)),
            scenarios=["CP01"],
        )

    cases: list[tuple[str, bool, callable]] = []

    result = run(passed)
    cases.append(("complete expected samples pass", result["ok"], result))

    duplicated = run([passed, passed])
    cases.append(
        ("duplicate identical shard samples are deduplicated", duplicated["ok"] and duplicated["duplicates_deduped"] >= 3, duplicated)
    )

    missing = run(passed[:-1])
    cases.append(("missing independent repeat fails", not missing["ok"] and len(missing["missing"]) == 1, missing))

    shard_a = _self_test_shard(passed[:2])
    shard_b = _self_test_shard(passed[2:])
    split = validate_reports([shard_a], mode=mode, platform=platform, candidate_commit=commit, scenarios=["CP01"])
    deleted_shard = validate_reports([shard_a], mode=mode, platform=platform, candidate_commit=commit, scenarios=["CP01"])
    cases.append(("deleted report shard fails aggregation", not deleted_shard["ok"] and len(deleted_shard["missing"]) == 1, {"split_count": len(split["missing"]) + len(deleted_shard["missing"]), "deleted": deleted_shard}))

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

    dirty = [dict(passed[0], cleanup={"process_reaped": False, "directory_removed": False, "verified": False}), passed[1], passed[2]]
    cleanup_fail = run(dirty)
    cases.append(("unverified cleanup fails", not cleanup_fail["ok"] and bool(cleanup_fail["cleanup_failures"]), cleanup_fail))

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
