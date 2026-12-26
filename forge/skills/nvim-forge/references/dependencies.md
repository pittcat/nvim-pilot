# Dependencies (Lux)

- Python/uv is only for the Forge CLI and its tests. Generated plugin
  consumers never need Python, uv or nvim-forge.
- Generated projects use Lux (`lx` 0.55.x verified) with Lua profile `5.1`
  (`lua = ">=5.1"` = Neovim LuaJIT 2.1 Lua 5.1 ABI):
  `lx sync --lua-version 5.1`. Commit `lux.toml` and `lux.lock`; never commit
  `.lux/`.
- `mini-nvim` v0.18.0 is pinned as a **test-only** Git dependency
  (`[test_dependencies]`) in every template. First `lx sync` needs network to
  fetch the tag; afterwards tests load the project-local `.lux/5.1/
  test_dependencies/5.1/<hash>-mini-nvim@v0.18.0-1/src` via
  `tests/minimal_init.lua` (no global install).
- `tui` pins `morph-nvim` v0.2.4 as a **runtime Git dependency**
  (`[dependencies.morph-nvim]`). It is not on LuaRocks and Lux documents that
  Git dependencies cannot publish to luarocks.org: `tui` is Git-only and
  consumers must install `jrop/morph.nvim` at the same tag (`v0.2.4`). Do not
  vendor morph.nvim or use nvelope/nvl.
- `lux.toml` contains a `[source]` template URL with `OWNER` placeholder and
  `[build.modules]`. Replace `OWNER` before publishing a rockspec. Generate
  rockspecs with `lx generate-rockspec --lua-version 5.1 --version <v>` after
  commit/tag; verify runtime dependencies only (test deps excluded).
- Native C modules require Lua 5.1/LuaJIT ABI and platform verification; no
  template ships C extensions by default.
- Known local limitation: Lux 0.55.x can fail installing its bundled LuaJIT
  when HOME/XDG cache paths contain spaces; keep caches in space-free paths.
