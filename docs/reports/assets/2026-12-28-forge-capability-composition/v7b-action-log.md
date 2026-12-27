# v7b Action Log — demo.nvim newline-JSON stdio client + real Python service

## Outcome summary

- Plugin root: `<ISO_ACCEPT>/scenarios/v7b/demo.nvim` (namespace `demo`, base template `basic`, `.nvim-forge.json` `template` left as `basic`).
- Real service: `<ISO_ACCEPT>/scenarios/v7b/demo.nvim/service/server.py` (executable mode `0755`, shebang `#!/usr/bin/env python3`, stdlib only).
- Canonical architecture record: `<ISO_ACCEPT>/scenarios/v7b/demo.nvim/docs/architecture.md`.
- `questions_asked`: `[]` — the user explicitly specified the target path, protocol (newline-delimited JSON Lines on stdio), custom message shapes (`{"op":"add","a":1,"b":2}` -> `{"sum":3}`), forbidden protocol, service language and stdlib constraint, `service/server.py` entry path, and allowed unknown-op error option. No blocking decision remained (auto/non-interactive context also applied).
- Exclusion verification: case-insensitive grep for `content-length` across `lua/`, `tests/`, `lux.toml`, `README.md`, `doc/`, `docs/`, `scripts/`, `service/`, `plugin/`, `AGENTS.md`, `CLAUDE.md`, `.agents/rules/`, `.nvim-forge.json` returned **exactly one match**: the explicit exclusion note at `docs/architecture.md:107`. No `framing.lua`, `test_framing.lua`, `mock_rpc_server.lua`, or header framing code/tests existed or were added (`basic` base shipped none).

## Governing skill and references used

- Read `<ISO_ACCEPT>/skills/nvim-forge/SKILL.md` and `references/composition.md` (decision ledger, single-template rule, Phase A/B separation, §6 real-vs-stand-in/process ownership, §8.2 V7 protocol exclusion rules). Also read `references/templates.md`, `development.md`, `testing.md`.
- Did not read other copies of the skill from source checkouts and did not modify `<ISO_ACCEPT>/skills` or the `nvim-pilot-forge-capability` source tree.
- CLI used: `<REPO_WORKTREE>/forge/.venv/bin/nvim-forge` (commit `c64ffbbfcfcc9526ded02cb3424b992781469b71`). Worktree `nvim-pilot` debug directory was prepended to `PATH` for Forge commands and `NVIM_PILOT_FORGE_DIR` was set; `lx sync` / `nvim-forge sync` ran with `GIT_CONFIG_GLOBAL=<ISO_ACCEPT>/mirror-gitconfig` and proxies unset. `nvim-forge` CLI was invoked directly (rather than routed through `nvim-pilot new/test`) because the instructions gave the explicit `nvim-forge` path; `nvim-pilot` binary on `PATH` was used by Forge's default MCP/skill installer.

## Decision ledger (composition.md §1)

