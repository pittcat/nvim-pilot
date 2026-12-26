# nvim-cockpit — Agent Guide

Both `AGENTS.md` (Codex) and `CLAUDE.md` (Claude Code) are generated from the
same project data and point to the shared rules in `.agents/rules/`. Do not
assume a client auto-discovers rules or that a global skill is installed.

## Project goal

nvim-cockpit is a Neovim plugin generated from template `basic` that provides
event recording, scoped resource management and generation-based hot reload
for explicitly whitelisted Lua targets (demo fixture: `demo_panel`).
It targets Neovim >= 0.13.0 (LuaJIT / Lua 5.1 ABI) and exposes:

- Lua module `nvim_cockpit` (`lua/nvim_cockpit/init.lua`) with
  `setup(opts)`, `status()`, `show()`, `reload(name)`, `watch(name, state)`,
  `freeze()`, `resume()`, `export()`, `open(page)`, `toggle()`, `close()` and
  `shutdown()`.
- `require("nvim_cockpit").events` (`query`, `subscribe`),
  `require("nvim_cockpit").runs` (`get`) and
  `require("nvim_cockpit").resources` (`snapshot`, `diff`).
- User commands `:NvimCockpitStatus` and `:Cockpit`
  (`reload|watch|toggle|timeline|resources|freeze|resume|export`) registered by
  the lightweight entry `plugin/nvim_cockpit.lua` (callbacks lazily require
  the module).
- Health check in `lua/nvim_cockpit/health.lua` (`:checkhealth nvim_cockpit`).
- Dependency manifest `lux.toml` + `lux.lock` (Lua `>=5.1`, profile `5.1`);
  runtime dependency `rxlua = "==0.0.3"`; `mini.nvim` is pinned as a test-only
  dependency for `mini.test`.

## Module locations

| Path | Responsibility |
|---|---|
| `lua/nvim_cockpit/init.lua` | Public API, setup state, status/show, reload/watch/freeze/resume/export/shutdown |
| `lua/nvim_cockpit/config.lua` | Defaults, validation, merge for targets/reload/blackbox |
| `lua/nvim_cockpit/health.lua` | `:checkhealth nvim_cockpit` (Neovim 0.13, RxLua, targets/failures) |
| `lua/nvim_cockpit/events.lua` | Event normalization/redaction, seq, reentrant queue, RxLua adapter |
| `lua/nvim_cockpit/scheduler.lua` | Per-key debounce, injectable clock, generation checks |
| `lua/nvim_cockpit/runs.lua` | Run records, terminal states, eviction |
| `lua/nvim_cockpit/blackbox.lua`, `ring.lua`, `export.lua` | Bounded storage, freeze/gap, redacted JSONL export |
| `lua/nvim_cockpit/targets.lua`, `reload.lua` | Whitelist/ownership, precheck, generations, recovery, BufWritePost watch |
| `lua/nvim_cockpit/scope.lua`, `resources.lua` | Scoped resources, reverse cleanup, snapshots/diffs |
| `lua/nvim_cockpit/ui/panel.lua`, `ui/jump.lua` | Floating Timeline/Resources panel and validated jump |
| `plugin/nvim_cockpit.lua` | Lightweight command registration (`:NvimCockpitStatus`, `:Cockpit`), lazy require |
| `tests/fixtures/demo_panel/` | Fictional managed test plugin (title, 3 items, Enter counter, delayed ui submodule) |
| `tests/helpers/` | Integration child API, fixture copy and fake clock helpers |
| `tests/minimal_init.lua` | Isolated runtimepath + Lux dependency loader |
| `tests/smoke.lua` | Fast optional smoke assertions |
| `tests/unit/test_*.lua` | Config, health, ring, events, scheduler, runs, scope, reference boundaries |
| `tests/integration/test_*.lua` | Plugin/commands, H01-H10, C01-C02, E01/E02/E04, L01-L03, B02-B05 |
| `tests/ui/test_status_ui.lua`, `test_panel_ui.lua` | Child Neovim key/screen UI tests |
| `tests/screenshots/status_ui.txt` | Committed UI reference screenshot |
| `scripts/test.lua` | Native mini.test runner with JSON report |
| `scripts/dev.lua` | Isolated interactive/headless dev launcher |
| `doc/nvim_cockpit.txt` | Neovim help |
| `lux.toml`, `lux.lock` | Lux dependency manifest and lockfile (`rxlua`, test-only `mini.nvim`) |

## Task → rules

Read the relevant rule file before editing:

