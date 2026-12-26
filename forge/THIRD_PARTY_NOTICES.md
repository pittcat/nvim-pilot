# Third-party notices

`nvim-forge` itself is licensed under the MIT License (see `LICENSE`).

It orchestrates, templates for, or documents the following third-party tools
and libraries; they are not vendored into this repository unless noted.

## Python runtime and build dependencies

| Component | License | Usage |
|---|---|---|
| Typer (vendored Click) | MIT | CLI framework |
| Rich | MIT | terminal output/help |
| Jinja2 | BSD-3-Clause | template rendering |
| tomlkit | MIT | TOML handling |
| Hatchling | MIT | build backend (build isolation) |
| uv | MIT / Apache-2.0 | Python project/build tool (not a package dependency) |
| pytest | MIT | development/tests |
| Ruff | MIT | development lint/format |
| ty | MIT | development type checking |

## Neovim ecosystem tools and Lua dependencies

| Component | License | Usage |
|---|---|---|
| Neovim | Apache-2.0 (with Vim-licensed components) | host editor/runtime; not bundled |
| Lux (`lx`) | LGPL-3.0 | Lua dependency manager invoked as an external executable; not bundled |
| mini.nvim | MIT | pinned test-only Lua dependency in generated projects (`v0.18.0`), fetched by Lux on demand; not bundled in Forge distributions |
| morph.nvim | MIT | pinned runtime Git dependency for the `tui` template (`v0.2.4`), fetched by Lux in generated projects only; not bundled and not LuaRocks publishable |
| Lua 5.1 / LuaJIT | MIT | optional standalone spec / Neovim Lua runtime; not bundled |
| nvim-pilot | Apache-2.0 (runtime executable; not bundled) | optional project MCP configuration, project skills installation, and debug workflow |
| StyLua | MPL-2.0 | optional formatter, invoked as external executable; not bundled |
| Selene | MPL-2.0 | optional linter, invoked as external executable; not bundled |

`nvim-forge` does not redistribute binary builds of Neovim, Lux, StyLua,
nvim-pilot or any Lua third-party library. Generated projects record their own
pinned dependency versions in `lux.toml` / `lux.lock`.
