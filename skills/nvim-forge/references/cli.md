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

## Composing a CLI with a Neovim plugin

Use this section when the deliverable includes a **CLI that really runs in the
terminal** and a plugin that calls it (or only calls an existing/external tool).
For architecture decisions, component contract records and mixed-repo root
safety read `references/composition.md` alongside this file.

Forge has **no language option** and no combined CLI+plugin template. Keep one
Lua plugin template (`cli`, or `basic`/`tui` per primary behavior) and build the
CLI component in the language and directory the user plan specifies. Never add
CLI source code as a replacement for `scripts/mock_cli.lua` — that script
remains a controllable fault-test stand-in.

Before writing any stack files, confirm that language and core boundary are
decided (plan, user answer, or recorded delegated decision). If the plan only
lists candidate languages ("Rust or Python"), ask that one blocking question
and do not generate Cargo or Python project files before the answer.

### Flow 1 — From-scratch same-repo CLI + plugin

Repository and plugin layout example (adapt directories to the plan):

```text
repo-root/
  cli/                      # real standalone CLI (its own toolchain)
    Cargo.toml              # or go.mod, pyproject.toml, etc. (chosen language)
    src/...                 # real minimal feature, not a hello-world mock
  plugin/                   # Neovim plugin (Forge template `cli` via init)
    lua/<ns>/...            # runner, config, public API, health
    tests/...               # mini.test suites (real integration + mock faults)
    scripts/mock_cli.lua    # untouched fault-injection stand-in
  docs/architecture.md      # or plugin/docs/architecture.md: link one canonical doc
```

Steps (assume plugin subdirectory `plugin/` and CLI subdirectory `cli/`, or
adjust to a single root when both live together without colliding):

1. **Decide roots and generate the Lua plugin without touching the outer repo root.**
   In an existing repo, create the authorized empty `plugin/` directory and run
   `nvim-forge init --path <abs-repo>/plugin --template cli [--no-mcp] --dry-run --json`
   then apply. Never run `new` into an existing repo subdirectory and never run
   `init` at `repo-root/` unless the plugin itself owns that root. If the repo
   root must stay clean of plugin manifests, render a `cli` reference into a
   temp dir and merge selected Lua/test files into `plugin/`.
2. **Implement the minimal real CLI feature** in `cli/` with the chosen
   language and build it:
   - Rust example: `cargo build --release --manifest-path <abs>/cli/Cargo.toml`
     produces `<abs>/cli/target/release/<bin>` (or custom `--target-dir`).
     Component self-tests: `cargo test --manifest-path <abs>/cli/Cargo.toml`.
   - Go example: `go build -o <abs>/bin/<bin> ./cmd/<bin>` run with explicit
     cwd `<abs>/cli`. Component self-tests: `go test ./...` in `cli/`.
   - Python example (when chosen by plan): package entry point installed into a
     project-local venv (e.g. `uv venv <abs>/.venv-cli` and
     `uv pip install --python <abs>/.venv-cli/bin/python -e <abs>/cli`), giving
     the concrete executable `<abs>/.venv-cli/bin/<bin>` with `#!/...python`
     shebang. Do not rely on an ambient global `python` on `PATH`.
   Define and document the minimal real behavior: input argument(s), stdout
   format (e.g. one JSON object `{"items": [...], "count": N}` or newline JSON),
   empty-result convention (usually exit `0` with empty `items`), stderr for
   diagnostics, and non-zero exit codes for real failures. Test the binary
   directly in a terminal without Neovim first.
3. **Record the contract and artifact identity** in the architecture record:
   actual binary path, build command, `cwd` (e.g. directory being searched,
   explicit `cwd` option), fixed `args`, query argv position, output JSON
   schema, error/exit mapping and timeout/cancel policy, plus build identifier
   (version string or sha256 of binary during verification).
4. **Wire the plugin runner to that built artifact.** With the `cli` template's
   runner API (`require("<ns>").setup` + `run`), set `executable` to the
   resolved absolute artifact path (never a bare name on `PATH` for an in-repo
   binary) and adapt `parse` to the real output:

   ```lua
   -- Example wiring inside tests or setup: pass absolute project paths from config.
   local repo_root = vim.fn.fnamemodify(plugin_root, ":p:h") -- or explicit config root_dir
   local bin = repo_root .. "/cli/target/release/searcher"
   require("<ns>").setup({
     executable = bin,                  -- real built binary, NOT scripts/mock_cli.lua
     args = { "--format", "json" },     -- fixed flags; query appended as ONE argv item
     timeout_ms = 5000,
     kill_grace_ms = 500,
     present = false,                   -- or keep notify for user-facing command
     parse = function(stdout)
       local ok, decoded = pcall(vim.json.decode, vim.trim(stdout or ""))
       if not ok or type(decoded) ~= "table" or type(decoded.items) ~= "table" then
         return nil, "expected JSON object with array field items"
       end
       return { items = decoded.items, count = #decoded.items, text = tostring(decoded.count or 0) }
     end,
   })
   -- Note: cli template's run(query, { on_done = fn }) passes cwd from runner options
   -- only if configured/supported by the template runner; verify runner.lua's
   -- `vim.system` opts before relying on cwd. If runner.lua has no cwd option,
   -- pass an explicit search directory as an argv flag (e.g. "--dir", cwd) in fixed
   -- or per-call args, or add a validated `cwd` option in runner.lua's vim.system
   -- call as a listed Phase B merge. Never rely on Neovim's ambient :cd silently.
   ```

   Inspect `lua/<ns>/runner.lua` in the generated project before assuming its
   `setup` keys: use the keys it actually supports, or add a validated `cwd`
   option to `config.lua` + `vim.system` options in `runner.lua` as part of the
   Phase B merge (with a unit test for invalid `cwd` type leaving config intact).
   If passing cwd as a tool flag (`--dir`), that is even more explicit and
   portable across Neovim cwd changes.
