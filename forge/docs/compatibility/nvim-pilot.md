# nvim-pilot compatibility notes

Verified on 2026-12-23 against the actual `nvim-pilot` binary
**0.8.0-rc.1** (`sha:"1442a7b50cafbdbaa0bb31f07238ffdfba1756a8"`).
`nvim-pilot` (https://github.com/pittcat/nvim-pilot) supersedes the earlier
`nvim-mcp` project; it provides no compatibility aliases for the old name, so
Forge generates `nvim-pilot` commands and configs only.

Runtime dependency is only the executable. Forge never imports or references a
source checkout at runtime; a sibling `nvim-pilot` checkout was consulted only
as documentation to compare behavior.

## Verified CLI behavior

### `nvim-pilot skills list`
- Exit code 0.
- Tab-separated `<name>\t<description>` lines. Ten bundled skills:

| Skill | Purpose (from binary) |
|---|---|
| `nvim-pilot` | connect to verified Neovim instances, read/subscribe resources, configure opt-in edit hooks |
| `nvim-context` | live cursor/selection/unsaved context, locations without stealing focus, review marks |
| `nvim-debug` | diagnose editor behavior, Quickfix lists, review findings and marks |
| `nvim-plugin-dev` | reproduce and verify a plugin fix in an isolated instance |
| `nvim-theme-dev` | theme colors/highlights, persistent visual sandbox, contrast checks |
| `nvim-config-fix` | read-only config diagnosis and sandbox diff suggestion |
| `nvim-lsp-debug` | LSP attachment, jump, diagnostics, formatter state, review publication |
| `nvim-performance` | startup/callback/Lua cost, plugin conflict narrowing |
| `generate-safe-nvim-lua` | conservative template-first Lua for `exec_lua` |
| `rewrite-unsafe-nvim-lua` | rewrite unsafe/deprecated Neovim Lua into safe templates |

### `nvim-pilot skills install --dir DIR [--dry-run] [--force] [NAME...]`
- `--dir` accepts paths with spaces and Unicode (verified with a directory name
  containing spaces and CJK characters).
- `--dry-run` prints `create <path>` lines, a `summary:` line and
  `dry run: no files written`, and writes **nothing** (verified the target
  directory does not exist afterwards).
- Omitting `NAME` installs every file bundled with the installed nvim-pilot
  version: the 10 skills' `SKILL.md` files plus their referenced
  `references/*.md`, `templates/*.lua`, and helper files. The 0.8.0-rc.1 binary
  emits 64 files; the exact count is owned by nvim-pilot and is not pinned by
  Forge.
- Shared references are expanded into each skill (e.g. `connection-safety.md`
  under `nvim-pilot`, `nvim-context`, `nvim-debug`, `nvim-plugin-dev` has
  identical content). The binary's expanded output differs from the sibling
  repository's `skills/shared` layout, so Forge must install via the binary,
  never by copying sibling files.
- Re-running install on an untouched directory is idempotent: exit 0 and
  `result: 0 created, 0 replaced, 64 skipped`.
- Conflicting content in a same-named file: exit code **1**, prints `conflict`
  lines and `summary: ... 1 conflict`, blocks the whole batch
  (`Error: conflicting files under ...; pass --force ...`). Files with
  identical content are skipped; unrelated extra files are untouched.
- `--force` replaces only same-named regular files of the selected skills and
  preserves extra files.
- Installation failure/missing executable returns exit 127 from Forge's runner
  with a structured `missing_executable` diagnostic.

## Client project configuration

Current client CLIs on the verification machine: `codex-cli 0.177.4`,
`Claude Code 2.1.351`. Official docs checked on 2026-12-17:
- Claude Code project scope uses `.mcp.json` with `mcpServers.<name>` object
  containing `type: "stdio"`, `command`, `args`, optional `env`. Project
  servers require user approval/trust in the client.
- Codex project config uses `.codex/config.toml` with
  `[mcp_servers.<name>]`, `command`, `args` (verified against
  developers.openai.com/codex config reference) and is subject to project trust.

`nvim-pilot` migration docs recommend stdio registration with the new command:

```json
{
  "mcpServers": {
    "nvim": {
      "type": "stdio",
      "command": "nvim-pilot",
      "args": ["--connect", "auto"]
    }
  }
}
```

```toml
[mcp_servers.nvim]
command = "nvim-pilot"
args = ["--connect", "auto"]
```

Forge writes only the PATH-relative command `nvim-pilot` (never personal
absolute paths or credentials). Skills are installed into `.agents/skills`
(Codex) and `.claude/skills` (Claude Code) so each project carries its own copy.

**Limits of static checks**: existence/parseability of config files and skill
file completeness do not prove the client trusted the project, loaded the
skills, connected the MCP server, or can call tools. Client authorization and
tool availability are verified separately; static checks report `trust` as an
explicit unverified item.

## Skill routing and installation checks (2026-12-23)

Forge splits skill responsibilities that `EXPECTED_SKILLS` previously mixed:

- **Task routing catalog.** Known names and purposes live in
  `src/nvim_forge/adapters/nvim_pilot.py` (`KNOWN_SKILLS`, `CORE_SKILLS`,
  `OPTIONAL_SKILLS`) and in the bundled skill's
  `references/mcp-integration.md`. Core entries for the default workflow are
  `nvim-pilot` (connect), `nvim-plugin-dev` (isolated plugin reproduction) and
  `nvim-debug` (read-only diagnosis). The remaining seven known entries are
  optional recommendations. Upstream may add new skills (installed normally
  without a Forge route change), remove optional entries (warning only) or
  change descriptions/reorder reference files without blocking generation.
- **Prechecks use `skills list` once.** The same listing result decides
  command availability, core entries and optional entries. Missing core
  entries block default `new`/`init` before writes and report the exact names
  plus the `--no-mcp` entry. Missing optional entries add a warning naming the
  unavailable task entry and continue. `--no-mcp` does not invoke nvim-pilot.
  `skills list` only proves which entries are installable, not that they are
  installed.
- **Installation checks use `skills install --dry-run`.** The preview's
  managed file paths are authoritative. Forge validates each path stays inside
  the target directory, rejects traversal and symbolic-link escapes, requires a
  usable preview (an empty or unparseable preview is an error, never an empty
  complete plan), performs the install, then re-runs the preview and verifies
  the managed files exist and match across `.agents/skills` and
  `.claude/skills`. Every listed skill entry must appear in the installed
  managed files. Forge no longer infers resource paths from `SKILL.md` text or
  pins a total file count.
- **Failure and conflict semantics stay strict.** Install failure, incomplete
  preview after install, listed-but-not-installed entries, missing managed
  files or differing copies never report success. Offline static inspection
  only lists visible skill entries and states its limitations. Same-name
  conflicts on an existing project stop `init` before writing and preserve the
  original file; a new project installs the current upstream content normally.
- **Transaction scope.** `init` rollback only records files from the validated
  managed preview that were newly created by this run. Existing files,
  concurrent edits, unrelated third-party skill directories and pre-existing
  directories are preserved.

## doctor reporting split

`nvim-forge doctor` reports these sections separately:
1. `native_tools` (`nvim`, `lx`, conditional `git`)
2. `optional_tools` (`stylua`, `selene`, `lua-language-server`, `emmylua_ls`)
3. `nvim_pilot` (`available`, `version`, `compatible`, `skills_subcommand`,
   discovered skill entries, missing core/optional skill names)
4. `project` (`client_configs` for Claude Code/Codex, `skills` completeness for
   `.agents/skills` and `.claude/skills`, and the trust caveat)

Plain native diagnostics succeed without nvim-pilot (warning only). Optional
tool or optional-skill gaps keep warning severity; a missing optional skill
does not mark the whole `skills` subcommand unavailable. Default
`new`/`init` precheck nvim-pilot and support explicit `--no-mcp`.

## nvim-pilot 0.8 behavior relevant to generated projects

- `nvim-pilot` 0.8.0 verifies `lua/mini/test.lua` against a finite trusted
  upstream-source map that includes both the project-locked mini.nvim v0.18.0
  file and the older upstream commit
  `40384662369322a4f7dfa9323f91e8b0b17b33f0`. Generated project rules therefore
  use the project-locked v0.18.0 file directly as the suite that counts.
- MCP tools keep the same names and parameter shapes (`debug_sandbox`,
  `debug_run_tests`, `debug_reproduce_issue`, `debug_get_environment`, ...),
  including newline-delimited JSON-RPC 2.0 over stdio and `structuredContent`
  envelopes for newer tools. Existing plan/create trust digest and
  `confirmation_required` semantics remain in place.
- `debug_sandbox` supports `action: "list_orphans"` (read-only) and explicit,
  user-confirmed orphan cleanup bound to the current session/digest in
  addition to `list` / `destroy`.
- The nine historical functional skills keep their names; the main skill is now
  `nvim-pilot`, and `nvim-theme-dev` is bundled as the tenth skill.

## Historical nvim-mcp 0.7.2 verification (2026-12-17)

The earlier nvim-mcp binary (`0.7.2`,
`sha:"54b3df0fa360e2136af2084729ce6b6ede120f66"`) was verified with the same
stdio client driver and a real tui project:
- `initialize` (`protocolVersion: "2024-11-05"`, `clientInfo`),
  `notifications/initialized`, `tools/list` (13 tools including
  `debug_sandbox`, `debug_run_tests`, `debug_reproduce_issue`,
  `debug_get_environment`); no model/API key used.
- `debug_sandbox` `action:"plan"` returns `entry`, `risks`,
  `requires_confirmation`, `trust_digest`, `plugin_source`,
  `isolation_not_guaranteed`, `network_allowed`, `plugins`. `create` without
  `confirm_trusted` or with a wrong digest returns JSON-RPC error
  `data.error_type = "confirmation_required"` and creates nothing; `create`
  with the exact digest returns `experiment_id`, `pid`, `private_root`,
  `ttl_ms`, `status:"ready"`.
- `plugin_dirs` use normal Neovim runtime layout (`lua/...`); Lux installs
  dependencies under `.lux/5.1/.../src`, so tests/guidance prepare local
  dependency dirs with `lua/`.
- On 0.7.2, `debug_run_tests` `runner:"mini"` accepted only the control
  upstream `lua/mini/test.lua` (`40384662369322a4f7dfa9323f91e8b0b17b33f0`) and
  rejected the project-locked v0.18.0 file with `runner_invalid`; nvim-pilot
  0.8 accepts both. Without any mini plugin dir the call fails with
  `runner_missing`.
- Broken key handler (`-` incrementing instead of decrementing) baseline:
  `complete:true`, `status:"failed"`, `counts:{pass:6, fail:1, total:7}`,
  `failure_names` populated, `exit_code != 0`, `timed_out:false`. Fixed source
  in a fresh experiment: `status:"passed"`, `complete:true`,
  `counts:{pass:7, fail:0, skip:0}`, `exit_code:0`, `parsed:true`.
- `debug_sandbox` `action:"run"` with steps verified failed-key assertion
  (`actual:2`, `expected:0`), wait timeout (`status:"timeout"`,
  `verdict:"invalid"`), fixed-source replay (`verdict:"pass"`), and
  `destroy` returning `cleanup.process_reaped:true`,
  `cleanup.directory_removed:true` with `action:"list"` empty afterwards. A
  separate working Neovim instance was unchanged throughout.
- Client discovery (Claude Code 2.1.351 reported the project `.mcp.json` server
  as pending approval; Codex CLI 0.177.4 requires project trust before loading
  `.codex/config.toml`) remains **client-unverified for actual MCP tool
  calls**; only config discovery and static structure were observed. User
  global configs were not modified.

### Agent E2E findings from the nvim-mcp 0.7.2 era (superseded where noted)

The black-box E2E run (`reports/AGENT_E2E_REPORT.md`) recorded:
- **Two mini sources (KTD1).** Superseded for nvim-pilot 0.8, which trusts both
  the project-locked v0.18.0 file and the older upstream commit. Generated
  rules still require recording an exact `runner_invalid` error and falling
  back to native tests rather than swapping in another `mini.test` source.
- **TTL/input consistency.** Unchanged: use one frozen input set for `plan` and
  `create`; a `confirmation_required` response requires showing the new
  plan/digest to the user and re-confirming, never a blind retry.
- **Restart residue.** On 0.7.2, `destroy` could return `unknown experiment`
  and `list` could be empty while `private_root` remained. Keep saving
  session/experiment/PID/private path/time outside the sandbox, destroy in the
  same session on every exit, verify `cleanup.process_reaped`,
  `cleanup.directory_removed` and `list`, and after a restart reconcile
  recorded process identity and directory ownership before user-confirmed
  cleanup. nvim-pilot 0.8 adds `list_orphans`/user-confirmed orphan cleanup;
  verify them before relying on them for a specific binary.
