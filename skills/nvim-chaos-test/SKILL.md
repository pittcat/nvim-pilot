---
name: nvim-chaos-test
description: Explore a Neovim plugin with bounded, behavior-driven chaos testing in an isolated sandbox. Use when the user asks for "chaos testing" of a plugin, wants abnormal input/lifecycle/protocol/error interference checked, needs reproducible evidence through MCP, or wants a discovered failure converted into a deterministic project-native mini.test regression.
---

# Plugin chaos testing

Use this workflow when the user asks to chaos-test a Neovim plugin. A plugin
may be a generated nvim-forge project or an ordinary plugin; templates provide
starting scenarios and criteria, never a migration requirement.

Read `references/connection-safety.md` before touching any instance, and
`references/connection-operations.md` before remote, quickfix, review or
temporary observation work. Reuse the isolation, authorization, observation and
cleanup rules of the companion `nvim-plugin-dev` skill; this skill plans the
test variants and decides what counts as a failure, while `nvim-plugin-dev`
owns the concrete MCP experiment lifecycle when it is installed.

## Read by capability

| Situation | Read |
|---|---|
| Choosing operations for a plugin's capability | `references/capabilities.md` |
| Applying the seven layers, coverage gates and summary rules | `references/seven-layers.md` |
| Forge template scenario, criteria, fixture and test paths | `references/templates.md` |
| Recording evidence, ordering async events, verdicts and cleanup | `references/evidence.md` |
| Replaying, reducing and converting a failure into a regression | `references/regression.md` |
| Persistent Grid frames, floating windows, focus and resize | `references/ui-automation.md` |

## Non-negotiable rules

1. **Select by capability.** Read the plugin's docs, entry points, tests,
   `tests/scenarios/`, fixtures and relevant source. List capabilities,
   evidence locations, risks, expected behavior and observation channels.
   One plugin may match several rows of `references/capabilities.md`.
2. **Baseline first.** Run the normal flow before any interference. Change
   one condition at a time; combine operations only after recording the first
   result. A baseline failure is reported separately from chaos findings.
3. **Bound every exploration.** Default per-round budgets: at most 20 variants,
   30 steps per variant, 5 minutes for the exploration including replay and
   minimization, plus cleanup time. Record actual consumption, unfinished
   items and seeds. Seeds only reproduce input selection, never timing.
   Repeated stress runs are opt-in and never part of default CI.
4. **Evidence must be reviewable.** Record plugin revision, environment,
   initial state, seed, actual action order, event arrival order, expected
   versus observed values, first failure and cleanup result. Use explicit
   event barriers or condition waits for asynchronous flows; fixed sleeps are
   not proof of ordering. An async reproduction requires controllable event
   order.
5. **Discover, reproduce, then regress.** A finding becomes stable only after
   two fresh instances fail the same frozen assertion at the same location
   with the same actual value. Mixed results are `flaky`; other errors are
   `blocked`/`unverified`, never a pass. Convert a stable failure to a
   project-native deterministic test (see `references/regression.md`), then
   prove it fails on the defect for the original reason and passes after the
   fix without changing the test.
6. **Isolate and respect trust.** Use a plugin copy, temporary HOME/XDG,
   synthetic data and local stand-ins. Never operate the user's working
   Neovim, real services or user files. Keep existing trust confirmation;
   process/directory isolation cannot stop arbitrary plugin code from external
   access, so block high-risk experiments that cannot be constrained.
7. **Report actual state.** Distinguish `not_applicable` (capability genuinely
   absent, with basis) from `undetermined`/`unverified` (missing dependency,
   authorization, observation, budget or cleanup proof). Only a confirmed
   absent capability may be excluded from the applicable denominator. Report
   coverage and pass rate separately and never claim seven-layer pass while
   an applicable item is unverified.

## Workflow

