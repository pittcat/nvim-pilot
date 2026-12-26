# Managed plugin development workflow

This reference is shared by `nvim-pilot`, `nvim-debug` and `nvim-plugin-dev`.
It covers the managed development loop that proves a plugin edit actually took
effect, that interaction state survived, and where to look when it did not.
Ordinary plugin loading, screenshots and cold experiments remain available in
`nvim-plugin-dev`; this reference is for projects with `nvim-pilot.toml` and
the embedded Cockpit runtime.

## 1. Discover and prepare the project

Use the `project` tool for bounded Forge operations. Read-only discovery is
`action: "templates"` or `action: "doctor"` (optional `target`). Creating or
changing things requires a plan first:

1. `action: "plan"` with `operation` `new`, `init`, `sync`, `test` or `verify`
   returns `plan_id`, `plan_digest`, `canonical_root`, normalized `params`,
   `read_scope`, `write_scope`, `network` and `execution_risk`.
2. Review the scope; then `action: "apply"` with only `plan_id` and
   `plan_digest`. Do not add operation parameters to `apply`.
3. `new`/`init` accept `managed: true` only for the `basic` template. It
   generates `nvim-pilot.toml`, `lua/<namespace>/managed.lua` with
   `setup`/`snapshot`/`teardown`/`scope` examples and their unit tests. Normal
   plugin `setup()` still runs standalone without nvim-pilot.

Stop and report instead of retrying when the result is `plan_stale`,
`plan_params_changed`, `plan_consumed`, `target_busy`, `unknown_plan`,
`cross_session_plan`, `tool_group_restricted`, `stale_baseline` or a missing
confirmation. A stale or busy refusal means no write happened; create a fresh
plan or wait for the current operation, never force the same request through.
At most one plan is applied once. The `diagnostics` tool group allows only
`templates`, `doctor` and `plan`; never bypass it with shell or other tools.

The same operations are available from the CLI with the bundled Forge routes
(`nvim-pilot templates`, `new`, `init`, `sync`, `doctor`, `test`, `verify`).
Machine mode uses `--json` (one `nvim-forge/v1` document); do not retry after a
timeout, corrupt JSON or protocol mismatch — inspect the project state
read-only first. If the runtime assets are missing, run
`nvim-pilot resources status --json` and ask the user to install matching
resources (`nvim-pilot resources install --from <archive-or-checkout>`); never
point Forge at another `nvim-pilot` found on `PATH`.

## 2. Choose one trigger mode

`nvim-pilot.toml` records the target, module whitelist, trigger and tests:

```toml
[dev]
trigger = "agent" # or "editor"

[targets.demo]
root = "."
entry = "demo"
modules = ["demo", "demo.ui"]
tests = ["smoke"]
```

- **Agent mode** (`trigger = "agent"`, default): finish the whole batch of
  external edits first, then submit exactly one managed reload. Two edited
  files must produce one run, never one run per file. `watch` is off.
- **Editor mode** (`trigger = "editor"`): BufWritePost drives reloads with
  debounce; saves inside the editor are merged within the debounce window and
  saves during a running reload are queued once.

Do not mix modes for one iteration. Verify that the expected edit batch is
complete before submitting the reload.

## 3. Start a session you own

### MCP session

Plan and create a managed experiment with `debug_sandbox`:

```json
{"action":"plan","mode":"custom","plugin_source":"link","ui_backend":"persistent",
 "managed":{"target":"/path/to/plugin"},"confirm_trusted":true}
```

Create it with `confirm_trusted: true` and the returned `trust_digest`. The plan
and create result include the `managed` block: resource identity (`kind`,
`version`, `digest`), redacted `target_ref`, `source_mode` (`copy` or `link`),
entry/modules, `trigger`, `tests`, `capabilities` and `preflight`. Use `link`
when you edit the working project externally; use `copy` for an isolated
snapshot (host edits then require a new copy). Report whether isolation is
guaranteed. `preflight_ok: false` means the environment is missing a
requirement such as rxlua (`lx sync --lua-version 5.1`) or Neovim 0.13.0+;
report the reason and do not fall back to a non-managed experiment while
claiming managed reload ran. Ordinary experiments keep working.

### CLI-owned session

`nvim-pilot dev --managed --project <dir> --source link --ui-backend persistent`
starts a managed session owned by the CLI process. It prints a JSON `ready`
line and accepts newline-delimited JSON commands on stdin (`status`, `run`,
`events`, `resources`, `iterate`, `destroy`); EOF or `destroy` cleans only
this CLI's experiment. Default `nvim-pilot dev` (without `--managed`) still
forwards to the Forge terminal dev session. A CLI session must never reference
or take over an experiment id created by an MCP session, and an MCP session
must not attach to a CLI experiment.

## 4. Iterate once and judge the evidence

Read the baseline with `cockpit` `action: "status"` (target `state`,
`generation`, `revision`, `last_run_id`, `runs.count`) and
`action: "resources"` (target snapshot). In `status` the target root path is
redacted; use the target name.

After the external edit batch, submit one iteration:

```json
{"action":"iterate","experiment_id":"exp-0001","target":"demo",
 "request_id":"req-2026-01-01-01","marker":"v2","visible_marker":"Panel Beta",
 "base_run_id":1,"timeout_ms":5000}
```

- `request_id` is the idempotency key. Reusing it with identical parameters
  returns the recorded result (`deduplicated: true`) without another reload;
  changing any parameter returns `request_conflict`. A response timeout or
  lost response is resolved by querying `cockpit` `action: "run"`/`status` or
  resending the same `request_id`; an `request_expired`/missing record error
  means inspect state read-only and create a new request id, never blind
  replay.
