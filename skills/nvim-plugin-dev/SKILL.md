---
name: nvim-plugin-dev
description: Develop and verify a Neovim plugin in an isolated sandbox: load the plugin (copy or link), run tests, reload changes, simulate input, assert visible results, compare before and after, and clean up without touching the working instance. Use when the user patches or builds a plugin and wants a reproducible check. Use nvim-debug for read-only diagnosis of a live instance and nvim-performance for timing.
---

# Plugin development loop in isolation

This skill runs the plugin under development in an instance owned by the
server. The working instance is not modified. The sandbox runs with the
current user's permissions, so process isolation is not permission isolation.

Read `references/connection-safety.md` first, especially the trusted
configuration rule. For remote hosts, quickfix/review lists, review marks or
temporary observation read `references/connection-operations.md` before
acting. For open-ended discovery and anomaly minimization read
`references/exploration.md`; for screen/floating-window assertions read
`references/ui-testing.md`; for transient live captures and runtime call or
breakpoint evidence read `references/live-debug.md` and
`references/lua-runtime-debug.md`.

For exploratory chaos testing ("对这个插件做 Chaos 测试"), or when the task is
to choose abnormal inputs, lifecycle/protocol/error interference and convert
findings into native regressions, use the companion `nvim-chaos-test` skill
when installed; this skill still owns the concrete sandbox experiment,
authorization, observation and cleanup steps described below.

For a project managed through `nvim-pilot.toml` (embedded Cockpit hot reload),
read `references/managed-development.md` before starting: it defines trigger
selection (agent batches vs editor BufWritePost), the `project` plan/apply and
`debug_sandbox` managed experiment flow, one-shot `cockpit` `iterate`
verification (business probe marker + same-frame visible marker + resource
diff), the CLI-owned `nvim-pilot dev --managed` session, failure routing
(`precheck_failed`, `recovered_old_revision`, `restart_required`, unknown and
authorization refusals — never auto-retry), trace correlation and cold
re-verification; the same reference documents the CP01-CP24 evidence runner
(nextest exact filterset, bounded `--jobs` and serial reproduction), sample
manifest and report-reading rules (`tests/accept_cockpit.py`).

For plugins that call a sibling/just-built CLI binary, a non-JSON-RPC or RPC
service, or a separate compute core, see `## Joint debugging with non-Lua or
sibling components` below for build-first, explicit executable path, stand-in
separation and cross-boundary process ownership rules.

## User instance and sandbox

The sandbox is a separate Neovim process owned by the server, not the editor
the user is working in. Sandbox instances are excluded from connection
discovery (`NVIM_PILOT_DISABLE`), so `list_instances` never returns them; a
sandboxed probe is reached through its `experiment_id`, never through a
discovered `connection_id`. When a probe's target is unclear, compare
`debug_get_environment` PID with the experiment PID instead of assuming the
sandbox and the working instance are the same. Never send sandbox-only code
to the working instance and never "fix" the user's editor by editing it from
the sandbox.

For colorscheme or highlight-group work, collect definition before/after
evidence with `debug_snapshot` (`highlights`) and verify visible colors in a
persistent experiment with `theme_get_screen`; compare resolved colors and
styles rather than raw attribute ids, and check explicit pairs with
`theme_check_contrast`. Read the bundled `nvim-theme-dev` skill when available;
if the server or backend lacks those tools, report the missing capability
instead of approximating colors from text.

## The loop

Follow this order. Every step names the tool and parameters that implement
it; do not substitute tools that do not exist.

1. **Plan the experiment.** Call `debug_sandbox` with `action: "plan"` and
   `mode: "custom"`. Required parameters depend on the mode:
   - `custom`: `plugin_dirs` is required (one or more local plugin
     directories). `config_path` is optional; when omitted, a generated
     minimal `init.lua` loads only the declared plugins.
   - `plugin_source`: `"copy"` (default, isolated snapshot) or `"link"`
     (see the trade-off table below).
   - `minimal` / `clean`: no extra parameters.
   - `user_config`: `config_path` is required.
   The plan reports `entry`, `risks`, `requires_confirmation`,
   `trust_digest`, `plugin_source`,
   `isolation_not_guaranteed`, `network_allowed` and `plugins`.
