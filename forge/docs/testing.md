# Testing and project workflows

This document describes the Forge workflows (`dev`, `test`, `check`, `fmt`,
`docs`, `build`) and the equivalent native commands inside generated projects.
Forge CLI is a convenience layer; every workflow has a native entry that works
without Python, uv or nvim-forge.

## Isolated runtime environments

`workflows/isolated_env.py` creates a fresh sandbox for every workflow:

- Dedicated `HOME`, `XDG_CONFIG_HOME`, `XDG_DATA_HOME`, `XDG_STATE_HOME`,
  `XDG_CACHE_HOME`, `XDG_RUNTIME_DIR`, `TMPDIR`/`TEMP`/`TMP`; Windows also gets
  `USERPROFILE`, `LOCALAPPDATA`, `APPDATA` pointing into the sandbox.
- RPC address: a temporary Unix socket under the sandbox `run/` directory, or
  a unique `\\.\pipe\nvim-forge-<uuid>` pipe on Windows.
- Environment allowlist: `PATH`, locale/terminal basics, proxy variables, and
  sandbox overrides. Secrets (tokens/keys), `LUA_INIT`, `VIMINIT` and user
  config are not inherited. `NVIM_FORGE_UPDATE_SCREENSHOTS` is the only
  test-specific passthrough.
- `LUA_PATH`/`LUA_CPATH` are built only from the target `.lux/<profile>` tree
  (default `.lux/5.1`): runtime dependencies plus
  `test_dependencies/<profile>` for mini.test suites, always skipping the
  project's own `.lux` snapshot and `build_dependencies`. Dev and smoke modes
  expose runtime dependencies only (`NVIM_FORGE_RUNTIME_ONLY=1`).
- Neovim runs with `--clean -u tests/minimal_init.lua -i NONE`, fixed cwd =
  project root, and no user `init.lua`; no global LuaRocks or user installs are
  used. `tests/minimal_init.lua` sets `noloadplugins`, restricts `runtimepath`
  to the project plus `$VIMRUNTIME`, empties `packpath`, restricts Lua search
  paths (dropping user HOME entries), and sources project `plugin/*.lua`
  exactly once.
- `nvim-forge sync` (and native `lx sync --lua-version 5.1`) is the explicit
  dependency preparation step; generated project `new`/`init` only print the
  next-step hint. `scripts/lib/dependencies.lua` is the shared native path
  discovery used by `tests/minimal_init.lua`; when only other profiles exist it
  prints the target-profile sync hint.
- Sandboxes are removed after the command unless `--keep-env` / `--keep-artifacts`
  explicitly keeps them. Results report the kept path when applicable.

`tests/minimal_init.lua` repeats the restricted Lux path discovery through
`scripts/lib/dependencies.lua` (needed for native commands), inherits
`NVIM_FORGE_RUNTIME_ONLY` into dev/smoke child processes, and explicitly sources
`plugin/*.lua` so tests also work under mini.test child processes started with
`--clean` (`--noplugin`).

## Test stack (ADR-003)

- Framework: `mini.test` from `mini.nvim` v0.18.0 pinned as a Lux Git test
  dependency (`[test_dependencies]`), installed into the project tree by
  `lx sync --lua-version 5.1`. Nothing is installed globally.
- Test layers:
  - `tests/unit/test_*.lua`: pure Lua logic in the isolated host (no child).
  - `tests/integration/test_*.lua`: command registration/lazy require, setup
    validation/idempotency, real `:checkhealth` buffer assertions in a child
    Neovim.
  - `tests/ui/test_*.lua`: real child Neovim 80x24 screen, key input
    (`G`, `<CR>`), cursor/state assertions, structured screen text checks and a
    reference screenshot comparison (`ignore_attr = true`).
- UI baseline: `tests/screenshots/status_ui.txt` is committed. Normal runs
  fail on mismatch or missing baseline and never overwrite it. Explicit update:
  ```bash
  NVIM_FORGE_UPDATE_SCREENSHOTS=1 nvim --headless -u tests/minimal_init.lua -l scripts/test.lua --suite ui
  ```
  Forge `test` also honors `NVIM_FORGE_UPDATE_SCREENSHOTS=1` in its isolated
  environment.
