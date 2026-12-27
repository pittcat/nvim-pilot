# Packaging, release runbook, CI and offline notes

This document covers the Phase 07 release preparation. No uploads, pushes,
tag pushes or account registrations are performed automatically.

## 1. Release artifacts

### Forge CLI (Python)

```bash
uv build
# -> dist/nvim_forge-0.1.0-py3-none-any.whl
# -> dist/nvim_forge-0.1.0.tar.gz
uv run nvim-forge skill export --output dist/nvim-forge-skill-0.1.0.zip --json
```

The wheel/sdist contain all templates (including `scripts_verify*.lua.j2`),
project rules, client config templates and the complete global `nvim-forge`
skill tree. The standalone skill zip can
be extracted independently (top-level `nvim-forge/SKILL.md`, eight references
and `.nvim-forge-manifest.json` with version, file list and SHA-256 hashes).

Recorded build environment (2026-12-17): `uv 0.11.7`, build backend
`hatchling 1.33.0`, build Python 3.13.13, project `requires-python >= 3.12`.

### Plugin project (`nvim-forge build`)

Run inside a tagged generated plugin project:

```bash
git tag v0.1.0
nvim-forge build [--sync] [--tests] [--check] [--verify-install] [--force] [--release] [--json]
```

- Always: validates `lux.toml` (package/version/lua/source/modules), `lux.lock`,
  runtime files and Lua syntax; verifies the release Git tag (`v<version>` or
  `<version>`); generates the rockspec with `lx generate-rockspec`; validates
  package/version/source tag/module/dependency contents; creates a deterministic
  runtime-only source archive; writes `dist/<package>-<version>-1.rockspec`,
  `dist/<package>-<version>.tar.gz` and `dist/manifest.json` (`schema_version:
  "nvim-forge-artifacts/v1"`, each artifact has `name`, `version`, `sha256`,
  `size`, `purpose`, `path`, `publishable`).
- Optional stages are explicit and reported as `passed`/`skipped`:
  `--sync` (`lx sync`), `--tests` (full project suite), `--check` (static
  checks), `--verify-install` (install the built rockspec into a temporary Lux
  tree with `file://` source and require the plugin in an independent Neovim).
- Fresh projects: `build --sync` defers lock validation until after sync, so a
  missing `lux.lock` can be created before tag checks; ordinary `build` never
  syncs or downloads and rejects a missing lock before tests/artifacts.
  Manifest/path validation happens before invoking `lx`; missing tools exit 3.
- Strict delivery: `build --release` rejects `--sync` and any
  `--lua-version` other than `5.1`, and requires a clean worktree, tracked
  `lux.lock` and a tag at HEAD. It materializes tracked files from the tagged
  commit into a temporary snapshot (rejecting symlinks, submodules and path
  escapes), runs internal sync/check/smoke/all/rockspec in that snapshot without
  writing back, and rechecks the tag before writing artifacts. It verifies both
  `lazy.nvim` and `vim-plug` from Git using `NVIM_FORGE_LAZY_PATH`,
  `NVIM_FORGE_PLUG_PATH` (and `NVIM_FORGE_MORPH_PATH` for TUI); missing manager
  paths exit 3/blocked. `dist/manifest.json` records source mode/tag/commit,
  lock SHA-256 and each manager's commit/stage/cleanup evidence. Only strict
  release manifests can make `publish` ready.
- Source archive includes only runtime files (`lua/**`, `plugin/**`, `doc/*.txt`,
  `README.md`, optional `LICENSE*`), with fixed timestamps/ownership/mode. It
  excludes tests, scripts, `.lux`, `.git`, `.agents`, `.claude`, `.codex`,
  `.mcp.json`, caches and local logs/secrets.
- Existing `dist/` artifacts with different content are refused unless
  `--force`; a user-edited root rockspec is preserved while `dist/` receives
  the freshly generated one. Rebuilds with unchanged inputs are byte-identical.
