# nvim-forge CLI reference

```text
nvim-forge new NAME [--template basic|library|tui|agent|rpc|cli] [--path DIR] [--no-mcp] [--dry-run] [--json]
nvim-forge init [--path DIR] [--template basic|library|tui|agent|rpc|cli] [--no-mcp] [--dry-run] [--json]
nvim-forge templates [--json]
nvim-forge doctor [--json]
nvim-forge bootstrap [--dry-run] [--execute --tool lx --target-dir DIR] [--json]
nvim-forge dev [--headless] [--keep-env]
nvim-forge sync [--lua-version 5.1] [--json]
nvim-forge test [--suite smoke|unit|integration|ui|all] [--json] [--keep-artifacts]
nvim-forge check [--json]
nvim-forge fmt [--check]
nvim-forge docs [--check]
nvim-forge build [--version V] [--lua-version 5.1] [--sync] [--tests] [--check] [--verify-install] [--force] [--release] [--json]
nvim-forge publish [--dry-run] [--execute --confirm] [--target git|luarocks|all] [--version V] [--json]
nvim-forge skill list|show NAME|install --target-dir DIR [--dry-run]|uninstall --target-dir DIR|export --output FILE [--force]
```

Global flags: `--version`, `--verbose` (tracebacks for unexpected errors).

## Output and exit codes

- `--json` writes `schema_version: "nvim-forge/v1"` envelope to stdout:
  `command`, `status`, `data`, `diagnostics`, `error`, `message`. Diagnostics
  and human error summaries go to stderr.
- Exit codes: `0` success; `1` general failure (not implemented, conflict,
  check/fmt/docs failure, sync failure); `2` usage/safety error; `3`
  environment/tool error or missing required tool; `4` generated project test
  failure/timeout; `5` build/publish failure.

## Path and name rules

- `new --path DIR` is the parent directory (target `DIR/NAME`); `init --path
  DIR` is the existing project directory. Generated projects store their
  template and names in `.nvim-forge.json`; `init` reuses that metadata,
  detects older templates safely, requires `--template` when legacy markers
  are ambiguous, and rejects explicit template/metadata mismatches.
- Native generated commands use `--clean` (`nvim --headless --clean -u
  tests/minimal_init.lua ...`); `tests/minimal_init.lua` disables user plugin
  loading, restricts runtimepath/packpath/Lua paths and loads only the target
  `.lux/5.1` profile (runtime group for dev/smoke, plus test group for
  mini.test). It prints the target-profile sync hint when only other profiles
  exist. Old projects keep differing scripts/README/rules and report migration
  differences from `init` for manual merge instead of overwriting them.
- Names are one safe path component; traversal, separators, Windows reserved
  names, trailing dot/space, control chars and non-ASCII names (for generated
  Lua identifiers) are rejected. `new` refuses existing targets; `--dry-run`
  writes nothing.
- Environment overrides (never PATH mutation): `NVIM_FORGE_NVIM`,
  `NVIM_FORGE_LX`, `NVIM_FORGE_GIT`, `NVIM_FORGE_NVIM_PILOT`, optional
  `NVIM_FORGE_STYLUA`/`SELENE`/`LUALS`/`EMMYLUA`,
  `NVIM_FORGE_REQUIRE_OPTIONAL`, `NVIM_FORGE_TEST_TIMEOUT`,
  `NVIM_FORGE_UPDATE_SCREENSHOTS=1`, `NVIM_FORGE_LAZY_PATH`,
  `NVIM_FORGE_PLUG_PATH`, `NVIM_FORGE_MORPH_PATH`.
- `sync` is the explicit dependency step (`lx sync --lua-version 5.1` by
  default). `new`/`init` print the hint but never download. `build --sync`
  defers lock checks until after sync; strict `build --release` rejects
  `--sync`, requires `--lua-version 5.1`, a clean tagged commit and tracked
  lock, runs checks/smoke/all/rockspec in a commit snapshot and verifies both
  plugin managers from Git before writing artifacts.
- `test --suite smoke` runs `tests/smoke.lua` in runtime-only isolation and
  requires the explicit `smoke: ok` marker (`nvim-forge.smoke/v1`); exit 3
  means a missing runtime dependency/profile, exit 4 means test failure,
  abnormal termination or missing marker. `all` is the full mini.test suite
  only.
- `publish --dry-run` reports `ready` and `blocking_reasons` after checking
  local Tag/HEAD, `lux.lock`, artifacts and strict-release verification.
  Ordinary/legacy manifests, missing artifacts, `OWNER` placeholders, moved
  tags or lock drift are previewable but never ready. TUI remains Git-only
  (LuaRocks blocked) without requiring Lux for a Git consumer.
