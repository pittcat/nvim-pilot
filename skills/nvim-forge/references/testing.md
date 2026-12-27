# Testing rules and reports

## Generated interactive testing guidance

All six templates generate `.agents/rules/testing.md` and
`.agents/rules/debugging.md`; `AGENTS.md` and `CLAUDE.md` link to the local
rules. The rules cover choosing between native mini.test suites and real
terminal reproduction, reproducing before fixing, sending real keys, bounded
waits with hit-enter handling, isolated runs and separate result reporting.
All six templates generate `tests/scenarios/chaos.md` and
`tests/scenarios/chaos.json` with seven-layer criteria, normal/fault/
insufficient-evidence expectations and collected offline cases; `tui` also
generates the normal `tests/scenarios/panel.md` and `agent` generates
`tests/scenarios/stream.md`. Local stand-ins (for example `scripts/mock_cli.lua`,
`scripts/mock_agent_cli.lua`, `scripts/mock_rpc_server.lua` and
`tests/support/barrier_transport.lua`) accept only predefined local modes;
fault switches exist only in test assets. CI runs fixed native cases only;
Agent chaos exploration is triggered separately. Older projects may still
contain a historical `.agents/rules/interactive-testing.md` file or no chaos
scenarios; `init` leaves differing rule files untouched, fills missing chaos
assets without overwriting user tests, and preserves the existing suite.

- Generated projects never require an optional terminal automation tool: the
  native `scripts/test.lua` suites and smoke checks stay mandatory and must
  work with `--no-mcp` and without any optional tool.
- Start a terminal check in a fresh isolated development instance from the
  project root (`nvim -l scripts/dev.lua`) with synthetic data only; never
  operate a user's working Neovim instance. Read the current screen before
  each input, send `Enter` only for a visible hit-enter prompt, and bound every
  wait with a timeout rather than fixed sleeps, command echo or direct Lua
  callbacks.
- When an authorized client connects and the upstream `nvim-plugin-dev` skill
  is installed, it owns automation, authorization, observation and cleanup
  details; follow the installed skill. Otherwise perform the same scenario
  steps manually in a real terminal. Do not install tools or change client
  configuration implicitly.
- Clean up on success, failure, timeout and cancellation: close the UI, exit
  Neovim normally, remove only this run's created resources and verify no
  child Neovim process or temporary `nvim-forge-dev-*` sandbox remains. Never
  commit raw terminal recordings or credentials.
- Report native tests, interactive checks, MCP/automation checks and cleanup
  separately; a pass needs observed evidence, missing tools or unavailable
  automation are unverified, and one passing row never offsets a failing row.
- Screenshot baselines are never updated automatically; keep explicit
  `NVIM_FORGE_UPDATE_SCREENSHOTS=1` updates and the project's screenshot rules.

## Native test workflow

- Framework: `mini.test` from pinned `mini-nvim` v0.18.0 (Lux test dependency).
- Layers: `tests/unit/test_*.lua` (pure logic), `tests/integration/test_*.lua`
  (child Neovim commands/state/health/transports), `tests/ui/test_*.lua`
  (child screen + keys + reference screenshot). `library` also has standalone
  `tests/pure_lua_spec.lua` (Lua 5.1 + LuaJIT via `nvim -l`).
- Native entry `scripts/test.lua`:
  `nvim --headless --clean -u tests/minimal_init.lua -l scripts/test.lua --suite smoke|unit|integration|ui|all [--report PATH]`.
  `--suite smoke` runs `tests/smoke.lua` and requires the explicit `smoke: ok`
  marker; `all` remains the mini.test unit/integration/UI set. Exit codes:
  `0` pass, `1` failure/empty/missing marker, `2` invalid args, `3` missing
  mini.test or target runtime profile. It resolves project root from its own
  path (works from any cwd).
- Forge `test` parses the `nvim-forge.test/v1` report; reports case counts only
  when a valid report exists (`fine_grained_cases`), never invents counts for
  missing/invalid reports; empty cases/missing report/timeout/failure -> exit 4.
  Skipped cases are tracked via wrapped `MiniTest.skip`.
- Forge `test --suite smoke` runs `tests/smoke.lua` directly in runtime-only
  isolation and returns `nvim-forge.smoke/v1` data with `marker: "smoke: ok"`.
  It succeeds without `mini.nvim` when runtime dependencies are present;
  missing `morph.nvim` in `tui` or a missing target profile exits 3 with the
  `lx sync --lua-version 5.1` hint, and assertion failure/abnormal exit/empty
  output exits 4.
- `tests/minimal_init.lua`/`scripts/lib/dependencies.lua` restrict loading to
  `.lux/5.1` (plus `test_dependencies/5.1` for mini.test), exclude project
  snapshots/build deps, disable user plugin loading (`noloadplugins`,
  restricted runtimepath/packpath/Lua paths) and source project plugin entries
  once. Dev/smoke set `NVIM_FORGE_RUNTIME_ONLY=1`; native commands use
  `--clean`. `nvim-forge sync` is the explicit dependency step; `new`/`init`
  never sync silently.
- Failure gates: injected failing case, skipped case, timeout killing process
  tree and cleaning sandbox, missing test dependency -> environment error,
  missing required tools in `check`, missing optional tools warnings, UI baseline
  mismatch/no overwrite.
- `--keep-artifacts` preserves `runner-report.json` and `test.log` in the
  sandbox; otherwise sandbox is cleaned and failure details appear in
  diagnostics/JSON.

## Safe headless validation checks

Ad-hoc headless checks must end explicitly on both success and failure. Use a
wrapper that protects loading and execution, writes errors to stderr and exits
with `cquit 1`; on success it runs `qa!`:

```lua
local script = _G.arg and _G.arg[1]
local ok, err = pcall(function()
  assert(script, "missing script path argument")
  local chunk, load_err = loadfile(script)
  if not chunk then error(load_err, 0) end
  return chunk()
end)
if ok then
  vim.cmd("qa!")
else
  io.stderr:write("headless validation failed: " .. tostring(err) .. "\n")
  io.stderr:flush()
  vim.cmd("cquit 1")
end
```

Run `nvim --headless --clean -u tests/minimal_init.lua -l wrapper.lua <script.lua>`
from an outer process with explicit argv, cwd, minimal env, its own process
group and a timeout. A normal script returns 0; load errors and assertion
errors exit non-zero promptly while keeping the `file:line` location in stderr.
On timeout terminate the process group first, then bounded force-kill and wait
for reaping, and finally remove only this run's temporary directory. Check
that no wrapper, child Neovim or temp directory from the run remains; an
unrelated working Neovim instance must stay alive.
