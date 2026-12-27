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
   `nvim-pilot.toml` uses a documented TOML subset (double-quoted strings with
   `\"`, `\\`, `\n`, `\t` escapes and single-line string arrays in `schema_version`,
   `[dev]` `trigger` and `[targets.<name>]` fields); duplicate fields and
   duplicate table headers are rejected like `tomllib`, while multiline arrays,
   single-quoted strings and `[[...]]` array tables are refused before writes.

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
read-only first. Bridge timeouts kill and verify the outer process group and
report `cleanup` (`cleanup_confirmed`, `direct_child_reaped`) plus
`inner_cleanup` (`reported`, `confirmed`) in the MCP error data (CLI stderr
summarizes the same flags). Python adapters run inner commands in their own
session groups and clean them on SIGTERM; an unconfirmed inner group means an
inner process may still be running — never retry a mutating command
automatically, and never kill by process name or host-shared PGID. If the runtime assets are missing, run
`nvim-pilot resources status --json` and ask the user to install matching
resources (`nvim-pilot resources install --from <archive-or-checkout>`); never
point Forge at another `nvim-pilot` found on `PATH`.

## Sandbox, test runner and compact response contracts

- Step budgets: top-level `debug_sandbox` `run` `timeout_ms` is the per-step
  default budget (default `5000` ms, explicit range `100`–`30000` ms). `lua`
  and `command` steps accept per-step `timeout_ms` overrides in
  `100`–`30000` ms. Long test suites belong in `debug_run_tests` or a `tests`
  step with its own runner budget (`timeout_ms` default `120000`, range
  `100`–`600000` ms — never capped at 30 s). Explicit out-of-range budgets,
  unknown step fields (for example a misspelled `cod`) and unsupported variant
  fields such as `Trigger` `timeout_ms` are rejected before any step runs
  (step 0 writes never execute). Do not run 60–200 s Go suites via `vim.system`
  inside a 30 s `lua` step.
- Mode parameters: `plugins` is only for `bisect`; non-bisect modes (such as
  `custom`) with a non-empty `plugins` array are rejected in both `plan` and
  `create` — pass `plugin_dirs` instead (`plugins: []` remains accepted).
- Test runner statuses: Plenary runs `require('plenary.busted').run(file)` in
  the same headless test process using the experiment `runtimepath` (plugin
  modules and declared `plugin_dirs` load in-process). Non-Mini `status`
  values are `passed`, `failed` (case assertion failures only), `timeout`,
  `empty` (zero cases, never passing), `incomplete` (missing summary),
  `unparsed` (unparseable output) and `error` (runner/startup/load errors or
  `cleanup_unconfirmed`). `cleanup_confirmed: false` never reports passing.
  Test process groups are verified and cleaned after the leader exits or is
  killed; a timeout keeps already completed partial counts. Only `failed`
  reduces as a business failure in `tests` steps; `empty`, `incomplete`,
  `unparsed`, `error` and `timeout` are non-business (`error`/`timeout` step
  status and `invalid` verdict).
- Write timeout quarantine: when a write Lua RPC (`lua`, `command`, `trigger`,
  `reload`, `open`) times out, step `status` is `timeout`, `result.error_type`
  is `step_timeout`, `result.quarantined` and `result.may_have_side_effects`
  are `true`, `result.side_effects` is `"unknown"` and top-level
  `run.timed_out` and `data.timed_out` are `true` while `verdict` is
  `invalid` (never business `fail`). `result.editor_state` holds one bounded
  read-only snapshot (`status: "observed"` with `mode`, `blocking`,
  `interpretation` and `keys_sent: 0`, or `status: "unavailable"` if the
  probe itself timed out — the original timeout error is preserved). While
  quarantined, further write steps fail with `error_type:
  "experiment_quarantined"` and zero writes sent; read-only `query`/`assert`
  probes and `destroy` stay available. Writes unlock automatically only after
  the same operation reaches a clean terminal answer on the same instance
  identity; otherwise `destroy` and recreate. Ordinary `query` or `wait`
  condition timeouts (`error_type: "wait_timeout"`, `status: "timeout"`) do
  not quarantine writes.