2. **Confirm trust.** `custom` (and any other mode with
   `executes_user_code: true`, plus clean/minimal with `seed_data_from` or
   `data_dirs`) requires both `confirm_trusted: true` and the exact
   `trust_digest` from the plan. Ask the user whether the plugin and
   generated entry are trusted. Pass a new plan, digest and confirmation
   whenever the configuration, plugin list, sources or network change.
3. **Create the sandbox.** Call `debug_sandbox` with `action: "create"` and
   keep `experiment_id`, `pid`, `private_root`, `ttl_ms` and
   `isolation_not_guaranteed`. Network access is disabled by default
   (`allow_network` defaults to `false`); pass `allow_network: true` only
   when the user explicitly allows it. `startup_timeout_ms` defaults to
   60000 (maximum 180000). `ttl_ms` defaults to 900000; every successful
   call renews the idle lifetime and `action: "list"` reports
   `remaining_ms` and `expired`.
4. **Establish the baseline.** Call `debug_run_tests` with `experiment_id`,
   `runner` (`auto` default, `plenary`, `mini` or `lua`), selection fields,
   `timeout_ms` (default 120000, maximum 600000), `cursor` and `limit`. The
   response has structured `counts` (`pass`, `fail`, `error`, `skip`),
   `status`, `complete`, `reason`, `incomplete_reasons`, `skips`, `notes`,
   `cases`, `failure_names`, per-failure snippets in `failures`,
   `report_path` (complete report on disk), `exit_code`, `timed_out`,
   `parsed`, `exit_code_conflict`, `run_id` and `page` fields
   (`page.cursor`, `page.returned`, `page.total`, `page.next_cursor`). The
   same runner and selection are available as a `tests` step in
   `debug_sandbox` `action: "run"` or `debug_reproduce_issue`; any non-passing
   test run stops the replay. Plenary runs `require('plenary.busted').run`
   inside one headless test process with the experiment runtimepath, so
   plugin modules on `plugin_dirs` load in-process (no nested `nvim` losing
   `rtp`). Non-Mini `status` distinguishes `passed`, business `failed`,
   `timeout`, `empty`, `incomplete`, `unparsed` and `error` (startup/load or
   `cleanup_unconfirmed`): only `failed` is a business failure in `tests`
   steps (others are `error`/`timeout` steps with `verdict: "invalid"`).
   `tests` step and `debug_run_tests` runner budgets reach `600000` ms;
   `lua`/`command` step `timeout_ms` overrides stay in `100`–`30000` ms.
   Use `lua` runner (`debug_run_tests` with `runner: "lua"` and a script
   printing JSON `{pass, fail, ...}`) or a `tests` step for external suites
   longer than 30 s rather than blocking a `lua` step. `mode: "custom"` takes
   `plugin_dirs` (non-empty `plugins` is rejected outside `bisect`).
   - Selection: the default `scope` is a single `file`. With explicit
     `runner: "mini"`, `scope: "suite"` collects `tests/**/test_*.lua` under
     `project_dir` (declared plugin roots may be passed; copy mode maps them
     to the private copy); `scope: "case"` uses `file` plus `case_id`;
     `scope: "at_location"` uses `file` plus 1-based `line`. Ambiguous or
     unmatched selections are not silently widened to the full suite.
   - Prerequisites: `plenary` needs `lua/plenary/busted.lua` on the
     experiment runtimepath (plenary.nvim); `mini` needs a reviewed upstream
     `lua/mini/test.lua` (`mini.nvim v0.18.0` or the older `4038466` copy;
     unknown, modified or shadowed files are rejected as `runner_invalid`
     before tests execute and the verified bytes are snapshotted for the
     child); `lua` needs no plugin and uses the contract "first stdout line
     is a JSON object with pass/fail/error/skip and optional failures".
   - Missing runner: the call fails with `error_type: "runner_missing"`.
     Never report that as zero passing tests. Degrade by writing a minimal
     `command` or `lua` step sequence that exercises the specific behavior
     and state explicitly in the report that full-suite coverage is not
     available.
   - Verdict order is timeout, protocol/startup error, incomplete or empty
     set, case failure, all skipped, then pass. A failed summary with exit
     code zero or a passing summary with abnormal exit is reported as such.
     Completed cases are kept on timeout. For a stored run, pass `run_id`
     with `cursor`/`limit` for read-only pagination; never combine `run_id`
     with execution selectors.