- `doctor` distinguishes whether nvim is discoverable, version-compatible and
  able to start in an isolated HOME/XDG sandbox; a launcher that fails isolated
  startup returns exit 3 with an `NVIM_FORGE_NVIM` hint.

## Skill management

`nvim-forge skill ...` manages only the optional global `nvim-forge` skill into
an explicit `--target-dir`. It is distinct from `nvim-pilot skills ...` (upstream
project skills). `new`/`init` never install the global Forge skill.
For a client to auto-discover and trigger it from any project directory, install
it once into that client's user skills root (for example
`--target-dir <user-level skills directory>`), and re-run
`skill install --target-dir ...` after Forge upgrades to refresh stale copies.
`skill export --output FILE` writes a standalone deterministic zip (fixed
timestamps, `nvim-forge/` tree plus `.nvim-forge-manifest.json` with version,
file hashes); it refuses to overwrite unless `--force`.

## One-shot CLI template (`cli`)

Choose `cli` when the user wants a plugin that runs an external command once,
passes one query argument, adapts small stdout output and exits cleanly. Pick
`agent` for streaming sessions and `rpc` for long-lived JSON-RPC stdio services.
Never pass `--managed` for `cli` (managed development is exclusive to `basic`).
The generated plugin runs on Neovim >= 0.10 only (`vim.system`, `vim.uv`,
`vim.json`); consumers and plugin authors do not need Python, Rust, Go or any
other language toolchain to build the demo or wrap an already-installed binary.

### Discover, preview and create

All three entry points work with template `cli` and never overwrite existing
files: `nvim-pilot` CLI, `nvim-forge` CLI and the authorized Pilot MCP
`project` tool (`templates` read-only; `plan` then confirmed `apply`).

```bash
nvim-pilot new finder.nvim --template cli --dry-run --json   # preview, zero writes
nvim-pilot new finder.nvim --template cli --json             # or: nvim-forge new ...
cd finder.nvim
nvim-pilot test --suite smoke --json                         # or: nvim-forge test --suite smoke
```

Smoke runs the bundled `scripts/mock_cli.lua` via a separate Neovim process
without needing `lx sync`, PATH changes or any external program install.
After explicit `nvim-forge sync --lua-version 5.1`, `test --suite all` runs
unit tests (injected fake `vim.system` + real timers) and real child-process
integration tests (AE1/AE2/AE3, OS-level pid exit evidence). Manager install
verification runs `nvim-pilot verify --manager all --source local` (with
`--lazy-path` and `--plug-path` when managers are not in standard locations).

### Wire your own tool (Lua config + result adapter only)

Replace `executable`, `args` and `parse` in `setup`. Query is appended as ONE
argv item after fixed `args` (pass `query = nil` to append nothing). Never
concatenate a shell string. The demo convention is stdout = one JSON object
with string field `text`; `parse` is the single replacement point for your
own output format. `parse` runs ONLY on clean exit (no timeout/cancel intent,
exit code 0, signal 0).

```lua
require("finder").setup({
  executable = "git",                                  -- program name or absolute path
  args = { "rev-parse", "--show-toplevel" },            -- fixed args before query
  timeout_ms = 5000,                                   -- plugin timer timeout
  kill_grace_ms = 1000,                                -- SIGTERM -> SIGKILL grace
  parse = function(stdout, stderr)                     -- stderr separate; do not parse both as one
    local root = vim.trim(stdout or "")
    if root == "" then return nil, "empty output" end
    return { text = root, root = root }
  end,
  -- present = false,                                   -- optional: disable default vim.notify
})
require("finder").run(nil, {
  on_done = function(result, err)
    -- result on success, or err = { state, stage, exit_code, signal, cleanup_status, message }
  end,
})
```

The external tool's build, download, version constraints and release belong to
the tool project — the template never assumes `--version` and never falls back
to the demo when your configured `executable` is missing or fails. Never add
`PATH` mutations globally.

### Locate faults with status(), cancel() and checkhealth

- `require("<ns>").status()` fields: `state` (`idle`, `running`, `success`,
  `spawn_error`, `exit_error`, `invalid_output`, `timeout`, `cancelled`),
  `stage` (`start` launch, `execute` run, `parse` adapter, `done`), `phase`,
  `tool`, `exit_code`, `signal`, `pid`, `has_stderr`, `cleanup_status`,
  `error` (safe summary only — never query, full argv, env or raw output).
  `require("<ns>").result()` returns the last successful parsed result.
- `:checkhealth <ns>` resolves `executable` with `exepath`/`executable` and
  never launches the program; it reports availability and last state summary.

