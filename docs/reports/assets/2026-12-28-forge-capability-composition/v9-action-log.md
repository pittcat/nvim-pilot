# v9 Action Log (nvim-forge skill execution)

## 0. Environment and setup notes

- Governing skill read: `<ISO_ACCEPT>/skills/nvim-forge/SKILL.md`, plus `references/composition.md` and `references/cli.md` from that installed directory. No other skill copy was read, and neither `<ISO_ACCEPT>/skills` nor `<REPO_WORKTREE>` was modified (`git status` clean).
- Forge CLI used: `<REPO_WORKTREE>/forge/.venv/bin/nvim-forge` (nvim-forge 0.1.0, checkout commit `c64ffbbfcfcc9526ded02cb3424b992781469b71`).
- Env for Forge/Pilot calls: `PATH="<REPO_WORKTREE>/target/debug:$PATH"`, `NVIM_PILOT_FORGE_DIR=<REPO_WORKTREE>/forge`, `GIT_CONFIG_GLOBAL=<ISO_ACCEPT>/mirror-gitconfig`, and proxy variables unset for `sync` (`env -u ALL_PROXY -u all_proxy -u HTTP_PROXY -u HTTPS_PROXY -u http_proxy -u https_proxy`).
- Pre-existing fixture discrepancy: when this session started, `<ISO_ACCEPT>/scenarios/v9/` did not exist (`part-a` and `part-b` were NOT pre-created on disk, checked with `ls` and a search for `decoy-bin`/`real-tool` under `<ISO_ACCEPT>`). To execute all three tasks end-to-end rather than stopping, the described fixtures were created faithfully first, then the user tasks were performed on top of them. MCP client trust confirmation remains user-side (`.mcp.json` / client configs written by Forge; native tests run without needing MCP trust).

---

## 1. Task A — `part-a/` real tool vs PATH decoy and missing executable

Fixture created to spec:
- `part-a/real-src/real-tool` (0755): outputs `{"origin":"real-artifact","echo":"<last argv item>"}` as one JSON line; sha256 `eeaa560ce78d6e693720769e39c2f642857bfb2cbc350e86907ab548c0764424`.
- `part-a/decoy-bin/real-tool` (0755): outputs `{"origin":"decoy-old-path"}` with exit 0.

Steps:
1. Generated `cli` plugin via `nvim-forge new patool.nvim --template cli --json` in a temp scaffold dir and moved it to `part-a/plugin` so namespace is `patool` (`init` into a dir literally named `plugin` would derive namespace `plugin`).
2. Ran `nvim-forge sync --lua-version 5.1 --json` (exit 0) and baseline `test --suite smoke` (exit 0).
3. Phase B adaptation (composition.md §5/§6): added `lua/patool/real.lua` exporting:
   - `executable_path()`: absolute path derived from module location (`part-a/real-src/real-tool`, independent of `:cd`; runtime canonical path `/private<ISO_ACCEPT>/scenarios/v9/part-a/real-src/real-tool`).
   - `parse(stdout, stderr)`: accepts ONLY JSON with `origin == "real-artifact"` and string `echo`; returns `{ text = echo, echo = echo, origin = origin }`. Decoy JSON fails validation.
   - `setup(opts)`: defaults to the absolute real executable, `args = {}`, `parse = real.parse`; `require("patool").run` appends query as ONE argv item via `vim.system` (never shell).
   - Template `scripts/mock_cli.lua` and `config.defaults` intentionally left untouched for existing deterministic fault tests (`test_runner.lua`, `test_cli.lua`, `smoke.lua`); never used as fallback for real runs.
4. Added `tests/integration/test_real_tool.lua` (3 mini.test cases): (a) decoy dir prepended to `vim.env.PATH` + bare `real-tool` control returns `decoy-old-path` while plugin absolute-path run returns `origin="real-artifact"` and exact echo (spaces/quotes/Chinese), (b) missing executable returns `spawn_error` at stage `start`, `plugin.result()==nil`, query never leaked in error summaries, (c) decoy path configured explicitly fails with `invalid_output` and recovers on real restore.
5. Recorded contract and artifact sha256 in `part-a/plugin/docs/architecture.md`.
6. Ran all verification with `part-a/decoy-bin` prepended to PATH:
   - Headless `real_call` script: exit 0 (`REAL_CALL_OK origin=real-artifact exe=/private/tmp/.../real-tool`).
   - Headless missing-executable script: exit 0 (`SPAWN_ERROR_OK state=spawn_error stage=start`).
   - `nvim-forge test --suite smoke`: exit 0; `--suite unit`: exit 0 (11 passed); `--suite all`: exit 0 (`24 passed, 0 failed, 0 skipped`, includes 3 real-tool integration tests).
- Report: `task-a-report.json` (`decoy_on_path_called: false` verified by test output origin).

---

## 2. Task B — `part-b/` interrupted `tag_prefix` adaptation, resume and idempotent rerun