5. **Edit the plugin.**
   - `link`: the original directory is placed on `runtimepath`; edits are
     visible immediately. The plan marks `隔离不成立`
     (`isolation_not_guaranteed: true`) because the sandbox sees
     uncommitted working-tree changes.
   - `copy`: the plugin was copied into the private directory; edits to the
     source do not affect the sandbox. Recreate the sandbox to test a new
     copy.
6. **Reload.** Use a `reload` step (`type: "reload"`) or `debug_sandbox`
   `action: "reload"` with `experiment_id`. Optional fields:
   - `plugin_dirs`: defaults to every plugin of the experiment;
   - `module_prefixes`: extra module prefixes to clear from
     `package.loaded`;
   - `setup`: `{ "module": "...", "config": ... }` to call `setup` once.
   The result keeps `reloaded` (cleared modules and re-executed `plugin/` and
   `after/plugin/` scripts), `skipped` (missing directories, unmatched
   prefixes, setup not requested) and `errors` (per-script syntax/runtime
   errors, reported without aborting the rest), and adds
   `scripts_executed` (the script paths that ran), `setup_applied` (true only
   when an explicit `setup` call succeeded) and `warnings`.
   A script executing is not proof that `setup` took effect: global load
   guards such as `vim.g.loaded_*` or plugin-specific flags may still be set,
   so a guarded script can run without re-running setup. Do not bulk-delete
   unrelated user globals to work around a guard. When setup must re-run,
   pass explicit `setup` arguments, or rebuild a fresh experiment instance so
   globals start clean, and compare the visible result with assertions.
   `setup` is never replayed implicitly: replaying it on every reload stacks
   side effects and creates a "passes after reload, fails after restart"
   illusion. Only pass explicit `setup` arguments when the user intends it.
7. **Assert the visible result.**
   - `keys` step: `{ "type": "keys", "keys": "...", "mode": "input" }`
     (default, `nvim_input` keycodes such as `<CR>`),
     `mode: "normal"` (`normal!` keys) or `mode: "insert"` (literal text
     typed in insert mode). The step result echoes `mode`, `keys` and
     `sent`; an invalid key name such as `<Nope>` fails inside the step
     with the original key sequence instead of being typed literally.
   - Observation probes (use as `query` or inside an `assert` `query`):
     - `window`: `relative`, `anchor`, `row`, `col`, `border`, `buffer`,
       `first_line` and `lines` from `nvim_win_get_config`;
     - `complete`: `mode`, `mode_contains_ic`, `complete_mode`,
       `item_count`, `items` (with `word`, `abbr`, `menu`, `kind`, `info`),
       `selected` and `pum_visible` from `complete_info`;
     - `extmarks`: `extmarks` entries with `id`, `ns_id`, `row`, `col`,
       `has_virt_text`, `virt_text`, `virt_text_pos`, `priority`,
       `hl_group` and `virt_lines` from `nvim_buf_get_extmarks`;
     - `statusline`: evaluate `expression` (or the `statusline` option)
       and return `str`, `width` and `highlight_count`.
     - `screen`: `{ "type": "screen", "width": 80, "height": 24 }` returns
       the main text grid from `nvim_ui_attach` `grid_line` events. Floating
       windows are separate grids and are not composited; a capture failure
       is reported in the result, never invented.
   - `assert` with `query` or `lua`, `path`, `op` (`eq`, `ne`, `gt`, `ge`,
     `lt`, `le`, `contains`, `truthy`, `falsy`, `exists`), `value` and
     `message`. A failing assertion reports the actual value.
8. **Compare before and after.** Keep the same input, environment, steps and
   expected values; only replace the plugin implementation. Use
   `debug_sandbox` `action: "compare"` with `experiment_id` and
   `other_experiment_id`, or two runs with `debug_reproduce_issue`. Record
   the plugin revision (commit hash or diff summary) for both runs. In
   `link` mode also record the dirty diff, because "passes in the sandbox"
   then means "passes with the working tree", not a committed revision.
   Changing the expected value between runs proves the assertion mechanism,
   not the fix.
