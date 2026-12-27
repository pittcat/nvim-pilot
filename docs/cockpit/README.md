# nvim-cockpit

This document describes the standalone project before import. For the
embedded `nvim-pilot.cockpit` module, use the [Cockpit guide](../development/cockpit.md).
Paths and commands below refer to the original source layout.

## Shared sync, test and isolation workflow

This section is generated once from the shared template fragment and applies to
every nvim-forge template; template-specific dependencies and feature
assertions remain in the sections below.

- **Dependencies are explicit:** `lx sync --lua-version 5.1` creates/updates
  `lux.lock` and the project-local `.lux/5.1` tree. Generation never downloads
  dependencies silently; commit `lux.lock` and ignore `.lux/`.
- **Target profile only:** native scripts and `tests/minimal_init.lua` load only
  `.lux/5.1` (plus `test_dependencies/5.1` for mini.test suites). The project's
  own installed snapshot and `build_dependencies` are excluded. Dev and smoke
  modes expose runtime dependencies only; mini.test adds test dependencies.
- **Isolated native startup:** use `--clean` so user plugins and user config are
  never loaded. `tests/minimal_init.lua` restricts `runtimepath`, `packpath` and
  Lua search paths to the project and `$VIMRUNTIME`, disables plugin
  auto-loading, and sources project `plugin/*.lua` exactly once:

  ```bash
  nvim --headless --clean -u tests/minimal_init.lua -l tests/smoke.lua
  nvim --headless --clean -u tests/minimal_init.lua -l scripts/test.lua --suite smoke
  nvim --headless --clean -u tests/minimal_init.lua -l scripts/test.lua --suite unit
  nvim --headless --clean -u tests/minimal_init.lua -l scripts/test.lua --suite all --report /tmp/nvim_cockpit-report.json
  nvim --clean -l scripts/dev.lua --headless
  ```

- **Smoke vs full suite:** smoke is dependency-light and succeeds without
  `mini.nvim` when runtime dependencies are present; it must print the explicit
  `smoke: ok` marker. Missing `morph.nvim` for `tui` is reported as a runtime
  dependency error with the `lx sync` hint. Full mini.test suites require the
  locked test dependency (`mini.nvim` v0.18.0) and exit `3` when it is missing.
- **Exit codes:** `0` pass, `1` failure/empty/missing completion marker, `2` bad
  arguments, `3` environment/runtime dependency blocked, `4` Forge test
  failure/timeout. Forge `test --suite smoke` reports `nvim-forge.smoke/v1`
  data; full suites keep `nvim-forge.test/v1` reports.
- **Older projects:** `nvim-forge init` only fills missing files. Existing
  scripts, README, rules and scenarios that differ from the current template
  are preserved and reported as migration differences; merge changes manually
  (for example `scripts/lib/dependencies.lua` and the `--clean` native commands
  above). Never overwrite user scripts or claim an automatic upgrade.


Neovim plugin with setup, one user command, status API, checkhealth and mini.test unit/integration/UI tests. Lua namespace: `nvim_cockpit`, user command: `:NvimCockpitStatus`.

This project is self-contained: it can be developed, tested, debugged and
released with native Neovim and Lux commands only. `nvim-forge` is a one-time
generator, not a runtime or developer dependency. Plugin consumers never need
Python, uv or nvim-forge.

## Runtime environment and capabilities

- **Neovim >= 0.13.0** with LuaJIT (Lua 5.1 ABI).
- **Runtime Lua dependencies:** `rxlua` 0.0.3-1 (`rx`) for the event adapter; installed with Lux via `lx sync --lua-version 5.1` or resolved from the generated rockspec. `mini.nvim` is a test-only dependency (never shipped to consumers).
- **What you can do:** Configure `setup`, run `:NvimCockpitStatus` to show status via `vim.notify`, inspect `require("nvim_cockpit").status()`, and run `:checkhealth nvim_cockpit`.
- **Distribution:** Git/pack and LuaRocks-style rockspec installation are supported; consumers need `rxlua` 0.0.3-1 available on `package.path`.