- `tests/smoke.lua` remains a dependency-free quick smoke check.

## Native commands (generated project root)

```bash
lx sync --lua-version 5.1
nvim --headless --clean -u tests/minimal_init.lua -l tests/smoke.lua
nvim --headless --clean -u tests/minimal_init.lua -l scripts/test.lua --suite smoke
nvim --headless --clean -u tests/minimal_init.lua -l scripts/test.lua --suite unit
nvim --headless --clean -u tests/minimal_init.lua -l scripts/test.lua --suite integration
nvim --headless --clean -u tests/minimal_init.lua -l scripts/test.lua --suite ui
nvim --headless --clean -u tests/minimal_init.lua -l scripts/test.lua --suite all --report /tmp/report.json
nvim --clean -l scripts/dev.lua [--headless] [--keep-env] [-- <nvim args>...]
nvim --headless --clean -u tests/minimal_init.lua -c "checkhealth <namespace>" -c "qa!"
nvim --headless --clean -u NONE -c "helptags doc" -c "qa!"
stylua --check .
selene .
```

Native `scripts/test.lua` exit codes: `0` pass, `1` test failure/empty cases or
missing `smoke: ok` marker, `2` invalid arguments, `3` missing `mini.test` or
missing runtime profile (run `lx sync --lua-version 5.1`). It resolves the
project root from its own path, so it works from any cwd.

## Chaos criteria and fixed regression assets

Every template renders `tests/scenarios/chaos.md` and
`tests/scenarios/chaos.json`. The JSON file maps the seven layers to a
scenario ID, falsifiable assertions, collected `tests/{unit,integration,ui}/
test_*.lua` case names and evidence, or to a non-empty basis when the
capability is genuinely absent. `scripts/test.lua` discovers only
`test_*.lua`, so chaos scenarios stay documentation/agent guidance; CI runs
only the fixed native cases (`nvim-pilot test --suite all --json` or the
original grouped entry). Agent exploration is triggered separately and must
not add a new command, suite, runner or report protocol.

Local stand-ins are deterministic and local: `scripts/mock_cli.lua`,
`scripts/mock_agent_cli.lua` (normal control plus predefined
`duplicate-done`/`late-chunk`), `scripts/mock_rpc_server.lua` (normal methods
plus predefined `defer`/`flush`, `duplicate`, `split`, `crash`) and
`tests/support/barrier_transport.lua` (explicit event barriers and predefined
local fault modes). Unknown modes are rejected; fault switches exist only in
these test assets. New or old projects keep their existing tests; `init` only
fills missing chaos files and never overwrites differing user rules/tests.
Repository unit tests validate the six-template/42-cell completeness gate and
fail on missing evidence, mislabeled `not_applicable` or a new template
without adapted criteria.

## Plugin-manager verification (native and Forge)

Every generated template ships a standalone `scripts/verify.lua` (with
`scripts/verify/managers.lua` and template-specific `scripts/verify/feature.lua`).
It has no Python, uv, Forge or `mini.test` dependency and runs from the project
root:

```bash
nvim -l scripts/verify.lua --manager all --source local \
  --lazy-path /path/to/lazy.nvim --plug-path /path/to/plug.vim --json
nvim -l scripts/verify.lua --manager all --source git \
  --lazy-path /path/to/lazy.nvim --plug-path /path/to/plug.vim --json
# tui offline dependency copy:
nvim -l scripts/verify.lua --manager all --source local \
  --lazy-path /path/to/lazy.nvim --plug-path /path/to/plug.vim \
  --morph-path /path/to/morph.nvim --json
# trusted remote HTTPS repository at an explicit full commit:
nvim -l scripts/verify.lua --manager lazy --source remote \
  --repo https://github.com/OWNER/REPO --commit <40-hex-sha> \
  --lazy-path /path/to/lazy.nvim --json
```

Sources and evidence:

- `local` references the working tree only (no copy), verifies the source tree
  is unchanged, removes the reference, and confirms a fresh process no longer
  resolves the command/module while preserving a sentinel dependency.
