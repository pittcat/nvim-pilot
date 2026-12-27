# Evidence, verdicts and cleanup

## Required evidence record

For every variant record at least:

- **Identity:** stable variant ID, template/plugin, plugin revision (commit or
  diff summary), experiment ID/mode (`copy`/`link`), PID/private root when
  available, environment (Neovim/Lua/tool versions), initial editor state.
- **Selection:** seed and the input-selection rule; a seed only reproduces
  which inputs/combinations were chosen and never controls async timing or
  event order.
- **Sequence:** actual actions in order (keys/commands/lua), mode, and the
  final buffer/window that received input.
- **Expected vs observed:** the falsifiable assertion, the observed value(s),
  the first failure step/index, and any forbidden changes that occurred.
- **Evidence pointers:** current frame ID after the operation (not a stale
  frame), query/assert result, window/buffer IDs, request IDs, event arrival
  order, callback counts, report case names, file/line of first failure.
- **Consumption:** variants used, steps used, elapsed exploration time,
  cleanup time and unfinished items when budget stops the run.
- **Cleanup:** experiment destroy receipt (`process_reaped`,
  `directory_removed`), residual PIDs/directories or reason cleanup could not
  be confirmed.

Keep logs to synthetic input, relative project paths and redacted summaries.
Never record credentials or host absolute paths.

## Three expected-result samples

For every scenario/cell define and report three cases separately:

1. **Normal (pass):** baseline or fixed implementation completes the action
   sequence, the assertion passes on a current observation and cleanup is
   confirmed.
2. **Fault (fail):** at a named step, the observed value violates the
   assertion (for example text appears in the wrong buffer, a late chunk
   changes the new session, a duplicate callback fires or a resource is left
   behind). The first failing step, expected and actual values are recorded;
   process exit code zero or no Lua error does not turn it into a pass.
3. **Insufficient evidence (unverified/blocked):** the event was never
   delivered, the observation frame is stale, authorization/dependency is
   missing, the cancellation window was missed or the budget/cleanup evidence
   is incomplete. The item stays in the applicable denominator as
   `unverified`/`blocked`; never count it as pass or `not_applicable`.

## Explicit async event barriers

For streaming and RPC scenarios, use an event barrier or controllable local
stand-in instead of fixed sleeps:

- Fixture/test double exposes when a phase is ready and lets the test release
  the next event (first chunk, cancel acknowledgement, next request, old data
  delivery). Tests wait on a bounded condition or barrier release, not on
  guessed wall-clock intervals.
- The stand-in accepts only predefined local fault modes; unknown modes are
  rejected. Fault switches exist only in test assets/mock scripts, not in
  production plugin code or normal configuration.
- Normal mode remains a control test. A fault mode that never delivers its
  event produces `unverified`, not a failed detection.
- Record the actual event arrival order and request IDs. Do not infer
  causality from timing alone.

## Verdicts

| Verdict | Meaning |
|---|---|
| `pass` | Frozen assertion passes on a current observation with valid evidence and cleanup |
| `fail` | Observable behavior violates the stated contract; first failure preserved |
| `flaky` | Mixed results across fresh trials (e.g. one pass and one fail) |
| `blocked` | Cannot execute/observe due to missing tool, dependency, authorization or cleanup proof |
| `unverified` | Required condition/evidence was not obtained (missed window, event not delivered, stale frame) |
| `not_run` | Budget/round stopped before execution; reason recorded |
| `not_applicable` | Capability genuinely absent, with explicit basis |

A timeout is a plugin failure only when the plugin explicitly promises a
deadline and the observation is valid. Missing tools, missed cancellation
windows, stale frames and untrustworthy evidence are never passes. Mixed
results are marked `flaky`; other unexpected errors are recorded separately
and do not replace the first failure. Cleanup status is always reported in its
own field, never folded into the behavior verdict.

## Resource and memory evidence

- Sample resources at warm baseline (after one warm-up cycle), operation
  peak and post-cleanup steady state; compare counts by ownership (window,
  buffer, command, keymap, autocmd, subscription, timer, subprocess, pipe,
  handle).
- Prove process exit with OS-level evidence (`kill(pid, 0) == nil` or an
  external exit record), not only Lua status fields.
- For memory, record post-GC trend over several rounds with a control group;
  a single RSS increase is only a clue. Pure Lua modules can use weak tables
  focused on a released input object to verify no long-lived retention.

## Cleanup

Destroy every experiment you created and confirm `process_reaped` and
`directory_removed`. If cleanup fails, keep the residual PID/directory and
report it with an owned recovery hint; never use broad process-name kills or
delete unrelated directories. Stop operations whose authorization has expired
or whose cleanup cannot be confirmed and report the gap.