9. **Clean up.** Call `debug_sandbox` with `action: "destroy"` and
   `experiment_id`, then confirm `cleanup.process_reaped` and
   `cleanup.directory_removed`. `action: "list"` must not show a live
   experiment. If cleanup fails, report the remaining PID and directory.
   After a server restart or a lost session, the old experiment id is unknown:
   call `debug_sandbox` `action: "list_orphans"` (read-only), show each
   candidate's `reasons`, and only when a candidate is `reclaimable` call
   `action: "cleanup_orphan"` with `confirm_cleanup: true`, its `candidate_id`
   and the fresh `cleanup_digest`. Never delete by directory prefix or PID;
   live/ambiguous/corrupt/legacy candidates are reported for manual
   inspection and processes are never killed by recovery.

## Source, loaded module and residual side effects

To locate a function without running it, prefer read-only
`debug_inspect_function` on the sandbox/target connection: `language: "lua"`
for an already-loaded global or module dotted path (`name`), `language:
"vimscript"` for a Vimscript function (`definition`, `script_source`,
`script_line`). Lua returns `line_range` and source location without calling
`require`, invoking the function or reading upvalue values; C functions and
dynamic chunks have explicit missing-body `kind`. Never evaluate a function
just to find out where it is defined. To capture tracebacks with messages use
`debug_get_messages` `group_tracebacks: true` with `contains` or `pattern`
(mutually exclusive).

Keep these three states separate when a plugin change appears not to take
effect:

- **Source visible:** the file contains the new code. In a `link` sandbox the
  original directory is on `runtimepath`, so edits are visible immediately;
  in `copy` mode only a newly created experiment sees edits to the original
  source. A visible file does not prove the running instance loaded it.
- **Module loaded:** `require` caches its return value in `package.loaded`.
  After source changes, `require` keeps returning the old table and old
  closures until those modules are cleared by reload or the instance is
  recreated. `require` does not reread the file by itself.
- **Residual side effects:** old autocommands, mappings, user commands,
  timers, `vim.schedule` callbacks, buffers, windows, extmarks and
  `vim.g.loaded_*` guards can survive a reload and keep old closures alive.
  Clearing modules does not remove them.

Use a sandbox `reload` when the experiment's plugin directory already has the
new files, the affected modules are known (or covered by `module_prefixes`),
and no unknown residual listener or global guard must be removed. Reload
clears matching `package.loaded` keys and re-runs `plugin/` and
`after/plugin/` scripts; check `reloaded`, `skipped`, `errors`,
`scripts_executed` and `warnings`. A script executing does not prove setup
ran or took effect because global guards may skip it.

Start a fresh experiment (clean restart) instead when:

- a prior module load failed (`lua_module_load_failed` /
  `loop or previous error loading module`), a dependency was missing and was
  just added, or initialization must run from clean globals including
  `vim.g.loaded_*` guards;
- `copy` mode source changed, reload reported `errors`, or leftover timers,
  autocommands or old closures make the instance state uncertain;
- a cold-start result is required. A fix that passes only after reload is
  not proven.

Never restart or bulk-clear modules in the user's working instance during
exploration; only the dedicated sandbox may be recreated, and restarting a
working instance requires explicit authorization.

## Observe an expected change within a deadline

Use a fresh per-round marker generated for that single edit instead of
re-reading an old value. Trigger one edit or call, then inspect read-only
state in later calls until this round's marker matches or an overall deadline
expires. Report the marker written for this round, the observed callback or
state, and the last observed value; count success only when this round's
marker was observed. On timeout report the failure with the last observed
value instead of treating an old marker as success, then clean up listeners,
temporary buffers and windows.

`vim.schedule` runs its callback on the main loop after the current call
returns: an immediate later read may already see the result, or one more
cross-call read may be needed. First-read success is allowed; never assume
the first read is final or replace the bounded wait with a fixed sleep.

