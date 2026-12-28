# Templates, capabilities and dependency matrix

`nvim-forge templates --json` lists every packaged template with its
`description`, `capabilities`, `requirements`, public `features`, `rules` and
generated file manifest. All templates share the same project-level contract:
`AGENTS.md` + `CLAUDE.md` (identical content pointing to `.agents/rules/`),
local project skills via `nvim-pilot` (`.agents/skills/`, `.claude/skills/`),
`.mcp.json` + `.codex/config.toml` (unless `--no-mcp`), native `lux.toml` /
`lux.lock`, `tests/minimal_init.lua`, `scripts/test.lua`, `scripts/dev.lua`,
`doc/<namespace>.txt`, and no project-level `nvim-forge` skill. Generated
projects also store their template and derived names in `.nvim-forge.json`;
`init` reuses that metadata, detects older projects safely, or accepts an
explicit `--template`.

## Shared template layer

- `src/nvim_forge/templates/_shared/files/`: `.gitignore`, `.luarc.json`,
  `stylua.toml`, `selene.toml` + `vim.yml` (Neovim `vim` global std and
  Neovim-idiomatic lint configuration compatible with modern selene),
  `.agents/rules/composition.md` (`rule_composition.md.j2`, listed in each
  manifest `rules` and linked from `AGENTS.md`/`CLAUDE.md`) and
  `docs/architecture.md` (`doc_architecture.md.j2`, plain Markdown component /
  contract / decision record never parsed by Forge),
  `tests/minimal_init.lua`, `scripts/test.lua`,
  `scripts/dev.lua`, `scripts/verify.lua`, `scripts/verify/managers.lua`,
  `rule_testing_common.md.j2`, `rule_debugging_common.md.j2` — referenced by
  every manifest via `shared/files/...` (`scaffolding/manifest.py` resolves
  shared sources; `scaffolding/render.py` loads all template sources from
  packaged resources).
- Shared Python layers reused by all templates: manifest loading/validation,
  Jinja2 `StrictUndefined` rendering with path/residue checks, LuaJIT syntax
  validation via Neovim, atomic `new`, transactional `init`, MCP config
  merging + nvim-pilot skills installation, isolated runtime environment, test
  runner/JSON report, check/fmt/docs workflows.

## Template matrix

Each template also renders `scripts/verify/feature.lua` with template-specific
first-use/config/feature/health assertions, and its README/help contain
lazy.nvim and vim-plug local/remote installation, configuration, expected
first operation, diagnosis, safe uninstall, native verification and a no-Forge
release checklist; `OWNER` and version/tag replacement are explicit.

| Template | Purpose | Entry / modules | min_nvim | Runtime deps | Test suites | Consumer install |
|---|---|---|---|---|---|---|
| `basic` | Plugin with `setup`, `:Command`, status API, `checkhealth` | `plugin/<ns>.lua`, `lua/<ns>/{init,config,health}.lua` | 0.10.0 | none | unit, integration, ui | Git/pack, rockspec |
| `library` | Pure Lua deterministic library (no `vim`), validation, errors | `lua/<ns>/init.lua` (no plugin entry) | 0.10.0 (tests) | none | unit + standalone pure-Lua spec (Lua 5.1/LuaJIT) | copy `lua/`, rockspec |
| `tui` | Interactive floating status panel via morph.nvim, keys/cleanup/screen | `plugin/<ns>.lua`, `lua/<ns>/{init,config,panel,health}.lua` | 0.12.0 | `morph-nvim` v0.2.4 (Git) | unit, integration, ui | **Git only** (pinned morph.nvim; lazy.nvim/vim-plug guides) |
| `agent` | Replaceable-transport streaming sessions, state machine, cancel/timeout, streaming UI, mock CLI | `plugin/<ns>.lua`, `lua/<ns>/{init,config,transport,session,ui,health}.lua`, `scripts/mock_agent_cli.lua` | 0.10.0 | none | unit, integration | Git/pack, rockspec |
| `rpc` | Local JSON-RPC 2.0 over stdio, strict Content-Length framing, timeout/cancel/shutdown | `plugin/<ns>.lua`, `lua/<ns>/{init,config,framing,client,health}.lua`, `scripts/mock_rpc_server.lua` | 0.10.0 | none | unit, integration | Git/pack, rockspec |
| `cli` | One-shot external command via async `vim.system` argv, replaceable JSON `{text}` parser, timeout/cancel, child cleanup | `plugin/<ns>.lua`, `lua/<ns>/{init,config,runner,health}.lua`, `scripts/mock_cli.lua` | 0.10.0 | none (target CLI is external) | unit, integration | Git/pack, rockspec |