- Root rockspec behavior: `lx generate-rockspec` writes
  `<package>-<version>-1.rockspec` in the project root during validation. If
  the root file did not exist, it appears after a successful validation; if it
  existed unchanged or was user-customized, it stays byte-for-byte identical
  (custom content adds `existing_rockspec_preserved`) while `dist/` gets the
  freshly generated copy. On any build failure the previous root state is
  restored (absent stays absent, custom bytes restored) and a symlink is
  refused. For delivery, run the build in an isolated copy, record the
  pre-build file state and collect artifacts only from `dist/`. Root generated
  files are not part of the delivery commit by default; never batch-delete
  root rockspecs or add `*.rockspec` to `.gitignore`.
- Exit codes: `0` success, `3` missing required tool, `4` requested tests
  failed, `5` build/artifact/validation failure, `2` invalid input.

### `doc/tags` lifecycle

- Generated projects do not ship `doc/tags`. When help changes (or before
  delivery), run `nvim-forge docs`, review the generated `doc/tags`, commit it
  together with the `doc/*.txt` change, then run `nvim-forge docs --check`.
- `nvim-forge docs --check` is read-only and compares in a temporary copy: a
  clean checkout without tags reports `helptags_missing`; stale content reports
  `helptags_outdated`. After generating and committing tags, a fresh checkout
  passes. Without Forge, equivalent generation is
  `nvim --headless -u NONE -c "helptags doc" -c "qa!"`.

### Build vs install verification vs publish eligibility

- A successful `build` means artifacts were produced in `dist/`; read the
  stage list instead of inferring install or publish success.
- `--verify-install` executes a local rockspec install check for templates
  whose runtime dependencies are LuaRocks-installable (`basic`, `library`,
  `agent`, `rpc`, `cli`). For Git-only projects (`tui` with pinned `morph-nvim`) it is
  reported `verify_install: skipped` with `verify_install_skipped` and
  `luarocks_publishable: false`; a skipped stage is not a passed installation
  check.
- `publish --dry-run` reports eligibility: Git-only projects show the
  `luarocks` target `blocked` (and `--target luarocks` fails with
  `publish_restricted`). `source_owner_placeholder` is a separate warning;
  replacing `OWNER` in `lux.toml` does not lift a Git-only dependency
  restriction.

## 2. `nvim-forge publish` (dry-run by default)

```bash
nvim-forge publish [--dry-run] [--target git|luarocks|all] [--version V] [--json]
nvim-forge publish --execute --confirm [...]
```

- Default/`--dry-run`: reports version, targets, planned argument-vector
  commands and verified `dist/` artifacts; performs no network calls, no file
  writes and no command execution. It reports `ready` and `blocking_reasons`
  after rechecking local Tag/HEAD, `lux.lock`, artifact hashes and strict-build
  verification evidence; ordinary/legacy manifests, missing artifacts, `OWNER`
  placeholders, moved tags or lock drift preview with `ready: false` and name
  the offending tag/commit/file. Missing `dist/manifest.json` produces an
  `artifacts_missing` warning and plans `nvim-forge build` (execute mode
  refuses without artifacts). Hash/package/version mismatches fail with exit 5.
- Git-only projects (e.g. `tui` with `morph-nvim` Git dependency): LuaRocks
  target is reported `blocked`; explicitly requesting `--target luarocks` fails
  with `publish_restricted` (exit 5). `source_owner_placeholder` is reported
  separately and replacing `OWNER` does not change that Git-only block. A
  skipped `verify_install` is also never counted as a passed install check.
- `--execute` without `--confirm` fails with `confirmation_required` (exit 2).
- `--execute --confirm` runs the same preflight, then intentionally stops with
  exit 5 `publish_not_performed`: **real uploads are disabled in this
  release**. No network request, tag creation, push or upload occurs.
- No account or API token is needed for dry-run or the publication-readiness
  tests. The planned LuaRocks command references `$LUAROCKS_API_KEY` by name
  only; the CLI never reads or prints credentials.
- Atomic artifact writes roll back already-written files if a later artifact or
  manifest write fails; dry-run never writes files or contacts the network.
