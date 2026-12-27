# Platform, Neovim version and CI compatibility matrix

Local verification date: 2026-12-17.

| Platform | Local execution | CI configuration | Status |
|---|---|---|---|
| Linux x86_64 | Full suite (unit, integration, e2e) on Neovim 0.13.0-dev, LuaJIT 2.1.1774896198, API level 14; real Lux 0.55.10, nvim-pilot 0.8.0, StyLua 2.7.0, git 2.43.0, Lua 5.1.5 | `ubuntu-latest`: lint, Python tests, build artifacts, min Neovim 0.10.4, tui min 0.12.7, stable 0.13.0 full suite with nvim-pilot | Locally verified on Linux; GitHub Actions not executed (no push) |
| macOS arm64/x86_64 | Not locally executed | `macos-14` native job with pinned Neovim 0.13.0; Lux archive for arm64, pinned cargo fallback for x86_64 | **BLOCKED / unverified** until CI runs |
| Windows x86_64 | Not locally executed (Windows branches exist in runner/timeout code) | `windows-latest` native job with pinned Neovim 0.13.0; Lux built from pinned crates.io version | **BLOCKED / unverified** until CI runs |

## Neovim version policy

- `basic`, `library`, `agent`, `rpc`, `cli` declare minimum Neovim `0.10.0`; `tui`
  declares `0.12.0`.
- Local verification used `0.13.0-dev-ac8459a` (the current development build
  on the verification machine). CI is configured with pinned releases:
  `0.10.4` (minimum for non-tui core flow), `0.12.7` (tui minimum), and
  `0.13.0` (current stable) — with pinned SHA-256 checksums in
  `.github/scripts/install-tools.{sh,ps1}`.
- **Minimum and stable versions are not yet confirmed by CI execution**; the
  CI matrix is written but has not run in this repository state. The smoke
  jobs also fetch pinned lazy.nvim, vim-plug and morph.nvim fixtures and run
  the local/Git verification matrix on the minimum and stable Neovim jobs;
  the TUI template is exercised on 0.12.7+.

## Pinned CI tools and sources

| Tool | Version | Source / checksum handling |
|---|---|---|
| Neovim | 0.10.4 / 0.12.7 / 0.13.0 | `github.com/neovim/neovim` release archives, hardcoded SHA-256 |
| Lux | 0.55.10 | `github.com/lumen-oss/lux` release archives (Linux x86_64/aarch64, macOS arm64) with hardcoded SHA-256; macOS x86_64 and Windows use `cargo install lux-cli --version 0.55.10 --locked` |
| StyLua | 2.7.0 | `github.com/JohnnyMorganz/StyLua` release zips with hardcoded SHA-256 |
| nvim-pilot | 0.8.0 (`1442a7b50cafbdbaa0bb31f07238ffdfba1756a8`) | `cargo install --git https://github.com/pittcat/nvim-pilot --rev <rev> --locked` (Linux job artifact reused by MCP-enabled Linux jobs) |
| Python | 3.12 | `astral-sh/setup-uv` |
| uv | 0.11.7 | `astral-sh/setup-uv` pinned version |
| lazy.nvim | `306a05526ada86a7b30af95c5cc81ffba93fef97` | `github.com/folke/lazy.nvim` pinned commit fetched by `.github/scripts/fetch-verify-tools.sh` |
| vim-plug | `4c4e56b5f7384369927a075804b6a17de7644edd` | `github.com/junegunn/vim-plug` pinned commit; `plug.vim` SHA-256 `f2e856512c982063d0f4353744a29208e98fc622a474209e3a022969c974654a` verified before use |
| morph.nvim | `v0.2.4` (`3d3d5ca1dfa52f3bad8cb90c18eb1c2c6baca6ba`) | `github.com/jrop/morph.nvim` pinned tag for TUI runtime/offline verification fixture |

CI cache keys include runner OS/architecture, tool versions, `hashFiles('uv.lock', '**/lux.lock')`.
Caches hold tool binaries, the uv download cache and cargo registries only —
never generated project `.lux` trees; every job runs a fresh `lx sync`.

