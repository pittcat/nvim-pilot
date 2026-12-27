# From discovery to native regression

Chaos discovery is not complete until a stable failure becomes a deterministic
project-native test that runs without the agent or MCP. Follow
`nvim-plugin-dev` and its `references/regression.md` for the shared
double-version rules, and apply these chaos-specific requirements.

## 1. Freeze and replay

1. Freeze the failing assertion, its location and the actual observed value.
   Do not weaken or move the assertion while replaying.
2. Replay the same sequence in at least two fresh instances (cold start).
   Require the same failure at the same assertion/location/value to mark it
   stable. Mixed pass/fail is `flaky`; a different assertion/location/value is
   another failure, not the same one. Never treat a startup/load error as a
   detected behavior failure.
3. Minimize by changing one action at a time before/after the interference
   point, rerunning the original assertion. Keep the shortest sequence that
   still fails. Remove unrelated baseline steps only after confirming they
   are unnecessary.

## 2. `debug_reduce_repro` flow

For a complete, supported step sequence (or a gap-free reviewed
`debug_session` draft):

1. Call `debug_reduce_repro` `action: "plan"` with the source
   (`recording` + `session_id`/`draft_hash`, or `independent` + `steps`), the
   confirmed `experiment_id`/reviewed spec, optional `control_steps`, `policy`
   and `budget`. Review `locked_steps`, `allowed_groups` and resolved budget.
2. Call `action: "start"` with `confirm: true`, matching `plan_id` and
   `plan_digest`. Re-plan if steps, policy, budget, configuration or draft
   changed. Each trial uses a fresh sandbox and XDG directory.
3. Poll `action: "status"`; `cancel` is idempotent. A step is deleted only
   when two fresh trials keep the frozen signature. Budget exhaustion returns
   `best_so_far`/unfinished work, never `proven`; preserve the shortest
   verified sequence and report what remains unminimized.
4. `action: "export"` previews a redacted patch containing
   `tests/test_*.lua`, `tests/minimal_init.lua`, `tests/run_regression.lua`
   (and declared variants) plus a versioned record. Writing requires explicit
   `write: true` with authorized `project_root`/`output_dir` inside it;
   symlink escapes and overwriting user-edited files are refused
   (`write_conflict`), existing entry files are preserved.

Async events that cannot be expressed in the generic replay are fixed into
the project's `tests/support/` or local mock fixture with explicit event
barriers (see `references/evidence.md`). Do not use fixed sleeps to guess
timing in the exported regression.

## 3. Adapt to the project's native suite

- The exported standalone script is not collected by default. Adapt its
  offline assertion into the project's existing `tests/{unit,integration,ui}/
  test_*.lua` using `mini.test` and the existing entry
  (`nvim-pilot test --suite all --json` or the original grouped command).
- Keep the original failure criterion and assertion identity. Do not replace
  it with a version check, a tautology or a private-variable-only assertion
  when a user-visible result is the contract.
- Place stable regressions by behavior: pure logic under `unit`, child
  Neovim/state/lifecycle under `integration`, screen/key observations under
  `ui`. Preserve existing tests and user files; add a new file/case with a
  unique name when a same-named test exists. Never overwrite user tests.
- For a generated project, `tests/scenarios/chaos.json` must list the adapted
  case under its layer(s). Confirm the target case is actually collected and
  executed and has the expected result in the native report; a suite exit code
  alone does not prove it ran.
- Keep real screen/focus/key evidence requirements in the scenario/MCP
  interactive check. Offline window/buffer assertions complement but do not
  replace a claimed screen conclusion; list the visual gap explicitly.

## 4. Prove old fail and fixed pass

1. Apply the same adapted test file(s) to an untouched defective copy and a
   fixed copy. Compare test/helper hashes before scoring.
2. On the defective copy the target case must fail with the original
   assertion/location/value; on the fixed copy it must pass. Both sides run in
   fresh processes with local offline dependencies (`NVIM_PLUGIN_DEPS` or the
   project's `tests/minimal_init.lua`) and no MCP/agent/network.
3. Run the full existing suite on both sides and confirm no new failures
   (preserve pre-existing failures and report them). Repeat the target case
   across fresh processes to check stability.
4. Revert/cherry-pick the defect separately for multiple findings and confirm
   only the matching test fails. Restore the implementation and rerun the same
   test without edits; claim completion only after this pass.