- Git-only TUI readiness does not require LuaRocks or a Lux install for Git
  consumers; LuaRocks remains blocked by `publish_restricted`.

### Manual publish runbook (for a future authorized release)

1. Ensure `lux.toml` `[source]` has a real repository owner/URL (replace
   `OWNER`), update version in `pyproject.toml` / `lux.toml`, commit and tag
   `v<version>`.
2. Build plugin artifacts: `nvim-forge build --release --verify-install`.
3. Verify the plan: `nvim-forge publish --dry-run --json` and require
   `ready: true` with an empty `blocking_reasons` list for a strict release.
4. Push the tag manually (`git push origin v<version>`).
5. For LuaRocks publishable templates (`basic`, `library`, `agent`, `rpc`, `cli`
   without Git-only runtime deps), upload the rockspec manually with the
   official LuaRocks tooling and a user-supplied `LUAROCKS_API_KEY`.
6. For Python release: `nvim-forge skill export`, `uv build`, verify wheel/sdist
   hashes, upload via your package index credentials (never commit tokens).
7. For `tui` or any Git-only dependency: distribute via Git/tag/pack only; do
   not upload to LuaRocks.

### PyPI name check

Checked on 2026-12-17 via `https://pypi.org/pypi/<name>/json`:

| Name | HTTP status | Result |
|---|---|---|
| `nvim-forge` | 404 | available at check time |
| `nvim_forge` | 404 | available at check time |
| `nvimforge` | 404 | available at check time |
| `forge-nvim` | 404 | available at check time |

No rename/rebrand was performed; availability can change.

### Plugin-manager verification evidence (lazy.nvim and vim-plug)

Release readiness requires both managers to pass the required stages on the
**same candidate commit** installed from Git:

```bash
# Candidate commit verification (native entry, no Forge required):
nvim -l scripts/verify.lua --manager all --source git \
  --lazy-path /path/to/lazy.nvim --plug-path /path/to/plug.vim --json > verify-git.json
nvim -l scripts/verify.lua --gate --report verify-git.json \
  --expected-commit "$(git rev-parse HEAD)" --json
```

Forge wrapper: `nvim-forge verify --manager all --source git --lazy-path ...
--plug-path ... --json` runs the same script and validates
`nvim-forge.verify/v1` (required stages, skipped reasons, cleanup/status
consistency). For TUI add `--morph-path /path/to/morph.nvim` offline (pinned
v0.2.4) or allow the pinned dependency installation.

- **Gate requirements:** both `lazy` and `vim-plug` results present (single
  combined report or two separate reports), `source: git`, each manager's
  actual `commit` equal to `--expected-commit`, all required stages `passed`,
  and `cleanup.status: passed`. Stale reports/commit mismatch, a missing
  manager, local-only passes, skipped required stages or cleanup failure are
  rejected (exit 4; corrupted/missing report exit 1). Archive reports with
  manager versions, Neovim version, source and commit; never infer release
  success from file presence or historical reports.
- **Evidence separation:** `local` proves the working tree only; `git` proves
  the committed candidate through a temporary read-only `file://` mirror;
  `remote` proves an explicitly supplied credential-free HTTPS repository and
  full commit, checks the actual installed HEAD, and is reported separately.
  If remote is not executed, record "remote unverified" and never reuse the
  `git` result.
- **Tools/pins:** `lazy.nvim` commit `306a05526ada86a7b30af95c5cc81ffba93fef97`;
  `vim-plug` commit `4c4e56b5f7384369927a075804b6a17de7644edd` with `plug.vim`
  SHA-256 `f2e856512c982063d0f4353744a29208e98fc622a474209e3a022969c974654a`;
  `morph.nvim` tag `v0.2.4` (`3d3d5ca1dfa52f3bad8cb90c18eb1c2c6baca6ba`).
  Missing manager paths are blocked with preparation steps; Forge never
  installs them silently. CI smoke jobs fetch these pinned tools via
  `.github/scripts/fetch-verify-tools.sh`; the explicit `verify-remote` job is
  separately gated by `workflow_dispatch`.
