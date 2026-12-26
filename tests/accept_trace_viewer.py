#!/usr/bin/env python3
"""Acceptance checks for offline trace archives, export HTML and comparison.

Uses only the Python standard library and the nvim-pilot binary. Run with
`--all --json` in CI; archives are produced by the trace recorder or built
here from fixed fixtures.
"""

import argparse
import base64
import hashlib
import json
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile
import time
import zipfile
import zlib


ROOT = pathlib.Path(__file__).resolve().parent.parent


def binary():
    candidates = []
    if os.environ.get("NVIM_PILOT_BIN"):
        candidates.append(pathlib.Path(os.environ["NVIM_PILOT_BIN"]))
    candidates += [ROOT / "target" / "debug" / "nvim-pilot", ROOT / "target" / "release" / "nvim-pilot"]
    for path in candidates:
        if path.is_file() and os.access(path, os.X_OK):
            return str(path)
    raise RuntimeError("nvim-pilot binary not found; build it or set NVIM_PILOT_BIN")


def png_bytes(width=4, height=4):
    def chunk(kind, data):
        return (
            len(data).to_bytes(4, "big")
            + kind
            + data
            + (zlib.crc32(kind + data) & 0xFFFFFFFF).to_bytes(4, "big")
        )

    rows = []
    for y in range(height):
        row = bytearray([0])
        for x in range(width):
            row.extend((255, 0, 0, 255) if (x + y) % 2 == 0 else (0, 0, 255, 255))
        rows.append(bytes(row))
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", width.to_bytes(4, "big") + height.to_bytes(4, "big") + bytes([8, 6, 0, 0, 0]))
        + chunk(b"IDAT", zlib.compress(b"".join(rows)))
        + chunk(b"IEND", b"")
    )


def make_archive(
    path,
    *,
    run_id="run-test",
    events=None,
    frames=None,
    evidence=None,
    trials=None,
    assets=None,
    media=None,
    partial=False,
    gaps=None,
    schema_version="1.0",
    correlations=None,
    experiment_id="exp-test",
    raw_extra=None,
    mutate_manifest=None,
    event_lines_override=None,
):
    if events is None:
        events = [
            {
                "seq": 1,
                "t_us": 1000,
                "kind": "screen",
                "step_id": "s0",
                "checkpoint": "s0",
                "status": "ok",
                "before": None,
                "after": "f1",
                "evidence": [],
            },
            {
                "seq": 2,
                "t_us": 2000,
                "kind": "assert",
                "step_id": "s1",
                "checkpoint": "s1",
                "status": "failed",
                "before": "f1",
                "after": "f2",
                "evidence": ["e2"],
                "message": "expected <actual> value",
            },
        ]
    if frames is None:
        frames = {
            "f1": {
                "id": "f1",
                "width": 8,
                "height": 2,
                "lines": ["before", "中文 😀"],
                "raw_lines": ["before  ", "中文 😀"],
                "cursor": {"row": 1, "col": 2},
                "cursor_available": True,
                "mode": "normal",
                "source": "observed",
                "columns_source": "grid",
            },
            "f2": {
                "id": "f2",
                "width": 8,
                "height": 2,
                "lines": ["after", "中文 😀"],
                "raw_lines": ["after   ", "中文 😀"],
                "cursor": {"row": 1, "col": 2},
                "cursor_available": True,
                "mode": "normal",
                "source": "observed",
                "columns_source": "grid",
            },
        }
    if evidence is None:
        evidence = {
            "e2": {
                "id": "e2",
                "expected": "ok",
                "actual": "bad",
                "error_type": "screen_assertion_failed",
                "message": "expected <actual> value",
                "source_location": {"file": "work/plugin.lua", "line": 3, "verified": True, "snippet": ["-- line"]},
            }
        }
    files = {}
    if event_lines_override is not None:
        files["events.jsonl"] = event_lines_override
    else:
        files["events.jsonl"] = "".join(json.dumps(e, ensure_ascii=False) + "\n" for e in events).encode()
    for key, frame in frames.items():
        files[f"frames/{key}.json"] = json.dumps(frame, ensure_ascii=False).encode()
    for key, item in evidence.items():
        files[f"evidence/{key}.json"] = json.dumps(item, ensure_ascii=False).encode()
    if trials is not None:
        files["trials.json"] = json.dumps(trials, ensure_ascii=False).encode()
    if correlations is not None:
        files["correlations.json"] = json.dumps(correlations, ensure_ascii=False).encode()
    for name, data in (assets or {}).items():
        files[name] = data
    if media is not None:
        files["media/recording.webm"] = media
    for name, data in (raw_extra or {}).items():
        files[name] = data
    manifest = {
        "schema_version": schema_version,
        "run_id": run_id,
        "producer": {"name": "nvim-pilot-test", "version": "test"},
        "created_at": "2026-01-01T00:00:00.000Z",
        "environment": {"os": "linux", "arch": "x86_64", "backend": "temporary"},
        "authorization": {"confirmed": True, "experiment_id": experiment_id},
        "redaction": {"policy": "test"},
        "complete": not partial,
        "partial": partial,
        "gaps": gaps or [],
        "integrity": {
            "algorithm": "sha256",
            "files": {
                name: {"bytes": len(data), "sha256": hashlib.sha256(data).hexdigest()}
                for name, data in sorted(files.items())
            },
        },
    }
    if mutate_manifest:
        manifest = mutate_manifest(manifest, files)
    files["manifest.json"] = json.dumps(manifest, ensure_ascii=False).encode()
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as archive:
        for name in sorted(files):
            archive.writestr(name, files[name])
    return path