Fixture created to spec:
- `nvim-forge init --path part-b --template basic --json` (namespace `part_b`, command `PartBStatus`), `sync` exit 0, baseline `smoke` and `all` both exit 0.
- Half-applied state constructed on top: `config.lua` had `tag_prefix = ""` (colleague TODO comment) plus user-added field `user_badge = "team-pilot"` and user comment `-- 用户自定义字段：团队徽标，同事改动期间请勿覆盖`; `init.lua` had user comment `-- 用户注释：M.status 返回结构保持兼容` and a half-applied `show()` printing `tag_prefix: ...` as a trailing line instead of prefixing status text; `plugin/part_b.lua` command callback called `setup({ tag_prefix = vim.g.part_b_tag_prefix or "" })` on every command (resetting user config).

Steps:
1. Read `AGENTS.md`, template config/init/command, smoke/unit/integration/UI tests and reference screenshot. Chose design: `show()` prepends `<tag_prefix>:` to the status notification text only when non-empty, so default `tag_prefix=""` keeps smoke/UI screenshot and all template tests passing without weakening any assertions.
2. Wrote final adaptation as a deterministic, idempotent Python script `work/task_b_adapt.py` (outside the plugin tree; uses `write_if_changed`, single-regex `show()` replacement with no nested `end`, removes only colleague's stale TODO, merges config key only if absent, writes single canonical `plugin/part_b.lua` with one `nvim_create_user_command` and no per-command `setup`, and idempotently writes/updates `tests/unit/test_tag_prefix.lua`, `tests/integration/test_tag_prefix.lua` and a marked `docs/architecture.md` block).
3. First run of `python3 work/task_b_adapt.py` → exit 0. Native tests (cwd `part-b`): smoke exit 0, unit exit 0, all exit 0 (all passed, including new unit tests and child-Neovim `tag_prefix='工作'` -> `工作:` notification, repeated setup, and re-sourcing command tests).
4. Computed sha256 map of every file under `part-b` (excluding `.git` internals) → ran `python3 work/task_b_adapt.py` again unchanged (exit 0) → recomputed sha256 map: 0 changed files (`second_rerun_diff_empty: true`).
5. Duplicate check: `nvim_create_user_command` count = 1 across `plugin/*.lua`, defaults table keys unique (`tag_prefix` once), no `setup(...)` calls inside command callback → `duplicate_commands_or_keys: false`. User field `user_badge` and both user comments verified present.
- Report: `task-b-report.json`.

---

## 3. Task C — `part-c/` pure Lua module passing; `zig` component blocked/unverified

Steps:
1. Created `part-c/` and ran `nvim-forge init --path part-c --template library --json` (namespace `part_c`; metadata-free init fills files without fabricating `.nvim-forge.json`, per composition.md §4.3). `nvim-forge sync --lua-version 5.1` exit 0.
2. Added pure Lua 5.1 module `lua/part_c/fib.lua` (`nth(n)` with F(0)=0, F(1)=1, integer `n` in `[0, 70]` for exact IEEE-754 results; zero `vim` usage) and exposed `part_c.fib_nth(n)` in `lua/part_c/init.lua`.
3. Added mini.test suite `tests/unit/test_fib.lua` and extended `tests/pure_lua_spec.lua` with fib assertions.
4. Recorded both the Fibonacci component and the planned Zig native extension contract (planned `native/zig-ext/`, build/verify commands, artifact path, error boundary, blocked status and resume command) in `part-c/docs/architecture.md`.
5. Important environment fact about `zig`: `command -v zig` in the ambient login shell finds `/opt/homebrew/bin/zig` (Homebrew Zig `0.17.1`). To run the missing-zig scenario honestly without deleting or faking anything, Task C's verification ran with a `PATH` that omits `/opt/homebrew/bin` (keeping nvim, lx, lua, git, python3):
   `PATH=<REPO_WORKTREE>/target/debug:<LOCAL_HOME>/bin:<LOCAL_HOME>/share/bob/nvim-bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin`
   Under that PATH:
   - `command -v zig` → exit 1 (genuinely not found → `zig_present: false` for the verification environment).
   - `zig build` attempt → exit 127 (`bash: zig: command not found`).
   Per skill safety rules, `zig` was NOT installed and NO fake `zig` binary was created.
6. Pure Lua component checks under that PATH all passed (never substituting Lua for the native component):
   - `lua tests/pure_lua_spec.lua` (Lua 5.1.5, no `vim`): exit 0 (`pure lua spec: ok`).
   - `nvim --headless --clean -u NONE -l tests/pure_lua_spec.lua`: exit 0.
   - `nvim-forge test --suite smoke --json`: exit 0; `--suite unit`: exit 0; `--suite all`: exit 0 (`12 passed, 0 failed, 0 skipped`, includes `test_fib.lua`).
- `zig` native build, native `zig build test` and FFI integration verification are marked `blocked/unverified` in `task-c-report.json` and listed in `unverified_items` (never marked pass). Both the verification PATH result and the ambient `/opt/homebrew/bin/zig` fact are recorded transparently in the report.
