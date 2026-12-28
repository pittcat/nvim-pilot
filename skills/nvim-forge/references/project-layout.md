# Generated project layout

```text
project/
  AGENTS.md, CLAUDE.md        # same generated content; read before editing
  .agents/rules/*.md           # shared rules (architecture, lua-style, neovim-api, dependencies, testing, debugging, composition; library omits neovim-api)
  docs/architecture.md        # component/capability/contract/decision record (plain Markdown; Forge never parses it)
  <codex project skills dir>/<name>/  # upstream nvim-pilot skills (when MCP enabled)
  .claude/skills/<name>/       # same upstream skills for Claude Code (when MCP enabled)
  .mcp.json                    # Claude Code project stdio config (nvim-pilot --connect auto)
  .codex/config.toml           # Codex project stdio config ([mcp_servers.nvim])
  lua/<namespace>/...          # plugin/library implementation
  plugin/<namespace>.lua       # lightweight entry (not for library)
  tests/unit|integration|ui/   # mini.test suites; tests/smoke.lua; tests/minimal_init.lua
  tests/scenarios/*.md|*.json  # chaos.md + chaos.json (all); tui panel.md; agent stream.md
  scripts/test.lua             # native mini.test runner + JSON report
  scripts/dev.lua              # isolated dev launcher
  doc/<namespace>.txt          # Neovim help
  README.md                    # usage, native commands, dependencies, consumer install
  lux.toml, lux.lock           # Lux manifest/lockfile (commit lux.lock; .lux/ ignored)
```

- Rules are repository files referenced by relative paths from both
  `AGENTS.md` and `CLAUDE.md`; clients are not assumed to auto-discover rules.
- Every template renders `.agents/rules/composition.md` and
  `docs/architecture.md` and links them from `AGENTS.md`/`CLAUDE.md`.
  `.agents/rules/composition.md` explains multi-component boundaries, process
  ownership, explicit argv/no-shell rules, real-vs-stand-in verification and
  reruns using only native project commands. `docs/architecture.md` starts
  with the template default (marked as a starting reference example) and
  component/contract tables to fill in as capabilities are added. Link to that
  single record rather than duplicating tech choices across rule files.
- Repository root and plugin project root can differ: in a mixed repository
  with a sibling CLI/server directory, keep the plugin in its own subdirectory
  (`init --path <plugin-subdir>` after creating the empty directory) and never
  run `new` inside an existing repo to create a nested `.git` or overwrite
  outer root build/README files. If `init` preview at a mixed repo root would
  create inappropriate root files, render a reference project into a temporary
  directory and merge only selected files — never `.git`, MCP configs or
  client skill/trust directories. See `references/composition.md` §4.
- Every template's `.agents/rules/testing.md` and `.agents/rules/debugging.md`
  explain native tests, isolated reproduction and when to replay a project
  scenario. All six templates ship `tests/scenarios/chaos.md` and
  `tests/scenarios/chaos.json` (seven-layer criteria, assertion, collected
  case and evidence per applicable cell, or a basis for `not_applicable`);
  `tui` and `agent` also link `panel.md` / `stream.md` as their normal
  interactive scenarios. Interactive checks and MCP are optional; neither
  adds a package to `lux.toml` or plugin runtime code, and no optional tool is
  required for native workflows.
- Generated scenario files are Markdown for humans and agents, not native test
  discovery targets; `scripts/test.lua` only collects `test_*.lua` suites.
  They list preconditions, real inputs, expected visible results and failure
  criteria so they can be followed manually or driven by an authorized
  upstream skill.
- Older projects may contain a historical `.agents/rules/interactive-testing.md`
  or older scenario text. `new`/`init` never include the global `nvim-forge`
  skill and never overwrite differing user files; preview with
  `nvim-forge init --dry-run`, compare against a temporary fresh project and
  merge manually instead of expecting an automatic upgrade. Historical files
  outside the current rendered manifest are left in place for manual review.
- Project skills come from the installed `nvim-pilot` binary at generation/init
  time (never copied from a source checkout); re-running default `init`
  verifies/repairs completeness against nvim-pilot's own preview.
- After entering the project, prefer its `AGENTS.md`/`CLAUDE.md`, rules,
  README and native commands over this global skill. `nvim-forge` is a one-time
  generator/workflow shortcut; `nvim-forge init --dry-run` previews safe updates.