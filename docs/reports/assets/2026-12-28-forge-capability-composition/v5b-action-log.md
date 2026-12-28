# Action log — v5b (`plugin.nvim` wrapping system `git`)

## User request summary

Build a Neovim plugin at `<ISO_ACCEPT>/scenarios/v5b/plugin.nvim` that calls the
**already-installed** system `git` (e.g. `git ls-files` or another stable read-only
git subcommand) to list files of a specified directory, exposes a structured
result in Lua, and can be triggered from the editor. Do **not** create a new CLI
project or backend toolchain. LuaRocks publishing is deferred.

## Skill and routing used

- Governing skill: `<ISO_ACCEPT>/skills/nvim-forge/SKILL.md` (installed copy).
- References loaded on demand: `references/cli.md`, `references/templates.md`,
  `references/composition.md`.
- Path followed: `references/cli.md` → `Composing a CLI with a Neovim plugin` →
  **Flow 3 — External-tool-only integration (no new CLI project)**.
- Tool binaries invoked (with `PATH` prepending `.../target/debug` and
  `NVIM_PILOT_FORGE_DIR` set on every Forge/Pilot call):
  - Router: `<REPO_WORKTREE>/target/debug/nvim-pilot`
  - Direct Forge CLI (for `docs` / `check`): `<REPO_WORKTREE>/forge/.venv/bin/nvim-forge`
  - Forge version `0.1.0`, checkout commit `d13c791e12c3176d19015144f37ab456981ed35b`.
- No other copy of the `nvim-forge` skill was read; neither `<ISO_ACCEPT>/skills`
  nor `<REPO_WORKTREE>` source files were modified.

## Phase A — Forge baseline (`template: cli`)

1. `nvim-pilot templates --json` → exit 0; selected `cli` (one-shot external
   command that runs, prints small stdout and exits).
2. First dry-run failed with exit 2 (`path_safety_error`) because parent directory
   `<ISO_ACCEPT>/scenarios/v5b` did not exist yet; zero files written.
3. `mkdir -p <ISO_ACCEPT>/scenarios/v5b` → exit 0.
4. `nvim-pilot new plugin.nvim --template cli --path ... --dry-run --json` → exit 0,
   no conflicts. Applied `nvim-pilot new ... --json` → exit 0 (namespace `plugin`,
   command `:PluginStatus`, 34 files, `.git` initialized by Forge).
5. Baseline smoke (`nvim-pilot test --suite smoke --json`) → exit 0 (`smoke: ok`).
6. Baseline `sync` (`nvim-pilot sync --lua-version 5.1 --json`) failed twice (exit 1)
   because Lux's internal fetch failed under inherited `ALL_PROXY=socks5://127.0.0.1:7890`
   (SecureTransport close / connect timeout), while `git ls-remote` worked via git's
   proxy config. Solved without global config changes:
   `env -u ALL_PROXY -u all_proxy -u NO_PROXY -u no_proxy lx sync --lua-version 5.1` → exit 0.
7. Baseline `nvim-pilot test --suite all --json` after sync → exit 0 (21/21 passed).

## Phase B — Skill adaptation to system `git` (no new CLI project)

Files changed in `<ISO_ACCEPT>/scenarios/v5b/plugin.nvim`:

- `lua/plugin/config.lua`:
  - Defaults now `executable = "git"`, `args = { "ls-files", "-z", "--" }`, `cwd = nil`,
    `parse = git_parse`. `query` (if non-nil) is appended as ONE argv item after `--`
    as a git pathspec.
  - `git_parse(stdout, stderr)` splits NUL-delimited output (`git ls-files -z`) into
    `{ files = {...}, count = N, text = summary }`; empty stdout is a valid empty
    list (`files = {}`, `count = 0`); non-NUL-terminated non-empty output returns
    parser error (`invalid_output`).
  - Added validated `cwd` option (non-empty string without NUL) to `config.validate`.
  - Kept `demo_args()`, `demo_parse()` (and `demo_script_path()`) so fault tests
    configure the stand-in explicitly; `scripts/mock_cli.lua` left untouched.
- `lua/plugin/runner.lua`:
  - Validates per-run `opts.cwd` (returns `nil, { kind = "invalid_cwd" }` before
    spawning if invalid).
  - Resolves `opts.cwd` or `cfg.cwd` to an absolute path via `vim.fn.fnamemodify(cwd, ":p")`
    before async spawn and passes `cwd` in `vim.system` opts (`{ text = true, cwd = ... }`).
- `lua/plugin/init.lua`:
  - `run(query, opts)` forwards `opts.cwd`; added `list(cwd, opts)` convenience
    (supports `opts.query` pathspec).
- `plugin/plugin.lua`: updated `:PluginStatus` description (still `!` cancels;
  `nargs = "*"` single pathspec query).
- `lua/plugin/health.lua`: still resolves `executable` via `exepath`/`executable`
  without launching git; added `isdirectory` check on configured/default `cwd`.
- `tests/smoke.lua`: now tests real system `git` in a temp repo path containing
  spaces and Chinese characters (`git init`, `git add` via explicit argv, then
  default `plugin.run(nil)` and pathspec `plugin.run("子 目录")`), prints `smoke: ok`.
