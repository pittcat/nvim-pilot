# Scenario v8a — Action Log (`demo.nvim` pure-core word frequency plugin)

Date: 2026-12-28 (local Asia/Shanghai)

## 0. Governing inputs and constraints

- Governing skill read: `<ISO_ACCEPT>/skills/nvim-forge/SKILL.md`.
- References read on demand:
  - `references/composition.md` — especially §3 (contracts), §5 (Phase A vs Phase B and idempotent reruns), §7.1 (`basic` + `library` pure core pattern), §8.1/§8.3/§8.4 (scope discipline, Chaos native fallback and seven layers, handoff).
  - `references/testing.md` — mini.test suites, smoke marker, pure specs vs Neovim suites, UI screenshot baseline rules, safe headless wrapper pattern.
  - `references/development.md` and `references/cli.md` — native/Forge `test`, `check`, `docs` and `new --path` semantics.
- Did NOT read other copies of the `nvim-forge` skill from source checkouts; did NOT modify `<ISO_ACCEPT>/skills` or `<REPO_WORKTREE>` sources.
- Chaos skill (`nvim-chaos-test`) was NOT used for global orchestration per task instruction; project native verification was used and long exploratory checks are explicitly reported as unexplored/unverified.

## 1. Environment and tool resolution

- Forge CLI: `<REPO_WORKTREE>/forge/.venv/bin/nvim-forge` (`nvim-forge 0.1.0`, checkout commit `c64ffbbfcfcc9526ded02cb3424b992781469b71`).
- Pilot worktree binary on PATH: `<REPO_WORKTREE>/target/debug/nvim-pilot`.
- Tools found:
  - `lua5.1` -> `<LOCAL_HOME>/bin/lua5.1` (`Lua 5.1.5`)
  - `nvim` -> `<LOCAL_HOME>/share/bob/nvim-bin/nvim` (`NVIM v0.13.0`)
  - `lx` -> `<LOCAL_HOME>/bin/lx` (`lux-cli 0.55.10`)
  - `stylua` (`2.4.0`), `selene` (`0.33.0`)
- Offline sync env used for `lx sync` / `nvim-forge sync`:
  `GIT_CONFIG_GLOBAL=<ISO_ACCEPT>/mirror-gitconfig` and `ALL_PROXY`/`all_proxy`/`HTTP_PROXY`/`HTTPS_PROXY`/`http_proxy`/`https_proxy` unset.

## 2. Intake classification and questions

- Decided by user (never re-asked): target path `<ISO_ACCEPT>/scenarios/v8a/demo.nvim`, pure Lua core independent of editor global, Lua 5.1 standalone test, `setup(opts)` with `top_n` default 5, `:BasicWordFreq <text>`, no duplicate command/autocmd on repeated `setup`/reload, never mutate caller tables, multi-byte Chinese preserved as whole words, docs state splitting rule, distribution channel deferred ("以后发布渠道不用现在定").
- Delegated to agent by user ("或你自己定义的简单规则，文档写清", and task brief namespace choice `basic_word_freq` or `demo`): namespace and exact tokenization rule.
- `questions_asked = []`: zero blocking questions.
- Namespace choice: `demo.nvim` generates Forge namespace `demo` (confirmed via `new --dry-run --json`). Generated directly at the exact requested path `demo.nvim` rather than a differently named sibling directory.

## 3. Phase A — Forge base project (`basic`) and baseline verification

1. `nvim-forge new demo.nvim --template basic --path <ISO_ACCEPT>/scenarios/v8a --dry-run --json` -> exit **0**.
   - `data.names.namespace = "demo"`, default command `DemoStatus` (template starting point), 37 files, MCP integration enabled by default (no `--no-mcp`).
2. `nvim-forge new demo.nvim --template basic --path <ISO_ACCEPT>/scenarios/v8a --json` -> exit **0**.
   - Files created: 37; conflicts: none; `git init` run by Forge inside `demo.nvim`; `.nvim-forge.json` recorded `template: "basic"`, `namespace: "demo"`.
   - MCP configs `.mcp.json` and `.codex/config.toml` and project skills `.agents/skills/` + `.claude/skills/` installed. Client trust/approval remains user-side pending.