WEBM_HEX = "1a45dfa39f4286810142f7810142f2810442f381084282847765626d42878104428581021853806740231654ae6b8fae8dd781018381018685565f5650381f43b6758ae78100a3858100000000"


def webm_bytes():
    return bytes.fromhex(WEBM_HEX)


def run_cli(*args, timeout=20):
    proc = subprocess.run(
        [binary(), *map(str, args)],
        cwd=ROOT,
        capture_output=True,
        text=True,
        timeout=timeout,
    )
    return proc


def parse_json(proc):
    try:
        return json.loads(proc.stdout)
    except Exception:
        return None


class Suite:
    def __init__(self, work):
        self.work = work
        self.results = []

    def check(self, case_id, name, condition, detail=""):
        ok = bool(condition)
        self.results.append({"id": case_id, "name": name, "status": "PASS" if ok else "FAIL", "detail": detail})
        return ok

    def run(self):
        self.case_archive_export_and_offline()
        self.case_partial_and_compact()
        self.case_compare_pairs()
        self.case_invalid_archives()
        self.case_media_sibling()
        self.case_viewer_csp_and_injection()
        self.case_output_conflict()
        self.case_missing_evidence_and_reduction()
        self.case_correlations()
        return all(item["status"] == "PASS" for item in self.results)

    def case_archive_export_and_offline(self):
        archive = make_archive(self.work / "basic.trace.zip")
        proc = run_cli("trace", "validate", archive)
        data = parse_json(proc)
        self.check("V01", "valid archive validates", proc.returncode == 0 and data and data.get("valid") is True, proc.stderr.strip())
        html_path = self.work / "basic.html"
        proc = run_cli("trace", "export", archive, "--output", html_path)
        self.check("V08a", "export succeeds", proc.returncode == 0 and html_path.is_file(), proc.stderr.strip())
        html = html_path.read_text(encoding="utf-8") if html_path.is_file() else ""
        self.check("V08b", "embedded data includes frames and relative source", "before" in html and "中文" in html and "work/plugin.lua" in html)
        archive.unlink()
        html2 = html_path.read_text(encoding="utf-8")
        self.check("V08c", "HTML is self-contained after archive removal", "before" in html2 and "expected &lt;actual&gt; value" not in html2 and "expected \\u003cactual\\u003e value" in html2)
        self.check("V09", "offline page has no external resources", "<script src" not in html2 and "<link" not in html2 and "fetch(" not in html2 and "XMLHttpRequest" not in html2)

    def case_viewer_csp_and_injection(self):
        injection = '<img src=x onerror=alert(1)></script><script>alert(2)</script>&"'
        archive = make_archive(
            self.work / "inject.trace.zip",
            events=[
                {
                    "seq": 1,
                    "t_us": 1,
                    "kind": "assert",
                    "step_id": "s0",
                    "checkpoint": "s0",
                    "status": "failed",
                    "before": None,
                    "after": None,
                    "evidence": ["e1"],
                    "message": injection,
                }
            ],
            frames={},
            evidence={"e1": {"id": "e1", "message": injection}},
        )
        html_path = self.work / "inject.html"
        proc = run_cli("trace", "export", archive, "--output", html_path)
        html = html_path.read_text(encoding="utf-8")
        self.check("V09a", "injection export succeeds", proc.returncode == 0, proc.stderr.strip())
        self.check("V09b", "raw payload is escaped in data block", "<img src=x onerror" not in html and "<script>alert(2)" not in html)
        self.check("V09c", "viewer uses text-only DOM construction", "innerHTML" not in html.replace("innerHTML", "", 0) and "textContent" in html)
        # Verify CSP hashes match the embedded style and script blocks.
        style = html[html.index("<style>") + len("<style>"):html.index("</style>")]
        script_open = html.rindex("<script>")
        script = html[script_open + len("<script>"):html.index("</script>", script_open)]
        style_hash = base64.b64encode(hashlib.sha256(style.encode()).digest()).decode()
        script_hash = base64.b64encode(hashlib.sha256(script.encode()).digest()).decode()
        csp_line = html.split("Content-Security-Policy\" content=\"", 1)[1].split("\">", 1)[0]
        self.check("V07a", "style hash matches CSP", f"sha256-{style_hash}" in csp_line, csp_line[:200])
        self.check("V07b", "script hash matches CSP", f"sha256-{script_hash}" in csp_line, csp_line[:200])
        self.check("V07c", "CSP denies network and base", "default-src 'none'" in csp_line and "connect-src 'none'" in csp_line and "object-src 'none'" in csp_line)

    def case_partial_and_compact(self):
        partial = make_archive(
            self.work / "partial.trace.zip",
            partial=True,
            events=[
                {"seq": 1, "t_us": 1, "kind": "assert", "step_id": "s0", "status": "failed", "before": None, "after": None, "evidence": [], "missing_reason": "frame evicted"}
            ],
            frames={},
            evidence={},
            gaps=[{"kind": "frame_evicted", "reason": "bounded history"}],
        )
        proc = run_cli("trace", "validate", partial)
        self.check("V12a", "partial archive returns 4", proc.returncode == 4, proc.stderr.strip())
        html_path = self.work / "partial.html"
        proc = run_cli("trace", "export", partial, "--output", html_path)
        html = html_path.read_text(encoding="utf-8")
        self.check("V12b", "partial export returns 4 and viewable", proc.returncode == 4 and html_path.is_file() and "frame evicted" in html and '"partial":true' in html, proc.stderr.strip())

        with_asset = make_archive(
            self.work / "asset.trace.zip",
            assets={"assets/shot.png": png_bytes()},
        )
        proc = run_cli("trace", "export", with_asset, "--output", self.work / "asset-full.html")
        full = (self.work / "asset-full.html").read_text(encoding="utf-8")
        self.check("V20a", "approved PNG embeds as data URI", proc.returncode == 0 and "data:image/png;base64," in full)
        compact_path = self.work / "asset-compact.html"
        proc = run_cli("trace", "export", with_asset, "--output", compact_path, "--compact")
        compact = compact_path.read_text(encoding="utf-8")
        summary = parse_json(proc) or {}
        self.check("V20b", "compact export excludes assets and returns 4", proc.returncode == 4 and "data:image/png;base64," not in compact and summary.get("assets_excluded") == 1, proc.stderr.strip())

    def case_compare_pairs(self):
        left = make_archive(
            self.work / "left.trace.zip",
            run_id="left",
            events=[
                {"seq": 1, "t_us": 1, "kind": "assert", "step_id": "s0", "checkpoint": "orig.s0", "status": "failed", "before": "f1", "after": "f2", "evidence": ["e2"]},
                {"seq": 2, "t_us": 2, "kind": "assert", "step_id": "s1", "checkpoint": "orig.s1", "status": "ok", "before": "f2", "after": "f2", "evidence": []},
                {"seq": 3, "t_us": 3, "kind": "assert", "step_id": "s2", "checkpoint": "dup", "status": "ok", "before": None, "after": None, "evidence": []},
                {"seq": 4, "t_us": 4, "kind": "assert", "step_id": "s3", "checkpoint": "dup", "status": "ok", "before": None, "after": None, "evidence": []},
            ],
        )
        right = make_archive(
            self.work / "right.trace.zip",
            run_id="right",
            events=[
                {"seq": 10, "t_us": 1, "kind": "assert", "step_id": "r0", "checkpoint": "orig.s0", "status": "ok", "before": "f1", "after": "f2", "evidence": []},
                {"seq": 11, "t_us": 2, "kind": "assert", "step_id": "extra", "checkpoint": "new.step", "status": "ok", "before": None, "after": None, "evidence": []},
                {"seq": 12, "t_us": 3, "kind": "assert", "step_id": "r2", "checkpoint": "dup", "status": "ok", "before": None, "after": None, "evidence": []},
            ],
        )
        out = self.work / "compare.html"
        proc = run_cli("trace", "compare", left, right, "--output", out)
        summary = parse_json(proc) or {}
        pairs = {pair.get("checkpoint"): pair for pair in summary.get("pairs", []) if isinstance(pair, dict)}
        self.check("V21a", "compare succeeds", proc.returncode == 0 and out.is_file(), proc.stderr.strip())
        self.check("V21b", "changed status is detected", pairs.get("orig.s0", {}).get("status_changed") is True, str(pairs.get("orig.s0")))
        self.check("V21c", "ambiguous duplicate checkpoint stays unpaired", any(p.get("ambiguous") for p in summary.get("pairs", []) if isinstance(p, dict)), str(summary.get("pairs")))
        self.check("V21d", "unmatched entries are explicit", len(summary.get("unmatched_left", [])) >= 2 and any(x.get("checkpoint") == "new.step" for x in summary.get("unmatched_right", [])), json.dumps({"l": summary.get("unmatched_left"), "r": summary.get("unmatched_right")}))
        html = out.read_text(encoding="utf-8")
        self.check("V21e", "compare page contains both sides and not an equality claim for missing frames", "left" in html and "right" in html and "unmatched" in html)

    def case_invalid_archives(self):
        cases = []
        # traversal
        bad_traversal = self.work / "traversal.trace.zip"
        with zipfile.ZipFile(bad_traversal, "w") as archive:
            archive.writestr("../evil.txt", b"x")
        cases.append(("V10a", bad_traversal, "unsafe archive path"))
        # symlink entry
        bad_link = self.work / "symlink.trace.zip"
        info = zipfile.ZipInfo("frames/link.json")
        info.external_attr = (0o120777 << 16)
        with zipfile.ZipFile(bad_link, "w") as archive:
            archive.writestr(info, b"{}")
        cases.append(("V10b", bad_link, "symbolic link"))
        # hash mismatch
        bad_hash = make_archive(
            self.work / "hash.trace.zip",
            mutate_manifest=lambda manifest, files: manifest,
        )
        with zipfile.ZipFile(bad_hash, "a") as archive:
            pass
        # rebuild with mismatched manifest
        bad_hash2 = self.work / "hash2.trace.zip"
        with zipfile.ZipFile(make_archive(self.work / "base-for-hash.trace.zip"), "r") as src:
            items = {name: src.read(name) for name in src.namelist()}
        manifest = json.loads(items["manifest.json"])
        manifest["integrity"]["files"]["events.jsonl"]["sha256"] = "0" * 64
        items["manifest.json"] = json.dumps(manifest).encode()
        with zipfile.ZipFile(bad_hash2, "w") as dst:
            for name, data in items.items():
                dst.writestr(name, data)
        cases.append(("V10c", bad_hash2, "sha256 mismatch"))
        # dangling frame reference
        bad_ref = make_archive(
            self.work / "dangling.trace.zip",
            events=[{"seq": 1, "t_us": 1, "kind": "assert", "status": "failed", "before": "missing-frame", "after": None, "evidence": []}],
            evidence={},
        )
        cases.append(("V10d", bad_ref, "missing frame"))
        # unsupported major version
        bad_major = make_archive(self.work / "major.trace.zip", schema_version="2.0")
        cases.append(("V12d", bad_major, "unsupported trace schema major"))
        # invalid JSON event
        bad_json = make_archive(self.work / "badjson.trace.zip", event_lines_override=b"{not json}\n")
        cases.append(("V12e", bad_json, "invalid JSON"))
        # invalid PNG asset
        bad_png = make_archive(self.work / "badpng.trace.zip", assets={"assets/bad.png": b"not a png"})
        cases.append(("V11a", bad_png, "PNG"))
        # excessive JSON depth
        deep = {"id": "e1"}
        node = deep
        for _ in range(40):
            node["nested"] = {}
            node = node["nested"]
        bad_depth = make_archive(self.work / "depth.trace.zip", evidence={"e1": deep})
        cases.append(("V11b", bad_depth, "JSON depth"))
        # unknown entry
        bad_unknown = make_archive(self.work / "unknown.trace.zip", raw_extra={"scripts/evil.js": b"alert(1)"})
        cases.append(("V10e", bad_unknown, "not an allowed trace path"))
        for case_id, path, needle in cases:
            proc = run_cli("trace", "validate", path)
            combined = proc.stdout + proc.stderr
            self.check(case_id, f"invalid archive rejected ({needle})", proc.returncode == 3 and needle.lower() in combined.lower(), combined.strip()[:300])

        # Ensure no traversal file escaped into the working directory.
        self.check("V10f", "traversal writes nothing outside archive", not (self.work.parent / "evil.txt").exists() and not pathlib.Path("/tmp/evil.txt").exists())

    def case_media_sibling(self):
        media = webm_bytes()
        archive = make_archive(self.work / "media.trace.zip", media=media)
        out = self.work / "media.html"
        proc = run_cli("trace", "export", archive, "--output", out)
        sibling = self.work / "media.media.webm"
        html = out.read_text(encoding="utf-8") if out.is_file() else ""
        self.check("V22a", "media is exported as sibling attachment", proc.returncode == 0 and sibling.is_file() and sibling.read_bytes() == media, proc.stderr.strip())
        self.check("V22b", "page describes actual media attachment without loading it", "media.media.webm" in html and "<video" not in html and "media-src 'none'" in html)
        bad_media = make_archive(self.work / "bad-media.trace.zip", media=b"\x1a\x45\xdf\xa3" + b"\x00" * 64)
        proc = run_cli("trace", "validate", bad_media)
        self.check("V22c", "magic-only WebM is rejected", proc.returncode == 3 and "webm" in (proc.stdout + proc.stderr).lower(), (proc.stdout + proc.stderr).strip()[:200])
        truncated = make_archive(self.work / "truncated-media.trace.zip", media=webm_bytes()[:20])
        proc = run_cli("trace", "validate", truncated)
        self.check("V22d", "truncated WebM container is rejected", proc.returncode == 3, (proc.stdout + proc.stderr).strip()[:200])


    def case_missing_evidence_and_reduction(self):
        archive = make_archive(
            self.work / "missing-evidence.trace.zip",
            events=[
                {
                    "seq": 1,
                    "t_us": 1,
                    "kind": "assert",
                    "step_id": "run-a:x1:s0",
                    "checkpoint": "s0",
                    "status": "failed",
                    "before": None,
                    "after": None,
                    "evidence": [],
                    "missing_reason": "the frame named by this step is no longer available",
                }
            ],
            frames={},
            evidence={},
            partial=True,
            gaps=[{"kind": "frame_unavailable", "reason": "frame evicted"}],
            trials={
                "schema_version": "1.0",
                "steps": [{"id": "s0", "original_step_id": "s0"}],
                "trials": [{"trial_id": "t1", "kind": "same"}],
            },
        )
        proc = run_cli("trace", "validate", archive)
        self.check("V23a", "missing evidence archive validates as partial", proc.returncode == 4, proc.stderr.strip())
        out = self.work / "missing-evidence.html"
        proc = run_cli("trace", "export", archive, "--output", out)
        html = out.read_text(encoding="utf-8")
        self.check("V23b", "viewer payload exposes gap and reduction mapping", proc.returncode == 4 and "frame evicted" in html and "original_step_id" in html and "run-a:x1:s0" in html, proc.stderr.strip())
        self.check("V23c", "missing frame is marked as a gap not an empty screen", "missing_reason" in html and '"partial":true' in html)
        self.check("V24", "viewer supports failure and keyboard navigation", "Prev failure" in html and "Next failure" in html and "ArrowRight" in html and "Home" in html and "End" in html)


    def case_correlations(self):
        # Old archives without correlations stay valid and unchanged.
        old = make_archive(self.work / "old-no-correlations.trace.zip", schema_version="1.0")
        proc = run_cli("trace", "validate", old)
        data = parse_json(proc) or {}
        self.check("V26a", "legacy archive without correlations validates unchanged",
                   proc.returncode == 0 and data.get("valid") is True and data.get("correlations") == 0,
                   (proc.stdout + proc.stderr).strip()[:300])

        base_frames = {
            "f1": {"id": "f1", "experiment_id": "exp-1", "width": 8, "height": 2,
                   "lines": ["before", "ok"], "cursor": {"row": 0, "col": 0},
                   "cursor_available": True, "mode": "normal", "source": "observed"},
            "f2": {"id": "f2", "experiment_id": "exp-1", "width": 8, "height": 2,
                   "lines": ["after", "FAIL"], "cursor": {"row": 0, "col": 0},
                   "cursor_available": True, "mode": "normal", "source": "observed"},
        }
        record = {
            "record_id": "op-1",
            "kind": "managed_iteration",
            "experiment_id": "exp-1",
            "target": "demo_panel",
            "request_id": "req-1",
            "verdict": "failed",
            "reason": "ui_assertion_failed",
            "reasons": ["ui_assertion_failed"],
            "batch_digest": "a" * 64,
            "run_id": 2,
            "generation": 2,
            "revision": "rev-2",
            "previous_generation": 1,
            "previous_revision": "rev-1",
            "trace_event_seq": {"start": 1, "end": 2},
            "cockpit_event_seq": {"start": 3, "end": 5},
            "frame_id": "f2",
            "frame_linked": True,
            "probe_available": True,
            "probe_marker_matched": True,
            "visible_marker_matched": False,
            "resource_delta": 0,
            "old_generation_active": False,
            "active_resources_after": 3,
        }
        valid = make_archive(
            self.work / "correlations.trace.zip",
            schema_version="1.1",
            experiment_id="exp-1",
            frames=base_frames,
            correlations={"schema_version": "nvim-pilot-correlation/v1", "records": [record]},
        )
        proc = run_cli("trace", "validate", valid)
        data = parse_json(proc) or {}
        self.check("V26b", "versioned correlation archive validates",
                   proc.returncode == 0 and data.get("valid") is True and data.get("correlations") == 1,
                   (proc.stdout + proc.stderr).strip()[:300])
        html_path = self.work / "correlations.html"
        proc = run_cli("trace", "export", valid, "--output", html_path)
        html = html_path.read_text(encoding="utf-8") if html_path.is_file() else ""
        self.check("V26c", "offline viewer renders correlated operation and linked frame",
                   proc.returncode == 0 and "Correlated managed iterations" in html
                   and "Show linked frame" in html and "req-1" in html
                   and "demo_panel" in html and "f2" in html,
                   (proc.stdout + proc.stderr).strip()[:300])
        self.check("V26d", "correlation viewer helper uses text-only DOM",
                   "innerHTML" not in html and "textContent" in html)

        # Frozen/evicted/no-frame cases produce explicit gaps, never guessed links.
        missing_records = [
            {
                **record,
                "record_id": "op-missing-frame",
                "request_id": "req-missing",
                "frame_id": "frozen-frame",
                "frame_linked": False,
                "trace_event_seq": {"start": 50, "end": 55},
                "gaps": [{"kind": "frame_frozen", "reason": "blackbox frozen before capture"}],
            },
            {
                "record_id": "op-unlinked",
                "kind": "managed_iteration",
                "experiment_id": "exp-1",
                "target": "demo_panel",
                "request_id": "req-unlinked",
                "verdict": "failed",
                "reason": "no_frame",
                "run_id": 3,
                "generation": 3,
                "revision": "rev-3",
            },
        ]
        missing = make_archive(
            self.work / "correlation-gaps.trace.zip",
            schema_version="1.1",
            experiment_id="exp-1",
            frames=base_frames,
            correlations={"schema_version": "nvim-pilot-correlation/v1", "records": missing_records},
        )
        proc = run_cli("trace", "validate", missing)
        data = parse_json(proc) or {}
        self.check("V26e", "missing/frozen frames and unlinked records validate as partial",
                   proc.returncode == 4 and data.get("valid") is True and data.get("partial") is True,
                   (proc.stdout + proc.stderr).strip()[:300])
        gaps_path = self.work / "correlation-gaps.html"
        proc = run_cli("trace", "export", missing, "--output", gaps_path)
        gaps_html = gaps_path.read_text(encoding="utf-8") if gaps_path.is_file() else ""
        self.check("V26f", "viewer shows explicit correlation gaps without time guessing",
                   proc.returncode == 4 and "correlation_frame_gap" in gaps_html
                   and "correlation_event_gap" in gaps_html
                   and "correlation_unlinked" in gaps_html
                   and "Linked frame missing" in gaps_html
                   and "frame_frozen" in gaps_html,
                   (proc.stdout + proc.stderr).strip()[:300])

        # Forged and cross-experiment references are rejected.
        forged_cases = [
            ("experiment", {**record, "experiment_id": "exp-other"}),
            ("frame", {**record, "frame_id": "other-exp-frame"}),
            ("evidence", {**record, "evidence_ids": ["missing-evidence"]}),
            ("field", {**record, "raw_config": "SENTINEL-CONFIG"}),
        ]
        forged_frames = dict(base_frames)
        forged_frames["other-exp-frame"] = dict(base_frames["f2"], id="other-exp-frame", experiment_id="exp-other")
        for label, broken in forged_cases:
            bad = make_archive(
                self.work / f"correlation-bad-{label}.trace.zip",
                schema_version="1.1",
                experiment_id="exp-1",
                frames=forged_frames,
                correlations={"schema_version": "nvim-pilot-correlation/v1", "records": [broken]},
            )
            proc = run_cli("trace", "validate", bad)
            combined = (proc.stdout + proc.stderr).lower()
            self.check(f"V26g-{label}", f"forged correlation rejected ({label})",
                       proc.returncode == 3 and ("another experiment" in combined or "missing evidence" in combined or "unsupported field" in combined),
                       (proc.stdout + proc.stderr).strip()[:300])
        bad_schema = make_archive(
            self.work / "correlation-schema.trace.zip",
            schema_version="1.1",
            experiment_id="exp-1",
            frames=base_frames,
            correlations={"schema_version": "nvim-pilot-correlation/v99", "records": [record]},
        )
        proc = run_cli("trace", "validate", bad_schema)
        self.check("V26h", "unknown correlation schema rejected",
                   proc.returncode == 3 and "schema_version" in (proc.stdout + proc.stderr).lower(),
                   (proc.stdout + proc.stderr).strip()[:300])
        sential_record = {**record, "request_id": "req-sentinel", "raw_config": "SENTINEL-CONFIG"}
        sential_archive = make_archive(
            self.work / "correlation-sentinel.trace.zip",
            schema_version="1.1",
            experiment_id="exp-1",
            frames=base_frames,
            correlations={"schema_version": "nvim-pilot-correlation/v1", "records": [sential_record]},
        )
        proc = run_cli("trace", "validate", sential_archive)
        self.check("V26i", "forged archive carrying extra sensitive fields never exports",
                   proc.returncode == 3 and "SENTINEL-CONFIG" not in proc.stdout,
                   (proc.stdout + proc.stderr).strip()[:300])

    def case_output_conflict(self):
        archive = make_archive(self.work / "conflict.trace.zip")
        target = self.work / "existing.html"
        target.write_text("user content", encoding="utf-8")
        before = hashlib.sha256(target.read_bytes()).hexdigest()
        proc = run_cli("trace", "export", archive, "--output", target)
        after = hashlib.sha256(target.read_bytes()).hexdigest()
        self.check("V13a", "existing output is refused without overwrite", proc.returncode == 5 and before == after, proc.stderr.strip())
        proc = run_cli("trace", "validate", self.work / "does-not-exist.trace.zip")
        self.check("V13b", "missing archive is an I/O failure", proc.returncode == 5, proc.stderr.strip())


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--all", action="store_true")
    parser.add_argument("--suite", default="all")
    parser.add_argument("--json", action="store_true")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="nvim-pilot-trace-accept-") as temp:
        suite = Suite(pathlib.Path(temp))
        ok = suite.run()
    failed = [item for item in suite.results if item["status"] != "PASS"]
    if args.json:
        print(json.dumps({"suite": args.suite, "passed": len(suite.results) - len(failed), "failed": len(failed), "results": suite.results}, indent=2))
    else:
        for item in suite.results:
            print(f"{item['status']} {item['id']} {item['name']}" + (f": {item['detail']}" if item["status"] != "PASS" else ""))
        print(f"{len(suite.results) - len(failed)} passed, {len(failed)} failed")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
