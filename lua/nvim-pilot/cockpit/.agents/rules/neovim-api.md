# Neovim API rules — nvim-cockpit

## Prefer native APIs

- Use `vim.api.*` for buffers, windows, autocmds, keymaps and commands;
  `vim.fn.*` only for Vimscript functionality without a native API.
- Register user commands with `vim.api.nvim_create_user_command`. Keep
  `plugin/nvim_cockpit.lua` limited to declarations; command callbacks must
  `require("nvim_cockpit")` lazily.
- Use `{ force = true }` only when intentionally replacing a command you own;
  do not clobber commands from other plugins.

## Lifecycle and resources

- Create buffers/windows with explicit options; if a feature opens temporary
  UI, track and clean it up when done or on close.
- Namespace autocmd groups (`nvim_create_augroup("nvim_cockpit_<feature>", { clear = true })`)
  and delete groups/keymaps/extmarks/timers you create.
- Use `vim.uv` handles and close them (`handle:close()`) in cleanup paths.
- Avoid doing blocking I/O or network calls on startup.

## Health and diagnostics

- `lua/nvim_cockpit/health.lua` implements `M.check()` using
  `vim.health.start/ok/info/warn/error`. Keep it read-only: no fixes, no writes.
- Report the Lua runtime and module load status so `:checkhealth nvim_cockpit`
  can localize issues.

## LuaJIT ABI and native modules

- Neovim runs LuaJIT with the Lua 5.1 ABI. If a dependency ships C modules,
  they must be built for Lua 5.1/LuaJIT. Use `package.loadlib` diagnostics or
  `nvim --headless` probes to distinguish "missing file" from an ABI mismatch
  (undefined symbol, wrong ELF class, Win32 bad image).
- Do not load native modules at plugin load time.
