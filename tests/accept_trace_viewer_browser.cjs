#!/usr/bin/env node
// Offline browser acceptance for the trace viewer (P1-10).
// Requires the `playwright` package and a Chromium build; CI installs both.
// Exits non-zero on any failed check or unexpected network request.

const { chromium } = require("playwright");
const { execFileSync } = require("node:child_process");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");

const ROOT = path.resolve(__dirname, "..");

function binary() {
  const candidates = [];
  if (process.env.NVIM_PILOT_BIN) candidates.push(process.env.NVIM_PILOT_BIN);
  candidates.push(path.join(ROOT, "target/debug/nvim-pilot"));
  candidates.push(path.join(ROOT, "target/release/nvim-pilot"));
  for (const candidate of candidates) {
    if (fs.existsSync(candidate)) return candidate;
  }
  throw new Error("nvim-pilot binary not found; build it or set NVIM_PILOT_BIN");
}

function makeArchives(work) {
  const script = `
import json, pathlib, sys
sys.path.insert(0, str(pathlib.Path(${JSON.stringify(ROOT)}) / "tests"))
import accept_trace_viewer as a
work = pathlib.Path(${JSON.stringify(work)})
events = [
    {"seq": 1, "t_us": 1, "kind": "screen", "step_id": "run:x1:s0", "step_index": 0, "checkpoint": "s0", "status": "ok", "before": None, "after": "f1", "evidence": []},
    {"seq": 2, "t_us": 2, "kind": "assert", "step_id": "run:x1:s1", "step_index": 1, "checkpoint": "s1", "status": "failed", "before": "f1", "after": "f2", "evidence": ["e2"], "message": "FAILED-STEP"},
    {"seq": 3, "t_us": 3, "kind": "assert", "step_id": "run:x1:s2", "step_index": 2, "checkpoint": "s2", "status": "failed", "before": "f2", "after": "f2", "evidence": [], "message": "SECOND-FAILURE"},
]
trials = {"schema_version": "1.0", "steps": [{"id": "s1", "original_step_id": "s1"}], "trials": [{"trial_id": "t1", "kind": "same"}]}
a.make_archive(work / "basic.trace.zip", events=events, trials=trials, partial=False)
a.make_archive(work / "compare-left.trace.zip", run_id="left", events=events)
right_events = [
    {"seq": 10, "t_us": 1, "kind": "assert", "step_id": "r:x1:s0", "step_index": 0, "checkpoint": "s0", "status": "ok", "before": "f1", "after": "f2", "evidence": []},
    {"seq": 11, "t_us": 2, "kind": "assert", "step_id": "r:x1:s1", "step_index": 1, "checkpoint": "s1", "status": "ok", "before": "f1", "after": "f2", "evidence": []},
]
a.make_archive(work / "compare-right.trace.zip", run_id="right", events=right_events)
injection = '<img src=x onerror="window.__xss=1"></script><script>window.__xss=2</script>'
a.make_archive(
    work / "inject.trace.zip",
    events=[{"seq": 1, "t_us": 1, "kind": "assert", "step_id": "i:x1:s0", "step_index": 0, "checkpoint": "s0", "status": "failed", "before": None, "after": None, "evidence": ["e1"], "message": injection}],
    frames={}, evidence={"e1": {"id": "e1", "message": injection}},
)
a.make_archive(
    work / "gap.trace.zip",
    events=[{"seq": 1, "t_us": 1, "kind": "assert", "step_id": "g:x1:s0", "step_index": 0, "checkpoint": "s0", "status": "failed", "before": None, "after": None, "evidence": [], "missing_reason": "frame evicted"}],
    frames={}, evidence={}, partial=True, gaps=[{"kind": "frame_unavailable", "reason": "frame evicted"}],
)
`;
  execFileSync("python3", ["-c", script], { cwd: ROOT, stdio: "inherit" });
}

function exportHtml(bin, archive, output) {
  try {
    execFileSync(bin, ["trace", "export", archive, "--output", output], {
      cwd: ROOT,
      stdio: "pipe",
    });
  } catch (error) {
    // Exit 4 means the archive is partial but still viewable.
    if (error.status !== 4) throw error;
  }
}

