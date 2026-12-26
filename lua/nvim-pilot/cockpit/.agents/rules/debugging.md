# Debugging and regression rules — nvim-cockpit

## 1. Reproduce with a minimal isolated config

```bash
# Confirm plugin load and command registration without user config
nvim --headless -u tests/minimal_init.lua \
  -c "lua io.stdout:write(vim.inspect(vim.api.nvim_get_commands({})))" -c "qa!"

# Load test dependencies (mini.test) if not yet synced
lx sync --lua-version 5.1
```

- Never diagnose against the user's real `init.lua`; use
  `tests/minimal_init.lua` or `scripts/dev.lua` (isolated HOME/XDG and RPC
  socket).
- Check `:messages`, `vim.api.nvim_get_commands({})`, `:scriptnames` /
  `vim.opt.runtimepath:get()`, and where a module was loaded from:
  ```lua
  print(package.searchpath("nvim_cockpit", package.path))
  ```
- `tests/minimal_init.lua` prepends Lux dependency patterns from `.lux/` and
  skips the installed copy of this project, so source edits take effect.

## 2. Reproduce with tests, fix, and verify

1. Reproduce with the real test runner and record the failure:
   ```bash
   nvim --headless -u tests/minimal_init.lua -l scripts/test.lua --suite unit
   nvim --headless -u tests/minimal_init.lua -l scripts/test.lua --suite integration
   nvim --headless -u tests/minimal_init.lua -l scripts/test.lua --suite ui
   ```
   Add or adjust a failing test first; runner report JSON (`--report`) and
   non-zero exit codes are locatable evidence.
2. Make the smallest fix consistent with `.agents/rules/architecture.md` and
   `.agents/rules/lua-style.md`.
3. Re-run the exact failing suite and the full suite:
   `nvim --headless -u tests/minimal_init.lua -l scripts/test.lua --suite all`
4. For intentional UI changes, regenerate the baseline only explicitly:
   ```bash
   NVIM_FORGE_UPDATE_SCREENSHOTS=1 nvim --headless -u tests/minimal_init.lua -l scripts/test.lua --suite ui
   ```
5. Confirm no Neovim child instance, RPC socket, or temporary directory is left
   behind (test hooks stop child processes; isolated envs clean up).

For command output, notifications, key handling, floating windows or
screen-layout defects, reproduce in a fresh isolated development instance
with real keys and re-observe the current screen; native tests remain
mandatory (see `.agents/rules/testing.md`).

## 3. MCP-assisted debugging (when configured)

Project configs `.mcp.json` and `.codex/config.toml` and the project skills are
optional development aids. File presence alone does not prove that the client
trusted the project, loaded the skills, connected the MCP server or can call
tools; confirm those inside the client. If the client has not authorized the
project or tools are unavailable, use the native workflow above and record MCP
verification as not performed. With `--no-mcp`, the native commands above are
complete on their own; do not wait for MCP to diagnose, test, build or release.

When upstream nvim-pilot skills are installed, use the matching task entry
point instead of copying tool instructions into this project:

- connect to or confirm an authorized Neovim instance: `nvim-pilot`
- reproduce and verify a plugin fix in an isolated instance: `nvim-plugin-dev`
- read-only diagnosis of an authorized working instance: `nvim-debug`
- timing or performance analysis, when the installed nvim-pilot provides it:
  `nvim-performance`

Those upstream skills own authorization, request shapes, sandbox lifecycle,
cleanup and report formats. If an upstream skill is not installed, the client
is unauthorized, or the connection is not reachable, complete the native
workflow above, replay the applicable project scenario manually when one
exists, and report the automation result as unverified.

### Dependency layout for sandbox runs

Sandbox plugin directories expect normal Neovim runtime layout (`lua/...`),
while Lux installs dependencies under `.lux/5.1/.../src/`. To expose a required
runtime or test dependency (for example `morph.nvim`), preserve its installed
`src/` bytes in a temporary `<plugin>/lua/` directory and include the project
root as well. The project-locked `mini.nvim` v0.18.0
`lua/mini/test.lua` from `.lux/5.1/*-mini-nvim@v0.18.0*/src/` is the suite that
counts for this project; keep its bytes unchanged and never substitute a
different `mini.test` source to make a run look green. A failed or incomplete
sandbox run never overrides a failing native test.

### Working-instance read-only diagnostics

Only with explicit user authorization, use the upstream `nvim-debug` skill (and
`nvim-performance` for timing when available) against a verified target. Keep
working-instance diagnosis read-only; never send sandbox-only code to it. If
the instance cannot be reached, run the native headless workflow above and
record that MCP verification was unavailable.

## 4. Safe headless validation scripts

For ad-hoc headless checks, use one wrapper that protects both script loading
and execution: print the error to stderr, then exit with `cquit 1`; on success
exit with `qa!`. Save it as a temporary `wrapper.lua` and run
`nvim --headless -u tests/minimal_init.lua -l wrapper.lua <script.lua>`:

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

Launch the wrapper with explicit argv, cwd and minimal env in its own process
group, with a timeout. On timeout terminate that process group first, then
force-kill it after a bounded grace period and wait for reaping; finally remove
only this run's temporary directory. A normal script exits 0; load errors and
assertion errors exit non-zero promptly with the `file:line` location in
stderr. After any timeout or failure verify no wrapper/child Neovim process or
temp directory from this run remains.