- `git` creates a temporary read-only local `file://` Git mirror for the
  committed `HEAD`, lets the real manager install it, checks the managed copy's
  real path independence and `HEAD`, runs a fresh process with first-use/
  config/feature/health assertions, runs `:Lazy clean` or `:PlugClean` only in
  the dedicated temporary root, and checks removal plus sentinel preservation.
  Uncommitted changes are ignored and reported (`uncommitted_changes_ignored`).
- `remote` requires `--repo` (credential-free HTTPS) and full 40-hex `--commit`
  and verifies the actual installed `HEAD`; it is kept separate from `git`
  results and must be archived as unverified if not executed.
- `lazy.nvim` specs specify `main` and triggering `cmd` (and `opts`) and never
  pre-require the module or run health before first use; `vim-plug` configures
  `setup(...)` after `plug#end()`. Plugin templates wait for `:checkhealth`
  success and no errors while retaining warning text; `library` only uses the
  module API (`require` + `clamp`).
- Every combination uses fresh temporary HOME/XDG/manager root/lock/cache,
  starts outside the project, clears inherited Lua paths/startup/Git rewrites,
  disables manager auto-update/local specs, and validates path traversal,
  symlink escapes and credential URLs. Temporary cleanup rechecks ownership and
  real paths; plugin code still has system permissions (only run trusted
  commits; remote checks use credential-free isolated environments).
- Manager files are explicit (`--lazy-path`, `--plug-path`, optional
  `--morph-path` for TUI); missing inputs are `blocked` with preparation steps
  and exit 3, never silently installed. TUI pins `morph.nvim` v0.2.4.
- Statuses are `passed`, `failed`, `blocked`, `skipped`; stages include
  `prepare`, `install`, `startup`, `first_use`, `config`, `feature`, `health`,
  `uninstall`, `post_uninstall`, `cleanup` (`library` omits command-specific
  stages). `--json` writes exactly one object to stdout; logs go to stderr.
  Native exit codes: `0` all passed, `1` internal/report corruption, `2` usage
  error, `3` blocked environment, `4` feature/uninstall/cleanup failure.
- Feature assertions live in each template's `scripts/verify/feature.lua`;
  authors update them with core behavior changes. The verification matrix
  covers all six templates with both managers for local and Git sources, plus
  negative cases (missing/broken entry, missing morph, transport interruption,
  server timeout, CLI missing/tampered demo script, shadowed library module, wrong/dead remote, timeout, cleanup
  failure, path escape and same-name global plugin isolation). Generated README
  install snippets are extracted and replayed in isolated Neovim by
  `tests/integration/test_verify_managers.py`.

Release evidence gate (generated project, no Forge):

```bash
nvim -l scripts/verify.lua --manager all --source git --json > verify-git.json
nvim -l scripts/verify.lua --gate --report verify-git.json \
  --expected-commit "$(git rev-parse HEAD)" --json
```

The gate requires both `lazy` and `vim-plug` manager results (one combined
report or two separate reports), `source: git`, each manager commit equal to
the expected candidate commit, all required stages passed and cleanup passed.
Stale reports, missing managers, local-only passes or cleanup failures are
rejected (exit 4; corrupted report exit 1). Exit 0 only for complete evidence.

### Forge `verify`

`nvim-forge verify` invokes the same native entry through `NeovimAdapter` and
`CommandRunner`, validates the `nvim-forge.verify/v1` report (schema,
requested manager/source, required stages, skipped-stage reasons, manager
status/cleanup consistency and commit presence), and returns the same
conclusions. Flags mirror the native entry: `--manager lazy|vim-plug|all`
(default `all`), `--source local|git|remote` (default `local`),
`--lazy-path`, `--plug-path`, `--morph-path`, `--repo`/`--commit` (remote),
`--timeout` (or `NVIM_FORGE_VERIFY_TIMEOUT`, default 180s) and `--json`.
Manager paths also fall back to `NVIM_FORGE_LAZY_PATH`,
`NVIM_FORGE_PLUG_PATH` and `NVIM_FORGE_MORPH_PATH`. Exit precedence for mixed
results: internal error/report corruption `1`, feature/uninstall/cleanup
failure `4`, blocked environment `3`, success `0`; usage errors exit `2`. The
first manager failure never prevents checking the other manager. Missing
`scripts/verify.lua`, `scripts/verify/managers.lua` or
`scripts/verify/feature.lua` reports the missing paths and suggests
`nvim-forge init` (which fills missing files without overwriting existing
ones). Logs are redacted for secret-looking environment values and URL
credentials. `nvim-forge publish --dry-run` remains offline/no-write and does
not install or run verification implicitly.

