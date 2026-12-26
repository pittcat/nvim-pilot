# Architecture rules — nvim-cockpit

## Module boundaries

- `lua/nvim_cockpit/config.lua`: owns default options (enabled, prefix,
  targets, reload, blackbox), type/key validation and merging. It must not
  register commands or mutate global state.
- `lua/nvim_cockpit/init.lua`: owns public API (`setup`, `status`, `show`,
  `reload`, `watch`, `freeze`, `resume`, `export`, `open`, `toggle`, `close`,
  `shutdown`) and in-memory state. Returns the module table.
- `lua/nvim_cockpit/events.lua`, `blackbox.lua`, `ring.lua`, `export.lua`,
  `scheduler.lua`, `runs.lua`: event normalization/redaction, bounded recorded
  storage and export, debounce/generation checks and run records.
- `lua/nvim_cockpit/targets.lua`, `reload.lua`: target whitelist, module
  ownership/preload/shadow checks, precheck, generation swap, teardown,
  recovery, BufWritePost watchers and watch state.
- `lua/nvim_cockpit/scope.lua`, `resources.lua`: scope-created buffers,
  windows, augroups, autocmds, keymaps, timers, subscriptions and scheduled
  callbacks with reverse cleanup, duplicate detection and snapshots/diffs.
- `lua/nvim_cockpit/ui/panel.lua`, `ui/jump.lua`: on-demand floating panel
  (Timeline/Resources), focus restoration, throttled refresh and validated
  source jumps. UI modules load only when opened.
- `lua/nvim_cockpit/health.lua`: read-only diagnostics for
  `:checkhealth nvim_cockpit` (Neovim >= 0.13 check, RxLua, targets/failures).
- `plugin/nvim_cockpit.lua`: minimal load-time work. Only registers
  `:NvimCockpitStatus` and `:Cockpit`; callbacks call `require("nvim_cockpit")`
  lazily. Never require the module, read user files or perform I/O at load time.

## Setup semantics

- `setup(opts)` accepts nil or a table. Unknown keys and wrong value types raise
  descriptive errors; validation and preparation (target roots, module
  ownership, preload/runtimepath shadows, new listener creation) happen before
  state assignment, so a failed setup leaves the previous configuration and
  listeners intact with no residual resources.
- `setup` merges over defaults and is idempotent for identical resolved
  configuration; repeated setup does not duplicate commands, autocmds or
  target instances. A changed configuration prepares new listeners first, then
  releases old listeners/scopes (old callbacks become invalid immediately) and
  activates targets.
- `enabled = false` stops managed activity and listeners while preserving
  diagnostics and blackbox history. `shutdown()` is idempotent; status after
  shutdown is read-only and never restarts listeners. Explicit `setup` can
  restart after shutdown.
- `status()` returns a fresh snapshot table (including a copy of config) and
  fills defaults on demand if `setup` has not been called.
- `show()` reports the status via `vim.notify` and returns the same snapshot.
- Managed reload contract: only `ok` means new code is active; precheck failure
  keeps the old generation; candidate failure cleans the new scope/cache and
  rebuilds the old cached revision in a new generation (`recovered`); cleanup
  or recovery failure reports `restart_required` and disables automatic reload.
- Events are recorded before subscriber notification; reentrant emits queue;
  subscriber errors are isolated; blackbox details must pass the whitelist and
  redaction (no raw bodies, tokens, absolute paths or exception text).

## Adding a command (worked example)

Suppose you want `:NvimCockpitStatusSummary` that reports whether the plugin
is enabled:

1. In `lua/nvim_cockpit/init.lua`, add a function:
   ```lua
   function M.summary()
     local info = M.status()
     return ("enabled=%s prefix=%s"):format(tostring(info.config.enabled), info.config.prefix)
   end
   ```
2. In `plugin/nvim_cockpit.lua`, register the command with a lazy callback:
   ```lua
   vim.api.nvim_create_user_command("NvimCockpitStatusSummary", function()
     vim.notify(require("nvim_cockpit").summary(), vim.log.levels.INFO)
   end, { desc = "Show nvim-cockpit summary" })
   ```
3. Add assertions to `tests/smoke.lua` (result value, notification message,
   command cleanup).
4. Run:
   `nvim --headless -u tests/minimal_init.lua -c "luafile tests/smoke.lua" -c "qa!"`
5. Document the command in `doc/nvim_cockpit.txt` and `README.md`.

## Cleanup and state

- Avoid module-level side effects beyond constants/tables.
- Any buffer, window, extmark, autocmd group, keymap or timer created by a
  feature must have an explicit cleanup path; tests must assert cleanup.
- Do not write to user configuration files or modify global options outside
  documented, reversible setup.