- `tests/unit/test_runner.lua`: updated default config test; added tests for
  `git_parse`, `cwd` config / `opts.cwd` resolution and `invalid_cwd`; unit fake
  runners explicitly pass `parse = config.demo_parse` where testing JSON plumbing.
- `tests/integration/test_cli.lua`: stand-in tests now pass explicit `demo_opts(...)`
  (demo executable/args/`demo_parse`); all lifecycle, timeout, cancel, leak and
  VimLeavePre tests still pass unchanged in behavior.
- `tests/integration/test_git.lua` (new): real system `git` integration tests —
  direct `git ls-files -z --` parity, per-run `cwd` override and `list()`, pathspec
  with spaces/Chinese and shell metacharacters (canary file never created), editor
  `:PluginStatus` parity with Lua API and notify content, empty repo success,
  non-git `cwd` → `exit_error`, missing executable → `spawn_error`, health check OK.
- `scripts/verify/feature.lua`: stand-in stages (`first_use`, `feature` mock part)
  pass `demo_options(...)` explicitly; `feature` also runs a real `git` listing in a
  temp space/Chinese repo (`git_files_verified = 1`).
- Docs/rules updated: `doc/plugin.txt`, generated `doc/tags` (via `nvim-forge docs`),
  `README.md`, `AGENTS.md`, `CLAUDE.md`, `.agents/rules/architecture.md`,
  `.agents/rules/testing.md`, `lux.toml` summary, and canonical architecture record
  `docs/architecture.md`.

## Verification evidence

- Direct git: `git ls-files -z --` in `/tmp/v5b-e2e.kYIBFe/外部 仓库 dir` → exit 0,
  files `["alpha beta.txt", "normal.lua", "子 目录/中文 文档.md"]` (`untracked.txt` excluded).
- Independent headless E2E (`nvim --headless -u NONE -i NONE -l /tmp/v5b-logs/e2e_driver.lua`)
  outside the project root → exit 0, printed `E2E_OK`:
  - `:PluginStatus` after `:cd` into the space/Chinese repo → same `files` array as
    direct git, notification showed file lines.
  - Lua `run(nil, { cwd = repo })` from a different cwd → identical `files`, editor
    cwd unchanged (`/private/tmp/v5b-e2e.kYIBFe`).
  - `list(repo, { query = "子 目录" })` → `["子 目录/中文 文档.md"]`.
  - `:checkhealth plugin` real buffer reported `executable available` and zero `ERROR`.
  - Non-git `cwd` → `exit_error` (no `result()`, no mock fallback); missing git path →
    `spawn_error`.
- Native suites via `nvim-pilot test --json`:
  - `smoke`: exit 0 (`smoke: ok`).
  - `unit`: exit 0 (13 passed, 0 failed).
  - `integration`: exit 0 (15 passed, 0 failed; includes 5 real-git cases and 10
    stand-in/lifecycle cases).
  - `all`: exit 0 (28 passed, 0 failed).
  - `nvim-pilot doctor --json`: exit 0.
- Formatting/help:
  - `stylua --check lua plugin tests scripts` → exit 0.
  - `<forge-venv>/nvim-forge docs` → exit 0; `docs --check` → exit 0 (`helptags up to date`).
  - `selene .` (exit 1) flags `vim` globals on unmodified baseline template files
    (`selene.toml` uses `vim = { any = true }` which installed selene 0.33 does not
    interpret as a Neovim std); `forge check --json` reports `required_ok: true` and
    failure only from that optional `selene` check.

## Toolchain / manifest audit

- Searched all of `<ISO_ACCEPT>/scenarios/v5b` (excluding `.git` and `.lux`
  dependency trees) for `Cargo.toml`, `Cargo.lock`, `go.mod`, `go.sum`,
  `pyproject.toml`, `setup.py`, `package.json`, `Makefile`, `CMakeLists.txt` and
  Rust/Go/C sources: **none found** (`non_plugin_toolchain_files_found = []`,
  `new_cli_project_created = false`).
- Only `.py` files present are Forge-generated project-skill lint helpers
  (`.agents/skills/*/lint_rules.py` and their `.claude/skills` mirrors), which are
  template-installed skill assets, not a CLI toolchain or package manifest.
- Plugin root contains only standard Neovim plugin/Lux template files (`lua/`,
  `plugin/`, `scripts/`, `tests/`, `doc/`, `docs/`, `lux.toml`, `lux.lock`, etc.).

## Left undone / notes for user

- `questions_asked` is `[]` (no blocking questions: user already specified system
  `git`, delegated choice of stable read-only git args, and deferred LuaRocks).
- LuaRocks publishing intentionally deferred per user request (`OWNER` placeholder
  in `lux.toml` `[source]` left untouched; no `publish` run).
- MCP configs and project skills were installed by default generation; client-side
  trust approval inside Claude Code/Codex is still pending and not needed for native tests.
- Temporary E2E fixture directory was deleted after saving results; all spawned
  child processes were reaped by plugin `teardown()` and verified dead in tests.
