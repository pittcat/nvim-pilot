# Development and release dependencies

`nvim-forge` deliberately separates two dependency-management tracks. Neither
uses `mise` or `nvelope`.

## 1. The Forge CLI (Python track)

- Toolchain: Python `>= 3.12`, `uv`, `hatchling` build backend.
- Manifest and lockfile: `pyproject.toml` + `uv.lock` (committed).
- Runtime Python dependencies: Jinja2 (`StrictUndefined` rendering), Rich,
  tomlkit, Typer (vendored click).
- Development group: pytest, Ruff, ty.
- Commands:

```bash
uv lock --check
uv sync --locked
uv run ruff check .
uv run ruff format --check .
uv run ty check src tests
uv run pytest
uv build                       # wheel + sdist in dist/
```

- Build isolation resolves `hatchling>=1.25` from PyPI (observed `1.33.0`).
  Wheel resources: `nvim_forge/templates/**` and `nvim_forge/skills/**`
  (force-included from the repository-level `skills/` tree). The sdist rebuilds
  a wheel with identical resource file names.
- Build tool versions observed on 2026-12-17: `uv 0.11.7`, `hatchling 1.33.0`,
  build Python 3.13.13 (project supports 3.12+).

## 2. Generated Neovim plugin projects (Lua track)

- Toolchain: Lua/LuaJIT (host Neovim), Lux (`lx` 0.55.10), Git.
- Manifest and lockfile: `lux.toml` + `lux.lock` (commit `lux.lock`; never
  commit `.lux/`).
- Profile: Lua `5.1`, matching Neovim's LuaJIT ABI.
- `[test_dependencies]`: `mini-nvim` pinned Git tag `v0.18.0` (test-only; never
  included in runtime rockspecs).
- `tui` only: `[dependencies.morph-nvim]` pinned Git tag `v0.2.4`; Git-only
  distribution, not vendored, not publishable to LuaRocks.
- Forge workflows orchestrate `lx sync` / `lx generate-rockspec` / local
  `lx install-rockspec` in isolated HOME/XDG sandboxes; they never modify the
  user's global Lux tree or Neovim configuration.
- Native project commands remain available without Forge:

```bash
lx sync --lua-version 5.1
nvim --headless -u tests/minimal_init.lua -l scripts/test.lua --suite all
nvim -l scripts/dev.lua --headless
lx generate-rockspec --lua-version 5.1 --version 0.1.0   # after git tag
```

## Release-time dependency handling

- Plugin build (`nvim-forge build`) validates `lux.toml`/`lux.lock`, module
  files and Lua syntax, generates a rockspec with `lx generate-rockspec`,
  writes a deterministic runtime-only source tarball and `dist/manifest.json`.
- Optional stages are explicit: `--sync`, `--tests`, `--check`,
  `--verify-install` (local `lx install-rockspec` into a temporary tree +
  independent Neovim require), and `--force` for replacing existing artifacts.
- Runtime dependencies from LuaRocks are listed in the rockspec; test
  dependencies are never copied into it. Git-only runtime dependencies block
  LuaRocks publishing and skip local rockspec install verification.
- The Python CLI and generated plugins do not share a runtime environment:
  consumers need neither Python/uv nor Forge to use a published plugin.