5. **Connect the editor command and healthcheck.** Add one user command (or
   adapt the template's command) that calls the Lua API and displays/returns the
   parsed result. Update `lua/<ns>/health.lua` to check `executable` resolution
   (`vim.fn.executable(bin) == 1` and, if helpful, `vim.fn.resolve(vim.fn.exepath(bin))`
   equals the expected build path) without launching the tool or falling back.
6. **Verify three levels separately** (commands recorded with real exit codes):
   - **CLI self-test / direct terminal run:** run `<abs-bin>` with fixed args +
     `"中文 多字 节 query"` (spaces + multi-byte) from the specified `cwd`; parse
     stdout independently and check exit code and result.
   - **Lua API contract test:** run `require("<ns>").run(query, { on_done = ... })`
     with the same query/cwd and assert the parsed `items` match the terminal
     CLI's items semantically (not string order of keys).
   - **Editor command / UI check:** execute the plugin's user command (or
     `nvim --headless` script calling `vim.api.nvim_cmd`) and assert visible
     notification/lines/results agree with the Lua API result for the same input.
   - **Stand-in fault tests stay separate:** unit tests with injected `vim.system`
     or `mock_cli.lua` test `badjson`/`sleep`/`ignore-term` fault handling and
     should be reported separately from real-binary integration tests.
7. **Prove tests detect wrong artifacts (not silent fallback):**
   - Temporarily point `executable` at a non-existent path → run must end in
     `spawn_error` and must NOT return mock output.
   - Point `executable` at an incompatible/stale artifact (or temporarily rename
     the real built binary and place a stale schema binary at that path in a
     temp test dir — never destroy user files) → run must fail with
     `invalid_output` or `exit_error`/version mismatch, never silently pass.
   - Restore the correct built binary and re-run → passes. Record all three
     outcomes in test evidence. Leave no temporary fake binary behind.

### Flow 2 — Integrating an existing in-repo CLI

When the repository already has a CLI implementation:
1. **Confirm reuse vs new** if not already stated in the plan. If reuse is
   intended (the common case), never overwrite existing CLI source files,
   `Cargo.toml`/`go.mod`/`pyproject.toml`, Makefile, tests or README.
2. Read its build manifest and README/Makefile to find its real build command
   and output path, its CLI flags and a real sample output. Run its existing
   test/build command with explicit argv and cwd. If its build tool is
   missing, report environment blocked and keep independent Lua checks running.
3. Build only to the tool's own build output directory (do not add a parallel
   build system). Point plugin `executable` at that built binary (or a
   user-configured `executable` defaulting to that path), adapt `parse` to the
   tool's actual stdout format, and pass explicit arguments/cwd per Flow 1.
4. Run `nvim-forge init` only into the plugin directory (or a separate
   subdirectory) — never into the existing CLI root with a conflicting template
   layout. Verify the existing CLI source tree and build manifests are unchanged
   (`git diff -- <cli-paths>` clean of unintended edits).

### Flow 3 — External-tool-only integration (no new CLI project)

When the plugin only calls an already-installed external program (`git`,
`rg`, `jq`, a user-supplied binary, etc.):
1. **Do not create a new CLI project, Cargo/go/python directory, compiler
   toolchain or wrapper executable.** Use the `cli` template's Lua runner (or
   adapt it) pointed at the external tool.
2. You need only the executable entry (name on `PATH` or explicit configured
   path), fixed `args`, query passing rule, output format for `parse`, error
   codes and timeout/cancel expectations from the plan/user. No language
   architecture interview is needed.
3. Configure `executable` and `parse`; `:checkhealth <ns>` reports availability
   via `executable()`/`exepath()` without running the tool. When the external
   tool is absent, runs report `spawn_error` (no mock fallback in real use),
   native unit tests using mocks still pass, and real-tool integration tests
   are reported skipped/blocked (exit code 3 semantics or explicit
   environment reason), never passed by substituting the mock.

### Working directory, arguments, output, error, cancel and cleanup summary

- **Arguments:** `vim.system({ executable, unpack(fixed_args), query }, ...)` —
  never concatenate a command string or call a shell for user queries. Keep
  query separate as one argv item; handle empty query per contract (omit item
  or pass explicit flag).
- **cwd:** set `cwd` in `vim.system` opts or pass explicit directory argument to
  the tool; record which one is used in `docs/architecture.md`. Resolve relative
  paths before async execution so a later `:cd` cannot change a running task's
  target directory.
- **Output:** stdout carries only the documented machine-readable payload;
  human logs/diagnostics belong on stderr. `parse` runs only on clean exit
  (code 0, signal 0, not cancelled/timed out) and returns `result, err` — never
  raises uncaught errors out of the event loop callback.
- **Errors:** map launch failure → `spawn_error`, non-zero exit/signal →
  `exit_error`, malformed/missing fields on stdout → `invalid_output`, timer
  expiry → `timeout`, explicit cancel/new query/teardown → `cancelled`. Keep
  raw secrets/long payloads out of error summaries.
- **Cancel and cleanup:** first terminal reason wins; SIGTERM on the owned
  process handle, then bounded SIGKILL after `kill_grace_ms`, reaping in exit
  callback; timers stopped and closed; superseded callbacks check run ID /
  generation before touching `M._state` or UI buffers. Only child processes
  spawned by this plugin instance are terminated — never kill a pre-existing
  service by name or port.