Feature flags exposed via `templates --json` (`features` field):
`plugin_entry`, `command`, `healthcheck`, `pure_lua`, `tui`, `ui_framework`,
`streaming`, `streaming_ui`, `transports`, `jsonrpc`, `transport`,
`oneshot`, `process_cleanup`, `network_ports`, `runtime_dependencies`,
`consumer_install`, `luarocks_publishable`.

## Template-specific notes

### basic
- `setup(opts)` validation/merge/idempotency, `status()`, `show()`, lazy
  `require` in `:<Command>`, `checkhealth` module; UI test uses a scratch
  status buffer with real keypresses and a committed screen baseline.

### library
- Pure Lua 5.1/LuaJIT library: no `vim` references, no plugin entry, no
  command/window requirements. Deterministic `normalize_text`, `clamp`,
  `chunk` with strict type/option/NaN/array validation.
- Verified under plain Lua 5.1 (`lua tests/pure_lua_spec.lua`), LuaJIT via
  `nvim -l tests/pure_lua_spec.lua`, and Neovim mini.test.
- `lux.toml` contains `[build.modules]` and a placeholder `[source]` URL
  (`OWNER` must be replaced before publishing). After commit/tag,
  `lx generate-rockspec --lua-version 5.1 --version <v>` produces a
  `rockspec_format = "3.1"` file with package, source tag, modules and runtime
  dependencies only (no test deps).

### tui
- Uses `morph.nvim` as the preferred UI framework, pinned as a **runtime Git
  dependency** (`github:jrop/morph.nvim`, tag `v0.2.4`, MIT) in
  `[dependencies.morph-nvim]`. Lux 0.55.10 installs it into the project tree
  and records tag/integrity in `lux.lock`.
- **Distribution limit**: `morph.nvim` is not published on LuaRocks and Lux
  documents that Git dependencies cannot be published to luarocks.org. The
  template is therefore Git-only: README provides lazy.nvim (`tag = "v0.2.4"`)
  and vim.pack/pack declarations; consumers must install the same pinned tag.
  Generated rockspecs contain `morph-nvim==v0.2.4` and are not LuaRocks
  publishable. No vendoring and no nvelope/nvl are used.
- Panel: floating scratch window, buffer-local morph keymaps (`+`, `<CR>`,
  `-`, `r`, `q`), `WinClosed` autocmd cleanup, idempotent teardown; UI test
  uses committed 80x24 baseline (`ignore_attr=true`) with explicit update via
  `NVIM_FORGE_UPDATE_SCREENSHOTS=1`.

### agent
- Replaceable transport registry (`register_transport(name, factory)`):
  built-in `fixture` (in-process deterministic timer stream with
  `chunks`/`delay_ms`/`fail_at`/`fail_message`) and `cli` (local subprocess
  newline-delimited JSON protocol with included `scripts/mock_agent_cli.lua`).
- Session state machine `idle -> running -> streaming -> completed |
  cancelled | failed` with events (`state`, `message`, `chunk`, `done`,
  `error`, `cancelled`), subscribers, timeout, cancellation and strict cleanup
  (timers/pipes/process handles/subscribers).
- Streaming UI: floating scratch buffer showing state/prompt/response/last
  event, keys `q` close / `c` cancel, external close cleanup.
- No commercial Agent, account, model API key or network is required; external
  integrations are user-registered transports and are not claimed supported.

### rpc
- Local JSON-RPC 2.0 client over **stdio subprocess only** with strict
  `Content-Length` framing (8 KiB header limit, 1 MiB default frame limit,
  byte-accurate lengths, malformed frame/invalid JSON reporting without
  guessing boundaries).