- **Publish behavior unchanged:** `nvim-forge publish --dry-run` stays offline
  with no writes/commands, `--execute --confirm` performs no implicit
  installation/upload (`publish_not_performed`), Git-only LuaRocks
  restrictions remain (`publish_restricted`), and verification evidence is a
  separate release-checklist gate rather than an implicit publish step.
- **Template acceptance matrix:** six templates × two managers for local and
  Git, with per-template success evidence and negative cases (broken entry,
  missing pinned morph, transport interruption, server timeout, missing CLI
  demo script, shadowed
  library module, error commit, dead network, timeout, cleanup failure, path
  escape, same-name global plugin, repeated runs), plus README install snippet
  replay. Reports are generated per Neovim version/source; minimum/stable CI
  coverage remains unverified locally until GitHub Actions runs.

## 3. Plugin distribution verification

- **Git/pack**: generated `README.md` includes lazy.nvim and `vim.pack`/pack
  installation; verified locally by cloning the project into
  `~/.local/share/nvim/site/pack/vendor/start/<name>` in an isolated HOME and
  requiring the module/command in a fresh Neovim. Removing the clone rolls
  back the consumer installation.
- **LuaRocks-style local build/install**: `lx install-rockspec` into a
  temporary Lux tree (with the built source archive rewritten to `file://`),
  followed by an independent Neovim process requiring the module from the Lux
  tree paths only (outside the project directory). Verified for basic and
  library templates and for a project with a real LuaRocks pure-Lua dependency
  (`inspect 3.1.3`, installed by Lux from LuaRocks); deleting the consumer tree
  rolls back installation.
- **Git/pack dependency limitation**: for a project depending on LuaRocks rock
  `inspect`, copying only plugin runtime files (`lua/`, `plugin/`, `doc/`)
  into a pack directory loads the plugin, but `require("inspect")` fails — the
  dependency is not bundled. Consumers must install dependencies via the
  rockspec/Lux or install them separately. `tui` requires the pinned Git
  `morph.nvim` plugin alongside it and is not LuaRocks publishable.

## 4. Continuous integration

- `.github/workflows/ci.yml`:
  - `lint`: Ruff check/format + ty on Ubuntu.
  - `python-tests`: unit tests + installed CLI test on Ubuntu/macOS/Windows.
  - `build-artifacts`: `uv build` + standalone skill zip + resource verification
    + artifact upload.
  - `mcp-binary`: builds `nvim-pilot` 0.8.0 from pinned revision
    `1442a7b50cafbdbaa0bb31f07238ffdfba1756a8` and uploads the Linux binary.
  - `smoke` matrix: Ubuntu min Neovim `0.10.4` (no MCP; includes non-tui
    verification matrix), Ubuntu tui minimum `0.12.7` (MCP; includes TUI
    verification), Ubuntu stable `0.13.0` full unit/integration/e2e (MCP),
    `macos-14` native core flow, `windows-latest` native core flow. Each job
    fetches pinned lazy.nvim/vim-plug/morph.nvim fixtures through
    `.github/scripts/fetch-verify-tools.sh` and records versions.
  - `verify-remote`: explicit manual `workflow_dispatch` job (`run_remote_verify`)
    that runs the remote HTTPS verification fixture tests separately; regular
    smoke jobs stay offline for remote inputs.
- All test/build jobs use `permissions: contents: read`, no publish tokens, and
  read-only GitHub Actions.
- `.github/workflows/release.yml`: manual `workflow_dispatch`, protected
  `environment: release`, read-only permissions; builds and verifies wheel/
  sdist/skill zip and uploads them as workflow artifacts only (no registry
  upload).
- Tool versions/sources and SHA-256 checksums are listed in
  [docs/compatibility/platforms.md](compatibility/platforms.md) and enforced by
  `.github/scripts/install-tools.{sh,ps1}`.