- Decided by user: target directory `.../v7b/demo.nvim`; custom newline-delimited JSON Lines over stdio; long-lived local child-process service; explicit add message/response shape; timeout and cancel support; close cleans only self-started server child; real Python stdlib `service/server.py`; no Content-Length framing and no JSON-RPC 2.0 envelope.
- Derivably chosen (documented in `docs/architecture.md` §4):
  - Base template `basic` (`rpc` default would violate protocol exclusion; `cli` default is one-shot per invocation; `agent` adds unneeded streaming panel/fixture dependencies).
  - Service ops: `add` (product), plus documented diagnostic `sleep` (`{"op":"sleep","ms":N}` -> `{"slept_ms":N}`) used to exercise real timeout/cancel against the real service.
  - Unknown op -> `{"error":"unknown op"}` and service continues running with eventual exit 0 on EOF (explicitly one of the user's allowed options). Invalid JSON line -> `{"error":"invalid json"}`; non-object/bad op field -> `{"error":"invalid request"}`; bad argument types -> `{"error":"invalid arguments"}`. All documented in `docs/architecture.md` §2.1 and README/help.
  - Client FIFO correlation + teardown-on-timeout/cancel policy: on timeout or per-request/all-request cancel, pending callbacks fire once with `timeout`/`cancelled` and the owned child is terminated so late replies can never misalign subsequent requests; next request spawns a fresh child.
- Deferred (non-blocking): future distribution channel/tag/`OWNER` rockspec placeholder, long exploratory Chaos runs (opt-in per project rules; stable cross-boundary assertions encoded as native mini.test cases).

## Phase A — Forge base project (before custom code edits)

1. Bounded CLI path fixed by environment instructions; checked `templates --json` and `--version` (`nvim-forge 0.1.0`). `v7b/demo.nvim` did not exist, so `new` (not `init`) applied.
2. `new demo.nvim --template basic --path <ISO_ACCEPT>/scenarios/v7b --dry-run --json` -> exit 0, no conflicts, 37 files planned, namespace `demo`, default MCP enabled.
3. `new ... --json` -> exit 0, 37 files created, git initialized (`main`, no commits made — left uncommitted intentionally), project skills/MCP files installed (client trust still pending user-side confirmation, noted per skill).
4. `sync --lua-version 5.1 --json` -> exit 0 (`lux.lock` written, `.lux/5.1` installed, offline mirror config + proxies unset).
5. Baseline `test --suite smoke --json` -> exit 0 (`smoke: ok`); baseline `test --suite all --json` -> exit 0 (14 passed, 0 failed, 0 skipped).
6. Phase A log retained at `<ISO_ACCEPT>/scenarios/v7b/phase_a.log`.

## Phase B — Skill increments (provider -> consumer -> connection -> docs)

1. Provider first: wrote `service/server.py` and `service/test_server.py`, `chmod +x`, ran `python3 service/test_server.py` (exit 0, 6 tests) and a direct executable pipe probe (`{"sum":3}` then `{"error":"unknown op"}`, clean EOF exit 0).
2. Consumer: wrote `lua/demo/client.lua` using `vim.uv.spawn` with explicit argv (`{ python_abs, "-u", server_script, ...extra_args }`), never shell strings. Resolved `python` bare names via `vim.fn.exepath` and tests pass explicit absolute interpreter/script paths. Implemented streaming line splitter (`_split_lines` handles partial chunks, multi-line chunks, CRLF, UTF-8 bytes), FIFO `pending` table, `uv.new_timer` per-request timers, `done` single-shot guard, callbacks marshalled via `vim.schedule` onto main loop. Lifecycle refinements made after code review before running tests:
   - `terminating` flag + per-handle identity check in `_on_exit` + per-handle kill timer map so restarting immediately after cancel/timeout never reuses a dying child or clobbers the new child's state.
   - Pending table mutations and `_drain_pending` happen before invoking callbacks so user callbacks calling `request()` immediately cannot have their new request wiped by old cleanup.
3. Consumer config/public API: extended `lua/demo/config.lua` with validated `python`, `server_script`, `cwd`, `timeout_ms` (>0), `kill_grace_ms` (>0), `extra_args` (string list), keeping `enabled` and `prefix` so existing template tests/UI baseline/verify scripts stay valid. Updated `lua/demo/init.lua` with lazy shared client singleton, `request`/`request_sync`/`add`/`add_sync`/`cancel`/`close`/`teardown`, `run_add_command`, and `status` `server_running`/`server_pid` (plus `server: running|stopped` line in `show()`).
4. Connection: `plugin/demo.lua` registers `:DemoStatus` (unchanged), `:DemoAdd`, `:DemoClose` with lazy `require("demo")`. Updated `lua/demo/health.lua` to check Python interpreter executability, `service/server.py` existence and owned-child state without spawning (preserved strings asserted by template tests).
5. Exclusions/manifests: updated `lux.toml` summary and `[build.modules]` (`demo.client` added; no runtime dependencies added; `mini-nvim` stays test-only). Re-ran `nvim-forge sync` after `lux.toml` edit (exit 0, lock unchanged).
6. Tests written:
   - `tests/unit/test_config.lua` (extended defaults and validation cases).
   - `tests/unit/test_line_protocol.lua` (line splitter partial/multi/CRLF/UTF-8, rejection of `jsonrpc` field/bad args, explicit argv builder check).
   - `tests/integration/test_service_client.lua` (7 real-service integration cases: roundtrip/pipelining/single PID, timeout + OS-level PID reap + restart, `cancel_request`/`cancel` once-only callbacks + reap, owned-only teardown with external process survival, missing interpreter/script `spawn_error` with no mock fallback, incompatible non-JSON output -> `invalid_output` + child reap, module API + `:DemoAdd`/`:DemoClose` editor commands).
   - `tests/smoke.lua` extended with real `add(2,3)` roundtrip and OS-level PID reap assertion after `plugin.close()`.
7. Docs/rules: updated `docs/architecture.md` (components, wire contract, errors, process ownership, single `Content-Length` exclusion note, decisions/deferred, verify commands), `README.md`, `doc/demo.txt` (ran `nvim-forge docs` then `docs --check`), `.agents/rules/architecture.md`, `.agents/rules/lua-style.md` (Python stdlib service runtime exception documented; `nvim-forge`/`uv` runtime dependency ban preserved), and identical `AGENTS.md`/`CLAUDE.md` sections.

## Honest record of intermediate failures and fixes

- First `test_config.lua` run failed on `expect.error` pattern `"must be non-empty"` (Lua pattern `-` is a quantifier, not literal hyphen); fixed with `"must be non%-empty"` -> exit 1 -> then failed `"extra_args[1]"` (`[1]` character class) -> fixed with `"extra_args%[1%]"` -> exit 0.
- First `nvim-forge check` failed only on stylua formatting and 5 selene `multiple_statements` warnings. Fixed by formatting multi-line functions and running `stylua`. One StyLua 2.4 layout oscillation on a `vim.fn.writefile` call was resolved by running `stylua` to stable output and verifying `stylua --check .` exit 0.
- Ran `nvim-forge docs --json` once -> exit 2 (`docs` subcommand has no `--json` flag); reran `nvim-forge docs` without `--json` -> exit 0, `doc/tags` generated, `docs --check` exit 0.
- First headless `checkhealth` command exited 0 but wrote an empty file because Neovim 0.13 `checkhealth` runs scheduled work after `-c` commands; reran with `vim.wait` until health lines appeared plus explicit content assertions -> exit 0, verified non-empty output (`healthcheck.txt`).

## Final verification evidence (all executed on final files)

All commands below ran from `<ISO_ACCEPT>/scenarios/v7b/demo.nvim` and exited **0**:

1. `python3 service/test_server.py` — 6 tests OK in direct `subprocess.Popen` pipes (no Neovim, no mock). Separate raw pipe probe also exit 0 (`{"sum":3}`, `{"error":"unknown op"}`, server exit 0).
2. `nvim --headless --clean -u tests/minimal_init.lua -l .../verify_client_modes.lua roundtrip` -> exit 0, JSON `{"direct_add":{"sum":3},"pipelined_sums":[11,22,33,44],"reused_pid":61001,"pid_reaped_after_close":true}`.
3. `... verify_client_modes.lua cancel` -> exit 0, JSON `{"timeout_err_kind":"timeout","timeout_callback_calls":1,"timeout_child_reaped":true,"cancel_err_kind":"cancelled","cancel_callback_calls":1,"cancel_child_reaped":true,"pending_after":0}`.
4. `... verify_client_modes.lua reap` -> exit 0, JSON `{"owned_pid":61076,"owned_reaped":true,"external_alive_after_plugin_teardown":true,...}`. OS-level reaping checked via both `uv.kill(pid,0)` ESRCH (no zombie) and `ps` lookup; external process survived untouched. `ps` check after all runs confirmed no stray `server.py` processes.
5. Native smoke: `nvim --headless --clean -u tests/minimal_init.lua -l tests/smoke.lua` -> exit 0 (`smoke: ok`); `-l scripts/test.lua --suite smoke` -> exit 0 (`smoke: ok`); `nvim-forge test --suite smoke --json` -> exit 0 (`marker_seen: true`).
6. Native all: `nvim --headless --clean -u tests/minimal_init.lua -l scripts/test.lua --suite all` -> exit 0 (26 passed, 0 failed, 0 skipped: 12 unit, 13 integration, 1 UI). `nvim-forge test --suite all --json` -> exit 0 (same 26/26 counts).
7. Healthcheck: `nvim --headless --clean -u tests/minimal_init.lua -c "checkhealth demo"` with wait/assert/write -> exit 0, OK entries for module load, `vim.uv`, executable python (`/opt/homebrew/bin/python3`) and service script found, 0 `ERROR` lines. `tests/integration/test_plugin.lua` `checkhealth demo` child test also passes.
8. Static/docs/sync: `nvim-forge check` -> exit 0 (18 passed, 0 failed, 0 skipped); `nvim-forge docs --check` -> exit 0; `stylua --check .` -> exit 0; `selene lua tests plugin scripts` -> exit 0 (0 warnings, 0 errors); `nvim-forge sync --lua-version 5.1 --json` -> exit 0 (`lock_changed: false`).

## Remaining / unverified items

- Client MCP trust (`.mcp.json` / `.codex/config.toml` approval inside Claude Code/Codex) is user-side and unverified by design; native suites and checks were run without requiring it.
- `scripts/verify.lua` multi-manager plugin-install verification was not run (optional template verification; requires lazy.nvim/vim-plug checkouts and a committed HEAD for `--source git`, and no git commit was made without user authorization).
- Long exploratory Chaos runs were not run (opt-in rule); stable cross-boundary lifecycle/protocol cases are covered natively and passed.
