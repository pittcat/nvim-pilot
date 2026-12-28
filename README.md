# Nvim Pilot

[![codecov](https://codecov.io/gh/pittcat/nvim-pilot/graph/badge.svg)](https://codecov.io/gh/pittcat/nvim-pilot)
![GitHub Actions Workflow Status](https://img.shields.io/github/actions/workflow/status/pittcat/nvim-pilot/CI.yaml)

Nvim Pilot is an independent project maintained at
[pittcat/nvim-pilot](https://github.com/pittcat/nvim-pilot) that ships the
Neovim plugin, MCP server, CLI and bundled agent skills under one identity:
`nvim-pilot`. It originated from `linw1995/nvim-mcp` and is now developed with
its own Git history (see
[Acknowledgements and licence](#acknowledgements-and-licence)). It provides
seamless integration with Neovim instances, enabling AI assistants to interact
with the editor through connections and access buffer and connection
information via structured resources. Both stdio and HTTP server transport
modes are supported.

> **First release:** this tree is prepared for `0.8.0-rc.1` and `0.8.0`.
> Installing from GitHub (git clone, `cargo install --git`, `lazy.nvim` or Nix)
> already works. The crates.io package and prebuilt GitHub Release archives
> become available once that release is published. Upgrading from `nvim-mcp`?
> Follow the [manual migration guide](docs/migration.md). Nvim Pilot provides
> no compatibility commands, Lua modules, environment variables, sockets or
> skill aliases for the old name.

## UI automation and terminal evidence

- One batch `debug_sandbox` `action: "run"` replays keys, waits, assertions,
  diffs and resizes on the native persistent Grid backend (and legacy
  temporary sampling). The run stops at the first failing step and reports
  `failed_index` plus `failure_context` with authorized source locations,
  explicit event gaps and only explicitly supplied relation ids.
- `screen_wait` supports text present/absent, change, next refresh and idle
  conditions with bounded deadlines; `pattern` matches per line inside a
  screen or zero-based right-open `region`. `screen_assert` covers whole
  screen, lines, cells, `text_at` literal display columns, cursors, regions and
  current-page floating windows. Failure evidence comes from the same frame
  (`frame_id`, `backend`, `step`, `position`, `expected`, `actual`,
  `elapsed_ms`, bounded `excerpt` up to 5 lines / 4 KiB).
- Shared read-only locators on query, wait, assert and keys steps resolve by
  window, buffer, filetype, float attributes, focus or mode. Zero matches wait
  within the remaining deadline, multiple matches return candidates, stale
  handles fail explicitly and keys never send input on locator failure.
- Within one run, `step:N` references name frames produced by completed steps
  (forward, non-frame and cross-batch references are rejected). Explicit
  `frame_id` references remain immutable; history is bounded to 32 frames and
  16 MiB with explicit eviction errors.
- Native persistent frames report `refresh_basis: "flush"` with grid cells,
  float geometry and mode assertions. Temporary sampling remains the legacy
  default. Terminal TUI checks are an explicit optional `agent_tty` backend
  using the separately installed released `agent-tty` CLI: plan/create report
  per-item `capabilities.availability` with reasons, require
  `confirm_trusted: true` plus `trust_digest`, and never fall back to another
  backend. It serves numbered snapshots on demand (`sampled: true`,
  `continuous: false`), validates resize snapshots against RPC-confirmed
  screen text, sends input once without automatic retry and keeps independent
  observe/recover paths outside the run lock. Missing CLI/renderer or media
  capability is reported with its reason; a missing or incompatible CLI also
  returns `failure_code` and a `remediation` object with
  `npm install -g agent-tty@0.5.0` for the agent to show the user. The CLI is
  never installed automatically.
- Removed built-in PTY/Kitty/VT100 implementations, the old `terminal`
  selection field and old `terminal_input`/`terminal_resize` actions are
  rejected before side effects with migration hints. Real desktop pixel
  capture has no replacement. Optional `agent_tty` screenshots and short WebM
  exports become bounded session-scoped artifacts (`capture`, `read_image`,
  `export_recording`, `read_media`); corrupt, symlinked, escaped or expired
  artifacts are rejected.
- `debug_sandbox`, `debug_reproduce_issue`, `debug_ui` and
  `debug_trace_record` return `structuredContent` from the same envelope
  object as the JSON text block and declare `outputSchema`; old text-only
  clients keep working and `read_image` preserves the JSON metadata then image
  block order.
- Screen resources `nvim://sandbox/{id}/screen` and
  `nvim://sandbox/{id}/frames/{frame_id}` are read-only, session-isolated and
  do not renew TTL; only current-session managed experiments are listed.
  Subscribe only to persistent `.../screen`; notifications coalesce and
  re-reading gives the authoritative snapshot. `agent_tty` screen reads take
  fresh numbered snapshots and continuous subscriptions fail explicitly.
  Fixed frames stay immutable; truncation returns `frame_id` and
  `next_cursor` for fixed-frame pagination.
- Authorized live UI access via `debug_ui` with local `nvim-pilot.ui` consent,
  scoped observe/input permissions, finite TTL, revocation and cleanup that
  preserves the working instance.
- Health summaries (`debug_check_health` with `summary: true`) distinguishing
  missing components, collection failures, partial failure and real errors.

Example batch interaction (see each skill's `references/ui-automation.md`):

```json
{
  "action": "run",
  "experiment_id": "exp-0001",
  "steps": [
    {"type": "keys", "keys": "ihello<Esc>"},
    {
      "type": "screen_wait",
      "condition": "text_present",
      "text": "hello",
      "timeout_ms": 2000
    },
    {
      "type": "screen_assert",
      "frame_id": "step:1",
      "line": 0,
      "col": 0,
      "text_at": "hello"
    }
  ]
}
```

## Offline trace recording and viewer

- `debug_trace_record` provides explicit `plan`/`start`/`status`/`stop`/`revoke`
  controls for one session-owned experiment: plan binds scope, budgets and
  digest; start requires `confirm_trusted: true` plus `plan_id`/`trust_digest`;
  stop validates and atomically writes a private `.trace.zip` archive without
  changing step verdicts; revoke clears unpublished data.
- `nvim-pilot trace validate <archive>` verifies strict ZIP structure, bounded
  entries, SHA-256 integrity, frame/evidence references and bounded JSON.
  `trace export <archive> --output report.html [--compact]` writes a
  self-contained offline HTML viewer (strict CSP, no network) with first-failure
  selection, keyboard navigation, filtering, before/after grids, assertion and
  source evidence, explicit gaps and approved PNG assets. `trace compare
  before.zip after.zip --output compare.html` pairs logical checkpoints
  without hard-matching array indices. Exit codes: 0 complete, 2 arguments,
  3 invalid archive, 4 incomplete but viewable, 5 I/O or output already exists.
  WebM recordings are delivered as sibling attachments referenced as plain
  metadata and never loaded by the page.

## Theme development and color inspection

- `theme_inspect_cursor` resolves the active cursor in one read-only call:
  theme name, current window/buffer, character and word, buffer and screen
  coordinates, highlight layers and link-resolved definitions.
- `theme_get_highlight` batch-resolves group definitions, links and display
  colors; `theme_get_palette` deduplicates the global highlight table by color
  and usage with direct groups, real link aliases, separate terminal indices
  and continuations bound to parameters, generation and definition digest.
- `theme_inspect_region` counts foreground/background colors per page (at
  most 512 codepoints) and merges adjacent attribute ranges.
- `theme_get_screen` reads fixed persistent sandbox frames with per-line runs,
  page attribute dictionaries, grid defaults and cursor coordinates without
  renewing the lease; existing text resources stay unchanged.
- `theme_check_contrast` evaluates explicit sRGB pairs with WCAG 2.2 relative
  luminance and unrounded contrast ratios.
- The `nvim-theme-dev` skill (bundled with the other built-in skills) covers
  cursor tracing, palette exploration, sandbox visual verification and
  contrast checks.

## Live capture and Lua runtime debugging

- `debug_session` records consent-gated, bounded live evidence from one
  working Neovim instance: events, error messages, approved normal-mode
  shortcut actions, local/Agent markers and, when explicitly requested, UI
  frames. The target confirms the listed scopes through the local plugin
  prompt; one capture owner is enforced, stop/revoke/expiry/disconnect release
  the target and produce auditable cleanup.
- P1 adds scoped Lua runtime evidence when the server and target plugin
  advertise it: call tracing for authorized files/roots with actual source
  identity, hook-conflict/replacement and JIT-flush reporting; non-blocking
  line breakpoint snapshots with frozen local/upvalue copies, bounded hits
  and no editor pause.
- `debug_session` `action: "draft"` turns reviewable captured evidence into
  bounded replay steps and explicit gaps. `debug_reproduce_issue` executes a
  confirmed draft only in an isolated experiment after checking the draft hash
  and current plan trust digest; gaps, changed steps, config drift and missing
  confirmation are refused before execution. The same draft can prove old
  failure, fixed pass and reverted failure with a passing normal control.
- Remote hosts use a preconfigured fixed SSH stdio launch command: the MCP
  server and every path/sandbox run on the remote host, host-key checking is
  never disabled, and failures never fall back to a local instance.
- Twelve bundled Skills document the live-capture, runtime-debug, remote and
  Forge project workflows; install them offline with `nvim-pilot skills install --dir ...`.
  `nvim-forge` is global-only and is never copied into generated projects.
  Explicit interactive DAP pause/multi-language debugging remain P2 scope.

## Features

- **Multi-Connection Support**: Manage multiple concurrent Neovim instances
  with per-instance identity, PID and workspace attribution
- **Instance Discovery**: Find instances with or without the plugin, through
  native sockets, `$NVIM` or an explicit address; inspect and resolve the
  intended one before acting
- **Session Isolation**: Each HTTP session has its own connections, tools and
  traces; a replaced instance is reported instead of inherited
- **Guarded Execution**: `navigate` and `read` accept an `expected` buffer,
  path and `changedtick`, and return `context_changed` instead of acting on a
  moved editor
- **Universal Document Identifier**: Work with files by buffer ID, relative path,
  or absolute path
- **MCP Resources and Subscriptions**: Per-connection session, buffer, diagnostic,
  Quickfix and selection resources with stdio/HTTP subscriptions, coalesced
  updates and session/generation isolation
- **Agent Collaboration**: Focus-preserving navigation, compact context
  snapshots, Quickfix review publishing, opt-in review marks, and standalone
  `open`/`hook` commands for external edit sync
- **Multi-Transport Support**: Both stdio and HTTP server transport modes
- **Dynamic Tool System** ⚠️ **(Experimental)**: User-extensible custom tools
- **Plugin Integration**: Automatic setup through Neovim plugin
- **Config & Plugin Diagnostics**: Read-only probes, isolated sandbox
  experiments with host data fidelity, controlled reload, test-suite runner
  and input/observable assertions

## Installation

> The GitHub repository, Nix flake and `lazy.nvim` plugin install from
> `pittcat/nvim-pilot` now. The crates.io package and prebuilt release archives
> become available with the first release (`0.8.0`).

### Install from GitHub with Cargo (available now)

```bash
cargo install --git https://github.com/pittcat/nvim-pilot.git nvim-pilot --locked
```

### Use Cargo install from crates.io (after first release)

```bash
cargo install nvim-pilot
```

### Using Nix (available now)

```bash
nix profile install github:pittcat/nvim-pilot#nvim-pilot
```

### From Source (available now)

```bash
git clone https://github.com/pittcat/nvim-pilot.git && cd nvim-pilot
cargo install --path . --force --locked
```

### Migrating from `nvim-mcp`

The binary and plugin are installed separately: the MCP server/CLI is a Rust
binary (`cargo install --path .`), and the Neovim plugin is the `lua/`
directory loaded by your plugin manager. Back up the old configuration,
services, skills and client entries first, then follow
[docs/migration.md](docs/migration.md). Old `nvim-mcp` services, sockets,
environment variables, recovery files and the old main skill are never
adopted or removed automatically.

## Usage Cases Collection

<!-- markdownlint-configure-file
{
  "no-inline-html": false
}
-->

*Early demo video from the original `nvim-mcp` project, shared here with credit:*

<video
  src="https://github.com/user-attachments/assets/6946ee1c-42ac-4313-ae10-ca92a4dd0ab7"
  style="max-height:640px; min-height: 200px">
</video>

## Quick Start

### 1. Setup Neovim Integration

With a plugin manager like `lazy.nvim`:

```lua
return {
    "pittcat/nvim-pilot",
    build = "cargo install --path .",
    opts = {},
}
```

`lazy.nvim` calls `require("nvim-pilot").setup(opts)` for you. The plugin
installs directly from `pittcat/nvim-pilot`; see
[docs/migration.md](docs/migration.md) for replacing an existing
`linw1995/nvim-mcp` plugin entry.

The embedded **Cockpit** (event recording, scoped resources and generation-based
hot reload) is opt-in and only available on Neovim >= 0.13. The core plugin
keeps supporting Neovim >= 0.11.3 and never loads `rx`, Cockpit timers or
listeners unless you enable it explicitly:

```lua
opts = {
    cockpit = {
        targets = {
            demo_panel = {
                root = "/path/to/plugin",
                entry = "demo_panel",
                modules = { "demo_panel", "demo_panel.ui" },
                mode = "managed",
                watch = true,
            },
        },
    },
}
```

Run `lx sync --lua-version 5.1` in this checkout to install the declared
`rxlua` dependency before enabling managed targets. `:Cockpit` and
`:NvimCockpitStatus` are lazily registered by `plugin/nvim_pilot_cockpit.lua`,
and `:checkhealth nvim-pilot` reports both base and enabled Cockpit state.

### 2. Configure `claude` or other MCP clients

```bash
# Auto-connect to current project Neovim instances (recommended)
claude mcp add -s local nvim -- nvim-pilot --log-file ./nvim-pilot.log \
  --log-level debug --connect auto

# List active connections
claude "list @nvim-connections://"
```

To inspect instances before connecting, use the CLI without starting the MCP
server:

```bash
nvim-pilot instances list --json
nvim-pilot instances watch --json
```

The plugin is optional for discovery: native sockets, `$NVIM` and explicit
`--listen` addresses are also supported. Sandbox instances and anything marked
`NVIM_PILOT_DISABLE` are excluded.

To pin an Agent task to one exact local Neovim window when several instances
share a project, run `:NvimPilotCopy` (identifier only),
`:NvimPilotCopyContext` (adds project/file/cursor/modified snapshot, never
buffer text or selection) or `:NvimPilotInfo` (info float with `y`/`c`/`q`)
and paste the `@nvim-pilot ...` line with your request. Installed Skills verify
PID and local socket together and stop on mismatch instead of falling back to
another instance. The plugin sets no default global keymaps; optional mapping
examples and clipboard fallback details are in
[Selecting a Specific Neovim Instance](docs/usage.md#selecting-a-specific-neovim-instance).

### 3. Scaffold and work on plugin projects (nvim-forge)

The bundled `nvim-forge` Python CLI is routed through the same `nvim-pilot`
binary; no separate Forge entry point is required for these commands:

```bash
nvim-pilot templates --json
nvim-pilot new my-plugin.nvim --template basic --dry-run
nvim-pilot init --path ./existing-plugin --template basic --dry-run --json
nvim-pilot sync --lua-version 5.1 --json
nvim-pilot doctor --json
nvim-pilot test --suite all --json
nvim-pilot verify --manager all --source local --json
nvim-pilot dev --headless
nvim-pilot docs --check
nvim-pilot build --json
nvim-pilot publish --dry-run --json
```

Machine mode (`--json`) prints one bounded `nvim-forge/v1` document on stdout
and forwards logs/errors on stderr; `dev` and human mode inherit the terminal
and preserve the child exit status. The bridge needs `uv` (>= 0.5) and the
matching runtime resources. Source checkouts and `install.sh` provide them
automatically; a standalone Cargo/archive install runs:

```bash
nvim-pilot resources install --from nvim-pilot-resources-v0.8.0-rc.1.tar.gz
nvim-pilot resources status --json
```

Resource bundles carry the Forge source/templates/uv lock, the Lua plugin and
Cockpit tree, Lux manifests, bundled skills and licences; installs validate
every SHA-256 digest and atomically switch the active version, keeping the
previous complete version for `nvim-pilot resources rollback`. All install
paths require Lux (`lx sync --lua-version 5.1`) to provision the locked Lua
5.1 dependencies (`rxlua 0.0.3`; `mini.nvim` only for tests).

Every Forge template also ships `.agents/rules/composition.md` and
`docs/architecture.md` and links both from `AGENTS.md`/`CLAUDE.md`. The
global-only `nvim-forge` skill composes multi-component goals and development
plans around a single Forge base template (for example a same-repo CLI plus
Neovim plugin, `basic`+`library`, `cli`+`tui` or `agent`+`rpc`+UI): it asks only
blocking decisions such as an unchosen new-CLI language, keeps candidate and
reference-example choices separate from confirmed ones, preserves existing
CLI sources and user READMEs, and verifies component self-tests, real
cross-component contracts and user-visible behavior separately. The global
`nvim-forge` skill is never required to build or test a generated project
afterward.

### 4. Install the agent skills (optional)

The binary ships twelve agent skills (including the global-only `nvim-forge`
skill) and installs them without the source tree
or the network:

```bash
# List the twelve entries and their purpose
nvim-pilot skills list

# Install everything for Codex
nvim-pilot skills install --dir "$HOME/.agents/skills"

# Preview one entry for Claude Code
nvim-pilot skills install nvim-debug --dir "$HOME/.claude/skills" --dry-run
```

Remove `--dry-run` to write. The [Offline setup guide](docs/skills/setup.md)
covers the Neovim plugin, Codex and Claude Code registration, connection
verification and troubleshooting. The `nvim-plugin-dev` skill installs with
its exploration/testing references and portable regression templates; it does
not bundle `mini.test` itself, so the target project provides that dependency
locally (the templates support an offline `NVIM_PLUGIN_DEPS` list). The
`nvim-chaos-test` skill selects Chaos variants by plugin capability (including
multi-component cross-boundary capabilities such as real CLI artifact identity,
service restart and late-response ownership), applies the six-template
seven-layer acceptance matrix, requires explicit async event barriers and turns
stable findings into deterministic project-native tests. Forge templates ship
`tests/scenarios/chaos.md` and `tests/scenarios/chaos.json` with local stand-ins
and collected offline cases; default CI runs only those fixed cases, while Agent
exploration is triggered separately. The global `nvim-forge` skill ships an
on-demand `references/composition.md` guide for multi-component decisions and
three worked combinations; `nvim-plugin-dev` covers joint sandbox debugging with
sibling binaries and services.

## Upgrade notes

- **HTTP sessions are isolated.** A new session no longer inherits another
  session's manual connections, tools or traces. A startup target captured at
  launch is reconnected only after its identity is verified; an address reused
  by a different process is refused.
- **Discovery no longer deletes stale files.** A socket that fails its probe
  is kept for inspection and only reported as unresponsive; a confirmed-dead
  instance is removed from the result, not from disk. Explicit connections and
  the plugin socket path keep working as before.
- **Stale IDs require a new selection.** A connection ID from a previous
  session, or from a replaced generation, returns `stale_connection` instead
  of silently reconnecting.
- **Avoiding discovery or recovery.** Run with `--connect manual` and connect
  an explicit socket or TCP address to bypass auto-connect and automatic
  recovery; recovery then requires an explicit `reconnect`. Native discovery
  only runs when you call `list_instances`/`resolve_instance` or the
  `instances` CLI.

## Verification and CI

- **CI** (`.github/workflows/CI.yaml`): runs on pull requests, pushes to `main`,
  manual dispatch, a weekly schedule and reusable `workflow_call`. It covers
  lint, Nix build/check, coverage with independently reported Codecov upload
  status, Rust/Skill packaging offline checks, deterministic plugin/live-debug
  and diagnostics/reduction acceptance, Linux/macOS PTY checks, virtual X11
  capture checks and a Neovim 0.11.3/stable compatibility matrix on Linux and
  macOS. `core-summary` is the stable aggregate check; skipped or cancelled
  jobs never turn green.
- **Nightly** (`.github/workflows/nightly.yaml`): runs the full suite in the
  pinned Nix environment plus isolated stress tests and records the actual
  executable paths and versions.
- **Desktop acceptance** (`.github/workflows/desktop-acceptance.yaml`):
  manual workflow only. It validates that a submitted result SHA belongs to
  `main` and classifies results as `PASS`, `FAIL` or `BLOCKED`; missing
  permissions or zero target cases are `BLOCKED`, never a pass.
- **Release** (`.github/workflows/release.yaml`): tags start verification;
  publishing runs only in the protected `release` environment after core CI
  succeeds on the tag SHA. Build jobs hold no publishing credentials. See
  `docs/release.md` for release gates, licence provenance and channel recovery
  rules.

## Documentation

For detailed information, see:

- **[Migration Guide](docs/migration.md)**: Manual upgrade from `nvim-mcp`
- **[Release Guide](docs/release.md)**: Release process, provenance and
  release gates
- **[Usage Guide](docs/usage.md)**: Detailed usage workflows, CLI options,
  and transport modes
- **[Tools Reference](docs/tools.md)**: Complete reference for the built-in MCP tools
- **[Resources](docs/resources.md)**: MCP resources and URI schemes
- **[Offline Setup](docs/skills/setup.md)**: Skill installation, client
  registration and connection verification
- **[Development](docs/development.md)**: Development setup, testing,
  and contributing

## Development

Basic development setup:

```bash
# Enter development shell
nix develop .

# Run tests
cargo test -- --show-output

# Build and run
cargo run -- --connect auto
```

See [Development Guide](docs/development.md) for complete setup instructions,
testing procedures, and contribution guidelines.

## Acknowledgements and licence

Nvim Pilot began as a derivative of
[linw1995/nvim-mcp](https://github.com/linw1995/nvim-mcp). We sincerely thank
**Jade Lin (林玮, [@linw1995](https://github.com/linw1995))** and all upstream
contributors for creating and sharing the original project on which much of
this work is built. Thank you for the foundation.

特别感谢原作者林玮（Jade Lin / `@linw1995`）创造了 `nvim-mcp` 并奠定了最初的
实现基础。Nvim Pilot 的独立与新生始终建立在这份贡献之上，我们对此真诚致谢。

Nvim Pilot is now developed independently under `pittcat/nvim-pilot` with a
fresh Git history. Historical notes and plans under `docs/plans/` and
`docs/reports/` retain the original project name for historical accuracy.
Upstream provenance and third-party notices are recorded in
[NOTICE](NOTICE); using a fresh root commit does not change copyright ownership
or attribution obligations.

Nvim Pilot is licensed under the **Apache License, Version 2.0** (see
[LICENSE](LICENSE)), aligned with `Cargo.toml` and the upstream repository's
`LICENSE`. The retired built-in terminal/VT implementation is no longer
distributed; optional terminal operations use a separately installed
`agent-tty` CLI. Test fixtures under `src/testdata/` retain their own bundled
license files.