Consumers never need Python, uv, nvim-forge or `mini.test`. Code, config and
starter verification are self-contained in the repository; Forge is only a
one-time generator. Consumers do need the runtime Lua dependency `rxlua`
0.0.3-1 (module `rx`) available on Neovim's `package.path`; the generated
rockspec declares `rxlua ==0.0.3`, while Git/pack installs must install it
explicitly (for example with LuaRocks or Lux).

## Installation with lazy.nvim and vim-plug

These examples install the same repository. Before publishing or sharing a
remote install, **replace `OWNER`** with your GitHub user/organization and
**replace `0.1.0`/version references and tags** with your chosen
release tag or full commit everywhere (repository URL, `git tag`, rockspec and
CI). Paths like `/absolute/path/to/...` are literal local checkout paths.

### lazy.nvim

Remote repository (Git):

<!-- install-config:lazy-remote -->
```lua
require("lazy").setup({
  {
    "OWNER/nvim-cockpit",
    main = "nvim_cockpit",
    cmd = "NvimCockpitStatus",
    opts = { enabled = true, prefix = "my_prefix" },
  },
})
```

Local checkout:

<!-- install-config:lazy-local -->
```lua
require("lazy").setup({
  {
    dir = "/absolute/path/to/nvim-cockpit",
    main = "nvim_cockpit",
    cmd = "NvimCockpitStatus",
    opts = { enabled = true, prefix = "my_prefix" },
  },
})
```

Run `:Lazy install` (or `:Lazy sync`) in Neovim, wait for the install task to
finish, then restart Neovim. For `lazy.nvim` the spec explicitly sets `main`
and the triggering `cmd`; do not call `require` or `:checkhealth` before the
first command when diagnosing lazy-loading failures, because that can hide a
delayed-load error. For a release pin `"OWNER/nvim-cockpit"` with a
tag/commit (for example `version` or `commit` in the lazy spec) or use the
`lazy-lock.json` lockfile.

### vim-plug

Remote repository (Git):

<!-- install-config:vim-plug-remote -->
```lua
vim.fn["plug#begin"](vim.fn.stdpath("data") .. "/plugged")
vim.fn["plug#"]("https://github.com/OWNER/nvim-cockpit.git")
vim.fn["plug#end"]()
require("nvim_cockpit").setup({ enabled = true, prefix = "my_prefix" })
```

Local checkout:

<!-- install-config:vim-plug-local -->
```lua
vim.fn["plug#begin"](vim.fn.stdpath("data") .. "/plugged")
vim.fn["plug#"]("/absolute/path/to/nvim-cockpit")
vim.fn["plug#end"]()
require("nvim_cockpit").setup({ enabled = true, prefix = "my_prefix" })
```

Place `plug.vim` at a standard runtime path (for example
`stdpath("data") .. "/site/autoload/plug.vim"`), then run `:PlugInstall --sync`
(or `:PlugInstall`), wait for completion, and **restart Neovim**. Keep `Plug`
declarations before `plug#end()` and configuration after `plug#end()` as shown.
Pin a release with the full repository URL and a tag/commit when publishing.

### Runtime dependency (rxlua)

The event adapter requires `rxlua` 0.0.3-1 (module `rx`). Install it once into
a Neovim data tree with LuaRocks (works for both lazy.nvim and vim-plug):

```bash
luarocks --lua-version=5.1 install \
  --tree "${XDG_DATA_HOME:-$HOME/.local/share}/nvim/luarocks" rxlua 0.0.3-1
```

The upstream rxlua rockspec fetches from `git://github.com/`; where that
protocol is blocked, prefix the command with
`GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=url.https://github.com/.insteadOf GIT_CONFIG_VALUE_0=git://github.com/`.

Expose the installed Lua tree before the plugin runs (for example at the top
of `init.lua`):

```lua
local rocks = vim.fn.stdpath("data") .. "/luarocks/share/lua/5.1/?.lua"
if not package.path:find(rocks, 1, true) then
  package.path = rocks .. ";" .. package.path
end
```

