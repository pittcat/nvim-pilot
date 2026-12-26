# Architecture rules — nvim-cockpit

## Module boundaries

- `lua/nvim_cockpit/config.lua`: owns default options, type/key validation
  and merging. It must not register commands or mutate global state.
- `lua/nvim_cockpit/init.lua`: owns public API (`setup`, `status`, `show`)
  and in-memory state (`_initialized`, `config`). Returns the module table.
- `lua/nvim_cockpit/health.lua`: read-only diagnostics for
  `:checkhealth nvim_cockpit`.
- `plugin/nvim_cockpit.lua`: minimal load-time work. Only registers
  `:NvimCockpitStatus`; the command callback calls `require("nvim_cockpit")`
  lazily. Never require the module, read user files or perform I/O at load time.

## Setup semantics

- `setup(opts)` accepts nil or a table. Unknown keys and wrong value types raise
  descriptive errors; validation happens before state assignment, so a failed
  setup leaves the previous configuration intact.
- `setup` merges over defaults (`vim.tbl_deep_extend("force", ...)`) and is
  idempotent; calling it repeatedly with the same options yields the same state
  and does not duplicate commands/autocmds.
- `status()` returns a fresh snapshot table (including a copy of config) and
  fills defaults on demand if `setup` has not been called.
- `show()` reports the status via `vim.notify` and returns the same snapshot.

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