async function main() {
  const bin = binary();
  const work = fs.mkdtempSync(path.join(os.tmpdir(), "nvim-pilot-viewer-browser-"));
  const results = [];
  const check = (id, name, ok, detail = "") => {
    results.push({ id, name, status: ok ? "PASS" : "FAIL", detail: String(detail).slice(0, 300) });
    return Boolean(ok);
  };
  try {
    makeArchives(work);
    exportHtml(bin, path.join(work, "basic.trace.zip"), path.join(work, "basic.html"));
    exportHtml(bin, path.join(work, "inject.trace.zip"), path.join(work, "inject.html"));
    exportHtml(bin, path.join(work, "gap.trace.zip"), path.join(work, "gap.html"));
    execFileSync(
      bin,
      [
        "trace",
        "compare",
        path.join(work, "compare-left.trace.zip"),
        path.join(work, "compare-right.trace.zip"),
        "--output",
        path.join(work, "compare.html"),
      ],
      { cwd: ROOT, stdio: "pipe" },
    );

    const launchOptions = { headless: true };
    if (process.env.NVIM_PILOT_CHROMIUM) {
      launchOptions.executablePath = process.env.NVIM_PILOT_CHROMIUM;
    }
    const browser = await chromium.launch(launchOptions);
    try {
      const context = await browser.newContext();
      const page = await context.newPage();
      const networkRequests = [];
      page.on("request", (request) => {
        if (!request.url().startsWith("file://")) networkRequests.push(request.url());
      });
      let dialogs = 0;
      page.on("dialog", async (dialog) => {
        dialogs += 1;
        await dialog.dismiss();
      });

      await page.goto("file://" + path.join(work, "basic.html"));
      await page.waitForSelector(".event-list .event-item");
      const statusText = await page.textContent(".trace-status");
      check("B01", "status announces first failure selection", statusText.includes("first failure selected"), statusText);
      const selectedMessage = await page.textContent(".event-list .event-item.selected");
      check("B02", "viewer opens on the first failed step", selectedMessage.includes("FAILED-STEP"), selectedMessage);
      const body = await page.textContent("body");
      check("B03", "before/after frames and evidence render", body.includes("Before") && body.includes("After") && body.includes("s1"), body.slice(0, 200));
      check("B04", "reduction mapping renders", body.includes("Reduction trials") && body.includes("original_step_id"), "");
      await page.keyboard.press("End");
      const afterEnd = await page.textContent(".event-list .event-item.selected");
      check("B05", "End selects the last event", afterEnd.includes("SECOND-FAILURE"), afterEnd);
      await page.keyboard.press("Home");
      const afterHome = await page.textContent(".event-list .event-item.selected");
      check("B06", "Home selects the first event", afterHome.includes("s0"), afterHome);
      await page.keyboard.press("ArrowRight");
      const afterRight = await page.textContent(".event-list .event-item.selected");
      check("B07", "ArrowRight advances one step", afterRight.includes("FAILED-STEP"), afterRight);
      check("B08", "offline page makes no network requests", networkRequests.length === 0, JSON.stringify(networkRequests));

      await page.goto("file://" + path.join(work, "gap.html"));
      const gapText = await page.textContent("body");
      check("B09", "missing evidence is shown as a gap", gapText.includes("Missing evidence") && gapText.includes("frame evicted"), gapText.slice(0, 200));

      await page.goto("file://" + path.join(work, "compare.html"));
      const compareText = await page.textContent("body");
      check("B10", "compare view shows pairings and unmatched entries", compareText.includes("Logical pairings") && compareText.includes("unmatched"), compareText.slice(0, 300));

      await page.goto("file://" + path.join(work, "inject.html"));
      await page.waitForSelector(".event-list .event-item");
      const injected = await page.evaluate(() => ({
        xss: window.__xss,
        images: document.querySelectorAll("img").length,
        executableScripts: Array.from(document.querySelectorAll("script")).filter((s) => s.type !== "application/json").length,
        text: document.body.textContent || "",
      }));
      check("B11", "malicious text is not executed or parsed as DOM", injected.xss === undefined && injected.images === 0 && injected.executableScripts === 1 && dialogs === 0, JSON.stringify(injected).slice(0, 200));
      check("B12", "injection text stays literal", injected.text.includes("<img src=x onerror"), injected.text.slice(0, 200));
      check("B13", "offline injection page makes no network requests", networkRequests.length === 0, JSON.stringify(networkRequests));
      await context.close();
    } finally {
      await browser.close();
    }
  } finally {
    fs.rmSync(work, { recursive: true, force: true });
  }
  const failed = results.filter((item) => item.status !== "PASS");
  for (const item of results) {
    console.log(`${item.status} ${item.id} ${item.name}${item.status === "PASS" ? "" : `: ${item.detail}`}`);
  }
  console.log(`${results.length - failed.length} passed, ${failed.length} failed`);
  process.exit(failed.length ? 1 : 0);
}

main().catch((error) => {
  console.error(error);
  process.exit(1);
});