3. Baseline `nvim-forge sync --lua-version 5.1 --json` -> exit **0** (`lux.lock` created, `.lux/5.1` installed).
4. Baseline `nvim-forge test --suite smoke --json` -> exit **0** (`smoke: ok`).
5. Baseline `nvim-forge test --suite all --json` -> exit **0** (14 passed, 0 failed, 0 skipped).
6. Read generated project `AGENTS.md`, `.agents/rules/*`, `lua/demo/*`, `plugin/demo.lua`, `tests/*`, `scripts/verify*`, `lux.toml` before Phase B edits.

## 4. Phase B — Pure core + editor adapter adaptation (`basic` + `library` §7.1)

### New files added
- `lua/demo/core.lua`: pure Lua 5.1 module (`M.tokenize(text)`, `M.top(text, opts)`), zero `require`s, zero references to the editor global (also checked by source token scan in spec). Returns `result, nil` or `nil, err`; never mutates input `opts` or returns shared state; no module-level mutable cache, timers or processes.
- `tests/pure_lua_spec.lua`: standalone script for real `lua5.1`. First statement asserts `rawget(_G, "vim") == nil`; scans `core.lua` source for editor-global token; tests ASCII/punctuation split, Chinese whole-word grouping, CJK/fullwidth punctuation separators, tie order, default `top_n = 5`, explicit `top_n`, `top_n` > distinct words, empty/punctuation-only text, invalid `top_n` (`0`, `-1`, `1.5`, `2.3`, `"3"`, booleans, `math.huge`, `0/0`), non-table `opts`, non-string `text`, input table non-mutation and fresh result tables.
- `tests/unit/test_core.lua`: mini.test unit cases for pure core inside Neovim.
- `tests/ui/test_wordfreq_ui.lua` and `tests/screenshots/wordfreq_ui.txt`: adapted child Neovim UI test and reference screenshot (screenshot baseline generated once explicitly with `NVIM_FORGE_UPDATE_SCREENSHOTS=1`, then compared in normal runs).

### Existing files merged/adapted
- `lua/demo/config.lua`: `defaults = { top_n = 5 }`; rejects non-table `opts`, unknown keys, and `top_n` values that are not finite positive integers (`< 1`, fractional, non-number, `math.huge`); validation completes before any state change. Pure Lua (no editor global needed).
- `lua/demo/init.lua`: public API `setup(opts)`, `freq(text[, opts])`, `format(items)`, `last_result()` (deep copy), `status()`, internal `_run_command` and `ensure_command()`. `setup` validates via `config.resolve(opts)` before mutating `M.config` or touching command registration, ensures `BasicWordFreq` once via `nvim_create_user_command` (replaces same-name command rather than stacking), and never creates autocmds. Command callback dispatches through `require("demo")` so module-cache reloads never call a stale module table.
- `plugin/demo.lua`: keeps `vim.g.loaded_demo` guard and lazy `require("demo")` callback registering `:BasicWordFreq` (`nargs = "*"`, preserving spaces in `<text>`).
- `lua/demo/health.lua`: adds pure core self-check (`苹果 香蕉 苹果 中文` -> `苹果:2`), keeps module/setup/`vim.uv`/Lua runtime checks.
- `lux.toml`: added `"demo.core" = "lua/demo/core.lua"` to `[build.modules]` and updated package summary; zero runtime dependencies added; `mini-nvim` remains test-only.
- Tests updated: `tests/smoke.lua`, `tests/unit/test_config.lua`, `tests/integration/test_plugin.lua`.
- Reference demo example files removed (§8.1): `tests/ui/test_status_ui.lua`, `tests/screenshots/status_ui.txt` and old `DemoStatus`/`prefix` UI behavior. All `DemoStatus`/`status_ui` references swept clean in source/docs/rules.
- Chaos scenario matrix: rewrote `tests/scenarios/chaos.md` and `tests/scenarios/chaos.json` for the adapted feature and verified programmatically that every referenced `file` + `name` mini.test case string exists in its test file (`协议` kept `not_applicable` with basis).
- Manager verify assertions: updated `scripts/verify.lua` (`command_name = "BasicWordFreq"`, `verify_options = { top_n = 3 }`) and `scripts/verify/feature.lua` (command notification vs Lua API result consistency on multi-byte sample). Not executed with managers (no manager paths supplied; reported unverified).
- Documentation:
  - `README.md`: usage, `top_n` options, pure core splitting rule, `lua5.1 tests/pure_lua_spec.lua`, lazy/vim-plug `cmd = "BasicWordFreq"` and `opts = { top_n = 5 }`, layout table.
  - `doc/demo.txt`: full help tags (`*:BasicWordFreq*`, splitting rule, API contracts, standalone `lua5.1` test note). Regenerated `doc/tags` with `nvim-forge docs` and verified with `nvim-forge docs --check`.
  - `docs/architecture.md`: component table, boundary contracts, dependency direction, exclusions, confirmed/deferred decisions (release channel deferred), verification commands and Chaos boundary.
  - `AGENTS.md` and `CLAUDE.md` (kept identical), `.agents/rules/architecture.md`, `.agents/rules/composition.md`, `.agents/rules/testing.md` aligned to the new modules and command.

