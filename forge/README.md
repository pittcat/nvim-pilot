# nvim-forge

Forge is the project generation module of Nvim Pilot. See the
[module interfaces](../docs/development/integration.md) and
[joint acceptance](../docs/development/acceptance.md). Run the Python commands below from `forge/`.

Scaffolding and workflow CLI for maintainable Neovim plugins. Python + uv build
the forge; [Lux](https://lux.lumen-labs.org/) (`lx`) manages Lua dependencies in
generated plugin projects. `mise` and `nvelope` are explicitly not used.

## Requirements

- Python 3.12+
- [uv](https://docs.astral.sh/uv/)
- For project generation and workflows: Neovim, Lux (`lx`), Git
- Optional: `nvim-pilot` (installed project skills and Agent client configuration)

Generated plugin users do **not** need Python, uv or nvim-forge to run a
published plugin.

## Quickstart (development)

```bash
uv sync --locked
uv run nvim-forge --help
uv run nvim-forge --version
```

Run the quality gates:

```bash
uv lock --check
uv sync --locked
uv run ruff check .
uv run ruff format --check .
uv run ty check src tests
uv run pytest
```

## Generate a plugin project

```bash
# Default: validates with real Neovim, writes files in a staging directory,
# installs nvim-pilot client configs + project skills, then lands atomically.
uv run nvim-forge new awesome.nvim
uv run nvim-forge new awesome.nvim --template basic --path ./projects

# Skip MCP configs/skills (they can be added later with default init):
uv run nvim-forge new awesome.nvim --no-mcp

# Add missing engineering files to an existing plugin (never overwrites).
# Generated projects record their template and names in .nvim-forge.json;
# older projects are detected safely or selected explicitly with --template:
uv run nvim-forge init
uv run nvim-forge init --path ./existing.nvim --template tui --dry-run

# List templates and capability requirements:
uv run nvim-forge templates --json
```

Available templates (`--template <id>`):

| Template | What you get |
|---|---|
| `basic` | Plugin with `setup`, `:Command`, status API, `checkhealth`, unit/integration/UI tests |
| `library` | Pure Lua library (Lua 5.1/LuaJIT, no `vim`), standalone pure-Lua spec, rockspec support |
| `tui` | Interactive floating TUI panel on `morph.nvim` (pinned Git dependency) with keys, cleanup and screen tests |
| `agent` | Replaceable-transport streaming session state machine, local fixture/mock CLI, streaming UI |
| `rpc` | Local JSON-RPC 2.0 over stdio with strict Content-Length framing, timeout/cancel/shutdown |
| `cli` | One-shot external CLI runs via async `vim.system` argv, JSON result adapter, timeout/cancel and child cleanup |

All templates also ship `tests/scenarios/chaos.md` and `tests/scenarios/chaos.json`
with seven-layer criteria, predefined local stand-ins and collected offline
cases; `tui` and `agent` add `panel.md` / `stream.md` as normal interactive
scenarios. See [docs/templates.md](docs/templates.md) for the capability matrix,
dependency matrix and template-specific distribution limits (for example `tui`
is Git-only because `morph.nvim` is not on LuaRocks).

`new --path DIR` places the project in `DIR/NAME`; `init --path DIR` targets the
existing project directory itself. Name normalization previews the mapping:
`awesome.nvim` -> namespace `awesome`, command `:AwesomeStatus`, rock package
`awesome`, plugin file `plugin/awesome.lua`.

Generated projects contain `AGENTS.md` + `CLAUDE.md` pointing to the same
`.agents/rules/`, local nvim-pilot skills in `.agents/skills/` and
`.claude/skills/`, `.mcp.json` + `.codex/config.toml` (when MCP is enabled),
native tests (`tests/smoke.lua`), `scripts/dev.lua`, `scripts/verify.lua` plus
`scripts/verify/managers.lua` and `scripts/verify/feature.lua` (native
lazy.nvim/vim-plug acceptance without Forge), `doc/`, `lux.toml` and rules — no
Python/uv/Forge runtime requirement for plugin consumers.

## Project workflows

Run inside a generated project directory (all commands use an isolated
HOME/XDG/temp/RPC sandbox and never read user Neovim config):

```bash
uv run nvim-forge dev [--headless] [--keep-env]
uv run nvim-forge sync [--lua-version 5.1] [--json]
uv run nvim-forge test [--suite smoke|unit|integration|ui|all] [--json] [--keep-artifacts]
uv run nvim-forge verify [--manager lazy|vim-plug|all] [--source local|git|remote]
  [--lazy-path DIR] [--plug-path FILE] [--morph-path DIR]
  [--repo HTTPS_URL --commit 40HEX] [--timeout SECONDS] [--json]
uv run nvim-forge check [--json]
uv run nvim-forge fmt [--check]
uv run nvim-forge docs [--check]
uv run nvim-forge build [--version V] [--lua-version 5.1] [--sync] [--tests] [--check] [--verify-install] [--force] [--release] [--json]
uv run nvim-forge publish [--dry-run] [--target git|luarocks|all] [--json]
```

- `sync` runs Lux against the project manifest, creates/updates `lux.lock` and
  the target `.lux/<lua-version>` tree (default `5.1`), rejects symlinked
  lock/tree paths, and reports lock change/install state plus the next step.
  `new`/`init` never sync implicitly; they print the native `lx sync` hint.
- `test --suite smoke` runs `tests/smoke.lua` directly in runtime-only isolated
  mode and requires the explicit `smoke: ok` marker (`nvim-forge.smoke/v1`
  data). Full suites (`unit|integration|ui|all`) run mini.test (pinned as a Lux
  Git test dependency), write `nvim-forge.test/v1` JSON reports, exit 4 on
  failures/timeouts/empty reports, and kill child process trees on timeout.
  `--suite all` remains the original mini.test set (smoke is separate).
- `verify` runs the generated project's native `scripts/verify.lua` through
  real `lazy.nvim`/`vim-plug` installations in isolated HOME/XDG/manager roots.
  It verifies local working tree, committed Git HEAD or an explicit trusted
  HTTPS remote commit, validates `nvim-forge.verify/v1` reports and required
  stages, and exits 0 pass, 1 internal/report error, 2 usage error, 3 blocked
  environment, 4 feature/uninstall/cleanup failure. Manager paths are explicit
  (flags or `NVIM_FORGE_LAZY_PATH`/`NVIM_FORGE_PLUG_PATH`/`NVIM_FORGE_MORPH_PATH`)
  and never installed silently; TUI uses pinned `morph.nvim` v0.2.4. See
  [docs/testing.md](docs/testing.md) and [docs/release.md](docs/release.md).
- `check` runs static config/Lua syntax/health checks; missing optional tools
  are warnings, missing required tools exit 3.
- `docs` generates/validates `doc/tags` and `:help` resolution without writing
  in `--check` mode.
- `build` validates `lux.toml`/`lux.lock`/modules/Lua syntax, verifies the
  release Git tag, generates a rockspec via Lux and a deterministic runtime-only
  source archive, and writes `dist/` plus `dist/manifest.json` with name,
  version, SHA-256 and purpose. Optional stages (`--sync`, `--tests`,
  `--check`, `--verify-install`) are explicit; existing differing artifacts need
  `--force`. `build --sync` can create a missing lock before lock validation;
  ordinary build never syncs or downloads. Strict `build --release` requires a
  clean tagged commit and `--lua-version 5.1`, builds from a tracked commit
  snapshot, runs sync/check/smoke/all/rockspec there, verifies both plugin
  managers from Git (`NVIM_FORGE_LAZY_PATH`, `NVIM_FORGE_PLUG_PATH`, optional
  `NVIM_FORGE_MORPH_PATH`), rechecks the tag before writing, and records
  source/tag/commit/lock/verification evidence in `dist/manifest.json`.
- `publish` is dry-run by default and performs no network or file side effects;
  it reports `ready` and `blocking_reasons` after rechecking local tag/HEAD,
  `lux.lock`, artifact hashes and strict-build verification evidence. Ordinary
  or legacy manifests, missing artifacts and `OWNER` placeholders are
  previewable but never ready. `--execute` requires `--confirm`, and real
  uploads are intentionally disabled in this release (see
  [docs/release.md](docs/release.md)).
- Every workflow has a native equivalent documented in the generated
  `README.md` and `.agents/rules/` (see [docs/testing.md](docs/testing.md)).
- Test architecture decision: [ADR-003](docs/adr/ADR-003-mini-test-dependency.md).

## Global nvim-forge skill (optional)

The Forge skill is distributed separately from generated projects and is
installed only into an explicit directory:

```bash
uv run nvim-forge skill list --json
uv run nvim-forge skill show nvim-forge --json

# Explicit user-level or temporary directory; never automatic from new/init
uv run nvim-forge skill install --target-dir ./tmp-skills --dry-run
uv run nvim-forge skill install --target-dir ./tmp-skills
uv run nvim-forge skill uninstall --target-dir ./tmp-skills
```

The skill source is `skills/nvim-forge/SKILL.md` plus eight on-demand
references (`cli`, `templates`, `project-layout`, `dependencies`,
`development`, `testing`, `mcp-integration`, `release`). Project skills are
separate and come from `nvim-pilot`; generated projects never contain the
`nvim-forge` skill. See [docs/compatibility/nvim-pilot.md](docs/compatibility/nvim-pilot.md)
for the validated MCP sandbox workflow and client verification status.

## CLI contract

```text
nvim-forge new NAME [--template basic] [--path DIR] [--no-mcp] [--dry-run] [--json]
nvim-forge init [--path DIR] [--template ID] [--no-mcp] [--dry-run] [--json]
nvim-forge templates [--json]
nvim-forge doctor [--json]
nvim-forge bootstrap [--dry-run] [--json]
nvim-forge dev [--headless] [--keep-env]
nvim-forge sync [--lua-version 5.1] [--json]
nvim-forge test [--suite smoke|unit|integration|ui|all] [--json] [--keep-artifacts]
nvim-forge verify [--manager lazy|vim-plug|all] [--source local|git|remote] [--lazy-path DIR] [--plug-path FILE] [--morph-path DIR] [--repo URL --commit SHA] [--timeout SECONDS] [--json]
nvim-forge check [--json]
nvim-forge fmt [--check]
nvim-forge docs [--check]
nvim-forge build [--version V] [--lua-version 5.1] [--sync] [--tests] [--check] [--verify-install] [--force] [--release] [--json]
nvim-forge publish [--dry-run] [--execute --confirm] [--target git|luarocks|all] [--version V] [--json]
nvim-forge skill list|show|install|uninstall|export ...
```

Global flags: `--verbose` shows tracebacks for unexpected errors.

`--json` writes a versioned envelope (`schema_version: "nvim-forge/v1"`) to
stdout: `command`, `status`, `data`, `diagnostics`, `error`, `message`.
Diagnostics and human error summaries always go to stderr.

### Exit codes

| Code | Meaning |
|---|---|
| 0 | Success |
| 1 | General failure (including not-implemented commands) |
| 2 | Usage or invalid input (including unsafe paths) |
| 3 | Environment/tool problem (missing or incompatible required tool) |
| 4 | Generated project test or verification failure (feature, uninstall or cleanup) |
| 5 | Build or publish failure |

## Packaging and installation

- Install/upgrade/uninstall and environment variables: [docs/install.md](docs/install.md)
- Release runbook, LuaRocks/Git distribution, CI matrix and offline notes: [docs/release.md](docs/release.md)
- Two dependency-management tracks (uv for the CLI, Lux for generated Lua projects): [docs/development/dependencies.md](docs/development/dependencies.md)
- Platform/CI compatibility matrix: [docs/compatibility/platforms.md](docs/compatibility/platforms.md)
- Reproducible plugin workflows acceptance report: `reports/REPRODUCIBLE_WORKFLOWS_REPORT.md`
- Third-party licenses and attribution: [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)

Local release artifacts are produced with `uv build`,
`uv run nvim-forge skill export --output dist/nvim-forge-skill-0.1.0.zip`,
and (inside a tagged plugin project) `nvim-forge build --release`. CI is defined
in `.github/workflows/ci.yml` (Linux minimum/stable matrix, Linux-only MCP build
artifact, plus native macOS and Windows no-MCP platform smoke jobs) and manual
release preparation in `.github/workflows/release.yml`; GitHub Actions
execution is not performed by local development.

## Development docs

- [ADR-001: Python/uv + Lux toolchain](docs/adr/ADR-001-toolchain-uv-lux.md)
- [ADR-002: CLI stack and dependency policy](docs/adr/ADR-002-cli-stack.md)
- Phase reports: `reports/NN-REPORT.md`, status summary: `reports/STATUS.md`

## License

MIT — see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) for third-party attributions.