| Observed `status().state` | `stage` | Meaning and next step |
|---|---|---|
| `spawn_error` | `start` | Executable path wrong, not executable or deleted after health check. Run `:checkhealth <ns>` and check `executable` config. Never falls back to demo. |
| `exit_error` | `execute` | Program ran and exited non-zero (`exit_code`, including tool's own `124`) or by signal (`signal`). Inspect tool arguments/tool itself; `has_stderr` tells if stderr had output. |
| `invalid_output` | `parse` | Exit 0 but stdout failed `parse` (empty, bad JSON, missing/non-string `text`). Fix `parse` or tool output format. |
| `timeout` | `execute` | Plugin timer fired and locked timeout intent before terminating child. Check slow tool or raise `timeout_ms`. |
| `cancelled` | `execute` | Manual `cancel()`, `:Command!`, re-`setup()` or `teardown()`. Child termination is expected. |

Cancellation and timeout lock the first reason before sending SIGTERM and only
escalate to SIGKILL on the original process handle after `kill_grace_ms`;
`cleanup_status = "failed"` means the child did not exit within bounded grace
(never trust Lua state alone — exit callback reaps). Reconfiguring via `setup`
or calling `teardown()` ends the instance's direct child processes and is
idempotent; old callbacks never overwrite newer results. Loading the plugin or
running `setup` starts no process. If `scripts/mock_cli.lua` is missing from an
installed copy, runs fail (`exit_error`) rather than reading a source checkout.

### Self-check snippet (run from generated `cli` project root)

Replace `<namespace>` with `namespace` from `.nvim-forge.json` (and `ns` below)
before running. Exercises demo success, missing-executable `spawn_error`
without fallback, and `checkhealth` reporting without any `lx sync`:

<!-- skill-cli-check:start -->
```bash
TMP_CLI_CHECK="$(mktemp -d)" && cat > "$TMP_CLI_CHECK/check.lua" <<'LUA'
local ns = "<namespace>"
local plugin = require(ns)
local function fail(msg)
  io.stderr:write("skill-cli-check failed: " .. tostring(msg) .. "\n")
  io.stderr:flush()
  os.exit(1)
end
local function run_sync(query)
  local done, res, err = false, nil, nil
  local id = plugin.run(query, {
    notify = false,
    on_done = function(r, e) done = true; res = r; err = e end,
  })
  if type(id) ~= "number" then fail("run rejected before spawn") end
  if not vim.wait(5000, function() return done end, 10) then fail("run timed out") end
  return res, err
end
local ok, main_err = xpcall(function()
  plugin.setup({ present = false, timeout_ms = 4000 })
  if plugin.status().state ~= "idle" then error("load/setup started a process") end
  local res, err = run_sync("skill 中文 query ok")
  if err ~= nil or type(res) ~= "table" or res.text ~= "skill 中文 query ok" then
    error("demo roundtrip mismatch: " .. tostring(err and err.message))
  end
  local missing = vim.fn.tempname() .. "-missing-cli-bin"
  plugin.setup({ executable = missing, args = { "x" }, present = false, timeout_ms = 1000 })
  local res2, err2 = run_sync("secret query")
  if res2 ~= nil or err2 == nil or err2.state ~= "spawn_error" then
    error("missing tool did not report spawn_error without fallback")
  end
  local st = plugin.status()
  if st.state ~= "spawn_error" or st.stage ~= "start" or plugin.result() ~= nil then
    error("unexpected status after missing tool")
  end
  vim.cmd("checkhealth " .. ns)
  local hbuf = vim.api.nvim_get_current_buf()
  vim.wait(3000, function()
    return table.concat(vim.api.nvim_buf_get_lines(hbuf, 0, -1, false), "\n"):find("not available", 1, true) ~= nil
  end, 20)
  local htext = table.concat(vim.api.nvim_buf_get_lines(hbuf, 0, -1, false), "\n")
  if htext:find("ERROR", 1, true) == nil or htext:find("not available", 1, true) == nil then
    error("checkhealth did not flag unavailable executable")
  end
  if htext:find("secret query", 1, true) ~= nil or vim.inspect(st):find("secret query", 1, true) ~= nil then
    error("diagnostic leaked query")
  end
end, debug.traceback)
if not ok then fail(main_err) end
plugin.teardown({ wait_ms = 500 })
io.stdout:write("SKILL_CLI_CHECK_OK\n")
io.stdout:flush()
os.exit(0)
LUA
nvim --headless --clean -u tests/minimal_init.lua -l "$TMP_CLI_CHECK/check.lua"; rc=$?; rm -rf "$TMP_CLI_CHECK"; test "$rc" -eq 0
```
<!-- skill-cli-check:end -->
