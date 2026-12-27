# Action log — v4b same-repo Go CLI + Neovim plugin

Date: 2026-12-28. Environment: macOS (darwin/arm64), nvim 0.13.0, go1.27.5, lx, nvim-forge from `<REPO_WORKTREE>/forge` (commit `c64ffbbfcfcc9526ded02cb3424b992781469b71`).

`questions_asked`: `[]` — language (Go stdlib), module/path layout, template (`cli`), namespace (`wordstat`), project name (`wordstat.nvim`), build output path and Lua API/command names were all explicitly specified by the request; no blocking ambiguity remained.

## 1. Setup and real Go CLI (provider first)

- Created `<ISO_ACCEPT>/scenarios/v4b/repo`, ran `git init` (so `tools/` integrity can be proven by git diff), set local git user config.
- Wrote `tools/wordstat/go.mod` (`module example.com/wordstat`, `go 1.21`), `tools/wordstat/cmd/wordstat/main.go` (stdlib `flag`, `io`, `encoding/json`, `unicode/utf8`), and `main_test.go`.
  - Contract: `--text <string>` uses exact flag value (even `""`); when `--text` omitted, reads all stdin. Bad flags / missing `--text` value / extra positional args print stderr diagnostic and exit `2`. Success prints `{"runes":R,"bytes":B}\n` and exits `0`. `-h`/`--help` exit `0`.
- Ran `go test -v ./...` -> exit 0. Built with `go build -o bin/wordstat ./cmd/wordstat` -> exit 0, artifact `<ISO_ACCEPT>/scenarios/v4b/repo/tools/wordstat/bin/wordstat`.
- Direct runs: `--text "a 中 🚀"` -> `{"runes":5,"bytes":10}`; stdin `"a 中 🚀"` -> `{"runes":5,"bytes":10}`; `--badflag` -> exit 2.
- Added root `.gitignore` ignoring `/tools/wordstat/bin/` only. Committed baseline (`aab1567`).

## 2. Phase A — Forge `init` into `plugin/` (base template `cli`)

- Namespace subtlety: `nvim-forge init --path .../plugin` derives project name from directory name `plugin` unless `.nvim-forge.json` already exists. To get `project_name = "wordstat.nvim"` and `namespace = "wordstat"` via `init` (and not `new`, which would `git init` a nested `.git`), pre-seeded `plugin/.nvim-forge.json` using Forge's own `metadata_content("cli", normalize_names("wordstat.nvim"))` with Forge venv Python.
- `nvim-forge init --path .../repo/plugin --template cli --dry-run --json` -> exit 0, `status="ok"`, `conflicts=[]`, `namespace="wordstat"`, `project_name="wordstat.nvim"`.
- `nvim-forge init --path .../repo/plugin --template cli --json` -> exit 0, `migration_differences` = 0. No `plugin/.git` created.
- Verified immediately after `init`: `git status --short -- tools/` empty and `git diff --exit-code HEAD -- tools/` clean -> `existing_cli_sources_untouched_by_init = true`. Outer repo root received no plugin manifests.
- Dependency sync:
  - First tried `lx sync --lua-version 5.1` with all proxy variables unset as a precaution -> exit 1: direct connection to `github.com` timed out (and fallback `mini-nvim` src rock returned 404 on luarocks.org). Native smoke still passed (exit 0, runs without mini.test); baseline `test --suite all` was exit 3 (mini.test not installed yet).
  - Retried `lx sync --lua-version 5.1` with the machine's default proxy environment (`127.0.0.1:7890`) -> exit 0 (`+ mini-nvim v0.18.0-1`).
- Baseline after sync: `nvim-forge test --suite smoke --json` exit 0 (`smoke: ok`); `nvim-forge test --suite all --json` exit 0 (21 passed, 0 failed, 0 skipped). Committed Phase A (`71a656f`).

## 3. Phase B — Skill adaptation to real product contract

- `plugin/lua/wordstat/config.lua`:
  - `binary_path()` resolves `<repo>/tools/wordstat/bin/wordstat` from module location (fixed trailing-slash handling in `repo_root()` after an initial `plugin/tools/...` path bug was caught by tests).
  - `defaults` now use explicit absolute `executable`, `args = { "--text" }`, `default_parse` validating non-negative integer `runes` and `bytes` and returning `{ runes = R, bytes = B }`.
  - Kept `mock_defaults()` and `mock_parse` so stand-in tests explicitly inject `scripts/mock_cli.lua` rather than changing product defaults.