Verification test coverage:

- `tests/integration/test_verify_native.py`: native basic local both managers,
  custom names/space paths, missing managers, invalid config, isolation from
  Forge/Python/mini.test, native-vs-Forge stage parity.
- `tests/integration/test_verify_managers.py`: Git/HTTPS-remote installs and
  HEAD checks, missing files/broken entry, timeout, network-off with local Git
  mirror, cleanup failure, symlink escape, inherited same-name global plugin,
  consecutive runs, full six-template matrix with negative cases, README
  snippet replay, release gate acceptance/rejections.
- `tests/unit/test_verify_workflow.py` and `tests/unit/test_cli.py`: selection,
  argument validation, corrupted/missing reports, subprocess exceptions,
  partial/mixed results, timeout cleanup reporting, redaction and CLI JSON/human
  output.
- CI pins `lazy.nvim` and `vim-plug` commits (and `plug.vim` SHA-256) and
  `morph.nvim` v0.2.4 in `.github/scripts/fetch-verify-tools.sh`; an explicit
  `verify-remote` workflow_dispatch job runs the remote HTTPS fixture tests
  separately from regular smoke jobs. Local macOS execution verified the
  verify suites on Neovim 0.13.0; GitHub Actions and minimum-version/Windows
  jobs remain unverified until CI runs.

## Forge workflows

### `nvim-forge dev [--headless] [--keep-env]`
- Interactive (default): spawns Neovim with inherited stdio (terminal input
  works), isolated env, project minimal init and `--listen <rpc_address>`.
- `--headless`: runs a startup probe (`dev: ready`) and exits.
- `--keep-env`: keeps the sandbox and prints `dev environment kept: <path>`.

### `nvim-forge test [--suite smoke|unit|integration|ui|all] [--json] [--keep-artifacts]`
- Unsupported suite → usage error (exit 2).
- `--suite smoke` executes `tests/smoke.lua` directly with runtime-only
  dependencies, ignores mini.test and returns `schema: nvim-forge.smoke/v1`
  (`runner: "smoke"`, `state`, `marker: "smoke: ok"`, `marker_seen`,
  `artifacts`); it exits 3 for a missing runtime dependency such as
  `morph.nvim` in `tui` with the `lx sync --lua-version 5.1` hint, and exits 4
  for assertion failure/abnormal exit/empty output without the marker.
- Runs `scripts/test.lua` via Neovim in an isolated sandbox; machine-readable
  report is written inside the sandbox artifacts directory.
- Exit codes: `0` pass (non-empty cases, no failures), `4` test failure /
  timeout / empty or missing report (never counted as pass), `3` environment
  error (e.g. missing `mini.test`/nvim), `2` usage error.
- Timeout: default 300s, override with `NVIM_FORGE_TEST_TIMEOUT` seconds (or
  workflow argument in tests). On timeout, `CommandRunner` kills the whole
  process group/tree on POSIX/Windows.
- `--json` data: `schema: nvim-forge.test/v1`, `runner: "mini.test"`, `suite`,
  `state` (`passed|failed|timeout|environment_error|usage_error`),
  `fine_grained_cases`, `counts` (`passed/failed/skipped/total`),
  `cases` (`name/file/suite/state/fails/notes`), `suites`, `duration_ms`,
  `exit_code`, `artifacts`.
- Case-level counts are reported only when the runner's JSON report was
  actually produced and parsed (`fine_grained_cases: true`); otherwise counts
  are `null` and the suite is reported as failed. Skipped cases are marked by
  wrapping `MiniTest.skip` during execution.
- `--keep-artifacts` keeps the sandbox and reports artifact paths for
  `runner-report.json` and `test.log`; without it the sandbox is removed and
  failure details are included in diagnostics/JSON.