- `base_run_id` is the last_run_id observed before the batch. A mismatch is
  rejected with `stale_baseline` before any reload; a concurrent request on
  the same target returns `target_busy` or `request_in_progress`. Both mean no
  overwrite happened.
- `marker` is checked in the target's business probe (`snapshot()`) on the new
  generation. Every managed target must provide this probe; a missing probe
  fails with `business_probe_missing`. When a UI is declared, pass
  `visible_marker`; it is asserted on one newly produced frame with a
  same-frame `screen_assert`. An old frame containing the same text does not
  satisfy the new marker (`ui_assertion_failed`/`stale_frame`).
- Iterate submits exactly one managed reload, waits within the bounded
  deadline for that run's terminal record, records the resource diff
  (`added`/`removed`/`delta`, `old_generation_active`, `suspected_growth`) and
  returns `verdict` (`passed`/`failed`), `reasons`, `run`, `probe`, `ui`,
  `resource_diff` and `evidence` (`run_id`, `generation`, `revision`,
  `frame_id`, `event_seq` range).

Judge only from `verdict` and the evidence fields:

| Result | Meaning | Next step |
|---|---|---|
| `passed` | new generation active, marker matched, frame linked, resource diff clean | continue to interaction assertions and cold verification |
| `precheck_failed` | new source failed precheck; old generation still works | fix the source; submit a new batch and request_id |
| `recovered_old_revision` | Cockpit restored the previous generation; old screen may look usable | treat this round as failed; the edit did not take effect |
| `restart_required` | automatic reload stopped after failure | preserve evidence, destroy and rebuild the experiment |
| `run_timeout` / unknown | result not confirmed | inspect `status`/`run` read-only; do not guess from time or replay |
| `ui_assertion_failed` / `marker_not_found` | expected marker absent from the new frame or probe | inspect snapshot/frame evidence and fix code or expectation |
| `resource_failed` / `old_generation_active` | cleanup or generation isolation failed | report failure; do not claim success |

A failure verdict is never retried automatically. Fix the cause, then start a
new batch/request; restored old revisions remain failures even when the screen
looks healthy.

## 5. Correlate trace evidence when authorized

For reviewable evidence, plan and start `debug_trace_record` on the managed
experiment **before** iterating. While an authorized recording is active,
`cockpit` iterate records a versioned `nvim-pilot-correlation/v1` record in
`correlations.json`: request id, verdict/reasons, run/generation/revision,
cockpit event seq range, trace event seq range, linked frame id, probe/UI
booleans and resource summary. Raw configuration, absolute host roots, typed
text, environment and snapshots are never copied into correlation records;
only allowlisted fields are projected and host paths are sanitized.

Stop the recording to produce the private archive, then validate/export with
`nvim-pilot trace validate` and `nvim-pilot trace export`. In the offline
Viewer, correlated iterations show a linked-frame control for the exact frame
or an explicit gap (`correlation_frame_gap`, `correlation_event_gap`,
`correlation_unlinked`, `frame_frozen`/eviction). Missing frames and events
are reported as gaps; never infer a frame or event from wall-clock timing.
Without tracing authorization, iterate still returns its bounded result and
does not modify any archive.

## 6. Cold re-verification and cleanup

After the hot loop passes, destroy the experiment and create a new managed
experiment from the final source, then repeat the baseline/interaction
assertions in the clean instance. Compare title, selection, counters, focus,
health and resources; hot reload and cold start must agree.

Destroy every experiment you created (`debug_sandbox` `action: "destroy"` or
the CLI `destroy`/EOF) and confirm `cleanup.process_reaped` and
`cleanup.directory_removed`; for the CLI only its own experiment is cleaned.
Compensation for an old service: if the connected server lacks the `project`,
`cockpit`, or `managed` capability, or the CLI cannot create a managed
session, report that an upgrade or matching `nvim-pilot resources install` is
required. Do not retry with a weaker tool or a different session and do not
treat the refusal as a plugin failure.

## 7. Reproduce acceptance evidence

The CP01-CP24 matrix has a single runner and validator:
`tests/accept_cockpit.py`. Reproduce one scenario directly first (for example
`cargo test --test cockpit_e2e cp04_ -- --test-threads=1`), then inspect the
expected sample manifest with
`python3 tests/accept_cockpit.py --dry-run --mode pr --platform linux`.

- `--run --mode pr|nightly|release --platform linux|macos
  --candidate-commit <sha> --out-dir <dir>` executes each sample in a fresh
  process (tests own isolated XDG/TMPDIR, fixture copies and cleanup proofs)
  and writes report shards with schema `nvim-pilot-cockpit-evidence/v1`.
- `--validate-dir <dir> --mode ... --platform ... --candidate-commit ...`
  expands expected scenario/variant samples, requires every repeat, checks
  cleanup flags, rejects conflicting duplicates and cross-commit/platform/
  Neovim-version shards; identical duplicate sample IDs are deduplicated.
- Read the report before claiming a pass: a missing shard or repeat is a
  failure, `blocked`/`skipped`/`incomplete`/timeout samples are not passes,
  and a diagnostic retry never clears the original first failure.
- CP24 uses the real picker-demo temporary copy through the recorded adapter
  differences; if that authorized sample is unavailable, record it as
  `blocked` and never substitute the synthetic demo_panel fixture.
- Baseline and scripted benchmark evidence live in
  `docs/reports/cockpit-baseline.md` and
  `docs/reports/pilot-development-benchmark.md`; report speedup only when
  correctness does not drop and both task medians decrease, with sample size
  and distribution included.
