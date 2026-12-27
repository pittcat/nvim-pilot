# Install, upgrade and uninstall

`nvim-forge` is a Python 3.12+ CLI distributed as a wheel and an sdist. The
package bundles all six plugin templates and the optional global
`nvim-forge` skill tree; installing it never modifies a generated plugin or
your global agent configuration.

## From a built wheel or sdist

```bash
uv build                       # produces dist/nvim_forge-<version>-py3-none-any.whl and .tar.gz

# Isolated tool install (recommended; do not use --system)
uv tool install --from dist/nvim_forge-0.1.0-py3-none-any.whl nvim-forge

nvim-forge --version
nvim-forge --help
```

Build and install from the sdist in the same way:

```bash
uv build --wheel dist/nvim_forge-0.1.0.tar.gz --out-dir dist/from-sdist
uv tool install --from dist/from-sdist/nvim_forge-0.1.0-py3-none-any.whl nvim-forge --force
```

The installed tool is self-contained: templates and skill resources are read
from the installed package (`importlib.resources` / package files), not from a
development checkout. To verify, run `nvim-forge templates --json` and
`nvim-forge skill show nvim-forge --json` from a directory outside this
repository.

## From a source checkout

```bash
uv sync --locked
uv run nvim-forge --help
uv run pytest
```

See [docs/development/dependencies.md](development/dependencies.md) for the
two dependency-management tracks (uv for the Forge CLI, Lux for generated Lua
projects).

## Upgrade and uninstall

```bash
# Reinstall from a newer wheel/sdist build
uv tool install --from dist/nvim_forge-<new-version>-py3-none-any.whl nvim-forge --force

# Remove the CLI (does not touch generated projects or global skill installs)
uv tool uninstall nvim-forge
```

The optional global skill is managed separately with explicit target
directories; `skill uninstall` removes only unmodified files recorded in its
manifest (see `nvim-forge skill show nvim-forge --json`):

```bash
nvim-forge skill export --output dist/nvim-forge-skill-0.1.0.zip --json
nvim-forge skill install --target-dir ~/.config/agent-skills --dry-run
nvim-forge skill install --target-dir ~/.config/agent-skills
nvim-forge skill uninstall --target-dir ~/.config/agent-skills
```

## Runtime tools and environment variables

The CLI never edits `PATH` or user configuration. Executables are resolved from
the environment override first, then `PATH`:

| Variable | Purpose |
|---|---|
| `NVIM_FORGE_NVIM` | Neovim executable (`>= 0.10.0` basic/library/agent/rpc/cli; `>= 0.12.0` tui) |
| `NVIM_FORGE_LX` | Lux (`lx`) executable (`>= 0.55.10`) |
| `NVIM_FORGE_GIT` | Git executable (tags/rockspec generation, local Git ops) |
| `NVIM_FORGE_NVIM_PILOT` | Optional `nvim-pilot` executable (`>= 0.8.0`); project skills/config installation |
| `NVIM_FORGE_STYLUA` | Optional StyLua executable for `fmt` / `check` |
| `NVIM_FORGE_SELENE` | Optional Selene executable for `check` |
| `NVIM_FORGE_LUALS`, `NVIM_FORGE_EMMYLUA` | Optional Lua language server paths reported by `doctor` |
| `NVIM_FORGE_REQUIRE_OPTIONAL` | Treat configured optional tools as required in `check` |
| `NVIM_FORGE_TEST_TIMEOUT` | Timeout seconds for generated project test runs |
| `NVIM_FORGE_VERIFY_TIMEOUT` | Per-process timeout seconds for `verify` (default 180) |
| `NVIM_FORGE_LAZY_PATH` | Explicit lazy.nvim checkout directory for `verify` (contains `lua/lazy/init.lua`) |
| `NVIM_FORGE_PLUG_PATH` | Explicit vim-plug `plug.vim` file for `verify` |
| `NVIM_FORGE_MORPH_PATH` | Explicit local `morph.nvim` v0.2.4 copy for TUI verification (offline) |
| `NVIM_FORGE_UPDATE_SCREENSHOTS=1` | Explicitly rewrite committed UI screenshot baselines |

`nvim-forge doctor --json` reports native toolchain, optional tools,
nvim-pilot binary/skills capability, and client project configuration separately.
Missing optional tools are warnings; missing required tools exit with code 3.
The Forge CLI does not read, print or store API tokens.

## Template compatibility summary

| Template | Minimum Neovim | Runtime dependencies | Consumer installation |
|---|---|---|---|
| `basic` | 0.10.0 | none | Git/pack (`runtimepath`, pack dirs), LuaRocks rockspec |
| `library` | 0.10.0 (tests) | none | copy `lua/`, LuaRocks rockspec |
| `tui` | 0.12.0 | `morph-nvim` `v0.2.4` (Git-only) | Git/pack with pinned `morph.nvim`; lazy.nvim/vim-plug guides; **not LuaRocks publishable** |
| `agent` | 0.10.0 | none | Git/pack, LuaRocks rockspec |
| `rpc` | 0.10.0 | none | Git/pack, LuaRocks rockspec |
| `cli` | 0.10.0 | none | Git/pack, LuaRocks rockspec |

Every template README documents lazy.nvim and vim-plug local/remote
installation, first use, diagnosis, safe uninstall and a no-Forge release
checklist with `scripts/verify.lua` / `--gate`.

The full dependency/license matrix is in [docs/templates.md](templates.md).
Release packaging, LuaRocks verification and offline notes are in
[docs/release.md](release.md).