- Request ids, concurrent callbacks, timeout, `$/cancelRequest`, late-response
  tracking, structured errors, `shutdown` + `exit` + process/handle cleanup,
  idempotent `close()`.
- No TCP/UDP listeners or network ports; this is **not** an MCP
  implementation despite using JSON-RPC 2.0; no MCP claims.

### cli
- Runs one-shot external tools that exit after small stdout output. Choose
  `agent` for streaming sessions and `rpc` for persistent JSON-RPC stdio
  servers. `--managed` is rejected for `cli` (managed development remains
  exclusive to `basic`).
- Default runs the bundled `scripts/mock_cli.lua` using the current Neovim
  binary (`vim.v.progpath`) in a separate process; the script path is derived
  from the installed module root, never read back from the source tree. Plain
  demo output is a single JSON object with string `text`.
- `setup` accepts `executable`, fixed prefix `args`, `timeout_ms`,
  `kill_grace_ms`, `parse(stdout, stderr)` and `present`/`false`. Query is
  appended as ONE argv item via `vim.system` (never shell-concatenated). When
  `executable` is missing, `status()` and the callback report `spawn_error`
  (`stage = "start"`) with no demo fallback.
- `status()` distinguishes `success`, `spawn_error`, `exit_error`,
  `invalid_output`, `timeout`, `cancelled`, plus `stage`, `exit_code`, `signal`,
  `has_stderr`, `cleanup_status` and a safe `error` summary (no query, argv or
  raw output). Plugin timer records timeout intent, so tool-returned exit code
  124 is `exit_error`, not `timeout`.
- Cancellation, timeout and teardown lock reason before SIGTERM and escalate to
  SIGKILL on the original handle after `kill_grace_ms`. `teardown()` is
  idempotent and runs on reconfigure and `VimLeavePre`; stale callbacks cannot
  overwrite newer results. `:checkhealth` only resolves executable path and
  never runs the target program. Legacy detection uses `scripts/mock_cli.lua`
  as marker (ordinary `cli.lua` alone is not a marker).

## Interactive testing guidance

Forge generates project loading, development, testing and acceptance knowledge;
it does not duplicate general debugging or terminal automation instructions.
Every template generates `.agents/rules/testing.md`,
`.agents/rules/debugging.md` and `.agents/rules/composition.md`, and both
`AGENTS.md` and `CLAUDE.md` link to those local rules. All six templates generate
`tests/scenarios/chaos.md` and `tests/scenarios/chaos.json` with seven-layer
criteria (`UI`, `交互`, `状态`, `协议`, `生命周期`, `资源`, `环境`), scenario
IDs, assertions, collected native case names, evidence and explicit basis for
`not_applicable` cells. `tui` also generates `tests/scenarios/panel.md` and
`agent` generates `tests/scenarios/stream.md` as normal interactive scenarios.
Each scenario is written for people and agents directly: preconditions, real
inputs (keys), expected normal/fault/insufficient-evidence results, failure
criteria and exit/cleanup conditions. It does not contain terminal-tool
commands, session handles or screenshot pipelines. Local stand-ins carry only
predefined local test modes (fault switches stay in test assets, not production
code), and CI runs fixed native cases only.

| Template | Interactive trigger | Normal scenario | Chaos criteria |
|---|---|---|---|
| `basic` | Command output, notifications, key handling, floating windows, screen layout | baseline in chaos criteria | `tests/scenarios/chaos.md` + `chaos.json` |
| `library` | Neovim consumer-side UI/input or rendering only (pure Lua stays native) | pure Lua spec baseline | `tests/scenarios/chaos.md` + `chaos.json` |
| `tui` | Panel keys, focus, resize, rendering and close/reopen | `tests/scenarios/panel.md` | `tests/scenarios/chaos.md` + `chaos.json` |
| `agent` | Streaming UI state, rendering and cancel key | `tests/scenarios/stream.md` | `tests/scenarios/chaos.md` + `chaos.json` |
| `rpc` | User-visible command, status message, window or screen output | framing/stdio baseline | `tests/scenarios/chaos.md` + `chaos.json` |
| `cli` | User-visible command or notification text | demo query baseline | `tests/scenarios/chaos.md` + `chaos.json` |