- Lua result and error fields: `result.returned` is always present (`null`
  when nil; `result.count` is `0` for no return, `1` for `return nil`). Return
  values are validated in Lua before RPC encoding (depth ≤ 16, ≤ 10000
  visited values, ≤ 256 KiB encoded, finite numbers only, no functions or
  cycles) and returned in a JSON envelope: unencodable returns fail with
  `error_type: "return_value_not_encodable"` and a `path`, without triggering
  `E1502` in `:messages`. Syntax errors report `error_type: "syntax_error"`,
  `executed: false`, `side_effects: "none"`; runtime `error()` reports
  `error_type: "runtime_error"`, `executed: true`, `line`, bounded
  `traceback` and `side_effects: "possible"` without nested `API error:`
  wrappers. Reduction `failure_signature.kind` separates `assertion`,
  `timeout` (with `error_type`), `syntax_error`, `exception` (runtime) and
  `encoding_error`.
- Message attribution: `:messages` history is never cleared by `run`.
  `run.messages` contains only new message blocks from this run's window
  (chronological, oldest first, at most 20 blocks) and is `[]` whenever the
  run produced no new messages (including a quiet success). `failure_context.lua_messages` contains only the failed
  step's own new message blocks (last 8, still chronological oldest first,
  never reversed twice). `messages_meta` and `lua_messages_meta` report
  `truncated`, `order` and `gaps` (`kind` codes such as
  `messages_history_unanchored` when history was cleared or scrolled past
  the overlap window); independent environment diagnostic tools keep their
  own full-history semantics.
- Compact responses: pass `compact: true` on `debug_sandbox` `create` or
  `run` in routine loops. Compact `create` keeps one `capabilities` block,
  experiment identity, `risks` once, `recovery` and a slim `managed`
  (`{name, target_ref, source_mode, trigger, preflight_ok, resource_version}`,
  no `plan` and no duplicated capability/resource blocks; fetch full plan via
  `action: "plan"`). Compact `run` keeps `steps`, `verdict`, `timed_out`,
  `error_type` and one deduplicated `failure_context` (with `gap_codes` and a
  single `causal_inference: false`) without per-step `context` duplicates.
  Omitting `compact` keeps the full legacy shape.
- Cockpit run business evidence: `iterate` `probe` and `cockpit` `action:
  "run"` `result.business_probe` both read the business snapshot frozen at
  `verify` and stored on that specific run record after health, cache and
  commit succeeded (`source: "run_record"`, with `run_id`/`generation`/
  `revision` from the record). `iterate` no longer re-requires the current
  entry module or calls `snapshot()` again after the run. `action: "run"`
  returns `result.run` (clean record without embedded snapshot, plus
  `has_business_evidence`), `result.business_probe`, and current live
  `result.target`/`result.resources` labeled `target_source:
  "current_live_status"` and `resources_source: "current_live_resources"`
  with sampling timestamps. A lost `iterate` response is recovered by
  read-only `status`/`run` queries by `run_id` (or resending the same
  `request_id` for the recorded outcome, never blind replay). `run` query
  rejects a mismatched explicit `target` with `target_mismatch` and a
  missing or evicted `run_id` with `unknown_run` — never borrow current
  module state. When a run fails health/recovery or its snapshot exceeds
  256 KiB encoded (`evidence_limit_exceeded`), `business_probe.available`
  is `false` with a `reason` and `iterate` marker assertion fails even if
  `run.status` is `ok` (or `run_status_*` when not).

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
requirement such as rxlua or Neovim 0.13.0+: rxlua is resolved from the Pilot
runtime resource root `.lux/5.1` (installed resource bundles include it; for
an unsynced source checkout run `lx sync --lua-version 5.1` in that Pilot
checkout, or install matching `nvim-pilot` runtime resources), never from the
generated plugin's own `lx sync`. Report the reason and do not fall back to a
non-managed experiment while claiming managed reload ran. Ordinary
experiments keep working.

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
  rejected with `stale_baseline` before any reload. Concurrent MCP `iterate`
  calls in the same experiment are refused with `target_busy` (including a
  resend of an in-flight `request_id`); `request_in_progress` is emitted by
  the underlying request registry layer. Both mean no overwrite happened.
- `marker` is matched by recursive substring search across string values in
  the target's business probe on the new generation — it is not exact field
  equality. The `probe` (`source: "run_record"`) is read from the frozen
  `snapshot()` evidence persisted on that run's record rather than a second
  post-run sample. Every managed target must provide `snapshot()` as a
  plain-data table; unavailable or missing probe evidence fails with
  `business_probe_missing` (or the specific `probe.reason` in the run record).
  When a UI is declared, pass `visible_marker`; it is asserted on one newly
  produced frame with a same-frame `screen_assert`. An old frame containing
  the same text does not satisfy the new marker
  (`ui_assertion_failed`/`stale_frame`).