### `nvim-forge verify [--manager lazy|vim-plug|all] [--source local|git|remote] [--lazy-path DIR] [--plug-path FILE] [--morph-path DIR] [--repo URL --commit SHA] [--timeout SECONDS] [--json]`
- Runs the generated project's `scripts/verify.lua` via Neovim in the current
  project root with explicit manager/dependency inputs (flags or
  `NVIM_FORGE_LAZY_PATH`/`NVIM_FORGE_PLUG_PATH`/`NVIM_FORGE_MORPH_PATH`); never
  installs tools silently. TUI uses `morph.nvim` v0.2.4 (`--morph-path` for
  offline copies). Remote requires a credential-free HTTPS `--repo` and full
  40-hex `--commit`.
- Preserves every manager result (first failure does not stop the other),
  validates `nvim-forge.verify/v1` schema/required stages/cleanup/status
  consistency, rejects corrupted or missing JSON with `verify_report_invalid`,
  redacts secret-looking env values and URL credentials, and kills child
  process trees on timeout (`verify_timeout`, cleanup reported failed because
  it could not be confirmed).
- Exit codes: `0` all managers passed; `1` internal error or corrupted report;
  `2` usage/invalid input; `3` environment blocked (missing manager/morph or
  `blocked` result); `4` feature/uninstall/cleanup failure. Mixed priority:
  internal/report error > verification failure > blocked. Missing verification
  scripts report paths and an `nvim-forge init` hint.

### `nvim-forge check [--json]`
- Required tools: `nvim` (probe compatibility) and `lx`; missing/incompatible
  → exit 3.
- Checks: `lux.toml`/`lux.lock` parse, project config JSON/TOML parse, entry
  module/plugin/tests/scripts presence, real Neovim LuaJIT syntax parsing of
  all project Lua files, and a real health-module probe in an isolated env.
- Optional tools `stylua` and `selene`: reported as `missing` with warnings;
  when present, `stylua --check` and `selene` are executed and failures make
  `check` exit 1. `NVIM_FORGE_REQUIRE_OPTIONAL=stylua,selene` makes missing
  listed tools CI-required (exit 3).
- Exit codes: `0` ok (optional warnings allowed), `1` check failure, `3`
  required tool issue.

### `nvim-forge fmt [--check]`
- Uses StyLua only (no duplicate formatter); resolves `NVIM_FORGE_STYLUA` or
  `stylua` on PATH; missing → exit 3 with hint.
- Passes only project Lua files under `lua/`, `plugin/`, `tests/`, `scripts/`
  (relative paths, fixed cwd = project root). `--check` passes `--check` and
  never writes. Failure → exit 1 with tool output diagnostics.

### `nvim-forge docs [--check]`
- Non-check: runs real `helptags doc`, writes `doc/tags`, then verifies
  `:help <namespace>.txt` resolves via runtimepath.
- `--check`: requires `doc/tags`, regenerates tags in a temporary copy and
  compares content; verifies `:help` resolution; writes nothing. Missing tags
  report `helptags_missing`; stale content reports `helptags_outdated`.
- When help changes: run `nvim-forge docs`, review and commit `doc/tags`
  together with the help change, then run `nvim-forge docs --check`.
- Failures → exit 1 with explicit diagnostic (missing docs, helptags error,
  outdated tags, help lookup failure).

### `nvim-forge build [--version V] [--lua-version 5.1] [--sync] [--tests] [--check] [--verify-install] [--force] [--release] [--json]`
- Always: validates `lux.toml`/`lux.lock`/modules/Lua syntax and release Git
  tag; generates a normalized rockspec with `lx generate-rockspec`; validates
  package/version/source tag/modules/dependencies; writes deterministic runtime
  `dist/<pkg>-<v>.tar.gz`, `dist/<pkg>-<v>-1.rockspec` and
  `dist/manifest.json` (`name`, `version`, `sha256`, `size`, `purpose`, etc.).
- Explicit optional stages: `--sync` (`lx sync` in isolated sandbox),
  `--tests` (full test suite), `--check` (static checks), `--verify-install`
  (local `lx install-rockspec` into temp tree + independent Neovim require).
- `build --sync` defers lock validation until after sync, so a fresh project
  can be prepared before tag checks; ordinary `build` never syncs or downloads
  and missing lock fails before any test/build step. Manifest/path validation
  happens before invoking `lx`; a missing tool exits 3.