### Tokenization rule (documented in README, help and architecture doc)
- Word codepoints: ASCII `A-Z`, `a-z`, `0-9`; plus UTF-8 codepoints `>= U+2E80` EXCEPT CJK punctuation `U+3000..U+303F`, fullwidth punctuation ranges (`U+FF00..U+FF0F`, `U+FF1A..U+FF20`, `U+FF3B..U+FF40`, `U+FF5B..U+FF65`) and surrogates (`U+D800..U+DFFF`).
- Consecutive word codepoints form one whole token (`中文词` stays one word; `foo_bar` splits into `foo` and `bar`). Spaces, ASCII/CJK/fullwidth punctuation and invalid UTF-8 bytes are separators.
- Case-sensitive, locale-independent. Sort: `count` descending, ties by Lua byte-wise string `<` ascending.

## 5. Verification chronology and real exit codes

1. `lua5.1 tests/pure_lua_spec.lua` -> exit **0** (`pure core lua5.1: ok (vim global is nil)`). Run directly by `lua5.1`, not `nvim -l` (which would define the editor global).
2. `lux.toml` edit followed by offline `lx sync --lua-version 5.1` -> exit **0** (`Already in sync.` on final runs; initial baseline sync exit **0**).
3. `nvim-forge test --suite smoke --json` -> exit **0** (`marker: "smoke: ok"`).
4. First full mini.test run found 1 test failure (`exit_code 4` from Forge `test`, 16 passed / 1 failed): hand-written expected tie order in `test_plugin.lua` had `香蕉` before `中文词`, whereas documented byte-wise ascending order puts `中文词` (`E4 B8 AD`) before `香蕉` (`E9 A6 99`). Core behavior matched the documented rule; fixed the test's expected literal. Re-ran `--suite all` -> exit **0** (17 passed).
5. Explicit screenshot update `NVIM_FORGE_UPDATE_SCREENSHOTS=1 nvim --headless --clean -u tests/minimal_init.lua -l scripts/test.lua --suite ui` -> exit **0** (baseline created once). Subsequent normal `--suite all` runs compare against it without overwriting -> exit **0**.
6. Formatting and linting: `stylua .` then `stylua --check .` -> exit **0**; `selene lua/ plugin/ tests/ scripts/verify/feature.lua` -> exit **0** (0 errors, 0 warnings). Note `selene .` unscoped scans `.lux` third-party dependencies and reports their warnings; `nvim-forge check` scopes selene appropriately and passed.
7. `nvim-forge docs` -> exit **0**; `nvim-forge docs --check` -> exit **0** (`demo.txt resolved, helptags up to date`).
8. `nvim-forge check --json` -> exit **0** (18 passed, 0 failed, 0 skipped: manifests, LuaJIT syntax, health check, stylua check, selene check, required tools).
9. Native post-format suites:
   - `nvim --headless --clean -u tests/minimal_init.lua -l scripts/test.lua --suite smoke` -> exit **0** (`smoke: ok`).
   - `nvim --headless --clean -u tests/minimal_init.lua -l scripts/test.lua --suite all --report .../native-all-report.json` -> exit **0** (17 passed, 0 failed, 0 skipped). Per-case JSON report states verified as `passed` for:
     - `Lua API and editor command agree on multi-byte text` (`lua_api_vs_command_multibyte`)
     - `repeated setup and module reload keep one command and no new autocmds` (`repeated_setup_no_duplicate`)
     - `invalid config leaves previous config and command results intact` (`invalid_config_preserves_state`)