Without `rxlua`, `:NvimCockpitStatus` and `:checkhealth nvim_cockpit` still
work and report a missing-dependency hint; `events.subscribe` returns
`nil, hint` instead of silently degrading. Installing the generated rockspec
(below) resolves `rxlua ==0.0.3` automatically, so no manual tree is needed
for LuaRocks/Lux consumers. lazy.nvim's automatic rockspec build looks for
`*-scm-1.rockspec`/`*-dev-1.rockspec` files and was not used by these install
steps; the explicit LuaRocks step is deterministic across manager versions.

### Configuration

```lua
require("nvim_cockpit").setup({ enabled = true, prefix = "my_prefix" })
```

Replace the example values with your settings; see the API and options
sections below. Unknown keys and invalid types must produce clear errors.

### First operation and expected result

Run `:NvimCockpitStatus` (or `require("nvim_cockpit").show()`).

Expected result: A notification contains `nvim-cockpit`, `v0.1.0`/the configured version, `initialized: true`, the Lua runtime and `prefix: my_prefix` (the configured prefix), and `require("nvim_cockpit").status()` returns a table with `name = "nvim-cockpit"`.

### Diagnosis

- `:NvimCockpitStatus` missing: confirm `plugin/nvim_cockpit.lua` is on `runtimepath` (manager installed/restarted; lazy spec has `main` and `cmd`).
- Lazy loads the command but loading fails: run `:Lazy` to inspect installed state, restart after `:Lazy install`, and do not `require` the module before the first command.
- Wrong prefix: confirm `opts = { prefix = "my_prefix" }` is passed (lazy) or `setup` runs after `plug#end()` (vim-plug).
- Use `:checkhealth nvim_cockpit` for module/setup diagnostics.
- Installation failures, missing files, startup errors and wrong commits are
  classified by the author verification stages below (`prepare`, `install`,
  `startup`, `first_use`, `config`, `feature`, `health`, `uninstall`,
  `post_uninstall`, `cleanup`; libraries omit command-specific stages).
- A missing manager path is reported as `blocked` with preparation steps; no
  tool or plugin manager is installed silently.

### Safe uninstall

1. Remove the plugin entry from your configuration: delete the lazy.nvim spec
   (and the `morph.nvim` dependency for `tui`), or delete the `Plug` line for
   this repository (and the pinned `morph.nvim` line for `tui`).
2. Run the manager's reviewed cleanup: `:Lazy clean` (removes only plugins not
   present in your config under the configured lazy root) or `:PlugClean`
   (review the directories it lists; avoid unconditional forced deletion).
3. Restart Neovim in a fresh instance and verify the command is gone and that
   `pcall(require, "nvim_cockpit")` fails (for a plugin; for `library`
   verify `require` fails and remove the dependency/path entry). Never batch
   delete user directories, shared plugin roots or configuration files.

## Author verification without nvim-forge

Run from the project root; no Python, uv, Forge, Lux or `mini.test` is required:

```bash
# Verify the working tree (local reference only) with both managers.
nvim -l scripts/verify.lua --manager all --source local \
  --lazy-path /path/to/lazy.nvim --plug-path /path/to/plug.vim \
  --json

# Verify the committed HEAD through a temporary read-only local Git mirror.
nvim -l scripts/verify.lua --manager all --source git \
  --lazy-path /path/to/lazy.nvim --plug-path /path/to/plug.vim \
  --json

# Remote verification requires a trusted HTTPS repository and full 40-hex commit.
nvim -l scripts/verify.lua --manager lazy --source remote \
  --repo https://github.com/OWNER/nvim-cockpit --commit <40-hex-sha> \
  --lazy-path /path/to/lazy.nvim --json
```

- Manager files are passed explicitly (`--lazy-path` points to the lazy.nvim
  checkout containing `lua/lazy/init.lua`; `--plug-path` points to `plug.vim`).
  Missing files are **blocked** with preparation steps and are never installed
  silently. Pin manager versions in CI and record the reported
  `manager_version`.