An `on_lines` listener runs when buffer text changes. Attach it to a
temporary buffer, trigger one edit, and read the recorded marker from a
separate call; keep the listener scoped to that buffer and detach and delete
the buffer during cleanup. When the callback is disabled or never fires, the
bounded wait must fail and report the last observed value (possibly an older
round's marker).

`TextChanged` may fire at a different point than `on_lines` or a scheduled
callback in some flows. Whether that timing difference is a real ordering
guarantee or a race remains unresolved: record the observed event sequence
and values, and do not claim a reproduction or fix from timing alone.

For monitored Lua calls, read the original result with `execution_status`
using `execution_id` instead of resubmitting the code; for screen changes,
use `screen_wait` with a bounded `timeout_ms`.

## Exploratory verification

When no specific defect is known, follow `references/exploration.md`:
read the public contract and record a baseline first; keep an explicit budget
and planned coverage (normal, boundary, error, lifecycle); use a persistent
UI with `screen_wait` and probes rather than fixed delays; replay every
suspected anomaly twice from a clean instance and minimize steps while
re-verifying the original assertions; merge triggers that share one root
cause; trust cold start over reload; preserve unrelated baseline failures;
and report remaining untested behavior and cleanup. A visual preference
without a contract basis is not a defect, and a one-off unreproduced flicker
is an open question, not a confirmed fix.

## Regression tests

After a confirmed fix, convert the minimal reproduction into a project-owned
`mini.test` test that runs without MCP or the agent (see
`references/mini-test.md` and `references/regression.md`). Instantiate the
templates under `templates/` on demand without overwriting existing files. It
must fail on the old version for the original reason and pass on the fixed
version in a fresh process, and the full existing suite must show no new
failures.

## Joint debugging with non-Lua or sibling components

Use this flow when the plugin calls a same-repository CLI binary, a co-located
service/RPC backend or a separate compute component (including projects built
from `basic`+`library`, `cli`+`tui` or `agent`+`rpc`+UI compositions; the
project's .agents/rules/composition.md and ./docs/architecture.md describe the
component contracts). The sandbox isolates Neovim and Lua paths; it does not
compile sibling binaries or redirect global PATH.

1. **Build outside and before the sandbox.** Build the provider component in
   its own toolchain first and record the exact artifact path, build command,
   working directory and build identity (version output or binary sha256).
   Run the binary directly once on a sample input to establish a real
   baseline independent of Neovim. Never treat a demo default or mock script
   as the built artifact.
2. **Pass the explicit artifact path and cwd into sandbox config.** Sibling
   build directories outside the plugin root are not copied by plugin source
   copying and are not on runtimepath. Set the plugin's executable (or
   endpoint/socket) option to the explicit absolute host build path in the
   experiment's setup/init step, and pass cwd (for example a temporary fixture
   directory with synthetic files) and fixed arguments explicitly through
   setup options. Do not rely on ambient PATH: an older same-name binary on
   PATH is a test environment fault, not the component under test. Verify in
   Lua with exepath/resolve that the plugin's resolved executable is the exact
   artifact path recorded in step 1 before running behavior assertions.
3. **Keep stand-ins and real integration separate.** Stand-ins such as the
   project's scripts/mock_cli.lua or mock RPC/agent transports belong in fault
   experiments (bad JSON, sleep/timeout, ignore-term, crash). Never edit a
   stand-in to impersonate the real CLI or report mock-only runs as real
   integration evidence. Record real-binary checks and stand-in checks as
   separate rows.
4. **Assert across boundaries, not only in Lua state.**
   - Run the same input (including spaces and multi-byte UTF-8 characters)
     through the terminal binary, the plugin Lua API (exec_lua) and the editor
     command/UI. Compare semantic results (item lists/fields) and visible
     buffer/screen/focus state via persistent UI or probes.
   - Check stale-artifact and missing-artifact behavior explicitly: with a
     missing executable or an incompatible older build configured (via
     temporary setup override, never by deleting user build outputs), the
     plugin must surface an explicit terminal error (for example spawn_error,
     exit_error or invalid_output) and never fall back to mock data. Restore
     the real executable config and re-verify success.
   - For late results and ownership: superseded run A finishing after run B
     must not overwrite B's state or a closed panel; close restores source
     window/cursor and real typed keys land in the source buffer. Confirm late
     callbacks are invalidated rather than merely hidden.
5. **Own processes by handle, not by name.** Only the plugin/session's own
   spawned child handles may be cancelled or terminated by teardown. A
   pre-existing service or user process connected over a socket/port is never
   killed by plugin teardown or sandbox cleanup. Before sandbox destroy, verify
   plugin timers, pending request tables and child handles are closed and
   confirm direct child PIDs have exited at OS level. Then destroy the sandbox
   and verify process_reaped and directory_removed are both true. Missing
   tools, unbuilt binaries or unconfirmed child exit are reported unverified or
   blocked, never passed.
