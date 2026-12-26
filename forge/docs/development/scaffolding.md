# Scaffolding design (Phase 03+)

## Pipeline

`nvim-forge new NAME` / `nvim-forge init` execute the same staged pipeline:

1. Validate and normalize names (`scaffolding/naming.py`): repo/directory name,
   Lua namespace, Vim user command, LuaRocks package and plugin path.
2. Load the packaged template manifest (`scaffolding/manifest.py`) from
   `importlib.resources` (`nvim_forge.templates/<id>/manifest.json`).
3. Render all files in memory with Jinja2 `StrictUndefined`
   (`scaffolding/render.py`). Output paths are validated with the same portable
   relative-path rules as `paths.py`, duplicate outputs and template-variable
   residue are rejected, line endings are LF with a single trailing newline.
4. Structural validation: generated JSON/TOML must parse.
5. Preconditions: Neovim >= 0.10 with LuaJIT (real syntax validation via
   `loadfile`) and, unless `--no-mcp`, a compatible `nvim-pilot >= 0.8.0` with
   the `skills` subcommand.
6. `new`: render/write to a staging directory in the target parent, install
   MCP configs and skills in staging, verify both skill trees, rename staging
   to the final target, then best-effort `git init`. Any failure removes the
   staging directory, leaving no half project.
7. `init`: build a plan (create / unchanged / preserved / conflict / config
   update), precheck MCP skills with `nvim-pilot skills install --dry-run`, then
   apply inside a transaction that restores modified configs and removes
   created files/dirs/skill files on failure.

## Name normalization

| Identifier | Rule | Example (`My-Plugin.nvim`) |
|---|---|---|
| project/repo name | user input, validated as one safe path component | `My-Plugin.nvim` |
| Lua namespace / entry module | lowercase, `-` and `.` -> `_`, collapsed, ASCII `[a-z_][a-z0-9_]*` | `my_plugin` |
| plugin file | `plugin/<namespace>.lua` | `plugin/my_plugin.lua` |
| user command | PascalCase words + `Status`, must start with a letter | `MyPluginStatus` |
| rock package | lowercase kebab-case | `my-plugin` |

Rejected: traversal/slashes, Windows reserved names, trailing dot/space,
control characters, non-ASCII names (hint: keep Unicode in parent paths),
names producing an invalid namespace or command. `..`, absolute paths and
symlinked escape components are rejected by `paths.py`.

## Init policy

- Missing template/MCP files are created.
- Existing identical template files are reported `unchanged`.
- Existing differing **implementation** files (`lua/**`, `plugin/**`) are
  reported `preserved` and never modified.
- Existing differing **config** files (`lux.toml`, `.luarc.json`, `.gitignore`,
  `stylua.toml`, `selene.toml`) are `preserved` (for example after `lx sync`
  updates `.luarc.json`).
- Existing differing **engineering** files (README, AGENTS/CLAUDE, rules, doc,
  tests, scripts) are reported as `file_conflict`; init lists all conflicts and
  exits non-zero **without writing anything**.
- `.mcp.json` and `.codex/config.toml` are merged: other servers/comments are
  preserved, the `nvim` server entry is appended if missing, an identical
  entry is `unchanged`, and a different `nvim` entry or unparseable file is a
  `config_conflict` that stops init.
- Project skills are installed with `nvim-pilot skills install --dir ...` (never
  copied from a source checkout). Pre-existing conflicts reported by the
  dry-run are `skill_conflict`s that stop init; third-party skills are
  preserved; both skill trees must contain identical nvim-pilot-managed content
  before init succeeds.
- No `--force` option exists. A failed apply rolls back its changes.

## MCP configuration

Default `new`/`init` register the same local stdio server in both clients:

- `.mcp.json`: `mcpServers.nvim = {"type": "stdio", "command": "nvim-pilot", "args": ["--connect", "auto"]}`
- `.codex/config.toml`: `[mcp_servers.nvim] command = "nvim-pilot"`, `args = ["--connect", "auto"]`

Only the PATH command is stored (no personal absolute paths or credentials).
Client project trust/approval is never written automatically; results include
a `pending_client_confirmation` note because static config cannot prove MCP
connectivity. `--no-mcp` omits configs and skills, keeps AGENTS/CLAUDE/rules and
native workflows intact, and can be completed later with default `init`.

## Template manifest contract

`manifest.json` includes `schema_version`, `id`, `description`, `min_nvim`,
`lua`, `entry_module`, `capabilities`, `requirements`, the file list
(`source`, `output`, `role`), `mcp_files`, `mcp_skill_dirs` and `rules`.
Templates live under `src/nvim_forge/templates/<id>/` and ship inside the
Python wheel.