- `local` references the working tree without copying it. `git` installs the
  committed `HEAD` through a temporary read-only `file://` mirror using the
  real manager; uncommitted changes are ignored and reported. `remote` requires
  `--repo` (credential-free HTTPS) and `--commit` and checks the actual
  installed HEAD. Do not reuse a `git` result for a remote claim; if remote is
  not executed it remains unverified.
- Every combination uses a fresh temporary HOME/XDG/manager root,
  lockfile and cache, fails closed on path traversal/symlink escapes, rejects
  credential-bearing URLs, disables auto-update and starts from outside the
  project. Plugin code still runs with system permissions: only run trusted
  commits. Temporary cleanup rechecks ownership/real paths and never deletes
  user directories.
- Results are JSON when `--json` is used: exactly one object on stdout, logs on
  stderr. Statuses are `passed`, `failed`, `blocked`, `skipped`; stages include
  `prepare`, `install`, `startup`, `first_use`, `config`, `feature`, `health`,
  `uninstall`, `post_uninstall`, `cleanup` (`library` omits command stages).
  Exit codes: `0` all required stages passed; `1` internal/report error; `2`
  usage error; `3` environment blocked; `4` feature, uninstall or cleanup
  failure. Any skipped required stage without a reason is invalid evidence.
- Feature assertions live in `scripts/verify/feature.lua`. Update them together
  with core user-visible behavior and keep this document in sync; the checks
  also verify module source path and health output (`:checkhealth` success with
  no errors, retaining warning text).

## Release checklist (no nvim-forge required)

1. Run the native tests (`scripts/test.lua --suite all`), smoke checks and
   static formatting (`stylua --check .`, `selene .`).
2. Commit the candidate and record its full commit SHA
   (`git rev-parse HEAD`); create the release tag when ready.
3. Re-run verification on the candidate commit and archive both manager
   results, then gate them against the candidate commit:

   ```bash
   nvim -l scripts/verify.lua --manager all --source git \
     --lazy-path /path/to/lazy.nvim --plug-path /path/to/plug.vim \
     --json > verify-git.json
   nvim -l scripts/verify.lua --gate --report verify-git.json \
     --expected-commit "$(git rev-parse HEAD)" --json
   ```

   The gate requires both `lazy` and `vim-plug` results, `source: git`, each
   manager's actual `commit` equal to the candidate SHA, every required stage
   `passed`, and `cleanup.status: passed`. Stale reports, a missing manager,
   local-only results, skipped required stages or cleanup failures are **not**
   release evidence. Archive report files with manager versions and Neovim
   versions; do not rely on historical reports or file presence alone.
4. When a trusted remote repository and commit are available, run
   `--source remote --manager lazy` and `--manager vim-plug` separately and
   archive them as remote availability evidence. If not executed, state
   "remote unverified"; never reuse the `git` result.
5. Build and package per the existing sections below (rockspec/source archive,
   `OWNER` replacement, Git-only restrictions, preserved root rockspecs and
   isolated copy rules). Keep build, install verification and publish
   eligibility distinct.

CI example (generated project, no Forge):

```yaml
- name: Verify candidate commit
  run: |
    nvim -l scripts/verify.lua --manager all --source git \
      --lazy-path "$LAZY_NVIM_PATH" --plug-path "$PLUG_VIM_PATH" \
      --json > verify-git.json
    nvim -l scripts/verify.lua --gate --report verify-git.json \
      --expected-commit "$(git rev-parse HEAD)" --json
```

## Requirements

- Neovim >= 0.13.0 with LuaJIT (Lua 5.1 ABI).
- Lux (`lx`) for developer dependency management (and for LuaRocks packages at
  release time). A dependency-free `basic` plugin loads from a plain Git
  checkout without running `lx`.
- `rxlua` 0.0.3-1 (`rx`) is the runtime Lua dependency declared in
  `lux.toml` (`rxlua = "==0.0.3"`) and resolved by the generated rockspec for
  consumers; Git/pack consumers must install `rxlua` 0.0.3-1 themselves.
- `mini.nvim` is a **test-only** dependency pinned in `lux.toml`
  (`v0.18.0`, via Git) and installed into the project tree by `lx sync`. It is
  not required by plugin consumers and is not bundled into the runtime package.
