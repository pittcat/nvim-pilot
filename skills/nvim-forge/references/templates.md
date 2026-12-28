# Template selection

Run `nvim-forge templates --json` for the live manifest (features,
requirements, capabilities, generated files).

| ID | Use when | Native tests | Runtime deps / distribution |
|---|---|---|---|
| `basic` | Standard Neovim plugin: `setup`, one command, status, checkhealth | unit/integration/ui mini.test + smoke | none; Git/pack, rockspec |
| `library` | Pure Lua deterministic library, usable outside Neovim without `vim` | mini.test unit + standalone Lua 5.1/LuaJIT spec + smoke | none; copy `lua/`, rockspec |
| `tui` | Interactive floating panel with keys/screen tests | unit/integration/ui + smoke | pinned Git `morph-nvim` v0.2.4; **Git-only**, not LuaRocks publishable |
| `agent` | Streaming agent session, replaceable transport, local fixture/mock CLI, streaming UI | unit/integration + smoke | none; Git/pack, rockspec |
| `rpc` | Local JSON-RPC 2.0 over stdio with strict framing/timeout/cancel/shutdown | unit/integration + smoke | none; Git/pack, rockspec |
| `cli` | One-shot external CLI invocation with async `vim.system` argv, replaceable result adapter, timeout/cancel and child cleanup | unit/integration + smoke (smoke needs no `lx sync`) | none (external target tool is user-configured); Git/pack, rockspec |

Selection rule: use `cli` when the external program runs once and exits, `agent`
for streaming sessions/events, and `rpc` for long-lived JSON-RPC stdio servers.
`cli` rejects `--managed` (only `basic` has managed variant support), records
template `cli` in `.nvim-forge.json`, and uses `scripts/mock_cli.lua` (not
`lua/<ns>/cli.lua`) as its legacy detection marker. To wire your own tool,
adapt `parse`, run diagnostics and check `checkhealth`, see the
`One-shot CLI template` section of `references/cli.md`.

## Templates are starting points, not single-capability ceilings

One project uses one base template recorded in `.nvim-forge.json`; adding a
CLI, panel, RPC client, pure computation core or session backend later is a
Skill-orchestrated adaptation, never a second template `init` into the same
path. Read `references/composition.md` for decision intake, component
contracts and worked combinations.

Key rules when choosing a starting point for a composite request:
- Preserve an explicit compatible template or existing `.nvim-forge.json`
  template metadata first. Otherwise choose by the plugin's **primary
  behavior** and the template that preserves the most confirmed conventions
  with the fewest unrelated dependencies — not by whether a repo happens to
  contain a CLI. If none fits the plugin's main behavior, `basic` plus focused
  modules is a valid start. Pure libraries stay `library` and independent.
- Ask about a language, core boundary, protocol/framing or delivery mode only
  when missing or conflicting and it changes the files/tests built now.
  Candidate languages in a plan are not commitments; future distribution
  channels do not block a local prototype.
- Preserve each template's limits after adaptation: `tui` keeps pinned Git
  `morph-nvim` and Git-only distribution unless morph.nvim is explicitly
  excluded (then remove dependency and panel implementation before sync/test);
  `rpc` framing applies only to JSON-RPC Content-Length services; pure Lua
  promises break if native extensions or `vim` enter the pure module and must
  be updated across `lux.toml`, docs, build and tests; `--managed` is
  `basic`-only and metadata template IDs are never rewritten for capabilities.
- Generated projects include `.agents/rules/composition.md` and
  `docs/architecture.md` and link them from `AGENTS.md`/`CLAUDE.md`. They are
  self-contained without the global `nvim-forge` skill.

Only `basic` provides `--managed` (`managed` in `manifest.json` `variants`). It
adds `nvim-pilot.toml`, an example target entry `lua/<ns>/managed.lua` and
`docs/managed-development.md` to drive **Cockpit** embedded hot reload via the
`cockpit` MCP `iterate` action or `nvim-pilot dev --managed`. Adapt
`setup`/`snapshot()` (plain-data table) to real plugin state rather than
keeping the demo fields. See `skills/nvim-forge/SKILL.md` "Managed development
variant (embedded Cockpit)" and the generated `docs/managed-development.md`.

All templates share `AGENTS.md`/`CLAUDE.md`, `.agents/rules/`, native
`lux.toml`/`lux.lock`, `tests/minimal_init.lua`, `scripts/test.lua`,
`scripts/dev.lua`, docs and default MCP configs/project skills (unless
`--no-mcp`). Every template also ships `tests/scenarios/chaos.md` and
`tests/scenarios/chaos.json` (seven-layer criteria, local stand-ins and
collected offline cases); `tui` adds `tests/scenarios/panel.md` and `agent`
adds `tests/scenarios/stream.md` as their normal interactive scenarios. Features such as `plugin_entry`, `pure_lua`, `tui`, `streaming`,
`jsonrpc`, `oneshot`, `process_cleanup`, `runtime_dependencies`, `consumer_install` and
`luarocks_publishable` are queryable in JSON.

## Release conventions shared by all templates

- `doc/tags` is generated, not shipped initially: after editing help run
  `nvim-forge docs`, review and commit `doc/tags` with the help change, then
  run `nvim-forge docs --check` (read-only; reports `helptags_missing` or
  `helptags_outdated` on a clean checkout until then).
- `nvim-forge build` generates a root `<package>-<version>-1.rockspec` during
  validation: absent becomes present on success, custom content is preserved
  byte-for-byte, failures leave no new residue and symlinks are refused.
  Delivery builds happen in an isolated copy, record pre-build file state and
  collect artifacts only from `dist/`; root generated files are not committed
  by default and `*.rockspec` must never be batch-deleted or globally ignored.
- Build success, install verification and publish eligibility are distinct:
  `--verify-install` runs for LuaRocks-capable templates; `tui` is Git-only
  (`morph-nvim` v0.2.4) and reports `verify_install: skipped`
  (`verify_install_skipped`, `luarocks_publishable: false`), with
  `publish --dry-run` showing `luarocks: blocked` (`publish_restricted` when
  explicitly requested). The `OWNER` placeholder warning
  (`source_owner_placeholder`) is separate and replacing it does not lift the
  Git-only restriction.

Native (Rust/C) templates are not part of this MVP.