1. **Inventory.** Produce the capability list and a round manifest. Each
   variant has a stable ID, source (scenario/test/contract row), precondition,
   actions, interference point, falsifiable assertion, observation channel,
   cleanup condition and budget. Falsifiable expectations are written before
   execution and include at least one user/caller-visible assertion: a Lua
   error-free run or exit code zero is not success when observable behavior
   violates the contract. When docs and implementation disagree, keep both
   as evidence; speculative product behavior stays pending confirmation and
   never becomes a CI assertion.
2. **Establish baseline.** Run the normal scenario (and existing native tests
   when available) in a fresh isolated experiment. Record revision, initial
   state and observation.
3. **Explore.** Plan and confirm an experiment per the companion
   `nvim-plugin-dev` flow: `debug_sandbox` `plan` → `confirm_trusted` +
   `trust_digest` → `create` (`copy` default) → `run`/`reproduce` → observe →
   `destroy`. Use a persistent Grid for screen/focus/content observations and
   combine with editor state queries. Choose `agent_tty` explicitly only when
   real terminal behavior is the subject, follow its capability/remediation
   limits and never substitute it silently. Protocol/interference scenarios
   are produced by the project's local fixtures; never inject faults into the
   Pilot MCP connection itself.
4. **Check recovery and delayed side effects.** Cover initialization,
   supported reload/recreate, destroy and reuse; after an environment fault is
   cleared run the normal path again. Sample resources at warm baseline,
   operation peak and post-cleanup steady state; attribute processes, timers,
   listeners and handles by ownership. For memory, record post-GC trends over
   multiple rounds with a control group; a single RSS increase is only a clue.
   Pure Lua can use weak references to show released inputs are not retained.
5. **Minimize and reproduce.** Prioritize data corruption, cross-request
   contamination and loss of editing ability. When an anomaly appears, change
   one action before/after the interference point. Freeze the failing
   assertion, location and observed value; replay twice in new instances. When
   no anomaly appears, cover a remaining capability combination instead.
   Follow `references/regression.md` for `debug_reduce_repro` and native test
   conversion. Keep visual assertions that cannot be proven offline in the
   MCP interactive scenario with their evidence requirement; never replace a
   screen conclusion with an internal variable assertion.
6. **Report and clean up.** Report each variant as one of `pass`, `fail`,
   `flaky`, `blocked`, `unverified` or `not_run` (with reason); cleanup state
   is a separate field. Cite existing test report case names and results;
   verify the target regression was actually collected and executed, because
   a suite exit code alone does not prove it ran. Destroy every experiment
   you created and confirm `cleanup.process_reaped` and
   `cleanup.directory_removed`. Keep logs to synthetic input, relative paths
   and redacted summaries.

## Stop conditions

Stop the affected operation and report the gap when authorization is missing
or invalid, when the required observation cannot be made, or when cleanup
cannot be confirmed. Never convert a timeout, a missed cancellation window, an
old frame, missing tooling or an unconfirmed cleanup into a pass. A timeout is
a plugin failure only when the plugin contract promises a deadline and the
observation is valid. Never auto-install optional tools or weaken the trust
digest.

## Output

- Revision, environment, sandbox/experiment identity, mode, source and flags.
- Capability inventory and round manifest with stable IDs and budgets.
- Per-variant result and evidence: expected vs observed, event order, first
  failure, actual consumption, unfinished items and seed.
- Seven-layer summary per template when using a Forge project: applicable,
  verified, failed, undetermined and `not_applicable` counts with evidence.
  For composed/multi-component projects, also give per-capability/component
  and cross-boundary seven-layer summaries (see `references/seven-layers.md`
  and `references/capabilities.md` cross-boundary sections, grounded in
  .agents/rules/composition.md and ./docs/architecture.md), including old
  response races, close/focus loss and process residue after exit. Never
  change the recorded base template ID or mark unrun real-binary checks passed
  on mock-only evidence.
- Target regression file/case name, collection check, old-version failure and
  fixed-version pass results; visual/interactive gaps listed separately.
- Cleanup receipt and any residual process/directory.