- Optional: `stylua`, `selene` for formatting/linting.
- Optional: `nvim-pilot` plus a configured Agent client for sandbox debugging
  (see `.agents/rules/debugging.md`).

## Native workflow

Run these commands from the project root; none require `nvim-forge`.

```bash
# Synchronize Lua dependencies (runtime and test) and update lux.lock
lx sync --lua-version 5.1

# Quick smoke check (no mini.test required)
nvim --headless -u tests/minimal_init.lua -c "luafile tests/smoke.lua" -c "qa!"

# Full mini.test suites (unit / integration / ui / all)
nvim --headless -u tests/minimal_init.lua -l scripts/test.lua --suite unit
nvim --headless -u tests/minimal_init.lua -l scripts/test.lua --suite integration
nvim --headless -u tests/minimal_init.lua -l scripts/test.lua --suite ui
nvim --headless -u tests/minimal_init.lua -l scripts/test.lua --suite all

# Machine-readable runner report
nvim --headless -u tests/minimal_init.lua -l scripts/test.lua --suite all --report /tmp/nvim_cockpit-report.json

# Explicitly update the UI reference screenshot (never automatic on failure)
NVIM_FORGE_UPDATE_SCREENSHOTS=1 nvim --headless -u tests/minimal_init.lua -l scripts/test.lua --suite ui

# Interactive / headless development instance with isolated HOME/XDG
nvim -l scripts/dev.lua
nvim -l scripts/dev.lua --headless -- -c "lua io.stdout:write('ok\\n')" -c "qa!"

# Health check and help tags
nvim --headless -u tests/minimal_init.lua -c "checkhealth nvim_cockpit" -c "qa!"
nvim --headless -u NONE -c "helptags doc" -c "qa!"

# Optional static tooling when installed
stylua --check .
selene .
```

The test runner sets the project root from its own path and works from any cwd.
Exit codes: `0` pass, `1` test failure, `2` invalid runner arguments, `3` missing
test dependency (`mini.test` not installed — run `lx sync --lua-version 5.1`).
An empty case set is never treated as a pass. On Windows PowerShell use
`$env:NVIM_FORGE_UPDATE_SCREENSHOTS = "1"` before the update command.

## Usage

```lua
require("nvim_cockpit").setup({
  targets = {
    demo_panel = {
      root = vim.fn.expand("~/dev/demo_panel"),
      entry = "demo_panel",
      modules = { "demo_panel", "demo_panel.ui" },
      mode = "managed",
      watch = true,
    },
  },
  reload = { debounce_ms = 200 },
  blackbox = { enabled = true, capacity = 5000, max_bytes = 2097152 },
})

-- Public API
local cockpit = require("nvim_cockpit")
local info = cockpit.status()
local run_id, run = cockpit.reload("demo_panel")
cockpit.watch("demo_panel", "off")
local page = cockpit.events.query({ after_seq = 0, limit = 200 })
local resources = cockpit.resources.snapshot("demo_panel")
local differences = cockpit.resources.diff(before, after)
local run_info = cockpit.runs.get(run_id)
cockpit.freeze()
cockpit.resume()
local export_path = cockpit.export()
cockpit.shutdown()
```

`setup(opts)` validates the full configuration (`enabled`, `prefix`, `targets`,
`reload.debounce_ms`, `blackbox`), rejects unknown keys/wrong types/duplicate
module ownership/preload or runtimepath shadowing and prepares listeners
before swapping state. Identical repeated setup is a no-op; failures leave the
old configuration and listeners intact. `shutdown()` is idempotent and status
queries after shutdown never restart listeners.

Commands:

- `:NvimCockpitStatus` — version, capabilities, dependency state, target
  generations/recent run ids and recent failures.
- `:Cockpit reload <target>` — manual reload, prints the run id and status.
- `:Cockpit watch <target> on|off` — automatic save trigger control.
- `:Cockpit toggle | timeline | resources` — diagnosis panel (see below).
- `:Cockpit freeze | resume` — freeze/resume the blackbox; resume records the
  skipped-event gap.
