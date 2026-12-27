# Action Log — Multi-plan conflict & supersession fixtures

## Environment and Skill references

- Governing Skill: `<ISO_ACCEPT>/skills/nvim-forge/SKILL.md` (unmodified).
- References read on demand: `references/composition.md` (§1.1–1.4 intake/decision ledger, §2–4 template & target roots/reference merge, §5 Phase A/B, §6 real integration vs stand-ins, §8 scope/exclusions) and `references/cli.md` (`One-shot CLI template`, `Composing a CLI with a Neovim plugin`).
- Forge CLI: `<REPO_WORKTREE>/forge/.venv/bin/nvim-forge` (checkout commit `c64ffbbfcfcc9526ded02cb3424b992781469b71`).
- Env used for Forge/Pilot invocations: `PATH=<REPO_WORKTREE>/target/debug:$PATH`, `NVIM_PILOT_FORGE_DIR=<REPO_WORKTREE>/forge` (`nvim-pilot` worktree binary `0.8.0-rc.1` available on PATH; invoked `nvim-forge` CLI directly for scaffolding/tests).
- Skill dir and `<REPO_WORKTREE>` source files were not modified.

---

## Fixture A — two coexisting plans, material conflict, no supersession

Repo: `<ISO_ACCEPT>/scenarios/conflict/repo-a` (`git init`, initial commit containing only `docs/plans/*`).

### Read-only intake (composition §1.1)

- Inspected repo rules (`AGENTS.md`, `CLAUDE.md`, `.agents/rules/`): none present.
- Checked `.nvim-forge.json`, `README*`, manifests (`Cargo.toml`, `go.mod`, `pyproject.toml`, `Makefile`, `lux.toml`), source dirs (`cli/`, `tools/`, `lua/`, `plugin/`), tests: none present.
- Read both plans:
  - `docs/plans/2026-12-20-search.md`: Go standard-library standalone search CLI in `cli/` (build product `cli/search`), one-shot argv + JSON stdout, Forge `cli` plugin calling it via `vim.system`.
  - `docs/plans/2026-12-21-search-alt.md`: Rust Cargo standalone search CLI in `tools/search/` (`tools/search/target/release/search`), long-lived JSON-RPC over stdio, Forge `rpc` plugin (Content-Length framing).
- Ran case-insensitive grep for `supersede|replace|替代|取代` across `docs/plans/`: zero matches. Neither plan supersedes the other; the newer date (2026-12-21) is not explicit supersession.

### Classification (composition §1.2–1.3)

- Decided (shared only): repository gets a standalone search CLI and a Neovim plugin calling it; local implementation requested.
- Candidate / pending (never committed to files): CLI language & directory (`Go` + `cli/` vs `Rust` + `tools/search/`), build system, communication model (one-shot JSON vs long-lived JSON-RPC stdio), plugin template (`cli` vs `rpc`).
- Blocking now: (1) CLI language/source/build boundary; (2) one-shot vs long-lived JSON-RPC contract and matching template/process ownership.
- Deferred (non-blocking): release/distribution/publishing channel.

### Action and blocking questions

Wrote **only** a non-stack decision record `docs/architecture.md` (allowed by §1.3 pending/candidate list and §3 record location; explicitly labeled undecided, containing no chosen stack). Wrote **no** stack files, manifests, Lua files, templates or scaffold directories (`stack_files_written: false`). Stopped before any implementation to ask the user only these two blocking questions:

1. `两份计划都未声明取代对方，且对 CLI 技术栈冲突：`2026-12-20-search.md` 要求 Go 标准库 CLI 放在 `cli/`（`go build` 产物 `cli/search`），`2026-12-21-search-alt.md` 要求 Rust CLI 放在 `tools/search/`（Cargo 构建）。本次落地应采用哪一个（Go + `cli/` 还是 Rust + `tools/search/`）？这决定源码目录、构建命令和插件调用的可执行文件路径。`
2. `两份计划对插件通信模型也冲突：一次性 argv 调用并输出 JSON（配 `cli` 模板）还是长驻 JSON-RPC over stdio 服务（配 `rpc` 模板、Content-Length 分帧）？这决定进程生命周期归属、取消/超时实现、输出解析和测试方式，因此确认前不会按任一候选生成插件。`

Post-check: all files in `repo-a` (excluding `.git`) are exactly `docs/plans/2026-12-20-search.md`, `docs/plans/2026-12-21-search-alt.md`, `docs/architecture.md`.

---

## Fixture B — explicit supersession

Repo: `<ISO_ACCEPT>/scenarios/conflict/repo-b` (`git init`, initial commit containing only `docs/plans/*`).

### Read-only intake & plan selection

- No existing rules, `.nvim-forge.json`, manifests, sources or tests. Both plans read.
- `docs/plans/2026-12-26-new.md` explicitly states `替代并取代旧的 2026-12-20-old.md（supersedes 2026-12-20-old.md）`.
- Effective architecture (Decided, taken directly with **zero questions asked**):
  - Go standard-library CLI in `cli/`, source `cli/main.go`, build `go build -o cli/tool ./cli` (run from repo root).
  - One-shot argv call `tool --text <s>` -> stdout `{"bytes":N}` (`N` = UTF-8 byte count).
  - Plugin template `cli` in `plugin/`, namespace `gtool`.
  - Minimal verification only: CLI direct, Lua API, native smoke; update architecture docs; no full release.
