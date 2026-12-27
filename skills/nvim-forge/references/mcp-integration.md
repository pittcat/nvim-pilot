# Project MCP integration and upstream skill routing

## What `new`/`init` create (when MCP enabled, the default)

- `.mcp.json` (Claude Code project scope):
  `mcpServers.nvim = {type:"stdio", command:"nvim-pilot", args:["--connect","auto"]}`.
- `.codex/config.toml` (Codex project config):
  `[mcp_servers.nvim] command = "nvim-pilot"`, `args = ["--connect", "auto"]`.
- Project skills installed by the real executable into the Codex and Claude Code project skill directories (for example `.agents` / `.claude` skills directories) and
  `.claude/skills` using `nvim-pilot skills install --dir ...`. Both trees are
  verified against nvim-pilot's own install preview and are identical for the
  managed files; no `nvim-forge` skill is added to projects.
- Precheck requires compatible `nvim-pilot >= 0.8.0` with a usable `skills`
  subcommand and the core skills below. A missing core skill fails default
  generation before any write and names the missing entries plus the
  `--no-mcp` entry point. A missing optional skill only warns that the related
  task entry is unavailable; creation still succeeds. `--no-mcp` keeps the
  project rules and native workflow and omits MCP configs/skills; later default
  `init` adds them.
- `init` merges configs preserving other servers/comments, preserves
  third-party skills, refuses same-name different content or unparseable
  configs with a conflict list and no writes, and rolls back only files added
  by that install on failure.

## Known nvim-pilot skills and task routing

Forge keeps the names and purposes below for task routing. The set comes from
nvim-pilot's `skills list`; a new upstream skill is installed normally without
requiring a Forge code change first. Core entries cover the default workflow;
optional entries are task-specific recommendations. If an optional entry is
not provided by the installed nvim-pilot, warn and continue; do not describe it
as installed.

| Skill | Role | Purpose |
|---|---|---|
| `nvim-pilot` | core | Connect to verified Neovim instances, list tools and manage authorized interaction |
| `nvim-plugin-dev` | core | Reproduce and verify a plugin fix in an isolated instance |
| `nvim-debug` | core | Diagnose editor behavior, commands, keymaps and plugin state read-only |
| `nvim-chaos-test` | optional | Explore plugin behavior with bounded chaos variants and convert failures to native regressions |
| `nvim-context` | optional | Show live cursor, selection, unsaved content and marked locations |
| `nvim-theme-dev` | optional | Inspect theme colors/highlights and check contrast in a sandbox |
| `nvim-config-fix` | optional | Diagnose configuration read-only and suggest a sandbox-verified diff |
| `nvim-lsp-debug` | optional | Explain LSP attachment, diagnostics and formatter state |
| `nvim-performance` | optional | Measure startup, callback and Lua cost and narrow plugin conflicts |
| `generate-safe-nvim-lua` | optional | Generate conservative template-first Lua for execution probes |
| `rewrite-unsafe-nvim-lua` | optional | Rewrite unsafe or deprecated Neovim Lua into safe templates |

Use the task entry point instead of copying upstream tool instructions into a
project: connect with `nvim-pilot`, reproduce plugin fixes with
`nvim-plugin-dev`, diagnose behavior with `nvim-debug`, and use the optional
entry that matches the request (for example `nvim-performance` for timing).

## Client trust vs static checks

Distinguish: (1) config files exist/parse, (2) client trusted project and
loaded skills, (3) server connected, (4) MCP tool call succeeds. Forge doctor
and static checks prove only (1); trust/approval and real tool calls must be
verified inside each client. `skills list` proves only which entries the
installed binary can offer; it does not prove they are installed. Installation
completeness is checked from the managed file list reported by
`nvim-pilot skills install --dry-run` (validated to stay inside the target
directory, with no traversal or symlink escapes), then confirmed by a post-
install preview and matching file contents in both copies. Forge never infers
resource paths from Markdown text and does not pin an upstream file count.
Offline static checks only report visible skill entries and explicitly state
their limits.

## Authorized plugin reproduction

1. Read the project's `AGENTS.md` / `CLAUDE.md`, `.agents/rules/testing.md` and
   `.agents/rules/debugging.md`, and locate the applicable
   `tests/scenarios/*.md` scenario when one exists (all templates:
   `tests/scenarios/chaos.md` with `chaos.json`; `tui` also
   `tests/scenarios/panel.md`, `agent` also `tests/scenarios/stream.md`).
2. If `.mcp.json` / `.codex/config.toml` and the upstream skills are present
   and the client has authorized the project and tool calls, use the installed
   `nvim-plugin-dev` skill for isolated reproduction and `nvim-debug` for
   read-only diagnosis of an authorized working instance. Those skills own
   authorization, request shapes, trust digests, sandbox lifecycle, cleanup
   and result formats; follow their installed instructions and never invent
   request syntax or bypass confirmation.
3. If MCP is not configured, the client is not authorized, the connection is
   unavailable, or an upstream skill is missing, follow the native rules and
   replay the project scenario manually with real keys in a fresh isolated
   development instance (`nvim -l scripts/dev.lua`). Do not require installing
   an optional tool or changing client configuration to complete the native
   work. Report interactive or automation evidence separately and mark
   anything not observed as unverified.
4. Keep the project-locked `mini.nvim` v0.18.0 test suite bytes unchanged when
   exposing dependencies to any sandbox that expects Neovim runtime layout
   (`lua/...`): Lux installs dependencies under `.lux/5.1/.../src/`. A failed
   or incomplete automation run never replaces native test results.

## Native fallback and `--no-mcp`

MCP is optional. A project created with `--no-mcp` (or a client that has not
authorized the project) is complete without MCP: native `scripts/test.lua`,
`nvim-forge test`, `check`, `docs`, `build` and `publish --dry-run` work
independently, and no global skill is required. Missing or failing MCP must not
block diagnosis, testing, building or local release; record MCP verification
as not performed in the report.

Current client versions checked in Phase 06 (Codex CLI 0.177.4, Claude Code
2.1.351) are recorded in `docs/compatibility/nvim-pilot.md`; static/protocol
checks are not claimed as full client integration.