- `:Cockpit export` — write sanitized JSONL to a new 0600 file and print its
  path.

Run states: `running`, `ok`, `precheck_failed`, `recovered`,
`restart_required`. Only `ok` means the new revision is active; `recovered`
means the old revision was rebuilt in a new generation after a failed new
setup/require/health check. Precheck failures keep the old generation and
window. Cleanup failures or failed recovery stop switching, report
`restart_required` and disable automatic reload for that target.

The diagnosis panel is a floating window with Timeline and Resources pages:
`<Tab>` switches pages, `<CR>` jumps to a validated source file/line, `q`
closes and restores focus, `f` toggles the Timeline failure filter. Missing
source files show a warning instead of creating an empty buffer. The panel
refits on `VimResized`, ignores its own `ui.panel` events and stops rendering
after close.

### Hot reload contract

Managed target modules live under `<root>/lua/` and define functions/data at
top level. They export:

- `setup(scope, state)` — create resources through `scope` (`buffer`, `window`,
  `create_augroup`, `autocmd`, `keymap`, `timer`, `subscribe`, `schedule`,
  generic `register`); state is preserved across reloads.
- `snapshot()` — return a plain-data Lua table of business state (top level must
  be a table; `nil` or booleans fail verification, tables must not be cyclic).
- `teardown()` — custom cleanup; called after callbacks are frozen and before
  scope resources are released in reverse creation order.
- optional `health()` — returning false or `{ ok = false }` fails verification.

Configured roots are the only trusted locations; canonical path checks reject
same-prefix directories, escaping symlinks and non-manifest files. Saves are
debounced per target (200 ms default), merged into one reload; saves during a
running reload coalesce into one follow-up reload for that target.

### Blackbox

Events are normalized and redacted before storing: `schema_version`, `seq`,
`monotonic_ns` (decimal string), `target`, `generation`, `run_id`, `kind`,
`level`, `source`, `resource_id`, optional `parent_seq` and whitelisted
`details`. Raw messages, tokens, bodies, keystrokes, environment values and
absolute paths are never retained. The ring buffer enforces count (5000),
encoded bytes (2 MiB) and per-event size (4 KiB, UTF-8-safe truncation).
Critical subscriber/runtime errors auto-freeze the blackbox at the failure
scene; further events are counted as a gap and resume writes a
`blackbox.resumed` event. Query results are deep copies; export files are
private 0600 JSONL and never overwrite existing files.

### Independent resource verification

Tests cross-check scope bookkeeping against Neovim APIs (`:autocmd`, window,
buffer and keymap enumeration), use a timer factory for deterministic queued
callbacks and verify that non-target plugin resources survive cleanup
failures.

## Project layout