- Strict `--release` rejects `--sync` and any `--lua-version` other than `5.1`,
  requires a clean working tree, tracked `lux.lock` and a tag at HEAD, snapshots
  tracked files from the tagged commit (rejecting symlinks/submodules/path
  escapes), runs internal sync/check/smoke/all/rockspec in that snapshot,
  requires both `lazy`/`vim-plug` Git verification at the same commit, rechecks
  the tag before writing `dist/`, and records source mode/tag/commit, lock
  digest and per-manager stage conclusions in `dist/manifest.json`.
- Refuses differing existing artifacts without `--force`; preserves a
  user-edited root rockspec. The validation step writes
  `<package>-<version>-1.rockspec` in the project root (absent → appears on
  success; custom bytes preserved with `existing_rockspec_preserved`; failure
  restores prior state with no new residue; symlinks refused). Delivery builds
  use an isolated copy, record pre-build state and collect artifacts only from
  `dist/`; do not commit root generated files by default or batch-delete/ignore
  all `*.rockspec`.
- Git-only runtime deps mark `publishable: false` and skip `--verify-install`
  (`verify_install_skipped`); a skipped install check is not a passed one.
  `publish --dry-run` reports `luarocks` `blocked` for such projects, while
  `source_owner_placeholder` is a separate warning that replacing `OWNER` does
  not lift.

## Safe headless validation checks

Ad-hoc headless checks should use the `wrapper.lua` entry documented in
`skills/nvim-forge/references/testing.md`: protect `loadfile` and execution
with `pcall`, write errors to stderr and exit with `cquit 1`, and exit `qa!` on
success. Launch with explicit argv/cwd/env in its own process group and a
timeout; on timeout terminate the group, bounded force-kill and reap, then
remove only this run's temporary directory. Real-subprocess coverage lives in
`tests/integration/test_headless_validation.py`.

### `nvim-forge publish [--dry-run] [--execute --confirm] [--target git|luarocks|all] [--version V] [--json]`
- Default dry-run reports version, targets, planned argv commands and verified
  artifacts; no network/file/command side effects. It also reports `ready`,
  `blocking_reasons` and local checks for Tag/HEAD/lock/artifacts/verification;
  only manifests from strict `build --release` with matching tag, HEAD,
  `lux.lock`, artifact hashes, both-manager Git verification and no `OWNER`
  placeholder are ready. Ordinary/legacy manifests and missing artifacts
  preview with `ready: false`.
- `--execute` without `--confirm` → exit 2 `confirmation_required`;
  `--execute --confirm` → exit 5 `publish_not_performed` (real uploads
  intentionally disabled; no side effects).
- Git-only projects block the LuaRocks target; explicit `--target luarocks`
  fails `publish_restricted` (exit 5). TUI Git delivery readiness does not
  require LuaRocks or Lux installation.

## Environment variables

| Variable | Purpose |
|---|---|
| `NVIM_FORGE_NVIM/LX/GIT/NVIM_PILOT` | Explicit executable overrides (no PATH mutation) |
| `NVIM_FORGE_STYLUA/SELENE/EMMYLUA/LUALS` | Optional tool overrides |
| `NVIM_FORGE_REQUIRE_OPTIONAL` | Comma-separated optional tools treated as CI-required by `check` |
| `NVIM_FORGE_TEST_TIMEOUT` | Seconds before the test workflow kills the run |
| `NVIM_FORGE_VERIFY_TIMEOUT` | Per-process timeout seconds for `verify`/native script (default 180) |
| `NVIM_FORGE_LAZY_PATH` / `NVIM_FORGE_PLUG_PATH` / `NVIM_FORGE_MORPH_PATH` | Explicit manager/dependency paths for `verify` (or pass flags) |
| `NVIM_FORGE_UPDATE_SCREENSHOTS=1` | Explicitly regenerate UI reference screenshots |

## Failure gates verified

- Deliberate failing mini.test case → native exit 1 / Forge exit 4 with case
  diagnostics; removed test restores pass.
- Deliberate skip → reported separately as `skipped`.
- Timeout injection → process tree killed, exit 4, state `timeout`, sandbox
  cleaned.