## Verified locally vs. CI

- Locally verified: Linux tool-installer script with real downloads and
  checksum verification for Neovim 0.13.0, Lux 0.55.10, StyLua 2.7.0; cache
  hit path is idempotent.
- Workflow YAML parses with PyYAML, but GitHub Actions execution, macOS/Windows
  provisioning, minimum Neovim jobs, and Windows PowerShell installer are
  **unverified** in this phase.


## Phase 08 acceptance status (2026-12-17)

- Linux x86_64: all 13 acceptance scenarios executed and passed; full Python
  regression **249 passed** (unit/integration/e2e).
- macOS / Windows: **BLOCKED / unverified** (not executed locally); CI YAML
  remains the planned verification path.

## Reproducible workflows verification (2026-12-20)

Local verification host: **macOS arm64** (Darwin 24.6.0), project environment
Python 3.13.2 (`uv 0.6.9`), `nvim 0.13.0` (bob-installed launcher),
`git 2.50.1`, `stylua 2.4.0`, `nvim-pilot 0.8.0`; **`lx` is not installed on
this host**.

| Platform | Local execution (2026-12-20) | CI configuration | Status |
|---|---|---|---|
| macOS arm64 | `ruff check .`, `ruff format --check .`, `ty check src tests`, full Python regression (`pytest -q`: 376 passed, 46 skipped); native/Forge isolated smoke checks; doctor MCP skill validation. Real Lux sync/build and real plugin-manager matrices **not executed** because `lx` is absent (skipped/blocked, not claimed passed). | `platform-smoke` (`macos-14`, arm64) with pinned Neovim 0.13.0, StyLua 2.7.0, Lux 0.55.10; no-MCP generation, `sync`, `smoke`, `dev --headless`, portable CLI tests and JUnit skip gate. | Python/isolation/MCP checks locally passed; real Lux and platform CI **unverified** until CI runs |
| Linux x86_64 | Historical 2026-12-17 full suite evidence above; this round's full local regression was not re-executed on Linux. | Unchanged Linux jobs: lint, Python tests, artifact build, Linux-only `mcp-binary` build, pinned Neovim 0.10.4/0.12.7/0.13.0 smoke matrices and `verify-remote`. | **Not re-executed locally this round**; CI not executed |
| Windows x86_64 | Not locally executed; Windows cleanup code paths exist but no runner evidence this round. | `platform-smoke` (`windows-latest`, x64) with pinned Neovim 0.13.0, StyLua 2.7.0, Lux 0.55.10 (crates.io); no-MCP generation, `sync`, `smoke`, `dev --headless`, portable CLI tests and JUnit skip gate. | **BLOCKED / unverified** until CI runs |

Platform coverage notes:

- The new `platform-smoke` matrix intentionally exercises the **no-MCP** flow
  first: project generation, explicit `sync`, isolated smoke, headless `dev`,
  and the portable installed-CLI tests with a required JUnit gate. MCP binary
  builds and plugin-manager verification remain Linux jobs (`mcp-binary` and
  the Linux smoke/verify matrices), so no macOS/Windows artifact is relabeled
  as MCP or full-manager evidence.
- `check_ci_matrix.py` runs in the lint job and fails if the macOS/Windows
  platform jobs, Linux-only MCP build job, no-MCP smoke flow, JUnit gate or
  matrix consistency check is removed from `.github/workflows/ci.yml`.
- `check_junit.py` fails on any skipped case in a required run, so required
  scenarios cannot be silently skipped to obtain green CI.
- Uncovered locally this round: real Lux 0.55.10 sync/build/rockspec, real
  `lazy.nvim`/`vim-plug` Git installs, remote HTTPS verification, Windows
  directory-release behavior, and GitHub Actions execution. The Chinese
  summary with commands and exit codes is
  `reports/REPRODUCIBLE_WORKFLOWS_REPORT.md`.