Generic debugging, interactive operation, authorization flow and cleanup are
owned by the installed upstream nvim-pilot skills
(`nvim-plugin-dev` for isolated plugin reproduction, `nvim-pilot` for
connection, `nvim-debug` for read-only diagnosis); Forge only keeps the task
entry points, project constraints and explicit authorization prerequisites.
The known skill names and purposes for routing live in the bundled skill's
`references/mcp-integration.md`, and templates only mention the upstream
skills relevant to their debugging entry. Known core entries are
`nvim-pilot`, `nvim-plugin-dev` and `nvim-debug`; the other known entries are
optional recommendations. Missing optional entries warn without blocking
creation, while missing core entries stop default `new`/`init` before writing
and point at `--no-mcp`. Upstream additions, optional removals and reference
reordering do not require Forge changes.

No optional terminal automation tool or MCP is required: generated projects
never add optional tools to `lux.toml` or runtime dependencies, native
`scripts/test.lua` suites and smoke checks remain mandatory, and scenario steps
can be performed manually in a real terminal. `tests/scenarios/*.md` are
human/agent documentation outside `scripts/test.lua` discovery. Installation
completeness is checked from nvim-pilot's `skills list` entries and its
`skills install --dry-run` managed file list (inside the target directory, no
symlink or traversal escape), not from Markdown text or a pinned file count.

Older projects may contain a historical `.agents/rules/interactive-testing.md`,
older scenario text or differing entries/rules. `init` preserves user content:
historical files outside the current rendered manifest are left untouched,
while differing current engineering files such as a customized scenario appear
in the migration differences. Preview with `--dry-run`, compare against a
temporary new project and merge manually; there is no automatic overwrite,
automatic deletion or automatic upgrade path.

## Dependency matrix

| Dependency | Source | Version requirement | License | Scope | C extension? | Offline feasibility | Consumer install |
|---|---|---|---|---|---|---|---|
| `mini-nvim` | GitHub `echasnovski/mini.nvim` (Git) | pinned `v0.18.0` in every template `[test_dependencies]` | MIT | test/dev only (never shipped in runtime rockspec) | No (pure Lua) | Network needed for first `lx sync` to fetch the pinned tag; afterwards `.lux/5.1/test_dependencies/5.1/<hash>-mini-nvim@v0.18.0-1/src` is project-local and loaded by `tests/minimal_init.lua`; no network needed to run tests | Not a consumer dependency |
| `morph-nvim` (tui only) | GitHub `jrop/morph.nvim` (Git) | pinned `v0.2.4` in `[dependencies.morph-nvim]` | MIT | runtime (tui template only) | No (pure Lua; vendors pure-Lua helpers `img.nvim` etc. inside its `src/morph/vendor`) | First `lx sync` requires network; afterwards loaded from project `.lux/5.1/<hash>-morph-nvim@v0.2.4-1/src`; no network at runtime | Git only: install `jrop/morph.nvim` at `v0.2.4` alongside plugin (lazy.nvim `tag = "v0.2.4"`, vim.pack/pack dir); not on LuaRocks |
| Neovim | local/system or CI install | `>= 0.10.0` basic/library/agent/rpc/cli, `>= 0.12.0` tui | Apache-2.0 (Neovim) | runtime host | N/A (LuaJIT 2.1 / Lua 5.1 ABI) | Required on dev/consumer machines; no Python/uv/Forge needed | Install Neovim |
| Lux (`lx`) | GitHub `lumen-oss/lux` release | tested `0.55.10` | LGPL-3.0+ | developer dependency sync / rockspec generation | Rust binary | Needed for `lx sync`; after sync native tests run with Neovim only | Not a consumer dependency |
| Lua 5.1 interpreter | system `lua` (optional) | Lua 5.1 (or LuaJIT) | MIT (Lua) | standalone pure-Lua spec for `library` | No | Optional; LuaJIT via `nvim -l` also verified | Not required |

No template uses native Lua C extensions by default. Native C modules in
third-party rocks would require Lua 5.1/LuaJIT ABI matching and cross-platform
verification, and are not claimed.

## Test and verification matrix