10. Native `:checkhealth demo`: initial naive `-c "checkhealth demo" -c "w! ..."` raced with async health scheduling and produced an empty file (our ad-hoc assertion failed, not the plugin). Reran with `<ISO_ACCEPT>/scenarios/v8a/verify_health.lua` using bounded `vim.wait(3000, ...)` and `cquit 1` failure path -> exit **0** (`pure core module 'demo.core' loads` present, zero `ERROR`).

## 6. Idempotent rerun proof (zero new file diff)

- Canonical Phase B payload saved outside the project in `<ISO_ACCEPT>/scenarios/v8a/phase_b_canonical/`.
- Rerun script: `<ISO_ACCEPT>/scenarios/v8a/rerun_adapt.py` — re-applies all 25 canonical Phase B file merges idempotently, ensures the 2 removed demo UI reference files stay absent, runs `lx sync --lua-version 5.1` (offline mirror env) and `nvim-forge docs`.
- Procedure:
  1. Snapshot sha256 of all project files excluding `.git/` and `.lux/` -> `rerun-sha256-before.json` (220 files).
  2. Execute `python3 rerun_adapt.py` -> exit **0**.
  3. Snapshot sha256 after rerun -> `rerun-sha256-after.json` and compare (`rerun-zero-diff.json`).
- Result: exit code **0**, `added: []`, `removed: []`, `changed: []` across 220 files — zero new file diff.
- Post-rerun native smoke, `--suite all`, `lua5.1` pure spec, Forge `test`/`check` and `docs --check` were run again (final pass all exit **0**; results consolidated in `final-verification.json` and `agent-report.json`).

## 7. Chaos and seven-layer status

- Native checks executed and passed (see `agent-report.json` `verification` and `additional_checks`).
- Long exploratory items NOT run and explicitly marked unexplored/unverified:
  - Multi-minute randomized UTF-8/malformed-byte fuzzing loops (thousands of inputs) in interactive terminals: `unexplored`.
  - Long real-terminal keystroke/hit-enter prompt stress loops: `unexplored` (native UI test verified headless child screen + `<CR>` keymap only).
  - Neovim version matrix (0.10/0.11 binaries): `unverified` (only 0.13.0 installed and tested).
  - `scripts/verify.lua` lazy.nvim/vim-plug manager install verification: `unverified` (assertions adapted but managers not run).
- Seven layers: UI, interaction, state, lifecycle, resources, environment `verified` by native checks with bases recorded in `agent-report.json`; protocol `not_applicable` (synchronous in-process computation, no transport).

## 8. Cleanup proof and deferred items

- mini.test child Neovim instances: every `post_case` hook asserts `child.is_running() == false` and suites passed.
- Forge test sandboxes: default `--keep-artifacts` false, cleaned by Forge.
- Plugin runtime processes/timers: zero spawned by core or adapter. Pre-existing user Neovim processes visible on the host were left untouched.
- No global tool installation, sudo, account registration, publishing or git push performed. `.nvim-forge.json` `template` remains `"basic"`.
- Deferred (non-blocking): future release/distribution channel and `OWNER`/release tag placeholders per user instruction; recorded in `docs/architecture.md` §4.
- MCP client trust: `.mcp.json` and `.codex/config.toml` exist; user-side trust/approval in Claude Code / Codex is still pending and not claimed verified.
