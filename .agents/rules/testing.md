# Testing rules — nvim-cockpit

## Shared sync, isolation and test rules

- Run `lx sync --lua-version 5.1` explicitly before full mini.test suites; the
  generator never installs dependencies silently. Only `.lux/5.1` and its
  `test_dependencies/5.1` subtree are loaded. Dev/smoke use runtime
  dependencies only; mini.test adds test dependencies. Build dependencies and
  the project's own `.lux` snapshot are never on the search path.
- Native Neovim commands use `--clean` before `-u`/`-l` so user plugins and
  user config cannot affect results. `tests/minimal_init.lua` restricts
  `runtimepath`, `packpath` and Lua paths, disables plugin auto-loading, and
  sources project `plugin/*.lua` once so commands are not registered twice.
- Smoke (`tests/smoke.lua`) is dependency-light and must print the explicit
  `smoke: ok` completion marker; an exit 0 with empty output is a failure.
  `nvim-forge test --suite smoke` runs this entry directly and reports
  `nvim-forge.smoke/v1`. `suite all` remains the full mini.test unit,
  integration and UI set.
- Missing `morph.nvim` in `tui` is a runtime dependency error (exit 3) with a
  `lx sync --lua-version 5.1` hint. Missing `mini.nvim` for full suites is an
  environment error (exit 3). Assertion failures, abnormal termination, invalid
  or empty mini.test JSON reports and timeouts fail (exit 4), never pass.
- For user-visible commands, messages, windows, key handling, focus or screen
  layout changes, native assertions remain mandatory and must work without any
  optional tool. Reproduce the behavior with real input in a fresh isolated
  development instance and re-observe the current screen before reporting an
  interactive pass. Upstream skills, when installed and authorized,
  may own automation details; never make them required. When adopting an older
  project, preserve user scripts and merge template migration differences
  manually instead of overwriting them.


## Test stack

- `mini.test` is the default Neovim test framework. It is installed as a
  **pinned Lux test dependency** (`.lux/5.1/test_dependencies/...`) through
  `lx sync --lua-version 5.1`; no global installation is required.
- The native entry is `scripts/test.lua`; Forge CLI `test` only wraps it.
- Test layers and directories:
  - `tests/unit/test_*.lua`: pure logic in the isolated Neovim LuaJIT host.
  - `tests/integration/test_*.lua`: commands/buffers/windows/autocmds/health
    via a real child Neovim (`MiniTest.new_child_neovim()`).
  - `tests/ui/test_*.lua`: real child screen snapshots and key interactions.

## Native commands (project root, no nvim-forge needed)

```bash
lx sync --lua-version 5.1
nvim --headless -u tests/minimal_init.lua -l scripts/test.lua --suite unit
nvim --headless -u tests/minimal_init.lua -l scripts/test.lua --suite integration
nvim --headless -u tests/minimal_init.lua -l scripts/test.lua --suite ui
nvim --headless -u tests/minimal_init.lua -l scripts/test.lua --suite all \
  --report /tmp/nvim_cockpit-report.json
```

- `tests/minimal_init.lua` resolves the project root from its own path,
  prepends it to `runtimepath`, explicitly sources `plugin/*.lua`, disables
  swap/shada, and prepends Lux runtime + test dependency patterns from the
  project tree (skipping the `.lux` snapshot of this project).
- The runner exits non-zero on failures, invalid arguments, or missing
  `mini.test`. Empty test sets are failures, never passes.
- `--report PATH` writes JSON: `protocol`, `runner`, `suite`, per-case
  `{name, file, suite, state, fails, notes}`, `counts`, `suites`, `duration_ms`,
  `exit_code`. States are `passed`, `failed`, `skipped`.
- A fast smoke check without mini.test remains:
  `nvim --headless -u tests/minimal_init.lua -c "luafile tests/smoke.lua" -c "qa!"`.

## UI screenshots

- Reference file: `tests/screenshots/status_ui.txt` (committed).
- Normal runs compare against the baseline and fail on mismatch without
  overwriting it. Missing baselines are also a failure.
- Update intentionally and explicitly:
  ```bash
  NVIM_FORGE_UPDATE_SCREENSHOTS=1 nvim --headless -u tests/minimal_init.lua -l scripts/test.lua --suite ui
  ```
- Screenshots ignore highlight attributes (`ignore_attr = true`) and use the
  stable 80x24 child screen with `laststatus=0`, `showcmd=false`, `ruler=false`,
  `number=false`, so they are font- and colorscheme-independent.

## Writing tests

- Test both success and failure paths; assert observable results (return values,
  command registration, notifications, buffer lines, cursor, screen text).
- Use child Neovim for stateful/UI checks and always stop it in `post_case`,
  asserting `child.is_running() == false`.
- Restore any monkey-patched globals in child processes; keep tests isolated
  from user config, cwd and network.
- Every failure must propagate to the process exit code; never skip required
  assertions or treat partial results as success.
- For command output, notifications, key handling, floating windows or screen
  layout changes, reproduce in a fresh isolated development instance with real
  keys and re-observe the current screen; native mini.test assertions remain
  mandatory.