| Template | Unit / API | Integration | UI / screen | Native workflow | Consumer verification |
|---|---|---|---|---|---|
| `basic` | config/setup/status/health + smoke | command lazy require, health buffer | 80x24 status buffer, keys, committed baseline | `lx sync`, smoke, unit/integration/ui, dev, docs, stylua | Git/pack runtimepath (Phase 03/07) + rockspec (Phase 07); manager verify: command notification includes project name/custom prefix |
| `library` | mini.test unit + pure Lua 5.1 + LuaJIT spec | Neovim require (no plugin entry) | N/A (no window/command requirements) | `lua` pure spec, `nvim -l` pure spec, smoke, unit, docs, stylua | copy `lua/` pure Lua 5.1 + Neovim require; rockspec generated & syntax-checked; manager verify: `require` + `clamp` boundaries, no command |
| `tui` | config validation | open window/extmarks/keymaps/keys/state/close/external WinClosed/repeat cleanup | screen text + key change + `q` close + committed baseline | `lx sync`, smoke, unit/integration/ui, dev, docs, stylua | Git pack/start with pinned `morph.nvim` copied from installed tree; panel renders & cleans; manager verify: open/+/−/q, window+buffer cleanup (`--morph-path` offline) |
| `agent` | config + state machine/events/cancel/failure/timeout/repeat cleanup | child Neovim streaming UI, `c`/`q`, WinClosed, repeat cleanup, real mock CLI stream/fail/cancel | buffer state/response/error/cancel updates | `lx sync`, smoke, unit/integration, dev, docs, stylua | Git pack/start fixture session completes; no Forge/.lux; manager verify: terminal completed response, close leaves no active task; interruption fails |
| `rpc` | strict framing + client state machine (fake transport) | real stdio mock server roundtrip, concurrent ids, malformed frame, timeout, cancel, shutdown/exit | N/A | `lx sync`, smoke, unit/integration, dev, docs, stylua | Git pack/start framing + real stdio echo/shutdown with copied mock server; manager verify: status + echo response + client/server exit; server timeout fails |
| `cli` | runner/config with fake `vim.system` and real timers: argv, busy, 124 vs timeout, invalid output, stale callback, kill failure | real Neovim child processes, AE1/AE2/AE3, SIGTERM-ignore SIGKILL escalation, OS pid exit checks | N/A | smoke (no `lx` needed), `lx sync`, unit/integration, check, stylua | pack/install copy roundtrip from unrelated cwd + missing installed demo script failure; KTD5 real `git rev-parse --show-toplevel` via custom text parser; manager verify: roundtrip + health, missing demo script fails |

MacOS/Windows execution and minimum/stable Neovim matrix are verified in Phase
07 CI; anything not executed is reported as unverified.


## Manager verification matrix (generated projects)

Each template is verified through both lazy.nvim and vim-plug in isolated
Neovim processes for `--source local` and `--source git` (plus explicit HTTPS
`remote` with a trusted repository/commit). Feature assertions per matrix row:

| Template | First operation | Success evidence | Negative case covered |
|---|---|---|---|
| `basic` | run generated status command | notification has project name + custom prefix | proxy command exists but module entry is broken |
| `tui` | open panel, press keys, close | count changes, window/buffer cleanup, pinned morph.nvim | missing pinned morph.nvim |
| `agent` | open streaming UI | deterministic local response reaches `completed`, close leaves no active task | simulated transport interruption |
| `rpc` | view status and local request | echo matches request, client and subprocess exit | server timeout (`-32001`) |
| `cli` | run bundled demo CLI command | stdout JSON `text` echoed verbatim, plugin state `success` | tampered demo script fails `first_use`; installed copy missing `scripts/mock_cli.lua` fails without source readback |
| `library` | `require` then `clamp` | clamped boundary/interior values, no plugin command | module shadowed by same-name file |

`scripts/verify/feature.lua` is the assertion source; authors update it with
behavior changes. README install snippets are replayed by tests to prevent guide
and script drift. Release evidence requires both managers on the same Git
candidate commit with all required stages/cleanup passed and is gated by
`scripts/verify.lua --gate --report ... --expected-commit ...`.