- Iterate submits exactly one managed reload, waits within the bounded
  deadline for that run's terminal record, records the resource diff
  (`added`/`removed`/`delta`, `old_generation_active`, `suspected_growth`) and
  returns `verdict` (`passed`/`failed`), `reasons`, `run`, `probe`, `ui`,
  `resource_diff` and `evidence` (`run_id`, `generation`, `revision`,
  `frame_id`, `event_seq` range).

Judge from `verdict` and the evidence fields, and before claiming business
success also compare the exact `probe.snapshot` fields and list order (for
multi-module edits, verify loaded module sources/versions or post-edit disk
digest, since a concurrent write after the pre-reload digest is not locked):

| Result | Meaning | Next step |
|---|---|---|
| `passed` | new generation active, marker substring matched, frame linked, resource diff clean | verify exact business fields/items (and loaded sources when relevant), then continue to interaction assertions and cold verification |
| `precheck_failed` | new source failed precheck; old generation still works | fix the source; submit a new batch and request_id |
| `recovered_old_revision` | Cockpit restored the previous generation; old screen may look usable | treat this round as failed; the edit did not take effect |
| `restart_required` | automatic reload stopped after failure | preserve evidence, destroy and rebuild the experiment |
| `run_timeout` / `cockpit_eval_failed` / unknown | result not confirmed (`cockpit_eval_failed` links `evidence.run_id`/`run` when a newer run is already observable within a bounded read-only lookup, and sets `failure.linked_submitted_run`) | inspect `status`/`run` read-only to follow the linked run; do not guess from time or replay with a new id blindly |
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
`tests/accept_cockpit.py`. Reproduce one scenario directly first with the
nextest profile used by acceptance (requires `cargo-nextest` 0.9.140+), for
example
`NEXTEST_EXPERIMENTAL_LIBTEST_JSON=1 cargo nextest run --locked --profile accept --test cockpit_e2e -E 'test(=cp04_hundred_iterations_keep_counter_selection_and_no_old_generation_resources)' --message-format libtest-json --no-fail-fast --retries 0`,
then inspect the expected sample manifest with
`python3 tests/accept_cockpit.py --dry-run --mode pr --platform linux`.

- `--run --mode pr|nightly|release --platform linux|macos
  --candidate-commit <sha> --out-dir <dir> [--jobs N]` first precompiles with
  `cargo nextest list --locked --tests --message-format json`, then executes
  each variant's exact nextest filterset `test(=name)` in a fresh process
  (private XDG/TMPDIR, fixture copies), saves per-sample stdout/stderr logs
  under `<out-dir>/logs/`, observes leftover processes/directories externally
  before any runner fallback cleanup, and writes report shards with schema
  `nvim-pilot-cockpit-evidence/v1`. `--jobs` defaults to the conservative
  `min(4, max(1, cpu_count / 2))`; repeated `(scenario, variant)` samples stay
  serial, results aggregate in manifest order, and `--jobs 1` (or
  `NVIM_PILOT_JOBS=1`) is the serial reproduction path. `--runner cargo-test`
  keeps the older `cargo test --exact` diagnostic fallback.
- `--validate-dir <dir> --mode ... --platform ... --candidate-commit ...`
  expands expected scenario/variant samples, requires every repeat with its
  exact `executed_tests` set, non-empty matching `neovim_version`, unique
  `execution_id` and cleanup flags sourced from `external_observation`
  cleanup, rejects duplicate sample IDs within a shard (only identical
  same-shard retransmissions deduplicate) and rejects cross-commit/platform/
  Neovim-version shards.
- Read the report before claiming a pass: a missing shard or repeat is a
  failure, `blocked`/`skipped`/`incomplete`/timeout samples are not passes,
  ignored tests, zero matches, failed tests, corrupt libtest-json and missing
  summaries cannot pass, and a diagnostic retry never clears the
  original first failure.
- CP24 uses the real picker-demo temporary copy through the recorded adapter
  differences and only runs when `NVIM_PILOT_CP24_AUTHORIZED=1` is set;
  without it `--run` records `blocked` with an empty `command` (not a pass).
  Never substitute the synthetic demo_panel fixture for CP24.
- Baseline and scripted benchmark evidence live in
  `docs/reports/cockpit-baseline` and
  `docs/reports/pilot-development-benchmark`; report speedup only when
  correctness does not drop and both task medians decrease, with sample size
  and distribution included.
