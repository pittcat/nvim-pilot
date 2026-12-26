# Lux (`lx`) compatibility notes

Verified on 2026-12-17 against Lux CLI **0.55.10** on Linux x86_64.
Upstream project: <https://github.com/lumen-oss/lux> (LGPL-3.0+).

## Binary source and checksum

- Release asset used for local verification:
  `lx-x86_64-unknown-linux-gnu.tar.gz` from tag `v0.55.10`.
- SHA-256: `676fb1ea3f7cc533b8e56d69038d8e041125f07e16dffcd48b4e4a641cfbba8c`
  (contains a single regular `lx` binary).
- Installed into a dedicated tools directory
  `~/.local/share/nvim-forge-tools/lux-0.55.10/lx`; user `PATH` was not modified.
  Forge resolves `lx` via explicit path, `NVIM_FORGE_LX`, or `shutil.which("lx")`.
- The release binary reports `lux-cli 0.55.10`. `lx path full` warns
  `lux-lua library not found` in this standalone tarball, so Forge does **not**
  rely on `lux.loader` / `LUA_INIT` (see "Loading dependencies in Neovim" below).

## Commands confirmed from `lx --help` / subcommand help

| Command | Verified behavior |
|---|---|
| `lx --version` | prints `lux-cli 0.55.10` |
| `lx new <DIR>` | exists but requires an interactive TTY; Forge writes `lux.toml` directly instead |
| `lx add <SPEC> [--test] [--dev]` | adds dependency and updates `lux.toml` + `lux.lock` + `.lux/` tree (verified online with `dkjson`) |
| `lx sync` | synchronizes project tree with `lux.toml` and creates/updates `lux.lock`; second run reports no changes and leaves `lux.lock` bytes identical |
| `lx generate-lockfile` | generates lockfile without installing |
| `lx build [--only-deps]` | builds the project/dependencies; succeeds on a clean basic project |
| `lx test` | supported `[test]` backends: `busted`, `busted-nlua`, `command`, `script` |
| `lx path lua\|c\|bin\|init\|full` | prints runtime search paths / loader snippet |
| `lx generate-rockspec [--version V] [--output-format json\|text]` | requires `[source] url`/`dev` in `lux.toml`; release version generated a `rockspec_format = "3.1"` file when `source.url` has no template variables |
| `lx fmt`, `lx lint`, `lx check` | format/lint/type-check wrappers (StyLua/luacheck/EmmyLua); optional tools still need to be present |
| `lx install-lua` | can install Lua headers/interpreters; requires network/build toolchain |

Notes:
- There is **no** `lx lock` subcommand (unknown subcommand); use `lx sync` or
  `lx generate-lockfile`.
- `lx generate-rockspec --version scm` / `dev` refuses a git source unless a
  `source.tag` is supplied; `$(REF)` template variables require a resolvable
  repository context. Full rockspec validation belongs to Phase 07.
- `lx add github:owner/repo` and `[dependencies.<name>] git = ...` are listed in
  `lx add --help`; the same help states projects with git dependencies cannot be
  published to luarocks.org. Git-dependency end-to-end consumption is not
  claimed as verified in Phase 02.

## Lua version / profile

- `--lua-version` accepts `5.1`, `5.2`, `5.3`, `5.4`, `5.5`, `jit`, `jit52`.
- Verified working profiles:
  - **`5.1`** (Forge default): uses the Lua 5.1 ABI, the same ABI as Neovim's
    LuaJIT 2.1. With Lua 5.1 available on `PATH`, `lx sync` completes without
    downloading anything extra and creates `.lux/5.1/`.
  - `jit`: with a fresh sandbox it worked once but later triggers an attempt to
    download/build LuaJIT from source, which failed under the local proxy with
    SSL errors. `lx sync --lua-version jit` is therefore not the default.
- **Observed upstream limitation**: when `HOME`/`XDG_DATA_HOME` contains spaces,
  Lux 0.55.10's bundled LuaJIT install script fails with
  `sed: -e expression #1, char 28: unterminated 's' command` because the prefix
  is interpolated into an unquoted `sed` expression. Keep tool cache paths
  space-free as a workaround; project/cwd paths with spaces and Unicode work
  (verified).
- Lua requirement in generated manifests: `lua = ">=5.1"` (LuaJIT/Lua 5.1
  compatible).

## Lockfile and tree layout

- Lockfile: `lux.lock` at project root, JSON, `"version": "2.0.0"`, with
  `dependencies.rocks` (integrity hashes, source URLs) and
  `dependencies.entrypoints`. **Commit `lux.lock`.**
- Installed tree: `.lux/<lua-version>/...`, plus `.lux/.gitignore` and
  per-tree lock files. **Do not commit `.lux/`** (it is a build/install tree).
- `lx sync` also writes/updates `.luarc.json` with the workspace library list;
  committing `.luarc.json` is safe and recommended.
- Repeated `lx sync` on an unchanged project is idempotent: `lux.lock` bytes are
  unchanged and no new downloads occur.

## Loading dependencies in Neovim (verified)

`lx path lua --lua-version 5.1` prints `;`-separated Lua patterns;
`lx path c --lua-version 5.1` prints C-module patterns. Verified in
`nvim --headless -u NONE -i NONE` (LuaJIT 2.1):

- Without `LUA_PATH`, `require("dkjson")` fails with
  `module 'dkjson' not found`.
- With `LUA_PATH="<lx path lua>;;"` and `LUA_CPATH="<lx path c>;;"`,
  `require("dkjson")` succeeds and returns `dkjson 2.11`; project modules load
  via `runtimepath`.
- Appending `;;` preserves Neovim's built-in default search path. Without it,
  setting `LUA_PATH` replaces `package.path`.
- Loading through `lx run` / `lx lua` uses `LUA_INIT` and the optional
  `lux.loader`; the standalone release binary lacks `lux-lua`, so Forge uses
  `LUA_PATH`/`LUA_CPATH` instead. This also keeps plugin consumers independent
  of running `lx shell` at startup.

## Environment isolation observed

- Lux writes its global tree/cache under `XDG_DATA_HOME`/`XDG_CACHE_HOME`
  (e.g. `<XDG_DATA_HOME>/lux/tree/<lua>/...`,
  `<XDG_CACHE_HOME>/lux/https___luarocks.org_manifest-5.1`).
- Setting `HOME`, `XDG_CACHE_HOME`, `XDG_DATA_HOME`, `XDG_CONFIG_HOME` to a
  sandbox directory keeps user home untouched (integration test compares
  snapshots before/after).

## Platform status

| Platform | Status | Notes |
|---|---|---|
| Linux x86_64 | Verified locally | release tarball + checksums, real sync/build/require |
| Linux arm64 | Unverified | release asset exists; checksum not pinned |
| macOS | Unverified | release assets exist; not tested locally |
| Windows | Unverified | installer assets exist; not tested locally |