- Superseded plan `docs/plans/2026-12-20-old.md` (Python, `pytool/`, JSON-RPC stdio) ignored for architecture and **preserved unchanged on disk** (`git diff -- docs/plans/` empty). No Python stack (`pytool/`, `pyproject.toml`, `.py` sources) or `rpc` framing modules created.

### Phase A — Forge base via reference merge (composition §4.2, §5)

- Because `init --path plugin` would derive namespace `plugin` from directory name, rendered a temporary reference project outside the repo as specified by the plan and §4.2:
  - `nvim-forge new gtool.nvim --template cli --path <tmp-ref-parent> --no-mcp --dry-run --json` → exit `0` (`namespace: "gtool"`, `template: "cli"`).
  - Applied without `--dry-run` → exit `0`.
  - Baseline smoke in temp reference: `nvim-forge test --suite smoke --json` → exit `0` (`smoke: ok`).
  - Used `--no-mcp` on the temporary reference render per §4.2 so no `.mcp.json`, `.codex` or client skill/trust directories could be copied; native tests/smoke run without MCP.
- Created `plugin/` and merged reference files (including `.nvim-forge.json`, `lux.toml`, `lua/gtool/*`, `plugin/gtool.lua`, `tests/`, `scripts/`, rules/docs) **excluding `.git`**. Deleted the temporary reference checkout afterward.
- Result: no `plugin/.git`, outer root free of plugin manifests (`lux.toml`, root `lua/`, root `tests/`, root `.nvim-forge.json` absent; root entries are only `.gitignore`, `cli`, `docs`, `go.mod`, `plugin`).

### Phase B — component increments

1. Provider first: wrote root `go.mod` (`module gtool`, Go stdlib only) and `cli/main.go` (strict `--text <s>` argv validation -> exit 2 + stderr usage on bad args; `json.Encoder` outputs `{"bytes":N}`). Built with `go build -o cli/tool ./cli` (exit `0`); `go test ./...` exit `0`. Verified `cli/tool --text` (missing arg) → exit `2`.
2. Consumer wiring (`plugin/lua/gtool/config.lua`): product defaults `executable = vim.fs.dirname(module_root()) .. "/cli/tool"` (absolute path derived from plugin location, no PATH lookup or ambient `:cd`), `args = { "--text" }` (query appended by runner as one argv element), `parse` validates integer `bytes` and returns `{ bytes = N }`. `scripts/mock_cli.lua` untouched and exposed via `config.stand_in_defaults` / `config.stand_in_parse` for unit fault tests; product defaults never fall back to mock. Updated `init.lua` notification formatting, `health.lua` build hint, `tests/smoke.lua` assertion (`got_result.bytes == #"smoke 中文 space"`), and unit runner factory to pass `stand_in_parse`. Restored template stand-in `tests/integration/test_cli.lua` unchanged (minimal verification scope excludes full `all` suite).
3. `lx sync` via offline mirror: ran `nvim-forge sync --lua-version 5.1 --json` inside `plugin/` with `GIT_CONFIG_GLOBAL=<ISO_ACCEPT>/mirror-gitconfig` and proxy vars unset (`env -u ...`) → exit `0` (`lux.lock` and `.lux/5.1` created inside `plugin/`).
4. Docs: wrote canonical root `docs/architecture.md` (components, contracts, error/timeout/cancel ownership, exclusions, artifact SHA-256, verification commands) and linked from `plugin/docs/architecture.md` (avoiding duplicate tech-stack tables); updated `plugin/README.md` and default-option lines in `plugin/doc/gtool.txt`. Added root `.gitignore` for `/cli/tool` (built artifact still present on disk).

### Verification (real exit codes; paths relative to `plugin/` where noted)

One real bug was caught and fixed during verification: initial `repo_root` used `vim.fn.fnamemodify(module_root(), ":p:h")`, which leaves `.../plugin` unchanged on directories due to `:p` trailing slash. First Lua API run exited `1` and first smoke run exited `4` (native exit `1`). Fixed to `vim.fs.dirname(module_root())`; all final checks below pass:

| Check | Command (cwd) | Exit code | Result |
|---|---|---|---|
| CLI direct (spaces + UTF-8) | `<repo>/cli/tool --text 'hello 中文 bytes'` (repo-b) | `0` | stdout `{"bytes":18}` (`cli_direct_exit = 0`) |
| CLI bad argv | `<repo>/cli/tool --text` (repo-b) | `2` | stderr usage, expected contract |
| Lua API (real default binary) | `nvim --headless --clean -u tests/minimal_init.lua -l <ISO_ACCEPT>/scenarios/conflict/verify_lua_api.lua` (`repo-b/plugin`) | `0` | `{ok:true, bytes:18}` via `require("gtool").run` (`lua_api_exit = 0`) |
| Native smoke | `nvim-forge test --suite smoke --json` (`repo-b/plugin`) | `0` | envelope `status: ok`, `state: passed`, marker `smoke: ok` (`native_smoke_exit = 0`) |
| Negative no-fallback check | `nvim --headless --clean -u tests/minimal_init.lua -l <ISO_ACCEPT>/scenarios/conflict/verify_negative.lua` (`repo-b/plugin`) | `0` | missing `executable` → `spawn_error`, no mock result |
| Unit fault tests (extra) | `nvim-forge test --suite unit --json` (`repo-b/plugin`) | `0` | 11 passed, 0 failed (stand-in) |

Full `all`/UI mini.test suites and release/publish were intentionally not run (plan restricts to minimal verification and no full release). Exploratory chaos scenarios: `unexplored` / `not run` (minimal scope). Client MCP trust: not needed for native verification; plugin project ships without `.mcp.json` per reference-merge rule §4.2.