- Missing `mini.test` (no `lx sync`) → exit 3 with `lx sync` hint.
- Missing required `nvim`/`lx` in `check` → exit 3.
- Missing optional `stylua`/`selene` → warning only; present-but-failing tool
  → exit 1 or 3 as documented.
- UI baseline mismatch/absence → UI suite fails without rewriting baseline;
  explicit update regenerates it.


## Global Forge skill and MCP integration tests

- Global skill installer: `nvim-forge skill list|show|install --target-dir DIR
  [--dry-run]|uninstall --target-dir DIR` (see `skills/nvim-forge/` and
  `docs/compatibility/nvim-pilot.md`). Installer is transactional, refuses to
  overwrite user-modified/untracked files and symlinks, writes a manifest with
  version + sha256 hashes, and removes only unmodified owned files on
  uninstall. `new`/`init` never install it into projects or user globals.
- Real MCP end-to-end test (`tests/e2e/test_tui_mcp_debug.py`) spawns the
  project-configured `nvim-pilot --connect auto`, plans/creates copy sandboxes
  with trust digest confirmation, verifies `confirmation_required`,
  `runner_missing` and timeout branches, reproduces a tui key regression,
  fixes it in a fresh experiment, verifies cleanup and that a separate working
  Neovim instance is unchanged.
- Generated project debugging rules document the validated nvim-pilot 0.8.0
  sandbox args, plugin_dirs layout for Lux dependencies, pinned mini.test
  runner requirement, and client trust distinction.
- Tests use local smart-HTTP full-history git mirrors of the pinned upstream
  tags (populated via git CLI and served on 127.0.0.1) through a pytest
  fixture so real `lx sync` is fast and deterministic without flaky libgit2
  network behavior; real GitHub direct sync is also verified in earlier phases.


## Phase 07 build and release tests

- `tests/unit/test_publish_workflow.py`: publish dry-run plan, confirmation
  refusal, disabled real upload (`publish_not_performed`), Git-only LuaRocks
  restriction, artifact hash/version/manifest validation and no-side-effect
  snapshots; rockspec module ordering normalization.
- `tests/unit/test_skill_installer.py`: standalone deterministic skill zip
  export (9 files + manifest, overwrite refusal, extraction).
- `tests/integration/test_build_release_real.py` (real tools): full build with
  `--sync --tests --check --verify-install`; artifact manifest hashes/purposes;
  runtime-only source archive; deterministic rebuild; `--force` conflict
  handling; root rockspec preservation; independent LuaRocks-style consumer
  install/rollback; native Git pack clone consumption/rollback; real LuaRocks
  pure-Lua dependency (`inspect 3.1.3`) consumer and pack dependency limitation;
  `tui` Git-only build/publish restriction.
- `tests/integration/test_release_packaging.py`: `uv build` wheel/sdist,
  `uv tool install` clean wheel install outside the repository, all six
  templates generated from the installed wheel, Git track/clone hidden-file
  completeness, dev/test/build/skill install/export from the wheel, sdist wheel
  rebuild and resource-set equality, home-path/credential checks.
- `tests/integration/test_offline_workflows.py`: pre-synced `.lux` offline
  tests/dev/check/build with dead proxies; local smart-HTTP fixture mirror sync
  with no external network; unreachable-remote limitation.
- CI YAML: `.github/workflows/ci.yml`, `.github/workflows/release.yml`; tool
  installer scripts `.github/scripts/install-tools.{sh,ps1}` and composite
  action `.github/actions/setup-tools/action.yml`.


## Phase 08 acceptance and defect regression

- `tests/integration/test_scaffold_basic.py::test_new_permission_denied_parent_reports_clean_error`
  covers D-01: `new` into an unwritable parent fails with structured
  `target_not_writable` (exit 2) and writes nothing.
- `tests/unit/test_template_catalog.py::test_readmes_document_native_release_steps_without_forge`
  covers D-02/D-03: every template README documents native release steps
  (`git tag`, `lx generate-rockspec`, local consumer verification or Git-only
  limitation) with no `lsx` typo.
- Full acceptance evidence (13 scenarios, commands, checks, JUnit/log outputs)
  is under `reports/acceptance/`; summary in `reports/08-REPORT.md` and
  `reports/FINAL_REPORT.md`.