- Cache keys contain OS/architecture, tool versions, `uv.lock` and Lux lock
  hash (`hashFiles('uv.lock', '**/lux.lock')`). Caches store downloaded tools,
  uv cache and cargo registries; project `.lux` trees are never cached and
  every job performs a fresh sync, so a missing or stale cache cannot hide a
  broken tool/sync path. Tool installation scripts re-verify checksums and
  rebuild if binaries are absent.

### CI status in this phase

GitHub Actions were **not executed** locally (this workspace has no CI runner
and nothing was pushed). YAML was parsed/validated locally and the Linux
installer script was executed with real downloads/checksums for Neovim
0.13.0 + Lux 0.55.10 + StyLua 2.7.0, but macOS/Windows provisioning and the
Neovim minimum-version jobs remain **unverified** until CI runs. See
[reports/07-REPORT.md](../reports/07-REPORT.md) and the Phase 08 acceptance
evidence in [reports/FINAL_REPORT.md](../reports/FINAL_REPORT.md).

### CI troubleshooting

| Symptom | Likely cause / fix |
|---|---|
| `checksum mismatch for ...` | Tool release asset changed or wrong `NVIM_VERSION`; check pinned table in scripts/docs and update intentionally |
| macOS/Linux Lux archive missing | Unsupported arch; script falls back to `cargo install lux-cli --version 0.55.10 --locked` (ensure Rust 1.88+ / cargo available) |
| Windows Lux build slow/fails | Windows has no pinned portable Lux archive; uses `rustup toolchain install 1.88.0` + `cargo +1.88.0 install lux-cli --version 0.55.10 --locked` |
| `lx sync` cannot reach localhost mirror | Check `NO_PROXY=127.0.0.1,localhost` (tests add it) and that Python `http.server`/`git http-backend` works on the runner |
| `runner_invalid` / MCP tests fail | Ensure `nvim-pilot` artifact was built from pinned revision and is executable on Linux; test builds nvim-pilot per job artifact |
| tui tests fail on old Neovim | `tui` requires Neovim `>= 0.12.0`; run on the `0.12.7`/`0.13.0` jobs |
| Network test `test_luarocks_dependency...` fails | Needs access to LuaRocks and the dependency source host; retry or verify proxy configuration |
| Cache exists but tool missing | Loader scripts check binaries and re-download/re-verify; caches never include `.lux` project trees |

## 5. Offline capability

- **After a successful `lx sync`**, the project's `.lux` tree and `lux.lock`
  are local: `test`, `check`, `dev`, and `build --tests --check` (and
  `--verify-install` for dependency-free projects) work with no network.
  Verified locally with dead proxies.
- **Local fixture mirror**: the test suite provides full bare Git mirrors for
  pinned upstream test/runtime dependencies over local smart HTTP; a
  `lx sync` succeeded with an unreachable HTTP(S) proxy while only localhost
  was allowed (`NO_PROXY=127.0.0.1,localhost`). This is the supported
  air-gapped fixture/pre-cache workflow (pre-populate mirror or project `.lux`).
- **Limitation**: Lux has no general offline/cache fallback for resolving rock
  sources when `.lux` and a reachable source are both absent. In our test, a
  fresh project with an unreachable remote failed to sync and left a partial
  `lux.lock`/empty tree; do not rely on `lx sync` offline for uncached rocks.
  CI requires network access for tool downloads, fresh dependency sync, and the
  LuaRocks dependency test.
- `uv` has its own download cache; `uv sync --locked`/`uv build` can work from a
  warmed cache, but the Forge release artifacts are self-contained once built.

## 6. Tool installer and token hygiene

- No API token, private key or complete environment dump is written into
  reports, docs, wheel, sdist, templates or skill zip.
- Generated projects omit `.agents/skills/nvim-forge`, `.env`, credentials and
  local sandbox artifacts; releases are built from explicit allowlists.
- License and attribution: see [THIRD_PARTY_NOTICES.md](../THIRD_PARTY_NOTICES.md)
  and [LICENSE](../LICENSE) (MIT for nvim-forge).