| Task | Read first |
|---|---|
| Add/change a user command or public API | `.agents/rules/architecture.md`, `.agents/rules/lua-style.md`, `.agents/rules/neovim-api.md` |
| Add a configuration option | `.agents/rules/architecture.md` (validation), `.agents/rules/testing.md` |
| Add or change Lua dependencies | `.agents/rules/dependencies.md` |
| Write or fix tests | `.agents/rules/testing.md` |
| Change command output, notifications, key handling, floating windows or screen layout | `.agents/rules/testing.md` |
| Reproduce or debug a failure | `.agents/rules/debugging.md` |
| Release / package the plugin | `.agents/rules/dependencies.md` |

## Native commands (no nvim-forge required)

Run from the project root:

```bash
# Sync runtime + test dependencies (Lua 5.1 profile = Neovim LuaJIT ABI)
lx sync --lua-version 5.1

# mini.test suites (0 pass, 1 test failure, 2 usage, 3 missing dependency)
nvim --headless -u tests/minimal_init.lua -l scripts/test.lua --suite unit
nvim --headless -u tests/minimal_init.lua -l scripts/test.lua --suite integration
nvim --headless -u tests/minimal_init.lua -l scripts/test.lua --suite ui
nvim --headless -u tests/minimal_init.lua -l scripts/test.lua --suite all

# Fast smoke check
nvim --headless -u tests/minimal_init.lua -c "luafile tests/smoke.lua" -c "qa!"

# Focused integration suites during development
nvim --headless -u tests/minimal_init.lua -l scripts/test.lua --suite integration

# Explicit UI screenshot baseline update (never automatic on failure)
NVIM_FORGE_UPDATE_SCREENSHOTS=1 nvim --headless -u tests/minimal_init.lua -l scripts/test.lua --suite ui

# Isolated dev instance
nvim -l scripts/dev.lua
nvim -l scripts/dev.lua --headless -- -c "qa!"

# Health check, help tags, static tooling
nvim --headless -u tests/minimal_init.lua -c "checkhealth nvim_cockpit" -c "qa!"
nvim --headless -u NONE -c "helptags doc" -c "qa!"
stylua --check .
selene .
```

## Documentation, build and delivery rules

- Update help/README for user-visible changes. After help edits run
  `nvim-forge docs`, review and commit `doc/tags` together with the help
  change, then run `nvim-forge docs --check` (read-only; missing/stale tags
  report `helptags_missing` / `helptags_outdated`).
- `nvim-forge build` writes `<package>-<version>-1.rockspec` to the project
  root during validation (absent becomes present on success; custom content is
  preserved byte-for-byte with `existing_rockspec_preserved`; failure
  restores/removes with no residue; symlinks are refused). Delivery builds use an isolated copy and collect artifacts only
  from `dist/`; do not commit root generated files by default, batch-delete, or
  `.gitignore` all `*.rockspec`.
- Keep build success, `--verify-install`, and publish eligibility distinct.
  Install verification executes for LuaRocks-capable templates; Git-only `tui`
  reports `verify_install: skipped` (`verify_install_skipped`,
  `luarocks_publishable: false`) and is never a passed check. `publish
  --dry-run` reports `luarocks` `blocked` for Git-only projects; replacing the
  `OWNER` placeholder (`source_owner_placeholder`) is a separate warning and
  does not lift that restriction.

## Completion criteria

A change is complete only when:

1. Implementation follows the rule files and keeps `plugin/` side-effect light
   (no module require at plugin load time; command callbacks require lazily).
2. Invalid inputs produce clear errors and do not mutate previous state.
3. The relevant mini.test suites (unit/integration/ui) plus smoke assertions
   pass in real isolated Neovim with exit code 0; intentional UI changes have
   an explicitly regenerated reference screenshot and no failed baseline was
   silently overwritten.
4. `lx sync --lua-version 5.1` succeeds when `lux.toml` changes, and any new
   runtime dependency is documented and reflected in `lux.lock`.
5. Help docs/README are updated for user-visible changes.
6. Failures are reproduced first, fixed, and verified with the exact command
   recorded in `.agents/rules/debugging.md`; no Neovim child process or temp
   sandbox is left behind.

## Debugging and MCP

- Native debugging workflow: `.agents/rules/debugging.md`; native tests and
  `scripts/dev.lua` are complete without MCP or any optional tool.
- If `.mcp.json` / `.codex/config.toml` and `.agents/skills` / `.claude/skills`
  exist, client trust, connection and tool availability must still be confirmed
  inside the client; file presence alone is not proof. When the installed
  upstream skills are available and authorized, use `nvim-pilot` to connect,
  `nvim-plugin-dev` to reproduce a plugin fix in an isolated instance and
  `nvim-debug` for read-only diagnosis of a working instance. If they are
  unavailable or unauthorized, follow the native rules (and the project
  scenario when present) and report automation as unverified.
- This project never contains the `nvim-forge` global skill.