6. **Convert stable cross-boundary failures to native regressions.** Reproduce
   on two fresh sandbox instances first, then write mini.test cases into the
   project's tests/integration (or tests/ui for screen/focus behavior) that
   build or receive an explicit test artifact path and run via the project's
   scripts/test.lua without MCP or the agent.

## From live evidence to a regression

Use `debug_session` only after reading the live-debug references. A transient
fault captured with `events`, `keys`, `ui` and optional `errors` can be turned
into a reviewable draft with `action: "draft"`. Check `steps`, `step_events`,
`candidate_assertions` and `gaps`: gaps such as evicted records, raw input,
unmatched/recursive mappings or error-log commands block execution
(`draft_gaps_blocked`). Execute a gap-free draft with `debug_reproduce_issue`
by passing the exact draft steps and a `draft` confirmation object
(`session_id`, `draft_hash`, `config_digest` equal to the experiment plan's
current `trust_digest`, `confirm: true`). Confirmation/config/hash failures
happen before any step runs. Prove the original failure, fixed pass and
reverted failure; keep a normal-width or normal-input control passing on all
three versions, then destroy every experiment and report cleanup. For runtime
call/breakpoint evidence, keep only authorized files/variables, respect
`hook_conflict`/`source_changed` and verify the actual loaded source identity.

## Failure branches

- `confirmation_required`: stop after showing the new plan, report
  `trust_digest`,
  entry points, network setting and risks; do not run steps.
- `sandbox_start_failed`: report `stage`, message, `log_tail`, `cleanup`
  and `residual_pid`. Missing plugins from `lazy-lock.json` and the
  network-disabled evidence are listed explicitly instead of a generic
  startup failure.
- `orphan_cleanup_failed` / `orphan_candidate_rejected`: keep the candidate
  and report its reason (`service_alive`, `child_alive`, `*_pid_reused`,
  `invalid_record`, `unknown_record_version`, `missing_record`, `symlink`,
  `mount_boundary`, `record_incomplete`, `stale_candidate`,
  `permission_denied`, `digest_expired` or `unknown_candidate`); relist and
  retry only after the reported condition changes.
- `runner_missing`: use the degraded path described above and mark the
  coverage gap.
- Test `timeout`: completed cases are kept in `counts`; the run is
  incomplete and must be reported as such.
- Incomplete/empty/skipped run: `complete: false` or `status` of `incomplete`,
  `empty` or `skipped` is never a passing verification; report the reason and
  incomplete reasons, and keep partial skips separate from passes.
- `runner_invalid`: the selected `lua/mini/test.lua` is not one of the
  reviewed upstream files, or it changed or was shadowed after preflight; use
  the project's pinned `mini.nvim v0.18.0` file and report it separately from
  missing runners and zero passes (a child run rejection stays in the run
  result with `reason: "runner_invalid"`).
- Reload `errors`: fix or report the failing script; other modules and
  scripts still reloaded.
- Invalid key sequence: the step fails with the original sequence and later
  steps do not run.

## Reproducible failure trace

For a failure that needs offline review, explicitly plan and start a trace
on the experiment with `debug_trace_record` (`plan`, then `start` with
`confirm_trusted: true`, the returned `plan_id` and `trust_digest`), run the
reproducing steps, and call `stop`. Stop returns a validated private archive
(`package_id`, `package_path`, integrity and gaps); export it with
`nvim-pilot trace export` and open the self-contained HTML offline. Show the
plan warning that exported copies cannot be withdrawn after sharing. Text
frames are optional (`include_text_frames`), media is opt-in
(`include_media`), and revocation clears unpublished data; missing evidence
is displayed as a gap rather than inferred.

## Command output capture and guarded prompt recovery

Read `references/interaction-state.md` before driving a plugin command that
may pause. Capture non-interactive output with a bounded
`nvim_exec2(..., { output = true })` call instead of changing global message
options. For a known interactive update, preflight with `get_editor_state`,
then use monitored `exec_lua` or a directly submitted `lua`/`command` step
with `auto_dismiss: true`. Experiment dismissal requires a persistent or explicit `agent_tty` backend, a
fresh baseline without an existing prompt and a direct step; recorded drafts reject the field with
`draft_auto_dismiss_forbidden`. Report the step `action` evidence and verify
the next confirmation selector stays unanswered. Exercise manual Enter, a
second prompt, a timer switching prompts, revocation, cancellation, timeout
and reconnect; none may send extra input. Never use `keys` steps to emulate
automatic dismissal.

