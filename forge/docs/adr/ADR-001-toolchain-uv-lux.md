# ADR-001: uv for the Forge, Lux for generated Lua projects

- Status: Accepted
- Date: 2026-12-17

## Context

We need a reproducible Python toolchain for the scaffolding CLI and a modern
Lua dependency manager for generated Neovim plugins. The project explicitly
excludes `mise` and `nvelope`.

## Decision

- The Forge itself is a Python 3.12+ project managed by `uv`: `pyproject.toml`
  with hatchling build backend, `uv.lock` committed, `uv sync --locked` for
  reproducible environments, `uv build` for wheel/sdist.
- Generated Lua projects use Lux (`lx`) with `lux.toml` and `lux.lock`.
  Forge never re-implements dependency resolution; it delegates to `lx` and
  reads structured outputs.
- `mise` and `nvelope` are not dependencies, tools, or fallback paths.
- The Forge CLI is not required by generated plugins at runtime or by plugin
  consumers; generated projects keep native `lx`/`nvim` workflows.

## Consequences

- Contributors need `uv`, Python 3.12+, Neovim, and a compatible `lx` binary
  for integration tests.
- Tool discovery is via explicit override/env/`shutil.which`; PATH is never
  mutated.
- Verified tool versions are recorded in `docs/compatibility/`.