| Path | Purpose |
|---|---|
| `lua/nvim_cockpit/init.lua` | Public API: setup/status/show/reload/watch/freeze/resume/export/panel/shutdown |
| `lua/nvim_cockpit/config.lua` | Defaults, validation, merge for targets/reload/blackbox |
| `lua/nvim_cockpit/health.lua` | `:checkhealth nvim_cockpit` integration |
| `lua/nvim_cockpit/events.lua` | Normalization, redaction, seq, reentrant queue, RxLua adapter |
| `lua/nvim_cockpit/scheduler.lua` | Per-key debounce, injectable clock, main-loop generation checks |
| `lua/nvim_cockpit/runs.lua` | Run registry, terminal states and completed-run eviction |
| `lua/nvim_cockpit/blackbox.lua`, `ring.lua`, `export.lua` | Bounded storage, auto-freeze/gap, JSONL export |
| `lua/nvim_cockpit/targets.lua`, `reload.lua` | Whitelist/ownership, precheck, generations, recovery, BufWritePost watch |
| `lua/nvim_cockpit/scope.lua`, `resources.lua` | Scoped resources, reverse cleanup, snapshots/diffs |
| `lua/nvim_cockpit/ui/panel.lua`, `ui/jump.lua` | Floating Timeline/Resources panel and validated source jump |
| `plugin/nvim_cockpit.lua` | Lightweight entry: registers `:NvimCockpitStatus` and `:Cockpit` lazily |
| `tests/fixtures/demo_panel/` | Fictional demo plugin (title, three items, Enter counter, delayed ui submodule, async helpers) |
| `tests/helpers/` | Integration child API, fixture copying and fake scheduler clock helpers |
| `tests/unit/test_*.lua` | Config, health, ring, events, scheduler, runs, scope, reference boundaries |
| `tests/integration/test_*.lua` | Plugin commands, H01-H10, C01-C02, E01/E02/E04, L01-L03, B02-B05 |
| `tests/ui/test_status_ui.lua`, `test_panel_ui.lua` | Child Neovim key/screen UI tests and panel jump/resize/focus tests |
| `tests/screenshots/status_ui.txt` | Committed UI reference screenshot baseline |
| `scripts/test.lua` | Native test runner (mini.test collector/reporter + JSON report) |
| `scripts/verify.lua`, `scripts/verify/managers.lua`, `scripts/verify/feature.lua` | Native manager/feature verification entry, shared manager logic and feature assertions |
| `scripts/dev.lua` | Isolated dev instance launcher |
| `doc/nvim_cockpit.txt` | Neovim help |
| `lux.toml` / `lux.lock` | Lux manifest and lockfile (runtime `rxlua ==0.0.3`; test-only `mini-nvim`) |
| `docs/plans/`, `docs/notes/` | Development plan, lume/lurker study, dependency decision |
| `THIRD_PARTY.md` | Third-party notices and reference study credits |
| `.agents/rules/` | Shared project rules for humans and AI agents |
| `.agents/skills/`, `.claude/skills/` | Upstream nvim-pilot skills (when MCP integration is enabled) |
| `.mcp.json`, `.codex/config.toml` | Local stdio `nvim-pilot` client configs (when enabled) |

## Adding a feature (example command)

1. Read `.agents/rules/architecture.md` and `.agents/rules/neovim-api.md`.
2. Add implementation and validation in `lua/nvim_cockpit/init.lua` (and
   `config.lua` if a new option is needed).
3. Register any new user command in `plugin/nvim_cockpit.lua` with a lazy
   `require("nvim_cockpit")` callback.
4. Extend unit/integration tests (and `tests/smoke.lua` if appropriate);
   update the UI fixture/screenshot only when the screen changes, using the
   explicit `NVIM_FORGE_UPDATE_SCREENSHOTS=1` command.
5. Run `lx sync --lua-version 5.1` (if manifests changed) and the test suites;
   update `doc/nvim_cockpit.txt` and README.

## Dependencies

Lux manages Lua dependencies:

```bash
lx add <rock>@<version>           # runtime dependency (edit via Lux, then review diff)
lx add --test <rock>@<version>    # test dependency
lx sync --lua-version 5.1
```

- Commit `lux.toml` and `lux.lock`; never commit `.lux/`.
- The default profile is Lua `5.1`, which matches Neovim's LuaJIT ABI.
- `tests/minimal_init.lua` loads the same dependency versions from
  `.lux/5.1/` (including `test_dependencies`) and skips the installed snapshot
  of this project so live source edits always win.
- nvim-cockpit declares one runtime Lua dependency (`rxlua = "==0.0.3"`).
  Developer and test environments load it from `.lux/5.1` via `lx sync`;
  consumers use the rockspec or install `rxlua` 0.0.3-1 explicitly. See
  `THIRD_PARTY.md` and `.agents/rules/dependencies.md`.

## Release without nvim-forge

```bash
# 1. Replace OWNER in lux.toml [source] with your repository owner.
# 2. Commit, then tag the release (v<version> is used in the source URL).
git add -A && git commit -m "release 0.1.0"
git tag v0.1.0

# 3. Generate and inspect the rockspec (runtime modules/dependencies only).
lx generate-rockspec --lua-version 5.1 --version 0.1.0
# -> nvim-cockpit-0.1.0-1.rockspec

# 4. Optional local consumer check (Lux tree; requires LuaRocks/Git access
#    for the source URL or a local file:// source archive).
lx install-rockspec --lua-version 5.1 --tree /tmp/consumer-tree \
  nvim-cockpit-0.1.0-1.rockspec
```