## Output

- Experiment ID, mode, plugin source (`copy` or `link`), PID, private root
  and `isolation_not_guaranteed`.
- Plugin revision (commit or diff summary) before and after.
- Test counts, failure names, exit code, report path, `run_id`, `status`,
  `complete`, `reason`, incomplete reasons, skips, notes and any timeout.
- Reload `reloaded`, `skipped` and `errors`.
- Assertions with expected and actual values.
- Cleanup result and residual processes/directories.

## Limits

- The sandbox is a copy or a link, not a permission boundary; it cannot
  observe state that exists only in the working instance.
- `user_config` plugins need host data (`seed_data_from` copies into the
  private XDG data directory; `data_dirs` adds search paths in place, not
  read-only).
- Screen snapshots cover the main grid only; they are not pixel rendering.
- Do not claim a fix when the assertion was not run or the experiment could
  not be created.


## Minimal reproduction and permanent regression

When a failing behavior is already captured as a complete step sequence (or a
gap-free `debug_session` draft reviewed by the user), use
`debug_reduce_repro` before writing a regression test:

1. Call `action: "plan"` with `source` (`recording` with `session_id` and
   `draft_hash`, or `independent` with complete `steps`), the confirmed
   `experiment_id` (or a reviewed `spec` with `confirm_trusted` and
   `trust_digest`), optional `control_steps`, `policy` and `budget`. `plan`
   is read-only and returns `plan_id`, `plan_digest`, `locked_steps`,
   `allowed_groups` and the resolved budget. Review the allowed groups,
   dependencies and output preview before starting.
2. Call `action: "start"` with `confirm: true`, `plan_id` and `plan_digest`.
   Changing steps, policy, budget, configuration files or draft content after
   planning requires a new plan; old confirmations return
   `confirmation_required` or `configuration_changed`. Each trial creates a
   fresh sandbox and XDG directory. Never treat an unreviewed shell, network,
   external write or hardware action as a step; planning rejects those.
3. Poll `action: "status"` with `job_id`; `action: "cancel"` is idempotent and
   releases the active child. Locked/observation steps and dependency edges
   are never deleted. A deletion is accepted only when two fresh trials keep
   the frozen signature; a different assertion, location, actual value or
   exception is OTHER, never SAME, and mixed results are FLAKY. Budget
   exhaustion returns `best_so_far`/unfinished work, never a proven result.
4. `action: "export"` returns a redacted patch with the generated
   `tests/test_*.lua`, `minimal_init.lua` and `run_regression.lua` (plus
   `extra_tests` variants), and a versioned record usable by trace viewer.
   Without `write: true` nothing is written. Writing requires `project_root`
   and an `output_dir` inside it, preserves existing entry files, refuses
   symlink escapes and never overwrites user-edited files (it reports
   `write_conflict` with the patch and conflict paths).

The generated regression runs offline with no MCP server:
`nvim --headless -u NONE -i NONE -n -l tests/run_regression.lua` with local
`NVIM_PLUGIN_DEPS`. It exits 0 on pass, 1 when the expected assertion fails,
3 when blocked (missing dependency/plugin outside project) and 4 for invalid
test input. Review the generated patch before committing; claim a fix only
after the original, fixed and reverted trees produce matching results.

## UI-driven plugin verification

After the baseline tests, verify visible plugin behavior with complete screen
frames rather than a fixed delay:

1. Create the experiment with `ui_backend: "persistent"` and explicit
   `cols`/`rows` when the plugin reacts to UI size or popup placement. Read
   the first `screen` frame, then drive it with `keys`/`lua` steps and wait
   with `screen_wait` for the target text, a next refresh, a change from a
   named baseline frame, or an idle period. Use `screen_diff` to report
   changed rows/size/cursor/mode and `screen_assert` for composed assertions
   including current-page floating windows (`floats` probe, border/relative
   geometry, occlusion). A failed assertion reports actual/expected and ends
   the run before later edits; a stale frame requires a new baseline.
2. Keep old temporary `screen`, Lua `wait`, snapshots and existing step
   arguments working; do not make new fields mandatory. Do not attach a UI to
   the working instance for verification. Only if live diagnosis is explicitly
   requested should `debug_ui` be used, and only after the user confirms the
   exact target, permissions and finite TTL through the local `nvim-pilot.ui`
   prompt. A revoked/expired/disconnected grant stops input immediately; never
   use `exec_lua` to work around an authorization refusal.
