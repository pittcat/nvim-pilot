# Development workflows

Run inside a generated project directory. Forge workflows use an isolated
sandbox (temporary HOME/XDG dirs, RPC socket/pipe, `TMPDIR`, fixed cwd) and
never source user Neovim config; `LUA_PATH`/`LUA_CPATH` load the project's
`.lux` tree (skipping the project's own snapshot). Native equivalents work
without Forge/Python:

```bash
lx sync --lua-version 5.1
nvim --headless -u tests/minimal_init.lua -l scripts/test.lua --suite all
nvim --headless -u tests/minimal_init.lua -l tests/smoke.lua   # tui/agent use -l smoke
nvim -l scripts/dev.lua --headless
nvim --headless -u tests/minimal_init.lua -c "checkhealth <ns>" -c "qa!"
nvim --headless -u NONE -c "helptags doc" -c "qa!"
stylua --check .
selene .
```

Forge workflows:
- `dev [--headless] [--keep-env]`: isolated Neovim (interactive inherited stdio
  or headless ready probe; `--listen` RPC address; keep-env keeps sandbox).
- `test [--suite unit|integration|ui|all] [--json] [--keep-artifacts]`: runs
  `scripts/test.lua`; exit 4 on failure/timeout/empty/missing report, 3 on
  missing environment (e.g. mini.test), 2 usage. Timeout via
  `NVIM_FORGE_TEST_TIMEOUT` (default 300s) kills the process tree.
- `check`: required `nvim`/`lx` (missing -> 3); parses manifests/configs,
  checks Lua syntax in real Neovim, health probe; optional `stylua`/`selene`
  warnings (make CI-required via `NVIM_FORGE_REQUIRE_OPTIONAL=stylua,selene`).
- `fmt [--check]`: StyLua only, project Lua files only; missing -> 3.
- `docs [--check]`: generates/validates `doc/tags` and `:help <ns>.txt`;
  `--check` compares in a temp copy and never writes. After changing help, run
  `nvim-forge docs`, review and commit `doc/tags` together with the help
  change, then run `nvim-forge docs --check`. A clean copy missing tags reports
  `helptags_missing`; stale tags report `helptags_outdated`.
- `build`: local validation/artifacts (full packaging/release in current Forge
  versions; see `references/release.md`). `lx generate-rockspec` writes the
  generated `<package>-<version>-1.rockspec` in the project root during
  validation (absent → appears on success; custom content preserved
  byte-for-byte with `existing_rockspec_preserved`; failure restores/removes
  with no residue; symlinks refused). `dist/` is the delivery artifact source;
  build in an isolated copy, record pre-build file state and do not commit root
  generated files by default or batch-delete/ignore all rockspecs.

## Multi-component development workflow (CLI, library, service + plugin)

When a project combines a Lua plugin with non-Lua or additional Lua components
(same-repo CLI, pure compute core, RPC/session service or extra UI module),
Forge's native commands cover the **Lua plugin root** only — they do not build
sibling language packages and must never be made to do so implicitly:

- Keep component build/test commands in `docs/architecture.md` (and linked
  from `.agents/rules/composition.md` / `AGENTS.md`), not duplicated across
  several rule files. Example commands: `cargo build --release --manifest-path
  cli/Cargo.toml` or `go build` for the CLI, `cargo test`/`go test` for its
  self-tests, `nvim --headless -u NONE -l tests/pure_lua_spec.lua` for pure Lua,
  and `scripts/test.lua` (or `nvim-forge test`) for the Lua plugin.
- **Build the provider before contract tests.** Build the real binary/library
  first, record its artifact path and build identity, then run Lua mini.test
  integration tests against that path. `lx sync` installs Lua/Lux packages only;
  it never compiles a Rust/Go/Python sibling component.
- **Plugin load and `setup` never shell out to build.** Building happens in an
  explicit developer/CI step before running Neovim or tests; normal Neovim
  startup and `require("<ns>").setup()` start neither compilers nor servers.
- **Missing sibling toolchain** (for example `cargo` or `go` absent): still run
  `lx sync`, Lua smoke/unit tests, pure-Lua specs and static Lua checks that do
  not require the binary; report real-binary contract and UI tests as
  blocked/unverified with the missing tool name, and never count the mock-only
  pass as real integration verified.
- **`lux.toml` vs sibling dependencies:** Lua runtime dependencies belong in
  `lux.toml` `[dependencies]` via `lx` (keep `lux.lock` committed). Non-Lua
  dependencies belong to that component's own lockfile (`Cargo.lock`, `go.sum`,
  etc.) and are never added to `lux.toml`. `nvim-pilot` MCP and optional testing
  skills remain development-only and are never added to `lux.toml`.
- **Delivery/distribution claims follow the starting template and actual
  changes:** `tui` stays Git-only while pinned `morph-nvim` is present; `cli`
  consumers need the configured external executable (or documented path to a
  built artifact); a `library` that gains a native extension or `vim` usage
  loses pure-Lua/LuaRocks-only assumptions and must update rockspec/dependencies
  and README instructions accordingly.

UI screenshots: committed baselines (e.g. `tests/screenshots/*.txt`) compare
with `ignore_attr=true`; failures/missing baselines are never overwritten.
Update explicitly with `NVIM_FORGE_UPDATE_SCREENSHOTS=1` and review.