## Consumer installation

- **Git / native pack:** add this repository to `runtimepath` or a
  `pack/*/start/` directory and install the `rxlua` 0.0.3-1 module (`rx`) on
  Neovim's Lua search path (for example with LuaRocks into the Neovim data
  directory, or a LuaRocks-capable manager). Missing RxLua produces an install
  hint in status/health/subscribe while core recording and status still work.
- **LuaRocks:** install the generated rockspec through LuaRocks or Lux
  (`lx install-rockspec` or `luarocks --lua-version=5.1 make --tree <tree> ...`);
  the rockspec declares `rxlua ==0.0.3` and resolves it automatically. Native C
  modules must match the Lua 5.1 ABI used by Neovim's LuaJIT. The generated
  rockspec installs Lua modules only (no `plugin/`, `doc/`, `LICENSE` or
  `rxlua.lua` copy); for commands and help, pair it with a runtimepath
  companion from the source archive and expose the installed Lua tree:

  ```bash
  equivalent_src=/path/to/extracted/nvim-cockpit-0.1.0
  companion="${XDG_DATA_HOME:-$HOME/.local/share}/nvim/site/pack/cockpit/start/nvim-cockpit"
  mkdir -p "$companion"
  cp -R "$equivalent_src/plugin" "$equivalent_src/doc" "$equivalent_src/LICENSE" "$companion/"
  nvim --headless -u NONE -c "helptags $companion/doc" -c "qa!"
  ```

  ```lua
  local tree = "/path/to/luarocks-tree"
  package.path = tree .. "/share/lua/5.1/?.lua;" .. tree .. "/share/lua/5.1/?/init.lua;" .. package.path
  ```

  Then `require("nvim_cockpit")` and `require("rx")` load from the installed
  tree, while `:NvimCockpitStatus`, `:Cockpit` and `:help nvim_cockpit` load
  from the companion runtimepath directory (verified by `scripts/d03_check.lua`).

## Help tags, build outputs and delivery

- **`doc/tags`:** generated, not shipped initially. After changing
  `doc/nvim_cockpit.txt` or other help, run `nvim-forge docs`, review the
  generated `doc/tags`, commit it together with the help change, then run
  `nvim-forge docs --check` (read-only). A clean checkout without tags reports
  `helptags_missing`; stale tags report `helptags_outdated`. Native equivalent:
  `nvim --headless -u NONE -c "helptags doc" -c "qa!"`.
- **Root rockspec:** `nvim-forge build` runs `lx generate-rockspec`, which
  writes `<package>-<version>-1.rockspec` in the project root during
  validation. If absent it appears after a successful build; a customized file
  is preserved byte-for-byte (`existing_rockspec_preserved`) while `dist/`
  receives the fresh rockspec; on failure the previous state is restored with
  no new residue (symlinks are refused). For delivery, build in an isolated
  copy, record pre-build file state and collect artifacts only from `dist/`.
  Do not commit root generated files by default and never batch-delete or
  `.gitignore` all `*.rockspec`.
- **Build vs install verification vs publish eligibility:** a successful build
  only means `dist/` artifacts were produced. `--verify-install` executes a
  real local rockspec install check for LuaRocks-capable templates; for
  Git-only projects it is `skipped` (`verify_install_skipped`) with
  `luarocks_publishable: false`. `nvim-forge publish --dry-run` reports
  eligibility and plans commands without side effects.
  `source_owner_placeholder` is an independent warning about `OWNER` in
  `lux.toml`; replacing `OWNER` does not lift a Git-only restriction.

## Development rules

- `.agents/rules/architecture.md`
- `.agents/rules/lua-style.md`
- `.agents/rules/neovim-api.md`
- `.agents/rules/dependencies.md`
- `.agents/rules/testing.md`
- `.agents/rules/debugging.md`

`AGENTS.md` and `CLAUDE.md` point to the same shared rule set.