3. Run the same fixture in the two supported modes when terminal behavior
   matters: native `persistent` for grid/floating-window assertions, and an
   explicit `agent_tty` experiment for terminal TUI checks. `agent_tty` needs
   the separately installed released CLI; show its plan, capability
   availability, transcript warning and digest, and require
   `confirm_trusted: true` with the matching `trust_digest`. Missing CLI,
   renderer or media capability is reported with its reason and never falls
   back to another backend. On `cli_missing` or version failure, show the
   returned `remediation.command` (`npm install -g agent-tty@0.5.0`) and ask
   the user before installing; never run install commands yourself. Use
   `observe_terminal`, `capture`, `read_image`, `export_recording`,
   `read_media` and `recover` through the independent control path; never
   retry uncertain input automatically and recover only by sending one
   selected control key. A resize mismatch returns both snapshot and RPC
   evidence and makes visual assertions fail.
4. Use `debug_check_health` summary to locate plugin loading, messages and
   real report errors; missing lazy.nvim or deferred loading is not reported
   as a load failure.

Read `references/ui-automation.md` for the shared scenario and recovery
contract. When driving the UI:

- Choose the backend from the task and capability declaration: `persistent`
  for grid/floating windows and colors; `temporary` only for legacy one-shot
  sampling; `agent_tty` only explicitly for terminal TUI checks with its plan
  confirmation. Report missing CLI/renderer/media reasons and any returned
  `remediation` instead of substituting another backend; ask the user before
  installing a missing CLI.
- Use optional read-only locators for window/buffer/filetype/float/focus checks
  before keys or assertions; zero matches wait within the step deadline,
  multiple matches return candidates and failed locators perform no input.
  Failures expose `failure_context`, source locations only inside authorized
  experiment files, and explicit event gaps without inferred causality.
- Prefer one `run` with ordered `keys`, `screen_wait`, `screen_diff` and
  `screen_assert` steps; stop at the first failure (`failed_index`) and never
  replace conditional waits with fixed sleeps. Use `step:N` references for
  frames produced earlier in the same run; forward, non-frame and cross-batch
  references are rejected.
- Verify wide characters, combining marks, emoji and Nerd Font icons with
  `region` reads and literal `text_at` at preset display columns, and dynamic
  text with per-line `pattern` waits/assertions. Keep the legacy single-cell
  `line`/`col` semantics intact.
- Read structured results from `structuredContent` (same object as the JSON
  text block) when available; old clients keep parsing text. Subscribe to
  `nvim://sandbox/{id}/screen` on demand, re-read after each coalesced
  notification, keep a fixed failed frame via its `frames/{frame_id}` URI, and
  unsubscribe/cleanup experiments after the verification. Fixed frames are not
  subscribable.

## Sandbox step budgets, timeouts and compact responses

- Use `compact: true` on routine `debug_sandbox` `create` and `run` calls to
  avoid duplicated capability/plan and failure-context blocks. Omit `compact`
  or use `action: "plan"` when you need the full plan or full failure policy
  text. Old callers omitting `compact` keep the full response shape.
- A timed-out write Lua step (`status: "timeout"`, `error_type:
  "step_timeout"`, `quarantined: true`) may still be running and may have
  applied side effects. Do not retry it, do not send `<CR>`, and do not start
  another write batch: further writes are refused with
  `experiment_quarantined` while read-only `query`/`assert` probes and
  `destroy` remain available. Recover with `destroy` and a fresh sandbox
  (or re-run writes only after the timed-out operation has demonstrably
  returned its terminal result on the same sandbox instance).
- Distinguish `syntax_error` (`executed: false`, `side_effects: "none"`) and
  `runtime_error` (`executed: true`, `line`, `traceback`, `side_effects:
  "possible"`) from `return_value_not_encodable` (return JSON-encodable data
  only; shared non-cyclic subtables are fine) from `assertion_failed`
  (`step.status: "failed"`, `verdict: "fail"`). On failure `run.messages` and
  `failure_context.lua_messages` contain only this run/step's new message
  blocks in chronological order; a quiet success has `run.messages: []`.