- `plugin/lua/wordstat/init.lua`: added `stat(text)` (validates string, runs via `M.run` with `notify=false`, waits with `vim.wait` bounded by `timeout_ms + 2000`, returns `{runes, bytes}` or `nil, err_info` with `err_info.state`) and `format_result` (`{"runes":R,"bytes":B}` exact compact JSON).
- `plugin/plugin/wordstat.lua`: registers `:Wordstat [text]` (`nargs="*"`, `bang=true`; `:Wordstat!` cancels active task). Plain `:Wordstat` runs `stat(opts.args)` synchronously so on return `plugin.result()` and `status()` are updated, and notifies exact `{"runes":R,"bytes":B}` on INFO or `wordstat.nvim: <state>: <msg>` on ERROR. Kept `VimLeavePre` cleanup.
- `plugin/lua/wordstat/health.lua`: added build hint when binary missing; health check still never launches the binary.
- Tests:
  - `tests/smoke.lua`: now smoke-tests real binary via `stat` and `:Wordstat` and prints `smoke: ok`.
  - `tests/unit/test_runner.lua`: `make_runner` passes `config.mock_parse` explicitly for its fake-system payloads.
  - `tests/integration/test_cli.lua`: stand-in cases pass `mock_opts(...)` (`config.mock_defaults()` merged with overrides); child-process `VimLeavePre` script uses `cfg.mock_defaults()`; async cancel block uses `run` + `cancel` and verifies `:Wordstat` for the follow-up command.
  - Added `tests/integration/test_wordstat_real.lua` (5 real-contract cases).
  - Debug finding: template AE3 test clears `package.loaded["wordstat"]` and re-requires it, creating two module tables. New test originally cached `plugin` at file top while `:Wordstat` callback called `require("wordstat")` dynamically (different instances). Fixed `test_wordstat_real.lua` to resolve `require("wordstat")` inside each test/hook. After fix: smoke exit 0, all exit 0 (26 passed).
- Docs/help: updated `README.md`, `AGENTS.md` and `CLAUDE.md` (same module/command rows and architecture link), rewrote `doc/wordstat.txt` for `:Wordstat` and `stat`; `nvim-forge docs` regenerated `doc/tags` and `nvim-forge docs --check` returned exit 0.
- Wrote authoritative `<ISO_ACCEPT>/scenarios/v4b/repo/docs/architecture.md` and made `plugin/docs/architecture.md` a pointer to it. No extra pure-Lua rune counter module added (optional per request; single Go implementation guarantees cross-surface agreement).

## 4. Negative detection and final verification

- Negative proof (`try/finally` restore): temporarily renamed `tools/wordstat/bin/wordstat` to `.hold` -> native `nvim-forge test --suite smoke --json` failed with exit 4 (no mock fallback) and standalone `stat` check confirmed `err.state == "spawn_error"` and `status().state == "spawn_error"`. Restored binary; sha256 unchanged (`aafcc518d8dc0de40b65a769f8cc93431096120a2691d624c7543cc7c5352f87`).
- Final standalone headless Neovim checks (`--clean -u NONE`, real plugin loaded via `runtimepath`, outside mini.test):
  - `require("wordstat").stat("a 中 🚀")` -> `runes=5, bytes=10` matching direct CLI (exit 0).
  - `:Wordstat a 中 🚀` -> INFO notify `{"runes":5,"bytes":10}`, `result()` and CLI match (exit 0).
  - Consistency across CLI `--text`, CLI stdin, `stat()` and `:Wordstat` for `"a 中 🚀"`, double internal spaces, CJK/emoji, combining marks: all equal (exit 0). Empirically verified leading Ex separator spaces are consumed by Neovim while trailing/internal spaces are preserved in `opts.args`.
  - Missing configured binary -> `spawn_error` from `stat`, `status()`, and ERROR notify from `:Wordstat`, then recovers after restoring default config (exit 0).
- Final native suites: `nvim-forge test --suite smoke` exit 0, native `tests/smoke.lua` exit 0 with `smoke: ok`; `nvim-forge test --suite all` exit 0 (26 passed, 0 failed, 0 skipped) and native `scripts/test.lua --suite all` exit 0.
- Verified `git diff aab1567 -- tools/ --exit-code` clean (Go sources and `go.mod` untouched since pre-init commit), `plugin/.git` absent, repo root contains only `.git`, `.gitignore`, `docs/`, `plugin/`, `tools/`. Committed Phase B in the new repo. Neither `<ISO_ACCEPT>/skills` nor `<REPO_WORKTREE>` was modified (`git status` clean there).
